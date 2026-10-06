<script setup lang="ts">
/**
 * Activity Bar —— 左侧大 icon 栏（VSCode 风格）
 *
 * 职责：
 * - 显示 7 个固定面板的 icon
 * - 点击切换该面板在其 dockSide 的 active 状态（VSCode 独占模式）
 * - 拖拽 icon 到另一栏 → 改变该面板的 dockSide
 * - 当前 active 的面板 icon 高亮（左边缘 2px 指示条）

 * 性能注意：
 * - Activity Bar 是纯静态列表（7 个 icon 固定），不依赖深层 watch
 * - 拖拽事件用 Pointer Events（统一鼠标/触控板/触屏）
 */
import { ref } from "vue";
import { usePanelStore, type Panel } from "../stores/panelStore";
import { getPanelIconSvg } from "./icons";

const store = usePanelStore();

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

/** 点击 icon：切换 active 状态；若刚发生过拖拽则不触发（避免拖拽结束误选中） */
const onIconClick = (panel: Panel) => {
  if (didDrag.value) {
    didDrag.value = false;
    return;
  }
  store.selectPanel(panel.id);
};
</script>

<template>
  <div class="activity-bar">
    <div
      v-for="panel in store.panels"
      :key="panel.id"
      class="activity-icon"
      :class="{
        active: panel.active && !store.hiddenIds.has(panel.id),
        hidden: store.hiddenIds.has(panel.id),
        dragging: dragging && dragPanelId === panel.id,
      }"
      :title="panel.title"
      @pointerdown="onIconPointerDown($event, panel)"
      @pointermove="onIconPointerMove"
      @pointerup="onIconPointerUp($event, panel)"
      @click="onIconClick(panel)"
    >
      <span class="icon-indicator" />
      <span class="icon-emoji" v-html="getPanelIconSvg(panel.id)" />
    </div>
  </div>
</template>

<style scoped>
.activity-bar {
  display: flex;
  flex-direction: column;
  width: 48px;
  background: rgba(30, 30, 46, 0.72);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  border-right: 1px solid #313244;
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
  cursor: pointer;
  transition: background-color 0.15s;
}

.activity-icon:hover {
  background: #313244;
}

.activity-icon.active {
  background: #313244;
}

.activity-icon.hidden {
  opacity: 0.4;
}

/* 拖拽中：源 icon 半透明，提示已被"拿起" */
.activity-icon.dragging {
  opacity: 0.35;
}

.icon-indicator {
  position: absolute;
  left: 0;
  top: 8px;
  bottom: 8px;
  width: 2px;
  background: #89b4fa;
  border-radius: 0 2px 2px 0;
  opacity: 0;
  transition: opacity 0.15s;
}

.activity-icon.active .icon-indicator {
  opacity: 1;
}

.icon-emoji {
  display: flex;
  align-items: center;
  justify-content: center;
}
.icon-emoji :deep(.codicon) {
  width: 20px;
  height: 20px;
  display: block;
}
</style>
