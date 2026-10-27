<script setup lang="ts">
/**
 * SidePanel —— 左右侧栏面板（独占模式）
 *
 * 职责：
 * - 根据 dockSide（'left' | 'right'）显示 store 里 active 的那个面板
 * - 标题区可拖拽到另一栏（改变 dockSide，坐标判定复用 store.dockSideFromX）
 * - 标题区纯点击无操作（收起/展开侧栏只经 Activity Bar 图标切换）
 * - 拖拽 dock 时整栏蓝色高亮（highlight prop，由 App.vue 根据鼠标位置下发）
 * - 面板内容是纯占位（Phase 1 零业务后端，Phase 4+ 接真实数据）
 *
 * Phase 1 内容：会话面板显示双层占位（主机列表 + 会话详情），
 * 其他面板显示标题 + 说明文字 + 占位矩形。
 */
import { computed, ref } from "vue";
import { usePanelStore, type DockSide } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import SessionPanel from "./SessionPanel.vue";
import QuickCommandsPanel from "./QuickCommandsPanel.vue";
import SearchPanel from "./SearchPanel.vue";
import SshKeysPanel from "./SshKeysPanel.vue";
import SftpPanel from "./SftpPanel.vue";
import { getPanelIconSvg } from "./icons";

const props = defineProps<{ dockSide: DockSide; highlight?: boolean }>();

const store = usePanelStore();
const pane = usePaneStore();

/** 本栏当前独占显示的面板 */
const panel = computed(() =>
  props.dockSide === "left"
    ? store.activeLeftPanel
    : store.activeRightPanel,
);

// ========== 标题区拖拽 dock ==========
// 与 ActivityBar 共用 store.dockSideFromX 坐标判定，保证 dock 行为一致。

/** 拖拽状态：dragging 正在拖，didDrag 拖拽中发生过移动（区分点击） */
const dragging = ref(false);
const didDrag = ref(false);

/** 拖拽起点（用于区分点击与拖拽：移动超过阈值才算拖拽） */
let dragStartX = 0;
let dragStartY = 0;
const DRAG_THRESHOLD = 4;

/** 标题区 pointerdown —— 开始拖拽 */
const onHeaderPointerDown = (e: PointerEvent) => {
  if (!panel.value) return;
  dragging.value = true;
  didDrag.value = false;
  dragStartX = e.clientX;
  dragStartY = e.clientY;
  (e.target as HTMLElement).setPointerCapture(e.pointerId);
  // 不在此广播 dock-drag-start，避免纯点击闪 ghost；真正拖拽由 move 广播
};

/** 标题区拖拽中：超过阈值才视为拖拽，广播起/坐标 */
const onHeaderPointerMove = (e: PointerEvent) => {
  if (!dragging.value) return;
  if (
    Math.abs(e.clientX - dragStartX) < DRAG_THRESHOLD &&
    Math.abs(e.clientY - dragStartY) < DRAG_THRESHOLD
  )
    return;
  if (!didDrag.value) {
    didDrag.value = true;
    window.dispatchEvent(
      new CustomEvent("dock-drag-start", {
        detail: { x: dragStartX, y: dragStartY, panelId: panel.value?.id },
      }),
    );
  }
  window.dispatchEvent(
    new CustomEvent("dock-drag-move", {
      detail: { x: e.clientX, y: e.clientY, panelId: panel.value?.id },
    }),
  );
};

/** 标题区拖拽结束：仅真正拖拽（didDrag）才改 dockSide；点击不触发任何行为（不收起侧栏） */
const onHeaderPointerUp = (e: PointerEvent) => {
  if (!dragging.value) return;
  dragging.value = false;
  if (didDrag.value && panel.value) store.dockPanelByX(panel.value.id, e.clientX);
  window.dispatchEvent(new CustomEvent("dock-drag-end"));
};
</script>

<template>
  <!-- 没有 active 面板时不渲染整个 SidePanel（宽度 0） -->
  <div
    v-if="panel"
    class="side-panel"
    :class="[`side-${dockSide}`, { 'dock-hint': highlight }]"
    :style="{ width: `${dockSide === 'left' ? store.leftWidth : store.rightWidth}px` }"
  >
    <!-- 面板标题区（可拖拽 dock 到另一边；纯点击无操作，不会收起侧栏） -->
    <header
      class="panel-header"
      :class="{ 'dock-hint': highlight, dragging }"
      @pointerdown="onHeaderPointerDown"
      @pointermove="onHeaderPointerMove"
      @pointerup="onHeaderPointerUp"
    >
      <span class="panel-icon" v-html="getPanelIconSvg(panel.id)" />
      <span class="panel-title">{{ panel.title }}</span>
    </header>

    <!-- 面板内容（Phase 1 占位，Phase 4+ 接真实数据） -->
    <div class="panel-content">
      <!-- 会话面板：三段式（主机分组 / 已连接主机 / 选中主机会话） -->
      <template v-if="panel.id === 'sessions'">
        <SessionPanel />
      </template>

      <!-- 快速命令面板：单级分组 + 折叠 + 新建/删除（Phase 4 接真实发送） -->
      <template v-else-if="panel.id === 'quick-commands'">
        <QuickCommandsPanel />
      </template>

      <!-- 文件管理面板（Phase 6 M5）：SFTP 远程文件管理器 -->
      <template v-else-if="panel.id === 'file-tree'">
        <SftpPanel />
      </template>

      <!-- 资源监控面板：绑定当前活动的具体会话；群发会话 / 无会话时隐藏画面 -->
      <template v-else-if="panel.id === 'resource-monitor'">
        <section class="generic-section" v-if="pane.activeSessionId">
          <h4>资源监控 · {{ pane.activeSessionId }}</h4>
          <p class="placeholder">（Phase 6 实现：绑定会话 {{ pane.activeSessionId }} 的 CPU ████ + MEM ███ + DISK + NET 曲线）</p>
        </section>
        <section class="generic-section" v-else>
          <h4>资源监控</h4>
          <p class="placeholder">请打开一个具体会话以查看资源监控<br />（群发会话不支持资源监控）</p>
        </section>
      </template>

      <!-- 搜索面板：搜索主窗体终端文本（VSCode 风格，支持大小写/全词/正则，结果列表点击跳转） -->
      <template v-else-if="panel.id === 'search'">
        <SearchPanel />
      </template>

      <!-- SSH 密钥管理面板（Phase 6 M3）：密钥生成/导入/推送 + 凭据对库 -->
      <template v-else-if="panel.id === 'ssh-keys'">
        <SshKeysPanel />
      </template>

      <!-- 其他面板（命令历史 / 设置 / SSH 密钥） -->
      <template v-else>
        <section class="generic-section">
          <h4>{{ panel.title }}</h4>
          <p class="placeholder">（Phase {{
            panel.id === 'command-history' ? 9 :
            panel.id === 'settings' ? 7 :
            panel.id === 'ssh-keys' ? 6 :
            '?'
          }} 实现）</p>
        </section>
      </template>
    </div>
  </div>
</template>

<style scoped>
.side-panel {
  display: flex;
  flex-direction: column;
  background: rgba(30, 30, 46, 0.72);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  border-right: 1px solid #313244;
  flex-shrink: 0;
  overflow: hidden;
}

.side-panel.side-right {
  border-right: none;
  border-left: 1px solid #313244;
}

/* 拖拽 dock 时整栏蓝色高亮（App.vue 根据鼠标位置下发 highlight prop） */
.side-panel.dock-hint {
  box-shadow: 0 0 0 2px #89b4fa;
}

.panel-header {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 36px;
  padding: 0 12px;
  background: #313244;
  border-bottom: 1px solid #45475a;
  cursor: default;
  user-select: none;
  flex-shrink: 0;
}

/* dock 拖拽仍可用（pointer events 驱动），但不再用 grab/grabbing 抓手光标：
   用户使用大光标时抓手非常显眼，放到面板标题上易被误判/误触，故统一为默认箭头 */
.panel-header:active {
  cursor: default;
}

/* 拖拽中：源标题区半透明，提示已被"拿起" */
.panel-header.dragging {
  opacity: 0.5;
  background: #45475a;
}

.panel-icon {
  display: flex;
  align-items: center;
}
.panel-icon :deep(.codicon) {
  width: 16px;
  height: 16px;
  display: block;
}

.panel-title {
  font-size: 12px;
  font-weight: 600;
  color: #cdd6f4;
}

.panel-content {
  flex: 1;
  overflow: auto;
  padding: 8px 0;
}

.sessions-section {
  flex: 1;
  padding: 0 12px;
}

.sessions-section h4 {
  margin: 8px 0;
  font-size: 11px;
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: #6c7086;
}

.generic-section {
  padding: 0 12px;
}

.generic-section h4 {
  margin: 0 0 8px 0;
  font-size: 11px;
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: #6c7086;
}

.placeholder {
  margin: 0;
  font-size: 12px;
  color: #6c7086;
  font-style: italic;
  line-height: 1.6;
}

.search-input {
  width: 100%;
  height: 30px;
  border: 1px solid #313244;
  border-radius: 6px;
  background: #181825;
  color: #cdd6f4;
  font-size: 12px;
  padding: 0 10px;
  outline: none;
  margin-bottom: 8px;
}

.search-input:focus {
  border-color: #89b4fa;
}

/* 会话面板内部的水平分割条 */
.split-bar.horizontal {
  height: 3px;
  background: #45475a;
  margin: 8px 12px;
  border-radius: 2px;
  flex-shrink: 0;
}
</style>
