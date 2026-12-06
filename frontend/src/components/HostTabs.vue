<script setup lang="ts">
/**
 * HostTabs —— 标题栏「主机标签页」（浏览器式）
 *
 * 职责：
 * - 把所有已开终端按主机归组，一个主机一个标签；群发视图 / 无法解析主机的标签各自成组；
 * - 点击标签切回该主机最近激活的会话（paneStore.activateHost）；
 * - × 关闭该主机下全部会话（前端标签 + 后端 PTY）；
 * - 标签溢出时左右两端出现滚动箭头，滚轮可横向滚动；激活标签自动滚入可视区。
 *
 * 交互注意：单个标签 @mousedown.stop，避免触发标题栏的窗口拖拽；
 * 标签条的空白区域仍放行冒泡，保证窗口可以拖动。
 */
import { nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { usePaneStore, BROADCAST_HOST_KEY, OTHER_HOST_KEY, type HostTabGroup } from "../stores/paneStore";
import { useSessionStore, type Host } from "../stores/sessionStore";
import { glyphColor, hostGlyph, hostGlyphColor, NERD, nf } from "../theme/nerdIcons";

const pane = usePaneStore();
const session = useSessionStore();

/** 分组对应的主机配置（群发/未知分组没有 Host） */
const groupHost = (g: HostTabGroup): Host | null =>
  g.hostId ? (session.findHostById(g.hostId) ?? null) : null;

/** 标签文案：主机名；群发用其唯一标签标题；未知归入「其他」 */
const groupLabel = (g: HostTabGroup): string => {
  if (g.key === BROADCAST_HOST_KEY) return g.tabs[0]?.tab.title ?? "群发";
  if (g.key === OTHER_HOST_KEY) return "其他";
  const host = groupHost(g);
  if (host?.name) return host.name;
  // 主机配置尚未同步时退回标签标题（去掉「序号. 」前缀）
  return (g.tabs[0]?.tab.title ?? "终端").replace(/^\d+\.\s*/, "");
};

/** 图标：群发喇叭；其余沿用主机品牌图标（与侧栏、pane 标签一致） */
const groupGlyph = (g: HostTabGroup): number => {
  if (g.key === BROADCAST_HOST_KEY) return NERD.bullhorn;
  const host = groupHost(g);
  return host ? hostGlyph(host) : hostGlyph(g.tabs[0]?.tab ?? {});
};

const groupIconColor = (g: HostTabGroup): string => {
  if (g.key === BROADCAST_HOST_KEY) return glyphColor(NERD.bullhorn);
  const host = groupHost(g);
  return host ? hostGlyphColor(host) : glyphColor(groupGlyph(g));
};

const groupTitle = (g: HostTabGroup): string =>
  `${groupLabel(g)} · ${g.tabs.length} 个会话\n点击切换；× 关闭该主机下全部会话`;

// ========== 标签条横向滚动 ==========
const stripEl = ref<HTMLElement | null>(null);
const hasOverflow = ref(false);
const canScrollLeft = ref(false);
const canScrollRight = ref(false);
const SCROLL_STEP = 180;

const updateHints = () => {
  const el = stripEl.value;
  if (!el) return;
  const max = el.scrollWidth - el.clientWidth;
  hasOverflow.value = max > 1;
  canScrollLeft.value = el.scrollLeft > 1;
  canScrollRight.value = max > 1 && el.scrollLeft < max - 1;
};

const scrollBy = (dir: -1 | 1) => {
  stripEl.value?.scrollBy({ left: dir * SCROLL_STEP, behavior: "smooth" });
};

/** 垂直滚轮转横向（有溢出时才拦截，避免吞掉无意义的滚轮） */
const onWheel = (e: WheelEvent) => {
  const el = stripEl.value;
  if (!el || el.scrollWidth - el.clientWidth <= 1) return;
  if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
  if (!e.deltaY) return;
  e.preventDefault();
  const factor = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? el.clientWidth : 1;
  el.scrollLeft += e.deltaY * factor;
};

/** 激活主机标签滚入可视区：只做最小幅度滚动，已可见时不动 */
const revealActive = () => {
  const el = stripEl.value;
  const active = el?.querySelector<HTMLElement>(".ht-tab.is-active");
  if (!el || !active) return;
  const barRect = el.getBoundingClientRect();
  const tabRect = active.getBoundingClientRect();
  const EDGE = 4;
  if (tabRect.left < barRect.left + EDGE) {
    el.scrollLeft -= barRect.left + EDGE - tabRect.left;
  } else if (tabRect.right > barRect.right - EDGE) {
    el.scrollLeft += tabRect.right - (barRect.right - EDGE);
  }
};

let resizeObserver: ResizeObserver | null = null;
onMounted(() => {
  if (typeof ResizeObserver !== "undefined" && stripEl.value) {
    resizeObserver = new ResizeObserver(updateHints);
    resizeObserver.observe(stripEl.value);
  }
  nextTick(updateHints);
});
onUnmounted(() => {
  resizeObserver?.disconnect();
  resizeObserver = null;
});

// 分组增删 / 标题变化 → 重新判断溢出；激活主机变化 → 自动滚入可视区
watch(
  () =>
    pane.hostTabGroups
      .map((g) => `${g.key}:${g.tabs.length}:${groupLabel(g)}`)
      .join("|"),
  () => nextTick(updateHints),
);
watch(
  () => pane.activeHostKey,
  () => nextTick(revealActive),
  { immediate: true },
);
</script>

<template>
  <div class="host-tabs">
    <template v-if="hasOverflow">
      <button class="ht-arrow is-left" :disabled="!canScrollLeft" title="向左滚动" @mousedown.stop @click="scrollBy(-1)">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M10 3 L5 8 L10 13" /></svg>
      </button>
    </template>

    <div ref="stripEl" class="ht-strip" role="tablist" @scroll="updateHints" @wheel="onWheel">
      <div
        v-for="g in pane.hostTabGroups"
        :key="g.key"
        class="ht-tab"
        :class="{ 'is-active': g.key === pane.activeHostKey }"
        role="tab"
        :aria-selected="g.key === pane.activeHostKey"
        :title="groupTitle(g)"
        @mousedown.stop
        @dblclick.stop
        @click="pane.activateHost(g.key)"
      >
        <span class="ht-ico" :style="{ color: groupIconColor(g) }">{{ nf(groupGlyph(g)) }}</span>
        <span class="ht-title">{{ groupLabel(g) }}</span>
        <span v-if="g.tabs.length > 1" class="ht-count">{{ g.tabs.length }}</span>
        <span
          class="ht-close"
          title="关闭该主机下全部会话"
          @mousedown.stop
          @dblclick.stop
          @click.stop="pane.closeHostGroup(g.key)"
        >×</span>
      </div>
    </div>

    <template v-if="hasOverflow">
      <button class="ht-arrow is-right" :disabled="!canScrollRight" title="向右滚动" @mousedown.stop @click="scrollBy(1)">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M6 3 L11 8 L6 13" /></svg>
      </button>
    </template>
  </div>
</template>

<style scoped>
.host-tabs {
  flex: 1;
  min-width: 0;
  /* 标题栏是 align-items:center：显式拉伸，让标签铺满整条标题栏高度 */
  align-self: stretch;
  display: flex;
  align-items: stretch;
  overflow: hidden;
  /* 与左侧 logo、右侧布局/窗口按钮留出呼吸间距 */
  margin: 0 6px 0 4px;
}

.ht-strip {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  align-items: stretch;
  gap: 2px;
  overflow-x: auto;
  /* 标签条自身不显示滚动条：由滚轮 / 左右箭头驱动 */
  scrollbar-width: none;
}
.ht-strip::-webkit-scrollbar {
  height: 0;
  width: 0;
}
.ht-strip::-webkit-scrollbar-button {
  display: none;
}

/* 单个主机标签：浏览器式，底部强调线表示激活 */
.ht-tab {
  position: relative;
  display: flex;
  align-items: center;
  gap: 6px;
  max-width: 190px;
  padding: 0 6px 0 10px;
  color: var(--fg-muted);
  border-radius: 6px 6px 0 0;
  cursor: default;
  user-select: none;
  white-space: nowrap;
  transition: background-color 0.12s ease, color 0.12s ease;
}
.ht-tab:hover {
  background: color-mix(in srgb, var(--fg) 8%, transparent);
  color: var(--fg);
}
.ht-tab.is-active {
  background: var(--bg-base);
  color: var(--fg);
}
/* 激活态底部强调线（贴标题栏底边） */
.ht-tab.is-active::after {
  content: "";
  position: absolute;
  left: 8px;
  right: 8px;
  bottom: 0;
  height: 2px;
  border-radius: 2px 2px 0 0;
  background: var(--accent);
}

.ht-ico {
  flex: none;
  font-family: var(--nerd-font);
  font-size: var(--ui-font-size);
  line-height: 1;
}

.ht-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: calc(var(--ui-font-size) - 1px);
}

/* 会话数徽标：同一主机开了多个终端时提示数量 */
.ht-count {
  flex: none;
  min-width: 15px;
  padding: 0 4px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--fg) 12%, transparent);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 4px);
  line-height: 15px;
  text-align: center;
}

.ht-close {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  border-radius: 4px;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) + 1px);
  line-height: 1;
  opacity: 0;
  transition: opacity 0.12s ease, background-color 0.12s ease;
}
.ht-tab:hover .ht-close,
.ht-tab.is-active .ht-close {
  opacity: 1;
}
.ht-close:hover {
  background: var(--border-strong);
  color: var(--fg);
}

/* 左右滚动箭头：仅在溢出时出现，到边界禁用而非隐藏 */
.ht-arrow {
  flex-shrink: 0;
  width: 18px;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--fg-muted);
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: default;
  user-select: none;
}
.ht-arrow svg {
  width: 12px;
  height: 12px;
}
.ht-arrow svg path {
  fill: none;
  stroke: currentColor;
  stroke-width: 1.5;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.ht-arrow:hover {
  color: var(--fg);
}
.ht-arrow:disabled,
.ht-arrow:disabled:hover {
  color: var(--fg-subtle);
}
</style>
