<script setup lang="ts">
/**
 * TerminalCanvas —— 终端渲染组件（纯渲染，不持后端 Term 引用）
 *
 * 数据流（架构铁律 ③④）：
 * - 输出：订阅 Rust `session-output` event → 快照存普通变量（禁入 reactive，9.8.1）
 *   → rAF 循环检测 dirty → Canvas 2D 按游程绘制（连续同色一次 fillRect/fillText）
 * - 输入：keydown → invoke handle_input（Rust key_event_to_bytes 映射）；
 *   IME 组合输入 compositionend → invoke write_session
 * - 尺寸：ResizeObserver → 行列重算（变化才 debounce invoke resize_session）
 *
 * 生命周期：挂载即 create_session（幂等，后端已存在则只 resize），后台 tab 的
 * 会话持续存活（v-show 不销毁），符合终端 IDE「后台会话继续输出」语义。
 */
import { ref, watch, onMounted, onUnmounted, nextTick } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

const props = defineProps<{
  /** 关联的后端会话 id（= TermTab.sessionId）；群发视图 tab 不渲染本组件，故允许缺省 */
  sessionId?: string;
  /** 是否为当前显示的 tab（决定键盘捕获与聚焦） */
  active: boolean;
  /** shell 种类（"powershell"/"cmd"/…），本地环境主机必有；透传给 create_session 启动正确 shell */
  shell?: string;
  /** 归属主机 id（如 `local-powershell`），透传给 create_session 以登记会话到对应主机 */
  hostId?: string;
  /** 会话展示名（如 `1. PowerShell`），透传给 create_session 写入 SessionManager */
  sessionName?: string;
  /** SSH 连接信息（Phase 5）：存在时为 SSH 会话，挂载时调 create_ssh_session 而非 create_session */
  ssh?: { host: string; port: number; user: string; password: string; group: string; displayName: string };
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
}
interface TermSnapshot {
  session_id: string;
  cols: number;
  rows: number;
  cursor_x: number;
  /** grid 绝对行（0=屏顶）；屏上 y = cursor_y - display_offset */
  cursor_y: number;
  /** 当前向上滚动行数（0=实时底部），前端滚动条定位 */
  display_offset: number;
  /** 回看历史实际行数（0=无历史不显示滚动条） */
  history_rows: number;
  lines: LineSnapshot[];
}

// ===== 渲染常量（Catppuccin Mocha 调色板，与全局主题一致） =====
const FONT_PX = 13;
const FONT = `${FONT_PX}px Consolas, "Courier New", monospace`;
const DEFAULT_FG = "#cdd6f4";
const DEFAULT_BG = "#11111b";
const CURSOR_COLOR = "rgba(137, 180, 250, 0.55)";
/** ANSI 16 色（0-15），16-231 色立方 / 232-255 灰阶按 xterm 公式现算 */
const ANSI16 = [
  "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af",
  "#89b4fa", "#f5c2e7", "#94e2d5", "#bac2de",
  "#585b70", "#f38ba8", "#a6e3a1", "#f9e2af",
  "#89b4fa", "#f5c2e7", "#94e2d5", "#a6adc8",
];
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

// ===== 组件状态（快照/度量均为普通变量，禁入 Vue 响应式） =====
const canvasEl = ref<HTMLCanvasElement | null>(null);
const bodyEl = ref<HTMLElement | null>(null);
const focused = ref(false);

let unlisten: UnlistenFn | null = null;
let disposed = false;
let snapshot: TermSnapshot | null = null;
let dirty = false;
let raf = 0;
let ctx: CanvasRenderingContext2D | null = null;
let dpr = 1;
/** cell 度量（css 像素） */
let cellW = 8;
let cellH = 16;
/** 当前行列数（决定 PTY 尺寸） */
let cols = 0;
let rows = 0;
/** 滚轮累积滚动行数（rAF 每帧合并成一次 invoke，避免高频 IPC） */
let pendingScroll = 0;
/** 滚动条拖拽中（mousedown 起至 mouseup） */
let draggingScrollbar = false;
/** 会话创建请求是否已发出（首帧拿到有效尺寸才 create） */
let createRequested = false;
let resizeTimer: ReturnType<typeof setTimeout> | null = null;
let resizeObserver: ResizeObserver | null = null;

// ===== 会话创建 / 尺寸同步 =====

const requestCreate = () => {
  if (createRequested || cols < 2 || rows < 2) return;
  if (!props.sessionId) return;
  createRequested = true;
  if (props.ssh) {
    // SSH 会话：密码登录远程主机（Phase 5）。同 session_id 已存在则后端只 resize，天然幂等。
    const s = props.ssh;
    invoke("create_ssh_session", {
      sessionId: props.sessionId,
      hostId: props.hostId ?? props.sessionId,
      host: s.host,
      port: s.port,
      user: s.user,
      password: s.password,
      cols,
      rows,
      displayName: s.displayName,
      group: s.group,
    }).catch((err) => console.error("create_ssh_session failed:", err));
  } else {
    // 本地 PTY 会话。同 session_id 已存在则后端只 resize，天然幂等。
    invoke("create_session", {
      sessionId: props.sessionId,
      hostId: props.hostId ?? props.sessionId,
      cols,
      rows,
      shell: props.shell ?? null,
      displayName: props.sessionName ?? props.sessionId,
    }).catch((err) => console.error("create_session failed:", err));
  }
};

/** 尺寸变化 → 防抖后同步 PTY/Term grid（80ms：分割条拖拽中间帧不刷后端） */
const scheduleResize = () => {
  if (resizeTimer) clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => {
    resizeTimer = null;
    if (cols < 2 || rows < 2) return;
    createRequested
      ? invoke("resize_session", { sessionId: props.sessionId, cols, rows }).catch(() => {})
      : requestCreate();
  }, 80);
};

/** 重设 canvas 物理尺寸（DPR 适配）+ 重算行列；返回行列是否变化 */
const fitCanvas = (rect: DOMRect) => {
  const canvas = canvasEl.value;
  if (!canvas || !ctx) return;
  dpr = window.devicePixelRatio || 1;
  const w = Math.floor(rect.width);
  const h = Math.floor(rect.height);
  if (w < 20 || h < 20) return; // display:none（后台 tab）跳过
  canvas.width = w * dpr;
  canvas.height = h * dpr;
  const nc = Math.max(2, Math.floor(w / cellW));
  const nr = Math.max(2, Math.floor(h / cellH));
  const changed = nc !== cols || nr !== rows;
  cols = nc;
  rows = nr;
  dirty = true; // 物理尺寸变了必须重绘
  if (changed) {
    requestCreate();
    scheduleResize();
  }
};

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

  // 背景非默认色才画（省一次 fillRect）
  const bg = resolveColor(run.bg);
  if (bg !== DEFAULT_BG) {
    ctx.fillStyle = bg;
    ctx.fillRect(startX, rowY, run.text.length * cellW, cellH);
  }

  ctx.fillStyle = fg;
  let x = startX;
  // 先判是否含宽字符：for...of 按码点迭代，避免为纯 ASCII 整串找宽字符而分配数组（热路径零分配，对齐 1.2.3）
  let hasWide = false;
  for (const ch of run.text) {
    if (isWide(ch.codePointAt(0) ?? 0)) {
      hasWide = true;
      break;
    }
  }
  if (!hasWide) {
    // 等宽字体纯 ASCII：整串一次 fillText（连续同色合并绘制，CODING_STANDARD 架构铁律 3）
    ctx.fillText(run.text, x, rowY + cellH - (cellH - FONT_PX) / 2 - 2);
    x += run.text.length * cellW;
  } else {
    // 混排：逐字符按网格 advance（wide 字符占 2 格）
    for (const ch of run.text) {
      ctx.fillText(ch, x, rowY + cellH - (cellH - FONT_PX) / 2 - 2);
      x += isWide(ch.codePointAt(0) ?? 0) ? cellW * 2 : cellW;
    }
  }
  ctx.globalAlpha = 1;
  return x;
};

/** 滚动条几何：返回 thumb 的 (y, height)，无历史时返回 null */
const scrollbarThumb = (viewH: number, history: number, offset: number, rows: number) => {
  if (history <= rows) return null; // 内容未超屏，不显示滚动条
  const total = history + rows;
  const thumbH = Math.max(24, (rows / total) * viewH);
  // offset=0（实时底部）→ thumb 贴底；offset=history（滚到顶）→ thumb 贴顶
  const pos = (history - offset) / history;
  return { y: pos * (viewH - thumbH), h: thumbH };
};

const draw = () => {
  const canvas = canvasEl.value;
  if (!canvas || !ctx || !snapshot) return;
  const viewW = canvas.width / dpr;
  const viewH = canvas.height / dpr;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.imageSmoothingEnabled = false; // 9.7.5 终端像素禁抗锯齿
  ctx.fillStyle = DEFAULT_BG;
  ctx.fillRect(0, 0, viewW, viewH);
  ctx.textBaseline = "alphabetic";

  for (const line of snapshot.lines) {
    const rowY = line.row * cellH;
    let x = 0;
    for (const run of line.runs) {
      x = drawRun(run, rowY, x);
    }
  }

  // 光标：grid 绝对行换算到当前滚动视图的屏上行，越界（滚出视口）不画
  const cx = snapshot.cursor_x;
  const cy = snapshot.cursor_y - snapshot.display_offset;
  if (cx >= 0 && cx < snapshot.cols && cy >= 0 && cy < snapshot.rows) {
    ctx.fillStyle = CURSOR_COLOR;
    ctx.fillRect(cx * cellW, cy * cellH, cellW, cellH);
  }

  // 滚动条：右缘 4px 半透明 thumb（有 scrollback 历史时）
  const thumb = scrollbarThumb(viewH, snapshot.history_rows, snapshot.display_offset, snapshot.rows);
  if (thumb) {
    ctx.fillStyle = "rgba(88, 91, 112, 0.55)";
    ctx.fillRect(viewW - 6, thumb.y, 4, thumb.h);
  }
};

/** rAF 循环：入口先 flush 滚轮累积 + 查脏标记，无事直接跳过（9.7.4 禁止每帧重画） */
const loop = () => {
  if (pendingScroll !== 0) {
    const delta = pendingScroll;
    pendingScroll = 0;
    // 一帧内的多次滚轮合并为一次 IPC（正 delta 回看历史，负 delta 向实时区）
    invoke("term_scroll", { sessionId: props.sessionId, delta }).catch(() => {});
  }
  if (dirty) {
    dirty = false;
    draw();
  }
  raf = requestAnimationFrame(loop);
};

// ===== 键盘 / IME 输入 =====

/** 浏览器保留组合放行（调试工具 / 刷新），其余全部拦截转发后端 */
const RESERVED = (e: KeyboardEvent): boolean =>
  e.key === "F5" || e.key === "F11" || e.key === "F12" ||
  (e.ctrlKey && e.shiftKey && ["I", "J", "C", "R"].includes(e.key));

const onKeydown = (e: KeyboardEvent) => {
  if (!props.active || RESERVED(e)) return;
  // 终端惯例：Shift+PageUp/PageDown 本地翻页滚动（不发给 shell）
  if (props.sessionId && e.shiftKey && (e.key === "PageUp" || e.key === "PageDown")) {
    e.preventDefault();
    e.stopPropagation();
    const delta = e.key === "PageUp" ? rows : -rows;
    invoke("term_scroll", { sessionId: props.sessionId, delta }).catch(() => {});
    return;
  }
  // 终端聚焦时接管所有按键：阻止浏览器默认行为（空格滚动、' 查找等）
  e.preventDefault();
  e.stopPropagation();
  invoke("handle_input", {
    sessionId: props.sessionId,
    key: e.key,
    ctrl: e.ctrlKey,
    alt: e.altKey,
    shift: e.shiftKey,
  }).catch(() => {});
};

/** IME 组合输入完成 → 直写字节流（中文/日文等 keydown 拿不到最终文本） */
const onCompositionEnd = (e: CompositionEvent) => {
  if (!e.data) return;
  invoke("write_session", { sessionId: props.sessionId, text: e.data }).catch(() => {});
};

// ===== 滚动交互（滚轮 + 滚动条拖拽） =====

const onWheel = (e: WheelEvent) => {
  // Ctrl+滚轮放行给浏览器缩放；无会话不处理
  if (e.ctrlKey || !props.sessionId) return;
  e.preventDefault();
  // 一格滚 3 行：deltaY<0（向上滚）回看历史 = 正 delta
  pendingScroll += e.deltaY < 0 ? 3 : -3;
};

/** 把轨道点击/拖拽 y 换算成目标 offset 并跳转（点击处视为 thumb 中心） */
const scrollToTrackY = (clientY: number) => {
  const canvas = canvasEl.value;
  if (!canvas || !snapshot || !props.sessionId) return;
  const rect = canvas.getBoundingClientRect();
  const thumb = scrollbarThumb(rect.height, snapshot.history_rows, snapshot.display_offset, snapshot.rows);
  if (!thumb) return;
  const trackH = rect.height - thumb.h;
  const ratio = Math.min(1, Math.max(0, (clientY - rect.top - thumb.h / 2) / trackH));
  // 比例 0=滚到顶（offset=history），1=实时底部（offset=0）
  const target = Math.round(snapshot.history_rows * (1 - ratio));
  invoke("term_scroll_to", { sessionId: props.sessionId, offset: target }).catch(() => {});
};

const onMouseDown = (e: MouseEvent) => {
  if (!props.sessionId) return;
  const canvas = canvasEl.value;
  if (!canvas) return;
  const rect = canvas.getBoundingClientRect();
  // 命中右缘滚动条区（12px 命中带）且有历史才进入拖拽
  if (snapshot && snapshot.history_rows > snapshot.rows && e.clientX - rect.left > rect.width - 12) {
    e.preventDefault();
    draggingScrollbar = true;
    scrollToTrackY(e.clientY);
  }
};
const onMouseMove = (e: MouseEvent) => {
  // 按住拖出画布也能跟随（监听在 window 上）
  if (draggingScrollbar) scrollToTrackY(e.clientY);
};
const onMouseUp = () => {
  draggingScrollbar = false;
};

// ===== 生命周期 =====

onMounted(async () => {
  const canvas = canvasEl.value;
  if (!canvas) return;
  ctx = canvas.getContext("2d");
  if (!ctx) return;

  // 字体度量：以 'W' 为基准 cell，行高 1.25 倍
  ctx.font = FONT;
  const m = ctx.measureText("W");
  cellW = Math.max(4, Math.ceil(m.width));
  cellH = Math.max(8, Math.round(FONT_PX * 1.25));

  // 初始 fit + 观察容器尺寸变化（含 pane 分割拖拽 / 窗口缩放）
  if (bodyEl.value) fitCanvas(bodyEl.value.getBoundingClientRect());
  resizeObserver = new ResizeObserver((entries) => {
    const rect = entries[0]?.contentRect;
    if (rect) fitCanvas(rect);
  });
  if (bodyEl.value) resizeObserver.observe(bodyEl.value);

  // 订阅后端输出事件（过滤本会话 id；卸载时反注册）。
  // try/catch 必须包住 listen：一旦 reject 会中断后续 rAF 启动（黑屏且无任何提示）
  try {
    unlisten = await listen<TermSnapshot>("session-output", (e) => {
      if (e.payload.session_id !== props.sessionId) return;
      snapshot = e.payload;
      dirty = true;
    });
  } catch (err) {
    console.error("session-output listen failed:", err);
  }
  if (disposed) {
    unlisten?.();
    return;
  }
  // 滚动事件：wheel/mousedown 绑画布，拖拽跟随绑 window（拖出画布不断线）
  canvas.addEventListener("wheel", onWheel, { passive: false });
  canvas.addEventListener("mousedown", onMouseDown);
  window.addEventListener("mousemove", onMouseMove);
  window.addEventListener("mouseup", onMouseUp);
  raf = requestAnimationFrame(loop);
});

onUnmounted(() => {
  disposed = true;
  unlisten?.();
  unlisten = null;
  cancelAnimationFrame(raf);
  resizeObserver?.disconnect();
  const canvas = canvasEl.value;
  if (canvas) {
    canvas.removeEventListener("wheel", onWheel);
    canvas.removeEventListener("mousedown", onMouseDown);
  }
  window.removeEventListener("mousemove", onMouseMove);
  window.removeEventListener("mouseup", onMouseUp);
  if (resizeTimer) clearTimeout(resizeTimer);
  // 注意：这里不 close_session —— tab 拖拽分屏也会销毁重建本组件，
  // 会话关闭由 PaneView 的显式「× 关闭 tab」处理器负责。
});

// 激活切换：聚焦 canvas（接管键盘）+ 标脏（display:none 期间快照已更新，需补绘）
watch(
  () => props.active,
  (now) => {
    if (!now) return;
    dirty = true;
    nextTick(() => canvasEl.value?.focus({ preventScroll: true }));
  },
  { immediate: true },
);

/** 供父组件（TabBar 点击）主动聚焦 */
const focus = () => canvasEl.value?.focus({ preventScroll: true });
defineExpose({ focus });
</script>

<template>
  <div ref="bodyEl" class="term-body">
    <canvas
      ref="canvasEl"
      class="term-canvas"
      :class="{ 'is-focused': focused }"
      tabindex="0"
      @keydown="onKeydown"
      @compositionend="onCompositionEnd"
      @focus="focused = true"
      @blur="focused = false"
    />
  </div>
</template>

<style scoped>
/* CODING_STANDARD 1.4.2：独立绘制区域，重排/重绘不向外扩散；will-change 用标准 transform（contents 非标准不推荐） */
.term-body {
  position: relative;
  flex: 1;
  min-height: 0;
  overflow: hidden;
  background: #11111b;
}
.term-canvas {
  display: block;
  width: 100%;
  height: 100%;
  outline: none;
  cursor: text;
  contain: paint layout;
  will-change: transform;
}
.term-canvas.is-focused {
  box-shadow: inset 0 0 0 1px #45475a;
}
</style>
