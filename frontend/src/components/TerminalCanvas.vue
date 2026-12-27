<script setup lang="ts">
/**
 * TerminalCanvas —— 终端渲染组件（纯渲染，不持后端 Term 引用）
 *
 * 数据流（架构铁律 ③④）：
 * - 输出：订阅 Rust `session-output` event → 快照存普通变量（禁入 reactive，9.8.1）
 *   → rAF 循环检测 dirty → Canvas 2D 按游程绘制（连续同色一次 fillRect/fillText）
 * - 输入：keydown → invoke handle_input（Rust key_event_to_bytes 映射）；
 *   IME 组合输入 compositionend → invoke write_session；
 *   鼠标上报模式下点击/拖拽/滚轮 → 编码 SGR 1006（无 SGR 时 X10）经 write_session 写入 PTY
 * - 尺寸：ResizeObserver → 行列重算（变化才 debounce invoke resize_session）
 *
 * 生命周期：挂载即 create_session（幂等，后端已存在则只请求重推快照、不改尺寸），
 * 后台 tab 的会话持续存活（v-show 不销毁），符合终端 IDE「后台会话继续输出」语义。
 */
import { ref, computed, watch, onMounted, onUnmounted, nextTick } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import { registerSnapshot, dropSnapshot, getSearchHighlights, getSessionCwd, setSessionCwd, clearSessionCwd, clearHostCwd, SEARCH_HIGHLIGHT_EVENT, SEARCH_LOCATE_EVENT, SESSION_CWD_EVENT, PATH_INSERT_EVENT, PATH_DRAG_MIME, type PathInsertDetail, setPendingCwdTarget, CHAR_MARK_EVENT, addCharMarks, addMarkText, getMarkTexts, isRangeCovered, clearCharMarkColor, clearAllCharMarks, getCharMarks, getMarkedColors, lineFingerprint, addCommandSpans, removeCommandSpans, getCommandSpans, clearCommandSpans, getCommandGroups, getFoldedGroups, hasAnyFold, isGroupFolded, foldGroup, foldGroups, unfoldGroup, unfoldAllGroups, type CharMarkInput, type CommandSpan, type CommandGroup, type SearchLocateDetail } from "../stores/termRegistry";
import { usePanelStore } from "../stores/panelStore";
import { useConfigStore } from "../stores/configStore";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import { useCommandHistoryStore, shellClass, shellLabel, type HistoryEntry } from "../stores/commandHistoryStore";
import { getTheme, HIGHLIGHT_SWATCHES, swatchLabel, resolveRuleColor, type ThemePreset } from "../theme/theme";
import { HL_KINDS, HL_RULE_BASE, LINK_KIND_URL, getContentRuleColors, getContentSegments, getWrappedContentSegments, getTerminalLinks, getWrappedTerminalLinks, getWrappedTerminalLinkSpan, getWrappedTerminalLinkTarget, dropContentHighlightCache, dropTerminalLinkCache, type ContentKind } from "../lib/contentHighlight";
import { comboMatches } from "../lib/shortcuts";
import { requestPanelFocus } from "../lib/panelFocus";
import { buildSearchUrl, engineName, isValidSearchUrl, normalizeSearchQuery } from "../lib/externalSearch";
import { ct, setTraceSession, markCursorIssue, dumpCursorTrace } from "../lib/cursorTrace";
import { useAiStore } from "../stores/aiStore";
import { useGitAiStore } from "../stores/gitAiStore";
import { useSshKeysStore, type CredentialMeta } from "../stores/sshKeysStore";
import { nf, NERD } from "../theme/nerdIcons";
import { t } from "../lib/i18n";

/** 后端 password-prompt 事件载荷（字段与 Rust 侧结构体一致，snake_case） */
interface PasswordPromptPayload {
  session_id: string;
  /** 命中提示的光标行文本；空串表示提示结束 */
  prompt: string;
}

/** 补全引擎类型（与 Rust `completion::CompletionKind` 的 camelCase 序列化一致） */
type CompletionKind = "dir" | "file" | "command" | "subcommand" | "arg";
type CompletionSource = "local" | "cache" | "remote" | "fallback";

/** 单条补全候选（与 Rust `CompletionCandidate` 一一对应） */
interface CompletionCandidate {
  value: string;
  display: string;
  kind: CompletionKind;
  isDir: boolean;
  hidden: boolean;
  score: number;
  source: string;
  path: string;
  detail: string | null;
}

/** 补全请求（与 Rust `CompletionRequest` 一一对应） */
interface CompletionRequest {
  sessionId: string;
  line: string;
  cursor: number;
  isRemote: boolean;
  hostId: string;
  shell: string;
  cwd: string;
  requestId: number;
}

/** 补全响应（与 Rust `CompletionResponse` 一一对应） */
interface CompletionResponse {
  requestId: number;
  sessionId: string;
  kind: CompletionKind;
  candidates: CompletionCandidate[];
  commonPrefix: string;
  directComplete: boolean;
  source: CompletionSource;
  degraded: boolean;
  loading: boolean;
  tokenStart: number;
  tokenEnd: number;
}

/** 补全增量事件载荷（与 Rust `CompletionUpdate` 一一对应） */
interface CompletionUpdate {
  requestId: number;
  sessionId: string;
  kind: CompletionKind;
  candidates: CompletionCandidate[];
  commonPrefix: string;
  source: CompletionSource;
  degraded: boolean;
  loading: boolean;
  tokenStart: number;
  tokenEnd: number;
  append: boolean;
}

/** 运行平台：Windows 上进程 cwd 的读取规则与 Unix 不同（见 resolveCdBase） */
const IS_WIN = typeof navigator !== "undefined" && /win/i.test(navigator.platform);

const props = defineProps<{
  /** 关联的后端会话 id（= TermTab.sessionId）；群发视图 tab 不渲染本组件，故允许缺省 */
  sessionId?: string;
  /** 是否为当前显示的 tab（决定键盘捕获与聚焦） */
  active: boolean;
  /** shell 种类（"powershell"/"cmd"/…），本地环境主机必有；透传给 create_session 启动正确 shell */
  shell?: string;
  /** 本地 shell 起始工作目录（资源管理器右键「用 MyTermBuddy 打开」传入），缺省用 shell 默认目录 */
  cwd?: string;
  /** 归属主机 id（如 `local-powershell`），透传给 create_session 以登记会话到对应主机 */
  hostId?: string;
  /** 会话展示名（如 `1. PowerShell`），透传给 create_session 写入 SessionManager */
  sessionName?: string;
  /** SSH 连接信息：存在时为 SSH 会话，挂载时调 create_ssh_session 而非 create_session */
  ssh?: {
    host: string;
    port: number;
    user: string;
    password: string;
    group: string;
    displayName: string;
    /** 密钥库密钥 id（与 keyData 二选一） */
    keyId?: string;
    /** 凭据对 id（秘钥库 credentials）：非空时后端从加密存储取密码，前端不持明文 */
    credentialId?: string;
    /** 内联私钥内容 */
    keyData?: string;
    /** 私钥口令（可选） */
    keyPassphrase?: string;
    /** 是否启用 X11 转发（来自主机配置） */
    x11Forwarding?: boolean;
    /** 本地 X Server DISPLAY（仅回环地址允许） */
    x11Display?: string;
    /** X11 认证 cookie（敏感，仅本次连接使用） */
    x11Cookie?: string;
  };
  /** SSH 会话已断开（远程主动断线 / 连接失败）：tab 保留展示冻结画面并弹断开遮罩；
   *  重新激活本 tab（active 变 true）时自动按原参数重连（rebindSession 换绑新会话）。
   *  本地 shell 无此状态。 */
  disconnected?: boolean;
  /** 最近一次 SSH 连接失败原因（后端 ssh-connect-error）：断线遮罩上展示，便于自助排查 */
  sshError?: string;
}>();

// ===== Rust 快照结构（字段名与 serde 序列化对齐，snake_case） =====
interface RunSnapshot {
  fg: number;
  bg: number;
  flags: number;
  text: string;
}
interface LineSnapshot {
  row: number;
  runs: RunSnapshot[];
  /** 绝对内容行号（1-based，与搜索一致） */
  line_no: number;
  /** 本行是否因行宽自动折到下一行（后端 alacritty WRAPLINE），内容着色按折行链拼逻辑行 */
  wrapped: boolean;
  /** 该行内容到达时间（毫秒，Unix epoch；0=无） */
  timestamp: number;
}
interface TermSnapshot {
  session_id: string;
  cols: number;
  rows: number;
  cursor_x: number;
  /** 实时底部 grid 坐标系的光标行；屏上行 y = cursor_y + display_offset */
  cursor_y: number;
  /** 当前向上滚动行数（0=实时底部），前端滚动条定位 */
  display_offset: number;
  /** 回看历史实际行数（0=无历史不显示滚动条） */
  history_rows: number;
  /** 是否处于 alt-screen（top/vim/less 等）；前端据此隐藏行号/时间 */
  is_alt: boolean;
  /** 鼠标上报模式位（与 Rust 端对齐）：bit0=开启, bit1=SGR1006, bit2=拖拽1002, bit3=任意移动1003, bit4=UTF8 不支持 */
  mouse_mode: number;
  /** 清屏代次（与 Rust TermSnapshot.clear_seq 对齐）：变化时清理按旧行号登记的标记 */
  clear_seq: number;
  lines: LineSnapshot[];
}

/** 鼠标上报模式位（与 Rust TermSnapshot.mouse_mode 对齐） */
const MOUSE_REPORT_ENABLED = 1;
const MOUSE_SGR = 2;
const MOUSE_DRAG = 4;
const MOUSE_MOTION = 8;
const MOUSE_UTF8 = 16;

// ===== 渲染常量（Catppuccin Mocha 调色板，与全局主题一致） =====
// 字体族首选本地打包的 "AdwaitaMono Nerd Font"（见 src/nerd-font.css 的 @font-face），
// 随应用分发，换机器无需安装额外字体即可看到图标字形与一致字形。
// 链尾与 --nerd-font 保持一致：该字体不含 CJK，汉字回退到系统 UI 中文字体（仅按名引用）。
const FONT_FAMILY = '"AdwaitaMono Nerd Font", "JetBrainsMono Nerd Font", "FiraCode Nerd Font", "Cascadia Code", "Cascadia Mono", Consolas, "Courier New", "Microsoft YaHei UI", "Microsoft YaHei", monospace';
/** 终端字号（css px）：初始值取自 config.yaml，运行时可被 Ctrl+滚轮 / Ctrl+± 临时缩放 */
const cfg = useConfigStore();
const pane = usePaneStore(); // SSH 断线重连：rebindSession 给 tab 换绑新会话 id
const sessionStore = useSessionStore(); // 连接失败时把主机状态从「连接中」收敛回未连接
const ai = useAiStore();
/** git commit 回车时的 AI 辅助气泡（拦截/直接执行由该 store 决定） */
const gitAi = useGitAiStore();
/** AI 模式是否作用于本终端：只有目标会话在画布内绘制 AI 提示符行与状态区 */
const aiActive = computed(
  () => ai.visible && !props.disconnected && ai.targetSessionId === props.sessionId,
);
let fontPx = Math.max(8, Math.min(40, cfg.config.terminalFontSize)) || 14;
/** 终端字号的响应式镜像：cellW/cellH/fontPx 本身是 let，不触发 Vue 重渲；
 *  幽灵文字提示的 DOM 样式（字号/字距）需随缩放实时更新，故用 ref 镜像。 */
const termFontPx = ref(fontPx);
const termGlyphSpacing = ref(0);
const FONT_MIN = 8;
const FONT_MAX = 40;
const ZOOM_STEP = 1; // Ctrl+± 单步缩放像素
let FONT = `${fontPx}px ${FONT_FAMILY}`;
/** 以下颜色均由当前主题动态赋值（applyTermPalette），不能用 const 固定为 Mocha */
let DEFAULT_FG = getTheme(cfg.config.theme).term.fg;
let DEFAULT_BG = getTheme(cfg.config.theme).term.bg;
let CURSOR_COLOR = getTheme(cfg.config.theme).term.cursor;
let SELECTION_COLOR = getTheme(cfg.config.theme).term.selection;
/** gutter 行号色（取主题的弱化前景，避免抢眼） */
let GUTTER_LN_COLOR = getTheme(cfg.config.theme).ui.fgSubtle;
/** 右侧滚动条宽度（与 draw() 中胶囊滚动条绘制一致） */
const SCROLLBAR_W = 10;
/** 自动折行标识与正文 / 滚动条之间的最小间隙（px） */
const WRAP_MARK_GAP_PX = 2;
/** gutter 时间色（稍亮于行号以可辨识） */
let GUTTER_TS_COLOR = getTheme(cfg.config.theme).ui.fgMuted;
/** 滚动条描边色（读 CSS 变量 --border-strong，主题切换时刷新；缓存避免每帧 getComputedStyle） */
let SCROLLBAR_COLOR = getComputedStyle(document.documentElement).getPropertyValue("--border-strong").trim() || "#45475a";
/** 链接 Ctrl+悬停下划线色（取主题强调色，随主题刷新） */
let LINK_HOVER_COLOR = getTheme(cfg.config.theme).ui.accent;
/** AI 模式配色：提示符行/状态区在画布内绘制，颜色随主题刷新（见 applyTermPalette） */
let AI_ACCENT = getTheme(cfg.config.theme).ui.accent;
let AI_DIM = getTheme(cfg.config.theme).ui.fgMuted;
let AI_FAINT = getTheme(cfg.config.theme).ui.fgSubtle;
let AI_DANGER = getTheme(cfg.config.theme).ui.danger;
/** 提示符行底色 / 状态区底色 / 选中候选底色（accent 与终端底色按比例混合，避免透明叠色） */
let AI_ROW_BG = getTheme(cfg.config.theme).term.bg;
let AI_PANEL_BG = getTheme(cfg.config.theme).term.bg;
let AI_CAND_BG = getTheme(cfg.config.theme).term.bg;
/** 折叠箭头/收拢提示行颜色：描边取侧栏主机列表箭头同色 fgDim，提示文字用 fgMuted（绘制首帧前已由主题初始化） */
let FOLD_MARK_FG = getTheme(cfg.config.theme).ui.fgDim;
let FOLD_BAR_FG = getTheme(cfg.config.theme).ui.fgMuted;
/** gutter 时间固定位数（HH:MM:SS = 8 字符） */
const TIME_CHARS = 8;
/** gutter 占用字符宽（含行号/时间区与右留白）；未开启任何增强返回 0；行号宽度由 lnWidth 动态给定 */
const gutterChars = (showLn: boolean, showTs: boolean, lnWidth: number): number => {
  if (!showLn && !showTs) return 0;
  let chars = 0;
  if (showTs) chars += TIME_CHARS + 2; // 最左侧时间：[HH:MM:SS] = 8 数字 + 2 方括号
  if (showTs && showLn) chars += 1; // 时间↔行号的 1 空格分隔
  if (showLn) chars += lnWidth;
  return chars + 1; // 右留白 1 格
};
/** 毫秒时间戳 → HH:MM:SS（本地时间；0 视为无时间） */
const fmtTime = (ms: number): string => {
  if (!ms) return "";
  const d = new Date(ms);
  const p = (n: number) => n.toString().padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
};
/** ANSI 16 色（0-15），16-231 色立方 / 232-255 灰阶按 xterm 公式现算；色板随主题刷新 */
let ANSI16 = getTheme(cfg.config.theme).term.ansi16;
const CUBE_STEPS = [0, 95, 135, 175, 215, 255];

/** 调色板索引 → CSS 颜色（256 色扩展） */
const palette = (idx: number): string => {
  if (idx < 16) return ANSI16[idx];
  if (idx < 232) {
    const i = idx - 16;
    const v = (n: number) => CUBE_STEPS[n];
    return `rgb(${v(Math.floor(i / 36))},${v(Math.floor((i % 36) / 6))},${v(i % 6)})`;
  }
  const gray = 8 + (idx - 232) * 10;
  return `rgb(${gray},${gray},${gray})`;
};

/** 快照颜色 id → CSS 颜色（约定见 Rust terminal/mod.rs 模块头） */
const resolveColor = (id: number): string => {
  if (id === 0) return DEFAULT_FG;
  if (id === 1) return DEFAULT_BG;
  if (id >= 0xff000000) return `#${(id & 0xffffff).toString(16).padStart(6, "0")}`;
  return palette(id - 2);
};

/** CJK/全角宽字符判定（advance 占 2 格） */
const isWide = (code: number): boolean =>
  (code >= 0x1100 && code <= 0x115f) ||
  (code >= 0x2e80 && code <= 0xa4cf) ||
  (code >= 0xac00 && code <= 0xd7a3) ||
  (code >= 0xf900 && code <= 0xfaff) ||
  (code >= 0xfe30 && code <= 0xfe6f) ||
  (code >= 0xff00 && code <= 0xff60) ||
  (code >= 0xffe0 && code <= 0xffe6) ||
  (code >= 0x20000 && code <= 0x3fffd);

/** #rrggbb → rgba()，用于把主题 warning 色转成画布可叠加的半透明色 */
const hexToRgba = (hex: string, alpha: number): string => {
  const n = Number.parseInt(hex.replace("#", ""), 16);
  if (!Number.isFinite(n)) return `rgba(249, 226, 175, ${alpha})`;
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${alpha})`;
};
/** 两个 #rrggbb 按 t 混合（t=0 取 bg，t=1 取 fg），用于 AI 行/状态区的实底色 */
const mixHex = (fg: string, bg: string, t: number): string => {
  const a = Number.parseInt(fg.replace("#", ""), 16);
  const b = Number.parseInt(bg.replace("#", ""), 16);
  if (!Number.isFinite(a) || !Number.isFinite(b)) return bg;
  const ch = (shift: number) => Math.round(((a >> shift) & 255) * t + ((b >> shift) & 255) * (1 - t));
  return `rgb(${ch(16)}, ${ch(8)}, ${ch(0)})`;
};
/** 搜索命中色：淡色画全部匹配、更亮画当前跳转项；随主题刷新（Canvas 读不到 CSS 变量） */
let SEARCH_MATCH_COLOR = hexToRgba(getTheme(cfg.config.theme).ui.warning, 0.32);
let SEARCH_ACTIVE_COLOR = hexToRgba(getTheme(cfg.config.theme).ui.warning, 0.72);
/** 字符高亮色：HIGHLIGHT_SWATCHES 是固定 hex 不随主题变，模块加载时转一次 rgba，draw 热路径零字符串分配 */
const MARK_FILL: ReadonlyMap<string, string> = new Map(
  HIGHLIGHT_SWATCHES.map((c) => [c.hex.toLowerCase(), hexToRgba(c.hex, 0.38)]),
);
/** 颜色 hex → 显示名（右键已用色芯片展示用，随界面语言切换） */
const markLabel = (hex: string): string => {
  const swatch = HIGHLIGHT_SWATCHES.find((c) => c.hex.toLowerCase() === hex.toLowerCase());
  return swatch ? swatchLabel(swatch) : t("term.highlight.fallbackLabel");
};

/** 字符索引 → 显示列：宽字符占 2 列，与 drawRun 的 advance 规则一致 */
const charIndexToCol = (text: string, index: number): number => {
  let col = 0;
  let i = 0;
  for (const ch of text) {
    if (i >= index) break;
    i += ch.length; // JS 字符串索引按 UTF-16 单元计，代理对占 2
    col += isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
  }
  return col;
};

// ===== 内容智能配色（日志级别 / 数字 / 时间戳 / IP / 路径的语义着色） =====
// 片段由 lib/contentHighlight 按行匹配并缓存，这里只负责「颜色槽位 → 主题色」与绘制。
// 仅改显示颜色，不改快照文本：复制、搜索、选区均不受影响。

/** 内置类别的主题色，下标同 contentHighlight.HL_KINDS；随主题刷新（applyTermPalette） */
let contentKindColors: string[] = [];
/** 自定义规则的颜色（已按主题明暗解析为 CSS 色），下标 = 颜色槽位 - HL_RULE_BASE */
let contentRuleColors: string[] = [];

/** 内置类别 → 主题色：全部取主题语义色与终端 16 色板，深浅主题各自适配 */
const contentKindColor = (t: ThemePreset, kind: ContentKind): string => {
  switch (kind) {
    case "error":
      return t.ui.danger;
    case "warn":
      return t.ui.warning;
    case "info":
      return t.ui.success;
    case "debug":
      return t.ui.fgDim;
    // 数字取「强调色 ∕ 前景色」的中间调：亮度与正文相近保证可读，色相拉开以便一眼区分
    case "number":
      return mixHex(t.ui.accent, t.term.fg, 0.5);
    case "timestamp":
      return t.ui.accent;
    case "ip":
      return t.term.ansi16[5];
    case "path":
      return t.term.ansi16[6];
  }
};

/** 刷新自定义规则颜色（规则列表或主题明暗变化时调用；色板名在此解析成 CSS 色） */
const refreshContentRuleColors = (): void => {
  const mode = getTheme(cfg.config.theme).mode;
  contentRuleColors = getContentRuleColors().map((c) => resolveRuleColor(c, mode) ?? DEFAULT_FG);
};

/** 片段颜色槽位 → CSS 色 */
const contentColorOf = (slot: number): string =>
  slot < HL_RULE_BASE ? contentKindColors[slot] : (contentRuleColors[slot - HL_RULE_BASE] ?? DEFAULT_FG);

// ===== 组件状态（快照/度量均为普通变量，禁入 Vue 响应式） =====
const panel = usePanelStore();
const canvasEl = ref<HTMLCanvasElement | null>(null);
/** IME 承载层：Canvas 不可编辑，输入法（中文/日文）无法在画布上启动组字，
 *  用一个透明 textarea 持有键盘焦点并接收 composition 事件 */
const imeEl = ref<HTMLTextAreaElement | null>(null);
/** 行号最小宽度（右对齐） */
const LINE_NO_MIN = 2;
/** 后端 rows 的 clamp 上限（session/mod.rs：rows 2..=200），用于估算行号上界 */
const LINE_NO_MAX_ROWS = 200;
/** 当前行号显示宽度：会话创建时按「回滚上限 + 最大可见行数」一次性预留，会话内不再变化。
 *  不能在输出过程中随最大行号变宽：gutter 变宽会缩小 cols 并触发 resize_session，
 *  ConPTY reflow + readline 重画会在命令输出中途留下空白行/重复提示符
 *  （实测：开启行号后，行号从 99 跨到 100 的那一帧必现）。 */
let lineNoWidth = LINE_NO_MIN;
/** 按当前会话的回滚上限计算行号宽度（line_no 最大 ≈ history_rows + rows） */
const computeLineNoWidth = () => {
  const maxLines = Math.max(0, cfg.config.scrollbackLines) + LINE_NO_MAX_ROWS;
  return Math.max(LINE_NO_MIN, String(maxLines).length);
};
const bodyEl = ref<HTMLElement | null>(null);

let unlisten: UnlistenFn | null = null;
/** 密码提示事件的反注册句柄（session-output 之外独立订阅） */
let unlistenPassword: UnlistenFn | null = null;
/** 补全引擎 `completion-updated` 事件监听（远程缓存秒回后的回源流式刷新） */
let unlistenCompletion: UnlistenFn | null = null;
let disposed = false;
let snapshot: TermSnapshot | null = null;
/** 最近一次已处理的清屏代次（与后端 TermSnapshot.clear_seq 对齐） */
let lastClearSeq = 0;
let dirty = false;
/** 光标闪烁当前是否可见 + 上次翻转时间（仅实时区闪烁） */
let blinkOn = true;
let lastBlinkToggle = 0;
let raf = 0;
let ctx: CanvasRenderingContext2D | null = null;
let dpr = 1;
/** cell 度量（css 像素） */
let cellW = 8;
let cellH = 16;
/** 每个字符需补的字距（css px）：让 fillText 的真实推进对齐整数 cellW 网格；不支持时为 0 */
let glyphSpacing = 0;
/** 当前行列数（决定 PTY 尺寸） */
let cols = 0;
let rows = 0;
/** 滚轮累积滚动行数（rAF 每帧合并成一次 invoke，避免高频 IPC） */
let pendingScroll = 0;
/** 滚动条拖拽中（mousedown 起至 mouseup） */
let draggingScrollbar = false;
/** 自绘滚动条的动画状态：用 rAF 每帧平滑插值 alpha，避免状态跳变 */
const scrollbar = {
  lastTouch: 0 as number, // 最近一次滚动触发时间戳
  alpha: 0.55 as number, // 当前亮度（每帧插值向 target）
};
/** 会话创建请求是否已发出（首帧拿到有效尺寸才 create） */
let createRequested = false;
/** 最近一次 onMounted 的时间戳：重挂载后短时间内抑制 resize_session，避免瞬态尺寸抖动
 * （ResizeObserver 首回调后的二次回调、字体/布局未稳）给 gitbash 发 SIGWINCH 导致其光标错位
 * （见 src/session/local.rs 注释）。真实拖拽 / 窗口缩放发生在该窗口之后，正常发。 */
let mountedAt = 0;

// ===== 启动/连接提示遮罩 =====
// WSL 冷启动 / SSH 连接：立即显示，避免数秒无输出的黑屏被误判「不好用」；
// 本地 shell 通常瞬时启动：延迟 300ms 仍无输出才显示，避免每次开 tab 闪一下遮罩；
// 超过 2s 仍无提示符时追加排查提示（常见原因：shell rc 里的 conda/nvm 等初始化脚本耗时）。
const showStarting = ref(false);
/** 本地 shell 启动慢：把提示文案切换为「检查 rc 初始化脚本」 */
const slowShell = ref(false);
let startHideTimer: ReturnType<typeof setTimeout> | null = null;
let localStartTimer: ReturnType<typeof setTimeout> | null = null;
let slowHintTimer: ReturnType<typeof setTimeout> | null = null;
/** 本次会话是否已收到含真实文本的输出（shell 提示符等）；收到后不再弹启动提示 */
let gotFirstContent = false;
const isWslShell = () => !!props.shell && props.shell.startsWith("wsl-");
/** WSL / SSH：启动即需要提示（可能数秒无输出）；本地 shell 交给延迟定时器判断 */
const shouldShowStarting = () => isWslShell() || !!props.ssh;
const startingTitle = computed(() => {
  if (isWslShell()) return t("term.starting.wsl");
  if (props.ssh) return t("term.starting.ssh");
  return t("term.starting.local");
});
const startingSub = computed(() => {
  if (isWslShell()) return t("term.starting.wslSub");
  if (props.ssh) return t("term.starting.sshSub");
  return slowShell.value ? t("term.starting.slowSub") : t("term.starting.promptSub");
});
/** 清掉全部启动提示定时器（收到输出 / 断开 / 卸载时调用） */
const clearStartTimers = () => {
  if (startHideTimer) {
    clearTimeout(startHideTimer);
    startHideTimer = null;
  }
  if (localStartTimer) {
    clearTimeout(localStartTimer);
    localStartTimer = null;
  }
  if (slowHintTimer) {
    clearTimeout(slowHintTimer);
    slowHintTimer = null;
  }
};
/** 收起提示（收到首个真实输出 / 兜底超时都会调用） */
const hideStarting = () => {
  clearStartTimers();
  slowShell.value = false;
  showStarting.value = false;
};
/** 立即显示启动提示，并挂 30s 兜底，避免任何异常下遮罩永久残留 */
const showStartingNow = () => {
  if (showStarting.value) return;
  showStarting.value = true;
  if (startHideTimer) clearTimeout(startHideTimer);
  startHideTimer = setTimeout(hideStarting, 30000);
};
/** 本地 shell 的延迟提示：300ms 仍无输出才显示；再过 2s 仍无输出则切换为 rc 排查提示 */
const armLocalStartHint = () => {
  if (localStartTimer || showStarting.value) return;
  localStartTimer = setTimeout(() => {
    localStartTimer = null;
    if (disposed || gotFirstContent) return; // 已出提示符：不打扰
    slowShell.value = false;
    showStartingNow();
    slowHintTimer = setTimeout(() => {
      slowHintTimer = null;
      if (!gotFirstContent && showStarting.value) slowShell.value = true;
    }, 2000);
  }, 300);
};
/** 快照是否含任意可见文本：PTY 真正开始出内容（如 shell 提示符）才算「启动完成」，
 * 而非 term_task 每 16ms 推送的空 grid 首帧。 */
const snapshotHasContent = (s: TermSnapshot): boolean => {
  for (const line of s.lines) {
    for (const run of line.runs) {
      if (run.text && run.text.trim().length > 0) return true;
    }
  }
  return false;
};
let resizeTimer: ReturnType<typeof setTimeout> | null = null;
/** 已下发、等待后端生效的 resize 尺寸：后端快照追平前同尺寸不重复下发。
 *  ConPTY 重绘较慢时，若每 80ms 都因快照尺寸尚未更新而重发 resize_session，
 *  Git Bash 会被连续 SIGWINCH 反复重排，正是光标错位的高危来源。
 *  `at` 为下发时间：超过 1s 仍未追平则允许重发，避免请求丢失后永久卡在旧尺寸。 */
let pendingResize: { cols: number; rows: number; at: number } | null = null;
let resizeObserver: ResizeObserver | null = null;
/** 文本选择：sr/er 为绝对内容行号 line_no（1-based 内容顺序号，输出滚动与手动滚动都保持稳定，
 *  高亮始终粘原内容）；sc/ec 为显示列。null=无选区。普通变量，禁入响应式 */
/** 选区：column=true 为列（矩形块）选择，每行固定取 [c0,c1) 而非流式首尾行 */
let selection:
  | { sr: number; sc: number; er: number; ec: number; column?: boolean }
  | null = null;
/** 拖拽选择进行中（mousedown 起、mouseup 止）；与滚动条拖拽互斥 */
let selecting = false;
/** 拖拽选择时鼠标的最新 clientY（window 级监听，可超出画布）；供 loop 判断出界自动滚屏 */
let dragClientY = 0;
/** 鼠标上报：当前按下的按钮（0/1/2），null=未按下；窗口级 mouseup 保证释放一定能发出 */
let mouseReportButton: number | null = null;
/** 鼠标上报：按下瞬间的修饰键位（SGR Cb 高 3 位），释放时沿用 */
let mouseReportMods = 0;
/** 鼠标上报：已上报的最后一格，按 cell 去重，避免 1003 模式下高频 mousemove 冲垮 PTY */
let lastMouseCell: { col: number; row: number } | null = null;
/** 右键已被鼠标上报吞掉：紧随的 contextmenu 不再弹自绘菜单 */
let suppressContextMenu = false;

// ===== 终端链接 Ctrl+悬停状态（普通变量，禁入响应式；mousemove 热路径零对象分配） =====
/** 最近一次指针 client 坐标与所在目标（只有落在画布自身才参与链接命中） */
let hoverPointerX = 0;
let hoverPointerY = 0;
let hoverPointerKnown = false;
let hoverPointerOnCanvas = false;
/** 当前 Ctrl 是否按下（由指针事件与 window 键盘捕获共同维护） */
let ctrlHeld = false;
/** 当前悬停命中的链接：chainRows=0 表示无；坐标按整条折行链记录（起始行号 + 全局显示列 [G0,G1)），
 *  悬停/重绘时据此把同一链接在折行各物理行上的片段一起画下划线（折行链视为一个整体） */
let hoverLinkStartNo = 0;
let hoverLinkRows = 0;
let hoverLinkG0 = 0;
let hoverLinkG1 = 0;
let hoverLinkKind = 0;

/** 仅清除悬停链接视觉状态（恢复 CSS 光标并标脏）；不依赖后续定义的交互判定，供几何重算等早期路径使用 */
const clearHoverVisual = (): void => {
  if (hoverLinkRows === 0) return;
  hoverLinkStartNo = 0;
  hoverLinkRows = 0;
  hoverLinkG0 = 0;
  hoverLinkG1 = 0;
  hoverLinkKind = 0;
  const c = canvasEl.value;
  if (c && c.style.cursor) c.style.cursor = "";
  dirty = true;
};

// ===== 会话创建 / 尺寸同步 =====

/**
 * 创建/重挂载会话。
 * `sizeOverride` 用于隐藏 tab：此时量不到真实几何，用通行默认 80x24 先把会话建起来
 * （后端 register 后侧栏才能显示该主机），**但不写入本地 cols/rows**——否则切到该 tab
 * 时会把占位几何当成真值，触发一次无意义的 resize（Git Bash 会因 SIGWINCH 重排光标）。
 */
const requestCreate = (sizeOverride?: { cols: number; rows: number }) => {
  const c = sizeOverride?.cols ?? cols;
  const r = sizeOverride?.rows ?? rows;
  if (createRequested || c < 2 || r < 2) return;
  if (!props.sessionId) return;
  createRequested = true;
  gotFirstContent = false;
  // WSL / SSH 立即弹提示；本地 shell 延迟 300ms，仅在迟迟没有输出时才提示
  if (shouldShowStarting()) showStartingNow();
  else armLocalStartHint();
  if (props.ssh) {
    // SSH 会话：密码或公钥登录远程主机。同 session_id 已存在则后端只重推快照、不改尺寸。
    const s = props.ssh;
    // 公钥认证引用（密钥库 key_id 或内联 key_data）；密码方式传 null，后端退回 password
    const publicKey = s.keyData
      ? { keyData: s.keyData, keyId: null, passphrase: s.keyPassphrase || null }
      : s.keyId
        ? { keyId: s.keyId, keyData: null, passphrase: s.keyPassphrase || null }
        : null;
    // 诊断：打印实际传给后端的主机串，便于排查连接失败（如 "不知道这样的主机" os error 11001 = host 非空但无法解析）
    console.log("[ssh] create_ssh_session →", { host: s.host, port: s.port, user: s.user, group: s.group, displayName: s.displayName, auth: publicKey ? "pubkey" : "password" });
    invoke("create_ssh_session", {
      sessionId: props.sessionId,
      hostId: props.hostId ?? props.sessionId,
      host: s.host,
      port: s.port,
      user: s.user,
      password: s.password,
      // 凭据对引用（秘钥库 credentials）：非空时后端从加密存储取密码，前端不持明文
      credentialId: s.credentialId ?? null,
      cols: c,
      rows: r,
      displayName: s.displayName,
      group: s.group,
      publicKey,
      // 文件面板「在新标签打开」可指定远端起始目录；普通 SSH tab 无 cwd 时为 null
      cwd: props.cwd ?? null,
      // X11 转发：来自主机配置；未启用时传 false + 空串，后端据此跳过
      x11Forwarding: s.x11Forwarding ?? false,
      x11Display: s.x11Display ?? null,
      x11Cookie: s.x11Cookie ?? null,
    }).catch((err) => {
      console.error("create_ssh_session failed:", err);
      // 命令级失败（凭据缺失、参数校验等）不会触发后端 session-ended：
      // 这里补齐断开态与原因展示，并把主机状态从「连接中」收敛回未连接
      const sid = props.sessionId ?? "";
      pane.setSshError(sid, String(err ?? "SSH 连接失败"));
      pane.markSessionDisconnected(sid);
      sessionStore.markHostConnectFailed(props.hostId ?? sid);
    });
  } else {
    // 本地 PTY 会话。同 session_id 已存在则后端只重推快照、不改尺寸。
    invoke("create_session", {
      sessionId: props.sessionId,
      hostId: props.hostId ?? props.sessionId,
      cols: c,
      rows: r,
      shell: props.shell ?? null,
      displayName: props.sessionName ?? props.sessionId,
      cwd: props.cwd ?? null,
    }).catch((err) => console.error("create_session failed:", err));
  }
};

// ===== SSH 断线重连 =====

/** 断开态（响应式镜像 props.disconnected，供模板遮罩与守卫使用） */
const disconnected = computed(() => props.disconnected === true);
/** 重连中标记：防止激活/点击在换绑落定前重复触发 */
let reconnecting = false;

/**
 * SSH 断线重连：让 paneStore 给本 tab 换绑全新 sessionId（tab.id 不变 → 组件不重挂载，
 * 冻结画面保留），等 props.sessionId 更新后重置 createRequested 并按原 SSH 参数重建会话。
 * 输出监听闭包实时读 props.sessionId，新会话快照自动接上；旧冻结画面被新快照覆盖。
 * 触发时机：用户点击断开遮罩（重连按钮 / 任意处），或本 tab 重新激活（watch active）。
 */
const reconnect = async () => {
  if (!disconnected.value || !props.ssh || reconnecting) return;
  const oldId = props.sessionId ?? "";
  const newId = pane.rebindSession(oldId);
  if (!newId) return;
  // 旧会话的网格已不存在：命令粗体登记与折叠状态按旧 sessionId 一并丢弃，避免残留
  if (oldId) {
    cancelFoldsForSession(oldId);
    clearCommandSpans(oldId);
    dropContentHighlightCache(oldId);
    dropTerminalLinkCache(oldId);
    hoverPointerOnCanvas = false;
    clearLinkHover();
  }
  reconnecting = true;
  try {
    await nextTick(); // paneStore 已换绑，此刻 props.sessionId 才是新 id
    // 清 createRequested 让 requestCreate 走「建会话」分支（用新 id + 当前行列）
    createRequested = false;
    hideSuggest();
    showStartingNow();
    requestCreate();
  } finally {
    reconnecting = false;
  }
};

// 断开 / 激活联动：断开瞬间收起候选与「正在启动」提示（连接失败时 starting 可能还挂着），
// 改由断开遮罩接管；只有 tab「重新被激活」（非激活 -> 激活）且处于断开态才自动重连。
// 这样远端执行 shutdown 等被动断开时，当前可见 tab 不会立刻进入「正在连接」盖住冻结画面。
let wasActive = props.active;
watch(
  () => [props.active, props.disconnected] as const,
  ([act, dead]) => {
    const becameActive = act && !wasActive;
    wasActive = act;
    if (dead) {
      hoverPointerOnCanvas = false;
      clearLinkHover();
      hideSuggest();
      hideStarting();
      // 断线进入冻结画面：自动取消折叠，让完整画面可见，重连后从干净状态开始
      if (props.sessionId) {
        cancelFoldsForSession(props.sessionId);
        dirty = true;
      }
    }
    // 断开那一刻 act 仍为 true，becameActive 为 false，保留原有画面等用户主动重连
    if (becameActive && dead) void reconnect();
  },
);

/** 尺寸变化 → 防抖后同步 PTY/Term grid（80ms：分割条拖拽中间帧不刷后端） */
const scheduleResize = () => {
  if (resizeTimer) clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => {
    resizeTimer = null;
    if (cols < 2 || rows < 2) return;
    // SSH 断开态：会话已不存在，resize 只会对死会话刷错误日志；重连后会按新行列 create
    if (props.disconnected) return;
    // 后端快照已与当前几何一致：无需再发，顺手清掉等待标记
    if (snapshot && snapshot.cols === cols && snapshot.rows === rows) {
      pendingResize = null;
      return;
    }
    // 同一尺寸已下发、后端尚未追平：1s 内不重复发，避免 SIGWINCH 风暴；
    // 超时则视为请求丢失，允许重发，防止终端永久停在旧尺寸。
    if (
      pendingResize &&
      pendingResize.cols === cols &&
      pendingResize.rows === rows &&
      performance.now() - pendingResize.at < 1000
    ) {
      return;
    }
    ct(`RESIZE_SENT cols=${cols} rows=${rows} sessionId=${props.sessionId}`);
    if (createRequested) {
      pendingResize = { cols, rows, at: performance.now() };
      invoke("resize_session", { sessionId: props.sessionId, cols, rows }).catch((err) => {
        // 请求失败要放开标记，否则后续尺寸变化会被误判为「已在处理」
        pendingResize = null;
        console.warn(`resize_session failed for ${props.sessionId}:`, err);
      });
    } else {
      pendingResize = null;
      requestCreate();
    }
  }, 80);
};

/** 重设 canvas 物理尺寸（DPR 适配）+ 重算行列；位图仅在尺寸真正变化时重设，避免每帧清空画布。
 * `sendResize`：是否允许把尺寸变化同步给后端（resize_session）。组件重挂载首帧（布局未稳，
 * 可能测到异常尺寸）与字体加载回调里传 false——会话尺寸本就一致，避免发出「毁灭性 resize」
 * 把后端 grid 临时缩到极小、光标被 clamp 偏移（独立设置页卸载重挂载时的光标错位根因）；
 * 真正的尺寸变化交给布局稳定后的 ResizeObserver 去判定。首次创建会话不受影响（始终 requestCreate）。 */
const fitCanvas = (rect: DOMRect, sendResize = true) => {
  const canvas = canvasEl.value;
  if (!canvas || !ctx) return;
  dpr = window.devicePixelRatio || 1;
  const w = Math.floor(rect.width);
  const h = Math.floor(rect.height);
  if (w < 20 || h < 20) return; // display:none（后台 tab）跳过
  // 几何重算后行列/缩放比例可能变化，旧悬停坐标与下划线落点失效：统一收起，等指针移动后重算
  hoverPointerOnCanvas = false;
  clearHoverVisual();
  // gutter（行号/时间）预留空间：开启增强时终端内容右移，cols 相应缩小，保证终端逻辑宽度稳定
  const gw = gutterChars(panel.showLineNumbers, panel.showTimestamps, lineNoWidth) * cellW;
  // 右侧预留：左侧 2 格标记区（正文右移后不能顶出画布）+ 10px 滚动条 + 1 格换行标识 + 两侧间隙。
  // 不扣的话长行最右列会画到滚动条后面，且没有空间放折行标识。
  const rightReserve = FOLD_INDENT_CELLS * cellW + SCROLLBAR_W + cellW + WRAP_MARK_GAP_PX * 2;
  // 与后端 resize_session 的 clamp 上限保持一致（session/mod.rs：cols 2..=500、rows 2..=200）。
  // 前端若算出更大的行列，后端会被静默截断，两边永远对不上 → 每 80ms 反复补发 resize，
  // ConPTY 持续重排，光标随之漂移。这里提前收敛，保证前后端计算同一组尺寸。
  const nc = Math.min(500, Math.max(2, Math.floor((w - gw - rightReserve) / cellW)));
  // 可见行数按几何估算：Ctrl+滚轮缩放改变 cellH，行数必须随之变化并经 resize_session
  // 同步给后端（若取后端快照的旧 rows，缩放后行数永远不变、底部内容被裁或留白）。
  // 位图与 CSS 严格 1:1（见下），几何估算的亚行误差只表现为底部 <1 行留白，不会拉伸失真。
  const nr = Math.min(200, Math.max(2, Math.floor(h / cellH)));
  const changed = nc !== cols || nr !== rows;
  const prevCols = cols;
  const prevRows = rows;
  cols = nc;
  rows = nr;
  // resize 会触发后端 reflow 重排历史行，折叠区间随即失效：几何变化即取消本会话折叠
  if (changed && hasAnyFold(props.sessionId ?? "")) {
    cancelFoldsForSession(props.sessionId ?? "");
  }
  dirty = true; // 物理尺寸变了必须重绘
  // 位图尺寸 = 容器 CSS 尺寸 × dpr，与 CSS width/height:100% 严格 1:1，不发生任何拉伸。
  // 不能按 rows*cellH 设高度：缩放后 cellH 变化而后端 rows 尚未同步时，两者差距会被
  // CSS 非等比拉伸/压缩 → 文字长宽比例失调 + 位图重采样虚化。底部不足 1 行的余量留白即可。
  // 仅当位图尺寸真正变化时重设 canvas.width/height（重设会清空画布），减少拖拽/最大化闪烁。
  const newW = Math.round(w * dpr);
  const newH = Math.round(h * dpr);
  if (canvas.width !== newW || canvas.height !== newH) {
    canvas.width = newW;
    canvas.height = newH;
  }
  if (changed) {
    // 首次创建会话（createRequested=false）必须发 create_session；已存在会话时，
    // 仅在允许（sendResize=true，如 ResizeObserver/窗口缩放）才发 resize_session。
    ct(
      `FIT changed cols ${prevCols}->${nc} rows ${prevRows}->${nr} w=${w} h=${h} cellH=${cellH} ` +
        `dpr=${dpr} createReq=${createRequested} send=${sendResize} sinceMount=${Math.round(performance.now() - mountedAt)}ms`,
    );
    if (!createRequested) requestCreate();
    else if (sendResize) {
      // 重挂载后短时间内（布局/字体未稳）完全抑制 resize_session：此时测到的尺寸往往是
      // 瞬态（ResizeObserver 首回调后的二次回调、bodyEl 宽度 ±1px 抖动），向后端发 SIGWINCH
      // 会让 gitbash 重排光标并错位（见 src/session/local.rs 注释）。真实拖拽 / 窗口变化发生在
      // 该时间窗之后，正常发。
      const sinceMount = performance.now() - mountedAt;
      if (sinceMount > 300) {
        ct(`RESIZE_SCHEDULE cols=${nc} rows=${nr} sinceMount=${Math.round(sinceMount)}ms`);
        scheduleResize();
      } else {
        ct(`RESIZE_SUPPRESSED cols=${nc} rows=${nr} sinceMount=${Math.round(sinceMount)}ms < 300ms`);
      }
    }
  }
};

/**
 * 按当前 fontPx 重算字体度量（cell 宽高）；FONT 同步更新供绘制使用。
 *
 * 文字由 `ctx.fillText(run.text, x, ...)` 整串绘制，浏览器按字体**真实浮点
 * advance width** 推进；而光标 / gutter / 选区按 `x + col * cellW` 整数网格定位。
 * 若 cellW 直接取 `ceil(真实字宽)`，两套基准每列相差 `cellW - 真实字宽`，
 * 误差随列号累积——实测打包的 AdwaitaMono Nerd Font 在 14px 下字宽 8.400px、
 * ceil 后 9px，每列漂移 0.6px：Git Bash 输入行仅 col 2（0.14 格、看不出），
 * CMD 提示符 col 17（1.21 格）、PowerShell col 21（1.50 格）就成了「光标偏右」。
 *
 * 修法：保留整数 cellW（cols 不变、不触发 PTY resize、像素仍对齐），
 * 用 Canvas `letterSpacing` 给每个字符补齐 `cellW - 真实字宽`，
 * 让整串 fillText 的第 n 个字符恰好落在 `x + n * cellW`，与光标网格严格一致。
 * 浏览器不支持 letterSpacing 时退化为直接取真实浮点字宽（仍自洽，仅少整数对齐）。
 */
const updateMetrics = () => {
  if (!ctx) return;
  FONT = `${fontPx}px ${FONT_FAMILY}`;
  ctx.font = FONT;
  const canSpacing = "letterSpacing" in ctx;
  // letterSpacing 会污染度量：先清零，量到的才是字体自身 advance width
  if (canSpacing) ctx.letterSpacing = "0px";
  const realW = Math.max(4, ctx.measureText("W").width);
  cellW = canSpacing ? Math.ceil(realW) : realW;
  glyphSpacing = canSpacing ? cellW - realW : 0;
  cellH = Math.max(8, Math.round(fontPx * 1.25));
  termFontPx.value = fontPx;
  termGlyphSpacing.value = glyphSpacing;
};
/** 缩放主屏幕显示：仅改前端字号度量并重测终端 cols/rows（后端 PTY 尺寸随之 resize） */
const applyZoom = (px: number) => {
  const clamped = Math.max(FONT_MIN, Math.min(FONT_MAX, Math.round(px)));
  if (clamped === fontPx) return;
  ct(`ZOOM fontPx ${fontPx}->${clamped}`);
  fontPx = clamped;
  updateMetrics();
  // 隐藏 tab 也同步更新字号度量（保持全局缩放一致），但 fitCanvas 对 display:none 的
  // 零尺寸直接跳过，不发隐藏会话的 resize；切回激活时由 fitCanvas 按真实几何一次性对齐
  // （几何未变时 changed=false 不会触发 SIGWINCH，见 DEF-19）。
  const c = canvasEl.value;
  if (c) fitCanvas(c.getBoundingClientRect()); // 重测 → 后端 resize，下一帧生效
};

/** 主题切换：刷新 Canvas 用色板（下帧绘制时直接读取这些变量），并请求一次重绘 */
const applyTermPalette = () => {
  const t = getTheme(cfg.config.theme);
  DEFAULT_FG = t.term.fg;
  DEFAULT_BG = t.term.bg;
  CURSOR_COLOR = t.term.cursor;
  SELECTION_COLOR = t.term.selection;
  GUTTER_LN_COLOR = t.ui.fgSubtle;
  GUTTER_TS_COLOR = t.ui.fgMuted;
  ANSI16 = t.term.ansi16;
  SEARCH_MATCH_COLOR = hexToRgba(t.ui.warning, 0.32);
  SEARCH_ACTIVE_COLOR = hexToRgba(t.ui.warning, 0.72);
  AI_ACCENT = t.ui.accent;
  AI_DIM = t.ui.fgMuted;
  AI_FAINT = t.ui.fgSubtle;
  AI_DANGER = t.ui.danger;
  AI_ROW_BG = mixHex(t.ui.accent, t.term.bg, 0.16);
  AI_PANEL_BG = mixHex(t.ui.accent, t.term.bg, 0.05);
  AI_CAND_BG = mixHex(t.ui.accent, t.term.bg, 0.26);
  FOLD_MARK_FG = t.ui.fgDim;
  FOLD_BAR_FG = t.ui.fgMuted;
  LINK_HOVER_COLOR = t.ui.accent;
  // 内容智能配色：内置类别取主题色，自定义规则的色板名按主题明暗重新解析
  contentKindColors = HL_KINDS.map((kind) => contentKindColor(t, kind));
  refreshContentRuleColors();
  // 主题切换可能改了 CSS 变量 --border-strong，同步刷新滚动条色
  SCROLLBAR_COLOR = getComputedStyle(document.documentElement).getPropertyValue("--border-strong").trim() || "#45475a";
  dirty = true;
};
watch(() => cfg.config.theme, applyTermPalette);

// 内容智能配色开关 / 自定义规则变化 → 标脏重绘（规则变化时匹配器缓存已由 configStore 作废，
// 这里只需按新规则刷新颜色）。规则数组由设置页整体替换，浅监听即可
watch([() => cfg.config.contentHighlight, () => cfg.config.contentHighlightRules], () => {
  refreshContentRuleColors();
  dirty = true;
});

// 终端字号配置变化（设置页调整）→ 与 Ctrl+滚轮缩放走同一条重测路径
watch(
  () => cfg.config.terminalFontSize,
  (px) => applyZoom(px),
  { immediate: true },
);

// 行号/时间开关变化 → gutter 宽度改变 → 终端逻辑 cols 变化，需重新测量并通知后端 resize。
// 隐藏 tab 的零尺寸会被 fitCanvas 跳过（不提前给后台会话发 SIGWINCH），切回时按净变化对齐。
watch(
  [() => panel.showLineNumbers, () => panel.showTimestamps],
  () => {
    const c = canvasEl.value;
    if (c) fitCanvas(c.getBoundingClientRect());
  },
);

// ===== 绘制 =====

/** 绘制单个 run：bg 一次 fillRect；纯 ASCII 整串 fillText，含宽字符逐字符对齐网格 */
const drawRun = (run: RunSnapshot, rowY: number, startX: number): number => {
  if (!ctx) return startX;
  const bold = (run.flags & 1) !== 0;
  const italic = (run.flags & 2) !== 0;
  const dim = (run.flags & 4) !== 0;
  if (italic) ctx.font = `italic ${FONT}`;
  else ctx.font = FONT;
  ctx.globalAlpha = dim ? 0.55 : 1;

  // 前景色：bold 时 0-7 号调色板提升为亮色变体（经典终端行为）
  let fg = resolveColor(run.fg);
  if (bold && run.fg >= 2 && run.fg <= 9) fg = palette(run.fg - 2 + 8);

  // 先判是否含宽字符：for...of 按码点迭代，避免为纯 ASCII 整串找宽字符而分配数组（热路径零分配，对齐 1.2.3）
  let hasWide = false;
  for (const ch of run.text) {
    if (isWide(ch.codePointAt(0) ?? 0)) {
      hasWide = true;
      break;
    }
  }

  // 背景非默认色才画（省一次 fillRect）；宽度按显示列数计算，宽字符占 2 格
  const bg = resolveColor(run.bg);
  if (bg !== DEFAULT_BG) {
    ctx.fillStyle = bg;
    let bgCells = run.text.length;
    if (hasWide) {
      bgCells = 0;
      for (const ch of run.text) bgCells += isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
    }
    ctx.fillRect(startX, rowY, bgCells * cellW, cellH);
  }

  ctx.fillStyle = fg;
  let x = startX;
  if (!hasWide) {
    // 等宽字体纯 ASCII：整串一次 fillText（连续同色合并绘制，CODING_STANDARD 架构铁律 3）
    ctx.fillText(run.text, x, rowY + cellH - (cellH - fontPx) / 2 - 2);
    x += run.text.length * cellW;
  } else {
    // 混排：逐字符按网格 advance（wide 字符占 2 格）
    for (const ch of run.text) {
      ctx.fillText(ch, x, rowY + cellH - (cellH - fontPx) / 2 - 2);
      x += isWide(ch.codePointAt(0) ?? 0) ? cellW * 2 : cellW;
    }
  }
  ctx.globalAlpha = 1;
  return x;
};

/** 取 run.text 中显示列 [a,b) 的子串（a/b 相对该 run 起点；宽字符占 2 格） */
const sliceRunCells = (text: string, a: number, b: number): string => {
  let col = 0;
  let out = "";
  for (const ch of text) {
    if (col >= b) break;
    const w = isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
    if (col >= a && col + w <= b) out += ch;
    col += w;
  }
  return out;
};

/**
 * 把某行显示列 [c0,c1) 的现有文字用粗体重绘一遍（内容、颜色与后方绘制保持一致）。
 * `partial=true` 用于当前输入行：回显只到了前缀时先加粗已有部分，避免每敲一字闪一下；
 * 已提交命令用严格相等，内容对不上就整段不画（行号复用 / 内容被改写后的安全阀）。
 * 字体只打包了 Regular，粗体由浏览器合成为伪粗体，字宽推进不变，网格不会错位。
 */
const drawBoldRange = (
  line: RowLine,
  c0: number,
  c1: number,
  expected: string,
  partial: boolean,
  rowY: number,
  gw: number,
): void => {
  if (!ctx || c1 <= c0 || !expected) return;
  const shown = rowSubText(line.runs, c0, c1);
  if (!shown) return;
  let width: number;
  if (shown === expected) width = textCells(shown);
  else if (partial && expected.startsWith(shown)) width = textCells(shown);
  else return;
  if (width <= 0) return;
  const end = c0 + width;
  const baseY = rowY + cellH - (cellH - fontPx) / 2 - 2;
  ctx.textAlign = "left";
  // 内容智能配色：命令文字落在着色片段内的部分跟随片段颜色（与底层文字一致），其余仍为 run 原色
  const segs = contentHighlightOn() ? contentSegmentsForLine(line) : null;
  let col = 0;
  for (const run of line.runs) {
    const runStart = col;
    col += textCells(run.text);
    if (col <= c0) continue;
    if (runStart >= end) break;
    const segStart = Math.max(c0, runStart);
    const boldFlag = (run.flags & 1) !== 0;
    const italic = (run.flags & 2) !== 0;
    let fg = resolveColor(run.fg);
    if (boldFlag && run.fg >= 2 && run.fg <= 9) fg = palette(run.fg - 2 + 8);
    drawPieceSplit(
      run,
      segStart - runStart,
      Math.min(end, col) - runStart,
      runStart,
      italic ? `italic bold ${FONT}` : `bold ${FONT}`,
      (run.flags & 4) !== 0 ? 0.55 : 1,
      fg,
      gw + segStart * cellW,
      baseY,
      segs,
      true,
    );
  }
  ctx.globalAlpha = 1;
};

/**
 * 绘制一段同色文字：纯窄字符整串一次 fillText；含宽字符时逐字符对齐网格（与 drawRun 同策略）。
 * perChar 为 true 时始终逐字符绘制——命令粗体叠加层沿用逐字画法，保持与引入内容配色前一致。
 */
const fillCells = (text: string, fg: string, x: number, baseY: number, perChar: boolean): void => {
  const c = ctx;
  if (!c || !text) return;
  let hasWide = perChar;
  if (!hasWide) {
    for (const ch of text) {
      if (isWide(ch.codePointAt(0) ?? 0)) {
        hasWide = true;
        break;
      }
    }
  }
  c.fillStyle = fg;
  if (!hasWide) {
    c.fillText(text, x, baseY);
    return;
  }
  for (const ch of text) {
    c.fillText(ch, x, baseY);
    x += isWide(ch.codePointAt(0) ?? 0) ? cellW * 2 : cellW;
  }
};

/** 行片段表（[c0,c1,slot] × n，按 c0 升序）是否与显示列区间 [c0,c1) 有交集 */
const segmentsOverlap = (segs: Int32Array, c0: number, c1: number): boolean => {
  for (let i = 0; i < segs.length; i += 3) {
    if (segs[i] >= c1) return false;
    if (segs[i + 1] > c0) return true;
  }
  return false;
};

/**
 * 内容智能配色是否作用于当前画面：开关开启 + 有会话 + 非 alt-screen。
 * vim / top 等全屏程序的界面是程序自己排版的，染色只会破坏其对齐与配色，故不启用。
 */
const contentHighlightOn = (): boolean =>
  !!snapshot && !snapshot.is_alt && !!props.sessionId && cfg.config.contentHighlight;

/**
 * 按「内容着色片段」分段绘制一个 run 的显示列区间 [a,b)（相对 run 起点）：
 * 落在片段内的字符用片段颜色，其余用 baseFg。
 * 只有前景与背景都是默认色的 run 才让片段接管——带 ANSI 颜色的单元格保持原色
 * （ls / git diff / 彩色日志框架不被覆盖）。segs 为 null 或空时等价于整段 baseFg 一次绘制。
 * 每段的 x 按列号直接换算而非累加推进：即便 sliceRunCells 因宽字符被边界截断而少返回字符，
 * 后续段也不会左移错位。
 */
const drawPieceSplit = (
  run: RunSnapshot,
  a: number,
  b: number,
  /** run 起始的行内显示列（片段表基于整行坐标） */
  runCol: number,
  font: string,
  alpha: number,
  baseFg: string,
  /** 显示列 a 的像素 x */
  startX: number,
  baseY: number,
  segs: Int32Array | null,
  perChar: boolean,
): void => {
  const c = ctx;
  if (!c || b <= a) return;
  c.font = font;
  c.globalAlpha = alpha;
  const at = (col: number) => startX + (col - a) * cellW;
  let cur = a;
  if (segs && segs.length > 0 && run.fg === 0 && run.bg === 1) {
    for (let i = 0; i < segs.length; i += 3) {
      const s0 = segs[i] - runCol;
      if (s0 >= b) break;
      const s1 = segs[i + 1] - runCol;
      if (s1 <= cur) continue;
      const gapEnd = Math.min(s0, b);
      if (gapEnd > cur) {
        fillCells(sliceRunCells(run.text, cur, gapEnd), baseFg, at(cur), baseY, perChar);
        cur = gapEnd;
      }
      if (cur >= b) break;
      const segEnd = Math.min(s1, b);
      fillCells(sliceRunCells(run.text, cur, segEnd), contentColorOf(segs[i + 2]), at(cur), baseY, perChar);
      cur = segEnd;
      if (cur >= b) break;
    }
  }
  if (cur < b) fillCells(sliceRunCells(run.text, cur, b), baseFg, at(cur), baseY, perChar);
  c.globalAlpha = 1;
};

/**
 * 画一行的全部 run。内容智能配色开启且该行有着色片段时，默认色 run 按片段拆分绘制；
 * 开关关闭 / alt-screen / 行无片段时与原先逐 run drawRun 完全一致，不增加热路径开销
 * （行内容键是逐码元整数运算，零分配；片段表命中缓存后不再跑正则）。
 */
const drawLineText = (line: RowLine, rowY: number, startX: number): void => {
  const segs = contentHighlightOn() ? contentSegmentsForLine(line) : null;
  if (!segs || segs.length === 0) {
    let x = startX;
    for (const run of line.runs) x = drawRun(run, rowY, x);
    return;
  }
  const baseY = rowY + cellH - (cellH - fontPx) / 2 - 2;
  let col = 0;
  for (const run of line.runs) {
    const w = textCells(run.text);
    const x = startX + col * cellW;
    if (run.bg === 1 && run.fg === 0 && segmentsOverlap(segs, col, col + w)) {
      // 与 drawRun 相同的字体 / 透明度设置；背景为默认色无需铺底（片段接管的前景不再做 bold 提亮）
      const italic = (run.flags & 2) !== 0;
      drawPieceSplit(
        run,
        0,
        w,
        col,
        italic ? `italic ${FONT}` : FONT,
        (run.flags & 4) !== 0 ? 0.55 : 1,
        DEFAULT_FG,
        x,
        baseY,
        segs,
        false,
      );
    } else {
      drawRun(run, rowY, x);
    }
    col += w;
  }
};

/**
 * 用户主动输入的命令粗体显示：已提交命令按 line_no 从注册表取段（滚动回看历史时位置稳定），
 * 当前输入行按输入起点 + 按键缓冲实时加粗。输出内容本身不改（仍按后端快照原样绘制），
 * 只在命令文字上再叠一层粗体，滚动历史时一眼就能找到自己敲过的命令。
 */
const drawCommandBold = (gw: number) => {
  const snap = snapshot;
  const sid = props.sessionId;
  if (!snap || snap.is_alt || !sid || aiActive.value) return;
  const layout = ensureFoldLayout();
  const foldActive = layout.folds.length > 0;
  const spans = getCommandSpans(sid);
  if (spans) {
    if (foldActive) {
      // 折叠态：rowLineBuf/rowFoldBuf 已由 draw() 的 prepareFoldRows 填好，行 y 直接取屏行 * cellH
      for (let r = 0; r < rows; r++) {
        const line = rowLineBuf[r];
        if (!line) continue;
        const sp = spans.get(line.line_no);
        if (sp) {
          // 折叠命令行有 2 格缩进：粗体叠加层跟随文字一起右移，否则会盖到箭头与错位字符上
          const shift = contentShiftX();
          drawBoldRange(line, sp.c0, sp.c1, sp.text, false, r * cellH, gw + shift);
        }
      }
    } else {
      for (const line of snap.lines) {
        const sp = spans.get(line.line_no);
        if (sp) {
          // 命令行统一右移 2 格（展开态同样缩进），粗体叠加层必须跟着右移，否则会盖到提示符末端
          const shift = contentShiftX();
          drawBoldRange(line, sp.c0, sp.c1, sp.text, false, line.row * cellH, gw + shift);
        }
      }
    }
  }
  // 当前输入行只在实时区绘制：回看历史时提示符不可见，粗体范围也没有意义
  const atBottom = foldActive ? isFoldAtBottom(layout) : snap.display_offset === 0;
  if (atBottom && inputStartLineNo >= 0 && lineBuf) {
    const sig = `${inputStartLineNo}:${inputStartCol}:${snap.cols}:${lineBuf}`;
    if (sig !== curSpanSig) {
      curSpanSig = sig;
      curSpans = buildCommandSpans(inputStartLineNo, inputStartCol, lineBuf, snap.cols);
    }
    if (foldActive) {
      for (const sp of curSpans) {
        for (let r = 0; r < rows; r++) {
          const line = rowLineBuf[r];
          if (line && line.line_no === sp.lineNo) {
            const shift = contentShiftX();
            drawBoldRange(line, sp.c0, sp.c1, sp.text, true, r * cellH, gw + shift);
            break;
          }
        }
      }
    } else {
      for (const sp of curSpans) {
        const line = snap.lines.find((l) => l.line_no === sp.lineNo);
        if (line) {
          const shift = contentShiftX();
          drawBoldRange(line, sp.c0, sp.c1, sp.text, true, line.row * cellH, gw + shift);
        }
      }
    }
  }
};

/** 滚动条几何：返回 thumb 的 (y, height)，无历史时返回 null */
const scrollbarThumb = (viewH: number, history: number, offset: number, rows: number) => {
  // 仅「无历史」才不显示滚动条：历史行数 ≤ 可见行数时仍有可滚内容——放大窗口后
  // alacritty 会把部分 scrollback 拉回可见区，history 可能远小于 rows 但不为 0
  // （实测 31→6），此时旧条件 history<=rows 会误判为「内容未超屏」，滚动条消失、
  // 用户失去可滚动线索，表现为「放大后无法滚动」
  if (history === 0) return null;
  const total = history + rows;
  const thumbH = Math.max(24, (rows / total) * viewH);
  // offset=0（实时底部）→ thumb 贴底；offset=history（滚到顶）→ thumb 贴顶
  const pos = (history - offset) / history;
  // 轨道长度 clamp 到非负：thumb 高于视口时贴顶，不产生负 y（DEF-05）
  return { y: pos * Math.max(0, viewH - thumbH), h: thumbH };
};

// ===== 命令输出折叠（纯前端虚拟视图） =====
// 设计要点：
// - 折叠只改「屏幕显示哪些行」，不改后端 Terminal 缓冲区：折叠视图激活时，后端固定在
//   display_offset=0（实时底部），前端把 1..history_rows+rows 的逻辑行按折叠区间替换成
//   「命令行 + 折叠条」，视口偏移与滚动全部在本地虚拟坐标上计算。
// - 无折叠时仍走原有快照行与后端 display_offset 路径，不增加热路径开销。
// - 折叠区间按命令组动态计算：非最后一条命令隐藏到下一命令首行之前；最后一条命令隐藏
//   到当前光标行之前（保留底部提示符/输入行，新输出持续并入隐藏区，折叠条 N 实时增长）。
// - 折叠视图视口之外的历史行通过 term_fetch_lines 按绝对行号批量取回并缓存，避免整段拉取。

/** 绘制/交互统一使用的行数据（快照行或多取行缓存行均可赋值） */
interface RowLine {
  line_no: number;
  runs: RunSnapshot[];
  /** 本行是否因行宽自动折到下一行（与后端 LineSnapshot / FetchedLine 同名字段） */
  wrapped: boolean;
  timestamp: number;
}

/** 一个生效中的折叠区间（逻辑行号 1-based） */
interface FoldRange {
  /** 所属命令组首行 line_no（折叠状态主键，点击折叠条/右键展开都按它定位） */
  groupStart: number;
  /** 隐藏区间起止（含端点） */
  hiddenStart: number;
  hiddenEnd: number;
  /** 被隐藏的逻辑行数（折叠条展示的 N） */
  count: number;
  /** 折叠条在虚拟行序列中的 0-based 位置（隐藏区间被替换成一行折叠条） */
  barVirt: number;
  /** 本折叠之前累计减少的虚拟行数 */
  savedBefore: number;
  /** 含本折叠累计减少的虚拟行数 */
  savedAfter: number;
}

interface FoldLayout {
  /** 按 hiddenStart/barVirt 升序的生效折叠区间 */
  folds: FoldRange[];
  totalLogical: number;
  totalVirtual: number;
  /** 虚拟视图最大 top 索引（0 = 顶；maxTop = 实时底部） */
  maxTop: number;
}

interface FetchedLinesPayload {
  session_id: string;
  lines: RowLine[];
}

const FOLD_LINE_CACHE_MAX = 2048;
const FOLD_FETCH_MAX = 4096;
/** 折叠命令行右移的格数：左侧留出箭头/折线的缩进区，不给终端永久占宽 */
const FOLD_INDENT_CELLS = 2;

/** 视口外行的只读缓存：line_no → 行数据（Map 插入序兼做简易淘汰队列） */
const foldLineCache = new Map<number, RowLine>();
/** 最近请求过的行号 → 请求时间：防止后端忽略越界行时每帧重复发 IPC */
const foldRequested = new Map<number, number>();
/** 缓存代际：清缓存/切换会话后递增，用于丢弃迟到的 term_fetch_lines 响应 */
let foldCacheGen = 0;
let foldFetchInFlight = false;

/** 折叠视图本地视口 top（虚拟行索引）与「是否贴底」标记；非响应式，标脏后由 rAF 重绘 */
let foldViewTop = 0;
let foldPinnedBottom = true;
let foldLayoutCache: FoldLayout | null = null;
let foldLayoutDirty = true;

/** 绘制时复用的行缓冲（每帧按 rows 覆写引用，不 clone 行数据） */
const rowLineBuf: (RowLine | null)[] = [];
const rowFoldBuf: (FoldRange | null)[] = [];
const missingLineScratch: number[] = [];

/** 当前快照光标所在绝对行号（与 line_no 同源；alt 时也返回公式值，调用方按需排除） */
const cursorLineNoOf = (s: TermSnapshot): number => s.history_rows + s.cursor_y + 1;

/** 清空取行缓存并作废在途请求（不触碰折叠状态） */
const resetFoldCache = (): void => {
  foldLineCache.clear();
  foldRequested.clear();
  foldCacheGen += 1;
};

/** 复位折叠视图本地状态（切换会话/重连/断开/卸载时调用） */
const resetFoldViewLocal = (): void => {
  resetFoldCache();
  foldLayoutCache = null;
  foldLayoutDirty = true;
  foldViewTop = 0;
  foldPinnedBottom = true;
  pendingScroll = 0;
};

/** 按绝对行号取行：优先当前快照窗口（O(1) 下标），其次取行缓存 */
const getLineEntry = (lineNo: number): RowLine | null => {
  const snap = snapshot;
  if (snap) {
    const first = snap.history_rows + 1 - snap.display_offset;
    const idx = lineNo - first;
    if (idx >= 0 && idx < snap.lines.length) {
      const line = snap.lines[idx];
      if (line && line.line_no === lineNo) return line;
    }
  }
  return foldLineCache.get(lineNo) ?? null;
};

/**
 * 把 line 所在自动折行链收集到复用缓冲 wrapChainBuf，返回目标行在链中的下标；
 * 非折行行（本行与上一行都未折行）直接返回 -1，让调用方走单行缓存快路径。
 * 相邻行暂不可得（滚动截断 / 折叠取行未回）时按可得片段安全收集，由匹配侧安全退化。
 * 返回下标仅在下次调用本函数前有效，调用方须同步消费 wrapChainBuf。
 */
const wrapChainBuf: RowLine[] = [];
const collectWrapChain = (line: RowLine): number => {
  const prev = line.line_no > 1 ? getLineEntry(line.line_no - 1) : null;
  const prevWrapped = !!prev && prev.wrapped;
  if (!line.wrapped && !prevWrapped) return -1;
  let startNo = line.line_no;
  if (prevWrapped) {
    startNo -= 1;
    while (startNo > 1) {
      const p = getLineEntry(startNo - 1);
      if (!p || !p.wrapped) break;
      startNo -= 1;
    }
  }
  wrapChainBuf.length = 0;
  let target = -1;
  let cur = getLineEntry(startNo);
  while (cur) {
    if (cur === line || cur.line_no === line.line_no) target = wrapChainBuf.length;
    wrapChainBuf.push(cur);
    if (!cur.wrapped) break;
    cur = getLineEntry(cur.line_no + 1);
  }
  return target;
};

/**
 * 当前行生效的内容着色片段（仅在 contentHighlightOn() 为真时调用）。
 * 普通行仍走单行指纹缓存；若本行处自动折行链，则把连续折行行交给折行匹配器统一识别、
 * 再裁剪回本行，使长路径续行同色。热路径命中零分配、零正则。
 */
const contentSegmentsForLine = (line: RowLine): Int32Array | null => {
  const sid = props.sessionId;
  const snap = snapshot;
  if (!sid || !snap) return null;
  const target = collectWrapChain(line);
  if (target < 0) return getContentSegments(sid, line.runs);
  return getWrappedContentSegments(sid, wrapChainBuf, target, snap.cols);
};

/** 把缺失行号批量排队到后端取行（一次视口缺失量 <= rows，上限 FOLD_FETCH_MAX） */
const scheduleFoldFetch = (lineNos: number[]): void => {
  const sid = props.sessionId;
  if (!sid || lineNos.length === 0) return;
  if (foldFetchInFlight) return;
  // 近期已请求过仍缺失的行不重复请求：后端对越界行会静默忽略，避免每帧循环 IPC
  const now = performance.now();
  if (foldRequested.size > FOLD_FETCH_MAX) {
    for (const [ln, ts] of foldRequested) {
      if (now - ts >= 2000) foldRequested.delete(ln);
    }
  }
  const ids: number[] = [];
  for (const ln of lineNos) {
    if (ids.length >= FOLD_FETCH_MAX) break;
    const askedAt = foldRequested.get(ln);
    if (askedAt !== undefined && now - askedAt < 2000) continue;
    foldRequested.set(ln, now);
    ids.push(ln);
  }
  if (ids.length === 0) return;
  foldFetchInFlight = true;
  const gen = foldCacheGen;
  invoke<FetchedLinesPayload>("term_fetch_lines", { sessionId: sid, lineNos: ids })
    .then((res) => {
      if (disposed || gen !== foldCacheGen || props.sessionId !== sid) return;
      const returned = new Set<number>();
      for (const line of res.lines) {
        returned.add(line.line_no);
        // 重新插入到队尾，保持 Map 尾部是最新使用
        foldLineCache.delete(line.line_no);
        foldLineCache.set(line.line_no, { line_no: line.line_no, runs: line.runs, wrapped: line.wrapped, timestamp: line.timestamp });
      }
      // 只有确实取回的行才清除防重复标记；后端忽略的越界行保留时间戳，避免每帧重发
      for (const ln of ids) {
        if (returned.has(ln)) foldRequested.delete(ln);
      }
      if (foldLineCache.size > FOLD_LINE_CACHE_MAX) {
        let drop = foldLineCache.size - FOLD_LINE_CACHE_MAX;
        for (const key of foldLineCache.keys()) {
          if (drop <= 0) break;
          foldLineCache.delete(key);
          drop -= 1;
        }
      }
      // 新取回的行可能暴露命令头内容已被复用（行号复用校验）→ 触发布局重算
      foldLayoutDirty = true;
      dirty = true;
    })
    .catch((err) => {
      console.warn(`term_fetch_lines failed for ${sid}:`, err);
    })
    .finally(() => {
      foldFetchInFlight = false;
    });
};

/** 命令组各命令行内容是否仍与登记文本一致（行号复用后失效校验） */
const groupHeaderValid = (group: CommandGroup): boolean => {
  for (const sp of group.spans) {
    const line = getLineEntry(sp.lineNo);
    // 不在当前快照/缓存中的命令行无法校验，暂按有效（取回后再校验）
    if (!line) continue;
    if (rowSubText(line.runs, sp.c0, sp.c1) !== sp.text) return false;
  }
  return true;
};

/** 按当前快照 + 折叠状态计算虚拟布局；不修改视口位置 */
const computeFoldLayout = (): FoldLayout => {
  const snap = snapshot;
  if (!snap) {
    return { folds: [], totalLogical: 0, totalVirtual: 0, maxTop: 0 };
  }
  const totalLogical = snap.history_rows + snap.rows;
  const sid = props.sessionId;
  const empty: FoldLayout = {
    folds: [],
    totalLogical,
    totalVirtual: totalLogical,
    maxTop: Math.max(0, totalLogical - rows),
  };
  if (!sid || snap.is_alt) return empty;
  const groups = getCommandGroups(sid);
  const folded = getFoldedGroups(sid);
  if (!groups || groups.length === 0 || !folded || folded.size === 0) return empty;
  const cursorLn = cursorLineNoOf(snap);
  const folds: FoldRange[] = [];
  const stale: number[] = [];
  let saved = 0;
  for (let i = 0; i < groups.length; i++) {
    const g = groups[i];
    if (!folded.has(g.startLine)) continue;
    if (!groupHeaderValid(g)) {
      stale.push(g.startLine);
      continue;
    }
    const hiddenStart = g.endLine + 1;
    const next = groups[i + 1];
    const hiddenEnd = next ? next.startLine - 1 : foldTailEndLine(cursorLn);
    // 没有输出可隐藏（如刚提交还没输出/空命令）时不产出折叠条
    if (hiddenEnd < hiddenStart) {
      stale.push(g.startLine);
      continue;
    }
    const count = hiddenEnd - hiddenStart + 1;
    const savedBefore = saved;
    const barVirt = hiddenStart - 1 - savedBefore;
    saved += count - 1;
    folds.push({
      groupStart: g.startLine,
      hiddenStart,
      hiddenEnd,
      count,
      barVirt,
      savedBefore,
      savedAfter: saved,
    });
  }
  if (stale.length) {
    // 失效折叠（内容已被覆盖/无输出）自动取消，避免继续隐藏无关行
    for (const ln of stale) unfoldGroup(sid, ln);
  }
  const totalVirtual = totalLogical - saved;
  return {
    folds,
    totalLogical,
    totalVirtual,
    maxTop: Math.max(0, totalVirtual - rows),
  };
};

/** 重新计算折叠布局并同步本地视口（贴底时始终对齐实时底部） */
const ensureFoldLayout = (): FoldLayout => {
  if (foldLayoutDirty || !foldLayoutCache) {
    foldLayoutCache = computeFoldLayout();
    foldLayoutDirty = false;
  }
  const layout = foldLayoutCache;
  if (layout.folds.length > 0) {
    if (foldPinnedBottom) foldViewTop = layout.maxTop;
    if (foldViewTop < 0) foldViewTop = 0;
    else if (foldViewTop > layout.maxTop) foldViewTop = layout.maxTop;
    // 顶行被布局变化钳到底部时视为回到底部，后续新输出继续贴底跟随
    if (foldViewTop >= layout.maxTop) foldPinnedBottom = true;
  } else {
    foldViewTop = 0;
    foldPinnedBottom = true;
  }
  return layout;
};

/** 虚拟索引 v 处是否为折叠条：返回对应区间或 null（二分 O(log F)） */
const foldAtVirtual = (layout: FoldLayout, v: number): FoldRange | null => {
  const folds = layout.folds;
  let lo = 0;
  let hi = folds.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const bv = folds[mid].barVirt;
    if (bv === v) return folds[mid];
    if (bv < v) lo = mid + 1;
    else hi = mid - 1;
  }
  return null;
};

/** 逻辑行号 lineNo 是否落在某个折叠隐藏区间内（二分 O(log F)） */
const findHiddenFold = (layout: FoldLayout, lineNo: number): FoldRange | null => {
  const folds = layout.folds;
  let lo = 0;
  let hi = folds.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const f = folds[mid];
    if (lineNo > f.hiddenEnd) lo = mid + 1;
    else if (lineNo < f.hiddenStart) hi = mid - 1;
    else return f;
  }
  return null;
};

/**
 * 逻辑行号所属的命令块：取 startLine ≤ lineNo 的最后一个命令组（groups 按 startLine 升序，
 * 二分 O(log G)）。isCommand 区分「命令行（含自动折行续行）」与「该命令的输出行」；
 * 第一个命令组之前的行（启动横幅等）不属于任何块，返回 null。
 */
const commandBlockAtLine = (
  lineNo: number,
): { group: CommandGroup; index: number; isCommand: boolean } | null => {
  const sid = props.sessionId;
  if (!sid || lineNo <= 0) return null;
  const groups = getCommandGroups(sid);
  if (!groups || groups.length === 0) return null;
  let lo = 0;
  let hi = groups.length - 1;
  let hit = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (groups[mid].startLine <= lineNo) {
      hit = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  if (hit < 0) return null;
  const g = groups[hit];
  return { group: g, index: hit, isCommand: lineNo <= g.endLine };
};

/**
 * 终端内容统一的左侧留白像素：整屏内容右移 `FOLD_INDENT_CELLS`=2 格作标记区
 * （命令行画折叠按钮、命令块输出行画层级竖线，其余行留空）。
 * alt-screen（top/vim 等）不缩进：TUI 按整列宽排版，缩进会裁掉最右两列。
 */
const contentShiftX = (): number => (snapshot?.is_alt ? 0 : FOLD_INDENT_CELLS * cellW);

/** 同上的格数版本，供鼠标坐标换算（点击列需要扣回留白） */
const contentShiftCells = (): number => (snapshot?.is_alt ? 0 : FOLD_INDENT_CELLS);

/** 虚拟索引 → 逻辑行号（调用方需先排除折叠条位置；越界返回 0） */
const lineNoAtVirtual = (layout: FoldLayout, v: number): number => {
  if (v < 0 || v >= layout.totalVirtual) return 0;
  const folds = layout.folds;
  if (folds.length === 0) return v + 1;
  let lo = 0;
  let hi = folds.length - 1;
  let hit = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (folds[mid].barVirt <= v) {
      hit = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  if (hit < 0) return v + 1;
  const f = folds[hit];
  if (f.barVirt === v) return 0;
  return f.hiddenEnd + (v - f.barVirt);
};

/** 逻辑行号 → 它在虚拟序列中的位置（隐藏行映射到所属折叠条位置） */
const virtOfLine = (layout: FoldLayout, lineNo: number): number => {
  const hidden = findHiddenFold(layout, lineNo);
  if (hidden) return hidden.barVirt;
  const folds = layout.folds;
  let lo = 0;
  let hi = folds.length - 1;
  let hit = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (folds[mid].hiddenEnd < lineNo) {
      hit = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  const saved = hit >= 0 ? folds[hit].savedAfter : 0;
  return lineNo - 1 - saved;
};

/** 虚拟视口顶行对应的逻辑行号（顶行是折叠条时取隐藏区间起始行） */
const logicalForTop = (layout: FoldLayout, topVirt: number): number => {
  if (layout.folds.length === 0) return topVirt + 1;
  const v = Math.max(0, Math.min(Math.max(0, layout.totalVirtual - 1), topVirt));
  const bar = foldAtVirtual(layout, v);
  if (bar) return bar.hiddenStart;
  return lineNoAtVirtual(layout, v);
};

/** 屏幕行 → 折叠条（非折叠条返回 null） */
const foldBarAtScreenRow = (row: number): FoldRange | null => {
  const layout = ensureFoldLayout();
  if (layout.folds.length === 0) return null;
  const v = foldViewTop + row;
  if (v < 0 || v >= layout.totalVirtual) return null;
  return foldAtVirtual(layout, v);
};

/** 折叠按钮命中：命令行首行左侧缩进区内返回命令组 startLine（点击切换折叠/展开） */
const foldToggleAt = (row: number, xPx: number): number | null => {
  if (snapshot?.is_alt) return null;
  const x0 = gutterChars(panel.showLineNumbers, panel.showTimestamps, lineNoWidth) * cellW;
  if (xPx < x0 || xPx >= x0 + FOLD_INDENT_CELLS * cellW) return null;
  const ln = lineNoAtScreenRow(row);
  if (!ln) return null;
  const hit = commandBlockAtLine(ln);
  if (!hit || !hit.isCommand || hit.group.startLine !== ln) return null;
  return groupHeaderValid(hit.group) ? ln : null;
};

/** 屏幕行 → 绝对行号（折叠条/越界返回 0） */
const lineNoAtScreenRow = (row: number): number => {
  const layout = ensureFoldLayout();
  if (layout.folds.length === 0) {
    const snap = snapshot;
    if (!snap) return 0;
    const direct = snap.lines[row];
    if (direct && direct.row === row) return direct.line_no;
    const found = snap.lines.find((l) => l.row === row);
    return found ? found.line_no : 0;
  }
  const v = foldViewTop + row;
  if (v < 0 || v >= layout.totalVirtual) return 0;
  if (foldAtVirtual(layout, v)) return 0;
  return lineNoAtVirtual(layout, v);
};

/** 屏幕行 → 行数据（折叠条/越界返回 null） */
const lineAtScreenRow = (row: number): RowLine | null => {
  const ln = lineNoAtScreenRow(row);
  return ln > 0 ? getLineEntry(ln) : null;
};

/** 快照网格行（后端 0-based 屏上行）→ 行数据；输入跟踪按后端行号取行，与虚拟屏行无关 */
const lineAtSnapshotRow = (snap: TermSnapshot, row: number): RowLine | null => {
  const direct = snap.lines[row];
  if (direct && direct.row === row) return direct;
  return snap.lines.find((l) => l.row === row) ?? null;
};

/**
 * 是否像双行 shell 提示符的首行（Git Bash 默认 `user@host MINGW64 ~` 或
 * `user@host UCRT64 /path`、带环境变量的 bash 提示符、PowerShell 多行提示符等）。
 * 规则偏严，避免把普通输出误判成提示符而少画竖线 / 折错区间。
 */
const looksLikePromptHeader = (raw: string): boolean => {
  const t = raw.trim();
  if (!t) return false;
  // user@host [环境标识 / 路径 / ~]；`user@host:~` 这类 host 后直接带路径也识别
  const at = /^([^\s@]+)@([^\s]+)(?:\s+(.+))?$/.exec(t);
  if (at) {
    if (/[:/~\\]/.test(at[2])) return true;
    const rest = at[3] ?? "";
    if (!rest) return false;
    if (/(?:^|\s)(?:MINGW|MSYS|UCRT|CLANG|CYGWIN|WSL)/i.test(rest)) return true;
    if (/^(?:~|\/|\\)/.test(rest)) return true;
    if (/^[A-Za-z]:[\\/]/.test(rest)) return true;
  }
  if (/^PS\s+[A-Za-z]:[\\/]/.test(t)) return true;
  if (/^\[[^\]@\s]+@[^\]\s]+\]/.test(t)) return true;
  return false;
};

/**
 * 提示符输入行（`$` / `#` / `%` / `>` / `❯` / `λ` / `:` 开头，后接空白、命令或行尾）正上方的
 * 多行提示符首行起始行号；不是多行提示符返回 0。
 * 自动折行的提示符首行会按 wrapped 链向上展开到链首，并拼接整条链文本再判定。
 */
const promptHeaderStartAbove = (anchorLn: number): number => {
  const snap = snapshot;
  if (!snap || snap.is_alt || anchorLn <= 1) return 0;
  const anchor = getLineEntry(anchorLn);
  if (!anchor) return 0;
  const anchorText = rowSubText(anchor.runs, 0, snap.cols).trimEnd();
  if (!/^\s*[$#%>❯λ:](?:\s|$)/.test(anchorText)) return 0;
  let start = anchorLn - 1;
  if (!getLineEntry(start)) return 0;
  while (start > 1) {
    const prev = getLineEntry(start - 1);
    if (!prev || !prev.wrapped) break;
    start -= 1;
  }
  let header = "";
  for (let ln = start; ln < anchorLn; ln++) {
    const entry = getLineEntry(ln);
    if (!entry) return 0;
    header += rowSubText(entry.runs, 0, snap.cols);
  }
  return looksLikePromptHeader(header) ? start : 0;
};

/**
 * 最后一条命令折叠 / 输出竖线时隐藏区的结束行：提示符行之上，且不吞掉正在编辑的输入行。
 * 长命令自动折行时光标会落到下一行，若只看 cursorLn-1 会把当前输入的前几行折进
 * 上一条命令的输出区，表现为「照着打字却看不到自己前面敲了什么」。
 * 多行提示符（如 Git Bash 两行）还需排除提示符首行，否则最后一条命令的竖线会画到
 * 提示符行上，折叠时也会把提示符首行一起藏掉。
 */
const foldTailEndLine = (cursorLn: number): number => {
  let end = cursorLn - 1;
  const inputStart = inputStartLineNo > 0 && inputStartLineNo <= cursorLn ? inputStartLineNo : 0;
  if (inputStart > 0) {
    end = Math.min(end, inputStart - 1);
  }
  // 输入起点可能因自动折行停在首行，提示符头在输入起点正上方；未开始输入时看光标行
  const promptStart = promptHeaderStartAbove(inputStart > 0 ? inputStart : cursorLn);
  if (promptStart > 0) {
    end = Math.min(end, promptStart - 1);
  }
  return end;
};

/**
 * 填充一帧的虚拟行缓冲（draw 调用，热路径零 clone：只存行引用）。
 * 缺失行累计到 missingLineScratch 后一次性批量取回，并下一帧补画。
 */
const prepareFoldRows = (layout: FoldLayout): void => {
  rowLineBuf.length = rows;
  rowFoldBuf.length = rows;
  missingLineScratch.length = 0;
  for (let r = 0; r < rows; r++) {
    rowFoldBuf[r] = null;
    rowLineBuf[r] = null;
    const v = foldViewTop + r;
    if (v < 0 || v >= layout.totalVirtual) continue;
    const bar = foldAtVirtual(layout, v);
    if (bar) {
      rowFoldBuf[r] = bar;
      continue;
    }
    const ln = lineNoAtVirtual(layout, v);
    if (!ln) continue;
    const line = getLineEntry(ln);
    rowLineBuf[r] = line;
    if (!line) missingLineScratch.push(ln);
  }
  if (missingLineScratch.length) scheduleFoldFetch(missingLineScratch);
};

/** 某逻辑行当前显示的屏幕行（不可见返回 -1） */
const screenRowOfLine = (layout: FoldLayout, lineNo: number): number => {
  if (findHiddenFold(layout, lineNo)) return -1;
  const v = virtOfLine(layout, lineNo);
  const row = v - foldViewTop;
  return row >= 0 && row < rows ? row : -1;
};

/** 折叠视图是否处于实时底部（普通视图对应 display_offset === 0） */
const isFoldAtBottom = (layout: FoldLayout): boolean => layout.maxTop <= 0 || foldViewTop >= layout.maxTop;

/** 绝对行号 → 当前屏幕行（屏幕外返回 -1；折叠态按虚拟布局映射，普通态按快照窗口偏移换算） */
const screenRowOfLineNo = (layout: FoldLayout, lineNo: number): number => {
  if (layout.folds.length > 0) return screenRowOfLine(layout, lineNo);
  const snap = snapshot;
  if (!snap) return -1;
  const row = lineNo - (snap.history_rows + 1 - snap.display_offset);
  return row >= 0 && row < rows ? row : -1;
};

/** 当前是否位于实时底部（光标闪烁/候选提示/光标绘制共用判据） */
const isAtLiveBottom = (): boolean => {
  const snap = snapshot;
  if (!snap) return false;
  const layout = ensureFoldLayout();
  if (layout.folds.length > 0) return isFoldAtBottom(layout);
  return snap.display_offset === 0;
};

/** 光标所在屏幕行（不可见或非实时区返回 -1） */
const cursorScreenRow = (): number => {
  const snap = snapshot;
  if (!snap) return -1;
  const layout = ensureFoldLayout();
  if (layout.folds.length > 0) {
    if (!isFoldAtBottom(layout)) return -1;
    const ln = cursorLineNoOf(snap);
    if (findHiddenFold(layout, ln)) return -1;
    const row = virtOfLine(layout, ln) - foldViewTop;
    return row >= 0 && row < rows ? row : -1;
  }
  // 屏上行 = 实时底部坐标系光标行 + 滚动偏移（回看时视口上移，光标随之下移）
  const row = snap.cursor_y + snap.display_offset;
  return row >= 0 && row < snap.rows ? row : -1;
};

/** 当前可见行的行数据列表（冷路径：复制/高亮/右键/补标使用） */
const collectVisibleLines = (): RowLine[] => {
  const out: RowLine[] = [];
  const snap = snapshot;
  if (!snap) return out;
  const layout = ensureFoldLayout();
  if (layout.folds.length === 0) return snap.lines as RowLine[];
  for (let r = 0; r < rows; r++) {
    const line = lineAtScreenRow(r);
    if (line) out.push(line);
  }
  return out;
};

/** 需要遍历可见行的操作（高亮/补标）取行来源：折叠态只含可见行，普通态保持快照原数组 */
const visibleLinesForOps = (snap: TermSnapshot): RowLine[] => {
  const layout = ensureFoldLayout();
  return layout.folds.length > 0 ? collectVisibleLines() : (snap.lines as RowLine[]);
};

/** 当前可见视口的首/末逻辑行号（折叠视图跳过折叠条与空行） */
const visibleLineEdges = (): { first: number; last: number } | null => {
  const snap = snapshot;
  if (!snap) return null;
  const layout = ensureFoldLayout();
  if (layout.folds.length === 0) {
    const first = snap.lines[0]?.line_no;
    const last = snap.lines[snap.lines.length - 1]?.line_no;
    return first !== undefined && last !== undefined ? { first, last } : null;
  }
  let first = 0;
  let last = 0;
  for (let r = 0; r < rows; r++) {
    const ln = lineNoAtScreenRow(r);
    if (!ln) continue;
    if (!first) first = ln;
    last = ln;
  }
  return first ? { first, last } : null;
};

/** 折叠虚拟滚动条几何（无滚动空间返回 null） */
const foldScrollbarThumb = (viewH: number, layout: FoldLayout) => {
  if (layout.maxTop <= 0) return null;
  const total = Math.max(1, layout.totalVirtual);
  const thumbH = Math.max(24, (rows / total) * viewH);
  // top=0（顶）→ pos=0 贴顶；top=maxTop（底）→ pos=1 贴底（与普通滚动条方向一致）
  const pos = layout.maxTop > 0 ? foldViewTop / layout.maxTop : 1;
  return { y: pos * Math.max(0, viewH - thumbH), h: thumbH };
};

/** 当前会话是否可滚动（供滚动条绘制/亮度动画判断） */
const hasScrollableContent = (): boolean => {
  if (!snapshot) return false;
  const layout = ensureFoldLayout();
  if (layout.folds.length > 0) return layout.maxTop > 0;
  return snapshot.history_rows > 0;
};

/**
 * 折叠状态变更统一入口：记录变更前后的虚拟视口锚点，完成普通视图 ↔ 折叠视图切换。
 * - 首次进入折叠视图：保持当前顶行位置；原先在实时底部则贴底；并让后端回到 offset=0，
 *   使后续新输出持续更新快照底部窗口。
 * - 折叠视图内增减折叠：保持顶行逻辑位置（贴底时继续贴底）。
 * - 全部展开回到普通视图：按原顶行换算出后端 display_offset；原先贴底则回到底部。
 */
const applyFoldMutation = (mutate: () => void, opts?: { preserveVirt?: number }): void => {
  const oldLayout = ensureFoldLayout();
  const wasActive = oldLayout.folds.length > 0;
  const oldPinned = foldPinnedBottom;
  const oldTopLine = wasActive ? logicalForTop(oldLayout, foldViewTop) : 0;
  mutate();
  foldLayoutDirty = true;
  const newLayout = computeFoldLayout();
  foldLayoutCache = newLayout;
  foldLayoutDirty = false;
  const nowActive = newLayout.folds.length > 0;
  const sid = props.sessionId;
  if (nowActive && wasActive) {
    if (oldPinned) {
      foldPinnedBottom = true;
      foldViewTop = newLayout.maxTop;
    } else {
      const v = opts?.preserveVirt ?? virtOfLine(newLayout, oldTopLine);
      foldViewTop = Math.max(0, Math.min(newLayout.maxTop, v));
      foldPinnedBottom = foldViewTop >= newLayout.maxTop;
    }
  } else if (nowActive && !wasActive) {
    const snap = snapshot;
    const offset = snap?.display_offset ?? 0;
    if (!snap || offset === 0) {
      foldPinnedBottom = true;
      foldViewTop = newLayout.maxTop;
    } else {
      const topLine = snap.history_rows + 1 - offset;
      const v = virtOfLine(newLayout, topLine);
      foldViewTop = Math.max(0, Math.min(newLayout.maxTop, v));
      foldPinnedBottom = foldViewTop >= newLayout.maxTop;
      if (sid) {
        pendingScroll = 0;
        invoke("term_scroll_to", { sessionId: sid, offset: 0 }).catch((err) =>
          console.warn(`term_scroll_to(0) failed for ${sid}:`, err),
        );
      }
    }
  } else if (!nowActive && wasActive) {
    foldViewTop = 0;
    foldPinnedBottom = true;
    const snap = snapshot;
    if (snap && sid) {
      // 原先在底部：直接回实时底部；否则把原虚拟顶行换算成后端 offset 保持阅读位置
      const offset = oldPinned
        ? 0
        : Math.max(0, Math.min(snap.history_rows, snap.history_rows + 1 - oldTopLine));
      if (offset !== snap.display_offset) {
        pendingScroll = 0;
        invoke("term_scroll_to", { sessionId: sid, offset }).catch((err) =>
          console.warn(`term_scroll_to(${offset}) failed for ${sid}:`, err),
        );
      }
    }
  } else {
    foldViewTop = 0;
    foldPinnedBottom = true;
  }
  // 折叠切换会改变滚动模式（本地虚拟视口 ↔ 后端 offset），丢弃未 flush 的旧累积避免串模式滚动
  pendingScroll = 0;
  clearLinkHover(); // 行映射可能变化，悬停下划线落点失效
  dirty = true;
  // 折叠状态变化会让隐藏行重新露出、也让下方内容挤进视口：强制做一次追踪串补标，
  // 使「折叠时取色 → 展开」新露出的同样文字立即带色，而不必等下一条输出。
  // 清空 lastWatchSig 的原因：折叠、取色、再展开后视口首末行可能回到折叠前的同一签名，
  // 不强制重扫就会被 syncWatchedMarks 的签名短路跳过。
  const snap = snapshot;
  if (sid && snap) {
    lastWatchSig = "";
    syncWatchedMarks(snap);
  }
};

/** 取消某会话全部折叠并复位本地折叠视图（清屏/alt/断线/换绑/resize 使用） */
const cancelFoldsForSession = (sid: string): void => {
  if (!sid) return;
  const had = hasAnyFold(sid);
  unfoldAllGroups(sid);
  if (sid === props.sessionId) {
    resetFoldViewLocal();
  }
  if (had) dirty = true;
};

/** 本地虚拟视口滚动（正 delta 向历史/上，负 delta 向底部/下；与后端 term_scroll 符号一致） */
const scrollFoldView = (delta: number): boolean => {
  const layout = ensureFoldLayout();
  if (layout.folds.length === 0) return false;
  if (delta === 0) return true;
  // 正 delta = 向上回看 = top 减小
  const next = Math.max(0, Math.min(layout.maxTop, foldViewTop - delta));
  if (next !== foldViewTop) {
    foldViewTop = next;
    foldPinnedBottom = foldViewTop >= layout.maxTop;
    // 折叠视图不回灌快照，离开底部时主动收起依赖提示符位置的浮层
    if (!foldPinnedBottom) {
      if (suggestions.value.length || ghostItem.value) hideSuggest();
      if (aiActive.value) ai.close();
    }
    scrollbar.lastTouch = performance.now();
    clearLinkHover(); // 虚拟视口滚动后行映射变化
    dirty = true;
  }
  return true;
};

/** 折叠视口定位到指定逻辑行并尽量居中（搜索跳转用） */
const positionFoldViewAtLine = (layout: FoldLayout, lineNo: number): void => {
  const v = virtOfLine(layout, lineNo);
  const prev = foldViewTop;
  const next = Math.max(0, Math.min(layout.maxTop, v - Math.floor(rows / 2)));
  foldViewTop = next;
  foldPinnedBottom = next >= layout.maxTop;
  if (next !== prev) scrollbar.lastTouch = performance.now();
  dirty = true;
};

/** 普通视图下把指定逻辑行滚动到视口中部（后端 offset 坐标） */
const scrollBackendToLine = (lineNo: number, snap: TermSnapshot): void => {
  const sid = props.sessionId;
  if (!sid) return;
  const offset = Math.max(
    0,
    Math.min(snap.history_rows, snap.history_rows + 1 - lineNo + Math.floor(snap.rows / 2)),
  );
  if (offset !== snap.display_offset) {
    pendingScroll = 0;
    invoke("term_scroll_to", { sessionId: sid, offset }).catch((err) =>
      console.warn(`term_scroll_to(${offset}) failed for ${sid}:`, err),
    );
  }
};

/** 快照变化时处理折叠失效条件（alt/清屏/resize/历史行号复用）并标脏布局 */
const handleSnapshotFoldTransitions = (prev: TermSnapshot | null, next: TermSnapshot): void => {
  const sid = props.sessionId;
  if (!sid) return;
  const enteredAlt = next.is_alt && (!prev || !prev.is_alt);
  // alt-screen 进出的行号量纲不同（次屏 history_size=0），且 TUI 期间不存在 shell 输入；
  // 保留旧起点会把主屏提示符行错算，折叠收尾随之少折一段
  if (next.is_alt !== !!prev?.is_alt) resetInputTracking();
  const dimsChanged =
    !!prev && (prev.cols !== next.cols || prev.rows !== next.rows);
  const historyShrank = !!prev && next.history_rows < prev.history_rows;
  if (enteredAlt || dimsChanged || historyShrank) {
    resetFoldCache();
    cancelFoldsForSession(sid);
  } else if (next.is_alt && hasAnyFold(sid)) {
    resetFoldCache();
    cancelFoldsForSession(sid);
  }
  // 历史区满后继续输出会发生 ring buffer 轮转：line_no 映射整体平移（旧行被复用）。
  // 仅当历史行数不变、视口顶行号不变而内容指纹变化时判定为轮转，取消折叠并按需清缓存。
  if (
    prev &&
    hasAnyFold(sid) &&
    !next.is_alt &&
    next.history_rows > 0 &&
    prev.history_rows === next.history_rows &&
    prev.cols === next.cols &&
    prev.rows === next.rows &&
    prev.display_offset === next.display_offset
  ) {
    const prevTopNo = prev.history_rows + 1 - prev.display_offset;
    const nextTopNo = next.history_rows + 1 - next.display_offset;
    const a = prev.lines[0];
    const b = next.lines[0];
    if (
      prevTopNo === nextTopNo &&
      a &&
      b &&
      a.line_no === prevTopNo &&
      b.line_no === nextTopNo &&
      lineFingerprint(a) !== lineFingerprint(b)
    ) {
      resetFoldCache();
      cancelFoldsForSession(sid);
    }
  }
  // 折叠视图要求后端停在实时底部（display_offset=0）：任何来源把后端滚走时拉回，
  // 保持快照窗口始终是实时底部坐标系，折叠布局与取行索引不漂移。
  if (hasAnyFold(sid) && !next.is_alt && next.display_offset > 0) {
    pendingScroll = 0;
    invoke("term_scroll_to", { sessionId: sid, offset: 0 }).catch((err) =>
      console.warn(`term_scroll_to(0) failed for ${sid}:`, err),
    );
  }
  // 无折叠且上一帧布局也无折叠时不标脏：保持无折叠路径零布局重算开销
  if (hasAnyFold(sid) || (foldLayoutCache && foldLayoutCache.folds.length > 0)) {
    foldLayoutDirty = true;
  }
};

/** 计算某命令在当前快照下的输出范围（含最后一个命令动态到光标行之上）；不可折叠返回 null */
const outputRangeOfGroup = (group: CommandGroup, groups: readonly CommandGroup[], index: number, cursorLn: number) => {
  if (!groupHeaderValid(group)) return null;
  const outStart = group.endLine + 1;
  const next = groups[index + 1];
  const outEnd = next ? next.startLine - 1 : foldTailEndLine(cursorLn);
  if (outEnd < outStart) return null;
  return { outStart, outEnd, count: outEnd - outStart + 1 };
};

/** 列出当前所有可折叠命令（用于「折叠所有命令」与菜单启用判断） */
const listFoldableGroups = (): { group: CommandGroup; count: number }[] => {
  const snap = snapshot;
  const sid = props.sessionId;
  if (!snap || !sid || snap.is_alt) return [];
  const groups = getCommandGroups(sid);
  if (!groups || groups.length === 0) return [];
  const cursorLn = cursorLineNoOf(snap);
  const out: { group: CommandGroup; count: number }[] = [];
  for (let i = 0; i < groups.length; i++) {
    const range = outputRangeOfGroup(groups[i], groups, i, cursorLn);
    if (range) out.push({ group: groups[i], count: range.count });
  }
  return out;
};

/** 右键位置所属命令：命令行、输出区或折叠条；无法归属返回 null */
const commandGroupAtScreenRow = (
  row: number,
): { group: CommandGroup; folded: boolean; canFold: boolean } | null => {
  const snap = snapshot;
  const sid = props.sessionId;
  if (!snap || !sid || snap.is_alt) return null;
  const groups = getCommandGroups(sid);
  if (!groups || groups.length === 0) return null;
  const layout = ensureFoldLayout();
  // 折叠条直接按 groupStart 定位所属命令
  const bar = layout.folds.length ? foldBarAtScreenRow(row) : null;
  if (bar) {
    const g = groups.find((it) => it.startLine === bar.groupStart);
    if (!g) return null;
    return { group: g, folded: true, canFold: false };
  }
  const ln = lineNoAtScreenRow(row);
  if (!ln) return null;
  const cursorLn = cursorLineNoOf(snap);
  for (let i = 0; i < groups.length; i++) {
    const g = groups[i];
    const range = outputRangeOfGroup(g, groups, i, cursorLn);
    if (ln >= g.startLine && ln <= g.endLine) {
      const folded = isGroupFolded(sid, g.startLine);
      return { group: g, folded, canFold: !folded && range !== null };
    }
    if (range && ln >= range.outStart && ln <= range.outEnd) {
      const folded = isGroupFolded(sid, g.startLine);
      return { group: g, folded, canFold: !folded };
    }
  }
  return null;
};

/** 搜索定位事件：命中在折叠区先展开所属命令，再在虚拟/普通视口中居中 */
const onSearchLocate = (ev: Event) => {
  const e = ev as CustomEvent<SearchLocateDetail>;
  if (!e.detail || e.detail.sessionId !== props.sessionId) return;
  const sid = props.sessionId;
  const snap = snapshot;
  if (!sid || !snap) return;
  const layout = ensureFoldLayout();
  if (layout.folds.length === 0) return; // 无折叠视图：交回 SearchPanel 走 term_scroll_to
  const lineNo = e.detail.lineNo;
  const hidden = findHiddenFold(layout, lineNo);
  if (hidden) {
    // 直接展开该命令；若展开后已无折叠则只发一次后端定位，避免与中间态滚动 IPC 竞态
    unfoldGroup(sid, hidden.groupStart);
    foldLayoutDirty = true;
    const after = computeFoldLayout();
    foldLayoutCache = after;
    foldLayoutDirty = false;
    if (after.folds.length === 0) {
      foldViewTop = 0;
      foldPinnedBottom = true;
      scrollBackendToLine(lineNo, snap);
    } else {
      positionFoldViewAtLine(after, lineNo);
    }
  } else {
    positionFoldViewAtLine(layout, lineNo);
  }
  e.preventDefault();
  dirty = true;
};

/**
 * AI 模式的画布内交互（不使用任何 HTML 输入框 / 浮层）：
 * - 提示符行：机器人图标 + `❯` + 用户输入，逐字绘制，与正常敲命令的观感一致；
 * - 下方状态区像 `docker buildx build` 的实时进度：状态行 + 最近几行思考内容，
 *   高度固定在提示符下方，不会把终端输出顶走；
 * - 完成后列出 `1) … 2) … 3) …` 候选，数字键直接执行，Enter 执行选中项。
 */
/** 提示符前缀（占 4 格：机器人图标、空格、❯、空格） */
const AI_PROMPT_TEXT = `${nf(NERD.robot)} ❯ `;
const AI_PROMPT_CELLS = 4;
/** 状态行的转圈帧（Braille，等宽不抖动，与 docker/ora 的观感一致） */
const AI_SPIN = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/** 本次提问开始时间（performance.now），状态行据此显示已思考秒数 */
let aiStartedAt = 0;
/** 上次为 AI 转圈动画重绘的时间（约 12fps，避免每帧重画） */
let lastAiAnim = 0;

/** 显示宽度（格）：宽字符占 2 格，与 drawRun 的 advance 规则一致 */
const textCells = (text: string): number => {
  let n = 0;
  for (const ch of text) n += isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
  return n;
};

/** 截断到 maxCells 格（超出补省略号），避免文字压出画布 */
const truncCells = (text: string, maxCells: number): string => {
  if (maxCells <= 0) return "";
  if (textCells(text) <= maxCells) return text;
  let out = "";
  let n = 0;
  for (const ch of text) {
    const w = isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
    if (n + w > maxCells - 1) break;
    out += ch;
    n += w;
  }
  return `${out}…`;
};

/** 按格宽硬换行（保留换行符产生的空行），供思考过程与说明文字折行 */
const wrapCells = (text: string, maxCells: number): string[] => {
  const limit = Math.max(1, maxCells);
  const out: string[] = [];
  let line = "";
  let n = 0;
  for (const ch of text) {
    if (ch === "\n") {
      out.push(line);
      line = "";
      n = 0;
      continue;
    }
    const w = isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
    if (n + w > limit) {
      out.push(line);
      line = "";
      n = 0;
    }
    line += ch;
    n += w;
  }
  out.push(line);
  return out;
};

type AiLineKind = "status" | "body" | "cand" | "hint" | "error";
interface AiLine {
  text: string;
  kind: AiLineKind;
  /** 候选序号：选中态据此高亮整行 */
  index?: number;
}

/**
 * 组装状态区内容：状态行 / 思考过程（或说明）/ 候选命令 / 键位提示。
 * 高度不足时按优先级裁剪：先裁掉思考过程的头部（像 docker build 只留最近几行），
 * 再裁状态行，候选命令与键位提示始终保留。
 */
const buildAiPanel = (cols: number, avail: number): AiLine[] => {
  const status: AiLine[] = [];
  const body: AiLine[] = [];
  const cands: AiLine[] = [];
  const hint: AiLine[] = [];

  if (ai.error) {
    status.push({ text: `${nf(NERD.robot)} ${ai.error}`, kind: "error" });
  } else if (ai.loading) {
    const secs = aiStartedAt ? (performance.now() - aiStartedAt) / 1000 : 0;
    const spin = AI_SPIN[Math.floor(performance.now() / 90) % AI_SPIN.length];
    status.push({ text: `${spin} ${t("term.ai.thinking", { secs: secs.toFixed(1) })}`, kind: "status" });
  } else if (ai.reply) {
    const n = ai.reply.commands.length;
    status.push({
      text: `${nf(NERD.robot)} ${n ? t("term.ai.commandsReady", { n }) : t("term.ai.noCommands")}`,
      kind: "status",
    });
  }

  // 思考过程：只贴最近几行（下方按剩余高度取尾部），结果出来后换成说明文字
  const think = ai.loading ? ai.reasoning || ai.streamContent : "";
  if (think) {
    for (const l of wrapCells(think.trimEnd(), Math.max(4, cols - 2))) {
      body.push({ text: l, kind: "body" });
    }
  } else if (!ai.loading && ai.reply?.explanation) {
    for (const l of wrapCells(ai.reply.explanation.trimEnd(), Math.max(4, cols))) {
      body.push({ text: l, kind: "body" });
    }
  }

  const cmds = ai.reply?.commands ?? [];
  cmds.forEach((cmd, i) => {
    const one = cmd.command.replace(/\r?\n/g, " ⏎ ");
    cands.push({ text: `  ${i + 1}) ${one}`, kind: "cand", index: i });
  });
  if (cmds.length) {
    const pick =
      cmds.length > 1 ? t("term.ai.runRange", { n: cmds.length }) : t("term.ai.runFirst");
    hint.push({ text: `  ${t("term.ai.hintRun", { pick })}`, kind: "hint" });
  } else if (ai.reply || ai.error) {
    hint.push({ text: `  ${t("term.ai.hintAsk")}`, kind: "hint" });
  } else if (ai.loading) {
    hint.push({ text: `  ${t("term.ai.hintCancel")}`, kind: "hint" });
  }

  const must = [...cands, ...hint];
  if (status.length + must.length > avail) return must.slice(0, Math.max(0, avail));
  const room = avail - status.length - must.length;
  const keptBody = room > 0 ? body.slice(Math.max(0, body.length - room)) : [];
  return [...status, ...keptBody, ...cands, ...hint];
};

/**
 * 绘制 AI 提示符行与状态区（draw() 末尾调用，覆盖终端同区域内容）。
 * 全部走 Canvas：没有 DOM 控件，缩放/滚动/切主题都与终端网格同步。
 */
const drawAiOverlay = (context: CanvasRenderingContext2D, gw: number, viewW: number) => {
  const snap = snapshot;
  if (!aiActive.value || !snap) return;
  // 全屏程序 / 回看历史时提示符不在实时区，不绘制（键盘侧也会同步退出 AI 模式）
  if (snap.is_alt || snap.display_offset > 0) return;
  const layout = ensureFoldLayout();
  if (layout.folds.length > 0 && !isFoldAtBottom(layout)) return;
  const row = layout.folds.length > 0 ? cursorScreenRow() : Math.max(0, snap.cursor_y);
  if (row < 0 || row >= snap.rows) return;
  // 提示符与正文同样落在标记区右侧，避免与终端正文的左侧留白错位
  const aiX = gw + contentShiftX();
  const width = Math.max(0, viewW - aiX);
  const cols = Math.max(1, Math.floor(width / cellW));
  const rowY = row * cellH;
  const baseline = (y: number) => y + cellH - (cellH - fontPx) / 2 - 2;
  context.font = FONT;
  context.textAlign = "left";
  context.globalAlpha = 1;
  context.fillStyle = AI_ROW_BG;
  context.fillRect(gw, rowY, viewW - gw, cellH);

  // 提示符：机器人图标 + ❯（accent），后面接用户输入（正文色）
  context.fillStyle = AI_ACCENT;
  context.fillText(AI_PROMPT_TEXT, aiX, baseline(rowY));
  const inputX = aiX + AI_PROMPT_CELLS * cellW;
  const maxInputCells = Math.max(1, cols - AI_PROMPT_CELLS);
  const inputCells = textCells(ai.input);
  let shown = ai.input;
  // 输入超宽时从头部裁掉：只看光标附近的尾部，与终端行内输入的观感一致
  if (inputCells > maxInputCells) {
    let skip = inputCells - maxInputCells;
    while (skip > 0 && shown.length) {
      skip -= isWide(shown.codePointAt(0) ?? 0) ? 2 : 1;
      shown = shown.slice(1);
    }
  }
  if (shown) {
    context.fillStyle = DEFAULT_FG;
    context.fillText(shown, inputX, baseline(rowY));
  } else if (!ai.loading) {
    context.fillStyle = AI_FAINT;
    context.fillText(
      truncCells(t("term.ai.placeholder"), maxInputCells),
      inputX,
      baseline(rowY),
    );
  }
  // 竖线光标：沿用终端闪烁节奏，始终停在输入末尾
  const caretCols = Math.min(textCells(shown), maxInputCells);
  const caretX = inputX + caretCols * cellW;
  if (blinkOn) {
    context.fillStyle = AI_ACCENT;
    context.fillRect(caretX, rowY + 2, Math.max(1, Math.round(cellW * 0.14)), cellH - 4);
  }
  // IME 候选窗跟随 AI 光标，而不是被覆盖的 shell 光标
  const ime = imeEl.value;
  if (ime) {
    const left = `${caretX}px`;
    const top = `${rowY}px`;
    if (ime.style.left !== left) ime.style.left = left;
    if (ime.style.top !== top) ime.style.top = top;
  }

  // 状态区：优先挂在提示符下方；下方行数不够（提示符本就贴在屏幕底部）时整块翻到上方，
  // 像 `docker buildx build` 的构建日志那样从命令行的上方往上长。
  const below = snap.rows - row - 1;
  const above = row;
  if (below <= 0 && above <= 0) return;
  const lines = buildAiPanel(cols, Math.max(below, above, 1));
  if (!lines.length) return;
  // 优先下方；下方放不下再放上方；两侧都放不下则取较大一侧并裁剪内容
  let useBelow: boolean;
  if (lines.length <= below) useBelow = true;
  else if (lines.length <= above) useBelow = false;
  else useBelow = below >= above;
  const side = useBelow ? below : above;
  // 该侧放不下时按该侧高度重排，让思考过程保留最新的尾部而不是被截掉结尾
  const fitted = lines.length > side ? buildAiPanel(cols, side) : lines;
  const drawn = fitted.slice(0, Math.max(0, Math.min(fitted.length, side)));
  if (!drawn.length) return;
  const panelTop = useBelow ? rowY + cellH : rowY - drawn.length * cellH;
  const panelH = drawn.length * cellH;
  context.fillStyle = AI_PANEL_BG;
  context.fillRect(gw, panelTop, Math.max(0, viewW - gw), panelH);
  // 左侧强调竖条：标出这是 AI 状态区，与终端输出区分；与正文一起落在标记区右侧
  const panelX = gw + contentShiftX();
  context.fillStyle = AI_ACCENT;
  context.fillRect(panelX, panelTop, Math.max(1, Math.round(cellW * 0.14)), panelH);
  drawn.forEach((line, i) => {
    const y = panelTop + i * cellH;
    if (line.kind === "cand" && line.index === ai.selectedIndex) {
      context.fillStyle = AI_CAND_BG;
      context.fillRect(gw, y, Math.max(0, viewW - gw), cellH);
    }
    context.fillStyle =
      line.kind === "status"
        ? AI_ACCENT
        : line.kind === "body"
          ? AI_DIM
          : line.kind === "cand"
            ? line.index === ai.selectedIndex
              ? AI_ACCENT
              : DEFAULT_FG
            : line.kind === "error"
              ? AI_DANGER
              : AI_FAINT;
    context.fillText(truncCells(line.text, cols - 1), panelX + Math.round(cellW * 0.7), baseline(y));
  });
};

// ===== AI 模式：画布内接管输入 =====
// 进入/退出：收起历史候选并标脏重绘；退出时把焦点还给终端 IME 承载层。
watch(aiActive, (active) => {
  dirty = true;
  if (active) hideSuggest();
  if (props.active) nextTick(() => imeEl.value?.focus({ preventScroll: true }));
});
// 思考计时以本次提问起点为准（loading 由 false → true 时重置）
watch(
  () => ai.loading,
  (busy) => {
    aiStartedAt = busy ? performance.now() : 0;
    dirty = true;
  },
);
// AI 状态任何变化都只需标脏，由 rAF 循环统一重绘
watch(
  () =>
    [
      ai.input,
      ai.loading,
      ai.streaming,
      ai.reasoning,
      ai.streamContent,
      ai.error,
      ai.reply,
      ai.selectedIndex,
    ] as const,
  () => {
    dirty = true;
  },
);
// 切换 tab / 断线时退出该会话的 AI 模式，避免后台终端残留 AI 状态
watch(
  () => props.active,
  (active) => {
    if (!active && aiActive.value) ai.close();
  },
);
watch(
  () => props.disconnected,
  (gone) => {
    if (gone && ai.targetSessionId === props.sessionId) ai.close();
  },
);

/** 折叠按钮：圆角方框内画「－」（展开态，点击折叠）或「＋」（折叠态，点击展开），对齐代码块的折叠按钮观感 */
const drawFoldToggle = (xLeft: number, rowY: number, folded: boolean): void => {
  const c = ctx;
  if (!c) return;
  const zoneW = FOLD_INDENT_CELLS * cellW;
  // 方框边长同时受行高与缩进区限制，字号缩放后仍居中且不压到命令文字
  const size = Math.min(cellH * 0.72, zoneW * 0.86);
  const half = size / 2;
  const cx = xLeft + zoneW / 2;
  const cy = rowY + cellH / 2;
  const x0 = cx - half;
  const y0 = cy - half;
  const x1 = cx + half;
  const y1 = cy + half;
  const r = size * 0.24;
  c.save();
  c.strokeStyle = FOLD_MARK_FG;
  c.lineWidth = Math.max(1, cellH * 0.07);
  c.lineCap = "round";
  c.lineJoin = "round";
  c.beginPath();
  c.moveTo(x0 + r, y0);
  c.arcTo(x1, y0, x1, y1, r);
  c.arcTo(x1, y1, x0, y1, r);
  c.arcTo(x0, y1, x0, y0, r);
  c.arcTo(x0, y0, x1, y0, r);
  c.closePath();
  c.stroke();
  // 减号贯通方框中部；折叠态再多一道竖线成加号，语义与编辑器折叠按钮一致
  const arm = size * 0.28;
  c.beginPath();
  c.moveTo(cx - arm, cy);
  c.lineTo(cx + arm, cy);
  if (folded) {
    c.moveTo(cx, cy - arm);
    c.lineTo(cx, cy + arm);
  }
  c.stroke();
  c.restore();
};

/** 收拢行折线：竖线自行顶接到箭头中心，再右折到提示文字前，形成 tree 风格的 └ */
const drawFoldElbow = (xLeft: number, rowY: number): void => {
  const c = ctx;
  if (!c) return;
  const zoneW = FOLD_INDENT_CELLS * cellW;
  const cx = xLeft + zoneW / 2;
  const cy = rowY + cellH / 2;
  c.save();
  c.strokeStyle = FOLD_MARK_FG;
  c.lineWidth = Math.max(1, cellH * 0.09);
  c.lineCap = "round";
  c.lineJoin = "round";
  c.beginPath();
  c.moveTo(cx, rowY);
  c.lineTo(cx, cy);
  c.lineTo(xLeft + zoneW * 0.85, cy);
  c.stroke();
  c.restore();
};

/** 命令块输出行的左侧竖线：与命令行「－/＋」方框同一条竖轴，把命令行与它的输出串成一块 */
const drawBlockSpine = (xLeft: number, rowY: number): void => {
  const c = ctx;
  if (!c) return;
  const cx = xLeft + (FOLD_INDENT_CELLS * cellW) / 2;
  c.save();
  c.strokeStyle = FOLD_MARK_FG;
  c.lineWidth = Math.max(1, cellH * 0.09);
  c.beginPath();
  c.moveTo(cx, rowY);
  c.lineTo(cx, rowY + cellH);
  c.stroke();
  c.restore();
};

const draw = () => {
  const canvas = canvasEl.value;
  if (!canvas || !ctx || !snapshot) return;
  // 快照尺寸（后端 grid）与画布几何（按容器像素算出的行列）不一致时，说明后端还没
  // 追上窗口尺寸：此时画面只占画布左上角一块（看着像「终端缩在一角」）。
  // 这里主动补发一次 resize 让后端尽快追上来——`resizeTimer` 非空表示已有待发请求，
  // 不重复触发（否则每帧重置防抖定时器，请求永远发不出去）。
  // 隐藏 tab 尚未量到真实几何（cols=0）时不触发：避免用占位/未知尺寸反复下发 resize
  if (cols >= 2 && (snapshot.cols !== cols || snapshot.rows !== rows)) {
    if (!resizeTimer) scheduleResize();
  }
  const viewW = canvas.width / dpr;
  const viewH = canvas.height / dpr;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.imageSmoothingEnabled = false; // 9.7.5 终端像素禁抗锯齿
  // 每帧重设：canvas.width/height 变化会清空 context 状态，且 drawRun 重设 font 后需保持
  if ("letterSpacing" in ctx) ctx.letterSpacing = `${glyphSpacing}px`;
  ctx.fillStyle = DEFAULT_BG;
  ctx.fillRect(0, 0, viewW, viewH);
  ctx.textBaseline = "alphabetic";
  ctx.textAlign = "left";

  // 折叠布局：无折叠走原快照行路径；有折叠时按虚拟行缓冲绘制（零 clone）
  const layout = ensureFoldLayout();
  const foldActive = layout.folds.length > 0;
  if (foldActive) prepareFoldRows(layout);

  // 行号宽度已在会话创建时按「回滚上限 + 最大行数」一次性预留（见 computeLineNoWidth），
  // 会话内不再随最大行号增长而改宽：中途加宽会缩小 cols → resize_session → ConPTY reflow
  // 与 readline 重画，导致命令输出中途出现空白行、重复提示符（行号 99→100 时必现）。
  // 这里仅做兜底诊断：理论上不会超出预留宽度。
  if (panel.showLineNumbers) {
    let maxLn = 0;
    for (const l of snapshot.lines) if (l.line_no > maxLn) maxLn = l.line_no;
    const needLn = Math.max(LINE_NO_MIN, String(maxLn).length);
    if (needLn > lineNoWidth) {
      ct(`LINE_NO_WIDTH_OVER need=${needLn} width=${lineNoWidth} max=${maxLn}`);
    }
  }
  // gutter（行号/时间）宽度：开启增强时终端内容右移；alt-screen 不绘制但空间仍预留，避免终端宽度抖动
  const gw = gutterChars(panel.showLineNumbers, panel.showTimestamps, lineNoWidth) * cellW;
  const baseline = (rh: number) => rh + cellH - (cellH - fontPx) / 2 - 2;
  const showGutter = !snapshot.is_alt && (panel.showLineNumbers || panel.showTimestamps);
  /** 绘制单行 gutter：时间（最左侧）+ 行号（右对齐）；rowY 为屏上行像素 y */
  const drawGutter = (lineNo: number, timestamp: number, rowY: number) => {
    const c = ctx;
    if (!showGutter || !c) return;
    c.font = FONT;
    c.globalAlpha = 1;
    const rightEdge = gw - cellW; // 右留白 1 格
    if (panel.showLineNumbers) {
      c.fillStyle = GUTTER_LN_COLOR;
      c.textAlign = "right";
      c.fillText(lineNo.toString(), rightEdge, baseline(rowY));
      c.textAlign = "left";
    }
    if (panel.showTimestamps) {
      const t = fmtTime(timestamp);
      if (t) {
        c.fillStyle = GUTTER_TS_COLOR;
        c.textAlign = "left";
        c.fillText(`[${t}]`, 0, baseline(rowY));
      }
    }
  };
  // gutter 下界（按屏上行 line.row 判断）= 光标在当前视口内的屏上行，滚出视口底时钳到底：
  // 光标屏上行 = cursor_y + display_offset（cursor_y 是实时底部坐标系的光标行，回看时视口整体上移
  // display_offset 行）。offset=0 时退化为 cursor_y。仅标注该行及其之上，光标下方从未写入的
  // 留白行不画——即便回看时留白进入视口也不能冒出时间/行号（DEF-01）。
  // 旧实现用 `display_offset > 0 ? rows-1 : cursor_y` 无条件放开下界，回看时把留白行整片画上时间；
  // 更早实现用 `cursor_y - display_offset` 则是「内容行」量纲、与 line.row 不同源，导致只有视口
  // 顶部一小段有行号。本式以 snapshot.window_top 推导的坐标约定统一两者。
  const inputRow = Math.min(snapshot.rows - 1, snapshot.cursor_y + snapshot.display_offset);
  const cursorLn = cursorLineNoOf(snapshot);
  // 左侧 2 格标记区：命令行画「－/＋」折叠按钮，命令块的输出行画层级竖线，其余行留空；
  // 整屏内容统一右移，标记区不压正文（alt-screen 不缩进，见 contentShiftX）
  const cmdGroups = snapshot.is_alt || !props.sessionId ? null : getCommandGroups(props.sessionId);
  // 同一命令块会连续命中多行：每帧按命令组缓存一次内容身份校验，避免逐行重复解析命令头文本
  const groupOkCache = new Map<number, boolean>();
  const groupOk = (g: CommandGroup): boolean => {
    let ok = groupOkCache.get(g.startLine);
    if (ok === undefined) {
      ok = groupHeaderValid(g);
      groupOkCache.set(g.startLine, ok);
    }
    return ok;
  };
  /** 自动折行行右侧空隙内的换行标识：纯 Canvas 叠加，不属于终端网格文本，
   *  因此不参与选区、复制、搜索与链接识别（拖到空隙只会选到本行末列）。 */
  const drawWrapMark = (line: RowLine, rowY: number): void => {
    const snap = snapshot;
    if (!line.wrapped || !snap || snap.is_alt) return;
    const c = ctx;
    if (!c) return;
    const x = gw + contentShiftX() + snap.cols * cellW + WRAP_MARK_GAP_PX;
    c.font = FONT;
    c.fillStyle = GUTTER_LN_COLOR;
    c.globalAlpha = 0.8;
    c.fillText("↪", x, baseline(rowY));
    c.globalAlpha = 1;
  };
  const drawLineMarker = (line: RowLine, rowY: number): void => {
    if (!cmdGroups || !props.sessionId) return;
    const hit = commandBlockAtLine(line.line_no);
    if (!hit || !groupOk(hit.group)) return;
    if (hit.isCommand) {
      if (hit.group.startLine !== line.line_no) return;
      const folded = isGroupFolded(props.sessionId, hit.group.startLine);
      const range = folded ? null : outputRangeOfGroup(hit.group, cmdGroups, hit.index, cursorLn);
      // 无输出可收起的命令（cd/clear）只留对齐缩进，不给会误导的按钮
      if (folded || range) drawFoldToggle(gw, rowY, folded);
      return;
    }
    // 输出行：只在该命令的输出区间内画竖线（最后一条止于当前输入行之上，不画到提示符行）
    const outStart = hit.group.endLine + 1;
    const next = cmdGroups[hit.index + 1];
    const outEnd = next ? next.startLine - 1 : foldTailEndLine(cursorLn);
    if (line.line_no >= outStart && line.line_no <= outEnd) drawBlockSpine(gw, rowY);
  };
  if (foldActive) {
    for (let r = 0; r < rows; r++) {
      const rowY = r * cellH;
      const bar = rowFoldBuf[r];
      if (bar) {
        // 收拢行：不铺底色，只画「└ 已折叠 N 行」折线与弱化文字；点击/右键归属由 onMouseDown/onContextMenu 处理
        drawFoldElbow(gw, rowY);
        ctx.fillStyle = FOLD_BAR_FG;
        ctx.font = FONT;
        ctx.globalAlpha = 1;
        ctx.textAlign = "left";
        const textX = gw + FOLD_INDENT_CELLS * cellW;
        const maxCells = Math.max(1, Math.floor((viewW - textX) / cellW));
        ctx.fillText(truncCells(t("term.fold.bar", { n: bar.count }), maxCells), textX, baseline(rowY));
        continue;
      }
      const line = rowLineBuf[r];
      if (!line) continue;
      if (line.line_no <= cursorLn) drawGutter(line.line_no, line.timestamp, rowY);
      // 整屏内容右移标记区宽度，标记区里按行画折叠按钮 / 层级竖线
      drawLineMarker(line, rowY);
      drawLineText(line, rowY, gw + contentShiftX());
      drawWrapMark(line, rowY);
    }
  } else {
    for (const line of snapshot.lines) {
      const rowY = line.row * cellH;
      // gutter：时间（最左侧，方括号括起）+ 行号（右对齐）；alt-screen 或关闭时不画
      if (line.row <= inputRow) drawGutter(line.line_no, line.timestamp, rowY);
      drawLineMarker(line, rowY);
      drawLineText(line, rowY, gw + contentShiftX());
      drawWrapMark(line, rowY);
    }
  }

  // 用户主动输入的命令加粗：叠在终端文字之上，字符高亮/选区/搜索高亮仍按原层级覆盖其下
  drawCommandBold(gw);

  // 字符高亮标记：垫在文本之上、瞬时选区之下。只画内容身份（指纹+时间戳）仍一致的行，
  // 防止 line_no 在 scrollback 满后被复用于别的内容时高亮贴错行。零分配：指纹逐码元算。
  const marks = getCharMarks(props.sessionId ?? "");
  if (marks) {
    const paintMarks = (line: RowLine, rowY: number) => {
      const c = ctx;
      if (!c) return;
      const fp = lineFingerprint(line);
      // 折叠命令行整体右移，高亮底块要跟着文字走
      const shift = contentShiftX();
      for (const [hex, byLine] of marks) {
        const mark = byLine.get(line.line_no);
        if (!mark || mark.fingerprint !== fp || mark.ts !== line.timestamp) continue;
        const fill = MARK_FILL.get(hex);
        if (!fill) continue;
        c.fillStyle = fill;
        for (const r of mark.ranges) {
          if (r.c1 > r.c0) {
            c.fillRect(gw + shift + r.c0 * cellW, rowY, (r.c1 - r.c0) * cellW, cellH);
          }
        }
      }
    };
    if (foldActive) {
      for (let r = 0; r < rows; r++) {
        const line = rowLineBuf[r];
        if (line) paintMarks(line, r * cellH);
      }
    } else {
      for (const line of snapshot.lines) paintMarks(line, line.row * cellH);
    }
  }

  // 选区：文本之后、光标之前画，保证光标始终盖在选区之上
  const n = normSelection();
  if (n) {
    ctx.fillStyle = SELECTION_COLOR;
    const paintSelection = (line: RowLine, rowY: number) => {
      const c = ctx;
      const sc = snapshot;
      if (!c || !sc) return;
      // 选区按绝对内容行号定位：持续输出把内容顶上滚时，高亮随内容一起上移
      const ln = line.line_no;
      if (ln < n.r0 || ln > n.r1) return;
      // 折叠命令行有缩进，选区底块跟随文字右移
      const shift = contentShiftX();
      let cs: number, ce: number;
      if (n.column) {
        // 列选择：逐行固定列区间，不随行号变化
        cs = n.c0;
        ce = n.c1;
      } else if (n.r0 === n.r1) {
        cs = n.c0;
        ce = n.c1;
      } else if (ln === n.r0) {
        cs = n.c0;
        ce = sc.cols;
      } else if (ln === n.r1) {
        cs = 0;
        ce = n.c1;
      } else {
        cs = 0;
        ce = sc.cols;
      }
      if (ce > cs) c.fillRect(gw + shift + cs * cellW, rowY, (ce - cs) * cellW, cellH);
    };
    if (foldActive) {
      for (let r = 0; r < rows; r++) {
        const line = rowLineBuf[r];
        if (line) paintSelection(line, r * cellH);
      }
    } else {
      for (const line of snapshot.lines) paintSelection(line, line.row * cellH);
    }
  }

  // 滚动条：视觉对齐侧栏 overlayScrollbar —— 10px 宽、贴右边界、胶囊圆角
  // 位置用 canvas.clientWidth（实际 CSS 显示宽度）而非 canvas.width/dpr（位图尺寸），
  // 避免 Math.floor + DPR 取整造成的右边界亚像素缝隙
  const thumb = foldActive
    ? foldScrollbarThumb(viewH, layout)
    : scrollbarThumb(viewH, snapshot.history_rows, snapshot.display_offset, snapshot.rows);
  if (thumb) {
    const scrollbarW = SCROLLBAR_W;
    const radius = scrollbarW / 2;
    ctx.globalAlpha = scrollbar.alpha;
    ctx.fillStyle = SCROLLBAR_COLOR;
    const actualCssW = canvas.clientWidth; // 实际显示宽度（含小数），绝对贴边
    const x = actualCssW - scrollbarW;
    const y = thumb.y;
    const h = Math.max(thumb.h, radius * 2);
    // 胶囊形
    ctx.beginPath();
    ctx.moveTo(x + radius, y);
    ctx.lineTo(x + scrollbarW - radius, y);
    ctx.arc(x + scrollbarW - radius, y + radius, radius, -Math.PI / 2, 0);
    ctx.lineTo(x + scrollbarW, y + h - radius);
    ctx.arc(x + scrollbarW - radius, y + h - radius, radius, 0, Math.PI / 2);
    ctx.lineTo(x + radius, y + h);
    ctx.arc(x + radius, y + h - radius, radius, Math.PI / 2, Math.PI);
    ctx.lineTo(x, y + radius);
    ctx.arc(x + radius, y + radius, radius, Math.PI, -Math.PI / 2);
    ctx.closePath();
    ctx.fill();
    ctx.globalAlpha = 1;
  }

  // 搜索命中高亮：按 1-based 绝对行号粘附内容（滚动时跟随）；全部命中淡色、当前跳转项更醒目。
  const sh = getSearchHighlights(props.sessionId ?? "");
  if (sh) {
    const paintSearch = (line: RowLine, rowY: number) => {
      const c = ctx;
      if (!c) return;
      const ranges = sh.byLine.get(line.line_no);
      if (!ranges) return;
      const text = line.runs.map((r) => r.text).join("");
      // 折叠命令行有缩进，命中底色跟随文字右移
      const shift = contentShiftX();
      for (const m of ranges) {
        const cs = charIndexToCol(text, m.start);
        const ce = charIndexToCol(text, m.end);
        if (ce <= cs) continue;
        const active = sh.active?.lineNo === line.line_no && sh.active.start === m.start;
        c.fillStyle = active ? SEARCH_ACTIVE_COLOR : SEARCH_MATCH_COLOR;
        c.fillRect(gw + shift + cs * cellW, rowY, (ce - cs) * cellW, cellH);
      }
    };
    if (foldActive) {
      for (let r = 0; r < rows; r++) {
        const line = rowLineBuf[r];
        if (line) paintSearch(line, r * cellH);
      }
    } else {
      for (const line of snapshot.lines) paintSearch(line, line.row * cellH);
    }
  }

  // 链接悬停反馈：Ctrl 悬停命中时在文字下方画一条主题强调色下划线（画在选区/搜索之上、光标之下）。
  // 自动折行的链接视为同一个整体：同一链接在折行链各物理行上的片段一起画下划线，不随指针所在行变化。
  if (hoverLinkRows > 0 && hoverLinkG1 > hoverLinkG0 && linkInteractionAllowed()) {
    const shift = contentShiftX();
    const underlineH = Math.max(1, Math.round(cellH * 0.08));
    const hCols = snapshot.cols;
    if (hCols > 0) {
      ctx.fillStyle = LINK_HOVER_COLOR;
      for (let i = 0; i < hoverLinkRows; i++) {
        const rowStart = i * hCols;
        const rowEnd = rowStart + hCols;
        if (hoverLinkG1 <= rowStart) break;
        if (hoverLinkG0 >= rowEnd) continue;
        const lineNo = hoverLinkStartNo + i;
        const screenRow = screenRowOfLineNo(layout, lineNo);
        if (screenRow < 0) continue;
        const hoverLine = lineAtScreenRow(screenRow);
        if (!hoverLine || hoverLine.line_no !== lineNo) continue;
        const c0 = Math.max(hoverLinkG0, rowStart) - rowStart;
        const c1 = Math.min(hoverLinkG1, rowEnd) - rowStart;
        if (c1 <= c0) continue;
        ctx.fillRect(
          gw + shift + c0 * cellW,
          screenRow * cellH + cellH - underlineH,
          (c1 - c0) * cellW,
          underlineH,
        );
      }
    }
  }

  // 光标：永远最后绘制，保证盖在选区/搜索高亮之上。
  // 坐标严格取后端快照，不做 clamp / 自动滚底：历史上为掩盖光标错位加的兜底
  // （越界时画到末行并 term_scroll_to(0)）会在 resize/重绘瞬间主动搬动视口，
  // 反而造成「发现时位置已经错了」。越界那一帧干脆不画，等下一帧快照自愈。
  const cx = snapshot.cursor_x;
  // 屏上行 = 实时底部坐标系光标行 + 滚动偏移（与 snapshot.lines 的行号窗口映射同源）
  const cy = foldActive ? cursorScreenRow() : snapshot.cursor_y + snapshot.display_offset;
  const cursorVisible = foldActive
    ? cy >= 0 && cy < snapshot.rows
    : snapshot.display_offset === 0;
  if (cx >= 0 && cx < snapshot.cols && cy >= 0 && cy < snapshot.rows && cursorVisible) {
    // 光标所在行若是命令行（回车后回显还没跟上的一帧），文字已右移缩进，光标/IME 承载层同步右移
    const cursorShift = contentShiftX();
    // 光标显示条件：普通 tab 靠 props.active；群发分块 active 恒 false（避免挂载抢焦点），
    // 改为实时读 DOM 焦点（document.activeElement），不依赖组件自己维护的焦点状态——后者在群发分块间
    // 切换时 blur 可能丢失导致多个分块同时判定为聚焦、同时闪光标。
    // 实时判断保证任何时刻至多一个分块画光标（DOM 焦点唯一）。
    const hasImeFocus = !!imeEl.value && document.activeElement === imeEl.value;
    if (blinkOn && (props.active || hasImeFocus)) {
      const gx = gw + cx * cellW + cursorShift;
      const gy = cy * cellH;
      ctx.fillStyle = CURSOR_COLOR;
      if (cfg.config.cursorStyle === "bar") {
        ctx.fillRect(gx, gy, Math.max(1, Math.round(cellW * 0.14)), cellH);
      } else if (cfg.config.cursorStyle === "underline") {
        ctx.fillRect(gx, gy + cellH - 2, cellW, 2);
      } else {
        ctx.fillRect(gx, gy, cellW, cellH);
      }
    }
    const ime = imeEl.value;
    if (ime) {
      const left = `${gw + cx * cellW + cursorShift}px`;
      const top = `${cy * cellH}px`;
      if (ime.style.left !== left) ime.style.left = left;
      if (ime.style.top !== top) ime.style.top = top;
    }
  }

  // AI 模式：提示符行 + 状态区画在最上层，盖住同区域的 shell 内容与光标
  drawAiOverlay(ctx, gw, viewW);
};

/** rAF 循环：入口先 flush 滚轮累积 + 查脏标记，无事直接跳过（9.7.4 禁止每帧重画） */
const loop = () => {
  // 折叠布局每帧取缓存引用（未标脏时 O(1)），供自动滚屏 / 滚轮路由 / 闪烁判断共用
  const loopLayout = snapshot ? ensureFoldLayout() : null;
  const loopFoldActive = !!loopLayout && loopLayout.folds.length > 0;
  // 拖拽选择自动滚屏：鼠标停在视口顶/底外且有屏幕外内容时，逐帧滚动并扩展选区焦点
  if (selecting && snapshot && canvasEl.value) {
    const snap = snapshot;
    const rect = canvasEl.value.getBoundingClientRect();
    const overTop = rect.top - dragClientY; // >0：在顶外，应回看更老历史
    const overBottom = dragClientY - rect.bottom; // >0：在底外，应回实时区
    if (overTop > 0 || overBottom > 0) {
      const dir = overTop > 0 ? 1 : -1; // 1=向上(看历史,delta>0)；-1=向下(实时,delta<0)
      const overPx = Math.max(overTop, overBottom);
      const step = Math.min(8, Math.max(1, Math.round(overPx / cellH))); // 离边界越远滚越快
      if (loopFoldActive) {
        const beforeTop = foldViewTop;
        scrollFoldView(dir * step);
        if (foldViewTop !== beforeTop) {
          const edges = visibleLineEdges();
          if (selection && edges) {
            selection.er = dir > 0 ? edges.first : edges.last;
            // 列选择保持焦点列不变，越界只延伸行范围
            if (!selection.column) selection.ec = dir > 0 ? 0 : snap.cols;
          }
          scrollbar.lastTouch = performance.now();
          dirty = true;
        }
      } else {
        // 预测滚动后的 offset 并 clamp 到 [0, history_rows]
        const newOff = Math.min(snap.history_rows, Math.max(0, snap.display_offset + dir * step));
        const actual = newOff - snap.display_offset;
        if (actual !== 0) {
          pendingScroll += actual; // 复用现有 IPC 合并通道（每帧至多一次 term_scroll）
          // 焦点粘在视口边界行（按内容行号 line_no），选区随内容自动延伸；
          // 边界内容随滚动逐帧变化，下一帧快照到达后会再次校准到新的边界行
          if (selection) {
            const edge = dir > 0 ? snap.lines[0] : snap.lines[snap.lines.length - 1];
            if (edge) {
              selection.er = edge.line_no;
              // 流式选区向上越界选到边界行行首、向下越界选到行尾；列选择保持焦点列
              if (!selection.column) selection.ec = dir > 0 ? 0 : snap.cols;
            }
          }
          scrollbar.lastTouch = performance.now();
          dirty = true;
        }
      }
    }
  }
  // 光标闪烁：实时区按 530ms 周期翻转可见性；回看历史时强制常亮（避免滚动时闪烁干扰阅读）
  if (snapshot && isAtLiveBottom() && cfg.config.cursorBlink) {
    const now = performance.now();
    if (now - lastBlinkToggle >= 530) {
      lastBlinkToggle = now;
      blinkOn = !blinkOn;
      dirty = true;
    }
  } else if (!blinkOn) {
    blinkOn = true;
  }
  if (pendingScroll !== 0) {
    const delta = pendingScroll;
    pendingScroll = 0;
    if (loopFoldActive) {
      // 折叠态滚动只动本地虚拟视口，不发 IPC（后端保持实时底部）
      scrollFoldView(delta);
    } else {
      // 一帧内的多次滚轮合并为一次 IPC（正 delta 回看历史，负 delta 向实时区）
      invoke("term_scroll", { sessionId: props.sessionId, delta }).catch((err) =>
        console.warn(`term_scroll failed for ${props.sessionId}:`, err),
      );
    }
  }
  // AI 思考中：状态行的转圈与计时需要持续重绘（约 12fps，仅 AI 模式开启时）
  if (aiActive.value && ai.loading) {
    const now = performance.now();
    if (now - lastAiAnim >= 80) {
      lastAiAnim = now;
      dirty = true;
    }
  }
  if (dirty) {
    dirty = false;
    draw();
  }
  // 滚动条亮度平滑插值：每帧向目标值逼近，全程无跳变
  {
    const idleMs = performance.now() - scrollbar.lastTouch;
    let target = 0.55; // 空闲自然态
    if (draggingScrollbar) {
      target = 1; // 拖拽按住最亮
    } else if (idleMs < 300) {
      // 刚滚完：idle 0→300ms 线性从 1.0 滑到 0.75
      target = 1 - (idleMs / 300) * 0.25;
    } else if (idleMs < 1100) {
      // 继续衰减：300→1100ms 从 0.75 滑到 0.55
      target = 0.75 - ((idleMs - 300) / 800) * 0.2;
    }
    // 指数逼近：每帧拉进 20% 距离，天然平滑（类似 CSS transition）
    scrollbar.alpha += (target - scrollbar.alpha) * 0.2;
    // 还没稳定就强制重绘（滚动条正在变亮/变暗）；snapshot 在首帧输出前为 null，
    // 必须先判空再取 history_rows，否则可选链会让比较右侧变成 number | undefined
    if (Math.abs(target - scrollbar.alpha) > 0.005 && hasScrollableContent()) {
      draw();
    }
  }
  raf = requestAnimationFrame(loop);
};

// ===== 命令行缓冲 + 命令历史前缀补全（内存 Trie，启动时载入高频命令） =====

/** 当前命令行缓冲：Enter 时提交到命令历史（跨 pane 统一存储） */
let lineBuf = "";
/** 缓冲是否已不可信：方向键 / Home / End / 删除 / Ctrl 编辑键由 shell 处理，
 *  会移动光标或改写行内容，缓冲不再与画面逐字对应（Enter 时只拿它补全回显滞后） */
let bufferStale = false;
/** 本次输入期间是否按过 Tab：Shell 侧补全会改写输入行，回显滞后时无法确认行上内容，
 *  回车改写的退格数会算错，故此时保守放弃改写（见 Enter 分支的 rewritable） */
let tabSinceInput = false;
const history = useCommandHistoryStore();
/** 当前会话的 shell 类别（cmd / powershell / gitbash / wsl / ssh）：
 *  SSH 会话统一记为 ssh，本地按主机 shell 标识归类（WSL 各发行版归为 wsl）。
 *  历史按此类别独立计数，补全只展示同类命令，避免在 CMD 里提示 Git Bash 的历史 */
const currentShell = computed(() => shellClass(props.ssh ? "ssh" : props.shell));

// ----- 用终端画面校正命令原文（覆盖 shell 侧 Tab 补全 / 预测补全） -----
// 按键缓冲 lineBuf 只记录经过 keydown 的字符，shell 自己插入的补全内容（例如
// 「cat packa.j + Tab → cat package.json」）不会进入缓冲，直接入库会导致历史残缺，
// 进而在前缀补全里提示错误命令。Enter 时以终端画面上的真实输入行为准：
// 记录输入起点（首字符落下时的光标位置），提交时取「起点 → 光标」之间的文本。
/** 当前输入行粗体段的缓存签名：按键缓冲/起点/列数不变时不必每帧重新切分 */
let curSpanSig = "";
let curSpans: CommandSpan[] = [];

/** 输入起点所在行（snapshot 屏上行；-1=尚未开始跟踪） */
let inputStartRow = -1;
/** 输入起点列（内容区列，不含行号/时间 gutter） */
let inputStartCol = 0;
/** 输入起点所在内容行号（1-based；输出把提示符顶上去后仍稳定，命令粗体靠它定位） */
let inputStartLineNo = -1;

/**
 * 首个输入字符落下时记录起点（此刻光标正停在待输入位置）。
 * 返回本次按键是否属于 shell 命令行输入：已有起点（正在输入同一条命令）或刚在提示符行建立起点为 true；
 * 光标停在 TUI 输出等非提示符位置时为 false，调用方据此丢弃这次按键的命令行缓冲写入。
 */
const beginInput = (): boolean => {
  if (inputStartRow >= 0) return true;
  const snap = snapshot;
  if (!snap || snap.is_alt || !isAtLiveBottom()) return false;
  // 只认提示符行的按键：top/less 等非全屏 TUI 里的按键（如按 q 退出）也会走可打印字符
  // 分支，若照旧登记，光标所在的 TUI 输出末行会被当成输入起点，折叠收尾被截到该行之前，
  // 表现为「最后一行没折进去」；光标不在提示符时说明这段画面不属于 shell 输入。
  if (!atPromptLine()) return false;
  inputStartRow = snap.cursor_y;
  inputStartCol = snap.cursor_x;
  const viewRow = inputStartRow + snap.display_offset;
  const line = lineAtSnapshotRow(snap, viewRow);
  inputStartLineNo = line ? line.line_no : -1;
  return true;
};

/** 提交/放弃当前行后复位跟踪 */
const resetInputTracking = () => {
  inputStartRow = -1;
  inputStartCol = 0;
  inputStartLineNo = -1;
  bufferStale = false;
  tabSinceInput = false;
  curSpanSig = "";
  curSpans = [];
};

/**
 * 按终端列宽把一条命令切成「行号 + 显示列区间」段。
 * 终端会把超出 cols 的输入自动折到下一行，粗体标记必须用同一规则切分才能与回显逐列对齐；
 * 每段带原文，绘制前校验该区间此刻确实是这段文字——既容忍回显比按键慢（刚敲下的字符还没到），
 * 也避免 scrollback 行号被复用后把粗体贴到无关内容上。
 */
const buildCommandSpans = (
  startLineNo: number,
  startCol: number,
  text: string,
  cols: number,
): CommandSpan[] => {
  const spans: CommandSpan[] = [];
  if (!text || cols < 1) return spans;
  let lineNo = startLineNo;
  let c0 = startCol;
  let col = startCol;
  let seg = "";
  for (const ch of text) {
    const w = isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
    if (col + w > cols) {
      spans.push({ lineNo, c0, c1: col, text: seg });
      lineNo += 1;
      c0 = 0;
      col = 0;
      seg = "";
    }
    col += w;
    seg += ch;
  }
  spans.push({ lineNo, c0, c1: col, text: seg });
  return spans;
};

/** 已登记命令粗体段的定位信息：Enter 后若命令文本被改写，据此覆盖旧段 */
interface SubmittedCommandMark {
  lineNo: number;
  c0: number;
  cols: number;
  text: string;
}

/** 提交的命令是否会清空屏幕：`clear` / `cls` 会让旧行号作废，
 *  `clear -x` 等保留回滚历史的变体除外。 */
const isClearCommand = (cmd: string): boolean => {
  const m = /^\s*(?:clear|cls)\b(.*)$/i.exec(cmd);
  if (!m) return false;
  return !/(?:^|\s)-[A-Za-z]*x\b/i.test(m[1]);
};

/**
 * Enter 提交时落地命令粗体标记。定位以「光标处的真实画面」为准：命令紧贴光标左侧，
 * 起始行/列从当前快照的输入行反推，不用首字符落下时记录的起点——那一步可能赶上
 * 新提示符尚未回显的旧快照，把起点记到上一行（表现为偶发没有粗体、回看历史也找不到）。
 * 画面只到命令前缀（回显慢于按键）时用按键缓冲补全，标记随快照刷新自然生效。
 * `overrideText` 用于 Enter 后会被改写的 cd 命令（跨平台路径 / 模糊匹配）：按最终回显文本登记。
 */
const markSubmittedCommand = (overrideText?: string): SubmittedCommandMark | null => {
  const sid = props.sessionId;
  const snap = snapshot;
  if (!sid || !snap || snap.is_alt) return null;
  const span = readInputSpan();
  const text = overrideText ?? resolveSubmittedText(span);
  if (!text.trim()) return null;
  // clear/cls 会清空屏幕并重置行号：先清掉按旧行号登记的竖线/折叠/高亮，
  // 避免清屏帧未被后端识别（如 SSH、分包到达）时旧命令输出区间拖到新提示符（DEF-22）
  if (isClearCommand(text) && sid) {
    clearRegistrationsForClear(sid);
    return null;
  }
  // 画面完全读不出命令时（光标行只剩空白 / 采用候选后回显未到）退回输入起点；
  // 起点也未跟踪（例如空输入直接 Alt+N 采用候选）则以光标所在行、光标列为起点。
  let lineNo = span ? span.lineNo : inputStartLineNo;
  let c0 = span ? span.c0 : inputStartCol;
  if (!span && lineNo < 0) {
    const viewRow = snap.cursor_y + snap.display_offset;
    const line = lineAtSnapshotRow(snap, viewRow);
    if (!line) return null;
    lineNo = line.line_no;
    c0 = snap.cursor_x;
  }
  if (lineNo < 0) return null;
  addCommandSpans(sid, buildCommandSpans(lineNo, c0, text, snap.cols));
  foldLayoutDirty = true;
  dirty = true;
  return { lineNo, c0, cols: snap.cols, text };
};

interface InputSpan {
  /** 光标左侧、从命令首字符开始的原文（已去尾部空白） */
  text: string;
  /** 命令首字符所在内容行号（与 line_no 同量纲） */
  lineNo: number;
  /** 命令首字符所在显示列 */
  c0: number;
}

/**
 * 从终端画面还原实际命令行及其起始位置（Enter 提交时调用）；无法可靠推断时返回 null。
 * 主策略用输入起点（首字符落下时的光标列），起始点失效（滚动/重绘/未跟踪）时退回锚点查找。
 * 显式要求 `inputStartCol <= 光标列`：输入起点是首字符落下那一刻的快照，若它记在上一行光标之后
 * （新提示符的回显还没到就开始敲下一行），这个列号对当前行没有意义，必须走锚点。
 */
const readInputSpan = (): InputSpan | null => {
  const snap = snapshot;
  // alt-screen（opencode/vim 等 TUI）下画面不是 shell 提示符，光标行是 TUI 内容：
  // 据此还原的「输入行」会污染 lineBuf 与 cd 跟踪（DEF-09）
  if (!snap || snap.is_alt) return null;
  // 屏上行 = 光标绝对行 + 滚动偏移（滚动时 cursor_y 与 lines.row 不同坐标系）
  const viewRow = snap.cursor_y + snap.display_offset;
  const line = lineAtSnapshotRow(snap, viewRow);
  if (!line) return null;
  // 只看光标左侧：右侧可能是 PSReadLine 预测「幽灵文本」或行内编辑残留，不属于已输入命令
  const before = rowSubText(line.runs, 0, snap.cursor_x).trimEnd();
  if (!before) return null;
  // ① 输入起点最精确：取「起点 → 光标」之间的文本（可带出 Tab 补全的剩余部分）
  if (inputStartRow >= 0 && inputStartCol <= snap.cursor_x) {
    const raw = rowSubText(line.runs, inputStartCol, snap.cursor_x);
    const text = raw.trim();
    if (text && text.startsWith(lineBuf)) {
      // trim 会去掉命令前的空白；起始列要跳过它们，粗体段才与画面逐列对齐
      const leadCells = textCells(raw.slice(0, raw.length - raw.trimStart().length));
      return { text, lineNo: line.line_no, c0: inputStartCol + leadCells };
    }
  }
  // ② 起点失效时用按键缓冲做锚点：取可见行中最后一次出现的位置（补全内容追加在锚点之后）
  const anchor = lineBuf.trim();
  if (!anchor) return null;
  const at = before.lastIndexOf(anchor);
  if (at < 0) return null;
  const tail = before.slice(at).trim();
  if (!tail) return null;
  return { text: tail, lineNo: line.line_no, c0: textCells(before.slice(0, at)) };
};

/** 只关心命令原文的调用方（历史入库 / git 助手 / cd 解析） */
const readInputLine = (): string | null => readInputSpan()?.text ?? null;

/**
 * 提交行文本：画面文本优先（可带出 shell 侧 Tab 补全的内容）。
 * 回显可能落后于按键：画面只是命令前缀时，用同步累积的按键缓冲补全整条命令；
 * 缓冲被 shell 行编辑改过（bufferStale）则不补，避免把旧内容当成新命令。
 */
const resolveSubmittedText = (span: InputSpan | null): string => {
  const buf = lineBuf.replace(/\s+$/, "");
  if (!span) return buf;
  // 画面文本保留行尾空格（同步缓冲用），提交/解析前统一裁掉，避免把 `cd ` 的尾随空格当参数
  const shown = span.text.replace(/\s+$/, "");
  return !bufferStale && buf.length > shown.length && buf.startsWith(shown)
    ? buf
    : shown;
};

/**
 * 画面比按键缓冲更完整（shell 侧 Tab/预测补全已回显）时，把补全结果并回缓冲。
 * 只做「追加」同步（画面文本必须以现有缓冲为前缀），不覆盖用户真实输入；
 * 这样补全后候选也能立刻按完整命令刷新，Enter 提交自然拿到完整命令。
 */
const syncLineBufFromGrid = (snap: TermSnapshot) => {
  if (inputStartRow < 0) return;
  const viewRow = snap.cursor_y + snap.display_offset;
  const line = lineAtSnapshotRow(snap, viewRow);
  if (!line) return;
  // 不 trim：命令行末尾的空格是真实输入（`cd ` 后面的空格），截掉会让幽灵提示与光标
  // 少算一格，表现为「敲了空格但提示不动」；这里只取光标之前的内容，不含行尾填充
  const text = rowSubText(line.runs, inputStartCol, snap.cursor_x);
  if (bufferStale) {
    // 行编辑态（上/下箭头召回历史、Ctrl+R 等）：命令由 shell 直接回显，与旧 lineBuf
    // 不是前缀关系（历史命令之间互不为前缀）。此时画面是权威，整体替换而非追加，
    // 否则 lineBuf 卡在第一条召回的命令，后续切换的命令都同步不进来（表现为命令不加粗）。
    // 保持 bufferStale=true 直到提交/重新手输，确保连续切换历史命令每次都能整体替换。
    if (text !== lineBuf) {
      lineBuf = text;
      refreshSuggest();
    }
    return;
  }
  if (text.length > lineBuf.length && text.startsWith(lineBuf)) {
    lineBuf = text;
    // 画面已追上并补全缓冲：行编辑留下的陈旧状态结束，缓冲重新可信
    bufferStale = false;
    refreshSuggest();
  }
};

/** 下拉最多展示条数：按使用频度从高到低取 8 条，匹配当前 tab 的命令优先靠前 */
/** 候选列表最多展示条数：与设置页文案「按频度列 5 条」及 Alt+1..5 直选键位保持一致，改这里要同步 */
const SUGGEST_MAX = 5;
/** 候选行近似高度（px）：只用于估算弹窗高度、决定向上还是向下展开 */
const SUGGEST_ROW_H = 24;
/**
 * 用户主动关闭（Alt+H / Esc）或采用候选后置位：禁止 `session-output` 的回显同步
 * 又把列表弹开。用户继续输入真实字符时清除，提示才会重新出现。
 * 只被键盘/输入逻辑读取，用普通变量即可，不进响应式。
 */
let suggestDismissed = false;
/** →（Alt+L）采用候选时后缀异步写入 PTY 的 Promise；紧接着的 Enter 最多等它一个短超时 */
let pendingAcceptWrite: Promise<void> | null = null;
/** IME 上屏后「选词回车」的墙钟窗口（ms）：只在确实有文本上屏时启用，且只吞一次 */
const IME_ENTER_GUARD_MS = 60;
/** 「同一手势」判据：IME 自动补发的选词回车与 compositionend 的 DOM 时间戳几乎相同；
 *  用户随后主动按下的回车与它相隔一次真实按键（远大于 30ms），不能被当选词回车吞掉 */
const IME_SAME_GESTURE_MS = 30;
/** 采用候选后回车等待后缀写入的上限：超时立即发回车，避免 IPC 挂起吞掉第一次回车 */
const ENTER_WRITE_TIMEOUT_MS = 80;
/** 组字状态：compositionstart → true / compositionend → false。
 *  keydown 与 input 都据此放行给输入法，避免拦截或提前发送拼音字母打断组字 */
let composing = false;
/** 最近一次「有文本上屏」的时刻：用于抑制紧跟的选词回车；用户主动关闭候选时清零 */
let imeEndedAt = 0;
/** 该次 compositionend 的 DOM 事件时间戳：区分 IME 自动补发回车与用户真实回车 */
let imeEndedStamp = 0;
/** compositionend 后 30ms 内丢弃补发的 input，避免同一段文本重复写入 PTY */
let imeInputGuardUntil = 0;
/**
 * 候选项：历史条目 + 补全引擎候选。
 * 补全引擎候选（engine=true）带替换 token 的完整值、绝对路径与是否目录，
 * 采纳时按引擎给出的 token 区间替换（大小写不一致或拼写纠错时用退格重写）。
 */
type SuggestItem = HistoryEntry & {
  kind?: "history" | "dir" | "file";
  /** 来自 Rust 补全引擎（目录 / 文件补全） */
  engine?: boolean;
  isDir?: boolean;
  /** 绝对路径（frecency 记录键） */
  path?: string;
  /** 替换当前 token 的完整值（含尾部 `/`） */
  engineValue?: string;
  /** 被替换 token 的字符数 */
  tokenLen?: number;
  completionSource?: string;
};
/** 候选项后缀裁剪长度：候选 command 均以去前导空白的输入为前缀 */
const suggestBaseLen = (): number => lineBuf.trimStart().length;
/** 输入行的前导空白：采纳候选后保留，保证 lineBuf 与屏幕光标列一致 */
const leadingInputSpaces = (): string => lineBuf.slice(0, lineBuf.length - lineBuf.trimStart().length);
const suggestions = ref<SuggestItem[]>([]);
const sugIndex = ref(-1);
/** 幽灵提示的唯一最佳条目：普通阶段取历史第一条，cd 参数阶段只取当前目录下最匹配的子目录 */
const ghostItem = ref<SuggestItem | null>(null);
/**
 * 命令提示方式（设置项 suggestMode）：ghost=行内幽灵文字 + 下拉候选同时展示（fish 风格），
 * list=仅候选列表，off=关闭命令历史/目录/参数提示。旧配置缺字段或非法值回落 ghost。
 */
const suggestMode = computed<"ghost" | "list" | "off">(() => {
  const mode = cfg.config.suggestMode;
  return mode === "ghost" || mode === "list" || mode === "off" ? mode : "ghost";
});
// fish 风格：ghost 模式同时展示幽灵文字与候选菜单；只有 off 才关闭列表
const showSuggestList = computed(() => suggestMode.value !== "off");
const showGhost = computed(() => suggestMode.value === "ghost");

// ===== 场景感知补全引擎（本地 + 远程统一走后端 completion_complete）=====
/** 引擎候选（原始结构，合并进 suggestions 供列表/幽灵共用） */
const engineCandidates = ref<CompletionCandidate[]>([]);
const engineLoading = ref(false);
const engineDegraded = ref(false);
const engineActive = ref(false);
const engineEmpty = ref(false);
const engineCommonPrefix = ref("");
const engineTokenStart = ref(0);
const engineTokenEnd = ref(0);
const engineKind = ref<CompletionKind>("dir");
const engineDirectComplete = ref(false);
const engineSource = ref<CompletionSource | "">("");
/** 当前请求 id：响应与事件只采纳最新请求，旧结果直接丢弃（竞态防护） */
let engineRequestId = 0;
/** 请求版本号：输入变化 / 关闭提示后作废在途请求 */
let engineVersion = 0;
let engineTimer: number | null = null;
/** 非响应式：合并事件时保留的历史/参数基础候选与请求行快照 */
let engineBaseItems: SuggestItem[] = [];
let engineIsCd = false;
let engineRequestLine = "";
const ENGINE_DEBOUNCE_MS = 150;
const ENGINE_MAX_CANDIDATES = 100;
/**
 * 列表弹窗相对 .term-body 的定位（CSS px）。
 * - below（默认，光标下方空间够）：用 top 锚定顶边，高度变化时底边下移；
 * - above（光标下方空间不足，翻到光标上方）：用 bottom 锚定底边，高度变化时底边不动、
 *   顶边随条数增减移动——这是上方弹出时唯一正确的手感（底角始终贴着光标上方）。
 * 两者只启用其中一个属性，避免 top + bottom 同时存在把元素高度拉伸。
 */
const sugPos = ref({ left: 0, top: 0, bottom: 0, width: 320, above: false });
/** 幽灵文字相对 .term-body 的左上角（CSS px），起点为光标右侧一格 */
const ghostPos = ref({ left: 0, top: 0 });

// ===== cd 模糊并列候选（后端给出多个同分目录，由用户选一个）=====
/** 并列候选目录名：非空表示这一次回车已按下、命令尚未发送，等用户选目录 */
const cdChoices = ref<string[]>([]);
const cdChoiceIndex = ref(0);
/**
 * 待确认上下文（非响应式）：参数决定退格数，原目标用于放弃时按哪个目录记录基准。
 * 退出候选后立即清空，避免下一次回车误用旧上下文。
 */
let cdChoiceCtx: { parsed: FuzzyCdParsed; originalTarget: string | null } | null = null;

/**
 * 候选列表的行内样式：向上弹出用 bottom 锚底边、向下弹出用 top 锚顶边，
 * 二者只取其一（CSS 同时给 top + bottom 且高度 auto 会把元素拉伸满容器）。
 */
const sugStyle = computed(() => ({
  left: `${sugPos.value.left}px`,
  width: `${sugPos.value.width}px`,
  ...(sugPos.value.above
    ? { bottom: `${sugPos.value.bottom}px`, top: "auto" }
    : { top: `${sugPos.value.top}px`, bottom: "auto" }),
}));

/** 取消进行中的补全请求：关闭提示/输入变化后迟到的异步结果与事件不得再落地 */
const cancelEngineFetch = () => {
  engineVersion += 1;
  // 请求 id 同时推进：后端事件按 requestId 过滤，旧请求的流式分片直接丢弃
  engineRequestId += 1;
  if (engineTimer !== null) {
    window.clearTimeout(engineTimer);
    engineTimer = null;
  }
};

// ===== 密码提示候选（后端 password-prompt 事件驱动）=====
/** 当前命中的密码提示文本；空串 = 无提示 */
const passwordPrompt = ref("");
/** 用户已关闭的提示文本：同一条提示不再自动弹出，直到提示行内容变化 */
let passwordPromptDismissed = "";
/** 密码候选：只列秘钥库里已设置密码的凭据对（脱敏元数据，前端不接触明文） */
const passwordCandidates = ref<CredentialMeta[]>([]);
const passwordIndex = ref(-1);
/** 该提示期间用户是否已手输字符：已手输时 Enter 交还终端，避免把手输密码替换成凭据密码 */
let passwordTyped = false;
const sshKeys = useSshKeysStore();

/** 当前浮层行数：密码候选优先，其次 cd 并列候选，最后列表模式的命令候选（同一时刻只展示一种） */
const hintRowCount = () =>
  passwordCandidates.value.length ||
  cdChoices.value.length ||
  (showSuggestList.value ? suggestions.value.length : 0);

/** 拉取候选：秘钥库没有可用密码时不弹层，终端行为保持原样 */
const loadPasswordCandidates = async (prompt: string) => {
  await sshKeys.loadCredentials();
  // 异步返回时提示可能已结束 / 已换行，丢弃过期结果
  if (passwordPrompt.value !== prompt) return;
  const list = sshKeys.credentials
    .filter((c) => c.has_password)
    // 单次最多列 8 条：浮层高度受 pane 限制，超出的凭据保持未展示，避免溢出到画布外
    .slice(0, 8);
  if (!list.length) {
    passwordPrompt.value = "";
    passwordCandidates.value = [];
    passwordIndex.value = -1;
    return;
  }
  passwordCandidates.value = list;
  passwordIndex.value = 0;
  // 列表内容变化后重排队列位置（行数可能不同）
  updateHintPos();
};

/** 收起候选（不改关闭态）：提示结束时用 */
const closePasswordSuggest = () => {
  passwordPrompt.value = "";
  passwordCandidates.value = [];
  passwordIndex.value = -1;
  passwordTyped = false;
};

/** 处理后端提示事件：空串 = 提示结束 */
const applyPasswordPrompt = (prompt: string) => {
  if (!prompt) {
    closePasswordSuggest();
    // 提示结束即视为新一轮：下一次同样的提示（如再次 sudo）仍应弹出，
    // 否则「Esc 关闭过一次」会让此后所有同文本提示永久失效
    passwordPromptDismissed = "";
    return;
  }
  passwordPrompt.value = prompt;
  passwordTyped = false;
  passwordIndex.value = -1;
  // 同一提示被用户关掉后不再弹，要求提示行内容变化才重置
  if (passwordPromptDismissed === prompt) {
    passwordCandidates.value = [];
    return;
  }
  passwordPromptDismissed = "";
  // 密码提示期间不展示命令历史候选，避免两个浮层叠加
  hideSuggest();
  void loadPasswordCandidates(prompt);
};

/** 用户主动关闭（Esc / Alt+H）：静默当前提示，直到提示行变化 */
const dismissPasswordPrompt = () => {
  passwordPromptDismissed = passwordPrompt.value;
  passwordCandidates.value = [];
  passwordIndex.value = -1;
  passwordTyped = false;
  if (document.activeElement !== imeEl.value) imeEl.value?.focus({ preventScroll: true });
};

const movePasswordIndex = (dir: number) => {
  const n = passwordCandidates.value.length;
  if (!n) return;
  passwordIndex.value = (passwordIndex.value + dir + n) % n;
};

/** 采用候选：由后端解密并写入 PTY（明文不经过前端） */
const acceptPasswordCandidate = async (idx: number) => {
  const item = passwordCandidates.value[idx];
  if (!item || !props.sessionId) return;
  const prompt = passwordPrompt.value;
  passwordCandidates.value = [];
  passwordIndex.value = -1;
  passwordTyped = false;
  // 与 Esc 关闭同语义：这条提示已经用过，后续回显不得再把它弹回来
  passwordPromptDismissed = prompt;
  try {
    await invoke("credential_fill_password", {
      sessionId: props.sessionId,
      credentialId: item.id,
    });
  } catch (err) {
    console.error("credential_fill_password failed:", err);
  }
};

/** 关闭候选提示（Alt+H / Esc 等触发），同时清空补全引擎状态并作废在途请求 */
const hideSuggest = () => {
  cancelEngineFetch();
  if (suggestions.value.length) suggestions.value = [];
  sugIndex.value = -1;
  ghostItem.value = null;
  engineCandidates.value = [];
  engineBaseItems = [];
  engineLoading.value = false;
  engineDegraded.value = false;
  engineActive.value = false;
  engineEmpty.value = false;
  engineCommonPrefix.value = "";
  engineTokenStart.value = 0;
  engineTokenEnd.value = 0;
  engineDirectComplete.value = false;
  engineSource.value = "";
  engineRequestLine = "";
};

/**
 * 统一的「用户主动关闭候选」入口：置关闭态、收起列表、解除 IME 选词回车抑制、
 * 把焦点还给 IME 承载层。不向 PTY 发送任何字节、也不清空已输入的命令，
 * 因此关闭后的第一次 Enter 一定能按终端语义提交原命令。
 */
const dismissSuggest = (reason: string) => {
  suggestDismissed = true;
  hideSuggest();
  // 用户刚主动关闭候选，紧随的 Enter 是真实提交，不该被「选词回车」抑制窗口吞掉
  imeEndedAt = 0;
  imeEndedStamp = 0;
  // 列表 DOM 被 v-if 移除时焦点可能回落到 body，第一次 keydown 会收不到
  if (document.activeElement !== imeEl.value) imeEl.value?.focus({ preventScroll: true });
  ct(`SUGGEST_DISMISS ${reason}`);
};

/**
 * 执行 / 插入 AI 给出的命令。
 * 先按当前命令行缓冲发送等量退格，清掉用户进 AI 模式前可能手打了一半的内容，
 * 再一次性写入命令（PTY 有序，避免两次 IPC 之间被 shell 回显插队）。
 * submit=true 追加回车执行；submit=false 只填入命令行，留给用户确认。
 */
const applyAiCommand = async (submit: boolean, index?: number) => {
  if (!props.sessionId) return;
  const list = ai.reply?.commands ?? [];
  const command = index === undefined ? ai.selectedCommand : (list[index]?.command ?? null);
  if (!command) return;
  if (!submit && command.includes("\n")) {
    ai.setError(t("term.ai.multiline"));
    return;
  }
  try {
    const gridLine = readInputLine() ?? "";
    const pending = (gridLine.length >= lineBuf.length ? gridLine : lineBuf).replace(/\s+$/, "");
    const backspaces = "\x7f".repeat([...pending].length);
    const text = command.replace(/\r\n/g, "\n");
    await invoke("write_session", {
      sessionId: props.sessionId,
      text: `${backspaces}${text}${submit ? "\r" : ""}`,
    });
    if (submit) {
      lineBuf = "";
      resetInputTracking();
      // 与手敲 Enter 一致：执行过的命令记入历史（AI 提示词本身已在提交时单独记录）
      history.add(command, props.sessionId, currentShell.value);
    } else {
      lineBuf = text;
    }
    suggestDismissed = false;
    ai.close();
    refreshSuggest();
  } catch (err) {
    ai.setError(t("term.ai.writeFailed", { msg: String(err) }));
  }
};

/**
 * AI 模式按键（画布内接管，所有键都不写 PTY）：
 * 可打印字符/退格 → 编辑输入行；Enter → 发送或执行选中候选；
 * Tab → 插入候选；1-3（输入为空时）→ 直接执行候选；↑↓ 切换候选；Esc 逐级退出。
 */
const onAiKeydown = (e: KeyboardEvent) => {
  e.preventDefault();
  e.stopPropagation();
  if (comboMatches(e, cfg.config.shortcuts.aiMode)) {
    ai.close();
    return;
  }
  if (e.key === "Escape") {
    if (ai.reply) ai.dismissReply();
    else if (ai.input) ai.input = "";
    else ai.close();
    return;
  }
  if (e.key === "Enter") {
    if (ai.loading) return;
    if (ai.selectedCommand) void applyAiCommand(true);
    else if (ai.reply) ai.dismissReply();
    else void ai.submit();
    return;
  }
  if (e.key === "Tab") {
    // 保持在画布内，不把焦点移走；有候选时按 Tab = 插入选中项
    if (!ai.loading && ai.selectedCommand) void applyAiCommand(false);
    return;
  }
  if (e.key === "Backspace") {
    ai.input = ai.input.slice(0, -1);
    return;
  }
  // 候选命令：↑↓ 循环选择
  if ((e.key === "ArrowUp" || e.key === "ArrowDown") && ai.reply?.commands.length) {
    ai.selectDelta(e.key === "ArrowDown" ? 1 : -1);
    return;
  }
  if (e.ctrlKey && !e.altKey && !e.metaKey) {
    const key = e.key.toLowerCase();
    // 输入法组字态下 WebView2 可能把 Ctrl+C 报成 "Process"/"Unidentified"，
    // 按物理键位 KeyC 兜底并复位组字态，避免 AI 模式下中断无反应（DEF-66）
    const isInterrupt = key === "c" || e.code === "KeyC";
    if (key === "v") void pasteFromClipboard(); // 粘贴进 AI 输入行
    else if (isInterrupt) {
      if (composing) resetImeComposing("ai_ctrl_c");
      if (ai.reply) ai.dismissReply();
      else ai.close();
    }
    return;
  }
  if (e.altKey || e.metaKey) return;
  // 数字键直接执行对应候选（TUI 菜单式选择）；输入非空时仍按普通字符输入
  if (!ai.input && /^[1-9]$/.test(e.key)) {
    const idx = Number(e.key) - 1;
    if ((ai.reply?.commands.length ?? 0) > idx) {
      void applyAiCommand(true, idx);
      return;
    }
  }
  if (e.key.length === 1) {
    ai.input += e.key;
    ai.clearError();
  }
};

/** 最佳条目「尚未输入的后半段」，以半透明幽灵文字叠在光标后提示；仅幽灵模式绘制 */
const ghostText = computed(() => {
  if (!showGhost.value) return "";
  const item = ghostItem.value;
  if (!item) return "";
  if (item.engine && item.engineValue !== undefined) {
    // 引擎候选：按当前 token 计算内联后缀；大小写不一致等无法原地续写时退回候选列表展示
    const chars = Array.from(lineBuf);
    const token = chars
      .slice(
        Math.max(0, Math.min(chars.length, engineTokenStart.value)),
        Math.max(0, Math.min(chars.length, engineTokenEnd.value)),
      )
      .join("");
    if (!item.engineValue.startsWith(token)) return "";
    return item.engineValue.slice(token.length);
  }
  return item.command.slice(suggestBaseLen());
});

/**
 * 提示层补画的光标样式：幽灵文字从光标所在格开始绘制，会把画布上的光标盖住——
 * SSH 回显慢或敲空格时，用户看不出光标有没有前进。这里按设置里的光标样式与主题光标色
 * 在提示层补一枚，位置就是光标格，保证「输入一个字符 → 光标前进一格」始终可见。
 */
const ghostCaretStyle = () => {
  // 直接取主题光标色：主题切换后重新求值，不依赖启动时缓存的 CURSOR_COLOR
  const color = getTheme(cfg.config.theme).term.cursor;
  const style = cfg.config.cursorStyle;
  if (style === "bar") {
    return {
      width: `${Math.max(1, Math.round(cellW * 0.14))}px`,
      height: `${cellH}px`,
      top: "0",
      background: color,
    };
  }
  if (style === "underline") {
    return {
      width: `${cellW}px`,
      height: "2px",
      top: `${Math.max(0, cellH - 2)}px`,
      background: color,
    };
  }
  // 块状：半透明，避免完全盖住续写文本的首字
  return {
    width: `${cellW}px`,
    height: `${cellH}px`,
    top: "0",
    background: color,
    opacity: "0.35",
  };
};

/**
 * 已输入内容末尾之后那一格的内容区列号（不含 gutter）；无法判断时返回 -1。
 *
 * 优先用画面文本定位：SSH 回显落后于按键时快照光标还停在已输入的字符里，敲下空格也只是
 * 「空格回显还没到」，按光标定位会把幽灵/浮层画在空格所在的格上，看起来像「空格没生效、
 * 提示粘在 cd 后面」；提示符末尾的空格偶尔也会让输入起点记早一格，按「起点 + 缓冲宽度」
 * 推算同样会偏。画面文本 + 缓冲里尚未回显的尾部合起来算，两种情况都能落到正确格。
 */
const typedEndCol = (snap: TermSnapshot, row: number): number => {
  if (snap.is_alt || bufferStale || inputStartRow < 0 || row !== inputStartRow) return -1;
  // 折行后命令已跨行，缓冲宽度推算会跑出画布，交给快照光标
  if (inputStartCol + textCells(lineBuf) >= cols) return -1;
  const line = lineAtSnapshotRow(snap, row);
  if (!line) return -1;
  const shown = rowSubText(line.runs, 0, cols);
  // 回显通常只落后最后几个字符：从整段缓冲往前退，最多试 24 次，长命令粘贴也不放大开销
  const stop = Math.max(0, lineBuf.length - 24);
  for (let n = lineBuf.length; n >= stop; n--) {
    const typed = lineBuf.slice(0, n);
    if (!typed.trim()) break;
    const at = shown.lastIndexOf(typed);
    if (at < 0) continue;
    // 画面里找到的那一段 + 缓冲里尚未回显的尾部（敲了空格还没回显时正是这 1 格）
    return textCells(shown.slice(0, at)) + textCells(typed) + textCells(lineBuf.slice(n));
  }
  // 画面还没有任何已输入字符（首字符回显未到）：按输入起点 + 缓冲宽度推算
  return inputStartCol + textCells(lineBuf);
};

/**
 * 一次算好两种提示的位置：幽灵文字落在已输入内容末尾的空白格（紧贴已输入文字），
 * 列表弹窗展开在光标下一行（底部空间不足时翻到光标上方）。两者都随光标 / 滚动 / pane 宽度实时更新。
 */
const updateHintPos = () => {
  const canvas = canvasEl.value;
  if (!canvas || !snapshot) return;
  const rect = canvas.getBoundingClientRect();
  const gw = gutterChars(panel.showLineNumbers, panel.showTimestamps, lineNoWidth) * cellW;
  const cursorRow = cursorScreenRow();
  const cursorY =
    (cursorRow >= 0 ? cursorRow : snapshot.cursor_y + snapshot.display_offset) * cellH;
  // 锚点 = 已输入内容末尾的空白格（该格尚未输入内容，与已输入文字紧贴，视觉上就是「接着往后写」）；
  // 与快照光标取较大者：shell 侧补全让行内容比缓冲更长时光标更靠右，仍以光标为准
  const endCol = typedEndCol(snapshot, cursorRow);
  const anchorCol = endCol >= 0 ? Math.max(endCol, snapshot.cursor_x) : snapshot.cursor_x;
  const ghostLeft = gw + anchorCol * cellW + contentShiftX();
  const ghost = ghostPos.value;
  if (ghost.left !== ghostLeft || ghost.top !== cursorY) {
    ghostPos.value = { left: ghostLeft, top: cursorY };
  }
  // 列表宽度自适应 pane（240~560px）；左边界跟随锚点，但保证右侧不超出 pane
  const width = Math.min(560, Math.max(240, rect.width - 8));
  const left = Math.min(ghostLeft, Math.max(0, rect.width - width - 4));
  const boxH = hintRowCount() * SUGGEST_ROW_H + 24; // 24 ≈ 内边距 + 底部提示行
  const above = cursorY + cellH + 4 + boxH > rect.height;
  // 向上弹出：锚定「底边」到光标上方一格（bottom 固定），高度变化时底角不动；
  // 向下弹出：锚定「顶边」到光标下方一格（top 固定），高度变化时顶角不动。
  // bottom 用容器高度反推：term-suggest 相对 .term-body 定位，canvas 铺满 .term-body，
  // 故容器底到光标上方的距离 = rect.height - (cursorY - 2)。
  const top = above ? 0 : cursorY + cellH + 4;
  // 上方弹出时底边贴光标上方；同时夹住顶边不越过容器顶（极端矮窗口 + 满 5 条时可能触顶）。
  // 夹取只在弹出/输入刷新时算一次并固化到 bottom，删条目后不再重算，底角借此保持稳定。
  const bottom = above
    ? Math.max(0, Math.min(rect.height - cursorY + 2, rect.height - boxH - 4))
    : 0;
  const box = sugPos.value;
  if (
    box.left !== left || box.top !== top || box.bottom !== bottom ||
    box.width !== width || box.above !== above
  ) {
    sugPos.value = { left, top, bottom, width, above };
  }
};

/** 切换会话（SSH 重连换绑新 sessionId）：输入跟踪与折叠视图按新会话重来 */
watch(
  () => props.sessionId,
  () => {
    // 新会话的网格行列号与旧会话无关，输入起点跟踪必须从零开始
    resetInputTracking();
    // 会话换绑后旧会话的密码提示与会话无关，状态整体复位
    closePasswordSuggest();
    passwordPromptDismissed = "";
    // 待确认的 cd 候选属于旧会话的目录树，换绑后作废
    closeCdChoice();
    // 会话换绑（SSH 重连等）：折叠视图本地视口/取行缓存复位，折叠注册状态按旧 id 已在 reconnect 清理
    resetFoldViewLocal();
    lastWatchSig = "";
    lastClearSeq = 0;
    dirty = true;
  },
);

/** 光标所在行文本（可见区），用于判断是否停在提示符行 */
const cursorLineText = (): string => {
  if (!snapshot) return "";
  const row = cursorScreenRow();
  if (row < 0) return "";
  const line = lineAtScreenRow(row);
  return line ? line.runs.map((r) => r.text).join("") : "";
};

/**
 * 提示符判定：光标所在行以常见提示符字符结尾（$ # > % ❯ λ :）。
 * 终端没有可靠的「提示符已就绪」信号（未接 shell integration），
 * 用这个启发式避免命令还在跑、光标停在输出中间时也弹提示。
 */
const atPromptLine = (): boolean => {
  const text = cursorLineText().trimEnd();
  return !!text && /[$#%>❯λ:]$/.test(text);
};


// ===== 场景感知补全引擎（cd / 路径参数）=====
// 本地与 SSH 远程统一由 Rust 补全引擎完成（命令注册表 + frecency + 远程 SFTP 缓存/回源），
// 前端只负责 150ms 防抖、竞态过滤（只采纳最新 requestId）、幽灵文字与候选菜单合并。
// 模糊 cd 仍复用目录名缓存（fetchCdDirNames）做候选兜底。

/** 目录名缓存（目标目录 → 目录名数组），供模糊 cd 复用 */
const dirNamesCache = new Map<string, { names: string[]; ts: number }>();
const DIR_NAMES_CACHE_TTL = 5000;
/** 同一路径并发抓取去重 */
const dirNamesInFlight = new Map<string, Promise<string[]>>();

/** 读取目录名：SSH 走 sftp_list，本地走 cd_dir_names（后端按 shell 翻译 POSIX/UNC 路径） */
const fetchCdDirNames = async (dirPath: string): Promise<string[]> => {
  const cached = dirNamesCache.get(dirPath);
  const now = Date.now();
  if (cached && now - cached.ts < DIR_NAMES_CACHE_TTL) return cached.names;
  const inFlight = dirNamesInFlight.get(dirPath);
  if (inFlight) return inFlight;

  const task = (async () => {
    let names: string[] = [];
    let failed = false;
    try {
      if (props.ssh && props.sessionId) {
        const entries = await invoke<{ name: string; is_dir: boolean }[]>("sftp_list", {
          sessionId: props.sessionId,
          path: dirPath || ".",
        });
        names = entries
          .filter((entry) => entry.is_dir && !entry.name.startsWith("."))
          .map((entry) => entry.name);
      } else {
        names = await invoke<string[]>("cd_dir_names", {
          shell: props.shell ?? "",
          path: dirPath,
        });
        names = names.filter((name) => !name.startsWith("."));
      }
    } catch (err) {
      // 列目录失败（WSL1 无 UNC / 无权限 / SSH 刚连接）静默降级为无候选；
      // 失败结果不入缓存，下一次输入即可重试（SSH 建连竞态下首帧常失败）
      console.warn("读取 cd 目录候选失败：", err);
      failed = true;
      names = [];
    }
    if (!failed) dirNamesCache.set(dirPath, { names, ts: Date.now() });
    dirNamesInFlight.delete(dirPath);
    return names;
  })();
  dirNamesInFlight.set(dirPath, task);
  return task;
};

/** 参数级补全的识别结果：首词命令 + 正在输入的参数前缀（只认第二词及以后） */
interface ArgCtx { firstWord: string; argPrefix: string; }

/**
 * 识别「正在输入第二个及以后的参数」：`git st` → { git, st }。
 * 末尾是空格（准备输入新参数）或只有首词时返回 null——此时用户还没给出任何参数前缀，
 * 补全只能瞎猜，不弹。
 */
const parseArgCtx = (prefix: string): ArgCtx | null => {
  if (!/\S$/.test(prefix)) return null;
  const tokens = prefix.split(/\s+/);
  if (tokens.length < 2) return null;
  const argPrefix = tokens[tokens.length - 1];
  return argPrefix ? { firstWord: tokens[0], argPrefix } : null;
};

/**
 * 参数级补全：按「首词命令 + 后续词」统计历史（不要求整条命令曾被完整输入过），
 * 取以当前参数前缀开头、且尚未完全输入的同名参数，按「累计次数 → 最近使用」排序。
 * 返回项的 command 以去前导空白的输入为前缀构造，采纳/幽灵文字沿用
 * `item.command.slice(suggestBaseLen())` 的后缀计算，不必另开一套接受逻辑。
 */
const buildArgSuggestions = (ctx: ArgCtx, lineBufText: string): SuggestItem[] => {
  // 首次补全时兜底触发加载：本次可能返回空，加载完成后下一次按键即可用
  void history.ensureLoaded();
  const cls = currentShell.value;
  const stat = new Map<string, { count: number; time: number; entry: HistoryEntry }>();
  for (const entry of history.entries) {
    // AI 提示词不参与 shell 补全；按 shell 类别隔离，与整条命令补全口径一致
    if (entry.ai || entry.shell !== cls) continue;
    const tokens = entry.command.split(/\s+/);
    if (tokens.length < 2 || tokens[0] !== ctx.firstWord) continue;
    const weight = entry.useCount || 1;
    for (const arg of tokens.slice(1)) {
      // 已经完整输入该参数时再提示没有意义；前缀不符直接跳过
      if (arg === ctx.argPrefix || !arg.startsWith(ctx.argPrefix)) continue;
      const prev = stat.get(arg);
      if (prev) {
        prev.count += weight;
        if (entry.time > prev.time) {
          prev.time = entry.time;
          prev.entry = entry;
        }
      } else {
        stat.set(arg, { count: weight, time: entry.time, entry });
      }
    }
  }
  // 前缀：保留 lineBuf 的原文与引号，只把末尾正在输入的那一段换成历史参数
  const keep = lineBufText.slice(0, Math.max(0, lineBufText.length - ctx.argPrefix.length));
  return [...stat.entries()]
    .sort((a, b) => b[1].count - a[1].count || b[1].time - a[1].time)
    .slice(0, SUGGEST_MAX)
    .map(([arg, s]) => ({ ...s.entry, command: keep + arg }));
};

/** 判断参数 token 是否像路径：仅这类参数才触发引擎的文件/目录补全，避免与历史参数提示抢位 */
const looksLikePathToken = (token: string): boolean => {
  const t = token.trim();
  return (
    t.startsWith("/") ||
    t.startsWith("\\") ||
    t.startsWith("./") ||
    t.startsWith("../") ||
    t.startsWith(".\\") ||
    t.startsWith("..\\") ||
    t.startsWith("~") ||
    /^[A-Za-z]:/.test(t)
  );
};

/** 引擎候选 → 列表项：按 token 字符区间拼出完整命令行，保留光标后的后缀 */
const buildEngineItems = (candidates: CompletionCandidate[]): SuggestItem[] => {
  const chars = Array.from(lineBuf);
  const start = Math.max(0, Math.min(chars.length, engineTokenStart.value));
  const end = Math.max(start, Math.min(chars.length, engineTokenEnd.value));
  const prefix = chars.slice(0, start).join("");
  const suffix = chars.slice(end).join("");
  const tokenLen = end - start;
  return candidates.map((c, i) => ({
    id: -(2_000_000 + i),
    command: prefix + c.value + suffix,
    shell: currentShell.value,
    time: 0,
    useCount: 0,
    kind: c.isDir ? "dir" : "file",
    engine: true,
    isDir: c.isDir,
    path: c.path,
    engineValue: c.value,
    tokenLen,
    completionSource: c.source,
  }));
};

/** 把引擎候选与历史基础候选合并进统一列表，并更新幽灵项（fish 风格两者同时存在） */
const applyEngineState = () => {
  if (engineRequestLine !== lineBuf) return;
  const engineItems = buildEngineItems(engineCandidates.value);
  const merged = [...engineItems, ...engineBaseItems]
    .filter((item, i, arr) => arr.findIndex((x) => x.command === item.command) === i)
    .slice(0, SUGGEST_MAX);
  suggestions.value = merged;
  if (sugIndex.value < 0 || sugIndex.value >= merged.length) {
    sugIndex.value = merged.length ? 0 : -1;
  }
  if (showGhost.value) {
    const engineGhost = engineItems[sugIndex.value] ?? engineItems[0] ?? null;
    // cd 阶段的幽灵只来自路径补全，绝不把历史命令续写到 cd 后面
    ghostItem.value = engineGhost ?? (engineIsCd ? null : engineBaseItems[0] ?? null);
  } else {
    ghostItem.value = null;
  }
  if (merged.length || engineLoading.value) updateHintPos();
};

/** 发起补全请求（150ms 防抖；版本号 + requestId 双重防竞态，只采纳最新结果） */
const scheduleEngineCompletion = (cdStage: boolean) => {
  const myVersion = ++engineVersion;
  if (engineTimer !== null) window.clearTimeout(engineTimer);
  engineTimer = window.setTimeout(() => {
    engineTimer = null;
    void (async () => {
      await resolveCdBase();
      if (myVersion !== engineVersion || !props.sessionId) return;
      const requestId = ++engineRequestId;
      engineIsCd = cdStage;
      engineRequestLine = lineBuf;
      engineBaseItems = suggestions.value.filter((s) => !s.engine);
      engineActive.value = true;
      engineEmpty.value = false;
      engineLoading.value = true;
      engineDegraded.value = false;
      updateHintPos();
      const request: CompletionRequest = {
        sessionId: props.sessionId,
        line: lineBuf,
        cursor: Array.from(lineBuf).length,
        isRemote: !!props.ssh,
        hostId: props.hostId ?? "",
        shell: props.shell ?? "",
        cwd: cdBaseDir,
        requestId,
      };
      try {
        const res = await invoke<CompletionResponse>("completion_complete", { request });
        // 竞态：版本或请求 id 已变（输入变化 / 新请求发出）则丢弃旧结果
        if (myVersion !== engineVersion || res.requestId !== engineRequestId) return;
        engineCandidates.value = res.candidates;
        engineCommonPrefix.value = res.commonPrefix;
        engineTokenStart.value = res.tokenStart;
        engineTokenEnd.value = res.tokenEnd;
        engineKind.value = res.kind;
        engineDirectComplete.value = res.directComplete;
        engineSource.value = res.source;
        engineDegraded.value = res.degraded;
        engineLoading.value = res.loading;
        engineEmpty.value = !res.loading && res.candidates.length === 0;
        applyEngineState();
      } catch (err) {
        if (myVersion !== engineVersion) return;
        console.warn("completion_complete failed:", err);
        engineLoading.value = false;
        engineActive.value = false;
        engineCandidates.value = [];
        engineEmpty.value = false;
        // 引擎失败时回退到历史基础候选，避免提示层整体消失
        suggestions.value = engineBaseItems.slice(0, SUGGEST_MAX);
        sugIndex.value = suggestions.value.length ? 0 : -1;
        ghostItem.value = showGhost.value && !engineIsCd ? suggestions.value[0] ?? null : null;
        if (!suggestions.value.length) hideSuggest();
        else updateHintPos();
      }
    })();
  }, ENGINE_DEBOUNCE_MS);
};

/** 处理后端 completion-updated：缓存秒回后回源刷新 / 超时后首屏 + 分片流式补全 */
const applyCompletionUpdate = (p: CompletionUpdate) => {
  if (p.sessionId !== props.sessionId) return;
  // 竞态：只采纳当前最新请求的事件，旧请求分片直接丢弃
  if (p.requestId !== engineRequestId) return;
  if (!engineActive.value || engineRequestLine !== lineBuf) return;
  engineTokenStart.value = p.tokenStart;
  engineTokenEnd.value = p.tokenEnd;
  engineCommonPrefix.value = p.commonPrefix;
  engineKind.value = p.kind;
  engineSource.value = p.source;
  engineDegraded.value = p.degraded;
  engineLoading.value = p.loading;
  if (p.append) {
    const seen = new Set(engineCandidates.value.map((c) => c.value));
    const added = p.candidates.filter((c) => !seen.has(c.value));
    engineCandidates.value = [...engineCandidates.value, ...added].slice(0, ENGINE_MAX_CANDIDATES);
  } else {
    engineCandidates.value = p.candidates;
  }
  engineEmpty.value = !p.loading && engineCandidates.value.length === 0;
  applyEngineState();
};

/** Shell 增强（ble.sh）是否接管本会话的补全：判定与 ctxOnEnhance、后端的
 *  enhancement_applicable 一致——仅本地 Git Bash / bash，SSH 会话不注入 ble。
 *  命中时不再叠加应用侧候选浮层，避免同一行出现两套补全提示。 */
const bleCompletes = computed(
  () =>
    cfg.config.shellEnhancement &&
    !props.ssh &&
    (props.shell === "gitbash" || props.shell === "bash"),
);

/** 依据当前命令行缓冲刷新候选：全屏程序（vim/top 等 alt-screen）或回看历史时不打扰 */
const refreshSuggest = () => {
  // 每次刷新都作废在途的补全请求：后续分支若需补全会重新排期
  cancelEngineFetch();
  // 输入行已变化：清掉旧请求的引擎候选，避免在防抖窗口内采纳过期 token 区间
  if (engineActive.value && engineRequestLine !== lineBuf) {
    engineCandidates.value = [];
    engineLoading.value = false;
    engineActive.value = false;
    engineEmpty.value = false;
    engineCommonPrefix.value = "";
  }
  // SSH 断开态：快照已冻结、会话不存在，不再弹候选
  if (props.disconnected) {
    hideSuggest();
    // 会话已不存在：密码候选同样收起，重连后由新事件重新弹出
    closePasswordSuggest();
    closeCdChoice();
    return;
  }
  // Shell 增强会话的补全由 ble.sh 在 shell 侧完成，这里整体让位（密码候选走独立分支，不受影响）
  if (bleCompletes.value) {
    hideSuggest();
    return;
  }
  // 关闭命令提示：不展示历史/目录/参数建议，也不拦截相关按键；
  // 密码候选与 cd 并列目录选择走独立分支，不受此项影响。
  if (suggestMode.value === "off") {
    hideSuggest();
    return;
  }
  // 用户刚关闭/采用过候选：快照回显触发的同步刷新不得把列表重新弹开，
  // 否则紧接着的 Enter 又会被候选分支拦下（表现为第一次回车不响应）。
  if (suggestDismissed) {
    hideSuggest();
    return;
  }
  // 密码提示期间不展示命令历史候选：避免两个浮层叠加，也避免 Enter 被历史候选误拦
  if (passwordCandidates.value.length) {
    hideSuggest();
    return;
  }
  // cd 并列候选期间同理：这一次回车还没发给 shell，浮层只能有一个
  if (cdChoices.value.length) {
    hideSuggest();
    return;
  }
  if (!snapshot || snapshot.is_alt || !isAtLiveBottom()) {
    hideSuggest();
    // 密码候选同样只在实时底部展示：翻历史 / 进全屏程序时收起，回到实时底部后
    // 由下一次 password-prompt 事件（提示行变化）重新弹出，不做额外的恢复轮询
    if (passwordCandidates.value.length) {
      passwordCandidates.value = [];
      passwordIndex.value = -1;
    }
    return;
  }
  // 至少 2 个字符才提示：单字符候选过多且噪音大
  const prefix = lineBuf.trimStart();
  if (prefix.length < 2) {
    hideSuggest();
    return;
  }
  // 参数级补全（第二词起）：`git st` 只要历史里出现过 `git status ...` 就能补出 status，
  // 不要求整条命令曾被完整输入过。cd 的实参仍走目录补全，不参与这里。
  if (!isCdPrefix(prefix)) {
    const argCtx = parseArgCtx(prefix);
    if (argCtx) {
      const items = buildArgSuggestions(argCtx, prefix);
      suggestions.value = items;
      sugIndex.value = items.length ? 0 : -1;
      // 列表模式不维护幽灵项：避免「列表高亮 A、Alt+Enter 执行幽灵 B」的歧义
      ghostItem.value = showGhost.value ? items[0] ?? null : null;
      if (items.length) updateHintPos();
      // 参数像路径时交给补全引擎做本地/远程文件+目录补全（结果回来后合并进列表）
      if (looksLikePathToken(argCtx.argPrefix)) {
        scheduleEngineCompletion(false);
      } else if (!items.length) {
        hideSuggest();
      }
      return;
    }
  }
  // 前缀树按使用次数返回候选，此处再显式按频度降序（次数相同则最近执行的在前），
  // 保证列表自上而下就是「最常用 → 最少用」，并固定只展示前 SUGGEST_MAX 条。
  // 额外加权：当前 tab / 同一会话最近执行过的命令优先置顶，匹配「当前 tab 上下文」。
  const hits = history
    .suggest(prefix, SUGGEST_MAX * 3, currentShell.value, props.sessionId)
    .slice()
    .sort((a, b) => {
      // 1) 当前 tab 执行过的命令最优先（最近一次执行来源会话 == 当前会话）
      const aCur = a.sessionId && a.sessionId === props.sessionId ? 1 : 0;
      const bCur = b.sessionId && b.sessionId === props.sessionId ? 1 : 0;
      if (aCur !== bCur) return bCur - aCur;
      // 2) 跨所有会话：最近 24h 内执行过的比更早的优先（弱化"匹配当前 tab"以外的陈旧历史）
      const day = Date.now() - 86_400_000;
      const aRecent = a.time >= day ? 1 : 0;
      const bRecent = b.time >= day ? 1 : 0;
      if (aRecent !== bRecent) return bRecent - aRecent;
      // 3) 全局使用次数 → 最近时间
      if (a.useCount !== b.useCount) return b.useCount - a.useCount;
      return b.time - a.time;
    })
    .slice(0, SUGGEST_MAX);
  suggestions.value = hits;
  sugIndex.value = hits.length ? 0 : -1;
  // cd 类命令的幽灵只来自路径补全，绝不把历史命令续写到 cd 后面；
  // 只敲了 `cd`、还没敲空格时连路径补全也不提示（此时补全会在命令与目录之间凭空补空格，
  // 视觉上像把 cd 和内容粘在一起），列表仍照常列历史。
  const cdCmd = isCdPrefix(prefix);
  const cdStage = cdCmd && /\s/.test(prefix);
  ghostItem.value = showGhost.value && !cdCmd ? hits[0] ?? null : null;
  if (hits.length || ghostItem.value) updateHintPos();

  // 普通阶段列表只列历史匹配；cd 参数阶段由补全引擎异步补目录候选
  if (cdStage) {
    const arg = extractCdPathArg(prefix, currentShell.value);
    // shell 内建目标（回主目录 / 上一次目录 / 当前目录 / 上级目录）不补全
    if (arg !== null && arg !== "~" && arg !== "-" && arg !== "." && arg !== "..") {
      scheduleEngineCompletion(true);
    }
  }
};

/** Shell 增强开关切换后立即生效：开启时收起候选浮层，关闭时按当前输入恢复提示 */
watch(bleCompletes, (on) => {
  if (on) hideSuggest();
  else refreshSuggest();
});

/**
 * 提示方式切换后立即生效（无需重启终端）：先收起旧模式的浮层，解除关闭态，
 * 再按当前输入内容重建当前模式下的提示。关闭模式直接收起且不再弹出。
 */
watch(suggestMode, () => {
  suggestDismissed = false;
  hideSuggest();
  refreshSuggest();
});

/**
 * 当前提示模式下会被「Alt+Enter / Alt+L / →」采用的条目：
 * - 幽灵模式：当前幽灵项（↑↓ 循环会同步更新），缺失时回退列表当前项；
 * - 列表模式：只认候选列表高亮项，绝不与隐藏幽灵项混用；
 * - 关闭模式：无。
 */
const activeSuggestItem = (): SuggestItem | null => {
  if (suggestMode.value === "ghost") {
    return ghostItem.value ?? suggestions.value[sugIndex.value] ?? null;
  }
  if (suggestMode.value === "list") {
    return suggestions.value[sugIndex.value] ?? null;
  }
  return null;
};

/** ↑/↓ 在候选间循环切换（幽灵模式与列表模式均保留） */
const moveSuggest = (delta: number) => {
  const n = suggestions.value.length;
  if (!n) return;
  sugIndex.value = (sugIndex.value + delta + n) % n;
  // 幽灵文字跟随选中项，避免「列表高亮 A、幽灵显示 B」
  ghostItem.value = suggestions.value[sugIndex.value] ?? null;
  updateHintPos();
};

/**
 * 计算采纳某候选需要写入 PTY 的字节与采纳后的 lineBuf：
 * - 历史 / 参数候选沿用「去掉已输入前缀后追加后缀」；
 * - 引擎候选按 token 字符区间替换：大小写不一致或 Levenshtein 纠错时用等量退格重写。
 */
const suggestionApply = (item: SuggestItem): { suffix: string; nextLine: string } => {
  if (item.engine && item.engineValue !== undefined) {
    const chars = Array.from(lineBuf);
    const start = Math.max(0, Math.min(chars.length, engineTokenStart.value));
    const end = Math.max(start, Math.min(chars.length, engineTokenEnd.value));
    const tokenText = chars.slice(start, end).join("");
    const prefix = chars.slice(0, start).join("");
    const suffixAfter = chars.slice(end).join("");
    const nextLine = prefix + item.engineValue + suffixAfter;
    const suffix = item.engineValue.startsWith(tokenText)
      ? item.engineValue.slice(tokenText.length)
      : "\x7f".repeat(Array.from(tokenText).length) + item.engineValue;
    return { suffix, nextLine };
  }
  return {
    suffix: item.command.slice(suggestBaseLen()),
    nextLine: leadingInputSpaces() + item.command,
  };
};

/** 记录一次补全候选采用（frecency 持久化；失败静默，不影响输入） */
const recordCompletionUsage = (item: SuggestItem) => {
  if (!item.engine || !item.path) return;
  invoke("completion_record_usage", {
    isRemote: !!props.ssh,
    hostId: props.hostId ?? "",
    kind: item.isDir ? "dir" : "file",
    path: item.path,
  }).catch(() => {});
};

/**
 * 采用任意候选项：只把光标后缺失的后半段写入 PTY，避免重复发送已输入的字符。
 *
 * 目录候选（补全引擎给出、替换值以 `/` 结尾）采用后不收起浮层，而是按新的输入行
 * 立刻续接下一层：`cd Workspace` 按 Tab 补成 `cd Workspace/` 后直接列出子目录，
 * 不必再敲一个字符才重新提示。本地与 SSH 远程走同一分支（引擎两侧协议一致）。
 * 历史命令、文件候选与「采用并执行」（acceptAndSubmitSuggest）仍按原样收起。
 */
const acceptItem = (item: SuggestItem | null | undefined) => {
  if (!props.sessionId || !item) return;
  onActualInput();
  const { suffix, nextLine } = suggestionApply(item);
  lineBuf = nextLine;
  recordCompletionUsage(item);
  const continueDeeper = !!item.engine && !!item.isDir && nextLine.endsWith("/");
  if (continueDeeper) {
    // 先清掉上一层候选：防抖窗口内再按 Tab 时不能拿旧 token 区间重复采纳
    suggestions.value = [];
    sugIndex.value = -1;
    ghostItem.value = null;
    refreshSuggest();
    // 请求要等防抖结束才发出，先把加载态挂上，避免浮层整段消失再出现
    if (engineTimer !== null) {
      engineActive.value = true;
      engineLoading.value = true;
      updateHintPos();
    }
  } else {
    dismissSuggest("accept");
  }
  if (suffix) {
    // 保存写入 Promise：紧接着的 Enter 排在其后才不会提交半截命令，
    // 但等待有上限（见 ENTER_WRITE_TIMEOUT_MS），IPC 挂起也不吞掉第一次回车
    pendingAcceptWrite = invoke("write_session", {
      sessionId: props.sessionId,
      text: suffix,
    })
      .then(() => {})
      .catch(() => {});
  }
};

/** 采用候选列表第 idx 项（默认当前选中） */
const acceptSuggest = (idx = sugIndex.value) => {
  acceptItem(suggestions.value[idx]);
};

/**
 * Alt+Enter / Alt+N：采用（指定下标或当前）候选并立即执行（普通 Enter 只提交已输入内容）。
 * 后缀与回车合并为一次 write_session 写入，字节顺序天然正确：
 * 既不会两次 IPC 并发让 shell 先提交半截命令，也不需要 await 回执才发回车。
 * 旧实现在候选失效或写入失败时直接 return，会把这一次回车静默吞掉。
 * 历史入库用候选全文——此刻终端回显尚未刷新，readInputLine() 会读到补全前的旧行。
 */
const acceptAndSubmitSuggest = (idx?: number) => {
  if (!props.sessionId) return;
  onActualInput();
  // 未指定下标（Alt+Enter）：按当前提示模式取唯一可见的当前条目（幽灵模式取幽灵项，
  // 列表模式取高亮项）；Alt+数字指定下标时严格执行该条列表候选。
  const item =
    idx === undefined
      ? activeSuggestItem()
      : suggestions.value[idx] ?? (showGhost.value ? ghostItem.value : null);
  if (!item) {
    // 候选恰好在本次 keydown 前失效：按普通回车提交当前输入，绝不静默吞键
    ct("ENTER_SUGGEST_FALLBACK");
    commitHistoryLine();
    suggestDismissed = false;
    invoke("handle_input", {
      sessionId: props.sessionId,
      key: "Enter",
      ctrl: false,
      alt: false,
      shift: false,
    }).catch(() => {});
    return;
  }
  const { suffix, nextLine } = suggestionApply(item);
  lineBuf = nextLine;
  recordCompletionUsage(item);
  dismissSuggest("submit-suggest");
  markSubmittedCommand();
  rememberHistoryLine();
  resetInputTracking();
  suggestDismissed = false;
  ct(`ENTER_SUGGEST suffix=${suffix.length}`);
  if (suffix) {
    invoke("write_session", { sessionId: props.sessionId, text: suffix + "\r" }).catch(() => {});
  } else {
    invoke("handle_input", {
      sessionId: props.sessionId,
      key: "Enter",
      ctrl: false,
      alt: false,
      shift: false,
    }).catch(() => {});
  }
};

/**
 * 从历史中删除某条候选：store 会同步移除内存条目与前缀树节点（后端异步删库），
 * 因此本次及后续输入都不会再提示它；同时把它从当前弹窗列表拿掉并修正选中下标。
 */
const removeSuggest = (idx: number) => {
  const item = suggestions.value[idx];
  if (!item) return;
  // 引擎候选（目录/文件）只是提示层数据，Delete 不该试图从历史库删掉它
  if (item.engine || item.kind === "dir" || item.kind === "file") return;
  history.remove(item);
  const rest = suggestions.value.filter((_, i) => i !== idx);
  suggestions.value = rest;
  // 选中项跟随列表变化：删掉选中项之前的项时前移一位，删到越界则回落到新末尾
  if (idx < sugIndex.value) sugIndex.value -= 1;
  else if (sugIndex.value >= rest.length) sugIndex.value = rest.length - 1;
  if (!rest.length) {
    hideSuggest();
  } else {
    // 幽灵文字跟随删除后的选中项（选中项本身被删时落到新的当前项）
    ghostItem.value = rest[Math.max(0, sugIndex.value)] ?? null;
    updateHintPos();
  }
  imeEl.value?.focus({ preventScroll: true });
};

// ===== 键盘 / IME 输入 =====

/** 浏览器保留组合放行（调试工具），其余全部拦截转发后端。
 *  F5 不在此列：WebView2（Chromium 内核）默认把 F5 当「刷新页面」，会清空前端 pane/tab
 *  响应式状态，而后端会话注册表仍在，表现为「所有 tab 关闭、会话列表还有数字却无具体会话」；
 *  桌面终端应用没有刷新网页语义，F5 现在作为普通功能键转发给 shell（CSI 序列）。 */
const RESERVED = (e: KeyboardEvent): boolean =>
  e.key === "F11" || e.key === "F12" ||
  (e.ctrlKey && e.shiftKey && ["I", "J", "C", "R"].includes(e.key));

/** 真实输入落地时把视口滚回实时底部（光标/提示符处）。若视口因回看历史
 * （display_offset>0，即内容超过一屏且停在历史上方）停在历史上，输入前先回到底部，
 * 否则新输入会被 shell 作用于提示符、画面却仍停在历史行，看起来像「键入没反应」。
 * 仅在视口不在底部时发滚动命令，已到底部（display_offset=0）不重复发，无副作用。
 * 额外兜底：满屏后继续输出新行时，后端可能把 cursor_y 推到屏外（== rows）而
 * display_offset 仍为 0，此时光标不绘制，表现为「停在上一行提示符」。这种
 * 「已在底部但光标越界」的情况同样滚到底，避免光标错位/消失。 */
const scrollToPrompt = () => {
  if (!props.sessionId) return;
  // 用模块级 snapshot（完整 TermSnapshot，含 cursor_y）；registry 的 TermSnap 精简版无 cursor 信息
  const snap = snapshot;
  if (!snap) return;
  const layout = ensureFoldLayout();
  if (layout.folds.length > 0) {
    // 折叠态：后端本就停在 offset=0，只需把本地虚拟视口贴回底部并丢弃在途滚轮累积
    pendingScroll = 0;
    foldPinnedBottom = true;
    if (!isFoldAtBottom(layout)) {
      foldViewTop = layout.maxTop;
      scrollbar.lastTouch = performance.now();
    }
    if (snap.cursor_y >= snap.rows) {
      // 与普通视图一致：光标越界时补一次回底请求，让后端重推对齐后的快照
      pendingScroll = 0;
      invoke("term_scroll_to", { sessionId: props.sessionId, offset: 0 }).catch((err) =>
        console.warn(`term_scroll_to(0) failed for ${props.sessionId}:`, err),
      );
    }
    dirty = true;
    return;
  }
  if (snap.display_offset > 0 || snap.cursor_y >= snap.rows) {
    // 回底优先：丢弃在途滚轮累积，避免下一帧 flush 的 term_scroll(delta) 覆盖本次回底（DEF-05）
    pendingScroll = 0;
    invoke("term_scroll_to", { sessionId: props.sessionId, offset: 0 }).catch((err) =>
      console.warn(`term_scroll_to(0) failed for ${props.sessionId}:`, err),
    );
  }
};

/**
 * 真实输入落地时：取消鼠标选区并把视口定位到光标（提示符）处。
 * 仅用于字符键入 / 回车 / 退格 / 粘贴 / 输入法上屏 / 采用历史候选等确实改变
 * 命令行内容的场景；鼠标选择、滚轮、滚动条、复制 / 全选 / 翻页等快捷键一律
 * 不调用，视口停在用户正在查看的位置。
 */
const onActualInput = () => {
  if (selection) {
    selection = null;
    dirty = true; // 标脏后由 rAF 循环统一重绘，立即擦掉选区高亮
  }
  scrollToPrompt();
};

/** 复位输入法组字态：Esc / Alt+H / Ctrl+C / 右键菜单 Esc 共用，避免 composing 卡住吞掉后续按键 */
const resetImeComposing = (reason: string) => {
  composing = false;
  imeEndedAt = 0;
  imeEndedStamp = 0;
  imeInputGuardUntil = Date.now() + 30;
  if (imeEl.value) imeEl.value.value = "";
  ct(`IME_DISMISS ${reason}`);
};

const onKeydown = (e: KeyboardEvent) => {
  // SSH 断开态：会话已不存在，忽略全部按键（遮罩接管交互，重连后恢复输入）
  if (props.disconnected) return;
  // Ctrl+C 是中断信号而非文本输入：中文输入法组字态或 WebView2 给控制键打 keyCode=229 时，
  // 若被下方组字守卫拦下，编译中按 Ctrl+C 将完全无反应（0x03 根本不写 PTY）。
  // 输入法组字时 WebView2 可能把 e.key 报成 "Process"/"Unidentified"，
  // 故同时按物理键位 KeyC 兜底识别。
  const isInterrupt =
    e.ctrlKey &&
    !e.altKey &&
    !e.metaKey &&
    (e.key.toLowerCase() === "c" ||
      ((e.keyCode === 229 || e.key === "Process" || e.key === "Unidentified") &&
        e.code === "KeyC"));
  // 组字中按 Esc / Alt+H 关闭候选窗：部分输入法不会补发 compositionend，
  // 若不在此时复位组字状态，后续所有按键都会被下面的 composing 分支吞掉。
  // 不 preventDefault，把 Esc 交还输入法完成取消组字。
  const isDismissKey = e.key === "Escape" || (e.altKey && e.key.toLowerCase() === "h");
  if (composing && (isDismissKey || isInterrupt)) {
    resetImeComposing(isInterrupt ? "ctrl_c" : "composing_reset");
    if (isDismissKey) return;
  }
  // IME 组字中（拼音/仮名尚未上屏）：不能 preventDefault，否则输入法候选窗与上屏被打断，
  // 表现为「无法输入中文」。组件自己的 composing 标记才是组字权威（compositionstart/end 维护）。
  // 微软拼音等输入法在「无组字」状态下也会给空格、Enter、Backspace、方向键打上 229/isComposing，
  // 若按 229 一律丢弃，这些键就会无反应（DEF-65）：仅在无真实组字时放行控制/编辑键，
  // 组字候选期间的 "Process"/"Unidentified" 等仍交还输入法处理。
  // Ctrl+C 例外：中断信号须穿透组字态，否则卡在 composing 时无法终止前台程序。
  if (composing) return;
  if (!isInterrupt && (e.isComposing || e.keyCode === 229)) {
    const isEditOrControlKey =
      e.key === " " ||
      e.key === "Enter" ||
      e.key === "Backspace" ||
      e.key === "Delete" ||
      e.key === "Tab" ||
      e.key === "Escape" ||
      e.key === "Home" ||
      e.key === "End" ||
      e.key === "PageUp" ||
      e.key === "PageDown" ||
      e.key.startsWith("Arrow");
    if (!isEditOrControlKey) return;
  }
  // 用回车从输入法候选窗选词：compositionend 会紧跟一个 Enter keydown，必须吞掉。
  // 只在「刚有文本上屏」+「与 compositionend 属于同一手势」时吞一次：
  // 选词上屏（空格/数字）后用户紧接着按下的真实回车是独立手势，不能被误吞；
  // 用户主动关闭候选时 dismissSuggest 会清零时间戳，第一次 Enter 一定是真实提交。
  const sameImeGesture =
    imeEndedStamp > 0 && Math.abs(e.timeStamp - imeEndedStamp) < IME_SAME_GESTURE_MS;
  if (
    e.key === "Enter" &&
    imeEndedAt > 0 &&
    Date.now() - imeEndedAt < IME_ENTER_GUARD_MS &&
    sameImeGesture
  ) {
    imeEndedAt = 0;
    imeEndedStamp = 0;
    ct("ENTER_IME_GUARD");
    e.preventDefault();
    return;
  }
  // AI 模式：键盘交给画布内的 AI 输入行（输入/候选/执行都在画布上，不写 PTY）
  if (aiActive.value) {
    onAiKeydown(e);
    return;
  }
  // ===== 配置化快捷键（优先级高于终端字节透传）=====
  // 复制：Ctrl+C 在终端里是 SIGINT，故默认用 Ctrl+Shift+C，可从设置页改
  const sc = cfg.config.shortcuts;
  if (comboMatches(e, sc.copy)) {
    e.preventDefault();
    e.stopPropagation();
    copySelection();
    return;
  }
  // 粘贴：把剪贴板文本按 \r 分行写入 PTY（多行会逐行执行）
  if (comboMatches(e, sc.paste)) {
    e.preventDefault();
    e.stopPropagation();
    void pasteFromClipboard();
    return;
  }
  // 清屏：发送 Ctrl+L
  if (comboMatches(e, sc.clearScreen)) {
    e.preventDefault();
    e.stopPropagation();
    clearScreen();
    return;
  }
  // 全选终端内容
  if (comboMatches(e, sc.selectAll)) {
    e.preventDefault();
    e.stopPropagation();
    // 可见区域第一行/最后一行的内容行号（不能用屏上行 0..rows-1：回看历史时 lid 会变成负数）；
    // 折叠态按虚拟视口可见行取首尾，避免把隐藏区间也纳入选区
    const edges = visibleLineEdges();
    // 选区终点为排他列：用 cols 才能覆盖末行最后一列（与三击整行一致）
    selection = edges ? { sr: edges.first, sc: 0, er: edges.last, ec: cols } : null;
    dirty = true; // 标脏后由 rAF 循环统一重绘（无 rerender 这类同步重绘入口）
    return;
  }
  // ===== 密码提示候选（优先级高于历史提示）=====
  // 光标行命中后端 password-prompt 时展示秘钥库里的密码候选：
  // ↑/↓ 或 Alt+J/K 切换、Enter 或 Alt+L 填入、Alt+1..9 直选、Esc 或 Alt+H 关闭。
  // 用户已手输字符时 Enter 交还终端：避免把手输密码替换成凭据密码（sudo 失败次数有限）。
  if (passwordCandidates.value.length) {
    const isAltJkPwd =
      e.altKey && !e.ctrlKey && !e.metaKey &&
      (e.key.toLowerCase() === "j" || e.key.toLowerCase() === "k");
    if (isAltJkPwd || e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      e.stopPropagation();
      const down = isAltJkPwd
        ? e.key.toLowerCase() === "j"
        : e.key === "ArrowDown";
      movePasswordIndex(down ? 1 : -1);
      updateHintPos();
      return;
    }
    // Alt+1..9：物理键位判定（与历史候选一致），超出列表长度仍交给终端
    if (
      e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey &&
      /^Digit[1-9]$/.test(e.code)
    ) {
      const idx = Number(e.code.slice(5)) - 1;
      if (idx < passwordCandidates.value.length) {
        e.preventDefault();
        e.stopPropagation();
        void acceptPasswordCandidate(idx);
        return;
      }
    }
    if ((e.key === "Enter" && !e.altKey) || (e.altKey && e.key.toLowerCase() === "l")) {
      if (!passwordTyped) {
        e.preventDefault();
        e.stopPropagation();
        void acceptPasswordCandidate(passwordIndex.value);
        return;
      }
    }
    if (
      (e.altKey && e.key.toLowerCase() === "h") ||
      (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.metaKey)
    ) {
      e.preventDefault();
      e.stopPropagation();
      dismissPasswordPrompt();
      return;
    }
  }
  // ===== cd 并列候选（回车时最高分并列，等用户选一个目录）=====
  // ↑↓/Alt+J·K 选择、Enter/Alt+L 进入选中目录、Alt+1..9 直选、Esc/Alt+H 收起并按原文执行。
  // 其余按键视为放弃候选：先收起再继续按终端语义处理，用户可以接着编辑同一行原文。
  if (cdChoices.value.length) {
    const isAltJkCd =
      e.altKey && !e.ctrlKey && !e.metaKey &&
      (e.key.toLowerCase() === "j" || e.key.toLowerCase() === "k");
    if (isAltJkCd || e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      e.stopPropagation();
      const n = cdChoices.value.length;
      const down = isAltJkCd ? e.key.toLowerCase() === "j" : e.key === "ArrowDown";
      cdChoiceIndex.value = (cdChoiceIndex.value + (down ? 1 : -1) + n) % n;
      updateHintPos();
      return;
    }
    // Alt+1..9：物理键位判定（与历史候选一致），超出列表长度仍交给终端
    if (
      e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey &&
      /^Digit[1-9]$/.test(e.code)
    ) {
      const idx = Number(e.code.slice(5)) - 1;
      if (idx < cdChoices.value.length) {
        e.preventDefault();
        e.stopPropagation();
        acceptCdChoice(idx);
        return;
      }
    }
    if (e.key === "Enter" || (e.altKey && e.key.toLowerCase() === "l")) {
      e.preventDefault();
      e.stopPropagation();
      acceptCdChoice(cdChoiceIndex.value);
      return;
    }
    if (
      e.key === "Escape" ||
      (e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === "h")
    ) {
      e.preventDefault();
      e.stopPropagation();
      cancelCdChoice();
      return;
    }
    closeCdChoice();
  }
  // 命令提示激活时（关闭模式不进入）：Alt+Enter 采用并执行当前提示、↑↓/Alt+J·K 切换候选、
  // Alt+L（→）采用当前提示、Alt+H/Esc 取消提示；列表模式额外支持 Alt+1..9 直接执行与
  // Delete 删除历史项。普通 Enter 不拦截，按终端语义直接提交当前输入。
  // Tab：候选可见时接管——多候选先补公共前缀，单候选/前缀已补全则接受选中项；
  // 无候选时仍走下方原有分支透传给 shell 原生补全。
  if (suggestMode.value !== "off" && (suggestions.value.length || ghostItem.value)) {
    if (e.key === "Tab" && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey) {
      e.preventDefault();
      e.stopPropagation();
      // 公共前缀优先：多候选且公共前缀比当前 token 更长时先补到公共前缀
      if (!engineDirectComplete.value && suggestions.value.length > 1 && engineCommonPrefix.value) {
        const chars = Array.from(lineBuf);
        const start = Math.max(0, Math.min(chars.length, engineTokenStart.value));
        const end = Math.max(start, Math.min(chars.length, engineTokenEnd.value));
        const tokenText = chars.slice(start, end).join("");
        if (
          engineCommonPrefix.value.startsWith(tokenText) &&
          engineCommonPrefix.value.length > tokenText.length
        ) {
          const suffix = engineCommonPrefix.value.slice(tokenText.length);
          const nextLine = chars.slice(0, start).join("") + engineCommonPrefix.value + chars.slice(end).join("");
          lineBuf = nextLine;
          onActualInput();
          pendingAcceptWrite = invoke("write_session", {
            sessionId: props.sessionId,
            text: suffix,
          })
            .then(() => {})
            .catch(() => {});
          engineTokenEnd.value = start + Array.from(engineCommonPrefix.value).length;
          updateHintPos();
          // 输入行已变长：按新 token 重新请求一次，保证后续幽灵/候选与当前行一致
          scheduleEngineCompletion(engineIsCd);
          return;
        }
      }
      acceptItem(activeSuggestItem());
      return;
    }
    if (e.key === "Enter" && e.altKey) {
      e.preventDefault();
      e.stopPropagation();
      acceptAndSubmitSuggest();
      return;
    }
    // Alt+1..9（列表模式）：直接采用并立即执行第 N 条候选；编号显示在候选项右侧，
    // 用物理键位 e.code 判定，避免 Alt+数字在不同键盘布局下 e.key 变形；
    // 只对实际存在的候选拦截，超出列表长度的 Alt+N 仍交给终端（shell 的数字参数键）。
    if (
      showSuggestList.value &&
      e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey &&
      /^Digit[1-9]$/.test(e.code)
    ) {
      const idx = Number(e.code.slice(5)) - 1;
      if (idx < suggestions.value.length) {
        e.preventDefault();
        e.stopPropagation();
        acceptAndSubmitSuggest(idx);
        return;
      }
    }
    if ((e.key === "ArrowRight" && !e.altKey) || (e.altKey && e.key.toLowerCase() === "l")) {
      e.preventDefault();
      e.stopPropagation();
      acceptItem(activeSuggestItem());
      return;
    }
    // Alt+H / Esc：只关闭提示，保留已输入内容。Esc 不再把 ESC 发给 shell：
    // PowerShell/CMD 会清空输入行，关闭候选后的第一次回车就只剩空命令（表现为无响应）。
    if (
      (e.altKey && e.key.toLowerCase() === "h") ||
      (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.metaKey)
    ) {
      e.preventDefault();
      e.stopPropagation();
      dismissSuggest(e.key === "Escape" ? "esc-list" : "alt-h");
      return;
    }
    const isAltJK = e.altKey && (e.key.toLowerCase() === "j" || e.key.toLowerCase() === "k");
    // ↑/↓ 与 Alt+J/K：在候选列表内循环，幽灵文字跟随选中项（幽灵模式同样保留循环）
    if (isAltJK || e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      e.stopPropagation();
      const dir = isAltJK
        ? (e.key.toLowerCase() === "j" ? 1 : -1)
        : (e.key === "ArrowDown" ? 1 : -1);
      moveSuggest(dir);
      return;
    }
    // Delete（列表模式）：删除当前选中的候选历史（目录补全不是历史条目，不可删）
    if (showSuggestList.value && e.key === "Delete" && !e.ctrlKey && !e.altKey && !e.metaKey) {
      e.preventDefault();
      e.stopPropagation();
      removeSuggest(sugIndex.value);
      return;
    }
  }
  // Alt+H 是关闭提示的专用键：列表已被输出回显自动收起时也要进入关闭态，
  // 否则下一次 session-output 的 refreshSuggest 可能把列表弹开，把紧随的 Enter
  // 拦进候选执行分支（第一次回车不响应）；同时不把 Alt+H 字节发给 shell。
  if (e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === "h") {
    e.preventDefault();
    e.stopPropagation();
    dismissSuggest("alt-h-empty");
    return;
  }
  if (RESERVED(e) || !props.sessionId) return;
  // ===== git commit 的 AI 辅助（仅裸回车；拦截后由右下角气泡决定执行方式）=====
  // 第二次回车：气泡还开着说明用户想直接提交，放过这次回车并收起气泡。
  // 拦截时不向 PTY 发送任何字节，原命令留在 shell 输入行上，气泡关闭时再补发回车。
  if (
    e.key === "Enter" &&
    !e.ctrlKey &&
    !e.altKey &&
    !e.metaKey &&
    !e.shiftKey &&
    !props.disconnected &&
    props.sessionId
  ) {
    if (gitAi.visible && gitAi.sessionId === props.sessionId) {
      e.preventDefault();
      e.stopPropagation();
      gitAi.runOriginal();
      return;
    }
    const command = (readInputLine() ?? lineBuf).trim();
    if (gitAi.shouldPrompt(command)) {
      e.preventDefault();
      e.stopPropagation();
      onActualInput();
      gitAi.prompt(
        { sessionId: props.sessionId, command, shell: currentShell.value },
        () => {
          lineBuf = "";
          resetInputTracking();
        },
      );
      // 目录解析是异步的（SSH 取 home / 本地取进程 cwd），生成前补齐即可
      void resolveCdBase()
        .then((dir) => gitAi.setCwd(dir))
        .catch(() => {});
      hideSuggest();
      lineBuf = "";
      resetInputTracking();
      return;
    }
  }
  // 不再以 props.active 门控键盘：keydown 能派发到画布即说明画布持有 DOM 焦点
  // （事件目标必为焦点元素），此时门控只会丢真实输入——群发分块 active 恒 false
  // （语义就是「点击哪块键入哪块」），多 pane 下点击非活动 pane 的画布后
  // props 尚未刷新也会丢首字符。焦点管理由 active watch / 点击聚焦负责。
  // 终端惯例：Shift+PageUp/PageDown 本地翻页滚动（不发给 shell）
  if (e.shiftKey && (e.key === "PageUp" || e.key === "PageDown")) {
    e.preventDefault();
    e.stopPropagation();
    const delta = e.key === "PageUp" ? rows : -rows;
    // 折叠态翻页只动本地虚拟视口（scrollFoldView 返回 false 表示无折叠，走原后端滚动）
    if (!scrollFoldView(delta)) {
      invoke("term_scroll", { sessionId: props.sessionId, delta }).catch((err) =>
        console.warn(`term_scroll(PageUp/Down) failed for ${props.sessionId}:`, err),
      );
    }
    return;
  }
  // 终端聚焦时接管所有按键：阻止浏览器默认行为（空格滚动、' 查找等）。
  // 注：Ctrl/Cmd +/-/0 缩放已上提到 onGlobalKeydown（捕获阶段），
  // 使焦点不在终端时也能缩放，与 Ctrl+滚轮效果一致。
  e.preventDefault();
  e.stopPropagation();
  // 密码提示期间用户开始手输：此后 Enter 交还终端（见上方密码候选分支）
  if (passwordCandidates.value.length) passwordTyped = true;
  // 方向键 / 功能键 / Esc / Ctrl+C 等虽会转发给 shell，但不写入新的命令行内容，
  // 不清选区；只有下面确实改变输入的分支才调用 onActualInput()。
  // 视口停在历史上方时例外：这些键仍要滚回光标处，否则 shell 的动作发生在
  // 实时底部、画面却停在历史行，看起来像「按键没反应」（见下方方向键分支）。
  // 回车（Enter）：先记录到命令历史、滚回光标/提示符处，再发送回车，
  // 保证回车作用于实时底部而非历史
  let afterWrite: Promise<void> | null = null;
  /** 本次 Enter 的 cd 模糊解析结果；null = 未启用 / 不适用，按原生语义发回车 */
  let fuzzyPlan: Promise<FuzzyCdResult | null> | null = null;
  let fuzzyOriginalTarget: string | null = null;
  /** 本次 Enter 的跨平台路径改写；null = 不适用，按用户原命令执行 */
  let pathPlan: PathAdaptPlan | null = null;
  if (e.key === "Enter") {
    onActualInput();
    // →（Alt+L）采用候选后，后缀写入 PTY 尚未完成：回车排在其后（有超时上限），
    // 且此刻画面回显可能还没到，历史入库直接用缓冲里的完整命令
    afterWrite = pendingAcceptWrite;
    pendingAcceptWrite = null;
    ct(`ENTER_GENERIC pending=${!!afterWrite} dismissed=${suggestDismissed}`);
    // 改写前提：能得到「shell 输入行上真实存在的完整命令」。SSH 回显常落后于按键，
    // 直接用画面文本会判定不可改写，模糊跳转与跨平台路径改写都会静默失效；
    // 因此以画面为权威、用按键缓冲补齐回显缺的尾部（两者一致时与旧行为等价）。
    const liveBottom =
      !!props.sessionId && !!snapshot && !snapshot.is_alt && snapshot.display_offset === 0;
    const inputSpan = liveBottom ? readInputSpan() : null;
    // 纯回显滞后：画面只是按键缓冲的前缀。shell 侧 Tab 补全会让两者不再是前缀关系，
    // 因此该判定天然把「命令已被 shell 改写」的情形排除在外。
    const echoLagging =
      !!inputSpan && !bufferStale &&
      lineBuf.length > inputSpan.text.length && lineBuf.startsWith(inputSpan.text);
    // 光标必须停在输入行末尾：按过 ← / Home 后再输入时，缓冲仍按「逐字追加」记录，
    // 与 shell 行上的实际内容不再对应，按字符数退格会删坏命令，一律不改写。
    const cursorRowLine = liveBottom
      ? lineAtSnapshotRow(snapshot!, snapshot!.cursor_y + snapshot!.display_offset)
      : null;
    const atLineEnd =
      !!cursorRowLine && !rowSubText(cursorRowLine.runs, snapshot!.cursor_x, cols).trim();
    const editLine = inputSpan ? resolveSubmittedText(inputSpan) : null;
    // 回显滞后期间按过 Tab：shell 行上可能已被补全成别的文本，按字符数退格会删错，
    // 此时退回「不可改写」，命令按原样提交（与旧行为一致）。
    const rewritable =
      lineBuf.trim().length > 0 &&
      atLineEnd &&
      !!editLine && editLine.trim().length > 0 &&
      !(echoLagging && tabSinceInput);
    // 跨平台路径适配独立于 cd 模糊跳转开关：只改「另一种平台的绝对路径」，语义确定、无需 IPC。
    // 关键：它自带「整行退格 + 新参数 + 回车」，会覆盖当前画面上的完整命令，不依赖候选后缀
    // 写入（afterWrite）的结果，因此不能被 afterWrite 否决。否则「粘贴路径后回车」一旦伴随
    // 历史候选采纳，改写就被静默跳过，原 Windows 路径被 bash 当转义串 → 路径错乱卡住。
    pathPlan = rewritable ? planPathAdapt(editLine!, currentShell.value) : null;
    // cd 模糊跳转基于输入片段改写，仍要求无候选延迟写入（避免与 suffix 写入并存时删错）
    const canRewrite = rewritable && !afterWrite && cfg.config.cdFuzzyMatch;
    const parsed = canRewrite && !pathPlan ? parseFuzzyCdArg(editLine!) : null;
    if (parsed) {
      fuzzyPlan = planFuzzyCd(parsed).catch(() => null);
      fuzzyOriginalTarget = extractCdTarget(editLine!, currentShell.value);
    }
    // 提交瞬间登记命令粗体段：此刻输入起点 + 按键缓冲都还在，回看历史时按行号稳定定位。
    // 路径改写已知最终回显文本，直接按改写后登记；不改写则按原命令登记。
    // 回显文本变化会使绘制前的严格校验不匹配，表现为回车后丢失粗体。
    // 模糊 cd 有解析在途时整段推迟到结果出来（见 fire）：并列候选要先让用户选目录，
    // 否则历史会先记下一条实际没执行过的 `cd <片段>`。
    if (fuzzyPlan) {
      suggestDismissed = false;
    } else {
      markSubmittedCommand(pathPlan?.finalText);
      // 路径已改写时优先按改写后的目标登记目录（即使伴随候选延迟写入），避免原命令的
      // 「另一种平台」写法把基准目录算错；无改写时仍按是否有候选延迟写入分别处理。
      if (pathPlan) {
        commitHistoryLine(pathPlan.target);
      } else if (afterWrite) {
        rememberHistoryLine();
        resetInputTracking();
      } else {
        commitHistoryLine();
      }
      suggestDismissed = false;
    }
  } else if (e.key === "Backspace") {
    onActualInput();
    suggestDismissed = false;
    lineBuf = lineBuf.slice(0, -1);
    // Ctrl/Alt+Backspace 是删词：缓冲只退了一格，已不再等于命令行
    if (e.ctrlKey || e.altKey || e.metaKey) bufferStale = true;
    refreshSuggest();
  } else if (e.key === "Escape" || isInterrupt) {
    // Esc / Ctrl+C：放弃当前行，清空采集缓冲（近似处理，shell 行编辑可能已改动缓冲）。
    // 列表可见时的 Esc 已在上面被「只关闭候选」分支拦下，这里只处理列表不可见的情况。
    // 视口停在历史上方时先滚回光标：否则中断后不再有新输出把画面带回底部，
    // 明明已发 0x03 却看不到提示符，观感等同「Ctrl+C 无反应」。
    scrollToPrompt();
    // Esc 清除列选择（普通流式选区保持既有行为）
    if (e.key === "Escape" && selection?.column) {
      selection = null;
      dirty = true;
    }
    lineBuf = "";
    resetInputTracking();
    if (e.key === "Escape") dismissSuggest("esc-line");
    else {
      suggestDismissed = true;
      refreshSuggest();
    }
  } else if (!e.ctrlKey && !e.altKey && !e.metaKey && e.key.length === 1) {
    onActualInput();
    suggestDismissed = false;
    // 只有落在 shell 提示符行的按键才进命令行缓冲：top/less 等前台程序里的按键（如 top 里
    // 按 q 退出）同样走可打印字符分支，若照旧累加，缓冲会残留 "q"；下一条输入的命令就被拼成
    // "qss" 登记成命令段，折叠时命令头校验与画面文本对不上，折叠被当成失效而静默取消（DEF-12）
    if (beginInput()) {
      // 重新手敲 = 回到逐字累加模式，结束行编辑的整体替换态，
      // 否则 syncLineBufFromGrid 会用画面文本整体替换、冲掉刚敲的字符。
      bufferStale = false;
      lineBuf += e.key;
      refreshSuggest();
    }
  } else if (
    e.key.startsWith("Arrow") ||
    e.key === "Home" || e.key === "End" ||
    e.key === "Delete" || e.key === "Insert" ||
    ((e.ctrlKey || e.altKey || e.metaKey) &&
      e.key !== "Control" && e.key !== "Alt" && e.key !== "Meta")
  ) {
    // 这些键由 shell 行编辑处理（移动光标 / 删词 / 清行），缓冲不再逐字对应命令行；
    // 只影响 Enter 时用缓冲补全回显滞后的判断，画面文本仍以终端为准
    bufferStale = true;
    // 上/下箭头召回历史时，命令由 shell 直接回显到画面、不经过逐字 keydown，
    // 此前 lineBuf/inputStart 始终是空的，导致这条命令提交时 markSubmittedCommand
    // 拿不到文本而不登记粗体（表现为历史召回的命令永不加粗）。
    // 视口停在历史上方时，方向键等行编辑键同样意味着「回到实时交互」：先滚回光标处，
    // 否则 shell 翻历史 / 移动光标的结果发生在实时底部、画面仍停在历史行，像按键没反应。
    // 不清选区（不同于 onActualInput）：选区按内容行记录，滚回后自然不可见。
    // 必须先滚回再记录输入起点：折叠视图离开实时底部时 beginInput 会跳过，顺序反了会漏记。
    scrollToPrompt();
    // 此刻（shell 回显前）光标正停在空提示符后 = 命令起点，据此建立输入起点；
    // beginInput 幂等（已有起点则跳过），随后 syncLineBufFromGrid 会把回显的历史命令
    // 从该起点同步进 lineBuf，输入时实时粗体与提交后登记便都能覆盖。
    beginInput();
  }
  const sendKey = () => {
    invoke("handle_input", {
      sessionId: props.sessionId,
      // 组字态下 e.key 可能是 "Process"：后端只认单字符键名，中断统一归一化为 "c"
      key: isInterrupt ? "c" : e.key,
      ctrl: e.ctrlKey,
      alt: e.altKey,
      shift: e.shiftKey,
    }).catch(() => {});
  };
  const fallbackTarget = fuzzyOriginalTarget;
  if (e.key === "Enter" && pathPlan) {
    // 跨平台路径改写：一次性写入「退格 + 新参数 + 回车」，字节顺序天然正确；
    // 目录跟踪已在提交时按改写后的目标登记（commitHistoryLine(pathPlan.target)）
    ct(`ENTER_PATH_ADAPT target=${pathPlan.target}`);
    const fire = () => {
      if (props.sessionId) {
        invoke("write_session", { sessionId: props.sessionId, text: pathPlan.text }).catch(() => {});
      } else {
        sendKey();
      }
    };
    // 候选后缀写入（afterWrite）已在飞行中时，等它落盘再发改写字节，
    // 否则退格数按「画面已有完整命令」算出，可能先于 suffix 到达而删错内容。
    // 与既有兜底一致加超时，IPC 挂起也不吞掉这次提交。
    if (afterWrite) {
      let sent = false;
      const once = () => { if (!sent) { sent = true; fire(); } };
      void afterWrite.then(once).catch(once);
      setTimeout(once, ENTER_WRITE_TIMEOUT_MS);
    } else {
      fire();
    }
  } else if (e.key === "Enter" && fuzzyPlan) {
    // 与「候选后缀写入」同样的兜底：解析失败或超时都按原样发回车，绝不吞掉这次提交。
    // 命中时一次 write_session 写入「退格 + 真实目录名 + 回车」，字节顺序天然正确。
    let sent = false;
    /** 按用户原文提交：先补上被推迟的登记（粗体段 + 历史），再发回车 */
    const submitOriginal = () => {
      markSubmittedCommand();
      // 未改写：按用户输入的原目标登记目录（失准时最多匹配不到，不会误进目录）
      commitHistoryLine(fallbackTarget ?? undefined);
      suggestDismissed = false;
      sendKey();
    };
    const fire = (res: FuzzyCdResult | null) => {
      if (sent) return;
      sent = true;
      // 并列候选：这次回车先不发送，等用户选目录（Esc 再按原文执行）。
      // Shell 增强会话的补全由 ble.sh 在 shell 侧完成，不叠加应用侧浮层，按原文提交。
      if (res?.kind === "choose" && !bleCompletes.value) {
        showCdChoice(res.parsed, res.names, fallbackTarget);
        return;
      }
      if (res?.kind === "rewrite" && props.sessionId) {
        // 改写会替换命令行参数：历史与粗体段都按最终执行的命令登记（用户敲的片段从未提交过）。
        // 不能走 commitHistoryLine：它会用画面回读覆盖 lineBuf，把没执行过的片段记进历史。
        lineBuf = res.finalText;
        markSubmittedCommand(res.finalText);
        rememberHistoryLine(res.target);
        resetInputTracking();
        suggestDismissed = false;
        ct(`ENTER_FUZZY_CD target=${res.target}`);
        invoke("write_session", { sessionId: props.sessionId, text: res.text }).catch(() => {});
      } else {
        submitOriginal();
      }
    };
    void fuzzyPlan.then(fire).catch(() => fire(null));
    setTimeout(() => {
      // 超时兜底按原命令提交：诊断日志区分「结果为 null」与「解析没赶上回车」
      if (!sent) ct("FUZZY_CD_TIMEOUT");
      fire(null);
    }, props.ssh ? FUZZY_CD_TIMEOUT_SSH_MS : FUZZY_CD_TIMEOUT_MS);
  } else if (e.key === "Enter" && afterWrite) {
    // 后缀先到 shell 的串行保证不能变成「无限等待」：IPC 挂起时超时也发回车，
    // 幂等标志保证只发一次。这是「第一次回车无响应、第二次才触发」的关键兜底。
    let sent = false;
    const fire = () => {
      if (sent) return;
      sent = true;
      sendKey();
    };
    void afterWrite.then(fire);
    setTimeout(fire, ENTER_WRITE_TIMEOUT_MS);
  } else {
    // Tab 由 shell 侧补全：输入行可能被 shell 改写，标记后供回车改写时保守判断
    if (e.key === "Tab") tabSinceInput = true;
    sendKey();
  }
};

/** 组字开始：清空承载层，保证从上屏文本的干净起点开始 */
const onCompositionStart = () => {
  composing = true;
  if (imeEl.value) imeEl.value.value = "";
};

/** IME 组合输入完成 → 直写字节流（中文/日文等 keydown 拿不到最终文本） */
const onCompositionEnd = (e: CompositionEvent) => {
  composing = false;
  const ta = e.target as HTMLTextAreaElement;
  // 取文本后立即清空 IME 承载层；随后的 input 事件读到空值，不会重复提交
  const text = e.data ?? ta.value;
  ta.value = "";
  imeInputGuardUntil = Date.now() + 30;
  if (!text) return;
  // AI 模式：中文/日文等 IME 上屏文本进 AI 输入行，不写 PTY
  if (aiActive.value) {
    ai.input += text;
    ai.clearError();
    return;
  }
  if (!props.sessionId) return;
  onActualInput();
  // 只有「确实有文本上屏」才可能是选词确认回车。按 Esc 取消组字（text 为空）时
  // 不设抑制窗口，紧随的第一次 Enter 应正常提交命令，而不是被当作选词回车吞掉。
  imeEndedAt = Date.now();
  imeEndedStamp = e.timeStamp;
  // IME 上屏的文本同样属于命令行输入，记录起点以便 Enter 时从画面还原完整命令
  beginInput();
  rememberTypedText(text);
  // 密码提示期间用户通过 IME 手输：此后 Enter 交还终端，不采用凭据候选覆盖
  if (passwordCandidates.value.length) passwordTyped = true;
  invoke("write_session", { sessionId: props.sessionId, text }).catch(() => {});
};

/** 非组合路径的文本输入兜底（如粘贴、手写/语音输入直接上屏）：
 *  组字期间浏览器也会持续派发 input（内容是未上屏的拼音），必须原样忽略，
 *  否则拼音字母会被当文本发进 PTY 并清空承载层，直接打断输入法组字 */
const onImeInput = (e: Event) => {
  if ((e as InputEvent).isComposing) return;
  const ta = e.target as HTMLTextAreaElement;
  // 组字刚结束：部分输入法会在 compositionend 后补发一个带最终文本的 input，
  // 该文本已由 compositionend 发送，这里清空丢弃，避免同一段中文重复写入。
  // 用独立的截止时间，不与「选词回车抑制」共用 imeEndedAt（后者可被关闭候选清零）。
  if (Date.now() < imeInputGuardUntil) {
    ta.value = "";
    return;
  }
  const text = ta.value;
  if (!text) return;
  ta.value = "";
  // AI 模式：非组字路径上屏的文本同样进 AI 输入行
  if (aiActive.value) {
    ai.input += text;
    ai.clearError();
    return;
  }
  if (!props.sessionId) return;
  onActualInput();
  beginInput();
  rememberTypedText(text);
  // 密码提示期间用户开始手输（含输入法上屏）：此后 Enter 交还终端
  if (passwordCandidates.value.length) passwordTyped = true;
  invoke("write_session", { sessionId: props.sessionId, text }).catch(() => {});
};

// ===== 文本选择（流式选择：起点→终点按行顺序，行尾不连下一行行首；复用 rAF 绘制，零额外重绘） =====

/** 鼠标事件 → 屏上行/列（clamp 到视口；列含宽字符占 2 格，与绘制侧一致） */
const cellFromEvent = (e: MouseEvent, rect: DOMRect) => {
  if (!snapshot) return null;
  // 终端内容整体右移 gutter 宽度（时间/行号），点击列须先减去 gutter 字符数再换算内容列，
  // 否则选区/光标会整体右偏一个 gutter 宽度（表现为选中 https://www 却高亮到后面的字符）。
  const gwChars = gutterChars(panel.showLineNumbers, panel.showTimestamps, lineNoWidth);
  const col = Math.floor((e.clientX - rect.left) / cellW) - gwChars;
  const viewRow = Math.floor((e.clientY - rect.top) / cellH);
  const row = Math.max(0, Math.min((rows || snapshot.rows) - 1, viewRow));
  // 折叠命令行整体右移了缩进格数：点击列扣回缩进，否则选区起止与双击选词会整体右偏
  const ln = lineNoAtScreenRow(row);
  const shiftCells = contentShiftCells();
  return {
    row,
    col: Math.max(0, Math.min(snapshot.cols, col - shiftCells)),
  };
};

/** 当前快照是否处于鼠标上报模式；UTF8(1005) 本实现未支持，避免发错编码 */
const mouseReporting = (): boolean => {
  const mode = snapshot?.mouse_mode ?? 0;
  if (!(mode & MOUSE_REPORT_ENABLED)) return false;
  // 1006 与 1005 同时开启时按终端惯例优先 SGR；仅 1005 时退回本地选择
  return !!(mode & MOUSE_SGR) || !(mode & MOUSE_UTF8);
};

/** 鼠标事件修饰键 → SGR / X10 共用的 Cb 高位（Shift=4, Alt=8, Ctrl=16） */
const mouseModifierBits = (e: MouseEvent | WheelEvent): number =>
  (e.shiftKey ? 4 : 0) | (e.altKey ? 8 : 0) | (e.ctrlKey ? 16 : 0);

/** 编码并写入鼠标报告：SGR 1006（ESC[<Cb;Cx;CyM/m），无 SGR 时退回 X10（ESC[M + 3 字节） */
const sendMouseReport = (
  col: number,
  row: number,
  button: number,
  pressed: boolean,
  motion: boolean,
  mods: number,
) => {
  if (!props.sessionId || !snapshot) return;
  const cb = button | mods | (motion ? 32 : 0);
  // cellFromEvent 的选择端点允许 col===cols，上报坐标必须落回真实格子（1-based）
  const cx = Math.min(snapshot.cols, Math.max(1, col + 1));
  const cy = Math.min(snapshot.rows, Math.max(1, row + 1));
  let text: string;
  if (snapshot.mouse_mode & MOUSE_SGR) {
    text = `\x1b[<${cb};${cx};${cy}${pressed ? "M" : "m"}`;
  } else {
    // X10 用 button=3 表示释放；坐标按 +32 转成可打印字节并 clamp 到 32..255
    const code = pressed ? cb : 3 | mods;
    const byte = (v: number) => String.fromCharCode(Math.min(255, Math.max(32, v + 32)));
    text = `\x1b[M${byte(code)}${byte(cx)}${byte(cy)}`;
  }
  invoke("write_session", { sessionId: props.sessionId, text }).catch(() => {});
};

/** 取某行显示列 [c0,c1) 对应文本（按字符显示宽度推进，宽字符占 2 列；越界即截断） */
const rowSubText = (runs: RunSnapshot[], c0: number, c1: number): string => {
  let out = "";
  let col = 0;
  for (const run of runs) {
    for (const ch of run.text) {
      const w = isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
      if (col >= c1) return out;
      if (col >= c0) out += ch;
      col += w;
    }
  }
  return out;
};

// ===== 终端链接 Ctrl+悬停 / Ctrl+左键跳转 =====

/** 命中的链接片段（共享 scratch，调用方立即消费，不可跨查询保存引用） */
interface LinkHit {
  /** 命中物理行绝对行号（点击时据此重新收集折行链） */
  lineNo: number;
  /** 命中物理行内局部片段列 [c0,c1)（点击时用来定位完整链接） */
  c0: number;
  c1: number;
  kind: number;
  /** 所属折行链首行绝对行号与链行数（悬停时把整条链接的折行所有片段一起画下划线） */
  chainStartNo: number;
  chainRows: number;
  /** 完整链接在整条折行链上的全局显示列 [g0,g1) */
  g0: number;
  g1: number;
}
const linkHitScratch: LinkHit = {
  lineNo: 0,
  c0: 0,
  c1: 0,
  kind: 0,
  chainStartNo: 0,
  chainRows: 0,
  g0: 0,
  g1: 0,
};

/** 链接交互是否可生效：普通屏幕、非鼠标上报、非选区/滚动条拖拽、未断开且无 AI 覆盖层 */
const linkInteractionAllowed = (): boolean =>
  !!snapshot &&
  !snapshot.is_alt &&
  !!props.sessionId &&
  !props.disconnected &&
  !aiActive.value &&
  !mouseReporting() &&
  !selecting &&
  !draggingScrollbar &&
  mouseReportButton === null;

/**
 * 指针坐标 → 命中的链接片段（未命中返回 null）。
 * 命中测试复用行内容指纹缓存的链接表（不跑正则），列换算与 cellFromEvent 一致：
 * 扣除 gutter 与折叠缩进后落在 [c0,c1) 即命中。路径按语法识别并尝试用本机默认程序打开，
 * 不做 SSH 远端 / SFTP 解析；本机不存在时 local_open 返回失败，前端仅记控制台。
 */
const findLinkAtPoint = (clientX: number, clientY: number, rectArg?: DOMRect): LinkHit | null => {
  const snap = snapshot;
  const sid = props.sessionId;
  const rect = rectArg ?? canvasEl.value?.getBoundingClientRect();
  if (!snap || !sid || !rect) return null;
  const x = clientX - rect.left;
  const y = clientY - rect.top;
  if (x < 0 || y < 0 || x >= rect.width || y >= rect.height) return null;
  const row = Math.floor(y / cellH);
  if (row < 0 || row >= rows) return null;
  const col =
    Math.floor(x / cellW) -
    gutterChars(panel.showLineNumbers, panel.showTimestamps, lineNoWidth) -
    contentShiftCells();
  if (col < 0) return null;
  const line = lineAtScreenRow(row);
  if (!line) return null;
  let links: Int32Array;
  const chainTarget = collectWrapChain(line);
  let chainStartNo = line.line_no;
  let chainRows = 1;
  let wrappedChain = false;
  if (chainTarget < 0) {
    links = getTerminalLinks(sid, line.runs);
  } else {
    links = getWrappedTerminalLinks(sid, wrapChainBuf, chainTarget, snap.cols);
    chainStartNo = wrapChainBuf[0].line_no;
    chainRows = wrapChainBuf.length;
    wrappedChain = chainRows > 1;
  }
  for (let i = 0; i < links.length; i += 3) {
    const c0 = links[i];
    const c1 = links[i + 1];
    if (col < c0) break; // 片段按 c0 升序，后面的不会再覆盖当前列
    if (col < c1) {
      // 折行链上的链接整体识别：取完整链接的全局列跨度，悬停时同一链接所有折行片段一起下划线
      let g0 = c0;
      let g1 = c1;
      if (wrappedChain) {
        const span = getWrappedTerminalLinkSpan(sid, wrapChainBuf, chainTarget, c0, snap.cols);
        if (span.length >= 3) {
          g0 = span[0];
          g1 = span[1];
        } else {
          g0 = chainTarget * snap.cols + c0;
          g1 = chainTarget * snap.cols + c1;
        }
      }
      linkHitScratch.lineNo = line.line_no;
      linkHitScratch.c0 = c0;
      linkHitScratch.c1 = c1;
      linkHitScratch.kind = links[i + 2];
      linkHitScratch.chainStartNo = chainStartNo;
      linkHitScratch.chainRows = chainRows;
      linkHitScratch.g0 = g0;
      linkHitScratch.g1 = g1;
      return linkHitScratch;
    }
  }
  return null;
};

/** 更新悬停链接（传 null 清除）：整条链接的折行链坐标不变则跳过（在折行各片段间移动不重绘/抖动） */
const applyLinkHover = (hit: LinkHit | null): void => {
  const canvas = canvasEl.value;
  if (!hit) {
    clearHoverVisual();
    return;
  }
  if (
    hoverLinkStartNo === hit.chainStartNo &&
    hoverLinkRows === hit.chainRows &&
    hoverLinkG0 === hit.g0 &&
    hoverLinkG1 === hit.g1 &&
    hoverLinkKind === hit.kind
  ) {
    return;
  }
  hoverLinkStartNo = hit.chainStartNo;
  hoverLinkRows = hit.chainRows;
  hoverLinkG0 = hit.g0;
  hoverLinkG1 = hit.g1;
  hoverLinkKind = hit.kind;
  if (canvas && canvas.style.cursor !== "pointer") canvas.style.cursor = "pointer";
  dirty = true;
};

/** 清除悬停链接与手型光标（松开 Ctrl / 移出画布 / 失焦 / 滚动与尺寸变化 / 卸载时调用） */
const clearLinkHover = (): void => {
  applyLinkHover(null);
};

/** 记录指针坐标与是否落在画布内（由 window mousemove 维护，松开/按下 Ctrl 时据此重算悬停） */
const updateHoverPointer = (clientX: number, clientY: number, rect: DOMRect): void => {
  hoverPointerX = clientX;
  hoverPointerY = clientY;
  hoverPointerKnown = true;
  hoverPointerOnCanvas =
    clientX >= rect.left && clientX < rect.right && clientY >= rect.top && clientY < rect.bottom;
};

/** 按最近指针位置与 Ctrl 状态重算悬停（指针不动时按下/松开 Ctrl、快照刷新也即时生效） */
const syncLinkHoverAtPointer = (rect?: DOMRect): void => {
  if (!ctrlHeld || !hoverPointerKnown || !hoverPointerOnCanvas || !linkInteractionAllowed()) {
    applyLinkHover(null);
    return;
  }
  applyLinkHover(findLinkAtPoint(hoverPointerX, hoverPointerY, rect));
};

/** Ctrl+左键打开命中链接：URL 走系统默认浏览器，本机路径走既有 local_open（失败只记控制台） */
const openTerminalLink = (hit: LinkHit): void => {
  const sid = props.sessionId;
  const snap = snapshot;
  if (!sid || !snap) return;
  const line = getLineEntry(hit.lineNo);
  if (!line) return;
  // 折行链上的链接可能跨物理行：按整条逻辑行取完整目标，避免只打开续行上的半截路径 / URL
  let target = "";
  const chainTarget = collectWrapChain(line);
  if (chainTarget < 0) target = rowSubText(line.runs, hit.c0, hit.c1);
  else target = getWrappedTerminalLinkTarget(wrapChainBuf, chainTarget, hit.c0, snap.cols);
  if (!target) return;
  if (hit.kind === LINK_KIND_URL) {
    void openUrl(target).catch((err) => console.warn("打开 URL 失败:", target, err));
  } else {
    invoke("local_open", { path: target }).catch((err) =>
      console.warn("打开本地路径失败:", target, err),
    );
  }
};

/** Ctrl 按下：即便指针静止在链接上也要立刻显示下划线与手型 */
const onLinkModifierKeyDown = (e: KeyboardEvent): void => {
  if (e.key !== "Control") return;
  ctrlHeld = true;
  syncLinkHoverAtPointer();
};
/** Ctrl 松开（含另一枚 Ctrl 仍按住的情形由 e.ctrlKey 给出）：即时收起悬停反馈 */
const onLinkModifierKeyUp = (e: KeyboardEvent): void => {
  if (e.key !== "Control") return;
  ctrlHeld = e.ctrlKey;
  syncLinkHoverAtPointer();
};
const onLinkWindowBlur = (): void => {
  ctrlHeld = false;
  hoverPointerOnCanvas = false;
  clearLinkHover();
};
const onCanvasMouseLeave = (e: MouseEvent): void => {
  // 指针移入光标处的 1px IME 承载层时仍落于画布矩形内，不算移出（避免悬停下划线闪断）
  const canvas = canvasEl.value;
  if (canvas) {
    const rect = canvas.getBoundingClientRect();
    if (e.clientX >= rect.left && e.clientX < rect.right && e.clientY >= rect.top && e.clientY < rect.bottom) {
      return;
    }
  }
  hoverPointerOnCanvas = false;
  clearLinkHover();
};

/** 双击选词：以点击列为中心向两侧扩展至空白/行界 */
const selectWord = (row: number, col: number) => {
  if (!snapshot) return;
  const line = lineAtScreenRow(row);
  if (!line) return;
  const chars: { ch: string; w: number }[] = [];
  for (const run of line.runs) {
    for (const ch of run.text) chars.push({ ch, w: isWide(ch.codePointAt(0) ?? 0) ? 2 : 1 });
  }
  let ci = -1;
  let c = 0;
  for (let i = 0; i < chars.length; i++) {
    if (c <= col && col < c + chars[i].w) {
      ci = i;
      break;
    }
    c += chars[i].w;
  }
  if (ci < 0) return;
  let s = ci;
  while (s > 0 && chars[s - 1].ch !== " " && chars[s - 1].ch !== "\t") s--;
  let e = ci;
  while (e < chars.length - 1 && chars[e + 1].ch !== " " && chars[e + 1].ch !== "\t") e++;
  let startCol = 0;
  for (let i = 0; i < s; i++) startCol += chars[i].w;
  let endCol = startCol;
  for (let i = s; i <= e; i++) endCol += chars[i].w;
  // 用绝对内容行号 line_no 记录：持续输出把内容顶上滚时，高亮仍粘原内容行
  selection = { sr: line.line_no, sc: startCol, er: line.line_no, ec: endCol };
  dirty = true;
};

/** 选区归一化：流式按 (行,列) 字典序，列选择按行/列各自取最小最大（与拖拽方向无关） */
const normSelection = () => {
  if (!selection) return null;
  let r0 = selection.sr,
    c0 = selection.sc,
    r1 = selection.er,
    c1 = selection.ec;
  if (selection.column) {
    if (r0 > r1) [r0, r1] = [r1, r0];
    if (c0 > c1) [c0, c1] = [c1, c0];
    return { r0, c0, r1, c1, column: true };
  }
  if (r0 > r1 || (r0 === r1 && c0 > c1)) {
    const tr = r0,
      tc = c0;
    r0 = r1;
    c0 = c1;
    r1 = tr;
    c1 = tc;
  }
  return { r0, c0, r1, c1, column: false };
};

/** 列选择把落在双宽字符中间的光标列吸附到字符起点，避免高亮/复制切出半个汉字 */
const snapColumnToChar = (line: RowLine | null, col: number): number => {
  if (!line) return col;
  let c = 0;
  for (const run of line.runs) {
    for (const ch of run.text) {
      const w = isWide(ch.codePointAt(0) ?? 0) ? 2 : 1;
      if (c === col) return col;
      if (c < col && col < c + w) return c;
      c += w;
      if (c > col) return c;
    }
  }
  return col;
};

/**
 * 收集当前选区文本（列选择 / 自动折行 / 折叠态的切分规则都在这里，复制与右键搜索共用）。
 * 无选区或快照未就绪返回空串。
 */
const selectedText = (): string => {
  const n = normSelection();
  if (!n || !snapshot) return "";
  const snap = snapshot; // 固定引用，供 .find 回调闭包安全访问
  if (n.column) {
    // 列选择：按可见行顺序逐行取固定列区间，保留行内空格以维持列对齐；
    // 自动折行续行按独立行输出，折叠条与隐藏行不进入结果
    const texts: string[] = [];
    for (const line of visibleLinesForOps(snap)) {
      const ln = line.line_no;
      if (ln < n.r0 || ln > n.r1) continue;
      texts.push(rowSubText(line.runs, n.c0, n.c1));
    }
    return texts.join("\n");
  }
  const parts: string[] = [];
  const seps: string[] = [];
  let prevLineNo = -1;
  let prevWrapped = false;
  const sliceSel = (line: RowLine, ln: number, trimTrailing: boolean): string => {
    let cs: number, ce: number;
    if (n.r0 === n.r1) {
      cs = n.c0;
      ce = n.c1;
    } else if (ln === n.r0) {
      cs = n.c0;
      ce = snap.cols;
    } else if (ln === n.r1) {
      cs = 0;
      ce = n.c1;
    } else {
      cs = 0;
      ce = snap.cols;
    }
    // 去行尾空白（可在设置中关闭），贴近常见终端复制习惯
    const raw = rowSubText(line.runs, cs, ce);
    return trimTrailing && cfg.config.copyTrimTrailing ? raw.replace(/[ \t]+$/, "") : raw;
  };
  /** 追加一段选中文本：自动折行的续行直接拼回上一行（不插 \n，也不含 ↪ 标识），真实换行仍用 \n */
  const pushLine = (line: RowLine | null, ln: number): void => {
    const continuation = prevLineNo >= 0 && prevWrapped && ln === prevLineNo + 1;
    seps.push(prevLineNo < 0 ? "" : continuation ? "" : "\n");
    if (line) {
      // 折行首段后面还有续行时保留行内空格，避免拼接后词间空格丢失
      parts.push(sliceSel(line, ln, !line.wrapped));
      prevWrapped = line.wrapped;
    } else {
      parts.push("");
      prevWrapped = false;
    }
    prevLineNo = ln;
  };
  const layout = ensureFoldLayout();
  if (layout.folds.length > 0) {
    // 折叠态：仅按可见屏行顺序复制，隐藏行与折叠条不进入剪贴板
    for (let r = 0; r < rows; r++) {
      const line = lineAtScreenRow(r);
      if (!line) continue;
      if (line.line_no < n.r0 || line.line_no > n.r1) continue;
      pushLine(line, line.line_no);
    }
  } else {
    for (let ln = n.r0; ln <= n.r1; ln++) {
      // 按绝对内容行号定位当前可见行；视口外行（已滚出）补空
      pushLine(snap.lines.find((l) => l.line_no === ln) ?? null, ln);
    }
  }
  let text = "";
  for (let i = 0; i < parts.length; i++) text += seps[i] + parts[i];
  return text;
};

/** mouseup 时一次性拼接选区文本并写剪贴板（热路径外，仅释放时执行一次） */
const copySelection = () => {
  const text = selectedText();
  // 写剪贴板同样走 Rust 原生实现，避免 WebView 的网页 clipboard 权限策略
  if (text) invoke("write_clipboard_text", { text }).catch(() => {});
};

/**
 * 单行选区文本 → 整个缓冲区里所有同串的标记输入。
 * 选中一段文本后取色，等效于「把这串文本在缓冲区里的每一处一起高亮」（VSCode / tmux 的体验）；
 * 逐个出现位置换算成显示列（宽字符占 2 列），并附内容身份。少于 2 个字符不展开——
 * 单个字母/数字会把整屏刷满，反而看不出重点。
 */
const buildSameTextInputs = (text: string, snap: TermSnapshot): CharMarkInput[] => {
  const out: CharMarkInput[] = [];
  const width = charIndexToCol(text, text.length);
  for (const line of visibleLinesForOps(snap)) {
    const full = rowSubText(line.runs, 0, snap.cols);
    if (!full.includes(text)) continue;
    const fp = lineFingerprint(line);
    let idx = full.indexOf(text);
    while (idx >= 0) {
      const c0 = charIndexToCol(full, idx);
      out.push({ lineNo: line.line_no, fingerprint: fp, ts: line.timestamp, c0, c1: c0 + width });
      idx = full.indexOf(text, idx + text.length);
    }
  }
  return out;
};

/**
 * 滚动 / 新输出带出的同样字符自动补标。
 * 标记按「行号 + 内容身份」落库，视口里没出现过的行当时标不到；用户回看历史、或新输出把
 * 同样的行滚进来时，这里按已高亮过的文本在当前可见行里再找一遍，把还没底色的位置补上
 * （已标的位置由 isRangeCovered 挡掉，不重复上色）。alt-screen（top/vim 等）内容每帧重绘、
 * 行号不稳定，跳过。
 */
let lastWatchSig = "";
const syncWatchedMarks = (snap: TermSnapshot) => {
  const sid = props.sessionId;
  if (!sid || snap.is_alt) return;
  const texts = getMarkTexts(sid);
  if (!texts || texts.size === 0) return;
  // 可见窗口没变化时不必重扫（每次输出都整屏找一遍太浪费）；折叠态按虚拟视口可见行生成签名
  const layout = ensureFoldLayout();
  let sig: string;
  if (layout.folds.length > 0) {
    // 折叠态每帧（每次输出）都会调用到这里，直接按虚拟行索引扫描首末行生成签名，
    // 不分配可见行数组；只有签名变化（视口实际换行）才进入下面的整屏补标冷路径。
    let first = 0;
    let last = 0;
    let lastTs = 0;
    let count = 0;
    for (let r = 0; r < rows; r++) {
      const v = foldViewTop + r;
      if (v < 0 || v >= layout.totalVirtual) continue;
      if (foldAtVirtual(layout, v)) continue;
      const ln = lineNoAtVirtual(layout, v);
      if (!ln) continue;
      if (!first) first = ln;
      last = ln;
      count += 1;
    }
    const lastLine = last ? getLineEntry(last) : null;
    if (lastLine) lastTs = lastLine.timestamp;
    sig = `F:${foldViewTop}:${layout.totalVirtual}:${first}:${last}:${lastTs}:${count}`;
  } else {
    const last = snap.lines[snap.lines.length - 1];
    sig = `${snap.display_offset}:${snap.lines[0]?.line_no ?? 0}:${last?.line_no ?? 0}:${last?.timestamp ?? 0}`;
  }
  if (sig === lastWatchSig) return;
  lastWatchSig = sig;
  for (const [hex, set] of texts) {
    const inputs: CharMarkInput[] = [];
    for (const text of set) {
      for (const m of buildSameTextInputs(text, snap)) {
        if (!isRangeCovered(sid, m)) inputs.push(m);
      }
    }
    if (inputs.length) addCharMarks(sid, hex, inputs);
  }
};

/** 本次冻结选区里被展开高亮的文本（仅单行选区可能有）：取色时登记为追踪串，供滚动补标 */
let pendingMarkText = "";

/**
 * 从当前冻结的选区 + 快照生成高亮输入（右键打开时调用一次）。
 * 复制 copySelection 的跨行切分规则（单行 / 首行 c0→cols / 中间整行 / 末行 0→c1），
 * 存显示列范围（宽字符占 2 列），并为每行附内容身份。alt-screen 内容每帧重绘、指纹持续失配，
 * 直接返回 null 让色板置灰，避免用户点了没反应。只覆盖当前可见行；
 * 之后滚动 / 新输出带出的同样字符由 syncWatchedMarks 增量补标。
 * 单行选区额外展开全部同串（见 buildSameTextInputs），多行选区只标自身。
 */
const buildMarkInputs = (): CharMarkInput[] | null => {
  pendingMarkText = "";
  const n = normSelection();
  if (!n || !snapshot || snapshot.is_alt) return null;
  const snap = snapshot;
  const out: CharMarkInput[] = [];
  const lines = visibleLinesForOps(snap);
  for (const line of lines) {
    const ln = line.line_no;
    if (ln < n.r0 || ln > n.r1) continue;
    let c0: number, c1: number;
    if (n.column) {
      c0 = n.c0;
      c1 = n.c1;
    } else if (n.r0 === n.r1) {
      c0 = n.c0;
      c1 = n.c1;
    } else if (ln === n.r0) {
      c0 = n.c0;
      c1 = snap.cols;
    } else if (ln === n.r1) {
      c0 = 0;
      c1 = n.c1;
    } else {
      c0 = 0;
      c1 = snap.cols;
    }
    if (c1 <= c0) continue;
    out.push({
      lineNo: line.line_no,
      fingerprint: lineFingerprint(line),
      ts: line.timestamp,
      c0,
      c1,
    });
  }
  if (!out.length) return null;
  // 单行流式选区：连同缓冲区里所有同串一起标（去掉首尾空白；纯空白 / 单字符不展开）
  if (n.r0 === n.r1 && !n.column) {
    const line = lines.find((l) => l.line_no === n.r0);
    const sel = line ? rowSubText(line.runs, n.c0, n.c1).trim() : "";
    if (sel.length >= 2) {
      pendingMarkText = sel;
      const seen = new Set(out.map((m) => `${m.lineNo}:${m.c0}:${m.c1}`));
      for (const m of buildSameTextInputs(sel, snap)) {
        const key = `${m.lineNo}:${m.c0}:${m.c1}`;
        if (seen.has(key)) continue;
        seen.add(key);
        out.push(m);
      }
    }
  }
  return out;
};

/** 把输入文本按换行切分：完整行立即入库，最后一段留在缓冲区继续累积 */
const rememberTypedText = (text: string) => {
  // IME 上屏 / 粘贴都是用户真实输入：解除关闭态，让候选可以重新计算
  suggestDismissed = false;
  const parts = text.split(/\r\n|\n|\r/);
  for (let i = 0; i < parts.length - 1; i++) {
    lineBuf += parts[i];
    rememberHistoryLine();
  }
  lineBuf += parts[parts.length - 1];
  refreshSuggest();
};

/**
 * 从 Enter 提交的整条命令里识别目录切换，返回目标参数（空串 = cd 回起始目录）。
 * `&&` / `;` 在当前 shell 顺序执行，首个 cd 段即本行最终目录，可安全提取（DEF-09）；
 * 管道 / 重定向 / 反引号会改变 cd 的生效语义或作用域（子 shell / 文件），无法确定时放弃。
 * `shell` 用于区分 CMD 的 `cd /d X`（`/d` 是开关）与 Git Bash 的 `cd /d`
 * （`/d` 本身就是 D 盘根，剥掉会变成「cd 回家目录」）。
 */
const extractCdTarget = (cmd: string, shell: string): string | null => {
  const text = cmd.trim();
  if (!text || /[|<>]`]/.test(text)) return null;
  // 只取第一段：cd X && cmd / cd X ; cmd 的目录由首个 cd 决定；
  // echo x && cd Y 这类「cd 不在首段」的语义不靠猜，返回 null。
  const first = text.split(/\s*(?:&&|;)\s*/)[0]?.trim() ?? "";
  const m = /^(?:cd|chdir|pushd|set-location|sl)\b(.*)$/i.exec(first);
  if (!m) return null;
  let arg = m[1].trim();
  if (shell === "cmd" && /^\/d\b/i.test(arg)) arg = arg.replace(/^\/d\s*/i, ""); // CMD 的 cd /d
  return arg.replace(/^["'](.*)["']$/, "$1").trim();
};

// ===== 跨平台路径格式自动适配 =====
// Windows 上两套 shell 的路径写法互不兼容：Git Bash 用 `/c/abc`、WSL 用 `/mnt/c/abc`，
// CMD / PowerShell 用 `C:\abc`。应用在 Enter 提交时把「另一种平台」的绝对路径改写成当前
// shell 认得的写法，换算规则分别对齐 Git Bash 的 `cygpath -u|-d` 与 WSL 的 `wslpath -u|-w`
// （WSL 不认 cygpath：盘符挂在 `/mnt/<盘符>`，另有 `\\wsl$\<发行版>\...` 形式）。
// 改写用「逐字退格 + 新参数 + 回车」一次写入 PTY，与用户手按退格的字节完全一致，
// 不依赖 shell 集成，也不额外起子进程。

/** 运行平台是否为 Windows：盘符换算只在这里成立（Linux 上的 bash / pwsh 没有盘符概念） */
const IS_WINDOWS_HOST = /win/i.test(navigator.platform);

interface PathAdaptPlan {
  /** 写回 PTY 的字节：退格删掉原参数 + 空格 + 新参数 + 回车 */
  text: string;
  /** 改写后的目标路径（供目录跟踪 / 文件面板跟随） */
  target: string;
  /** 改写生效后终端行上最终显示的命令原文（供命令粗体按最终文本登记） */
  finalText: string;
}

/**
 * Windows 路径 → POSIX 写法；不适用返回 null。
 * Git Bash 走 `cygpath -u`（`C:\abc` → `/c/abc`），WSL 走 `wslpath -u`
 * （`C:\abc` → `/mnt/c/abc`，`\\wsl$\Ubuntu\home` → `/home`）。
 */
const winPathToPosix = (p: string, wsl: boolean): string | null => {
  // WSL 专属：\\wsl$\<发行版>\path、\\wsl.localhost\<发行版>\path 指向该发行版内部的 Linux 路径
  if (wsl) {
    const wslUnc = /^\\\\wsl(?:\.localhost)?\$?\\[^\\]+(.*)$/i.exec(p);
    if (wslUnc) {
      const segs = wslUnc[1].split(/\\+/).filter(Boolean);
      return segs.length ? `/${segs.join("/")}` : "/";
    }
    // 其余 UNC 共享无法映射进 /mnt，保持原样
    if (/^\\\\/.test(p)) return null;
  } else if (/^\\\\/.test(p)) {
    // Git Bash：\\server\share\a → //server/share/a（与 cygpath -u 一致）
    const segs = p.replace(/^\\\\+/, "").split(/\\+/).filter(Boolean);
    return segs.length >= 2 ? `//${segs.join("/")}` : null;
  }
  const m = /^([A-Za-z]):(.*)$/.exec(p);
  if (!m) return null;
  // 与 cygpath / wslpath 一样按字面消掉 `.` / `..`，不做真实文件系统解析
  const segs: string[] = [];
  for (const s of m[2].split(/[\\/]+/)) {
    if (!s || s === ".") continue;
    if (s === "..") segs.pop();
    else segs.push(s);
  }
  const head = wsl ? `/mnt/${m[1].toLowerCase()}` : `/${m[1].toLowerCase()}`;
  return segs.length ? `${head}/${segs.join("/")}` : head;
};

/**
 * POSIX 路径 → Windows 写法；不适用返回 null。
 * 盘符 / UNC 规则对齐 `cygpath -d`；`/mnt/<盘符>` 是 WSL 的盘符挂载点，
 * 必须先按 `wslpath -w` 还原（否则会被当成 `M:\nt\...` 这种错误路径）。
 */
const posixPathToWin = (p: string): string | null => {
  // WSL：/mnt/d/def → D:\def、/mnt/c → C:\
  const mnt = /^\/mnt\/([A-Za-z])(?:\/(.*))?$/.exec(p);
  if (mnt) {
    const segs = (mnt[2] ?? "").split("/").filter((s) => s && s !== ".");
    return `${mnt[1].toUpperCase()}:\\${segs.join("\\")}`;
  }
  // //server/share/a → \\server\share\a
  if (/^\/\/[^/]/.test(p)) {
    const segs = p.replace(/^\/+/, "").split("/").filter(Boolean);
    return segs.length >= 2 ? `\\\\${segs.join("\\")}` : null;
  }
  const m = /^\/([A-Za-z])(?:\/(.*))?$/.exec(p);
  if (!m) return null;
  const segs: string[] = [];
  for (const s of (m[2] ?? "").split("/")) {
    if (!s || s === ".") continue;
    if (s === "..") segs.pop();
    else segs.push(s);
  }
  return `${m[1].toUpperCase()}:\\${segs.join("\\")}`;
};

/**
 * 生成一次跨平台路径改写计划；null = 不需要 / 不适合改写（原命令按 shell 语义执行）。
 * 只处理单条 cd 类命令 + 另一种平台的绝对路径：相对路径、`~`、选项、复合命令、
 * SSH 会话（远端系统未知）一律不动，避免猜错时把用户命令改坏。
 */
const planPathAdapt = (cmdLine: string, shell: string): PathAdaptPlan | null => {
  if (!IS_WINDOWS_HOST) return null;
  const posixShell = shell === "gitbash" || shell === "wsl";
  if (!posixShell && shell !== "cmd" && shell !== "powershell") return null;
  if (/[;&|<>()`$]/.test(cmdLine)) return null;
  const m = /^\s*(cd|chdir|pushd|set-location|sl)\b(.*)$/i.exec(cmdLine);
  if (!m) return null;
  const verb = m[1].toLowerCase();
  const rawArg = m[2];
  // 参数以普通空格起头才是用户手敲的字符；Tab 在 shell 行编辑里是补全键，按字符退格会删错
  if (!rawArg.startsWith(" ")) return null;
  const arg = rawArg.trim().replace(/^["'](.*)["']$/, "$1").trim();
  if (!arg) return null;

  let adapted: string | null = null;
  /** CMD 换盘必须带 /d 开关（pushd 自带换盘语义，不能加） */
  let flag = "";
  if (posixShell) {
    // 只认带分隔符的盘符绝对路径（`C:\x` / `C:/x`）：裸 `C:` 在 bash 里只是相对目录名
    if (/^[A-Za-z]:[\\/]/.test(arg) || /^\\\\[^\\]/.test(arg)) {
      adapted = winPathToPosix(arg, shell === "wsl");
    }
  } else if (/^\/[A-Za-z](\/|$)/.test(arg) || /^\/\/[^/]/.test(arg)) {
    // CMD 的 `cd /d` 是开关而不是路径，单独一个 `/d` 不能改写
    if (!(shell === "cmd" && arg.toLowerCase() === "/d")) {
      adapted = posixPathToWin(arg);
      if (adapted && shell === "cmd" && (verb === "cd" || verb === "chdir")) flag = "/d ";
    }
  }
  if (!adapted) return null;
  // 改写后仍保持原参数是否带引号的语义：含空白就必须带引号
  const quoted = /\s/.test(adapted) ? `"${adapted}"` : adapted;
  const deleteCount = Array.from(rawArg).length;
  // 回显最终内容 = 原命令去掉旧参数 + 新参数（与 PTY 写入字节一致，不含退格）
  const prefix = cmdLine.slice(0, cmdLine.length - rawArg.length);
  return {
    text: "\x7f".repeat(deleteCount) + " " + flag + quoted + "\r",
    target: adapted,
    finalText: `${prefix} ${flag}${quoted}`,
  };
};

/** Enter 提交当前行：优先用终端画面还原的命令（纠正 shell 侧补全导致的残缺），否则回退按键缓冲。
 *  `cdTarget` 非空时按调用方给的（已换算的）目录登记，供跨平台路径改写后修正基准目录。 */
const commitHistoryLine = (cdTarget?: string) => {
  const actual = resolveSubmittedText(readInputSpan());
  if (actual) lineBuf = actual;
  rememberHistoryLine(cdTarget);
  resetInputTracking();
};

/** 提交当前命令行（空命令不入库，避免只按回车产生噪声记录） */
const rememberHistoryLine = (cdTarget?: string) => {
  const snap = snapshot;
  // TUI 期间按键与画面都不属于 shell 提示符：不记命令、不跟踪目录、不清空 lineBuf（DEF-09）
  if (snap?.is_alt) return;
  const cmd = lineBuf;
  lineBuf = "";
  hideSuggest();
  const trimmed = cmd.trim();
  if (!trimmed) return;
  // 嵌套 SSH：本会话后续 cd 属于内层主机，旧跟踪目录属于外层主机，不可沿用。
  // 重置后加号新建走「明确回退到源 tab 创建时目录」，不再把外层路径传给内层连接（DEF-09）。
  // 主机级记忆（hostCwd）同理失效，否则内层目录会污染外层主机的新会话起始目录（DEF-69）。
  if (/^\s*ssh\s+\S/i.test(trimmed) && props.sessionId) {
    clearSessionCwd(props.sessionId);
    clearHostCwd(props.hostId);
  }
  history.add(cmd, props.sessionId, currentShell.value);
  if (!props.sessionId) return;
  const target = cdTarget ?? extractCdTarget(cmd, currentShell.value);
  if (target === null) return;
  const sid = props.sessionId;
  // 目录跟踪与「文件面板跟随」开关解耦：固定需要在面板关闭 / 用户关掉跟随时也记住 cd。
  // 先补齐基准目录（SSH 取 sftp home、本地取 local_cwd / 进程 cwd），再把目标折算成绝对目录。
  // 跟随事件发「已校验存在的绝对目录」而不是用户敲的原始参数：面板可能已手动导航到别处，
  // 把相对目标交给面板按它自己的当前目录解析会算出错误路径，并把错值回写 sessionCwd（DEF-70）。
  void (async () => {
    await resolveCdBase();
    const base = await advanceCdBase(target);
    if (!base || !cfg.config.followTerminalCwd) return;
    // 文件面板跟随仍受开关控制：面板是 v-if 挂载的，关闭期间的目标先记进注册表
    setPendingCwdTarget(sid, base);
    window.dispatchEvent(
      new CustomEvent(SESSION_CWD_EVENT, { detail: { sessionId: sid, target: base } }),
    );
  })();
};

// ===== cd 模糊跳转（设置项 cdFuzzyMatch，默认关闭）=====
// 终端跑的是真实 shell，cd 由 shell 执行；应用层只在 Enter 提交时把「单段相对目录名」
// 改写成匹配到的真实目录名再发回车。改写用 Backspace(0x7f) + 名字 + \r，
// 与用户手按退格的字节完全一致，CMD / PowerShell / Bash 都无需各自的 shell 集成。

/** 模糊匹配的基准目录：只用于决定「列哪个目录的子目录」。
 *  写回 PTY 的始终是目录名（由 shell 在自己的当前目录解析），基准偶尔失准
 *  最坏是 cd 失败，不会误进入别的同名目录。 */
let cdBaseDir = "";
/** 会话起始目录：`cd` / `cd ~` 回到这里 */
let cdHomeDir = "";

/** 模糊解析等待上限（ms）：正常解析在 IPC 返回时立即发键，这里只兜底防止 IPC 挂起吞掉回车。
 *  SSH 需要列远端目录 + 一次往返，固定 300ms 会把正常解析误判为超时（表现为模糊跳转不生效），
 *  故 SSH 单独放宽；本地仍用短上限，避免回车被无谓拖延。 */
const FUZZY_CD_TIMEOUT_MS = 300;
const FUZZY_CD_TIMEOUT_SSH_MS = 800;
interface FuzzyCdParsed { query: string; rawArg: string; prefix: string; }
/** 模糊匹配结果：唯一最佳直接改写命令；并列最高分则先让用户选目录再执行 */
type FuzzyCdResult =
  | { kind: "rewrite"; text: string; target: string; finalText: string }
  | { kind: "choose"; parsed: FuzzyCdParsed; names: string[] };

const normCdPath = (p: string): string => p.replace(/\\/g, "/");
const joinCdPath = (base: string, name: string): string =>
  (base.endsWith("/") ? base : base + "/") + name;

// ---- cd 候选路径过滤的辅助函数 ----

/** 判断输入前缀是否以 cd 类命令开头（决定是否把参数当路径做目录补全） */
const isCdPrefix = (prefix: string): boolean =>
  /^(?:cd|chdir|pushd|set-location|sl)\b/i.test(prefix.trim());

/**
 * 从一条完整的 cd 类命令里提取路径参数（空串=cd 回 home；null=不是 cd 或复合命令）。
 * 规则与 extractCdTarget 基本一致，额外处理 `cd /d` 与引号包裹的写法。
 */
const extractCdPathArg = (cmd: string, shell: string): string | null => {
  const text = cmd.trim();
  if (!text || /[;&|<>]`/.test(text)) return null;
  const m = /^(?:cd|chdir|pushd|set-location|sl)\b(.*)$/i.exec(text);
  if (!m) return null;
  let arg = m[1].trim();
  if (shell === "cmd" && /^\/d\b/i.test(arg)) arg = arg.replace(/^\/d\s*/i, "");
  arg = arg.replace(/^["'](.*)["']$/, "$1").trim();
  return arg;
};

/** 判断路径字符串是否是绝对路径（本地 Win32 盘符 / 类 Unix 根 / SSH 远端） */
const isAbsPath = (p: string): boolean => {
  if (!p) return false;
  // Windows 盘符：C:\ 或 C:/
  if (/^[A-Za-z]:[\\/]/.test(p)) return true;
  // 类 Unix / SSH 远端：以 / 开头（但不是 Git Bash 的 /c/... 形式，那也是绝对）
  if (p.startsWith("/")) return true;
  return false;
};

/** 判定目录能否作为跟踪基准：SSH 查远端 stat，本地查本地 stat（都是轻量 metadata）。
 *  WSL 的 Linux 路径在 Win32 侧查不到（`/home/x` 不是 Windows 路径），校验必然失败，
 *  因此对 wsl 会话跳过校验维持原有推算口径；IPC 异常同样放行，不因一次查询失败丢跟踪。 */
const cdDirExists = async (path: string): Promise<boolean> => {
  if (!path) return false;
  try {
    if (props.ssh) {
      if (!props.sessionId) return true;
      return await invoke<boolean>("sftp_path_exists", { sessionId: props.sessionId, path });
    }
    if (IS_WIN && shellClass(props.shell ?? "") === "wsl") return true;
    return await invoke<boolean>("local_path_exists", { path });
  } catch {
    return true;
  }
};

/** cd 成功后触发远程补全后台预取新目录一级子项（本地目录无需预取） */
const prefetchRemoteCompletion = (dir: string) => {
  if (!props.ssh || !props.sessionId || !dir) return;
  invoke("completion_prefetch", {
    isRemote: true,
    sessionId: props.sessionId,
    hostId: props.hostId ?? "",
    path: dir,
  }).catch(() => {});
};

/** 把一次 cd 目标折算成新的基准目录（路径换算规则与 SftpPanel 一致）。
 *  折算结果同步写入 termRegistry：固定快照的目录来源于此，不依赖文件面板是否打开；
 *  非响应式 Map，不会触发 Vue 深层代理开销（TS 规约 §1.1）。
 *  目标目录必须真实存在才提交：shell 里 cd 失败时 cwd 并未改变，照字面推进会把不存在的
 *  路径写进 sessionCwd，文件面板与新建标签随后跳进不可访问目录（DEF-70）。另外
 *  resolveCdBase 读进程 cwd 的 IPC 可能晚于 shell 执行 cd，拿到「已切换后」的目录再套一次
 *  相对目标会拼出双份路径，存在性校验同样能挡住它。
 *  返回当前真实基准目录（新目录已提交、或目标不可访问时沿用原基准）；无法判定（基准未知、
 *  WSL 挂载点跳过、无需跟踪）返回 null。 */
const advanceCdBase = async (target: string | null): Promise<string | null> => {
  if (target === null) return null;
  let arg = target.trim();
  if (!arg || arg === "~" || arg === "-") {
    cdBaseDir = cdHomeDir;
    if (!cdBaseDir) return null;
    if (props.sessionId) setSessionCwd(props.sessionId, cdBaseDir, props.hostId);
    prefetchRemoteCompletion(cdBaseDir);
    return cdBaseDir;
  }
  if (arg.startsWith("~/")) arg = joinCdPath(cdHomeDir, arg.slice(2));
  // 盘符与 WSL 挂载点的换算是 Windows 专属规则：Linux / macOS 的 `/mnt/x`、`/c` 是真实目录，
  // 无条件套用会把它们改写成 `C:/x` 或直接丢弃（DEF-70）
  if (!props.ssh && IS_WIN) {
    // WSL 的 /mnt/x 无法映射为 Win32 路径，置空后下次重新取起始目录
    if (/^\/mnt\/[a-zA-Z](\/|$)/.test(arg)) {
      cdBaseDir = "";
      return null;
    }
    arg = arg.replace(
      /^\/([a-zA-Z])(\/.*)?$/,
      (_m, d: string, rest?: string) => `${d.toUpperCase()}:${rest ?? "/"}`,
    );
  }
  if (/^[a-zA-Z]:$/.test(arg)) arg += "/";
  const absolute = /^[A-Za-z]:[\\/]/.test(arg) || arg.startsWith("/");
  // 基准未知时不能凭空把相对路径拼成根目录（SSH 首次取 home 失败的情形）：
  // 保持基准为空，由下一次 resolveCdBase 重新补齐，避免把后续 cd 都算到错误目录
  if (!absolute && !cdBaseDir) return null;
  const combined = absolute ? normCdPath(arg) : joinCdPath(cdBaseDir, normCdPath(arg));
  const root = /^([A-Za-z]:\/|\/)/.exec(combined)?.[1] ?? "";
  const stack: string[] = [];
  for (const s of combined.slice(root.length).split("/")) {
    if (!s || s === ".") continue;
    if (s === "..") stack.pop();
    else stack.push(s);
  }
  const base = root + stack.join("/");
  if (!(await cdDirExists(base))) {
    // 目标不可访问：多半是 cd 失败（拼错 / 无权限），shell 的 cwd 没变；也可能是 resolveCdBase
    // 的进程 cwd 查询晚于 shell 执行本次 cd（基准已是切换后目录，再套一次相对目标就拼出双份路径）。
    // 两种情况下当前基准就是真实目录：沿用它，绝不把不存在的 `base` 写进跟踪记录（DEF-70）。
    if (!cdBaseDir) return null;
    if (props.sessionId) setSessionCwd(props.sessionId, cdBaseDir, props.hostId);
    return cdBaseDir;
  }
  cdBaseDir = base;
  if (props.sessionId) setSessionCwd(props.sessionId, cdBaseDir, props.hostId);
  prefetchRemoteCompletion(cdBaseDir);
  return cdBaseDir;
};

/** 首次需要模糊匹配时才取起始目录：设置默认关闭时零 IPC */
const ensureCdHome = async () => {
  if (cdHomeDir) return;
  const fallback = props.ssh
    ? await invoke<string>("sftp_cwd", { sessionId: props.sessionId }).catch(() => "")
    : await invoke<string>("local_cwd").catch(() => "");
  // SSH 远端只认 POSIX 绝对路径：tab 上带的 cwd 可能来自本地标签或主机配置（相对路径 /
  // Windows 盘符），拿它当基准会让 sftp_list 直接失败——模糊跳转与 cd 补全全部拿不到候选，
  // 表现为「cd R 永远按原命令执行」。这类值必须丢弃，退回会话起始 home。
  const fromTab = normCdPath(props.cwd || "");
  const usable = props.ssh ? fromTab.startsWith("/") : !!fromTab;
  cdHomeDir = usable ? fromTab : normCdPath(fallback);
  cdBaseDir = cdHomeDir;
};

/** 解析基准目录：优先取进程真实 cwd（Linux 读 /proc/<pid>/cwd、Windows 读 PEB），
 *  取不到再回退到文件面板跟随记录或按提交过的 cd 命令推算的目录。
 *  旧实现只对 CMD / PowerShell 查真实 cwd，bash 完全依赖按键推算：`cd ~`、`cd -`、
 *  或 tab 起始目录与推算基准不一致时，基准会偏离真实目录，模糊匹配就在错误目录里
 *  找（表现为 `cd R` 匹配不到 `RustWork`）。Linux 上进程 cwd 可靠，故对所有本地
 *  shell 生效；Windows 的 Git Bash / WSL 例外——PEB 返回的是 Windows 路径，与 bash
 *  看到的目录不一致，仍按 shell 类型限定。SSH 远端 shell 无法同步查询 cwd。 */
const resolveCdBase = async (): Promise<string> => {
  await ensureCdHome();
  const cls = shellClass(props.shell ?? "");
  const canReadLive =
    !!props.sessionId && !props.ssh && (!IS_WIN || cls === "cmd" || cls === "powershell");
  if (canReadLive) {
    const live = await invoke<string | null>("session_cwd", { sessionId: props.sessionId }).catch(() => null);
    if (live) {
      cdBaseDir = normCdPath(live);
      return cdBaseDir;
    }
  }
  const tracked = props.sessionId ? getSessionCwd(props.sessionId) : null;
  // SSH 远端同样只认 POSIX 绝对路径（见 ensureCdHome）：非绝对值的跟踪结果会污染基准
  if (tracked && (!props.ssh || tracked.startsWith("/"))) cdBaseDir = normCdPath(tracked);
  return cdBaseDir;
};

/** 抽出可参与模糊匹配的 cd 参数。
 *  复合命令 / 绝对路径 / 选项 / 含路径分隔符或 shell 元字符的参数一律不改写：
 *  这些命令要么不该被猜，要么写回时需要按 shell 分别转义，风险高于收益。 */
const parseFuzzyCdArg = (cmdLine: string): FuzzyCdParsed | null => {
  if (/[;&|<>()`$\t]/.test(cmdLine)) return null;
  const m = /^\s*(?:cd|chdir|set-location|sl)\b(.*)$/i.exec(cmdLine);
  if (!m) return null;
  const rawArg = m[1];
  // 参数必须以普通空格起头：Tab 在 shell 行编辑里是补全键而非字符，按字符数退格会删错
  if (!rawArg.startsWith(" ")) return null;
  const query = rawArg.trim().replace(/^["'](.*)["']$/, "$1").trim();
  if (!query || query.startsWith(".") || query.startsWith("-")) return null;
  // 单段目录名，且只含字母数字（含中文）/ _ / - / .，写回时无需任何 shell 转义
  if (!/^[\p{L}\p{N}_.-]+$/u.test(query)) return null;
  return { query, rawArg, prefix: cmdLine.slice(0, cmdLine.length - rawArg.length) };
};

/** 列当前目录的子目录 → 交给 Rust 做逐级模糊匹配 → 生成改写字节或候选列表 */
const planFuzzyCd = async (parsed: FuzzyCdParsed): Promise<FuzzyCdResult | null> => {
  const base = await resolveCdBase();
  ct(`FUZZY_CD base=${base || "-"} query=${parsed.query}`);
  if (!base) return null;
  // 复用 cd 路径补全的目录缓存：SSH 每次 sftp_list 都要新开通道 + 往返，首帧解析常常
  // 慢于等待上限；用户输入 `cd X` 时补全已把当前目录列进缓存，这里直接命中即可。
  // 本地同样受益：`cd_dir_names` 会按 shell 翻译 POSIX/UNC 路径（Git Bash / WSL），
  // 比直接 local_list 更贴合 shell 视角。
  const names = await fetchCdDirNames(base);
  ct(`FUZZY_CD names=${names.length}`);
  if (!names.length) return null;
  const hits = await invoke<string[]>("fuzzy_cd_candidates", { query: parsed.query, names });
  ct(`FUZZY_CD hits=${hits.length}`);
  if (!hits.length) return null;
  // 最高分并列：无凭据替用户决定进哪个目录，改为弹候选让其选（Esc 仍按原文执行）
  if (hits.length > 1) return { kind: "choose", parsed, names: hits };
  const hit = hits[0];
  // 逐字退格删掉原参数（0x7f 与 handle_input 的 Backspace 一致），再写回真实目录名并回车。
  // 一次 write_session 保证字节顺序；按 Unicode 码点数退格，中文目录名同样正确。
  const deleteCount = Array.from(parsed.rawArg).length;
  return {
    kind: "rewrite",
    text: "\x7f".repeat(deleteCount) + " " + hit + "\r",
    target: hit,
    finalText: `${parsed.prefix} ${hit}`,
  };
};

// ===== cd 并列候选：回车已按下但命令尚未发送，等用户选一个目录 =====

/** 收起候选：不发任何字节，也不改动 shell 输入行上仍在的原文 */
const closeCdChoice = () => {
  if (cdChoices.value.length) cdChoices.value = [];
  cdChoiceIndex.value = 0;
  cdChoiceCtx = null;
};

/** 展示并列候选：此刻终端上只有用户输入的原命令（未回车），先收起历史候选避免叠层 */
const showCdChoice = (parsed: FuzzyCdParsed, names: string[], originalTarget: string | null) => {
  hideSuggest();
  cdChoiceCtx = { parsed, originalTarget };
  // 上限与后端返回上限、Alt+1..9 直选键位一致
  cdChoices.value = names.slice(0, 9);
  cdChoiceIndex.value = 0;
  updateHintPos();
};

/**
 * 采用第 idx 个目录：一次写入「退格删原参数 + 空格 + 真实目录名 + 回车」，字节顺序天然正确。
 * 命令粗体段与历史都按最终执行的命令登记——用户敲的原参数从未真正提交过，
 * 若沿用回车瞬间的登记，历史里会留下一条实际没执行过的 `cd <片段>`。
 */
const acceptCdChoice = (idx: number) => {
  const name = cdChoices.value[idx];
  const ctx = cdChoiceCtx;
  closeCdChoice();
  if (!name || !ctx || !props.sessionId) return;
  lineBuf = `${ctx.parsed.prefix} ${name}`;
  markSubmittedCommand(lineBuf);
  // 直接按最终命令入库并传真实目录名：此刻画面还是用户敲的片段，
  // 用画面回读会把一条没执行过的 `cd <片段>` 记进历史
  rememberHistoryLine(name);
  resetInputTracking();
  suggestDismissed = false;
  const deleteCount = Array.from(ctx.parsed.rawArg).length;
  ct(`ENTER_FUZZY_CD_CHOICE target=${name}`);
  invoke("write_session", {
    sessionId: props.sessionId,
    text: "\x7f".repeat(deleteCount) + " " + name + "\r",
  }).catch(() => {});
};

/**
 * 放弃候选（Esc / Alt+H）：按用户原文提交，与「未命中模糊匹配」完全一致。
 * 收起浮层不等于吞掉这次回车——用户按回车的意图仍然成立。
 */
const cancelCdChoice = () => {
  const ctx = cdChoiceCtx;
  closeCdChoice();
  if (!props.sessionId) return;
  markSubmittedCommand();
  // 原命令的 cd 目标：失准时最多匹配不到，不会误进别的目录
  commitHistoryLine(ctx?.originalTarget ?? undefined);
  suggestDismissed = false;
  invoke("handle_input", {
    sessionId: props.sessionId,
    key: "Enter",
    ctrl: false,
    alt: false,
    shift: false,
  }).catch(() => {});
};

/** 把粘贴文本写入会话：换行统一为 \r（PTY 只有收到回车才会执行，\n 不会） */
const writePastedText = (text: string) => {
  if (!text) return;
  // AI 模式：粘贴进 AI 输入行（换行折成空格，保持单行提示符）
  if (aiActive.value) {
    ai.input += text.replace(/\r?\n/g, " ");
    return;
  }
  if (!props.sessionId) return;
  onActualInput();
  // 密码提示期间用户开始手输：此后 Enter 交还终端（避免覆盖手输内容）
  if (passwordCandidates.value.length) passwordTyped = true;
  const normalized = text.replace(/\r\n/g, "\n").replace(/\n/g, "\r");
  // 单行粘贴等同手输：记录输入起点，提交时才能把整条命令标成粗体；
  // 多行粘贴会连续执行多条命令、行号无法按单起点推算，放弃跟踪并清掉旧起点
  if (normalized.includes("\r")) resetInputTracking();
  else beginInput();
  rememberTypedText(normalized);
  invoke("write_session", { sessionId: props.sessionId, text: normalized }).catch(() => {});
};

/**
 * 按当前 shell 的引号规则包住路径：目录名含空格 / 中文时才能作为一个参数交出去。
 * - bash / zsh / WSL / SSH 远端：单引号包裹，内部 `'` 用 `'\''` 断开重开；
 * - PowerShell：单引号字符串内 `''` 表示一个单引号；
 * - CMD：不吃单引号，用双引号（Windows 文件名不允许 `"`），并把分隔符换成反斜杠，
 *   与面板「进入路径」/ 新标签打开的换算规则一致。
 */
const quotePath = (path: string): string => {
  const cls = currentShell.value;
  if (cls === "cmd") return `"${path.replace(/\//g, "\\")}"`;
  if (cls === "powershell") return `'${path.replace(/'/g, "''")}'`;
  return `'${path.replace(/'/g, "'\\''")}'`;
};

/**
 * 把路径插入到命令行光标处：只写文本、不发回车，由用户确认后再执行。
 * 多条路径用空格拼接（文件面板拖拽 / 多选都走这里）。
 */
const insertPaths = (paths: string[]) => {
  // SSH 断开态：会话已不存在，忽略文件面板插入与拖拽注入，避免推进输入跟踪/视口
  if (props.disconnected || !props.sessionId || !paths.length) return;
  // AI 模式：插入 AI 输入行，折叠换行保持单行提示符
  if (aiActive.value) {
    ai.input += paths.map(quotePath).join(" ");
    return;
  }
  const text = paths.map(quotePath).join(" ");
  onActualInput();
  // 密码提示期间用户开始手输：此后 Enter 交还终端（与粘贴同语义）
  if (passwordCandidates.value.length) passwordTyped = true;
  beginInput();
  rememberTypedText(text);
  invoke("write_session", { sessionId: props.sessionId, text }).catch(() => {});
};

/** 文件面板请求插入路径：只受理目标会话（面板跟随活动终端，一次只投递给一块画布） */
const onPathInsert = (e: Event) => {
  const detail = (e as CustomEvent<PathInsertDetail>).detail;
  if (!detail || detail.sessionId !== props.sessionId) return;
  insertPaths(detail.paths);
};

/**
 * 拖拽文件到终端：只受理本应用自己的私有 MIME（见 PATH_DRAG_MIME），
 * 普通文本 / 外部文件的拖放保持默认行为，不会被当成路径插入。
 */
const onPathDragOver = (e: DragEvent) => {
  if (!e.dataTransfer?.types.includes(PATH_DRAG_MIME)) return;
  // 只对路径拖拽 preventDefault：否则会连带阻止文本拖放的默认落点行为
  e.preventDefault();
  e.dataTransfer.dropEffect = "copy";
};

const onPathDrop = (e: DragEvent) => {
  const raw = e.dataTransfer?.getData(PATH_DRAG_MIME) ?? "";
  if (!raw) return;
  e.preventDefault();
  let paths: string[] = [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed)) paths = parsed.filter((p): p is string => typeof p === "string");
  } catch {
    return;
  }
  insertPaths(paths);
};

/** 粘贴：由 Rust 侧读取系统剪贴板（navigator.clipboard 会触发 WebView 的网页式权限弹窗） */
const pasteFromClipboard = async () => {
  try {
    const text = await invoke<string>("read_clipboard_text");
    writePastedText(text);
  } catch (err) {
    console.warn("读取剪贴板失败：", err);
  }
};

/** IME 承载层的原生 paste 事件（Ctrl+V 或系统粘贴菜单）：拦截默认插入，改写 PTY */
const onImePaste = (e: ClipboardEvent) => {
  e.preventDefault();
  writePastedText(e.clipboardData?.getData("text") ?? "");
};

/**
 * 清屏后清理按绝对行号登记的画布状态（shell `clear`/`cls`、后端清屏帧与 UI 清屏共用）。
 * 行号在清屏后归零/跳变，旧命令组若不撤销，其输出区间会按新光标位置一路画到提示符，
 * 表现为很长的竖线或竖线长度错位（DEF-22）；字符高亮与折叠缓存同样会贴到无关新行。
 */
const clearRegistrationsForClear = (sid: string): void => {
  lineBuf = "";
  resetInputTracking();
  hideSuggest();
  clearAllCharMarks(sid);
  clearCommandSpans(sid);
  resetFoldViewLocal();
  lastWatchSig = "";
  foldLayoutDirty = true;
  dirty = true;
};

/** 清屏：本地清可见区 + 回滚历史，再让 shell 重绘提示符。
 *
 * 为什么两段式：本地 clear_session 只喂 ESC[2J/ESC[3J/ESC[H 给本地 Term，不写 PTY，
 * shell 完全不知情、不会输出新提示符——表现为「屏幕空了但光标悬着、要敲回车才出提示符」。
 * 因此本地清完后必须给 PTY 发 Ctrl+L（readline/PSReadLine 的 clear-screen 绑定）：它重绘
 * 提示符与当前输入行、但**不执行**输入（比发 \r 安全），且 shell 自带的重绘让双方光标模型
 * 重新对齐。代价是 PSReadLine 可能在顶部多补一空行——相比「无提示符」这是可接受的取舍。
 *
 * 顺序关键：必须 await 本地清完成再发 Ctrl+L，否则 shell 的重绘先到会被随后的本地清抹掉。
 */
const clearScreen = async () => {
  if (!props.sessionId) return;
  const sid = props.sessionId;
  // 选区锚定的是清屏前的内容行号，清完屏这些行已不存在，高亮会悬在空屏上或错位；
  // 取消选择属于清屏语义的一部分，先本地擦除再动远端，用户点完立刻看到干净画面。
  if (selection) {
    selection = null;
    dirty = true;
  }
  clearRegistrationsForClear(sid);
  try {
    await invoke("clear_session", { sessionId: sid });
    await invoke("write_session", { sessionId: sid, text: "\u000c" });
  } catch {
    // 清屏失败静默：会话可能已断开，调用方无需感知
  }
};

// ===== 右键菜单（复制 / 粘贴 / 清屏） =====

const ctxMenu = ref<{ x: number; y: number } | null>(null);
const ctxMenuEl = ref<HTMLElement | null>(null);

/** 右键打开时一次性冻结的高亮输入。selection 是非响应式 let，模板读不到；且点击色块时
 * 快照可能已漂移，必须提前算好，否则高亮贴错行。 */
let pendingMarkInputs: CharMarkInput[] | null = null;
const ctxCanHighlight = ref(false);
/** 右键菜单「复制」是否可用：有有效选区即可用（alt-screen 下也能复制，故不复用 ctxCanHighlight） */
const ctxCanCopy = ref(false);
/** 右键菜单「粘贴」是否可用：系统剪贴板有非空内容才可用（右键打开时异步探测一次） */
const ctxCanPaste = ref(false);
const ctxMarkColors = ref<string[]>([]);
/** 右键菜单折叠项启用态：右键位置所属命令 + 全部折叠状态在打开时冻结 */
const ctxCanFoldCurrent = ref(false);
const ctxCanUnfoldCurrent = ref(false);
const ctxCanFoldAll = ref(false);
const ctxCanUnfoldAll = ref(false);
/** 右键位置所属命令的 startLine（点击菜单时按它执行折叠/展开） */
let ctxFoldStartLine: number | null = null;
/** 折叠组是否有可显示项：四项全不可用时整组隐藏（含其上方分隔线），
 * 避免一条命令都没输出完时菜单里堆着四个灰项占位。 */
const ctxHasFoldItems = computed(
  () =>
    ctxCanFoldCurrent.value ||
    ctxCanUnfoldCurrent.value ||
    ctxCanFoldAll.value ||
    ctxCanUnfoldAll.value,
);

/**
 * 外部搜索菜单项文案：取配置里的引擎名（预设用本地化名称、自定义用域名）。
 * 网址模板不可用（非 http(s) / 缺 {q}）时返回空串，整项不渲染——点了只会打开丢关键词的页面，
 * 不如不出现；无选区是否显示由 ctxCanCopy 另行控制。
 */
const webSearchLabel = computed(() => {
  const url = cfg.config.externalSearchUrl;
  if (!isValidSearchUrl(url)) return "";
  const name = engineName(url);
  return name
    ? t("term.ctxMenu.webSearch", { engine: name })
    : t("term.ctxMenu.webSearchGeneric");
});

/** 右键：阻止浏览器默认菜单，在鼠标处弹出终端菜单；无选区时「复制」置灰、剪贴板空时「粘贴」置灰。
 * 鼠标上报模式下右键已作为按钮 2 发给应用，这里只吞掉菜单；Shift+右键保留菜单作为逃逸口。 */
const onContextMenu = (e: MouseEvent) => {
  e.preventDefault();
  if (suppressContextMenu) {
    suppressContextMenu = false;
    return;
  }
  // 1003 等模式下右键已上报；Shift+右键保留本地菜单作为逃逸口
  if (mouseReporting() && !e.shiftKey) return;
  if (!props.sessionId) return;
  // 冻结高亮输入 + 已用色列表（冷路径，仅右键打开时算一次）
  pendingMarkInputs = buildMarkInputs();
  ctxCanHighlight.value = pendingMarkInputs !== null;
  // 「复制」可用性只看有无有效选区（selection 非响应式，右键打开时快照一次）；
  // 与高亮不同：alt-screen 下选区仍可复制，故不复用 ctxCanHighlight。
  ctxCanCopy.value = normSelection() !== null;
  // 「粘贴」可用性：异步读一次系统剪贴板，仅有非空内容时才开放。
  // 与粘贴动作同走 Rust 原生 command（绕开 WebView 网页剪贴板权限弹窗）；读取失败按「不可用」处理。
  void invoke<string>("read_clipboard_text")
    .then((text) => { ctxCanPaste.value = !!text.trim(); })
    .catch((err) => {
      ctxCanPaste.value = false;
      console.warn("探测剪贴板失败，禁用粘贴：", err);
    });
  ctxMarkColors.value = getMarkedColors(props.sessionId);
  // 命令折叠：按右键位置的屏上行归属命令（命令行 / 输出区 / 折叠条），无法归属则两项置灰
  {
    const sid = props.sessionId;
    const canvas = canvasEl.value;
    let hit: { group: CommandGroup; folded: boolean; canFold: boolean } | null = null;
    if (canvas && snapshot) {
      const rect = canvas.getBoundingClientRect();
      const totalRows = rows || snapshot.rows;
      const rawRow = Math.floor((e.clientY - rect.top) / cellH);
      if (rawRow >= 0 && rawRow < totalRows) {
        hit = commandGroupAtScreenRow(Math.min(totalRows - 1, rawRow));
      }
    }
    ctxFoldStartLine = hit ? hit.group.startLine : null;
    ctxCanFoldCurrent.value = !!hit && hit.canFold;
    ctxCanUnfoldCurrent.value = !!hit && hit.folded;
    const foldables = listFoldableGroups();
    ctxCanFoldAll.value = foldables.some((it) => !isGroupFolded(sid, it.group.startLine));
    ctxCanUnfoldAll.value = hasAnyFold(sid);
  }
  ctxMenu.value = { x: e.clientX, y: e.clientY };
  imeEl.value?.focus({ preventScroll: true });
  // 菜单加高后做边界收敛：量一次真实尺寸，clamp 到视口内，避免右下角右键菜单溢出被截断
  void nextTick(() => {
    const el = ctxMenuEl.value;
    if (!el || !ctxMenu.value) return;
    const r = el.getBoundingClientRect();
    const pad = 8;
    const x = Math.min(ctxMenu.value.x, window.innerWidth - r.width - pad);
    const y = Math.min(ctxMenu.value.y, window.innerHeight - r.height - pad);
    if (x !== ctxMenu.value.x || y !== ctxMenu.value.y) {
      ctxMenu.value = { x: Math.max(pad, x), y: Math.max(pad, y) };
    }
  });
};

/** 菜单外任意按下 / Esc / 窗口失焦都关闭菜单，避免悬浮残留；同时丢弃冻结的高亮输入 */
const closeCtxMenu = () => {
  ctxMenu.value = null;
  pendingMarkInputs = null;
  pendingMarkText = "";
  ctxFoldStartLine = null;
  ctxCanFoldCurrent.value = false;
  ctxCanUnfoldCurrent.value = false;
  ctxCanFoldAll.value = false;
  ctxCanUnfoldAll.value = false;
};
const onGlobalPointerDown = (e: PointerEvent) => {
  if (!ctxMenu.value) return;
  const el = ctxMenuEl.value;
  if (el && e.target instanceof Node && el.contains(e.target)) return;
  // 菜单外点击关闭后：若落点不是可聚焦控件，焦点会回落到 BODY，
  // 绑在 .term-ime 的 onKeydown 从此收不到按键（DEF-67）。
  // 延后一帧再归还，避免抢走点击目标自身获得的焦点（输入框/按钮/链接等）。
  const target = e.target instanceof Element ? e.target : null;
  const focusableTarget = target?.closest(
    'input, textarea, select, button, a[href], [contenteditable], [tabindex]:not([tabindex="-1"])'
  );
  closeCtxMenu();
  if (!focusableTarget) {
    setTimeout(() => {
      if (!document.activeElement || document.activeElement === document.body) {
        imeEl.value?.focus({ preventScroll: true });
      }
    }, 0);
  }
};
const onGlobalKeydown = (e: KeyboardEvent) => {
  // Ctrl/Cmd + +/-/0：全局缩放主屏幕显示（与 Ctrl+滚轮一致，无需终端聚焦）；
  // 放在捕获阶段，使焦点在侧栏 / 设置页 / 命令中心等非终端区域时也能缩放。
  if ((e.ctrlKey || e.metaKey) && (e.key === "+" || e.key === "=" || e.key === "-" || e.key === "0")) {
    e.preventDefault();
    e.stopPropagation();
    // Ctrl+0：恢复为设置项里的终端字号
    if (e.key === "0") applyZoom(cfg.config.terminalFontSize);
    else applyZoom(fontPx + (e.key === "-" ? -ZOOM_STEP : ZOOM_STEP));
    return;
  }
  if (e.key === "Escape" && ctxMenu.value) {
    // 菜单打开时消费 Esc，避免继续传到 IME 承载层被当作终端输入/清行缓冲；
    // 同时复位可能卡住的组字态，否则后续按键会被 onKeydown 的 composing 守卫全吞（DEF-64）
    if (composing) resetImeComposing("ctx_menu_esc");
    e.preventDefault();
    e.stopPropagation();
    closeCtxMenu();
  }
};
/** 搜索面板下发命中 / 清空高亮：termRegistry 非响应式，靠事件把本帧标记为脏 */
const onSearchHighlight = () => {
  dirty = true;
};
/** 字符高亮增删 / 清除：同样靠事件标脏（不区分会话，画布取标记时自行按 sessionId 过滤） */
const onCharMark = () => {
  dirty = true;
};
onMounted(() => {
  window.addEventListener("pointerdown", onGlobalPointerDown, true);
  window.addEventListener("keydown", onGlobalKeydown, true);
  window.addEventListener("blur", closeCtxMenu);
  window.addEventListener(SEARCH_HIGHLIGHT_EVENT, onSearchHighlight);
  window.addEventListener(SEARCH_LOCATE_EVENT, onSearchLocate);
  window.addEventListener(CHAR_MARK_EVENT, onCharMark);
  window.addEventListener(PATH_INSERT_EVENT, onPathInsert);
});
onUnmounted(() => {
  window.removeEventListener("pointerdown", onGlobalPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeydown, true);
  window.removeEventListener("blur", closeCtxMenu);
  window.removeEventListener(SEARCH_HIGHLIGHT_EVENT, onSearchHighlight);
  window.removeEventListener(SEARCH_LOCATE_EVENT, onSearchLocate);
  window.removeEventListener(CHAR_MARK_EVENT, onCharMark);
  window.removeEventListener(PATH_INSERT_EVENT, onPathInsert);
});

/** 菜单动作：复制选区 / 粘贴 / 清屏 */
const ctxCopy = () => {
  copySelection();
  closeCtxMenu();
};
const ctxPaste = () => {
  void pasteFromClipboard();
  closeCtxMenu();
  // 菜单项是 <button>：点击后焦点落在按钮上，菜单 v-if 移除后焦点回落到 BODY，
  // 后续回车事件目标是 BODY，绑在 IME 承载层的 onKeydown 收不到（表现为粘贴后回车卡住）。
  // 必须把焦点还给 IME 承载层，粘贴后的回车/继续输入才正常。
  // 同步 focus 一次立即抢回焦点；菜单 DOM 在 nextTick 移除后再补一次，防止移除带焦点元素导致回落。
  imeEl.value?.focus({ preventScroll: true });
  void nextTick(() => imeEl.value?.focus({ preventScroll: true }));
};
const ctxClear = () => {
  clearScreen();
  closeCtxMenu();
};
/**
 * 选区文本 → 搜索框关键词：去首尾空白，多行折成单空格。
 * 缓冲区搜索按行匹配，查询里带换行永远匹配不到，所以把选中多行压成一行短语。
 */
const toSearchQuery = (text: string): string => text.trim().replace(/\s*\n\s*/g, " ");

/** 右键菜单「搜索」：展开侧栏搜索面板并聚焦输入框（与命令中心 openSearch 一致）。
 *  有选区时把选中内容预填进搜索框；面板已打开且可见时只重新聚焦，
 *  避免 selectPanel 的 toggle 把它收起；焦点交给搜索框后不再抢回终端 IME 承载层。 */
const ctxSearch = () => {
  // 先取选区：菜单按钮的点击不应清选区，但读到菜单关闭之后再取容易受后续交互影响
  const selected = toSearchQuery(selectedText());
  closeCtxMenu();
  const target = panel.getPanel("search");
  const sideVisible =
    target?.dockSide === "left" ? panel.showLeftSidebar : panel.showRightSidebar;
  if (!target?.active || !sideVisible) panel.selectPanel("search");
  requestPanelFocus("search", selected || undefined);
};

/**
 * 右键菜单「用 xxx 搜索」：选区交给配置的搜索引擎，在系统浏览器里打开结果页。
 * 与 ctxSearch（应用内搜索面板）无关；多行压成一行、超长截断，否则结果页关键词会被换行
 * 或超长 URL 打断。配置不可用时菜单项本身就不会渲染，这里再判一次兜底。
 */
const ctxWebSearch = () => {
  // 与 ctxSearch 同理：先取选区再关菜单，避免菜单关闭过程影响快照
  const query = normalizeSearchQuery(selectedText());
  const url = cfg.config.externalSearchUrl;
  closeCtxMenu();
  if (!query || !isValidSearchUrl(url)) return;
  void openUrl(buildSearchUrl(url, query)).catch((err) =>
    console.warn("打开外部搜索失败:", err),
  );
};

/** 折叠菜单动作收尾：关闭菜单并把焦点还给 IME 承载层（避免按钮移除后焦点回落到 body） */
const finishFoldMenu = () => {
  closeCtxMenu();
  imeEl.value?.focus({ preventScroll: true });
  void nextTick(() => imeEl.value?.focus({ preventScroll: true }));
};
/** 折叠右键位置所属命令（无归属/无输出时置灰，点击也会再校验一次） */
const ctxFoldCurrent = () => {
  const sid = props.sessionId;
  const start = ctxFoldStartLine;
  if (sid && start !== null) applyFoldMutation(() => foldGroup(sid, start));
  finishFoldMenu();
};
/** 展开右键位置所属命令 */
const ctxUnfoldCurrent = () => {
  const sid = props.sessionId;
  const start = ctxFoldStartLine;
  if (sid && start !== null) applyFoldMutation(() => unfoldGroup(sid, start));
  finishFoldMenu();
};
/** 折叠当前所有可折叠命令（已有折叠的跳过） */
const ctxFoldAll = () => {
  const sid = props.sessionId;
  if (sid) {
    const starts = listFoldableGroups()
      .filter((it) => !isGroupFolded(sid, it.group.startLine))
      .map((it) => it.group.startLine);
    if (starts.length) applyFoldMutation(() => foldGroups(sid, starts));
  }
  finishFoldMenu();
};
/** 展开当前所有折叠命令 */
const ctxUnfoldAll = () => {
  const sid = props.sessionId;
  if (sid) applyFoldMutation(() => unfoldAllGroups(sid));
  finishFoldMenu();
};

/** 用冻结的选区输入 + 指定颜色打标；无有效输入（无选区/alt-screen）时不操作。
 *  同时把这串文本登记为追踪串：此后滚动冒出的同样字符自动跟着上色。 */
const ctxApplyMark = (hex: string) => {
  if (props.sessionId && pendingMarkInputs) {
    addCharMarks(props.sessionId, hex, pendingMarkInputs);
    if (pendingMarkText) addMarkText(props.sessionId, hex, pendingMarkText);
  }
  closeCtxMenu();
};
/** 按颜色清除某一类高亮；清除后刷新菜单里的已用色列表但保持菜单打开 */
const ctxClearMarkColor = (hex: string) => {
  if (props.sessionId) {
    clearCharMarkColor(props.sessionId, hex);
    ctxMarkColors.value = getMarkedColors(props.sessionId);
  }
};
/** 清除本会话全部高亮 */
const ctxClearAllMarks = () => {
  if (props.sessionId) {
    clearAllCharMarks(props.sessionId);
    ctxMarkColors.value = [];
  }
};
/**
 * 右键菜单三个开关的统一收尾：v-model 已写入配置（行号/时间经 panelStore 的 computed setter
 * 落到 config.yaml，组件 watch 自动重算 gutter 宽度并 fitCanvas；Shell 增强由 configStore 落盘），
 * 这里只关闭菜单并把焦点还给终端承载层——菜单 DOM 随 v-if 移除后焦点会回落到 body。
 */
const ctxFinishToggle = () => {
  closeCtxMenu();
  void nextTick(() => imeEl.value?.focus({ preventScroll: true }));
};
/** 诊断：用户发现光标错乱时点一下，留锚点并自动导出 */
const ctxMarkCursor = () => {
  void markCursorIssue()
    .then((path) => {
      if (path) console.info(`[cursor-trace] 已标记并导出到: ${path}`);
      else console.info("[cursor-trace] 已标记（后端日志实时写入，可直接找 cursor-trace.log）");
    })
    .catch((err) => console.error("[cursor-trace] 标记失败:", err));
  closeCtxMenu();
};
/** 诊断：把前后端合并日志导出成文件 */
const ctxDumpTrace = () => {
  void dumpCursorTrace()
    .then((path) => console.info(`[cursor-trace] 诊断日志已导出: ${path}`))
    .catch((err) => console.error("[cursor-trace] 导出失败:", err));
  closeCtxMenu();
};
/** 终端内轻提示：一次性操作（如导出会话文字）的结果，2.6s 自动消失，不打断输入 */
const actionTip = ref("");
let actionTipTimer: number | undefined;
const showActionTip = (m: string) => {
  actionTip.value = m;
  window.clearTimeout(actionTipTimer);
  actionTipTimer = window.setTimeout(() => (actionTip.value = ""), 2600);
};

/** 默认文件名：mytermbuddy-<会话名>-<YYYYMMDD-HHmmss>.txt；会话名里的路径非法字符替换成 - */
const exportTextFileName = (): string => {
  const pad = (n: number) => String(n).padStart(2, "0");
  const d = new Date();
  const stamp = `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}`;
  const raw = (props.sessionName || shellLabel(currentShell.value) || "session").trim();
  const safe = raw.replace(/[\\/:*?"<>|\s]+/g, "-").replace(/^-+|-+$/g, "");
  return `mytermbuddy-${safe || "session"}-${stamp}.txt`;
};

/**
 * 导出当前会话全部文字：系统保存对话框选位置 → 后端把完整缓冲区（历史 + 可见）
 * 写成 UTF-8 纯文本。不落行号、不带 ANSI，便于 grep / diff；后端用临时文件 + rename，
 * 失败不会留下半成品，也不破坏同名旧文件。
 */
const ctxExportText = async () => {
  closeCtxMenu();
  const sid = props.sessionId;
  if (!sid) return;
  try {
    const path = await saveFileDialog({
      defaultPath: exportTextFileName(),
      filters: [{ name: "Text", extensions: ["txt"] }],
    });
    // 用户取消：不建文件、不提示（取消不是失败）
    if (!path) return;
    const res = await invoke<{ path: string; lines: number; bytes: number }>("session_export_text", {
      sessionId: sid,
      path,
    });
    showActionTip(t("term.ctxMenu.exportTextSaved", { path: res.path, lines: res.lines }));
  } catch (e) {
    showActionTip(t("term.ctxMenu.exportTextFailed", { msg: String(e) }));
  }
};

/** 右键菜单切换 Shell 增强（ble.sh）：v-model 已更新配置，watch 自动防抖落盘；
 * 若当前会话是可挂载 ble.sh 的 bash（Windows 的 Git Bash、Linux / macOS 的 bash），
 * 立即向后端发 source 命令让其即时生效（无需重开终端） */
const ctxOnEnhance = () => {
  const sh = props.shell ?? "";
  if (cfg.config.shellEnhancement && props.sessionId && (sh === "gitbash" || sh === "bash")) {
    invoke("enable_shell_enhancement", { sessionId: props.sessionId }).catch((err) =>
      console.warn("启用 Shell 增强失败:", err),
    );
  }
  ctxFinishToggle();
};

// ===== 滚动交互（滚轮 + 滚动条拖拽） =====

const onWheel = (e: WheelEvent) => {
  if (!props.sessionId) return;
  // 滚轮滚动 / 缩放都会让指针下的行位移：先收起旧悬停，下一次 mousemove 按新位置重算
  clearLinkHover();
  // Ctrl+滚轮：缩放主屏幕显示（前端度量缩放，不发送后端、不触发浏览器整页缩放）
  if (e.ctrlKey) {
    e.preventDefault();
    e.stopPropagation();
    // 上滚放大、下滚缩小；按 deltaY 幅度换算步长，鼠标滚轮与触控板都顺手
    const step = Math.max(1, Math.round(Math.abs(e.deltaY) / 40));
    applyZoom(fontPx + (e.deltaY < 0 ? step : -step));
    return;
  }
  e.preventDefault();
  // 鼠标上报模式：滚轮按按钮 64/65 发给应用（nvim 自己滚 buffer），不再滚本地历史视口
  const canvas = canvasEl.value;
  if (!canvas) return;
  if (mouseReporting()) {
    e.stopPropagation();
    const cell = cellFromEvent(e, canvas.getBoundingClientRect());
    if (cell) {
      sendMouseReport(cell.col, cell.row, e.deltaY < 0 ? 64 : 65, true, false, mouseModifierBits(e));
    }
    return;
  }
  // 一格滚 3 行：deltaY<0（向上滚）回看历史 = 正 delta。
  // 无历史、或已回到底部时继续下滚都不产生有效滚动：短路不发 IPC（DEF-05），
  // 避免空会话/近底微滚也触发 fire-and-forget 请求，与回底命令竞态。
  const wheelLayout = ensureFoldLayout();
  if (wheelLayout.folds.length > 0) {
    // 折叠态：本地虚拟视口滚动，仍有可滚空间才累积（loop 帧内合并调用 scrollFoldView）
    const up = e.deltaY < 0;
    const canScroll = up ? foldViewTop > 0 : foldViewTop < wheelLayout.maxTop;
    if (wheelLayout.maxTop > 0 && canScroll) pendingScroll += up ? 3 : -3;
  } else if (snapshot && snapshot.history_rows > 0 && (e.deltaY < 0 || snapshot.display_offset > 0)) {
    pendingScroll += e.deltaY < 0 ? 3 : -3;
  }
  // 回看历史时提示符离开实时区，AI 提示符行无处可画，直接退出 AI 模式
  if (aiActive.value && e.deltaY < 0) ai.close();
  scrollbar.lastTouch = performance.now();
  dirty = true;
};

/** window 尺寸变化兜底：重算 canvas 位图与行列（覆盖 ResizeObserver 在最大化时漏触发的场景）。
 * 同时：若本终端为活动态、或仍持有 DOM 焦点（群发分块 active 恒 false，但用户可能正在其中键入），
 * 主动夺回焦点——Windows 上窗口最大化/还原会让 WebView 失焦，
 * 而 active 状态未变、focus watch 不触发，导致 keydown 不再捕获（表现为「无法输入」）。
 * 避让正在输入中的弹窗（输入框/文本域/可编辑区），避免抢走其光标。 */
const onWindowResize = () => {
  ct(`WINDOW_RESIZE ${window.innerWidth}x${window.innerHeight} dpr=${window.devicePixelRatio}`);
  if (bodyEl.value) fitCanvas(bodyEl.value.getBoundingClientRect());
  if (!props.active && document.activeElement !== imeEl.value) return;
  const ae = document.activeElement as HTMLElement | null;
  // 正在别处输入（弹窗输入框/可编辑区）时让出焦点；本终端的 IME 层不算「别处」
  const typing =
    (ae instanceof HTMLInputElement ||
      ae instanceof HTMLTextAreaElement ||
      !!ae?.isContentEditable) &&
    ae !== imeEl.value;
  if (!typing) imeEl.value?.focus({ preventScroll: true });
};

/** 把轨道点击/拖拽 y 换算成目标 offset 并跳转（点击处视为 thumb 中心） */
const scrollToTrackY = (clientY: number) => {
  const canvas = canvasEl.value;
  if (!canvas || !snapshot || !props.sessionId) return;
  const rect = canvas.getBoundingClientRect();
  const layout = ensureFoldLayout();
  if (layout.folds.length > 0) {
    // 折叠视图滚动条：本地虚拟 top 与 thumb 位置线性对应（0=顶，maxTop=实时底部），不发 IPC
    const thumb = foldScrollbarThumb(rect.height, layout);
    if (!thumb) return;
    const trackH = Math.max(1, rect.height - thumb.h);
    const ratio = Math.min(1, Math.max(0, (clientY - rect.top - thumb.h / 2) / trackH));
    const target = ratio >= 0.995 ? layout.maxTop : Math.round(layout.maxTop * ratio);
    foldViewTop = Math.max(0, Math.min(layout.maxTop, target));
    foldPinnedBottom = foldViewTop >= layout.maxTop;
    if (!foldPinnedBottom) {
      if (suggestions.value.length || ghostItem.value) hideSuggest();
      if (aiActive.value) ai.close();
    }
    scrollbar.lastTouch = performance.now();
    dirty = true;
    return;
  }
  const thumb = scrollbarThumb(rect.height, snapshot.history_rows, snapshot.display_offset, snapshot.rows);
  if (!thumb) return;
  // 极矮窗口下 viewH - thumb.h 可能为负：clamp 到最小正轨道，避免 ratio 失真的拖拽手感（DEF-05）
  const trackH = Math.max(1, rect.height - thumb.h);
  const ratio = Math.min(1, Math.max(0, (clientY - rect.top - thumb.h / 2) / trackH));
  // 比例 0=滚到顶（offset=history），1=实时底部（offset=0）。
  // 近底吸附：ratio≥0.995（距底几像素）直接回实时底部，避免微偏残留 offset 放大 DEF-01（DEF-05）
  const target = ratio >= 0.995 ? 0 : Math.round(snapshot.history_rows * (1 - ratio));
  invoke("term_scroll_to", { sessionId: props.sessionId, offset: target }).catch((err) =>
    console.warn(`term_scroll_to failed for ${props.sessionId}:`, err),
  );
  scrollbar.lastTouch = performance.now();
  dirty = true;
};

const onMouseDown = (e: MouseEvent) => {
  if (!props.sessionId) return;
  // AI 模式：点击终端只做常规点击（聚焦 IME / 选择文本 / 鼠标上报），
  // 不退出 AI 模式——退出只走 Esc、AI 快捷键或 Ctrl+C，避免点一下画布就把输入行弄丢。
  suppressContextMenu = false;
  const canvas = canvasEl.value;
  if (!canvas || !snapshot) return;
  const rect = canvas.getBoundingClientRect();
  // 鼠标上报模式：点击/右键交给应用（nvim 等），跳过本地文本选择与滚动条命中带。
  // 命中带必须放在此分支之后：nvim 默认 tabline 的关闭「X」在屏幕右上角，
  // 若先被右缘 12px 滚动条带截获，左键就永远到不了应用。
  if (mouseReporting()) {
    // Shift+右键作为逃逸口：仍弹自绘菜单，方便复制/粘贴
    if (e.button === 2 && e.shiftKey) return;
    e.preventDefault();
    imeEl.value?.focus({ preventScroll: true });
    const cell = cellFromEvent(e, rect);
    if (cell) {
      mouseReportButton = e.button;
      mouseReportMods = mouseModifierBits(e);
      lastMouseCell = { col: cell.col, row: cell.row };
      sendMouseReport(cell.col, cell.row, e.button, true, false, mouseReportMods);
      if (e.button === 2) suppressContextMenu = true;
    }
    return;
  }

  // 命中右缘滚动条区（12px 命中带）有可滚内容即进入拖拽（折叠态按虚拟视口总行数判断）
  if (hasScrollableContent() && e.clientX - rect.left > rect.width - 12) {
    e.preventDefault();
    imeEl.value?.focus({ preventScroll: true });
    draggingScrollbar = true;
    scrollToTrackY(e.clientY);
    return;
  }

  // 仅左键参与选择/展开；右键用于上下文菜单，若也走选择逻辑会把点击处重置成零宽选区
  if (e.button !== 0) return;
  // preventDefault 会连带取消浏览器「点击聚焦」默认行为：终端必须点一下就能打字，
  // 否则从侧栏/搜索框/别的 pane 点回终端后 IME 承载层没有 DOM 焦点，keydown 不再派发
  // （表现为「无法输入」，且 Shift+PgUp/PgDn 翻页滚动一并失效）。这里显式补回聚焦。
  imeEl.value?.focus({ preventScroll: true });
  // Ctrl+左键命中链接：直接打开（URL 走系统浏览器、本机路径走 local_open），不进入选区拖拽。
  // 放在鼠标上报 / 滚动条拖拽分支之后：TUI 与拖滚动条优先，不被链接跳转劫持。
  if (e.ctrlKey && !e.altKey && !e.metaKey && linkInteractionAllowed()) {
    const hit = findLinkAtPoint(e.clientX, e.clientY, rect);
    if (hit) {
      e.preventDefault();
      openTerminalLink(hit);
      return;
    }
  }
  // 文本选择：三击选整行 / 双击选词 / 单击拖拽选区域
  const cell = cellFromEvent(e, rect);
  if (!cell) return;
  // 点击折叠条：展开对应命令，折叠条行不参与文本选择
  if (props.sessionId) {
    const bar = foldBarAtScreenRow(cell.row);
    if (bar) {
      e.preventDefault();
      applyFoldMutation(() => unfoldGroup(props.sessionId!, bar.groupStart));
      scrollbar.lastTouch = performance.now();
      return;
    }
    // 点击命令行首行的「－/＋」折叠按钮：切换该命令的折叠状态，按钮区不参与文本选择
    const toggleStart = foldToggleAt(cell.row, e.clientX - rect.left);
    if (toggleStart !== null) {
      const sid = props.sessionId;
      if (isGroupFolded(sid, toggleStart)) {
        e.preventDefault();
        applyFoldMutation(() => unfoldGroup(sid, toggleStart));
        scrollbar.lastTouch = performance.now();
        return;
      }
      const groups = getCommandGroups(sid);
      const snap = snapshot;
      const index = groups ? groups.findIndex((g) => g.startLine === toggleStart) : -1;
      const range =
        groups && snap && index >= 0
          ? outputRangeOfGroup(groups[index], groups, index, cursorLineNoOf(snap))
          : null;
      if (range) {
        e.preventDefault();
        applyFoldMutation(() => foldGroup(sid, toggleStart));
        scrollbar.lastTouch = performance.now();
        return;
      }
    }
  }
  e.preventDefault();
  // 屏上行 → 该行的绝对内容行号；选中区按 line_no 记录，输出滚动时才能粘住原内容
  const ln = lineNoAtScreenRow(cell.row);
  if (!ln) return;
  // Alt+左键拖拽 = 列（矩形块）选择：与 Windows Terminal 一致，双击/三击语义仍优先
  const columnMode = e.altKey && !e.ctrlKey && !e.metaKey;
  if (e.detail >= 3) {
    selection = { sr: ln, sc: 0, er: ln, ec: snapshot.cols };
  } else if (e.detail === 2) {
    selectWord(cell.row, cell.col);
  } else {
    selecting = true;
    // 按下即同步拖拽坐标：避免首次 mousemove 前 rAF 自动滚屏用上一轮的旧值误判指针出界
    dragClientY = e.clientY;
    const col = columnMode ? snapColumnToChar(lineAtScreenRow(cell.row), cell.col) : cell.col;
    selection = { sr: ln, sc: col, er: ln, ec: col, column: columnMode };
  }
  dirty = true;
};
const onMouseMove = (e: MouseEvent) => {
  // 链接悬停跟踪：window 级监听在拖拽出画布时仍触发，用画布矩形判定指针是否仍在内部；
  // 指针不动时按下/松开 Ctrl 由键盘监听以缓存的坐标重算；鼠标事件自带的 ctrlKey 顺便校正状态
  ctrlHeld = e.ctrlKey;
  const hoverCanvas = canvasEl.value;
  if (hoverCanvas) {
    const hoverRect = hoverCanvas.getBoundingClientRect();
    updateHoverPointer(e.clientX, e.clientY, hoverRect);
    if (ctrlHeld) syncLinkHoverAtPointer(hoverRect);
    else clearLinkHover();
  } else {
    hoverPointerKnown = false;
    hoverPointerOnCanvas = false;
    clearLinkHover();
  }
  // 按住拖出画布也能跟随（监听在 window 上）
  if (draggingScrollbar) {
    scrollToTrackY(e.clientY);
    return;
  }
  // 鼠标上报：1002（按住拖拽）/1003（任意移动）才发运动报告；按 cell 去重防 IPC 洪泛
  if (mouseReportButton !== null && snapshot && canvasEl.value && mouseReporting()) {
    if (snapshot.mouse_mode & (MOUSE_DRAG | MOUSE_MOTION)) {
      const cell = cellFromEvent(e, canvasEl.value.getBoundingClientRect());
      if (
        cell &&
        (!lastMouseCell || cell.col !== lastMouseCell.col || cell.row !== lastMouseCell.row)
      ) {
        lastMouseCell = { col: cell.col, row: cell.row };
        sendMouseReport(cell.col, cell.row, mouseReportButton, true, true, mouseReportMods);
      }
      return;
    }
  }
  // 1003 任意移动：未按键也上报，Cb=35 表示无按键；窗口级监听只对本画布内的移动生效
  if (
    mouseReportButton === null &&
    snapshot &&
    canvasEl.value &&
    mouseReporting() &&
    !!(snapshot.mouse_mode & MOUSE_MOTION)
  ) {
    const rect = canvasEl.value.getBoundingClientRect();
    const inside =
      e.clientX >= rect.left &&
      e.clientX < rect.right &&
      e.clientY >= rect.top &&
      e.clientY < rect.bottom;
    if (inside) {
      const cell = cellFromEvent(e, rect);
      if (
        cell &&
        (!lastMouseCell || cell.col !== lastMouseCell.col || cell.row !== lastMouseCell.row)
      ) {
        lastMouseCell = { col: cell.col, row: cell.row };
        sendMouseReport(cell.col, cell.row, 35, true, true, mouseModifierBits(e));
      }
    } else {
      lastMouseCell = null;
    }
    return;
  }
  if (selecting) {
    dragClientY = e.clientY; // 记录位置，供 loop 判断出界自动滚屏
    if (snapshot && canvasEl.value) {
      const cell = cellFromEvent(e, canvasEl.value.getBoundingClientRect());
      if (cell && selection) {
        // 焦点同样按绝对内容行号记录（屏上行 → line_no），输出滚动/折叠映射时选区不会贴错行
        const ln = lineNoAtScreenRow(cell.row);
        if (ln) {
          selection.er = ln;
          selection.ec = selection.column
            ? snapColumnToChar(lineAtScreenRow(cell.row), cell.col)
            : cell.col;
          dirty = true; // 仅标脏，重绘由 rAF 合并（每帧至多一次）
        }
      }
    }
  }
};
const onMouseUp = (e: MouseEvent) => {
  if (mouseReportButton !== null) {
    // 释放必须发出，否则应用会一直认为按钮按着
    if (mouseReporting() && canvasEl.value) {
      const cell = cellFromEvent(e, canvasEl.value.getBoundingClientRect()) ?? lastMouseCell;
      if (cell) sendMouseReport(cell.col, cell.row, mouseReportButton, false, false, mouseReportMods);
    }
    mouseReportButton = null;
    mouseReportMods = 0;
    lastMouseCell = null;
    return;
  }
  if (draggingScrollbar) {
    draggingScrollbar = false;
    // loop 里的 alpha 插值会自动从 1.0 平滑回落，不需要额外标 dirty
    return;
  }
  if (selecting) {
    selecting = false;
    // 零宽选区（纯点击）= 取消选择
    if (selection && selection.sr === selection.er && selection.sc === selection.ec) {
      selection = null;
    } else if (cfg.config.copyOnSelect) {
      // 经典终端「选择即复制」：开关开启时释放鼠标即复制选区；
      // 关闭时保留选区高亮但不自动写剪贴板，手动复制（右键菜单/快捷键）不受影响
      copySelection();
    }
    dirty = true;
  } else if (e.detail >= 2 && selection && cfg.config.copyOnSelect) {
    // 双击/三击已形成选区，不经过 selecting 拖拽态，选择即复制同样生效
    copySelection();
  }
};

// ===== 生命周期 =====

onMounted(async () => {
  mountedAt = performance.now();
  setTraceSession(props.sessionId);
  ct(`MOUNT createReq=${createRequested} rows=${rows} cols=${cols} hasSnap=${!!snapshot}`);
  ct(`VIEW window=${window.innerWidth}x${window.innerHeight} dpr=${window.devicePixelRatio}`);
  // 命令历史按需加载：首个终端出现时才读库，与 PTY/字体初始化并行。
  // 加载完成后重算一次候选，避免「用户先输入、历史后到」时补全弹窗一直不出现。
  void history.ensureLoaded().then(() => {
    if (!disposed) refreshSuggest();
  });

  const canvas = canvasEl.value;
  if (!canvas) return;
  ctx = canvas.getContext("2d");
  if (!ctx) return;

  // 字体度量：以 'W' 为基准 cell，行高 1.25 倍（随缩放重算）
  updateMetrics();
  // 按当前主题初始化全部 Canvas 派生色（含混合底色），不等首次主题切换
  applyTermPalette();

  // 打包字体用 font-display: swap：必须**先等字体就绪再量行列、创建会话**。
  // 否则会先用 fallback 字宽度量出偏大的 cols 去 spawn PTY，字体就绪后再补一次 resize，
  // 启动期凭空多出一次 SIGWINCH：Git Bash 会在输出中途重排/重画，表现为「刚打开 tab
  // 输入 dir 时偶发丢一行、空行缺失」。留 3s 上限兜底（冷启动时杀毒软件扫描字体文件
  // 可能拖到 1s 以上），避免字体异常时永远不建会话。
  await Promise.race([
    document.fonts.load(FONT, "W").catch(() => {}),
    new Promise<void>((resolve) => setTimeout(resolve, 3000)),
  ]);
  if (disposed || !ctx) return;
  // 行号宽度必须在首次 fitCanvas / 创建会话前定好：会话内再次改宽会缩 cols 并触发
  // resize_session，ConPTY reflow + readline 重画会在输出中途留下空白行/重复提示符。
  lineNoWidth = computeLineNoWidth();
  updateMetrics();

  // 字体度量兜底：若上面是「超时先返回、字体随后才就绪」，这里再校正一次；
  // 正常路径此时字体已就绪，尺寸不会变化，不会触发 resize。
  void document.fonts
    .load(FONT, "W")
    .then(() => {
      if (disposed || !ctx) return;
      updateMetrics();
      const c = canvasEl.value;
      if (c) {
        const prevCols = cols;
        const prevRows = rows;
        fitCanvas(c.getBoundingClientRect(), false);
        // 真字体就绪后 cellW 会变（fallback 字宽 8px → 打包字体 9px），前端 cols/rows
        // 随之改变，但上面的 fitCanvas(sendResize=false) 只更新画布、不下发后端。
        // 若不在此主动对齐，首份快照到达时会命中 mismatch 补发（session-output / draw
        // 两处无 mountedAt 抑制窗），在 shell 输出期间才发 resize_session → 后端 reflow
        // 重排已显示内容，表现为「群发执行命令后整屏刷新、空行位置漂移」。
        // 仅超时兜底路径会走到这里的 scheduleResize；正常路径字体已提前加载，尺寸不变。
        if (createRequested && !disposed && (cols !== prevCols || rows !== prevRows)) {
          ct(`FONT_RESIZE cols=${cols} rows=${rows} prev=${prevCols}x${prevRows}`);
          scheduleResize();
        }
      }
      dirty = true;
    })
    .catch(() => {
      // 字体加载失败时沿用当前度量（系统 fallback 等宽字体仍可用）
    });

  // 初始 fit + 观察容器尺寸变化（含 pane 分割拖拽 / 窗口缩放）
  // 首帧不发 resize：设置页关闭、布局未稳时测到的尺寸可能异常，会话尺寸本就一致，
  // 先只建立 canvas 尺寸与行列；稳定后的 ResizeObserver 回调会用真实尺寸兜底。
  if (bodyEl.value) fitCanvas(bodyEl.value.getBoundingClientRect(), false);
  // 重挂载时 ResizeObserver 首个回调往往拿到瞬态尺寸（与上一实例/布局未稳有 ±1 列行偏差），
  // 直接发 resize 会给 gitbash 发 SIGWINCH，使其重排光标错位（见 src/session/local.rs 注释）。
  // 跳过首回调的 resize，只建立 canvas；真实尺寸变化由后续回调（用户拖拽/缩放）正常处理。
  let roFirst = true;
  resizeObserver = new ResizeObserver((entries) => {
    const rect = entries[0]?.contentRect;
    if (!rect) return;
    ct(`RO_CALLBACK w=${rect.width.toFixed(1)} h=${rect.height.toFixed(1)} first=${roFirst}`);
    fitCanvas(rect, !roFirst); // 首回调 sendResize=false，避免重挂载瞬态尺寸触发 gitbash 错位
    roFirst = false;
  });
  if (bodyEl.value) resizeObserver.observe(bodyEl.value);
  // 隐藏 tab（v-show=false，如启动恢复出的非激活 tab）canvas 尺寸为 0，fitCanvas 跳过 →
  // createRequested 仍为 false → 后端没有会话、主机停在 disconnected，侧栏连接树不显示该主机。
  // 这里用默认行列先把会话建起来（后端 register_session 推 session-list，侧栏立即显示）。
  // 注意：只把占位尺寸传给 create，**不改本地 cols/rows**；tab 真正可见后由 ResizeObserver
  // 拿到真实尺寸再显式 resize_session 校准。若本地也写成 80x24，切到该 tab 时会被当成
  // 真实几何变化，对本来尺寸就正确的 PTY 多发一次 resize（SIGWINCH → Git Bash 光标漂移）。
  if (!createRequested && props.sessionId) {
    requestCreate({ cols: 80, rows: 24 });
  }
  // 兜底：Tauri 窗口最大化/还原时子元素 ResizeObserver 可能不触发或拿到动画中间尺寸，
  // 监听 window resize 主动重算 canvas 位图与行列，保证底部正确渲染。
  window.addEventListener("resize", onWindowResize);

  // 订阅后端输出事件（过滤本会话 id；卸载时反注册）。
  // try/catch 必须包住 listen：一旦 reject 会中断后续 rAF 启动（黑屏且无任何提示）
  try {
    unlisten = await listen<TermSnapshot>("session-output", (e) => {
      if (e.payload.session_id !== props.sessionId) return;
      const prevSnap = snapshot;
      snapshot = e.payload;
      // 后端识别到清屏帧（含 UI 清屏）：行号重置，先撤销按旧行号登记的竖线/折叠/高亮
      if (e.payload.clear_seq !== lastClearSeq) {
        lastClearSeq = e.payload.clear_seq;
        if (props.sessionId) clearRegistrationsForClear(props.sessionId);
      }
      // 折叠失效条件（alt / resize / 清屏 / 历史行号复用）与布局标脏
      handleSnapshotFoldTransitions(prevSnap, e.payload);
      // 后端已追平当前几何：解除「等待中的 resize」标记，后续尺寸变化才会再下发
      if (e.payload.cols === cols && e.payload.rows === rows) pendingResize = null;
      // 诊断：只在光标/视口/行数变化时记录，避免每 16ms 刷屏
      if (
        !prevSnap ||
        prevSnap.cursor_y !== e.payload.cursor_y ||
        prevSnap.cursor_x !== e.payload.cursor_x ||
        prevSnap.display_offset !== e.payload.display_offset ||
        prevSnap.rows !== e.payload.rows ||
        prevSnap.history_rows !== e.payload.history_rows
      ) {
        ct(
          `SNAP cy=${e.payload.cursor_y} cx=${e.payload.cursor_x} off=${e.payload.display_offset} ` +
            `rows=${e.payload.rows} hist=${e.payload.history_rows} alt=${e.payload.is_alt} fRows=${rows}`,
        );
      }
      // 1) 尺寸对齐方向：几何（容器实际像素算出的 cols/rows）才是真相，后端必须跟上。
      //    旧实现把前端 rows 改回后端值：一旦某次 resize_session 没送达（如窗口被临时缩到
      //    极小导致测量被跳过、或缩放防抖期间被丢弃），后端 grid 会一直停在小尺寸，画布却
      //    按新尺寸渲染——内容只占上半屏、光标停在半空，看起来就是「光标位置乱掉」。
      //    改为重新下发 resize_session（防抖 80ms、幂等），让后端追上窗口。
      if (cols >= 2 && !resizeTimer && (e.payload.rows !== rows || e.payload.cols !== cols)) {
        ct(
          `SNAP_SIZE_MISMATCH be=${e.payload.cols}x${e.payload.rows} fe=${cols}x${rows}`,
        );
        scheduleResize();
      }
      // 注：此处曾有「display_offset 由 0 变正就自动 term_scroll_to(0) 滚回底部」的兜底，
      // 它会在 resize/整屏重绘的瞬态帧上主动搬动视口，与后端的滚动状态互相打架，
      // 是「光标自己跑到倒数几行、发现时已错」的二次扰动源，已移除。
      // 用户主动回看历史由 term_scroll/滚动条显式驱动，不需要这里代为纠正。
      // 登记到全局快照表：供搜索面板遍历主窗体各终端的可见文本（非响应式，避免重渲）
      if (props.sessionId) {
        registerSnapshot(props.sessionId, snapshot);
        // 已高亮文本的追踪：滚动 / 新输出带出的同样字符就地补标（已标的位置不重涂）
        syncWatchedMarks(snapshot);
      }
      // 收到首个含真实文本的输出（shell 提示符等）即收起「正在启动」遮罩
      if (snapshotHasContent(e.payload)) {
        gotFirstContent = true;
        hideStarting();
      }
      // shell 侧补全回显后同步命令行缓冲（只追加），保证建议与提交都用完整命令
      syncLineBufFromGrid(e.payload);
      // 历史提示跟随光标与滚动状态：进入全屏程序/回看历史（含折叠虚拟视口离开底部）时收起
      const atLiveBottom = isAtLiveBottom();
      if (suggestMode.value !== "off" && (suggestions.value.length || ghostItem.value)) {
        if (snapshot.is_alt || !atLiveBottom) hideSuggest();
        else updateHintPos();
      }
      // 密码候选同样只在实时底部展示：翻历史 / 进全屏程序时收起，回到实时底部由新的事件重新弹出
      if (passwordCandidates.value.length) {
        if (snapshot.is_alt || !atLiveBottom) {
          passwordCandidates.value = [];
          passwordIndex.value = -1;
        } else {
          updateHintPos();
        }
      }
      // 回看历史 / 进入全屏程序时退出 AI 模式：提示符已不在实时区，状态区会错位
      if (aiActive.value && (snapshot.is_alt || !atLiveBottom)) ai.close();
      // 输出刷新 / 异步滚动会改变指针下的行内容：按最新快照重算悬停（未按 Ctrl 即清除）
      syncLinkHoverAtPointer();
      dirty = true;
    });
  } catch (err) {
    console.error("session-output listen failed:", err);
  }
  // 密码提示事件：后端只在「命中 / 提示文本变化 / 提示结束」时推送，普通输出不产生事件
  try {
    unlistenPassword = await listen<PasswordPromptPayload>("password-prompt", (e) => {
      if (e.payload.session_id !== props.sessionId) return;
      applyPasswordPrompt(e.payload.prompt);
    });
  } catch (err) {
    console.error("password-prompt listen failed:", err);
  }
  // 补全引擎事件：远程缓存秒回后的回源刷新 / 超时后的首屏 + 分片流式补全
  try {
    unlistenCompletion = await listen<CompletionUpdate>("completion-updated", (e) => {
      applyCompletionUpdate(e.payload);
    });
  } catch (err) {
    console.error("completion-updated listen failed:", err);
  }
  if (disposed) {
    unlisten?.();
    return;
  }
  // 滚动事件：wheel/mousedown/mouseleave 绑画布，拖拽跟随绑 window（拖出画布不断线）
  canvas.addEventListener("wheel", onWheel, { passive: false });
  canvas.addEventListener("mousedown", onMouseDown);
  canvas.addEventListener("mouseleave", onCanvasMouseLeave);
  window.addEventListener("mousemove", onMouseMove);
  window.addEventListener("mouseup", onMouseUp);
  // Ctrl+悬停 / 跳转：捕获阶段监听修饰键，焦点在输入框或其它控件也不遗漏 Ctrl 状态变化
  window.addEventListener("keydown", onLinkModifierKeyDown, true);
  window.addEventListener("keyup", onLinkModifierKeyUp, true);
  window.addEventListener("blur", onLinkWindowBlur);
  raf = requestAnimationFrame(loop);
});

onUnmounted(() => {
  disposed = true;
  // 所属终端被卸载（关 tab / 打开主区页面）时同步退出 AI 模式
  if (aiActive.value) ai.close();
  ct(`UNMOUNT createReq=${createRequested} rows=${rows} cols=${cols}`);
  clearStartTimers();
  cancelEngineFetch();
  unlisten?.();
  unlisten = null;
  unlistenPassword?.();
  unlistenPassword = null;
  unlistenCompletion?.();
  unlistenCompletion = null;
  cancelAnimationFrame(raf);
  resizeObserver?.disconnect();
  const canvas = canvasEl.value;
  if (canvas) {
    canvas.removeEventListener("wheel", onWheel);
    canvas.removeEventListener("mousedown", onMouseDown);
    canvas.removeEventListener("mouseleave", onCanvasMouseLeave);
  }
  window.removeEventListener("mousemove", onMouseMove);
  window.removeEventListener("mouseup", onMouseUp);
  window.removeEventListener("keydown", onLinkModifierKeyDown, true);
  window.removeEventListener("keyup", onLinkModifierKeyUp, true);
  window.removeEventListener("blur", onLinkWindowBlur);
  window.removeEventListener("resize", onWindowResize);
  if (resizeTimer) clearTimeout(resizeTimer);
  resetFoldViewLocal();
  ctrlHeld = false;
  hoverPointerKnown = false;
  hoverPointerOnCanvas = false;
  clearLinkHover();
  if (props.sessionId) {
    dropSnapshot(props.sessionId);
    dropContentHighlightCache(props.sessionId);
    dropTerminalLinkCache(props.sessionId);
  }
  // 注意：这里不 close_session —— tab 拖拽分屏也会销毁重建本组件，
  // 会话关闭由 PaneView 的显式「× 关闭 tab」处理器负责。
});

// 激活切换：聚焦 IME 承载层（接管键盘）+ 标脏（display:none 期间快照已更新，需补绘）。
// 失去激活同样要标脏，否则非活动 pane 上残留的光标块不会被擦除。
watch(
  () => props.active,
  (now) => {
    dirty = true;
    if (!now) {
      // 切换到别的 pane：收起候选弹窗与链接悬停，避免残留在非活动终端上
      hideSuggest();
      hoverPointerOnCanvas = false;
      clearLinkHover();
      return;
    }
    // 激活时重新测量一次：隐藏期间若窗口/侧栏尺寸或字号变化，cols/rows 可能已过期，
    // 不重测会让光标继续按旧网格定位（表现为切回来光标偏在错误格子）。
    // 本地 cols/rows 只在可见测量时更新，隐藏期间的多次变化在这里合并为一次净比较；
    // 净尺寸未变时 fitCanvas 内部按 changed 判断直接返回，不会发出多余的 resize/session
    // （AC3：几何未变不出现 RESIZE_CMD/RESIZE_GRID）。
    // 必须等 nextTick：v-show 的 display 由父级 patch 的指令 updated 钩子写入，
    // 同步测量时元素可能仍是 display:none（rect 为 0）而被跳过。
    nextTick(() => {
      const body = bodyEl.value;
      if (body) fitCanvas(body.getBoundingClientRect());
      imeEl.value?.focus({ preventScroll: true });
    });
  },
  { immediate: true },
);

/** 供父组件（TabBar 点击）主动聚焦 */
const focus = () => imeEl.value?.focus({ preventScroll: true });
defineExpose({ focus });

/** IME 承载层焦点变化：光标按 DOM 焦点实时判断是否可见（见 draw），
 *  这里只需标脏即时重绘，避免失焦后残留光标或要等下一次 530ms 闪烁翻转才补画。 */
const onImeFocus = () => {
  dirty = true;
};
const onImeBlur = () => {
  dirty = true;
};
</script>

<template>
  <!-- 拖拽文件到此插入路径：只受理本应用的私有 MIME，文本/外部文件拖放保持默认行为 -->
  <div
    ref="bodyEl"
    class="term-body"
    @dragover="onPathDragOver"
    @drop="onPathDrop"
  >
    <canvas
      ref="canvasEl"
      class="term-canvas"
      @contextmenu="onContextMenu"
    />
    <!-- IME 承载层：Canvas 不可编辑，输入法无法在画布上组字。
        用透明 textarea 持有键盘焦点；位置在 draw 中跟随光标格，使候选窗贴近光标 -->
    <textarea
      ref="imeEl"
      class="term-ime"
      rows="1"
      autocomplete="off"
      autocapitalize="off"
      autocorrect="off"
      spellcheck="false"
      @keydown="onKeydown"
      @compositionstart="onCompositionStart"
      @compositionend="onCompositionEnd"
      @input="onImeInput"
      @paste="onImePaste"
      @contextmenu="onContextMenu"
      @focus="onImeFocus"
      @blur="onImeBlur"
    />
    <!-- AI 模式不走 DOM：提示符行与状态区都在 Canvas 内绘制（见 drawAiOverlay），
         与正常敲命令的观感一致，没有额外输入框 / 浮层。 -->
    <!-- 智能提示：fish 风格——ghost 模式同时展示下方候选菜单与行内幽灵文字，
         list 模式仅展示候选菜单，off 模式两者都不显示。
         候选来源：命令历史 / 参数历史 + Rust 补全引擎（目录、文件，带图标与颜色区分）；
         远程目录命中缓存先展示，回源结果通过 completion-updated 事件原地刷新。 -->
    <div
      v-if="!aiActive && showSuggestList && (suggestions.length || engineActive)"
      class="term-suggest"
      :style="sugStyle"
    >
      <button
        v-for="(s, i) in suggestions"
        :key="s.id"
        class="sug-item"
        :class="{ active: i === sugIndex }"
        :title="t('term.suggest.itemTitle', { command: s.command, n: i + 1 })"
        @mousedown.prevent="acceptSuggest(i)"
      >
        <span
          v-if="s.engine"
          class="sug-icon"
          :class="s.isDir ? 'dir' : 'file'"
        >{{ nf(s.isDir ? NERD.folder : NERD.file) }}</span>
        <span class="sug-cmd">{{ s.command }}</span>
        <span class="sug-hotkey" :title="t('term.suggest.hotkeyTitle', { n: i + 1 })">Alt+{{ i + 1 }}</span>
        <!-- 单条删除：只清理这条历史（比如之前执行失败的误提示），不会采用它；
             补全引擎候选（目录/文件）不是历史条目，不显示删除按钮 -->
        <span
          v-if="!s.engine && s.kind !== 'dir' && s.kind !== 'file'"
          class="sug-del"
          :title="t('term.suggest.deleteTitle')"
          @mousedown.prevent.stop="removeSuggest(i)"
        >×</span>
      </button>
      <!-- 加载态 / 空结果态：远程回源或目录为空时也保持提示层可见，不让用户以为补全失效 -->
      <div v-if="!suggestions.length" class="sug-empty">
        <span v-if="engineLoading" class="sug-spinner" />
        <span>{{ engineLoading ? t("term.suggest.loading") : t("term.suggest.empty") }}</span>
      </div>
      <div class="sug-hint">
        <span v-if="engineActive" class="sug-hint-shell">
          <span v-if="engineLoading" class="sug-spinner" />
          {{
            engineLoading
              ? t("term.suggest.loading")
              : engineDegraded
                ? t("term.suggest.fallback")
                : t(engineKind === "dir" ? "term.suggest.kindDir" : "term.suggest.kindPath")
          }}
        </span>
        <span v-else-if="shellLabel(currentShell)" class="sug-hint-shell">
          {{ t("term.suggest.history", { shell: shellLabel(currentShell) }) }}
        </span>
        <span class="sug-hint-keys" :title="t('term.suggest.keysTitle')">{{ t("term.suggest.keys") }}</span>
      </div>
    </div>
    <!-- 密码提示候选：后端命中密码提示时在光标处列出秘钥库里已设置密码的凭据；
         显示唯一名称（凭据 id，用户名可能重复），选中后由后端解密并写入 PTY，前端不接触明文 -->
    <div
      v-if="!aiActive && passwordCandidates.length"
      class="term-suggest term-password"
      :style="sugStyle"
    >
      <button
        v-for="(c, i) in passwordCandidates"
        :key="c.id"
        class="sug-item"
        :class="{ active: i === passwordIndex }"
        :title="t('term.password.itemTitle', { id: c.id })"
        @mousedown.prevent="acceptPasswordCandidate(i)"
      >
        <span class="sug-cmd">{{ c.id }}</span>
        <span class="sug-hotkey">Alt+{{ i + 1 }}</span>
      </button>
      <div class="sug-hint">
        <span class="sug-hint-shell">{{ t("term.password.title") }}</span>
        <span class="sug-hint-keys">{{ t("term.password.keys") }}</span>
      </div>
    </div>
    <!-- cd 模糊并列候选：回车时最高分并列，列出同分目录让用户选一个再执行。
         Esc/Alt+H 关闭并按原文执行，绝不吞掉这次回车 -->
    <div
      v-if="!aiActive && cdChoices.length"
      class="term-suggest term-cd"
      :style="sugStyle"
    >
      <button
        v-for="(name, i) in cdChoices"
        :key="name"
        class="sug-item"
        :class="{ active: i === cdChoiceIndex }"
        :title="t('term.cdChoice.itemTitle', { name })"
        @mousedown.prevent="acceptCdChoice(i)"
      >
        <span class="sug-cmd">{{ name }}</span>
        <span class="sug-hotkey" :title="t('term.cdChoice.hotkeyTitle', { n: i + 1 })">Alt+{{ i + 1 }}</span>
      </button>
      <div class="sug-hint">
        <span class="sug-hint-shell">{{ t("term.cdChoice.title") }}</span>
        <span class="sug-hint-keys" :title="t('term.cdChoice.keysTitle')">{{ t("term.cdChoice.keys") }}</span>
      </div>
    </div>
    <div
      v-if="!aiActive && showGhost && ghostText"
      class="term-ghost"
      :style="{
        left: `${ghostPos.left}px`,
        top: `${ghostPos.top}px`,
        height: `${cellH}px`,
        lineHeight: `${cellH}px`,
        fontSize: `${termFontPx}px`,
        letterSpacing: `${termGlyphSpacing}px`,
      }"
    >
      <span
        v-if="props.active"
        class="term-ghost-caret"
        :style="ghostCaretStyle()"
      />
      <span class="term-ghost-text">{{ ghostText }}</span>
    </div>
    <!-- 右键菜单：复制 / 粘贴 / 清屏 / 搜索 + 三个 checkbox 开关 + 诊断（fixed 定位在鼠标处，点击外部关闭） -->
    <div
      v-if="ctxMenu"
      ref="ctxMenuEl"
      class="term-ctx"
      :style="{ left: `${ctxMenu.x}px`, top: `${ctxMenu.y}px` }"
    >
      <button class="ctx-item" :disabled="!ctxCanCopy" @click="ctxCopy">{{ t("term.ctxMenu.copy") }}</button>
      <button class="ctx-item" :disabled="!ctxCanPaste" @click="ctxPaste">{{ t("term.ctxMenu.paste") }}</button>
      <button class="ctx-item" @click="ctxClear">{{ t("term.ctxMenu.clear") }}</button>
      <button class="ctx-item" @click="ctxSearch">{{ t("term.ctxMenu.search") }}</button>
      <button v-if="ctxCanCopy && webSearchLabel" class="ctx-item" @click="ctxWebSearch">
        {{ webSearchLabel }}
      </button>
      <button class="ctx-item" @click="ctxExportText">{{ t("term.ctxMenu.exportText") }}</button>
      <!-- 折叠组：只渲染当前真正可执行的项；全不可用时连上方分隔线一起隐藏，
           不留空档，也不与下方分隔线连成双线 -->
      <div v-if="ctxHasFoldItems" class="ctx-sep" style="height:1px;background:var(--border);margin:4px 0" />
      <button v-if="ctxCanFoldCurrent" class="ctx-item" @click="ctxFoldCurrent">{{ t("term.ctxMenu.foldCurrent") }}</button>
      <button v-if="ctxCanUnfoldCurrent" class="ctx-item" @click="ctxUnfoldCurrent">{{ t("term.ctxMenu.unfoldCurrent") }}</button>
      <button v-if="ctxCanFoldAll" class="ctx-item" @click="ctxFoldAll">{{ t("term.ctxMenu.foldAll") }}</button>
      <button v-if="ctxCanUnfoldAll" class="ctx-item" @click="ctxUnfoldAll">{{ t("term.ctxMenu.unfoldAll") }}</button>
      <div class="ctx-sep" style="height:1px;background:var(--border);margin:4px 0" />
      <label class="ctx-check">
        <input type="checkbox" v-model="panel.showLineNumbers" @change="ctxFinishToggle" />
        {{ t("term.ctxMenu.lineNumbers") }}
      </label>
      <label class="ctx-check">
        <input type="checkbox" v-model="panel.showTimestamps" @change="ctxFinishToggle" />
        {{ t("term.ctxMenu.timestamps") }}
      </label>
      <label class="ctx-check">
        <input type="checkbox" v-model="cfg.config.shellEnhancement" @change="ctxOnEnhance" />
        {{ t("term.ctxMenu.shellEnhance") }}
      </label>
      <!-- 字符高亮：色板平铺（无二级菜单），无选区/alt-screen 时置灰；已用色可单独清除 -->
      <div class="ctx-sep" style="height:1px;background:var(--border);margin:4px 0" />
      <div class="ctx-label">{{ t("term.highlight.title") }}</div>
      <div class="ctx-swatches">
        <button
          v-for="c in HIGHLIGHT_SWATCHES"
          :key="c.hex"
          type="button"
          class="ctx-swatch"
          :class="{ sel: false }"
          :style="{ background: c.hex }"
          :title="ctxCanHighlight ? t('term.highlight.useColor', { label: swatchLabel(c) }) : t('term.highlight.needSelection')"
          :aria-label="t('term.highlight.aria', { label: swatchLabel(c) })"
          :disabled="!ctxCanHighlight"
          @click="ctxApplyMark(c.hex)"
        />
      </div>
      <template v-if="ctxMarkColors.length">
        <div class="ctx-label ctx-label-sub">{{ t("term.highlight.clearSection") }}</div>
        <div class="ctx-marked-colors">
          <span v-for="hex in ctxMarkColors" :key="hex" class="ctx-color-chip">
            <span class="ctx-color-dot" :style="{ background: hex }" />
            <span class="ctx-color-name">{{ markLabel(hex) }}</span>
            <button
              type="button"
              class="ctx-color-clear"
              :title="t('term.highlight.clearColor', { label: markLabel(hex) })"
              :aria-label="t('term.highlight.clearColor', { label: markLabel(hex) })"
              @click="ctxClearMarkColor(hex)"
            >×</button>
          </span>
        </div>
        <button class="ctx-item ctx-clear-all" @click="ctxClearAllMarks">{{ t("term.highlight.clearAll") }}</button>
      </template>
      <!-- 诊断入口只在设置里开启「诊断日志」后出现：关闭时前后端都不收集事件，
           留着这两个按钮只会导出空文件，反而误导用户以为功能坏了 -->
      <template v-if="cfg.config.enableDiagnostics">
        <div class="ctx-sep" style="height:1px;background:var(--border);margin:4px 0" />
        <button class="ctx-item" @click="ctxMarkCursor">{{ t("term.ctxMenu.markCursor") }}</button>
        <button class="ctx-item" @click="ctxDumpTrace">{{ t("term.ctxMenu.dumpTrace") }}</button>
      </template>
    </div>
    <!-- 一次性操作结果提示（导出会话文字等）：叠加在终端底部，自动消失，不占布局 -->
    <div v-if="actionTip" class="term-action-tip">{{ actionTip }}</div>
    <!-- SSH 断开遮罩：远程断线 / 连接失败后覆盖终端（半透明，冻结画面隐约可见，可先复制
         断线前的内容），点击重连按钮或任意处重连；重新激活此 tab 也会自动重连 -->
    <div v-if="disconnected" class="term-dead" @click="reconnect">
      <div class="term-dead-card">
        <div class="term-dead-title">{{ t("term.dead.title") }}</div>
        <div class="term-dead-sub">{{ t("term.dead.sub") }}</div>
        <!-- 连接失败原因（后端 ssh-connect-error）：让用户看到卡在哪个环节，而不是只有一个转圈 -->
        <div v-if="sshError" class="term-dead-err">{{ sshError }}</div>
        <button class="term-dead-btn" type="button" @click.stop="reconnect">{{ t("term.dead.reconnect") }}</button>
        <div class="term-dead-hint">{{ t("term.dead.hint") }}</div>
      </div>
    </div>
    <!-- 启动/连接提示：WSL / SSH 无输出时立即显示；本地 shell 延迟 300ms 仍无输出才显示，
         超过 2s 追加 rc 初始化脚本排查提示；收到首个真实输出后由监听器隐藏 -->
    <div v-if="showStarting" class="term-starting">
      <div class="spin-ring" />
      <div class="start-title">{{ startingTitle }}</div>
      <div class="start-sub">{{ startingSub }}</div>
    </div>
  </div>
</template>

<style scoped>
/* CODING_STANDARD 1.4.2：独立绘制区域，重排/重绘不向外扩散；will-change 用标准 transform（contents 非标准不推荐） */
.term-body {
  position: relative;
  flex: 1;
  min-height: 0;
  overflow: hidden;
  background: var(--bg-base);
}
.term-canvas {
  display: block;
  width: 100%;
  height: 100%;
  outline: none;
  cursor: text;
  /* 禁用浏览器原生文本选择/拖拽影像，选择由本组件自管理（流式选区 + 复制） */
  user-select: none;
  -webkit-user-select: none;
  -webkit-user-drag: none;
  contain: paint layout;
  will-change: transform;
}
/* IME 承载层：1px 透明 textarea，绝对定位到光标格。
 * 只承接键盘与输入法组字（Canvas 不可编辑，IME 只能在可编辑元素上启动），不参与视觉呈现 */
.term-ime {
  position: absolute;
  z-index: 3;
  width: 1px;
  height: 1em;
  padding: 0;
  margin: 0;
  border: 0;
  outline: none;
  resize: none;
  overflow: hidden;
  opacity: 0;
  background: transparent;
  color: transparent;
  caret-color: transparent;
  white-space: pre;
}
/* ===== 命令历史补全弹窗（跟随光标，覆盖在画布上） ===== */
.term-suggest {
  position: absolute;
  z-index: 6;
  padding: 3px 0;
  /* 兜底：环境不支持 backdrop-filter / color-mix（旧版 WebView2，Chromium <111）时用实底，保证候选项可读 */
  background: var(--bg-elevated);
  background: color-mix(in srgb, var(--bg-elevated) 92%, transparent);
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
  overflow: hidden;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 1px);
}
/* 支持毛玻璃时改为「较透底色 + 强模糊」：
   backdrop-filter 只过滤元素背后的内容，元素自身背景盖在模糊结果之上，
   底色太实（90%+）会把模糊几乎完全遮掉；70% 才看得出玻璃质感。
   18px 模糊已把下方等宽字符糊成均匀色块，不会抢候选项文字的可读性 */
@supports (backdrop-filter: blur(1px)) or (-webkit-backdrop-filter: blur(1px)) {
  .term-suggest {
    /* 支持毛玻璃但可能不支持 color-mix 的旧版 WebView2：先给实底，避免整条声明被丢弃后变透明 */
    background: var(--bg-elevated);
    background: color-mix(in srgb, var(--bg-elevated) 70%, transparent);
    backdrop-filter: blur(18px);
    -webkit-backdrop-filter: blur(18px);
  }
}
.sug-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  height: 24px; /* 与脚本 SUGGEST_ROW_H 一致，保证弹窗高度估算准确 */
  padding: 0 8px;
  color: var(--fg);
  background: transparent;
  border: none;
  font: inherit;
  text-align: left;
  cursor: default;
}
.sug-item.active {
  background: var(--accent-soft);
}
.sug-item.active .sug-cmd {
  color: var(--accent);
}
/* 命令文本占满剩余宽度，过长省略（删除按钮固定在最右侧） */
.sug-cmd {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* 补全引擎候选的目录/文件图标：目录用强调色、文件用弱化色，一眼区分类型 */
.sug-icon {
  flex-shrink: 0;
  width: 14px;
  text-align: center;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1;
}
.sug-icon.dir {
  color: var(--accent);
}
.sug-icon.file {
  color: var(--fg-dim);
}
/* 空结果 / 加载中的占位行：与候选行同高，弹窗高度估算保持一致 */
.sug-empty {
  display: flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 8px;
  color: var(--fg-dim);
}
/* 远程回源 / 本地异步获取时的转圈：复用启动遮罩的旋转动画 */
.sug-spinner {
  flex-shrink: 0;
  display: inline-block;
  width: 10px;
  height: 10px;
  border: 1.5px solid var(--border-strong);
  border-top-color: var(--accent);
  border-radius: 50%;
  animation: starting-spin 0.8s linear infinite;
}
/* 单条删除按钮：默认隐藏，悬停该条时显现；点击只删这条历史，不采用、不打断输入 */
.sug-del {
  flex-shrink: 0;
  width: 16px;
  text-align: center;
  color: var(--fg-dim);
  opacity: 0;
  transition: opacity 0.12s, color 0.12s;
}
/* 鼠标悬停或键盘 ↑↓ 选中时都显示删除按钮，避免必须移动鼠标才能删 */
.sug-item:hover .sug-del,
.sug-item.active .sug-del {
  opacity: 1;
}
.sug-del:hover {
  color: var(--danger);
}
/* 每条候选的 Alt+N 编号徽标：编号与列表顺序一一对应，按下即采用并执行 */
.sug-hotkey {
  flex-shrink: 0;
  padding: 0 4px;
  border-radius: 3px;
  /* 旧版 WebView2 回退：color-mix 不支持时用实底 */
  background: var(--bg-base);
  background: color-mix(in srgb, var(--bg-base) 72%, transparent);
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 3px);
  font-weight: 600;
  white-space: nowrap;
}
.sug-item.active .sug-hotkey {
  background: var(--accent-soft);
  color: var(--accent);
}
.sug-hint {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  height: 20px;
  line-height: 20px;
  padding: 0 8px;
  color: var(--fg-dim);
  border-top: 1px solid var(--border);
  background: var(--bg-base);
  background: color-mix(in srgb, var(--bg-base) 72%, transparent);
  font-size: calc(var(--ui-font-size) - 3px);
}
/* 提示来源 shell 类别 / 补全引擎状态（候选已按该类严格过滤，这里标注当前提示属于哪一类历史） */
.sug-hint-shell {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex-shrink: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--accent);
  font-weight: 600;
}
/* 快捷键说明不换行、不压缩；窄 pane 下让左侧类别标签先省略 */
.sug-hint-keys {
  flex-shrink: 0;
  white-space: nowrap;
  margin-left: auto;
}
/* ===== 命令历史提示：幽灵文字（从光标右侧一格起，不弹窗、不遮挡） ===== */
.term-ghost {
  position: absolute;
  z-index: 5;
  display: flex;
  align-items: center;
  /* DOM 行盒按 line-height 居中的基线与 Canvas alphabetic 基线有细微差，按字号比例
     轻微下移补偿；用 em 让偏移量随 Ctrl+滚轮缩放同步变化 */
  transform: translateY(0.07em);
  /* 不拦截输入/选择，纯提示层 */
  pointer-events: none;
  user-select: none;
  white-space: nowrap;
  overflow: hidden;
  font-family: var(--nerd-font);
  font-variant-ligatures: none;
}
.term-ghost-text {
  /* 保留续写文本里的空格：历史补全常在整词后接一个空格（输入 `cd` 提示 `cd Music`，
     续写部分是「 Music」），按 nowrap 折叠后空格消失，幽灵会紧贴已输入内容显示成
     `cdMusic`，与本机一致的行内间距就对不上了 */
  white-space: pre;
  /* 已输入内容由终端画布按主题前景色渲染；续写部分改用主题强调色（掺入背景降饱和），
     色相与前景色明显不同，不再只是把同一个前景色调淡 */
  /* 旧版 WebView2 回退：color-mix 不支持时直接用强调色，保证幽灵文字可辨 */
  color: var(--accent);
  color: color-mix(in srgb, var(--accent) 75%, var(--bg-base));
}
/* 提示层补画的光标：幽灵文字从光标格起绘制会盖住画布光标，这里在同一格叠一枚 */
.term-ghost-caret {
  position: absolute;
  left: 0;
  pointer-events: none;
}
/* 一次性操作结果提示：贴在终端左下角，纯展示不拦截鼠标（导出后不想挡住继续操作） */
.term-action-tip {
  position: absolute;
  left: 12px;
  bottom: 12px;
  z-index: 6;
  max-width: calc(100% - 24px);
  padding: 6px 10px;
  border-radius: 6px;
  border: 1px solid var(--border, #3c3c3c);
  background: var(--bg-panel, #252526);
  color: var(--fg, #ddd);
  font-size: 12px;
  line-height: 1.5;
  word-break: break-all;
  box-shadow: 0 4px 14px rgb(0 0 0 / 28%);
  pointer-events: none;
}
/* 启动/连接提示遮罩：覆盖在画布上，纯展示、不拦截输入（pointer-events:none） */
.term-starting {
  position: absolute;
  inset: 0;
  z-index: 5;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  background: var(--bg-base);
  pointer-events: none;
}

/* SSH 断开遮罩：半透明底让冻结画面隐约可见（断线前内容可复制），点击任意处重连 */
.term-dead {
  position: absolute;
  inset: 0;
  z-index: 6;
  display: flex;
  align-items: center;
  justify-content: center;
  /* 旧版 WebView2 回退：用主题预置的半透明面板色，仍能隐约看到断线前的画面 */
  background: var(--bg-panel-translucent);
  background: color-mix(in srgb, var(--bg-base) 72%, transparent);
  cursor: pointer;
}
.term-dead-card {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  padding: 18px 28px;
  border: 1px solid var(--border-strong);
  border-radius: 10px;
  background: var(--bg-panel);
  box-shadow: 0 8px 28px rgba(0, 0, 0, 0.35);
  cursor: default;
}
.term-dead-title {
  font-size: calc(var(--ui-font-size) + 2px);
  font-weight: 600;
  color: var(--fg);
}
.term-dead-sub {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
}
/* 连接失败原因：等宽小字 + 可选中复制，便于把错误原文反馈出去 */
.term-dead-err {
  margin-top: 8px;
  max-width: min(72ch, 76vw);
  padding: 6px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: color-mix(in srgb, var(--bg-base) 70%, transparent);
  color: var(--danger, #f38ba8);
  font-family: var(--font-mono, monospace);
  font-size: calc(var(--ui-font-size) - 3px);
  line-height: 1.5;
  text-align: left;
  word-break: break-all;
  user-select: text;
}
.term-dead-btn {
  margin-top: 8px;
  padding: 5px 24px;
  border: 1px solid var(--accent);
  border-radius: 6px;
  background: var(--accent);
  color: var(--bg-base);
  font-size: var(--ui-font-size);
  cursor: pointer;
}
.term-dead-btn:hover {
  filter: brightness(1.12);
}
.term-dead-hint {
  margin-top: 4px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
}
.spin-ring {
  width: 28px;
  height: 28px;
  border: 3px solid var(--border);
  border-top-color: var(--accent);
  border-radius: 50%;
  animation: starting-spin 0.8s linear infinite;
}
@keyframes starting-spin {
  to {
    transform: rotate(360deg);
  }
}
.start-title {
  color: var(--fg);
  font-size: var(--ui-font-size);
  font-family: var(--nerd-font);
}
.start-sub {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  font-family: var(--nerd-font);
  max-width: min(80%, 560px);
  text-align: center;
  line-height: 1.5;
}
/* ===== 终端右键菜单 ===== */
.term-ctx {
  position: fixed;
  z-index: 100;
  min-width: 128px;
  /* 加了高亮色板后菜单变高：限制最大尺寸并允许滚动，配合 onContextMenu 的视口 clamp */
  max-width: 260px;
  max-height: min(70vh, 560px);
  overflow-y: auto;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
  /* 菜单文字统一字号：按钮项 / checkbox 标签都继承这一处，随设置里的界面字号同步变化 */
  font-size: calc(var(--ui-font-size) - 1px);
}
.ctx-item {
  display: block;
  width: 100%;
  padding: 5px 10px;
  text-align: left;
  /* button 的 UA 样式不会继承字号，显式继承 .term-ctx 的统一值 */
  font-size: inherit;
  color: var(--fg);
  background: transparent;
  border: none;
  border-radius: 4px;
  cursor: default;
}
.ctx-item:hover {
  background: var(--accent-soft);
}
/* 三个开关项统一用原生 checkbox 方框：样式由原先「启用 Shell 增强」的内联写法抽成共用类 */
.ctx-check {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 12px;
  /* 与按钮项共用 .term-ctx 的字号，不再写死 12px */
  font-size: inherit;
  color: var(--fg);
  border-radius: 4px;
  cursor: pointer;
  user-select: none;
  white-space: nowrap;
}
.ctx-check:hover {
  background: var(--accent-soft);
}
.ctx-check input {
  margin: 0;
  cursor: pointer;
}
/* ===== 字符高亮菜单段 ===== */
.ctx-label {
  padding: 3px 10px 2px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
  user-select: none;
}
.ctx-label-sub {
  padding-top: 6px;
}
/* 色板平铺：固定列宽，10 色按 5 列排两行正好放满，不留空格 */
.ctx-swatches {
  display: grid;
  grid-template-columns: repeat(5, 20px);
  gap: 5px;
  padding: 2px 10px 4px;
}
.ctx-swatch {
  width: 20px;
  height: 20px;
  padding: 0;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  cursor: pointer;
}
.ctx-swatch:hover:not(:disabled) {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}
.ctx-swatch:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}
/* 已用颜色芯片：色点 + 名称 + 单独清除按钮 */
.ctx-marked-colors {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 2px 10px 4px;
}
.ctx-color-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 4px;
  border: 1px solid var(--border);
  border-radius: 10px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
}
.ctx-color-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  border: 1px solid var(--border-strong);
}
.ctx-color-clear {
  padding: 0 2px;
  border: none;
  background: transparent;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1;
  cursor: pointer;
}
.ctx-color-clear:hover {
  color: var(--danger);
}
.ctx-clear-all {
  color: var(--fg-muted);
}
.ctx-item:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
</style>
