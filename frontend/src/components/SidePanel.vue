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
import { computed, ref, watch, onBeforeUnmount, defineAsyncComponent } from "vue";
import { usePanelStore, type DockSide } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import { attachOverlayScrollbar } from "../overlayScrollbar";
// 会话面板是首屏默认显示的唯一面板，保持同步加载。
import SessionPanel from "./SessionPanel.vue";
import { getPanelIconSvg } from "./icons";
// 其余面板都在 v-if / v-else-if 分支里（首屏不渲染），改为按需加载：
// 代码与 scoped CSS 拆到独立 chunk，启动期不再解析执行，首次切到该面板时才加载。
// 常量名与原静态 import 一致，模板无需改动。
const QuickCommandsPanel = defineAsyncComponent(() => import("./QuickCommandsPanel.vue"));
const SearchPanel = defineAsyncComponent(() => import("./SearchPanel.vue"));
const SshKeysPanel = defineAsyncComponent(() => import("./SshKeysPanel.vue"));
const SftpPanel = defineAsyncComponent(() => import("./SftpPanel.vue"));
const ResourceMonitorPanel = defineAsyncComponent(() => import("./ResourceMonitorPanel.vue"));
const CommandHistoryPanel = defineAsyncComponent(() => import("./CommandHistoryPanel.vue"));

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

// ===== 覆盖式渐变滚动条 =====
// WebView2 原生滚动条无法过渡动画，悬停显隐是瞬间跳变；这里扫描侧栏内所有
// 滚动容器，为每个容器叠加自绘 thumb（细节见 overlayScrollbar.ts）。
const panelEl = ref<HTMLElement | null>(null);
const scrollbarCleanups: Array<() => void> = [];
let attachedEls = new WeakSet<HTMLElement>();
let panelObserver: MutationObserver | null = null;

/** 扫描侧栏内所有可滚动容器并挂载自绘滚动条（已挂载的跳过，attach 内部亦幂等） */
const attachScrollbars = () => {
  const root = panelEl.value;
  if (!root) return;
  for (const el of root.querySelectorAll<HTMLElement>("*")) {
    if (attachedEls.has(el)) continue;
    const st = getComputedStyle(el);
    const scrollY = st.overflowY === "auto" || st.overflowY === "scroll";
    const scrollX = st.overflowX === "auto" || st.overflowX === "scroll";
    if (!scrollY && !scrollX) continue;
    attachedEls.add(el);
    // 竖向自绘层挂在侧栏根上（贴右边界/分隔线），避免受各面板内外边距影响而「离边太远」；
    // 横向滚动条仍挂在容器自身（贴边逻辑只对竖向成立）
    scrollbarCleanups.push(
      attachOverlayScrollbar(
        el,
        scrollY ? "vertical" : "horizontal",
        scrollY ? panelEl.value : null,
      ),
    );
  }
};

/**
 * 侧栏根节点出现/销毁时重建观察器：首次挂载、侧栏收起后再打开都会触发。
 * 面板开关（根节点不变）由 MutationObserver 捕获并增量补挂新容器。
 */
const onPanelRootChanged = () => {
  panelObserver?.disconnect();
  panelObserver = null;
  // 旧容器已随根节点销毁，先卸掉自绘层与监听，避免残留
  scrollbarCleanups.splice(0).forEach((fn) => fn());
  attachedEls = new WeakSet();
  const root = panelEl.value;
  if (!root) return;
  attachScrollbars();
  panelObserver = new MutationObserver(attachScrollbars);
  panelObserver.observe(root, { childList: true, subtree: true });
};

watch(panelEl, onPanelRootChanged);
onBeforeUnmount(() => {
  panelObserver?.disconnect();
  scrollbarCleanups.splice(0).forEach((fn) => fn());
});
</script>

<template>
  <!-- 没有 active 面板时不渲染整个 SidePanel（宽度 0） -->
  <div
    v-if="panel"
    ref="panelEl"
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
    <div
      class="panel-content"
      :class="{ 'panel-content--flush': panel.id === 'sessions' || panel.id === 'file-tree' || panel.id === 'command-history' || panel.id === 'resource-monitor' }"
    >
      <!-- 会话面板：两段式（主机分组 / 连接树：主机为父、会话为子） -->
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

      <!-- 资源监控面板（Phase 6 M6）：复用 M1b Handle 开 exec channel 采集远端 CPU/内存/磁盘 -->
      <template v-else-if="panel.id === 'resource-monitor'">
        <ResourceMonitorPanel />
      </template>

      <!-- 搜索面板：搜索主窗体终端文本（VSCode 风格，支持大小写/全词/正则，结果列表点击跳转） -->
      <template v-else-if="panel.id === 'search'">
        <SearchPanel />
      </template>

      <!-- SSH 密钥管理面板（Phase 6 M3）：密钥生成/导入/推送 + 凭据对库 -->
      <template v-else-if="panel.id === 'ssh-keys'">
        <SshKeysPanel />
      </template>

      <!-- 命令历史（Phase 9）：跨 pane 搜索 + 一键重执行 -->
      <template v-else-if="panel.id === 'command-history'">
        <CommandHistoryPanel />
      </template>

      <!-- 其他面板兜底：当前已无未实现面板，保留占位以防未来新增 -->
      <template v-else>
        <section class="generic-section">
          <h4>{{ panel.title }}</h4>
          <p class="placeholder">该面板尚未实现</p>
        </section>
      </template>
    </div>
  </div>
</template>

<style scoped>
.side-panel {
  display: flex;
  flex-direction: column;
  background: var(--bg-panel-translucent);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  border-right: 1px solid var(--border);
  flex-shrink: 0;
  overflow: hidden;
}

.side-panel.side-right {
  border-right: none;
  border-left: 1px solid var(--border);
}

/* 拖拽 dock 时整栏蓝色高亮（App.vue 根据鼠标位置下发 highlight prop） */
.side-panel.dock-hint {
  box-shadow: 0 0 0 2px var(--accent);
}

/* 面板标题栏：不再铺一整块亮灰底（var(--border) 在深底上偏亮、与内容区割裂），
   改为与侧栏同底 + 一条弱分隔线；文字/图标降为次级前景，只做标识不做视觉焦点 */
.panel-header {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 36px;
  padding: 0 12px;
  background: transparent;
  border-bottom: 1px solid var(--border);
  color: var(--fg-muted);
  cursor: default;
  user-select: none;
  flex-shrink: 0;
}

/* dock 拖拽仍可用（pointer events 驱动），但不再用 grab/grabbing 抓手光标：
   用户使用大光标时抓手非常显眼，放到面板标题上易被误判/误触，故统一为默认箭头 */
.panel-header:active {
  cursor: default;
}

/* 拖拽中：源标题区半透明 + 弱强调底色，提示已被"拿起"（不再用亮灰块） */
.panel-header.dragging {
  opacity: 0.5;
  background: var(--accent-soft);
}

.panel-icon {
  display: flex;
  align-items: center;
  color: var(--fg-dim);
}
.panel-icon :deep(.codicon) {
  width: 16px;
  height: 16px;
  display: block;
}

.panel-title {
  font-size: calc(var(--ui-font-size) - 1px);
  font-weight: 600;
  color: var(--fg-muted);
}

.panel-content {
  flex: 1;
  overflow: auto;
  padding: 8px 0;
}

/* 会话面板首行就是「主机列表」分区头，本身已是标题条：
   去掉顶部留白，让它紧贴上面的「会话管理」面板标题栏。
   文件管理面板同理：首行已是路径输入框工具条，不再留顶部空隙 */
.panel-content--flush {
  padding-top: 0;
}

.sessions-section {
  flex: 1;
  padding: 0 12px;
}

.sessions-section h4 {
  margin: 8px 0;
  font-size: calc(var(--ui-font-size) - 2px);
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: var(--fg-dim);
}

.generic-section {
  padding: 0 12px;
}

.generic-section h4 {
  margin: 0 0 8px 0;
  font-size: calc(var(--ui-font-size) - 2px);
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: var(--fg-dim);
}

.placeholder {
  margin: 0;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
  font-style: italic;
  line-height: 1.6;
}

.search-input {
  width: 100%;
  height: 30px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--bg-panel);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 0 10px;
  outline: none;
  margin-bottom: 8px;
}

.search-input:focus {
  border-color: var(--accent);
}

/* 会话面板内部的水平分割条 */
.split-bar.horizontal {
  height: 3px;
  background: var(--border-strong);
  margin: 8px 12px;
  border-radius: 2px;
  flex-shrink: 0;
}
</style>

<!-- 侧栏滚动条统一为 VSCode 风格细条（非 scoped：需作用于各面板子组件内部的滚动容器）。
     WebView2 默认是浅色原生滚动条，与深色主题格格不入；这里按主题变量半透明暗色绘制。 -->
<style>
.side-panel {
  /* 原生滚动条一律常透明：渐变显隐由 overlayScrollbar 自绘层负责（原生伪元素无法 transition） */
  scrollbar-width: auto;
  scrollbar-color: transparent transparent;
}
/* Chromium/WebView2：加宽到 14px（匹配 THICKNESS=10 + 留出拖拽命中区），视觉完全透明 */
.side-panel *::-webkit-scrollbar {
  width: 14px;
  height: 14px;
}
.side-panel *::-webkit-scrollbar-track {
  background: transparent;
}
.side-panel *::-webkit-scrollbar-thumb {
  background: transparent;
  border-radius: 6px;
}
.side-panel *::-webkit-scrollbar-button {
  display: none;
  width: 0;
  height: 0;
}
.side-panel *::-webkit-scrollbar-corner {
  background: transparent;
}
</style>
