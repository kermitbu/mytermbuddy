<script setup lang="ts">
/**
 * CommandCenter —— 标题栏命令中心（VS Code Command Center 风格）
 *
 * 静置态：轮换显示快捷键弱提示（复用 statusTips.ts 的数据与节奏）；
 * 点击后原地变成搜索框，可搜「命令 / 主机 / 会话 / 历史命令」，
 * ↑↓ 选择、Enter 执行、Esc 收起、点击外部关闭。
 *
 * 标题栏两个陷阱：
 * - 整条 .titlebar 绑了 @mousedown → 拖拽移动窗口；本组件只有搜索框 .cc-box 需要 @mousedown.stop
 *   （否则点搜索框会触发拖拽、无法聚焦输入框），根节点 .tb-center 的空白区域应放行冒泡以支持拖拽。
 *   .titlebar 是 user-select:none，输入框需覆写 user-select:text。
 * - 下拉必须 Teleport 到 body：.titlebar 的 backdrop-filter 与 .app-layout 的 contain 会裁剪浮层。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useConfigStore } from "../stores/configStore";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import { useCommandHistoryStore } from "../stores/commandHistoryStore";
import { useCommandItems } from "../lib/commands";
import { comboMatches, isTypingTarget } from "../lib/shortcuts";
import {
  buildStatusTips,
  normalizeShell,
  shuffleTips,
  tipTextCandidates,
  type ShellKind,
  type StatusTip,
} from "../lib/statusTips";

const emit = defineEmits(["activated"]);

const cfg = useConfigStore();
const pane = usePaneStore();
const session = useSessionStore();
const history = useCommandHistoryStore();
const commandItems = useCommandItems();

// ===== 静置态：轮换提示 =====
/** 当前会话的 shell 种类：本地 host 读 host.shell（或 hostId 的 local- 后缀），远端 SSH 未识别默认按 bash */
const shellKind = computed<ShellKind>(() => {
  const id = pane.activeSessionId;
  if (!id) return "none";
  const s = session.sessions.find((x) => x.id === id);
  if (!s) return "none";
  const host = session.allHosts.find((h) => h.id === s.hostId);
  const raw = host?.shell ?? (s.hostId.startsWith("local-") ? s.hostId.slice(6) : "");
  return normalizeShell(raw);
});

const pool = computed(() => buildStatusTips(cfg.config.shortcuts, shellKind.value));

const tip = ref<StatusTip | null>(null);
const tipVisible = ref(true);
const tipTitle = computed(() => {
  const t = tip.value;
  if (!t) return "";
  return `${t.provider} · ${t.scene}｜${t.detail ?? t.long ?? t.text}｜悬停暂停轮换；点击可搜索命令 / 主机 / 会话 / 历史`;
});

const tipTextEl = ref<HTMLElement | null>(null);
const shownText = ref("");
let measureCtx: CanvasRenderingContext2D | null | undefined;
let resizeObserver: ResizeObserver | undefined;

/** 按输入框实际可用宽度挑「能完整放下的最长文案」：尽量占满，又不溢出被截断 */
function fitTipText() {
  const el = tipTextEl.value;
  const t = tip.value;
  if (!el || !t) return;
  if (measureCtx === undefined) {
    measureCtx = document.createElement("canvas").getContext("2d");
  }
  const ctx = measureCtx;
  const candidates = tipTextCandidates(t);
  if (!ctx) {
    shownText.value = candidates[0] ?? t.text;
    return;
  }
  const cs = getComputedStyle(el);
  ctx.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
  const avail = el.clientWidth;
  shownText.value =
    candidates.find((s) => ctx.measureText(s).width <= avail) ??
    candidates[candidates.length - 1] ??
    t.text;
}

watch(tip, (t) => {
  // 先给一个完整文案，避免首帧空白；下一帧再按实际宽度精调
  if (t) shownText.value = tipTextCandidates(t)[0] ?? t.text;
  void nextTick(fitTipText);
});

/** 每 30 秒换一条提示，淡出/淡入 240ms */
const TIP_HOLD_MS = 30_000;
const FADE_MS = 240;
const reducedMotion =
  typeof window !== "undefined" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

let timer: number | undefined;
let swapTimer: number | undefined;
let hoverPaused = false;
let pageHidden =
  typeof document !== "undefined" && document.visibilityState === "hidden";
let queue: StatusTip[] = [];
let queueIndex = 0;

const opened = ref(false);
const paused = () => hoverPaused || pageHidden || opened.value;

function stopTimers() {
  if (timer !== undefined) {
    window.clearTimeout(timer);
    timer = undefined;
  }
  if (swapTimer !== undefined) {
    window.clearTimeout(swapTimer);
    swapTimer = undefined;
  }
}

/** 洗牌后逐条播放，一轮内每条恰好出现一次，播完重新洗牌 */
function nextTip(): StatusTip | null {
  if (!pool.value.length) return null;
  if (!queue.length || queueIndex >= queue.length) {
    queue = shuffleTips(pool.value);
    queueIndex = 0;
  }
  return queue[queueIndex++] ?? null;
}

function schedule() {
  stopTimers();
  if (paused() || !pool.value.length) return;
  timer = window.setTimeout(rotate, TIP_HOLD_MS);
}

function rotate() {
  stopTimers();
  const apply = () => {
    tip.value = nextTip();
    tipVisible.value = true;
    schedule();
  };
  if (reducedMotion) {
    apply();
    return;
  }
  tipVisible.value = false;
  swapTimer = window.setTimeout(apply, FADE_MS);
}

function setHover(v: boolean) {
  hoverPaused = v;
  if (v) tipVisible.value = true;
  schedule();
}

function onVisibilityChange() {
  pageHidden = document.visibilityState === "hidden";
  schedule();
}

/** 配置 hydrate 完成或切换会话 shell 后重建池，失效的当前条立即替换 */
watch(pool, (next) => {
  const current = tip.value;
  queue = [];
  queueIndex = 0;
  if (
    !current ||
    !next.some((t) => t.keys === current.keys && t.provider === current.provider)
  ) {
    tip.value = nextTip();
  }
  schedule();
});

// ===== 输入态：搜索 =====
interface ResultItem {
  id: string;
  label: string;
  group: string;
  hint?: string;
  run: () => void;
}

const query = ref("");
const activeIndex = ref(0);
const inputEl = ref<HTMLInputElement | null>(null);
const boxEl = ref<HTMLElement | null>(null);
const popEl = ref<HTMLElement | null>(null);
const popStyle = ref<Record<string, string>>({});
/** 打开前的焦点元素，关闭时还给终端 / 原输入框 */
let restoreFocus: HTMLElement | null = null;

/** 主机：已有该主机的 tab 就激活，否则按既有逻辑开新终端 */
const openHost = (id: string) => {
  const existing = pane.collectTabs().find((x) => x.tab.hostId === id);
  if (existing) {
    pane.activateTab(existing.paneId, existing.tab.id);
    return;
  }
  const h = session.allHosts.find((x) => x.id === id);
  if (h) session.openHostNewTab(h);
};

/** 与命令历史面板一致：写入活动会话并回车重执行 */
const rerun = (command: string) => {
  const sid = pane.activeSessionId;
  if (!sid) return;
  invoke("write_session", { sessionId: sid, text: `${command}\r` }).catch((err) =>
    console.warn("write_session failed:", err),
  );
};

const results = computed<ResultItem[]>(() => {
  const q = query.value.trim().toLowerCase();
  const hit = (s: string) => !q || s.toLowerCase().includes(q);
  const out: ResultItem[] = [];
  for (const c of commandItems.value) {
    if (hit(c.label) || hit(c.group)) {
      out.push({ id: `cmd-${c.id}`, label: c.label, group: c.group, hint: c.hint, run: c.run });
    }
  }
  for (const h of session.allHosts) {
    if (hit(h.name) || (h.address ? hit(h.address) : false)) {
      out.push({
        id: `host-${h.id}`,
        label: h.name,
        group: "主机",
        hint: h.address ?? h.shell ?? "",
        run: () => openHost(h.id),
      });
    }
  }
  for (const s of session.sessions) {
    if (hit(s.name)) {
      out.push({
        id: `session-${s.id}`,
        label: s.name,
        group: "会话",
        run: () => pane.openSessionTab({ id: s.id, name: s.name }),
      });
    }
  }
  // 历史只在有查询且存在活动终端时出现，避免空查询刷屏、也避免无终端时点了没反应
  if (q && pane.activeSessionId) {
    for (const e of history.search(q).slice(0, 6)) {
      out.push({
        id: `hist-${e.id}`,
        label: e.command,
        group: "历史",
        hint: "重执行",
        run: () => rerun(e.command),
      });
    }
  }
  return out.slice(0, 40);
});

watch(query, () => {
  activeIndex.value = 0;
});
watch(results, (next) => {
  if (activeIndex.value >= next.length) activeIndex.value = 0;
});

/** 下拉用 fixed 定位跟随胶囊；Teleport 到 body 后不受标题栏层叠上下文影响 */
function updatePop() {
  const el = boxEl.value;
  if (!el) return;
  const r = el.getBoundingClientRect();
  popStyle.value = {
    left: `${r.left}px`,
    top: `${r.bottom + 6}px`,
    width: `${Math.max(r.width, 260)}px`,
  };
}

/** mousedown 阶段记录焦点：点击非可聚焦控件会让浏览器先 blur，等到 click 只剩 body 了 */
function onCenterMouseDown() {
  if (!opened.value) restoreFocus = document.activeElement as HTMLElement | null;
}

function open() {
  if (opened.value) return;
  emit("activated");
  opened.value = true;
  query.value = "";
  activeIndex.value = 0;
  void history.ensureLoaded(); // 按需加载，启动期不读历史
  updatePop();
  schedule(); // 输入时暂停轮换
  void nextTick(() => inputEl.value?.focus());
}

/** Esc / 点击外部关闭时把焦点还给打开前的元素（通常是终端 IME），避免用户多点一次 */
function close(restore = true) {
  if (!opened.value) return;
  opened.value = false;
  query.value = "";
  activeIndex.value = 0;
  inputEl.value?.blur();
  tipVisible.value = true;
  schedule(); // 恢复轮换
  const el = restoreFocus;
  restoreFocus = null;
  if (restore) el?.focus();
}

function runItem(item: ResultItem) {
  const el = restoreFocus;
  close(false);
  item.run();
  // 打开搜索/历史面板的命令会自行聚焦其输入框；其它命令没有接管焦点时还给终端
  requestAnimationFrame(() => {
    const active = document.activeElement;
    if (!active || active === document.body) el?.focus();
  });
}

function scrollActive() {
  void nextTick(() => {
    popEl.value
      ?.querySelector(".cc-item.is-active")
      ?.scrollIntoView({ block: "nearest" });
  });
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === "Escape" || (e.altKey && e.key.toLowerCase() === "h")) {
    e.preventDefault();
    e.stopPropagation();
    close();
  } else if (e.key === "ArrowDown" || (e.altKey && e.key.toLowerCase() === "j")) {
    e.preventDefault();
    e.stopPropagation();
    if (results.value.length) {
      activeIndex.value = (activeIndex.value + 1) % results.value.length;
      scrollActive();
    }
  } else if (e.key === "ArrowUp" || (e.altKey && e.key.toLowerCase() === "k")) {
    e.preventDefault();
    e.stopPropagation();
    if (results.value.length) {
      activeIndex.value =
        (activeIndex.value - 1 + results.value.length) % results.value.length;
      scrollActive();
    }
  } else if (e.key === "Enter" || (e.altKey && e.key.toLowerCase() === "l")) {
    e.preventDefault();
    e.stopPropagation();
    const item = results.value[activeIndex.value];
    if (item) runItem(item);
  }
}

/** 捕获阶段判断「点在胶囊或下拉之外」；contains 判定避免移除 DOM 导致 click 落空 */
function onDocPointerDown(e: PointerEvent) {
  if (!opened.value) return;
  const t = e.target as Node;
  if (boxEl.value?.contains(t) || popEl.value?.contains(t)) return;
  close();
}

/** 全局快捷键：捕获阶段优先于终端/输入框的 keydown，使终端聚焦时也能呼出命令中心。
 * 与命令面板合并后，Ctrl+Shift+P 即展开本命令中心（标题栏搜索框），再次按下则收起。 */
const onGlobalKeydown = (e: KeyboardEvent) => {
  // 其它输入框（如搜索面板）聚焦时不抢 Ctrl+Shift+P；命令中心自身输入框可再按一次关闭
  if (isTypingTarget(e.target) && e.target !== inputEl.value) return;
  if (comboMatches(e, cfg.config.shortcuts.commandPalette)) {
    e.preventDefault();
    e.stopPropagation();
    opened.value ? close() : open();
  }
};

onMounted(() => {
  tip.value = nextTip();
  document.addEventListener("visibilitychange", onVisibilityChange);
  window.addEventListener("pointerdown", onDocPointerDown, true);
  window.addEventListener("keydown", onGlobalKeydown, true);
  window.addEventListener("resize", updatePop);
  // 胶囊宽度随窗口 / 侧栏变化，重新挑一次能完整放下的最长文案
  if (boxEl.value && typeof ResizeObserver !== "undefined") {
    resizeObserver = new ResizeObserver(() => {
      fitTipText();
      if (opened.value) updatePop();
    });
    resizeObserver.observe(boxEl.value);
  }
  if (document.fonts) void document.fonts.ready.then(() => fitTipText());
  schedule();
});

onUnmounted(() => {
  stopTimers();
  resizeObserver?.disconnect();
  document.removeEventListener("visibilitychange", onVisibilityChange);
  window.removeEventListener("pointerdown", onDocPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeydown, true);
  window.removeEventListener("resize", updatePop);
});
</script>

<template>
  <div class="tb-center" @dblclick.stop>
    <div
      ref="boxEl"
      class="cc-box"
      :class="{ 'is-open': opened }"
      :title="opened ? '' : tipTitle"
      @mousedown.stop="onCenterMouseDown"
      @click="open"
      @mouseenter="setHover(true)"
      @mouseleave="setHover(false)"
    >
      <span class="cc-icon" aria-hidden="true" />
      <div
        v-if="!opened && tip"
        class="cc-tip"
        :class="{ 'is-faded': !tipVisible }"
      >
        <span v-if="tip.provider !== 'MyTerm'" class="cc-provider">{{ tip.provider }}</span>
        <kbd class="cc-key">{{ tip.keys }}</kbd>
        <span ref="tipTextEl" class="cc-text">{{ shownText }}</span>
      </div>
      <input
        v-else
        ref="inputEl"
        v-model="query"
        class="cc-input"
        type="text"
        placeholder="搜索命令、主机、会话或历史…"
        spellcheck="false"
        autocomplete="off"
        @keydown.stop="onKeydown"
      />
    </div>

    <Teleport to="body">
      <div
        v-if="opened"
        ref="popEl"
        class="cc-pop"
        :style="popStyle"
        @mousedown.stop
        @dblclick.stop
      >
        <div
          v-for="(it, i) in results"
          :key="it.id"
          class="cc-item"
          :class="{ 'is-active': i === activeIndex }"
          @mouseenter="activeIndex = i"
          @click="runItem(it)"
        >
          <span class="cc-item-group">{{ it.group }}</span>
          <span class="cc-item-label">{{ it.label }}</span>
          <span v-if="it.hint" class="cc-item-hint">{{ it.hint }}</span>
        </div>
        <div v-if="!results.length" class="cc-empty">
          没有匹配的命令、主机、会话或历史
        </div>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
/* 搜索框相对整条标题栏绝对居中：与左右两侧控件宽度解耦。
   原 flex:1 只在 left/right 之间的剩余空间居中，左侧菜单收敛后左右宽度不等会跟着偏。
   .titlebar 是 position:relative，故 left:50% + translateX(-50%) 即窗口正中；
   空白区域仍放行 mousedown 冒泡以支持拖拽（见组件顶部说明）。 */
.tb-center {
  position: absolute;
  left: 50%;
  transform: translateX(-50%);
  width: 38vw;
  display: flex;
  justify-content: center;
}

.cc-box {
  width: 100%;
  /* 约 1/3 ~ 2/5 屏宽，跟随窗口等比缩放，不再钉死在固定像素；
     窄窗口时由 width:100% 收敛到 .tb-center 的可用宽度，
     左右菜单 / 窗口按钮保持自己原本的尺寸，不会被挤压 */
  max-width: 38vw;
  min-width: 0;
  /* 随标题栏收窄（40→32px）从 26px 缩到 22px，保留上下各 5px 余量 */
  height: 22px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--bg-elevated);
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: text;
  user-select: none;
  transition: border-color 160ms ease, background 160ms ease;
}
.cc-box:hover {
  border-color: var(--fg-subtle);
}
.cc-box.is-open {
  border-color: var(--accent);
  background: var(--bg-panel);
}

/* 纯 CSS 放大镜，避免依赖图标字体 */
.cc-icon {
  flex: none;
  position: relative;
  width: 9px;
  height: 9px;
  border: 1.5px solid currentColor;
  border-radius: 50%;
}
.cc-icon::after {
  content: "";
  position: absolute;
  right: -4px;
  bottom: -3px;
  width: 5px;
  height: 1.5px;
  background: currentColor;
  transform: rotate(45deg);
}

.cc-tip {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  white-space: nowrap;
  overflow: hidden;
  opacity: 1;
  transition: opacity 240ms ease;
}
.cc-tip.is-faded {
  opacity: 0;
}
.cc-provider {
  flex: none;
  padding: 0 5px;
  border: 1px solid var(--border);
  border-radius: 3px;
  background: var(--bg-panel);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 3px);
}
.cc-key {
  flex: none;
  padding: 0 3px;
  border: 1px solid var(--border);
  border-radius: 3px;
  background: var(--bg-panel);
  font: inherit;
  font-family: var(--nerd-font);
  line-height: 14px;
}
.cc-text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cc-input {
  flex: 1;
  min-width: 0;
  height: 100%;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--fg);
  font: inherit;
  user-select: text;
}
.cc-input::placeholder {
  color: var(--fg-subtle);
}

.cc-pop {
  position: fixed;
  z-index: 900;
  max-height: min(60vh, 380px);
  overflow-y: auto;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 8px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
}
.cc-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: 4px;
  color: var(--fg);
  font-size: var(--ui-font-size);
  white-space: nowrap;
  cursor: pointer;
}
.cc-item.is-active {
  background: var(--accent-soft);
}
.cc-item-group {
  flex: none;
  min-width: 34px;
  color: var(--fg-subtle);
  font-size: calc(var(--ui-font-size) - 2px);
}
.cc-item-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}
.cc-item-hint {
  flex: none;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
.cc-empty {
  padding: 12px;
  color: var(--fg-dim);
  font-size: var(--ui-font-size);
  text-align: center;
}

@media (max-width: 600px) {
  .tb-center {
    display: none;
  }
}
@media (prefers-reduced-motion: reduce) {
  .cc-box,
  .cc-tip {
    transition: none;
  }
}
</style>
