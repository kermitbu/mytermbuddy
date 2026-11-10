<script setup lang="ts">
/**
 * StatusBar —— 窗体底部状态栏（VSCode 风格）
 *
 * 显示辅助信息：字符编码、界面语言、当前活动会话、已连接主机数、群发状态等。
 * 字符编码取自 Rust `session-list` 推送的会话元数据（后端按 shell 启动参数确定），
 * 不是前端写死的默认值；界面语言为当前固定显示值。
 */
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useConfigStore } from "../stores/configStore";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import { buildStatusTips, shuffleTips, type StatusTip } from "../statusTips";

const pane = usePaneStore();
const session = useSessionStore();
const cfg = useConfigStore();

/** 当前活动具体会话的展示名（群发会话 / 无会话时为「无」） */
const activeSessionName = computed(() => {
  const id = pane.activeSessionId;
  if (!id) return "无";
  return session.sessions.find((s) => s.id === id)?.name ?? id;
});

/**
 * 当前活动会话的真实字节流编码。
 * CMD 会话启动时后端执行 chcp 65001，显示「UTF-8 · CP65001」；其余会话显示编码名；
 * 群发会话 / 无会话 / 尚未收到 session-list 时显示「—」，避免把默认值误报成真实值。
 */
const activeEncoding = computed(() => {
  const id = pane.activeSessionId;
  if (!id || pane.activeTabIsBroadcast) return "—";
  const s = session.sessions.find((x) => x.id === id);
  if (!s?.encoding) return "—";
  return s.codePage ? `${s.encoding} · CP${s.codePage}` : s.encoding;
});

/** 是否处于群发会话（活动会话名标注「群发」语境） */
const inBroadcast = computed(() => pane.activeTabIsBroadcast);

/** ===== 快捷键弱提示 =====
 * 不用持续滚动的跑马灯：状态栏只有 24px 高，滚动文字反而更抢注意力、也更难读。
 * 改为一条提示静置数分钟，切换时短促淡出淡入；间隔带随机抖动，避免机械感。
 */
/** 当前会话是否属于 bash 类；CMD / PowerShell / 尚未打开终端时不显示 readline 提示 */
const bashFriendly = computed(() => {
  const id = pane.activeSessionId;
  if (!id) return false;
  const hostId = session.sessions.find((s) => s.id === id)?.hostId ?? "";
  if (hostId.startsWith("local-")) return /(gitbash|bash|wsl)/i.test(hostId);
  return true; // SSH 等远端默认按 bash/readline 处理
});

/** 提示池随快捷键配置与活动会话变化重建（用户改键后提示立即跟着变） */
const pool = computed(() => buildStatusTips(cfg.config.shortcuts, bashFriendly.value));

const tip = ref<StatusTip | null>(null);
const tipVisible = ref(true);
const tipTitle = computed(() => {
  const t = tip.value;
  if (!t) return "";
  return `${t.source} · ${t.scene}｜${t.detail ?? t.text}｜悬停暂停轮换，点击换一条`;
});

/** 停留 2.5~4.5 分钟（随机），淡出/淡入 240ms */
const HOLD_MIN_MS = 150_000;
const HOLD_JITTER_MS = 120_000;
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

/** 洗牌后逐条播放，一轮内每条恰好出现一次；播完重新洗牌，避免连续重复 */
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
  timer = window.setTimeout(rotate, HOLD_MIN_MS + Math.random() * HOLD_JITTER_MS);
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

/** 悬停暂停并立即恢复可见，方便把当前这条读完；点击可手动换一条 */
function setHover(v: boolean) {
  hoverPaused = v;
  if (v) tipVisible.value = true;
  schedule();
}

function onVisibilityChange() {
  pageHidden = document.visibilityState === "hidden";
  schedule();
}

/** 配置从后端 hydrate 完成、或切换会话 shell 后，池会重建；失效的当前条立即替换 */
watch(pool, (next) => {
  const current = tip.value;
  queue = [];
  queueIndex = 0;
  if (
    !current ||
    !next.some((t) => t.keys === current.keys && t.source === current.source)
  ) {
    tip.value = nextTip();
  }
  schedule();
});

onMounted(() => {
  tip.value = nextTip();
  document.addEventListener("visibilitychange", onVisibilityChange);
  schedule();
});

onUnmounted(() => {
  stopTimers();
  document.removeEventListener("visibilitychange", onVisibilityChange);
});
</script>

<template>
  <footer class="status-bar">
    <div class="sb-left">
      <span class="sb-item">编码 <b>{{ activeEncoding }}</b></span>
      <span class="sb-sep" />
      <span class="sb-item">语言 <b>简体中文</b></span>
      <span class="sb-sep" />
      <span class="sb-item">活动会话 <b>{{ activeSessionName }}</b></span>
    </div>
    <div
      v-if="tip"
      class="sb-tip"
      :class="{ 'is-faded': !tipVisible }"
      :title="tipTitle"
      @mouseenter="setHover(true)"
      @mouseleave="setHover(false)"
      @click="rotate()"
    >
      <span class="sb-tip-source">{{ tip.source }}</span>
      <kbd class="sb-tip-key">{{ tip.keys }}</kbd>
      <span class="sb-tip-text">{{ tip.text }}</span>
    </div>
    <div class="sb-right">
      <span class="sb-item" :class="{ 'sb-on': inBroadcast }">
        群发 {{ inBroadcast ? "进行中" : "未启用" }}
      </span>
      <span class="sb-sep" />
      <span class="sb-item">已连接主机 <b>{{ session.connectedHostList.length }}</b></span>
    </div>
  </footer>
</template>

<style scoped>
.status-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  min-height: 24px;
  flex-shrink: 0;
  padding: 0 12px;
  background: var(--bg-panel);
  border-top: 1px solid var(--border);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  user-select: none;
}

.sb-left,
.sb-right {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
}

.sb-item {
  white-space: nowrap;
}

.sb-item b {
  color: var(--fg);
  font-weight: 600;
}

.sb-sep {
  width: 1px;
  height: 12px;
  background: var(--border);
}

/* 群发进行中：高亮提示 */
.sb-item.sb-on {
  color: var(--warning);
}
.sb-item.sb-on b {
  color: var(--warning);
}

/* 快捷键弱提示：占据左右两块之间的剩余空间，不挤压原有信息 */
.sb-tip {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 0 14px;
  overflow: hidden;
  white-space: nowrap;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  opacity: 1;
  transition: opacity 240ms ease, color 160ms ease;
  cursor: pointer;
}
.sb-tip.is-faded {
  opacity: 0;
}
.sb-tip:hover {
  color: var(--fg-muted);
}
.sb-tip-source {
  flex: none;
  color: var(--fg-subtle);
}
.sb-tip-key {
  flex: none;
  padding: 0 4px;
  border: 1px solid var(--border);
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font: inherit;
  font-family: var(--nerd-font);
  line-height: 15px;
}
.sb-tip-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}
/* 窄窗口优先保留编码 / 会话 / 连接数等确定信息 */
@media (max-width: 640px) {
  .sb-tip {
    display: none;
  }
}
@media (prefers-reduced-motion: reduce) {
  .sb-tip {
    transition: none;
  }
}
</style>
