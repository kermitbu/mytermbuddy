<script setup lang="ts">
/**
 * Activity Bar —— 左侧大 icon 栏（VSCode 风格）
 *
 * 职责：
 * - 显示 7 个固定面板的 icon
 * - 点击切换该面板在其 dockSide 的 active 状态（VSCode 独占模式，但**不显示持久选中态**）
 * - 拖拽 icon 到另一栏 → 改变该面板的 dockSide
 * - 交互反馈：hover 图标轻微放大；点击播放一次缩放回弹脉冲（pulsing），不保留选中高亮/指示条

 * 性能注意：
 * - Activity Bar 是纯静态列表（7 个 icon 固定），不依赖深层 watch
 * - 拖拽事件用 Pointer Events（统一鼠标/触控板/触屏）
 */
import { ref } from "vue";
import { usePanelStore, type Panel, type PanelId } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import { getPanelIconSvg } from "./icons";

const store = usePanelStore();
const pane = usePaneStore();

/** 资源监控仅对"具体会话"可用：未开任何具体会话、或当前激活的是群发会话时禁用图标 */
const isResourceDisabled = (id: PanelId) => id === "resource-monitor" && !pane.activeSessionId;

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
  // 资源监控按钮：无具体会话时禁用（避免群发会话下误开）
  if (isResourceDisabled(panel.id)) return;
  store.selectPanel(panel.id);
  // 点击脉冲反馈（不依赖持久选中态）：短暂给该 icon 加 pulsing 类，动画结束后清除
  pulseId.value = panel.id;
  setTimeout(() => {
    if (pulseId.value === panel.id) pulseId.value = null;
  }, 220);
};

/** 当前正在播放点击脉冲动画的 icon（null = 无），用于轻量点击反馈 */
const pulseId = ref<string | null>(null);
</script>

<template>
  <div class="activity-bar">
    <div
      v-for="panel in store.panels"
      :key="panel.id"
      class="activity-icon"
      :class="{
        hidden: store.hiddenIds.has(panel.id),
        dragging: dragging && dragPanelId === panel.id,
        pulsing: pulseId === panel.id,
        disabled: isResourceDisabled(panel.id),
      }"
      :title="isResourceDisabled(panel.id) ? '资源监控仅对具体会话可用（请先打开一个终端会话）' : panel.title"
      @pointerdown="onIconPointerDown($event, panel)"
      @pointermove="onIconPointerMove"
      @pointerup="onIconPointerUp($event, panel)"
      @click="onIconClick(panel)"
    >
      <span class="icon-emoji" v-html="getPanelIconSvg(panel.id)" />
    </div>
  </div>
</template>

<style scoped>
.activity-bar {
  display: flex;
  flex-direction: column;
  width: 48px;
  background: var(--bg-panel-translucent);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  border-right: 1px solid var(--border);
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
  cursor: default;
  transition: background-color 0.15s;
}

.activity-icon.hidden {
  opacity: 0.4;
}

/* 资源监控等按钮在无具体会话时禁用：降低不透明度 + 禁止指针 */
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
  display: flex;
  align-items: center;
  justify-content: center;
  transition: transform 0.15s ease;
}

/* hover：图标轻微放大，给出悬停反馈（取代持久选中态） */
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
