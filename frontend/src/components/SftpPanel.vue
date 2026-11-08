<template>
  <section class="sftp-panel">
    <div class="sftp-toolbar">
      <span class="sftp-source" :title="sourceTitle">{{ sourceLabel }}</span>
      <button @click="goUp" :disabled="!canGoUp || loading || !activeTab" title="上级目录">↑</button>
      <button @click="goHome" :disabled="!activeTab || loading" title="起始目录">⌂</button>
      <button @click="refresh" :disabled="!activeTab || loading" title="刷新">⟳</button>
    </div>
    <div class="sftp-path" v-if="activeTab">{{ currentPath || "…" }}</div>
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
        <span class="sftp-mtime">{{ formatMtime(e.mtime) }}</span>
        <span class="sftp-perm">{{ formatPerm(e.permissions) }}</span>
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
 * 说明：交互 shell 内 `cd` 的实时目录未上报（无 OSC 7 集成），面板以会话起始目录为准，
 * 之后可在面板内用 ↑ / 双击目录继续导航。
 */
import { ref, computed, watch, onMounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore, type TermTab } from "../stores/paneStore";

interface FileEntry {
  name: string;
  is_dir: boolean;
  is_symlink: boolean;
  size?: number;
  mtime?: number;
  permissions?: number;
}

const pane = usePaneStore();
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
const sourceLabel = computed(() => {
  const t = activeTab.value;
  if (!t) return "未连接终端";
  return isRemote.value
    ? `SSH · ${t.ssh?.user ?? ""}@${t.ssh?.host ?? ""}`
    : `本地 · ${t.shell ?? "终端"}`;
});
const sourceTitle = computed(() => activeTab.value?.title ?? "");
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
    // 本地优先用创建终端时记录的工作目录；SSH 用 SFTP 会话的初始目录
    const base = tab.cwd || (await call<string>("cwd"));
    if (seq !== syncSeq) return;
    homePath.value = base.replace(/\\/g, "/");
    currentPath.value = homePath.value;
    await refresh();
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

function formatMtime(m?: number): string {
  if (m === undefined || m === null) return "";
  return new Date(m * 1000).toLocaleString();
}

function formatPerm(p?: number): string {
  if (p === undefined || p === null) return "";
  return (p & 0o7777).toString(8).padStart(4, "0");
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
  gap: 4px;
}
.sftp-source {
  flex: 1;
  min-width: 0;
  height: 26px;
  line-height: 26px;
  padding: 0 6px;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sftp-toolbar button {
  height: 26px;
  min-width: 26px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  cursor: default;
}
.sftp-path {
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
  word-break: break-all;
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
.sftp-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sftp-size {
  width: 64px;
  text-align: right;
  color: var(--fg-muted);
}
.sftp-mtime {
  width: 120px;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.sftp-perm {
  width: 44px;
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
