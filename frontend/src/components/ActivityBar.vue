<script setup lang="ts">
/**
 * Activity Bar —— 左侧大 icon 栏（VSCode 风格）
 *
 * 职责：
 * - 显示 7 个固定面板的 icon
 * - 点击切换该面板在其 dockSide 的 active 状态（VSCode 独占模式）
 * - 拖拽 icon 到另一栏 → 改变该面板的 dockSide
 * - 激活态区分：当前正在显示的面板图标加圆角方框底色并染强调色（VSCode 风格），
 *   其余图标降为次要前景色；侧栏收起 / 主区切到别的 tab 时高亮随之消失
 * - 交互反馈：hover 图标轻微放大并提亮；点击播放一次缩放回弹脉冲（pulsing）

 * 性能注意：
 * - Activity Bar 是纯静态列表（7 个 icon 固定），不依赖深层 watch
 * - 拖拽事件用 Pointer Events（统一鼠标/触控板/触屏）
 */
import { nextTick, onMounted, onUnmounted, ref } from "vue";
import { usePanelStore, PANEL_SHORTCUTS, type Panel, type PanelId } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import { useConfigStore } from "../stores/configStore";
import { splitCombos, normalizeCombo } from "../lib/shortcuts";
import { getPanelIconSvg } from "./icons";
import { t } from "../lib/i18n";

const store = usePanelStore();
const pane = usePaneStore();
const cfg = useConfigStore();

/** 图标是否禁用：与 panelStore.isPanelEnabled 同一规则（store 内也会拦截 selectPanel） */
const isPanelDisabled = (id: PanelId): boolean => !store.isPanelEnabled(id);

/** 主区标签页型面板 id → 主区 tab 种类：这类面板「是否正在显示」由主区当前 tab 决定，
 *  不看 panel.active（panel.active 只描述侧栏独占面板） */
const TAB_KIND: Partial<Record<PanelId, string>> = {
  settings: "settings",
  feedback: "feedback",
  "dir-compare": "dir-compare",
};

/**
 * 图标是否处于激活态（渲染圆角方框底色 + 强调色）：
 * - 侧栏面板：自身 active、未被隐藏，且所在栏当前可见；页面型标签占满主区时两侧栏收起，
 *   此时不高亮，保证「图标高亮」与「界面真的显示着该面板」严格一致
 * - 主区标签页型面板（设置 / 反馈 / 文件穿梭）：主区当前 tab 就是该页面
 * 侧栏为独占模式（同侧最多一个 active），因此同侧最多一个图标高亮。
 */
const isPanelActive = (panel: Panel): boolean => {
  if (panel.openIn === "tab") return pane.activeTabKind === TAB_KIND[panel.id];
  if (!panel.active || store.hiddenIds.has(panel.id)) return false;
  return panel.dockSide === "left" ? store.showLeftSidebar : store.showRightSidebar;
};

/** 禁用原因（tooltip）：资源监控跟随活动终端（本地/SSH 均可），需先有终端；其余按主区内容提示 */
const panelDisabledReason = (id: PanelId): string | null => {
  if (!isPanelDisabled(id)) return null;
  if (id === "resource-monitor") {
    return t("activityBar.needTerminalForMonitor");
  }
  return pane.activeTabKind === "settings" || pane.activeTabKind === "feedback"
    ? t("activityBar.needTerminalFromSettings")
    : t("activityBar.needTerminal");
};

/**
 * 面板快捷键提示：settings 走可配置 openSettings，其余为固定映射。
 * 配置值可能含多组组合（逗号分隔）与 `Comma` 键名，这里只取首个组合并还原成 ","，
 * 保证 tooltip 展示的键位与实际生效的那一组一致。
 */
const panelShortcut = (id: PanelId): string | undefined => {
  const raw = id === "settings" ? cfg.config.shortcuts.openSettings : PANEL_SHORTCUTS[id];
  if (!raw) return undefined;
  return normalizeCombo(splitCombos(raw)[0] ?? "").replace(/\bComma\b/g, ",") || undefined;
};

/** tooltip 文案：禁用时显示原因，否则显示「标题（快捷键）」，让用户能发现快捷键绑定 */
const panelTitle = (panel: Panel): string => {
  const reason = panelDisabledReason(panel.id);
  const base = reason ?? t(`panel.${panel.id}.title`);
  const shortcut = panelShortcut(panel.id);
  return shortcut ? t("activityBar.tooltip", { name: base, shortcut }) : base;
};

/** 拖拽状态：dragging 表示正在拖，didDrag 表示拖拽中发生过移动（用于区分点击） */
const dragging = ref(false);
const didDrag = ref(false);
const dragPanelId = ref<string | null>(null);

/** 拖拽起点（用于区分点击与拖拽：移动超过阈值才算拖拽） */
let dragStartX = 0;
let dragStartY = 0;
const DRAG_THRESHOLD = 4;

/** 开始拖拽 icon（Pointer Events 统一输入） */
const onIconPointerDown = (e: PointerEvent, panel: Panel) => {
  dragging.value = true;
  didDrag.value = false;
  dragStartX = e.clientX;
  dragStartY = e.clientY;
  dragPanelId.value = panel.id;
  (e.target as HTMLElement).setPointerCapture(e.pointerId);
  // 注意：不在 pointerdown 广播 dock-drag-start，避免纯点击时闪 ghost；
  // 真正移动超过阈值后由 onIconPointerMove 广播起点 + 后续坐标。
};

/** 拖拽中：超过阈值才视为拖拽，广播起/坐标，由 App.vue 渲染 ghost 并高亮目标栏 */
const onIconPointerMove = (e: PointerEvent) => {
  if (!dragging.value) return;
  if (
    Math.abs(e.clientX - dragStartX) < DRAG_THRESHOLD &&
    Math.abs(e.clientY - dragStartY) < DRAG_THRESHOLD
  )
    return; // 阈值内视为点击，不进入拖拽
  if (!didDrag.value) {
    didDrag.value = true;
    window.dispatchEvent(
      new CustomEvent("dock-drag-start", {
        detail: { x: dragStartX, y: dragStartY, panelId: dragPanelId.value },
      }),
    );
  }
  window.dispatchEvent(
    new CustomEvent("dock-drag-move", {
      detail: { x: e.clientX, y: e.clientY, panelId: dragPanelId.value },
    }),
  );
};

/** 拖拽结束：仅真正拖拽（didDrag）才改 dockSide；单纯点击只走 onIconClick 的 selectPanel */
const onIconPointerUp = (e: PointerEvent, panel: Panel) => {
  if (!dragging.value) return;
  dragging.value = false;
  if (didDrag.value) store.dockPanelByX(panel.id, e.clientX);
  window.dispatchEvent(new CustomEvent("dock-drag-end"));
  dragPanelId.value = null;
};

/** 拖拽取消（pointercancel / 捕获丢失）：清理状态与 ghost，不改动 dockSide */
const onIconPointerCancel = () => {
  if (!dragging.value) return;
  dragging.value = false;
  const wasDragging = didDrag.value;
  didDrag.value = false;
  dragPanelId.value = null;
  if (wasDragging) window.dispatchEvent(new CustomEvent("dock-drag-cancel"));
};

/** 点击 icon：切换 active 状态；若刚发生过拖拽则不触发（避免拖拽结束误选中） */
const onIconClick = (panel: Panel) => {
  if (didDrag.value) {
    didDrag.value = false;
    return;
  }
  // 无对应主区内容的面板点击无效（图标已灰显，这里再兜底一次）
  if (isPanelDisabled(panel.id)) return;
  store.selectPanel(panel.id);
  // 点击脉冲反馈（不依赖持久选中态）：短暂给该 icon 加 pulsing 类，动画结束后清除
  pulseId.value = panel.id;
  setTimeout(() => {
    if (pulseId.value === panel.id) pulseId.value = null;
  }, 220);
};

/** 当前正在播放点击脉冲动画的 icon（null = 无），用于轻量点击反馈 */
const pulseId = ref<string | null>(null);

// ========== dock 右键菜单：切换停靠侧（靠左 / 靠右） ==========

/** 菜单状态：菜单左上角屏幕坐标（null=关闭） */
const barMenu = ref<{ x: number; y: number } | null>(null);
/** 菜单 DOM 引用：用于区分「点在菜单内部」还是「点在菜单外」 */
const menuEl = ref<HTMLElement | null>(null);

/** 右键 dock 空白处打开菜单（icon 上不响应，避免和图标交互抢事件）。
 *  Teleport 到 body 定位，渲染后按视口边界回收坐标，避免靠窗边时被裁掉。 */
const onBarContextMenu = (e: MouseEvent) => {
  if ((e.target as HTMLElement).closest(".activity-icon")) return;
  e.preventDefault();
  barMenu.value = { x: e.clientX, y: e.clientY };
  void nextTick(() => {
    const el = menuEl.value;
    if (!el || !barMenu.value) return;
    const rect = el.getBoundingClientRect();
    barMenu.value.x = Math.max(8, Math.min(barMenu.value.x, window.innerWidth - rect.width - 8));
    barMenu.value.y = Math.max(8, Math.min(barMenu.value.y, window.innerHeight - rect.height - 8));
  });
};

const closeBarMenu = () => {
  barMenu.value = null;
};

/** 选择停靠侧：写回 panelStore（随布局持久化到 mytermbuddy.db），随后关闭菜单 */
const pickDockSide = (side: "left" | "right") => {
  store.setActivityBarSide(side);
  closeBarMenu();
};

/** 点击菜单外 / 按 Esc 关闭（捕获阶段，先于 icon 点击；点在菜单内不关闭，否则 click 落空） */
const onGlobalPointerDown = (e: PointerEvent) => {
  if (menuEl.value && e.target instanceof Node && menuEl.value.contains(e.target)) return;
  closeBarMenu();
};
const onGlobalKeyDown = (e: KeyboardEvent) => {
  if (e.key === "Escape") closeBarMenu();
};
onMounted(() => {
  window.addEventListener("pointerdown", onGlobalPointerDown, true);
  window.addEventListener("keydown", onGlobalKeyDown);
});
onUnmounted(() => {
  window.removeEventListener("pointerdown", onGlobalPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeyDown);
});
</script>

<template>
  <div class="activity-bar" @contextmenu.prevent="onBarContextMenu">
    <div
      v-for="panel in store.panels"
      :key="panel.id"
      class="activity-icon"
      :class="{
        hidden: store.hiddenIds.has(panel.id),
        active: isPanelActive(panel),
        dragging: dragging && dragPanelId === panel.id,
        pulsing: pulseId === panel.id,
        disabled: isPanelDisabled(panel.id),
      }"
      :title="panelTitle(panel)"
      @pointerdown="onIconPointerDown($event, panel)"
      @pointermove="onIconPointerMove"
      @pointerup="onIconPointerUp($event, panel)"
      @pointercancel="onIconPointerCancel"
      @lostpointercapture="onIconPointerCancel"
      @click="onIconClick(panel)"
    >
      <span class="icon-emoji" v-html="getPanelIconSvg(panel.id)" />
    </div>

    <!-- dock 位置菜单：靠左 / 靠右，当前侧打勾 -->
    <Teleport to="body">
      <div
        v-if="barMenu"
        ref="menuEl"
        class="act-ctx-menu"
        :style="{ left: `${barMenu.x}px`, top: `${barMenu.y}px` }"
        @pointerdown.stop
        @contextmenu.prevent
      >
        <div class="act-ctx-label">{{ t("activityBar.dock.title") }}</div>
        <button
          type="button"
          class="act-ctx-item"
          @click="pickDockSide('left')"
        >
          <span class="act-ctx-check">{{ store.activityBarSide === "left" ? "✓" : "" }}</span>
          <span>{{ t("activityBar.dock.left") }}</span>
        </button>
        <button
          type="button"
          class="act-ctx-item"
          @click="pickDockSide('right')"
        >
          <span class="act-ctx-check">{{ store.activityBarSide === "right" ? "✓" : "" }}</span>
          <span>{{ t("activityBar.dock.right") }}</span>
        </button>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.activity-bar {
  display: flex;
  flex-direction: column;
  width: 48px;
  /* 活动栏是侧栏圆角卡片的一部分（停靠左时在左卡片最左、停靠右时在右卡片最右）：
     表面与边框由 App.vue 的 .left-cluster / .right-cluster 提供，
     这里保持透明，两栏合并后不会出现上下两块不同的底色或内外两条边线 */
  background: transparent;
  flex-shrink: 0;
  user-select: none;
  padding: 0;
}

.activity-icon {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 48px;
  height: 44px;
  /* 非激活图标用次要前景色，让激活图标的强调色更突出 */
  color: var(--fg-dim);
  cursor: default;
  transition: color 0.15s ease;
}

/* 激活态圆角方框：用伪元素画底而不是给 .icon-emoji 加背景，
   这样 hover 放大与点击脉冲（都作用在 .icon-emoji 的 transform 上）不会带着方框一起缩放 */
.activity-icon::before {
  content: "";
  position: absolute;
  left: 50%;
  top: 50%;
  width: 32px;
  height: 32px;
  border-radius: 8px;
  background: transparent;
  transform: translate(-50%, -50%);
  transition: background-color 0.15s ease;
}

/* 激活态：强调色图标 + 弱强调色圆角方框（VSCode 风格），与侧栏当前显示的面板一一对应 */
.activity-icon.active {
  color: var(--accent);
}
.activity-icon.active::before {
  background: var(--accent-soft);
}

/* 非激活图标 hover 时提亮到正文前景色（激活图标保持强调色） */
.activity-icon:not(.active):hover {
  color: var(--fg);
}

.activity-icon.hidden {
  opacity: 0.4;
}

/* 不可用面板（无主区终端内容）：降低不透明度 + 禁止指针，拖拽也一并被拦截 */
.activity-icon.disabled {
  opacity: 0.35;
  pointer-events: none;
  cursor: default;
}

/* 拖拽中：源 icon 半透明，提示已被"拿起"（仅 icon 部分，不动整框背景） */
.activity-icon.dragging .icon-emoji {
  opacity: 0.35;
}

.icon-emoji {
  position: relative;
  z-index: 1; /* 压在激活态方框底色之上 */
  display: flex;
  align-items: center;
  justify-content: center;
  transition: transform 0.15s ease;
}

/* hover：图标轻微放大，给出悬停反馈（激活态由方框底色 + 强调色表达，不依赖 hover） */
.activity-icon:hover .icon-emoji {
  transform: scale(1.12);
}

/* 点击脉冲：缩放回弹一次，作为点击的动作反馈 */
@keyframes icon-pop {
  0% {
    transform: scale(1);
  }
  40% {
    transform: scale(0.82);
  }
  100% {
    transform: scale(1);
  }
}
.activity-icon.pulsing .icon-emoji {
  animation: icon-pop 0.22s ease;
}

.icon-emoji :deep(.codicon) {
  width: 20px;
  height: 20px;
  display: block;
}
</style>

<!-- dock 位置右键菜单：Teleport 到 body（避开卡片 overflow 裁剪），需非 scoped 样式 -->
<style>
.act-ctx-menu {
  position: fixed;
  z-index: 9999;
  min-width: 132px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 8px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
}
.act-ctx-label {
  padding: 3px 12px 5px;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
.act-ctx-item {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 6px 12px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  text-align: left;
  cursor: default;
}
.act-ctx-item:hover {
  background: var(--border-strong);
}
/* 勾选列固定宽度：两行文案左对齐，不随勾选与否跳动 */
.act-ctx-check {
  width: 10px;
  flex-shrink: 0;
  color: var(--accent);
  font-size: calc(var(--ui-font-size) - 3px);
}
</style>
