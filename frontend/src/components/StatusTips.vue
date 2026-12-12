<script setup lang="ts">
/**
 * StatusTips —— 底部状态栏的轮换快捷键提示
 *
 * 从原标题栏命令中心迁移而来：静置时每 30 秒轮换一条 MyTerm / 当前 shell 的快捷键提示，
 * 悬停暂停。纯展示：不接收点击（命令中心仍由快捷键打开），整条提示在状态栏中间居中。
 *
 * 文案按状态栏实际可用宽度选择「能完整放下的最长一条」，避免被省略号截断。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useConfigStore } from "../stores/configStore";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import { t } from "../lib/i18n";
import {
  buildStatusTips,
  buildTipQueue,
  isSecondaryTip,
  normalizeShell,
  resolveTip,
  tipTextCandidates,
  type ShellKind,
  type StatusTip,
} from "../lib/statusTips";

const cfg = useConfigStore();
const pane = usePaneStore();
const session = useSessionStore();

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
/** 当前提示按当前语言解析后的文案（切换语言后自动刷新） */
const tipView = computed(() => (tip.value ? resolveTip(tip.value) : null));
const tipVisible = ref(true);
const tipTitle = computed(() => {
  const view = tipView.value;
  if (!view) return "";
  return t("tips.tooltip", {
    provider: view.provider,
    scene: view.scene,
    text: view.detail ?? view.long ?? view.text,
  });
});

const tipTextEl = ref<HTMLElement | null>(null);
const rootEl = ref<HTMLElement | null>(null);
const shownText = ref("");
let measureCtx: CanvasRenderingContext2D | null | undefined;
let resizeObserver: ResizeObserver | undefined;

/** 按实际可用宽度挑「能完整放下的最长文案」：尽量占满，又不溢出被截断 */
function fitTipText() {
  const el = tipTextEl.value;
  const root = rootEl.value;
  const view = tipView.value;
  if (!el || !root || !view) return;
  if (measureCtx === undefined) {
    measureCtx = document.createElement("canvas").getContext("2d");
  }
  const ctx = measureCtx;
  const candidates = tipTextCandidates(view);
  if (!ctx) {
    shownText.value = candidates[0] ?? view.text;
    return;
  }
  const cs = getComputedStyle(el);
  ctx.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
  // 整条提示居中后文本元素不再占满剩余宽度，可用宽度改为「容器宽 - 其余元素宽 - 间距」
  const children = Array.from(root.children) as HTMLElement[];
  const siblings = children.filter((c) => c !== el);
  const used =
    siblings.reduce((sum, c) => sum + c.getBoundingClientRect().width, 0) +
    6 * Math.max(0, children.length - 1);
  const avail = Math.max(0, root.clientWidth - 8 - used);
  shownText.value =
    candidates.find((s) => ctx.measureText(s).width <= avail) ??
    candidates[candidates.length - 1] ??
    view.text;
}

watch(tipView, (view) => {
  // 先给一个完整文案，避免首帧空白；下一帧再按实际宽度精调
  if (view) shownText.value = tipTextCandidates(view)[0] ?? view.text;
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

const paused = () => hoverPaused || pageHidden;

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

/** 按权重构造队列后逐条播放：bash / MyTerm 为主，cmd / powershell 频率更低，播完重建 */
function nextTip(): StatusTip | null {
  if (!pool.value.length) return null;
  if (!queue.length || queueIndex >= queue.length) {
    queue = buildTipQueue(pool.value);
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
    !next.some((p) => p.keys === current.keys && p.provider === current.provider)
  ) {
    tip.value = nextTip();
  }
  schedule();
});

onMounted(() => {
  tip.value = nextTip();
  document.addEventListener("visibilitychange", onVisibilityChange);
  // 状态栏宽度随窗口 / 侧栏变化，重新挑一次能完整放下的最长文案
  if (rootEl.value && typeof ResizeObserver !== "undefined") {
    resizeObserver = new ResizeObserver(fitTipText);
    resizeObserver.observe(rootEl.value);
  }
  if (document.fonts) void document.fonts.ready.then(() => fitTipText());
  schedule();
});

onUnmounted(() => {
  stopTimers();
  resizeObserver?.disconnect();
  document.removeEventListener("visibilitychange", onVisibilityChange);
});
</script>

<template>
  <div
    ref="rootEl"
    class="sb-tip"
    :title="tipTitle"
    @mouseenter="setHover(true)"
    @mouseleave="setHover(false)"
  >
    <template v-if="tipView">
      <span
        v-if="tipView.provider !== 'MyTerm'"
        class="sb-tip-provider"
        :class="{ 'is-secondary': isSecondaryTip(tipView) }"
        >{{ tipView.provider }}</span
      >
      <kbd
        class="sb-tip-key"
        :class="{ 'is-faded': !tipVisible, 'is-secondary': isSecondaryTip(tipView) }"
        >{{ tipView.keys }}</kbd
      >
      <span
        ref="tipTextEl"
        class="sb-tip-text"
        :class="{ 'is-faded': !tipVisible, 'is-secondary': isSecondaryTip(tipView) }"
        >{{ shownText }}</span
      >
    </template>
  </div>
</template>

<style scoped>
/* 状态栏中间的弱提示：纯展示、不可点击，整条在状态栏里居中（过长时省略） */
.sb-tip {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 0 4px;
  white-space: nowrap;
  overflow: hidden;
}

.sb-tip-provider {
  flex: none;
  padding: 0 4px;
  border: 1px solid var(--border);
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 4px);
  line-height: 13px;
}

.sb-tip-key {
  flex: none;
  padding: 0 3px;
  border: 1px solid var(--border);
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font: inherit;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 13px;
}

.sb-tip-text {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--fg-dim);
}

.sb-tip-key,
.sb-tip-text {
  opacity: 1;
  transition: opacity 240ms ease;
}
.sb-tip-key.is-faded,
.sb-tip-text.is-faded {
  opacity: 0;
}

/* 次要提示（PowerShell / CMD）视觉弱化：降低色阶，与 bash / MyTerm 主提示拉开层次 */
.sb-tip-provider.is-secondary {
  color: var(--fg-dim);
  border-color: var(--border);
}
.sb-tip-key.is-secondary,
.sb-tip-text.is-secondary {
  color: var(--fg-dim);
}
.sb-tip-text.is-secondary {
  opacity: 0.72;
}

@media (prefers-reduced-motion: reduce) {
  .sb-tip-key,
  .sb-tip-text {
    transition: none;
  }
}
</style>
