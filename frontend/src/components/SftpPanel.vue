<template>
  <section class="sftp-panel">
    <!-- 顶部工具条：路径输入框（可编辑，回车跳转）+ 右侧图标（上级 / 刷新 / 更多操作）。
         外层侧栏标题栏已显示「文件管理」，此处不再重复分区标题 -->
    <div class="sftp-toolbar">
      <input
        v-model="pathInput"
        class="sftp-path-input"
        :disabled="!activeTab"
        :placeholder="activeTab ? t('sftp.pathPlaceholder') : t('sftp.noSessionPlaceholder')"
        :title="activeTab ? currentPath : ''"
        spellcheck="false"
        autocomplete="off"
        @input="pathDirty = true"
        @blur="onPathBlur"
        @keydown.enter="commitPathInput"
        @keydown.esc="resetPathInput"
      />
      <div class="sftp-toolbar-tools">
        <button class="sp-tool" :disabled="!canGoUp || loading || !activeTab" :title="t('sftp.up')" @click="goUp">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 12V4M4 8l4-4 4 4" /></svg>
        </button>
        <button class="sp-tool" :disabled="!activeTab || loading" :title="t('sftp.locateCwd')" @click="locateToTerminalCwd">
          <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M8 2.5v3M8 10.5v3M2.5 8h3M10.5 8h3" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>
        </button>
        <button ref="moreBtnEl" class="sp-tool" :title="t('sftp.more')" @click="toggleMoreMenu">
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <circle cx="3.5" cy="8" r="1.2" style="fill: currentColor; stroke: none" />
            <circle cx="8" cy="8" r="1.2" style="fill: currentColor; stroke: none" />
            <circle cx="12.5" cy="8" r="1.2" style="fill: currentColor; stroke: none" />
          </svg>
        </button>
      </div>
    </div>

    <!-- 文件列表：双击目录进入 / 双击文件下载；行与空白处右键弹出菜单 -->
    <div v-if="activeTab" class="sp-list sftp-list" @contextmenu="onContextMenu($event, null)">
      <!-- 表头行（sticky 固定顶部，与数据行同步横向滚动） -->
      <div class="sftp-header">
        <span class="sftp-h-ico" />
        <span class="sftp-h-name">{{ t("sftp.name") }}</span>
        <span class="sftp-h-size">{{ t("sftp.size") }}</span>
        <span class="sftp-h-mtime">{{ t("sftp.mtime") }}</span>
      </div>
      <div
        v-for="e in visibleEntries"
        :key="e.name"
        class="sp-item sftp-row"
        :class="{ sel: selected === e.name }"
        draggable="true"
        @click="selected = e.name"
        @dblclick="onDblClick(e)"
        @dragstart="onRowDragStart($event, e)"
        @contextmenu.stop="onContextMenu($event, e)"
      >
        <span
          class="sp-ico"
          :style="{ color: fileGlyphColor(e.name, e.is_dir, e.is_symlink) }"
          :title="fileTypeLabel(e)"
        >{{ fileGlyph(e.name, e.is_dir, e.is_symlink) }}</span>
        <!-- 行内重命名：命中 renamingName 的行用输入框代替文件名，回车/失焦提交、Esc 取消 -->
        <input
          v-if="renamingName === e.name"
          ref="renameInputEl"
          v-model="renameDraft"
          class="sftp-name sftp-rename-input"
          type="text"
          :aria-label="t('sftp.renameAria', { name: e.name })"
          @click.stop
          @dblclick.stop
          @contextmenu.stop
          @keydown.enter.prevent="commitRename"
          @keydown.esc.prevent="cancelRename"
          @blur="commitRename"
        />
        <span v-else class="sftp-name">{{ e.name }}</span>
        <span class="sftp-size">{{ e.is_dir ? '' : formatSize(e.size) }}</span>
        <span class="sftp-mtime">{{ formatMtime(e.mtime) }}</span>
      </div>
      <div v-if="!loading && visibleEntries.length === 0" class="sp-empty">
        {{ entries.length ? t("sftp.emptyHidden") : t("sftp.emptyDir") }}
      </div>
      <div v-if="loading" class="sp-empty">{{ t("sftp.loading") }}</div>
    </div>
    <div v-if="error" class="sftp-error">{{ error }}</div>
    <!-- 非阻塞提示条：远程编辑同步的成功 / 外部修改提醒 / 停止等事件（黄色，区别于红色错误行） -->
    <div v-if="notice" class="sftp-notice">{{ notice }}</div>
    <div v-if="!activeTab" class="sp-empty">{{ t("sftp.needSession") }}</div>

    <input ref="fileInput" type="file" style="display:none" @change="onFilePicked" />

    <!-- 「更多操作」菜单（三个点）：收纳新建 / 上传 / 下载 / 重命名 / 删除（原底部按钮行） -->
    <Teleport to="body">
      <div
        v-if="moreMenu"
        ref="moreMenuEl"
        class="sftp-ctx sftp-more"
        :style="{ left: `${moreMenu.x}px`, top: `${moreMenu.y}px` }"
      >
        <button class="ctx-item" :disabled="!activeTab || loading" @click="moreRefresh">{{ t("sftp.refreshList") }}</button>
        <!-- 显示隐藏文件：视图开关，切换后菜单保持打开让用户看到勾选变化；不依赖当前选中/会话状态 -->
        <button class="ctx-item ctx-check-row" @click="toggleShowHidden">
          <span>{{ t("sftp.showHidden") }}</span>
          <span class="ctx-check" aria-hidden="true">{{ showHidden ? "✓" : "" }}</span>
        </button>
        <div class="ctx-sep" />
        <button class="ctx-item" :disabled="!activeTab || loading" @click="moreMkdir">{{ t("sftp.mkdir") }}</button>
        <button class="ctx-item" :disabled="!activeTab || loading" @click="moreUpload">{{ t("sftp.upload") }}</button>
        <div class="ctx-sep" />
        <button class="ctx-item" :disabled="!selected || loading" @click="moreDownload">{{ t("sftp.downloadSelected") }}</button>
        <button class="ctx-item" :disabled="!selected || loading" @click="moreRename">{{ t("sftp.renameMenu") }}</button>
        <button class="ctx-item" :disabled="!selected || loading" @click="moreRemove">{{ t("sftp.delete") }}</button>
        <div class="ctx-sep" />
        <button class="ctx-item" :disabled="!activeTab || loading" @click="moreGoHome">{{ t("sftp.goHome") }}</button>
      </div>
    </Teleport>

    <!-- 文件列表右键菜单（Teleport 到 body，避免被侧栏 overflow 裁剪） -->
    <Teleport to="body">
      <div
        v-if="ctxMenu"
        ref="ctxMenuEl"
        class="sftp-ctx"
        :style="{ left: `${ctxMenu.x}px`, top: `${ctxMenu.y}px` }"
        @pointerdown.stop
      >
        <!-- 右键条目：针对具体文件/目录的完整菜单 -->
        <template v-if="ctxMenu.entry">
          <!-- 本地文件：「用默认程序打开」放第一条（对齐资源管理器习惯），其次才是下载 -->
          <button
            v-if="!isRemote && !ctxMenu.entry.is_dir"
            class="ctx-item"
            @click="openLocalFromMenu"
          >{{ t("sftp.openDefault") }}</button>
          <!-- 本地文件（Windows）：系统「打开方式」对话框，默认程序无法识别的格式用它选软件 -->
          <button
            v-if="isWindowsHost && !isRemote && !ctxMenu.entry.is_dir"
            class="ctx-item"
            :title="t('sftp.openWithTitle')"
            @click="openWithFromMenu"
          >{{ t("sftp.openWith") }}</button>
          <button class="ctx-item" @click="openFromMenu">
            {{ ctxMenu.entry.is_dir ? t("sftp.enterDir") : t("sftp.downloadFile") }}
          </button>
          <!-- 远端文件：本地编辑 + 保存自动同步（已在同步中的文件显示「停止」入口） -->
          <button
            v-if="!ctxMenu.entry.is_dir && isRemote"
            class="ctx-item"
            @click="editRemoteFromMenu"
          >{{ isEditingEntry(ctxMenu.entry) ? t("sftp.stopEdit") : t("sftp.editFile") }}</button>
          <template v-if="!isRemote">
            <button class="ctx-item" @click="copyPathFromMenu">{{ t("sftp.copyPath") }}</button>
            <button class="ctx-item" @click="renameFromMenu">{{ t("sftp.rename") }}</button>
            <button class="ctx-item" @click="removeFromMenu">{{ t("sftp.delete") }}</button>
            <button
              v-if="isWindowsHost"
              class="ctx-item ctx-submenu"
              :class="{ open: systemMenuOpen }"
              :title="t('sftp.systemMenuEntryTitle')"
              @mouseenter="scheduleSystemMenu"
              @mouseleave="cancelSystemMenu"
              @focus="scheduleSystemMenu"
              @blur="cancelSystemMenu"
              @click="openSystemMenuAtPointer"
            ><span>{{ t("sftp.systemMenu") }}</span><span class="ctx-arrow" aria-hidden="true">›</span></button>
          </template>
        </template>
        <!-- 右键空白处：以「当前目录」为上下文的菜单，而非只给新建/上传/刷新。
             复制路径 / 系统菜单仅本地（远端路径无本机意义）；进入路径 / 新标签打开对当前目录同样有效 -->
        <template v-else>
          <button v-if="!isRemote" class="ctx-item" @click="copyPathFromMenu">{{ t("sftp.copyDirPath") }}</button>
          <button
            v-if="isWindowsHost && !isRemote"
            class="ctx-item ctx-submenu"
            :class="{ open: systemMenuOpen }"
            :title="t('sftp.systemMenuDirTitle')"
            @mouseenter="scheduleSystemMenu"
            @mouseleave="cancelSystemMenu"
            @focus="scheduleSystemMenu"
            @blur="cancelSystemMenu"
            @click="openSystemMenuAtPointer"
          ><span>{{ t("sftp.systemMenu") }}</span><span class="ctx-arrow" aria-hidden="true">›</span></button>
        </template>
        <!-- 仅当上方分组有菜单项时才分隔：SSH 远端空白处上方分组为空（复制路径/系统菜单均已隐藏），
             无条件渲染会让分隔线成为菜单第一项，表现为「顶部一条横线」 -->
        <div v-if="ctxMenu.entry || !isRemote" class="ctx-sep" />
        <!-- 插入路径到终端：只把路径写到命令行光标处、不回车执行；文件与目录都适用，
             远端会话插入的是远端路径（引号规则由终端按自己的 shell 处理） -->
        <button
          class="ctx-item"
          :title="t('sftp.insertPathTitle')"
          @click="insertPathFromMenu"
        >{{ t("sftp.insertPath") }}</button>
        <button
          v-if="!ctxMenu.entry || ctxMenu.entry.is_dir"
          class="ctx-item"
          :title="t('sftp.enterPathTitle')"
          @click="enterDirInTerminalFromMenu"
        >{{ t("sftp.enterPath") }}</button>
        <button
          v-if="!ctxMenu.entry || ctxMenu.entry.is_dir"
          class="ctx-item"
          :title="t('sftp.openInNewTabTitle')"
          @click="openDirInNewTabFromMenu"
        >{{ t("sftp.openInNewTab") }}</button>
        <button class="ctx-item" @click="mkdirFromMenu">{{ t("sftp.mkdir") }}</button>
        <button class="ctx-item" @click="uploadFromMenu">{{ t("sftp.upload") }}</button>
        <button class="ctx-item" @click="refreshFromMenu">{{ t("sftp.refresh") }}</button>
      </div>
    </Teleport>
  </section>
</template>

<script setup lang="ts">
/**
 * SftpPanel —— 文件管理面板（跟随主窗体活动终端）
 *
 * - 本地终端：列本机目录，起始目录取 tab.cwd（右键打开目录时记录），否则取与 shell 启动目录一致的默认目录（local_cwd）；
 * - SSH 终端：列远端目录，起始目录取 SFTP 会话的初始绝对目录（通常为远端 home）；
 * - 切换主区活动 tab / 关闭会话时自动重算起始目录并刷新，不再提供手动选择会话的下拉框；
 * - 同名操作按来源分派到 local_* / sftp_* 命令，条目结构一致，列表与按钮无需分支隐藏；
 * - 列表行 / 空白处右键弹出自定义菜单（Teleport 到 body）：目录进入、文件下载、新建、上传、
 *   重命名、删除、复制本地路径、刷新；Windows 本地会话额外提供「系统右键菜单」入口，
 *   调用 Rust 的 show_system_context_menu 弹出资源管理器原生菜单（远端会话不渲染该项）。
 *
 * 说明：终端提交的 cd 类命令会在「文件管理跟随终端目录」开关开启时同步本面板目录
 * （终端侧先把目标折算成已校验存在的绝对目录再发事件，面板列目录成功才切换），
 * 面板关闭期间的目标会在打开时补上；本机 shell 打开面板时还会现查 shell 进程真实目录
 * （`session_cwd`，脚本内 cd 也能跟上）。
 * Windows 的 Git Bash / WSL 因 chdir 不同步到 Win32 进程 cwd，只走命令跟踪链路。
 * 记住的目录不可访问时面板回退会话起始目录；「重新定位」按钮无论是否找到新目录都会重列一次。
 */
import { ref, computed, watch, nextTick, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { usePaneStore, type TermTab } from "../stores/paneStore";
import { useConfigStore } from "../stores/configStore";
import { shellClass } from "../stores/commandHistoryStore";
import { fileGlyph, fileGlyphColor } from "../theme/nerdIcons";
import {
  setSessionCwd,
  getSessionCwd,
  takePendingCwdTarget,
  clearPendingCwdTarget,
  SESSION_CWD_EVENT,
  PATH_INSERT_EVENT,
  PATH_DRAG_MIME,
} from "../stores/termRegistry";
import { t } from "../lib/i18n";

interface FileEntry {
  name: string;
  is_dir: boolean;
  is_symlink: boolean;
  size?: number;
  /** 最后修改时间（Unix 秒，来自后端 local_* / sftp_* 的 mtime） */
  mtime?: number;
  /** 是否隐藏条目（Windows DOS 隐藏属性位或 `.` 开头，判定收在后端，前端只做过滤） */
  hidden?: boolean;
}

const pane = usePaneStore();
const cfg = useConfigStore();
/** 运行平台：盘符（`C:`）、Git Bash（`/c/x`）与 WSL 挂载点（`/mnt/c`）的路径换算只在 Windows 上成立，
 *  Linux / macOS 上这些是普通真实目录，套用换算会把好路径改错 */
const IS_WIN = typeof navigator !== "undefined" && /win/i.test(navigator.platform);
const currentPath = ref("");
/** 当前终端对应的起始目录（⌂ 按钮回到这里） */
const homePath = ref("");
const entries = ref<FileEntry[]>([]);
const selected = ref("");
const loading = ref(false);
const error = ref("");

/**
 * 显示隐藏文件开关：默认关闭（Linux 的 `.` 文件与 Windows 隐藏文件不列出，对齐资源管理器习惯）。
 * hidden 判定收在后端条目字段，前端只做过滤；localStorage 持久化（与 PaneView 最近标签色同一套路）。
 */
const SHOW_HIDDEN_KEY = "mytermbuddy.sftpShowHidden";
const showHidden = ref(localStorage.getItem(SHOW_HIDDEN_KEY) === "1");
/** 三点菜单「显示隐藏文件」入口：切换后不关菜单，用户能当场看到勾选状态变化 */
function toggleShowHidden() {
  showHidden.value = !showHidden.value;
  localStorage.setItem(SHOW_HIDDEN_KEY, showHidden.value ? "1" : "0");
}
/** 列表实际渲染的条目：开关关闭时过滤隐藏条目（刷新/操作仍基于完整 entries，选中名不受影响） */
const visibleEntries = computed(() =>
  showHidden.value ? entries.value : entries.value.filter((e) => !e.hidden),
);
const fileInput = ref<HTMLInputElement | null>(null);
/** 路径输入框内容：默认等于当前路径，用户可编辑后回车跳转 */
const pathInput = ref("");
/** 输入框内容是否被用户改动过（改动后不被 currentPath 的同步覆盖） */
const pathDirty = ref(false);
/** 行内重命名：正在重命名的原文件名（null=无）；renameDraft 为输入框当前值 */
const renamingName = ref<string | null>(null);
const renameDraft = ref("");
const renameInputEl = ref<HTMLInputElement | null>(null);
/** 避免 Esc 取消时 blur 又触发 commit（cancelRename 里置位，commit 检测后跳过） */
let renameCancelled = false;

/** 「更多操作」菜单（三个点）：收纳新建 / 上传 / 下载 / 重命名 / 删除 */
const moreMenu = ref<{ x: number; y: number } | null>(null);
const moreBtnEl = ref<HTMLElement | null>(null);
const moreMenuEl = ref<HTMLElement | null>(null);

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
/**
 * 按当前终端来源分派后端命令：SSH 带 sessionId 走 sftp_*，本地走 local_*。
 *
 * SSH 新建会话的连接在后端异步进行：create_ssh_session 立即返回，底层 russh Handle
 * 要等认证成功才注册。若此时文件面板已切到该 tab 并调用 sftp_*（cwd/list），会报
 * 「目标会话未连接或已结束」——实则只是还在连接中。这里对这类错误做有限次延迟重试，
 * 让连接完成后自动成功；真正已结束的会话重试到上限后仍返回原错误（最多约 3 秒）。
 */
async function call<T>(op: string, args: Record<string, unknown> = {}): Promise<T> {
  const remote = isRemote.value;
  const cmd = `${remote ? "sftp" : "local"}_${op}`;
  const payload = remote ? { sessionId: sessionId.value, ...args } : args;
  if (!remote) return invoke<T>(cmd, payload);
  const maxAttempts = 10; // 10 × 300ms ≈ 3s 连接窗口
  for (let attempt = 0; ; attempt++) {
    try {
      return await invoke<T>(cmd, payload);
    } catch (e) {
      const msg = typeof e === "string" ? e : String(e);
      const connecting = msg.includes("目标会话未连接") || msg.includes("无法使用 SFTP");
      if (!connecting || attempt + 1 >= maxAttempts) throw e;
      await new Promise((r) => setTimeout(r, 300));
    }
  }
}

/** 列目录请求序号：切 tab 或并发导航时丢弃过期响应，避免旧结果覆盖新列表 */
let refreshSeq = 0;
async function refresh() {
  if (!activeTab.value) {
    entries.value = [];
    return;
  }
  const seq = ++refreshSeq;
  const sid = sessionId.value;
  loading.value = true;
  error.value = "";
  try {
    const list = await call<FileEntry[]>("list", { path: currentPath.value });
    if (seq !== refreshSeq || sid !== sessionId.value) return;
    entries.value = list;
    selected.value = "";
  } catch (e) {
    if (seq !== refreshSeq || sid !== sessionId.value) return;
    error.value = String(e);
    entries.value = [];
  } finally {
    if (seq === refreshSeq && sid === sessionId.value) loading.value = false;
  }
}

/**
 * 定位按钮：手动同步到终端真实 cwd。
 *
 * 查找优先级（与 syncWithActiveTab 保持同一套分支逻辑）：
 *   本机 shell → 进程真实 cwd（Linux / macOS 读 /proc，Windows 的 cmd / PowerShell 读 PEB，
 *   脚本内 cd 也能跟上）；
 *   Git Bash / WSL / SSH → 命令跟踪链路：
 *     ① takePendingCwdTarget（面板关闭期间 cd 事件没人接，暂存的目标）
 *     ② getSessionCwd（最近一次生效的跟踪目录）
 *
 * 注意：Windows 上 Git Bash(MSYS2) / WSL 的进程 cwd 不随 chdir 变化，查了也是启动时的旧值，
 *       必须跳过 session_cwd 调用。
 *
 * 无论是否拿到更好的目录，最后都重新列一次当前目录：旧实现在「目标与当前目录相同」时直接
 * return，面板一旦因列目录失败停在空路径上，点定位就毫无反应（DEF-70）。
 */
async function locateToTerminalCwd() {
  const tab = activeTab.value;
  const sid = sessionId.value;
  if (!tab || !sid) return;

  loading.value = true;
  error.value = "";

  let path: string | null = null;
  const cls = shellClass(tab.shell);

  // 1) 本机 shell：查进程真实 cwd（最准）
  if (!tab.ssh && (!IS_WIN || cls === "cmd" || cls === "powershell")) {
    const live = await invoke<string | null>("session_cwd", { sessionId: sid }).catch(() => null);
    if (live) path = normPath(live);
  }

  // 2) Git Bash / WSL / SSH：走命令跟踪链路（进程 cwd 对这些 shell 不准）
  if (!path) {
    const pending = takePendingCwdTarget(sid);
    if (pending) {
      path = resolveCdPath(currentPath.value, pending, isRemote.value, homePath.value);
    }
    if (!path) {
      const tracked = getSessionCwd(sid);
      if (tracked) path = tracked;
    }
  }
  if (sessionId.value !== sid) {
    loading.value = false;
    return;
  }

  // 3) 没有更优目标时目标就是当前目录：照样重新列一次
  const target = path && path !== currentPath.value ? path : currentPath.value;
  if (target && (await applyPath(target, sid))) {
    loading.value = false;
    return;
  }
  if (sessionId.value !== sid) {
    loading.value = false;
    return;
  }

  // 4) 目标不可访问（目录被删 / 跟踪值拼错）：退回会话起始目录，避免面板卡死在空列表
  const home = homePath.value;
  if (home && home !== target && (await applyPath(home, sid))) {
    loading.value = false;
    return;
  }
  if (sessionId.value !== sid) {
    loading.value = false;
    return;
  }

  await refresh();
  if (sessionId.value !== sid) {
    loading.value = false;
    return;
  }
  if (target) error.value = t("sftp.cannotAccess", { path: target });
  loading.value = false;
}

/** Windows 反斜杠统一成 `/`（Rust Path 也接受），供路径拼接与展示 */
const normPath = (p: string): string => p.replace(/\\/g, "/");

/**
 * 把 cd 目标参数解析成可供 local_list / sftp_list 使用的绝对路径（统一 `/`）。
 * base = 面板当前目录、home = 会话起始目录；结果不含 `..`（后端 checked_path 会拒绝）。
 * 覆盖 Windows 绝对路径 / POSIX 绝对路径 / `~` / 相对与 `..`；
 * Windows 本地额外把 Git Bash `/c`、`/c/...` 映射为 `C:/`、`C:/...`，WSL 的 `/mnt/...` 跳过
 * （这两条是 Windows 专属规则，Linux / macOS 上的同名路径是真实目录，不能被改写）。
 */
function resolveCdPath(base: string, target: string, remote: boolean, home: string): string | null {
  let arg = target.trim();
  if (!arg || arg === "~") return home || null;
  if (arg.startsWith("~/")) arg = `${home.replace(/\/+$/, "")}/${arg.slice(2)}`;
  if (!remote && IS_WIN) {
    // Git Bash / WSL 的写法只在 Windows 上成立：Linux 的 /mnt/x、/c 是真实目录，不能改也不能丢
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
  // 目标就是当前目录（cd . / cd 到同一处）：不必再列一次，清掉待处理记录即可
  if (path === currentPath.value) {
    clearPendingCwdTarget(sid, d.target);
    return;
  }
  if (await applyPath(path, sid)) clearPendingCwdTarget(sid, d.target);
}

/** 活动终端变化（含首次挂载）时重置起始目录与列表；序号防止快速切 tab 的异步竞态 */
let syncSeq = 0;
async function syncWithActiveTab() {
  const seq = ++syncSeq;
  refreshSeq++; // 使上一会话在途的 refresh 响应失效
  const tab = activeTab.value;
  closeCtxMenu(); // 切换活动会话时收起右键菜单，避免菜单项作用于旧会话
  closeMoreMenu(); // 同时收起「更多操作」菜单
  cancelRename(); // 取消未完成的行内重命名，避免输入框悬空到别的会话
  clearNotice(); // 切换会话时清掉上一会话的同步提示与计时器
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
    if (seq !== syncSeq) return;
    // 记住的目录可能已被删除，或本身就是写坏的跟踪值：列目录失败就退回会话起始目录，
    // 否则面板会一直停在不可访问路径、列表空白，「重新定位」也只拿到同一个坏值（DEF-70）
    if (error.value && currentPath.value !== start) {
      await applyPath(start, sessionId.value);
      if (seq !== syncSeq) return;
    }
    if (!cfg.config.followTerminalCwd) return;
    // 1) 面板关闭期间发生的 cd 没人接收：打开时补上最近一次目标（列目录成功才切）
    const sid = sessionId.value;
    const pending = sid ? takePendingCwdTarget(sid) : null;
    if (pending !== null) {
      const path = resolveCdPath(currentPath.value, pending, isRemote.value, start);
      if (path && path !== currentPath.value) await applyPath(path, sid);
      if (seq !== syncSeq) return;
    }
    // 2) 本机 shell 的 chdir 会同步到进程 cwd，可直接现查（脚本内 cd 也能跟上）；
    //    Windows 上 Git Bash(MSYS2) / WSL 的进程 cwd 不随 cd 变化，只走上面的命令跟踪链路
    const cls = shellClass(tab.shell);
    if (!tab.sessionId || tab.ssh || (IS_WIN && cls !== "cmd" && cls !== "powershell")) return;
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
/** 当前目录变化时同步输入框（用户正在改的内容不覆盖） */
watch(currentPath, (p) => {
  if (!pathDirty.value) pathInput.value = p;
});
onMounted(() => {
  void syncWithActiveTab();
  void restoreEditingFiles();
  listen<EditEventPayload>("sftp-edit", onEditEvent).then((un) => { unlistenEdit = un; });
  window.addEventListener(SESSION_CWD_EVENT, onSessionCwd);
  window.addEventListener("pointerdown", onCtxGlobalPointerDown, true);
  window.addEventListener("keydown", onCtxGlobalKeyDown);
});
onBeforeUnmount(() => {
  clearNotice();
  unlistenEdit?.();
  unlistenEdit = null;
  window.removeEventListener(SESSION_CWD_EVENT, onSessionCwd);
  window.removeEventListener("pointerdown", onCtxGlobalPointerDown, true);
  window.removeEventListener("keydown", onCtxGlobalKeyDown);
  cancelSystemMenu();
});

/** 路径统一为 `/` 风格（后端 local_cwd 已归一化，Rust Path 在 Windows 也接受 `/`） */
function joinPath(base: string, name: string): string {
  return base.endsWith("/") ? base + name : base + "/" + name;
}

/**
 * 目录导航（双击目录 / 上级 / 回起始目录）：先列目录成功再切换路径，
 * 失败时保留原目录与原列表，与路径输入框提交失败语义一致。
 */
async function navigateTo(path: string) {
  if (!activeTab.value || path === currentPath.value) return;
  const sid = sessionId.value;
  refreshSeq++;
  loading.value = true;
  error.value = "";
  try {
    const list = await call<FileEntry[]>("list", { path });
    if (sessionId.value !== sid) return;
    currentPath.value = path;
    entries.value = list;
    selected.value = "";
  } catch (e) {
    if (sessionId.value !== sid) return;
    error.value = t("sftp.cannotAccessDir", { path });
  } finally {
    if (sessionId.value === sid) loading.value = false;
  }
}

async function onDblClick(e: FileEntry) {
  if (e.is_dir) {
    await navigateTo(joinPath(currentPath.value, e.name));
  } else {
    await download(e);
  }
}

/** 工具栏「下载选中文件」：复用双击文件走的那条 download，目录不下载 */
function downloadSelectedFromBar() {
  const entry = entries.value.find((e) => e.name === selected.value);
  if (entry && !entry.is_dir) void download(entry);
}

function goUp() {
  if (!canGoUp.value) return;
  const p = currentPath.value.replace(/\/+$/, "");
  const idx = p.lastIndexOf("/");
  const parent = idx <= 0 ? "/" : p.slice(0, idx);
  void navigateTo(/^[A-Za-z]:$/.test(parent) ? `${parent}/` : parent || "/");
}

function goHome() {
  void navigateTo(homePath.value || (isRemote.value ? "/" : ""));
}

// ========== 路径输入框 ==========

/**
 * 输入框提交：把用户输入解析成可列目录的绝对路径并切换过去。
 * 解析复用 resolveCdPath（支持 `~`、相对路径、Windows 盘符、Git Bash 的 /c 形式）；
 * 列目录失败（不存在 / 无权限 / 断连）时保持原目录并回滚输入框内容。
 * 与双击目录进入保持同一套语义：只切面板视图，不改会话记住的终端 cwd。
 */
async function commitPathInput() {
  const raw = pathInput.value.trim();
  if (!raw || !activeTab.value) {
    resetPathInput();
    return;
  }
  const path = resolveCdPath(currentPath.value, raw, isRemote.value, homePath.value);
  if (!path) {
    error.value = t("sftp.invalidPath");
    resetPathInput();
    return;
  }
  loading.value = true;
  const sid = sessionId.value;
  try {
    const list = await call<FileEntry[]>("list", { path });
    if (sessionId.value !== sid) return; // 期间切了 tab，结果丢弃
    currentPath.value = path;
    entries.value = list;
    selected.value = "";
    error.value = "";
    pathDirty.value = false;
    pathInput.value = path;
  } catch (e) {
    if (sessionId.value !== sid) return;
    error.value = t("sftp.cannotAccessDir", { path });
    resetPathInput();
  } finally {
    if (sessionId.value === sid) loading.value = false;
  }
}

/** 放弃未提交的输入，恢复成当前路径（Esc / 提交失败时调用） */
function resetPathInput() {
  pathDirty.value = false;
  pathInput.value = currentPath.value;
}

/** 输入框失焦：未提交的内容视为无效，回到当前路径 */
function onPathBlur() {
  if (pathDirty.value) resetPathInput();
}

// ========== 「更多操作」菜单（三个点） ==========

/** 打开 / 关闭更多操作菜单：锚在按钮下沿并右对齐，贴边时把坐标收回视口内 */
function toggleMoreMenu() {
  if (moreMenu.value) {
    closeMoreMenu();
    return;
  }
  const el = moreBtnEl.value;
  if (!el) return;
  const rect = el.getBoundingClientRect();
  moreMenu.value = { x: rect.right, y: rect.bottom + 4 };
  void nextTick(() => {
    const m = moreMenuEl.value;
    if (!m || !moreMenu.value) return;
    const r = m.getBoundingClientRect();
    moreMenu.value.x = Math.max(8, Math.min(moreMenu.value.x - r.width, window.innerWidth - r.width - 8));
    moreMenu.value.y = Math.max(8, Math.min(moreMenu.value.y, window.innerHeight - r.height - 8));
  });
}

/** 关闭更多操作菜单 */
function closeMoreMenu() {
  moreMenu.value = null;
}

/* 菜单项：全部转调既有实现（底部按钮行搬过来的功能，一个不丢） */
function moreMkdir() {
  closeMoreMenu();
  void mkdir();
}
function moreUpload() {
  closeMoreMenu();
  upload();
}
function moreDownload() {
  closeMoreMenu();
  downloadSelectedFromBar();
}
function moreRename() {
  closeMoreMenu();
  void renameSelected();
}
function moreRemove() {
  closeMoreMenu();
  void removeSelected();
}
function moreRefresh() {
  closeMoreMenu();
  void refresh();
}
function moreGoHome() {
  closeMoreMenu();
  goHome();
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
  const name = window.prompt(t("sftp.mkdirPrompt"));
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
  if (!window.confirm(t("sftp.confirmDelete", { name: selected.value }))) return;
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

/** 进入行内重命名：把选中项的文件名替换为输入框，预填原名并选中（不含扩展名外的全部文本，
 *  与常见文件管理器一致：整名选中，用户可直接输入新名）。 */
function renameSelected() {
  if (!selected.value || !activeTab.value) return;
  renameCancelled = false;
  renamingName.value = selected.value;
  renameDraft.value = selected.value;
  void nextTick(() => {
    const el = renameInputEl.value;
    if (!el) return;
    el.focus();
    el.select();
  });
}

/** 提交行内重命名：回车 / 失焦触发。名称未变或为空则直接收起；否则走 call("rename") */
async function commitRename() {
  const oldName = renamingName.value;
  if (!oldName) return;
  // Esc 取消会先触发 blur，这里跳过（cancelRename 已复位状态）
  if (renameCancelled) {
    renameCancelled = false;
    return;
  }
  const newName = renameDraft.value.trim();
  renamingName.value = null;
  if (!newName || newName === oldName) return;
  loading.value = true;
  error.value = "";
  try {
    await call("rename", {
      oldPath: joinPath(currentPath.value, oldName),
      newPath: joinPath(currentPath.value, newName),
    });
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

/** 取消行内重命名（Esc）：置取消标记避免随后的 blur 再次提交 */
function cancelRename() {
  renameCancelled = true;
  renamingName.value = null;
  renameDraft.value = "";
}

// ========== 远程文件本地编辑（保存自动同步） ==========

/**
 * 远程编辑后端事件（sftp-edit）：kind 见后端 EditEvent 注释。
 * synced=已同步 / conflict=远端被外部修改需确认 / remote_changed=外部修改提醒 /
 * error=单次同步失败 / stopped=同步任务结束。
 */
interface EditEventPayload {
  kind: string;
  watchId: number;
  sessionId: string;
  remotePath: string;
  fileName: string;
  message?: string | null;
}

/** 后端 sftp_edit_list / sftp_edit_open 的返回信息 */
interface EditInfo {
  watch_id: number;
  session_id: string;
  remote_path: string;
  local_path: string;
  file_name: string;
}

/**
 * 编辑中（保存自动同步）的远端文件：watchId → 条目。
 * 同步任务在后端常驻，面板关闭不影响；面板重挂载时经 sftp_edit_list 恢复展示。
 * 每次变更整体换成新 Map 触发响应式更新（条目极少，无性能压力）。
 */
const editingFiles = ref(new Map<number, { sessionId: string; remotePath: string; fileName: string }>());
/** 非阻塞提示（同步成功 / 远端被外部修改 / 停止等），与红色错误行并列的黄色提示条 */
const notice = ref("");
let noticeTimer: ReturnType<typeof setTimeout> | null = null;
/** 提示统一入口：6 秒后自动消失，避免「已同步」/「同步已停止」一直挂在面板上。 */
function setNotice(message: string) {
  notice.value = message;
  if (noticeTimer !== null) clearTimeout(noticeTimer);
  noticeTimer = null;
  if (message) {
    noticeTimer = setTimeout(() => {
      notice.value = "";
      noticeTimer = null;
    }, 6000);
  }
}
/** 切换会话 / 面板卸载时清提示与计时器。 */
function clearNotice() {
  if (noticeTimer !== null) clearTimeout(noticeTimer);
  noticeTimer = null;
  notice.value = "";
}
let unlistenEdit: UnlistenFn | null = null;

/** 找到某条目对应的编辑同步条目（sessionId + 远端完整路径匹配）；无则 null */
function findWatch(entry: FileEntry | null): { watchId: number; sessionId: string; remotePath: string; fileName: string } | null {
  if (!entry) return null;
  const sid = sessionId.value;
  const path = joinPath(currentPath.value, entry.name);
  for (const [watchId, f] of editingFiles.value) {
    if (f.sessionId === sid && f.remotePath === path) return { watchId, ...f };
  }
  return null;
}

/** 右键菜单文案切换依据：该文件是否正处于自动同步中 */
function isEditingEntry(entry: FileEntry | null): boolean {
  return findWatch(entry) !== null;
}

/** 面板重开时恢复编辑中列表（同步任务在后端常驻，前端只重建展示状态） */
async function restoreEditingFiles() {
  try {
    const list = await invoke<EditInfo[]>("sftp_edit_list");
    const map = new Map<number, { sessionId: string; remotePath: string; fileName: string }>();
    for (const info of list) {
      map.set(info.watch_id, {
        sessionId: info.session_id,
        remotePath: info.remote_path,
        fileName: info.file_name,
      });
    }
    editingFiles.value = map;
  } catch {
    // 后端命令不可用（理论上仅开发热更窗口）时静默，不影响面板其它功能
  }
}

/**
 * 同步事件处理：stopped 摘除条目并提示；conflict 弹确认框（用户确认才强制上传，
 * 取消则本地副本不动、下次保存再次确认）；其余 kind 转为提示条文案。
 */
function onEditEvent(ev: { payload: EditEventPayload }) {
  const p = ev.payload;
  if (p.kind === "stopped") {
    const next = new Map(editingFiles.value);
    next.delete(p.watchId);
    editingFiles.value = next;
    setNotice(
      p.message
        ? t("sftp.syncStoppedWithMsg", { name: p.fileName, msg: p.message })
        : t("sftp.syncStopped", { name: p.fileName }),
    );
    return;
  }
  if (p.kind === "conflict") {
    const ok = window.confirm(t("sftp.editConflict", { name: p.fileName }));
    if (!ok) return;
    invoke("sftp_edit_resolve", { watchId: p.watchId })
      .then(() => { setNotice(t("sftp.syncOverwritten", { name: p.fileName })); })
      .catch((err) => { error.value = String(err); });
    return;
  }
  if (p.kind === "synced") {
    setNotice(t("sftp.synced", { name: p.fileName }));
    return;
  }
  setNotice(t("sftp.syncError", { name: p.fileName, msg: p.message ?? t("sftp.syncAbnormal") }));
}

/** 右键菜单「编辑此文件 / 停止编辑同步」：按当前同步状态分派 */
function editRemoteFromMenu() {
  const entry = ctxMenu.value?.entry;
  closeCtxMenu();
  if (!entry || entry.is_dir || !isRemote.value) return;
  const watch = findWatch(entry);
  if (watch) {
    invoke("sftp_edit_close", { watchId: watch.watchId })
      .catch((err) => { error.value = String(err); });
    return; // 停止确认与列表摘除由后端 stopped 事件统一驱动，避免双处维护
  }
  const sid = sessionId.value;
  if (!sid) return;
  loading.value = true;
  error.value = "";
  call<EditInfo>("edit_open", { remotePath: joinPath(currentPath.value, entry.name) })
    .then((info) => {
      const next = new Map(editingFiles.value);
      next.set(info.watch_id, { sessionId: info.session_id, remotePath: info.remote_path, fileName: info.file_name });
      editingFiles.value = next;
      setNotice(t("sftp.editOpened", { name: info.file_name }));
    })
    .catch((err) => { error.value = String(err); })
    .finally(() => { loading.value = false; });
}

/** 右键菜单「用默认程序打开」（仅本地文件）：系统关联程序打开，无同步需求 */
function openLocalFromMenu() {
  const entry = ctxMenu.value?.entry;
  closeCtxMenu();
  if (!entry || entry.is_dir || isRemote.value) return;
  invoke("local_open", { path: joinPath(currentPath.value, entry.name) })
    .catch((err) => { error.value = String(err); });
}

/** 右键菜单「打开方式…」（仅 Windows 本地文件）：弹系统「打开方式」对话框选本机程序，
 *  用于默认程序不识别的格式；可在对话框里勾选「始终使用此应用」注册默认关联 */
function openWithFromMenu() {
  const entry = ctxMenu.value?.entry;
  closeCtxMenu();
  if (!entry || entry.is_dir || isRemote.value || !isWindowsHost) return;
  invoke("show_open_with_dialog", { path: joinPath(currentPath.value, entry.name) })
    .catch((err) => { error.value = String(err); });
}

function formatSize(s?: number): string {
  if (s === undefined || s === null) return "";
  if (s < 1024) return `${s} B`;
  if (s < 1024 * 1024) return `${(s / 1024).toFixed(1)} KB`;
  return `${(s / 1024 / 1024).toFixed(1)} MB`;
}

/**
 * 后端 mtime 是 Unix 秒（u32），这里按本地时区格式化成 `YYYY-MM-DD HH:mm`。
 * 秒数异常（0 / 缺失 / 超出 Date 可表示范围）时留空，避免显示 1970 或 Invalid Date。
 */
function formatMtime(sec?: number): string {
  if (!sec || sec <= 0) return "";
  const ms = sec * 1000;
  if (!Number.isFinite(ms) || Math.abs(ms) > 8.64e15) return "";
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 悬停图标时显示的类型说明（目录 / 符号链接 / 扩展名），补 Nerd 图标之外的文字标注 */
function fileTypeLabel(e: FileEntry): string {
  if (e.is_dir) return t("sftp.typeDir");
  if (e.is_symlink) return t("sftp.typeSymlink");
  const dot = e.name.lastIndexOf(".");
  const ext = dot > 0 ? e.name.slice(dot + 1).toUpperCase() : "";
  return ext ? t("sftp.typeExtFile", { ext }) : t("sftp.typeFile");
}

// ========== 文件列表右键菜单 ==========

/**
 * 菜单状态：entry 为 null 表示在列表空白处右键（操作当前目录），非 null 表示右键某条目。
 * 坐标用 clientX/Y（相对视口），与 Teleport 到 body 的 fixed 菜单一致。
 */
const ctxMenu = ref<{ entry: FileEntry | null; x: number; y: number } | null>(null);
const ctxMenuEl = ref<HTMLElement | null>(null);

/**
 * 运行平台是否 Windows：只用它决定「系统右键菜单」入口是否渲染。
 * navigator.platform 在 WebView2 上是 "Win32"，与项目 AboutDialog 的取法一致；
 * 真正的平台守卫在 Rust 命令里（cfg(windows)），前端判断只为避免非 Windows 上出现无效入口。
 */
const isWindowsHost = /win/i.test(navigator.platform);

/** 打开菜单：顺带选中被右键的条目（复用现有按钮的状态），并等 DOM 渲染后按视口边界回收坐标 */
function onContextMenu(e: MouseEvent, entry: FileEntry | null) {
  if (!activeTab.value) return;
  e.preventDefault();
  if (entry) selected.value = entry.name;
  ctxMenu.value = { entry, x: e.clientX, y: e.clientY };
  void nextTick(() => {
    const el = ctxMenuEl.value;
    if (!el || !ctxMenu.value) return;
    const rect = el.getBoundingClientRect();
    ctxMenu.value.x = Math.max(8, Math.min(ctxMenu.value.x, window.innerWidth - rect.width - 8));
    ctxMenu.value.y = Math.max(8, Math.min(ctxMenu.value.y, window.innerHeight - rect.height - 8));
  });
}

/** 关闭菜单（所有菜单项处理器末尾都调用，避免菜单残留） */
function closeCtxMenu() {
  ctxMenu.value = null;
  cancelSystemMenu(); // hover 延时还没触发时收起菜单，不能让它随后又弹出系统菜单
}

/** 菜单项：打开条目（目录进入 / 文件下载），直接复用双击逻辑 */
function openFromMenu() {
  const entry = ctxMenu.value?.entry;
  closeCtxMenu();
  if (entry) void onDblClick(entry);
}

/** 菜单项：复制本地路径到系统剪贴板（复用终端复制用的 write_clipboard_text，绕开网页剪贴板权限） */
function copyPathFromMenu() {
  const entry = ctxMenu.value?.entry;
  closeCtxMenu();
  if (isRemote.value) return;
  // 空白处右键：复制当前目录路径；条目右键：复制该条目完整路径
  const text = entry ? joinPath(currentPath.value, entry.name) : currentPath.value;
  if (!text) return;
  invoke("write_clipboard_text", { text })
    .catch((err) => { error.value = String(err); });
}

/** 菜单项：重命名（复用按钮实现，菜单已把该条目置为 selected） */
function renameFromMenu() {
  closeCtxMenu();
  void renameSelected();
}

/** 菜单项：删除（复用按钮实现，带确认框） */
function removeFromMenu() {
  closeCtxMenu();
  void removeSelected();
}

/**
 * 右键目标（空白处 = 当前目录，条目 = 该条目）的完整路径；无法解析时返回空串。
 */
function ctxTargetPath(): string {
  const entry = ctxMenu.value?.entry;
  return entry ? joinPath(currentPath.value, entry.name) : currentPath.value;
}

/**
 * 菜单项：插入路径到终端——只把路径写到命令行光标处，不回车执行。
 * 引号规则（bash 单引号、CMD 双引号、PowerShell 单引号转义）依赖 shell 种类，
 * 统一交给终端组件处理，面板只负责给出「插哪些路径」。
 */
function insertPathFromMenu() {
  const path = ctxTargetPath();
  const sid = sessionId.value;
  closeCtxMenu();
  if (!path || !sid) return;
  window.dispatchEvent(
    new CustomEvent(PATH_INSERT_EVENT, { detail: { sessionId: sid, paths: [path] } }),
  );
}

/**
 * 从列表拖到终端：只带私有 MIME，普通文本 / 外部文件拖放不受影响；
 * 终端侧据此按自己的 shell 加引号并插入命令行。
 */
function onRowDragStart(e: DragEvent, entry: FileEntry) {
  const path = joinPath(currentPath.value, entry.name);
  if (!path || !e.dataTransfer) return;
  // 拖拽同时把该行设为选中，视觉上与「按住这一行拖」一致
  selected.value = entry.name;
  e.dataTransfer.setData(PATH_DRAG_MIME, JSON.stringify([path]));
  e.dataTransfer.effectAllowed = "copy";
}

/**
 * 菜单项：进入路径——在主窗体终端里真实执行 `cd <绝对路径>`，让 shell 切换当前目录，
 * 文件面板随后跟随（走终端 cd 的显示与历史语义，而非只改面板视图）。
 * 用 write_session 一次性写入整条命令（符合「攒一批一次性发」的性能约束）。
 */
async function enterDirInTerminalFromMenu() {
  const entry = ctxMenu.value?.entry;
  const sid = sessionId.value;
  closeCtxMenu();
  // 空白处右键：目标为当前目录；条目右键：目标为该子目录（非目录条目不显示该项）
  if (!sid || (entry && !entry.is_dir)) return;
  const dir = entry ? joinPath(currentPath.value, entry.name) : currentPath.value;
  if (!dir) return;
  const cls = isRemote.value ? "ssh" : shellClass(activeTab.value?.shell);
  // CMD 不认单引号且跨盘要 /d；其余 shell 用单引号包裹。路径含所用引号或换行则放弃，
  // 避免把目录名拼成注入到真实 shell 的额外命令。
  const quote = cls === "cmd" ? '"' : "'";
  if (dir.includes(quote) || dir.includes("\n") || dir.includes("\r")) {
    error.value = t("sftp.dirNameInvalid");
    return;
  }
  // CMD 内建 cd 对正斜杠兼容性差，转成反斜杠更稳（其余 shell 都用 `/` 即可）
  const shellDir = cls === "cmd" ? dir.replace(/\//g, "\\") : dir;
  const cmd = cls === "cmd" ? `cd /d ${quote}${shellDir}${quote}` : `cd ${quote}${shellDir}${quote}`;
  error.value = "";
  try {
    // write_session 一次性写入整条命令（含回车），让 shell 真实执行；不逐字符 invoke
    await invoke("write_session", { sessionId: sid, text: `${cmd}\r` });
    loading.value = true;
    try {
      const ok = await applyPath(dir, sid);
      if (!ok) error.value = t("sftp.cdSentButFailed", { dir });
    } finally {
      loading.value = false;
    }
  } catch (e) {
    error.value = String(e);
  }
}

/**
 * 菜单项：在目录上右键「在新标签打开」——新开同会话终端 tab，并以该目录为起始目录。
 * - 本地：沿用当前 tab 的 shell 与 hostId，cwd 设为目标目录；后端 create_session 接受 cwd，
 *   shell 启动即落在目标目录（系统菜单那种「在此打开终端」语义）。
 * - SSH：复用当前连接参数（host/user/密码/密钥等原样），cwd 作为远端起始目录传给
 *   create_ssh_session（后端在 shell 就绪后发一条 cd）；不新开连接之外的认证信息。
 * 新 tab 由 openTerminalForHost 落到当前活动 pane 并激活，与「新建终端」一致。
 */
function openDirInNewTabFromMenu() {
  const tab = activeTab.value;
  const entry = ctxMenu.value?.entry;
  closeCtxMenu();
  if (!tab || !tab.hostId) return;
  // 空白处右键：以当前目录为起始目录；条目右键：以该子目录为起始目录
  // joinPath 产出 `/` 风格路径：本地 Win32 路径 Rust 接受；SSH 远端多为 POSIX 路径同样适用
  const dir = entry ? joinPath(currentPath.value, entry.name) : currentPath.value;
  if (!dir) return;
  pane.openTerminalForHost({
    id: tab.hostId,
    name: tab.title.replace(/^\d+\.\s*/, ""),
    shell: tab.shell,
    ssh: tab.ssh,
    cwd: dir,
  });
}

/** 菜单项：新建目录（复用按钮实现） */
function mkdirFromMenu() {
  closeCtxMenu();
  void mkdir();
}

/** 菜单项：上传文件（复用按钮实现，打开文件选择框） */
function uploadFromMenu() {
  closeCtxMenu();
  upload();
}

/** 菜单项：刷新列表 */
function refreshFromMenu() {
  closeCtxMenu();
  void refresh();
}

/**
 * 「系统右键菜单」子菜单：hover 延时展开，视觉与操作都像系统菜单的二级菜单。
 *
 * state：
 * - systemMenuOpen 防重入——TrackPopupMenu 是系统级模态，IPC 未返回前再次 hover / 点击
 *   不能重复弹菜单；同时给菜单项加 .open 高亮，表示子菜单已展开。
 * - systemMenuTimer 存 hover 延时句柄，鼠标快速划过时取消，避免误弹（对齐系统二级菜单手感）。
 * - 弹出锚点取菜单项 DOM 的 right/top：原生菜单要贴着菜单项右侧展开，而不是原来右键的位置。
 */
const systemMenuOpen = ref(false);
let systemMenuTimer: ReturnType<typeof setTimeout> | null = null;

/** 取消尚未触发的 hover 延时；已弹出的菜单由系统自己管理，这里不干预 */
function cancelSystemMenu() {
  if (systemMenuTimer !== null) {
    clearTimeout(systemMenuTimer);
    systemMenuTimer = null;
  }
}

/** 真正弹出系统菜单：x/y 是菜单项右边缘 / 顶部的 CSS 坐标，Rust 内部换算成屏幕坐标 */
function showSystemMenu(rawX: number, rawY: number) {
  if (systemMenuOpen.value) return;
  const target = ctxMenu.value?.entry
    ? joinPath(currentPath.value, ctxMenu.value.entry.name)
    : currentPath.value;
  if (!target || isRemote.value || !isWindowsHost) return;
  // getBoundingClientRect 返回浮点数，而 Rust 命令参数是 i32，Tauri 对浮点会拒绝反序列化；
  // 在入口统一取整，覆盖 hover 与点击两个调用点。
  const x = Math.round(rawX);
  const y = Math.round(rawY);
  systemMenuOpen.value = true;
  // 保留本层的菜单状态：系统菜单是独立模态窗口，用户点它时不会触发本层的 pointerdown，
  // 但 Esc / 点空白会在 onCtxGlobal* 里关掉本层，届时由 finally 复位标志。
  void invoke("show_system_context_menu", { path: target, x, y })
    .then(() => refresh()) // 原生菜单里的删除 / 重命名不经过面板，必须刷新避免界面与磁盘不一致
    .catch((err) => { error.value = String(err); })
    .finally(() => {
      systemMenuOpen.value = false;
      closeCtxMenu(); // 系统菜单关闭后整层收起（与系统二级菜单一致），也避免菜单指向已删除的条目
    });
}

/** hover / 键盘 focus：延时展开（对齐 Windows 二级菜单约 200ms 的等待手感） */
function scheduleSystemMenu(e: Event) {
  if (systemMenuOpen.value) return;
  const el = e.currentTarget as HTMLElement;
  const rect = el.getBoundingClientRect();
  // 原生菜单左上角对齐菜单项右上角，向右展开形成父子层级
  const x = rect.right - 2;
  const y = rect.top - 2;
  cancelSystemMenu();
  systemMenuTimer = setTimeout(() => {
    systemMenuTimer = null;
    showSystemMenu(x, y);
  }, 200);
}

/** 点击菜单项：立即展开（无鼠标时键盘 Enter / Space 也走这里） */
function openSystemMenuAtPointer(e: Event) {
  cancelSystemMenu();
  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
  showSystemMenu(rect.right - 2, rect.top - 2);
}

/** 全局监听：点菜单外部 / Esc 关闭；捕获阶段监听，但要放行菜单内部点击（否则菜单项 click 落空） */
function onCtxGlobalPointerDown(e: PointerEvent) {
  const node = e.target instanceof Node ? e.target : null;
  if (node && ctxMenuEl.value?.contains(node)) return;
  if (node && moreMenuEl.value?.contains(node)) return;
  if (node && moreBtnEl.value?.contains(node)) {
    // 点三个点按钮：菜单开关交给它的 click 处理，这里只收起右键菜单
    closeCtxMenu();
    return;
  }
  closeCtxMenu();
  closeMoreMenu();
}
function onCtxGlobalKeyDown(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  closeCtxMenu();
  closeMoreMenu();
}

</script>

<!-- 与连接管理共享 .sp-head / .sp-item / .sp-tool 等 VSCode 树风格（scoped 保证不泄漏） -->
<style scoped src="./side-panel-shared.css"></style>

<style scoped>
/* 外层不 padding：让工具条/列表贴齐侧栏边缘，与 SessionPanel 一致 */
.sftp-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow: hidden;
  box-sizing: border-box;
}
/* 顶部工具条：左侧路径输入框 + 右侧图标按钮；外层侧栏已有「文件管理」标题，故此处不再重复 */
.sftp-toolbar {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 4px 8px 4px 10px;
  border-bottom: 1px solid var(--border);
}
/* 路径输入框：底横线风格（Material 风），无方正外框；聚焦时横线变 accent 色并加粗 */
.sftp-path-input {
  flex: 1;
  min-width: 0;
  height: 26px;
  padding: 2px 2px 3px;
  background: transparent;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  color: var(--fg);
  font-family: inherit;
  font-size: calc(var(--ui-font-size) - 1px);
  outline: none;
  user-select: text;
  transition: border-color 0.15s ease, border-width 0.15s ease;
}
.sftp-path-input:focus {
  border-bottom: 2px solid var(--accent);
  padding-bottom: 2px; /* 补偿加粗 1px，避免聚焦时文字上跳 */
}
.sftp-path-input::placeholder {
  color: var(--fg-dim);
  opacity: 0.7;
}
.sftp-path-input:disabled {
  opacity: 0.45;
  border-bottom-style: dashed;
}
/* 右侧图标按钮组：上级 / 刷新 / 更多操作 */
.sftp-toolbar-tools {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 2px;
}
/* 列表占满剩余高度；纵向滚动即可，行不再撑宽出横向滚动条。
   覆盖 .sp-list（side-panel-shared）的 padding-top: 2px —— sticky header 需要真正贴顶，
   padding 只保留底部留白 */
.sftp-list {
  flex: 1 1 auto;
  min-height: 80px;
  overflow-y: auto;
  overflow-x: hidden;
  padding-top: 0;
}
/* 表头行：sticky 固定列表顶部（纵向滚动时不动），宽度随容器 */
.sftp-header {
  position: sticky;
  top: 0;
  z-index: 2;
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  box-sizing: border-box;
  height: 22px;
  padding: 0 12px; /* 与 .sp-item 的 12px padding 对齐 */
  background: var(--bg-panel);
  border-bottom: 1px solid var(--border);
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  font-weight: 600;
  letter-spacing: 0.04em;
  text-transform: none;
  user-select: none;
}
.sftp-h-ico { width: 16px; flex-shrink: 0; }
.sftp-h-name { flex: 1 1 80px; min-width: 60px; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.sftp-h-size { flex-shrink: 2; min-width: 0; width: 68px; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.sftp-h-mtime { flex-shrink: 3; min-width: 0; width: 118px; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

/* 行继承 .sp-item 的 26px 高 / 12px padding / hover 与选中高亮；这里只接管多列布局。
   宽度锁 100% 容器宽，各列用 text-overflow: ellipsis 截断超长内容。
   压缩优先级（侧栏变窄时）：mtime 先 → size 次 → name 最后（最重要） */
.sftp-row {
  width: 100%;
  box-sizing: border-box;
  gap: 8px;
}
/* 图标：固定 16px 不压缩 */
.sftp-row .sp-ico {
  width: 16px;
  flex-shrink: 0;
  text-align: center;
  font-size: calc(var(--ui-font-size) + 1px);
}
/* 文件名主信息：flex-basis 80px + min-width 40px，最后才被挤压，优先保留 */
.sftp-name {
  flex: 1 1 80px;
  min-width: 60px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  text-align: left;
}
/* 行内重命名输入框：继承名称列的弹性宽度，强调边框便于识别编辑态 */
.sftp-rename-input {
  padding: 0 4px;
  border: 1px solid var(--accent);
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg);
  font: inherit;
  outline: none;
  box-sizing: border-box;
}
/* 大小：flex-shrink: 2，比 mtime 晚一点压缩，可挤到 0 宽 */
.sftp-size {
  flex-shrink: 2;
  min-width: 0;
  width: 68px;
  text-align: left;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* 修改时间：flex-shrink: 3，最先被压缩让路，可挤到 0 宽 */
.sftp-mtime {
  flex-shrink: 3;
  min-width: 0;
  width: 118px;
  text-align: left;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.sftp-error {
  flex-shrink: 0;
  padding: 2px 12px;
  color: var(--danger);
  font-size: calc(var(--ui-font-size) - 2px);
  word-break: break-all;
}
/* 同步提示条：与错误行同布局，黄色区分（同步成功 / 远端被外部修改 / 停止等非错误信息） */
.sftp-notice {
  flex-shrink: 0;
  padding: 2px 12px;
  color: var(--warning);
  font-size: calc(var(--ui-font-size) - 2px);
  word-break: break-all;
}
</style>

<!-- Teleport 到 body 的菜单不在本组件 DOM 树内，样式必须非 scoped（与 PaneView 的 tab 菜单一致） -->
<style>
.sftp-ctx {
  position: fixed;
  z-index: 9999;
  min-width: 148px;
  padding: 4px 0;
  display: flex;
  flex-direction: column;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
  font-size: calc(var(--ui-font-size) - 1px);
}
.sftp-ctx .ctx-item {
  display: block;
  width: 100%;
  padding: 5px 12px;
  border: 0;
  background: transparent;
  color: var(--fg);
  font: inherit;
  text-align: left;
  cursor: default;
}
.sftp-ctx .ctx-item:hover,
.sftp-ctx .ctx-item.open {
  background: var(--accent-soft);
}
/* 禁用项（无选中条目 / 未连接会话）：灰显且不响应 hover */
.sftp-ctx .ctx-item:disabled {
  opacity: 0.4;
}
.sftp-ctx .ctx-item:disabled:hover {
  background: transparent;
}
/* 子菜单项：文字左对齐，箭头贴右边缘，暗示点击/悬停会展开下一级 */
.sftp-ctx .ctx-submenu {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
/* 「显示隐藏文件」开关行：文字左、勾选标记右（开启时显示 ✓，accent 色提示当前生效） */
.sftp-ctx .ctx-check-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
.sftp-ctx .ctx-check {
  margin-left: auto;
  color: var(--accent);
  font-weight: 600;
  line-height: 1;
}
.sftp-ctx .ctx-arrow {
  margin-left: auto;
  color: var(--fg-muted);
  font-size: 1.15em;
  line-height: 1;
}
.sftp-ctx .ctx-sep {
  height: 1px;
  margin: 4px 0;
  background: var(--border);
}
</style>
