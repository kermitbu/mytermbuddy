<template>
  <section class="sftp-panel">
    <div class="sftp-toolbar">
      <span class="sftp-path" :title="currentPath">{{ activeTab ? currentPath || "…" : "" }}</span>
      <button @click="goUp" :disabled="!canGoUp || loading || !activeTab" title="上级目录">↑</button>
      <button @click="goHome" :disabled="!activeTab || loading" title="起始目录">⌂</button>
      <button @click="refresh" :disabled="!activeTab || loading" title="刷新">⟳</button>
    </div>
    <div class="sftp-list" v-if="activeTab">
      <div
        v-for="e in entries"
        :key="e.name"
        class="sftp-row"
        :class="{ sel: selected === e.name }"
        @click="selected = e.name"
        @dblclick="onDblClick(e)"
      >
        <span class="sftp-icon">{{ e.is_dir ? '📁' : (e.is_symlink ? '🔗' : '📄') }}</span>
        <span class="sftp-name">{{ e.name }}</span>
        <span class="sftp-size">{{ e.is_dir ? '' : formatSize(e.size) }}</span>
      </div>
      <div v-if="!loading && entries.length === 0" class="sftp-empty">空目录</div>
      <div v-if="loading" class="sftp-empty">加载中…</div>
    </div>
    <div v-if="error" class="sftp-error">{{ error }}</div>
    <div class="sftp-actions" v-if="activeTab">
      <button @click="mkdir" :disabled="loading">新建目录</button>
      <button @click="upload" :disabled="loading">上传</button>
      <button @click="removeSelected" :disabled="!selected || loading">删除</button>
      <button @click="renameSelected" :disabled="!selected || loading">重命名</button>
      <input ref="fileInput" type="file" style="display:none" @change="onFilePicked" />
    </div>
    <div v-if="!activeTab" class="sftp-hint">请先在会话管理打开一个终端会话，文件列表会跟随主窗体当前终端。</div>
  </section>
</template>

<script setup lang="ts">
/**
 * SftpPanel —— 文件管理面板（跟随主窗体活动终端）
 *
 * - 本地终端：列本机目录，起始目录取 tab.cwd（右键打开目录时记录），否则取与 shell 启动目录一致的默认目录（local_cwd）；
 * - SSH 终端：列远端目录，起始目录取 SFTP 会话的初始绝对目录（通常为远端 home）；
 * - 切换主区活动 tab / 关闭会话时自动重算起始目录并刷新，不再提供手动选择会话的下拉框；
 * - 同名操作按来源分派到 local_* / sftp_* 命令，条目结构一致，列表与按钮无需分支隐藏。
 *
 * 说明：终端提交的 cd 类命令会在「文件管理跟随终端目录」开关开启时同步本面板目录
 * （先校验目录可访问），面板关闭期间的目标会在打开时补上；CMD / PowerShell 打开面板时
 * 还会现查 shell 进程真实目录（`session_cwd`，脚本内 cd 也能跟上）。
 * Git Bash 属 MSYS2，chdir 不同步到 Win32 进程 cwd，只走命令跟踪链路。
 */
import { ref, computed, watch, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore, type TermTab } from "../stores/paneStore";
import { useConfigStore } from "../stores/configStore";
import { shellClass } from "../stores/commandHistoryStore";
import {
  setSessionCwd,
  getSessionCwd,
  takePendingCwdTarget,
  clearPendingCwdTarget,
  SESSION_CWD_EVENT,
} from "../stores/termRegistry";

interface FileEntry {
  name: string;
  is_dir: boolean;
  is_symlink: boolean;
  size?: number;
}

const pane = usePaneStore();
const cfg = useConfigStore();
const currentPath = ref("");
/** 当前终端对应的起始目录（⌂ 按钮回到这里） */
const homePath = ref("");
const entries = ref<FileEntry[]>([]);
const selected = ref("");
const loading = ref(false);
const error = ref("");
const fileInput = ref<HTMLInputElement | null>(null);

/** 主窗体当前活动终端：activeSessionId 随活动 pane / tab 切换与会话结束而变化 */
const activeTab = computed<TermTab | null>(() => {
  const sid = pane.activeSessionId;
  if (!sid) return null;
  return pane.collectTabs().find((t) => t.tab.sessionId === sid)?.tab ?? null;
});
const isRemote = computed(() => !!activeTab.value?.ssh);
const sessionId = computed(() => activeTab.value?.sessionId ?? "");
const canGoUp = computed(() => {
  const p = currentPath.value.replace(/\/+$/, "");
  if (!p || p === "/") return false;
  // Windows 盘符根（C: / C:/）已是顶层
  return !/^[A-Za-z]:$/.test(p);
});

/** 按当前终端来源分派后端命令：SSH 带 sessionId 走 sftp_*，本地走 local_* */
function call<T>(op: string, args: Record<string, unknown> = {}): Promise<T> {
  const remote = isRemote.value;
  const cmd = `${remote ? "sftp" : "local"}_${op}`;
  return invoke<T>(cmd, remote ? { sessionId: sessionId.value, ...args } : args);
}

async function refresh() {
  if (!activeTab.value) {
    entries.value = [];
    return;
  }
  loading.value = true;
  error.value = "";
  try {
    entries.value = await call<FileEntry[]>("list", { path: currentPath.value });
    selected.value = "";
  } catch (e) {
    error.value = String(e);
    entries.value = [];
  } finally {
    loading.value = false;
  }
}

/** Windows 反斜杠统一成 `/`（Rust Path 也接受），供路径拼接与展示 */
const normPath = (p: string): string => p.replace(/\\/g, "/");

/**
 * 把 cd 目标参数解析成可供 local_list / sftp_list 使用的绝对路径（统一 `/`）。
 * base = 面板当前目录、home = 会话起始目录；结果不含 `..`（后端 checked_path 会拒绝）。
 * 覆盖 Windows 绝对路径 / POSIX 绝对路径 / `~` / 相对与 `..`；
 * 本地额外把 Git Bash `/c`、`/c/...` 映射为 `C:/`、`C:/...`，WSL 的 `/mnt/...` 跳过。
 */
function resolveCdPath(base: string, target: string, remote: boolean, home: string): string | null {
  let arg = target.trim();
  if (!arg || arg === "~") return home || null;
  if (arg.startsWith("~/")) arg = `${home.replace(/\/+$/, "")}/${arg.slice(2)}`;
  if (!remote) {
    if (/^\/mnt\/[a-zA-Z](\/|$)/.test(arg)) return null;
    // Git Bash 盘符：/d → D:/、/d/xxx → D:/xxx；裸盘符必须补 `/`，
    // 否则 `D:` 会被当成「D 盘当前目录」的相对路径拼到面板当前目录后面
    arg = arg.replace(
      /^\/([a-zA-Z])(\/.*)?$/,
      (_m: string, d: string, rest?: string) => `${d.toUpperCase()}:${rest ?? "/"}`,
    );
  }
  // 裸盘符（CMD 的 `cd d:` 只切盘不换目录）：补 `/` 指向该盘根目录
  if (/^[a-zA-Z]:$/.test(arg)) arg += "/";
  const absolute = /^[A-Za-z]:[\\/]/.test(arg) || arg.startsWith("/");
  const combined = absolute
    ? normPath(arg)
    : `${base.replace(/\/+$/, "")}/${normPath(arg)}`;
  const root = /^([A-Za-z]:\/|\/)/.exec(combined)?.[1] ?? "";
  const stack: string[] = [];
  for (const s of combined.slice(root.length).split("/")) {
    if (!s || s === ".") continue;
    if (s === "..") {
      if (stack.length) stack.pop();
    } else {
      stack.push(s);
    }
  }
  const joined = root + stack.join("/");
  return joined || null;
}

/** 列出 path 并切换到该目录；列目录失败（不存在 / 无权限 / 断连）返回 false 且不动界面 */
async function applyPath(path: string, sid: string): Promise<boolean> {
  try {
    const list = await call<FileEntry[]>("list", { path });
    if (sessionId.value !== sid) return false; // 期间切了 tab
    setSessionCwd(sid, path);
    currentPath.value = path;
    entries.value = list;
    selected.value = "";
    error.value = "";
    return true;
  } catch {
    return false;
  }
}

/** 收到终端提交的 cd：只跟随当前活动会话，列目录成功才切换（cd 失败静默保持原目录） */
async function onSessionCwd(e: Event) {
  if (!cfg.config.followTerminalCwd) return;
  const d = (e as CustomEvent<{ sessionId: string; target: string }>).detail;
  const sid = sessionId.value;
  if (!d || !sid || d.sessionId !== sid) return;
  const path = resolveCdPath(currentPath.value, d.target, isRemote.value, homePath.value);
  if (!path) return;
  if (await applyPath(path, sid)) clearPendingCwdTarget(sid, d.target);
}

/** 活动终端变化（含首次挂载）时重置起始目录与列表；序号防止快速切 tab 的异步竞态 */
let syncSeq = 0;
async function syncWithActiveTab() {
  const seq = ++syncSeq;
  const tab = activeTab.value;
  if (!tab) {
    entries.value = [];
    currentPath.value = "";
    homePath.value = "";
    error.value = "";
    return;
  }
  loading.value = true;
  error.value = "";
  try {
    // 会话起始目录：本地优先用创建终端时记录的 cwd，SSH 用 SFTP 会话初始目录
    const start = normPath(tab.cwd || (await call<string>("cwd")));
    if (seq !== syncSeq) return;
    // 开关开启时恢复该会话最近一次生效的 cd 目录；⌂ 仍回起始目录
    const remembered =
      cfg.config.followTerminalCwd && sessionId.value
        ? getSessionCwd(sessionId.value)
        : null;
    homePath.value = start;
    currentPath.value = remembered || start;
    await refresh();
    if (seq !== syncSeq || !cfg.config.followTerminalCwd) return;
    // 1) 面板关闭期间发生的 cd 没人接收：打开时补上最近一次目标（列目录成功才切）
    const sid = sessionId.value;
    const pending = sid ? takePendingCwdTarget(sid) : null;
    if (pending !== null) {
      const path = resolveCdPath(currentPath.value, pending, isRemote.value, start);
      if (path && path !== currentPath.value) await applyPath(path, sid);
      if (seq !== syncSeq) return;
    }
    // 2) CMD / PowerShell 的 chdir 会同步到 Win32 进程 cwd，可直接现查（脚本内 cd 也能跟上）；
    //    Git Bash(MSYS2) / WSL 进程 cwd 不随 cd 变化，只走上面的命令跟踪链路
    const cls = shellClass(tab.shell);
    if (!tab.sessionId || tab.ssh || (cls !== "cmd" && cls !== "powershell")) return;
    const live = await invoke<string | null>("session_cwd", {
      sessionId: tab.sessionId,
    }).catch(() => null);
    if (live && seq === syncSeq) {
      const path = normPath(live);
      if (path !== currentPath.value) await applyPath(path, tab.sessionId);
    }
  } catch (e) {
    if (seq !== syncSeq) return;
    error.value = String(e);
    entries.value = [];
  } finally {
    if (seq === syncSeq) loading.value = false;
  }
}

watch(() => pane.activeSessionId, () => {
  void syncWithActiveTab();
});
onMounted(() => {
  void syncWithActiveTab();
  window.addEventListener(SESSION_CWD_EVENT, onSessionCwd);
});
onBeforeUnmount(() => {
  window.removeEventListener(SESSION_CWD_EVENT, onSessionCwd);
});

/** 路径统一为 `/` 风格（后端 local_cwd 已归一化，Rust Path 在 Windows 也接受 `/`） */
function joinPath(base: string, name: string): string {
  return base.endsWith("/") ? base + name : base + "/" + name;
}

async function onDblClick(e: FileEntry) {
  if (e.is_dir) {
    currentPath.value = joinPath(currentPath.value, e.name);
    await refresh();
  } else {
    await download(e);
  }
}

function goUp() {
  if (!canGoUp.value) return;
  const p = currentPath.value.replace(/\/+$/, "");
  const idx = p.lastIndexOf("/");
  if (idx <= 0) {
    currentPath.value = "/";
  } else {
    const parent = p.slice(0, idx);
    currentPath.value = /^[A-Za-z]:$/.test(parent) ? `${parent}/` : parent || "/";
  }
  void refresh();
}

function goHome() {
  currentPath.value = homePath.value || (isRemote.value ? "/" : "");
  void refresh();
}

async function download(e: FileEntry) {
  if (!activeTab.value) return;
  loading.value = true;
  error.value = "";
  try {
    const data = await call<number[]>("read", {
      path: joinPath(currentPath.value, e.name),
    });
    const bytes = new Uint8Array(data);
    const blob = new Blob([bytes]);
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = e.name;
    a.click();
    URL.revokeObjectURL(url);
  } catch (err) {
    error.value = String(err);
  } finally {
    loading.value = false;
  }
}

async function mkdir() {
  const name = window.prompt("新建目录名：");
  if (!name || !activeTab.value) return;
  loading.value = true;
  error.value = "";
  try {
    await call("mkdir", { path: joinPath(currentPath.value, name) });
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

function upload() {
  fileInput.value?.click();
}

async function onFilePicked(ev: Event) {
  const input = ev.target as HTMLInputElement;
  const f = input.files?.[0];
  input.value = "";
  if (!f || !activeTab.value) return;
  loading.value = true;
  error.value = "";
  try {
    const buf = await f.arrayBuffer();
    const bytes = Array.from(new Uint8Array(buf));
    await call("write", { path: joinPath(currentPath.value, f.name), data: bytes });
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

async function removeSelected() {
  if (!selected.value || !activeTab.value) return;
  if (!window.confirm(`确认删除 ${selected.value}？`)) return;
  loading.value = true;
  error.value = "";
  try {
    await call("remove", { path: joinPath(currentPath.value, selected.value) });
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

async function renameSelected() {
  if (!selected.value || !activeTab.value) return;
  const nn = window.prompt("重命名为：", selected.value);
  if (!nn || nn === selected.value) return;
  loading.value = true;
  error.value = "";
  try {
    await call("rename", {
      oldPath: joinPath(currentPath.value, selected.value),
      newPath: joinPath(currentPath.value, nn),
    });
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

function formatSize(s?: number): string {
  if (s === undefined || s === null) return "";
  if (s < 1024) return `${s} B`;
  if (s < 1024 * 1024) return `${(s / 1024).toFixed(1)} KB`;
  return `${(s / 1024 / 1024).toFixed(1)} MB`;
}

</script>

<style scoped>
.sftp-panel {
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  height: 100%;
  box-sizing: border-box;
}
.sftp-toolbar {
  display: flex;
  align-items: center;
  gap: 4px;
}
/* 当前路径与导航按钮同一行：占满剩余宽度，过长用省略号收尾（title 可看完整路径） */
.sftp-path {
  flex: 1;
  min-width: 0;
  height: 26px;
  line-height: 26px;
  padding: 0 6px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sftp-toolbar button {
  flex-shrink: 0;
  height: 26px;
  min-width: 26px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  cursor: default;
}
.sftp-list {
  flex: 1;
  overflow: auto;
  border: 1px solid var(--border);
  border-radius: 4px;
  min-height: 80px;
}
.sftp-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 3px 6px;
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: default;
}
.sftp-row.sel {
  background: var(--accent-soft);
}
.sftp-row:hover {
  background: rgba(255, 255, 255, 0.04);
}
.sftp-icon {
  width: 16px;
  text-align: center;
}
/* 文件名是主信息：占满剩余宽度，正常名称单行完整显示，超长名称自动换行也不截断 */
.sftp-name {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}
.sftp-size {
  flex-shrink: 0;
  width: 64px;
  text-align: right;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.sftp-empty {
  padding: 12px;
  color: var(--fg-dim);
  text-align: center;
  font-size: calc(var(--ui-font-size) - 1px);
}
.sftp-error {
  color: var(--danger);
  font-size: calc(var(--ui-font-size) - 2px);
  word-break: break-all;
}
.sftp-actions {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
}
.sftp-actions button {
  height: 26px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: default;
}
.sftp-hint {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 8px;
}
</style>
