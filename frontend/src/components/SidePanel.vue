<script setup lang="ts">
/**
 * SidePanel —— 左右侧栏面板（独占模式）
 *
 * 职责：
 * - 根据 dockSide（'left' | 'right'）显示 store 里 active 的那个面板
 * - 标题区可拖拽到另一栏（改变 dockSide，坐标判定复用 store.dockSideFromX）
 * - 标题区纯点击无操作（收起/展开侧栏只经 Activity Bar 图标切换）
 * - 快速命令面板的「新建命令 / 新建分组 / 折叠所有」按钮挂在标题栏右侧（按钮 pointerdown 阻止拖拽）
 * - 拖拽 dock 时整张侧栏卡片蓝色高亮（App.vue 在外层卡片上绘制，见 .left-cluster/.right-cluster）
 * - 面板内容均为真实组件，数据由各 store / Rust event 驱动
 *
 */
import { computed, ref, watch, onBeforeUnmount, defineAsyncComponent } from "vue";
import { usePanelStore, type DockSide } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import { useQuickCommandStore } from "../stores/quickCommandStore";
import { attachOverlayScrollbar } from "../lib/overlayScrollbar";
// 会话面板是首屏默认显示的唯一面板，保持同步加载。
import SessionPanel from "./SessionPanel.vue";
import { getPanelIconSvg } from "./icons";
import { t } from "../lib/i18n";
// 其余面板都在 v-if / v-else-if 分支里（首屏不渲染），改为按需加载：
// 代码与 scoped CSS 拆到独立 chunk，启动期不再解析执行，首次切到该面板时才加载。
// 常量名与原静态 import 一致，模板无需改动。
const QuickCommandsPanel = defineAsyncComponent(() => import("./QuickCommandsPanel.vue"));
const SearchPanel = defineAsyncComponent(() => import("./SearchPanel.vue"));
const SshKeysPanel = defineAsyncComponent(() => import("./SshKeysPanel.vue"));
const SftpPanel = defineAsyncComponent(() => import("./SftpPanel.vue"));
const ResourceMonitorPanel = defineAsyncComponent(() => import("./ResourceMonitorPanel.vue"));
const CommandHistoryPanel = defineAsyncComponent(() => import("./CommandHistoryPanel.vue"));

const props = defineProps<{
  dockSide: DockSide;
  /** 是否嵌入圆角卡片：嵌入时去掉自身底色与左右边框，由父级卡片统一提供表面与轮廓 */
  embedded?: boolean;
}>();

const store = usePanelStore();
const pane = usePaneStore();
const qc = useQuickCommandStore();

/** 快速命令标题栏工具：把按钮动作转发给面板内部处理（面板按需加载，避免直接持有其方法） */
const emitQuickAction = (action: "new-command" | "new-group" | "toggle-all") => {
  window.dispatchEvent(new CustomEvent("mytermbuddy:quick-command-action", { detail: action }));
};

/** 资源监控标题栏工具：通知面板立即刷新一次快照（同样走事件，避免直接持有面板方法） */
const emitMonitorRefresh = () => {
  window.dispatchEvent(new CustomEvent("mytermbuddy:monitor-refresh"));
};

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

/** 拖拽取消（pointercancel / 捕获丢失）：清理状态与 ghost，不改 dockSide */
const onHeaderPointerCancel = () => {
  if (!dragging.value) return;
  dragging.value = false;
  const wasDragging = didDrag.value;
  didDrag.value = false;
  if (wasDragging) window.dispatchEvent(new CustomEvent("dock-drag-cancel"));
};

// ===== 覆盖式渐变滚动条 =====
// WebView2 原生滚动条无法过渡动画，悬停显隐是瞬间跳变；这里扫描侧栏内所有
// 滚动容器，为每个容器叠加自绘 thumb（细节见 overlayScrollbar.ts）。
const panelEl = ref<HTMLElement | null>(null);
const scrollbarCleanups: Array<{ el: HTMLElement; fn: () => void }> = [];
let attachedEls = new WeakSet<HTMLElement>();
let panelObserver: MutationObserver | null = null;

/** 清理已脱离当前侧栏根节点的滚动条容器，避免 thumb 和监听器残留 */
const cleanupDetachedScrollbars = () => {
  const root = panelEl.value;
  for (let i = scrollbarCleanups.length - 1; i >= 0; i--) {
    const item = scrollbarCleanups[i];
    if (!root || !item.el.isConnected || !root.contains(item.el)) {
      item.fn();
      scrollbarCleanups.splice(i, 1);
    }
  }
};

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
    // 横向滚动条挂在容器自身；双轴溢出时两层同时挂载，避免原生横向条被透明化后不可见
    if (scrollY) {
      scrollbarCleanups.push({
        el,
        fn: attachOverlayScrollbar(el, "vertical", panelEl.value),
      });
    }
    if (scrollX) {
      scrollbarCleanups.push({
        el,
        fn: attachOverlayScrollbar(el, "horizontal", null),
      });
    }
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
  scrollbarCleanups.splice(0).forEach((item) => item.fn());
  attachedEls = new WeakSet();
  const root = panelEl.value;
  if (!root) return;
  attachScrollbars();
  panelObserver = new MutationObserver(() => {
    cleanupDetachedScrollbars();
    attachScrollbars();
  });
  panelObserver.observe(root, { childList: true, subtree: true });
};

watch(panelEl, onPanelRootChanged);
// 同侧切换面板时根 div 复用、panelEl 不变，需按 panel.id 变化重建自绘层
watch(
  () => panel.value?.id,
  () => {
    if (panelEl.value) onPanelRootChanged();
  },
);
onBeforeUnmount(() => {
  panelObserver?.disconnect();
  scrollbarCleanups.splice(0).forEach((item) => item.fn());
});
</script>

<template>
  <!-- 没有 active 面板时不渲染整个 SidePanel（宽度 0） -->
  <div
    v-if="panel"
    ref="panelEl"
    class="side-panel"
    :class="[
      `side-${dockSide}`,
      { 'is-embedded': embedded },
    ]"
    :style="{ width: `${dockSide === 'left' ? store.leftWidth : store.rightWidth}px` }"
  >
    <!-- 面板标题区（可拖拽 dock 到另一边；纯点击无操作，不会收起侧栏） -->
    <header
      class="panel-header"
      :class="{ dragging }"
      @pointerdown="onHeaderPointerDown"
      @pointermove="onHeaderPointerMove"
      @pointerup="onHeaderPointerUp"
      @pointercancel="onHeaderPointerCancel"
      @lostpointercapture="onHeaderPointerCancel"
    >
      <span class="panel-icon" v-html="getPanelIconSvg(panel.id)" />
      <span class="panel-title">{{ t(`panel.${panel.id}.title`) }}</span>
      <!-- 快速命令面板的工具按钮提到标题栏；pointerdown 阻止拖拽，避免按钮误触 dock -->
      <div v-if="panel.id === 'quick-commands'" class="panel-tools">
        <button
          class="panel-tool"
          :title="t('sidePanel.newCommand')"
          @pointerdown.stop
          @click.stop="emitQuickAction('new-command')"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
        </button>
        <button
          class="panel-tool"
          :title="t('sidePanel.newGroup')"
          @pointerdown.stop
          @click.stop="emitQuickAction('new-group')"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M1.5 3.5h4L7 5h7v7.5H1.5z" /><path d="M8 7v4M6 9h4" /></svg>
        </button>
        <button
          class="panel-tool"
          :title="qc.areAllGroupsCollapsed ? t('sidePanel.expandAll') : t('sidePanel.collapseAll')"
          @pointerdown.stop
          @click.stop="emitQuickAction('toggle-all')"
        >
          <svg v-if="qc.areAllGroupsCollapsed" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 4l5 5 5-5" /><path d="M3 8l5 5 5-5" /></svg>
          <svg v-else viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8l5-5 5 5" /><path d="M3 12l5-5 5 5" /></svg>
        </button>
      </div>
      <!-- 资源监控：立即刷新按钮提到标题栏（面板内不再有来源信息条） -->
      <div v-else-if="panel.id === 'resource-monitor'" class="panel-tools">
        <button
          class="panel-tool"
          :title="t('monitor.refresh')"
          :aria-label="t('monitor.refresh')"
          @pointerdown.stop
          @click.stop="emitMonitorRefresh"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M13.2 8a5.2 5.2 0 1 1-1.6-3.8" />
            <path d="M13.4 2.2v3.2h-3.2" />
          </svg>
        </button>
      </div>
    </header>

    <!-- 面板内容 -->
    <div
      class="panel-content"
      :class="{ 'panel-content--flush': panel.id === 'sessions' || panel.id === 'file-tree' || panel.id === 'quick-commands' || panel.id === 'command-history' || panel.id === 'resource-monitor' }"
    >
      <!-- 会话面板：两段式（主机分组 / 连接树：主机为父、会话为子） -->
      <template v-if="panel.id === 'sessions'">
        <SessionPanel />
      </template>

      <!-- 快速命令面板：单级分组 + 折叠 + 新建/删除 + 真实发送 -->
      <template v-else-if="panel.id === 'quick-commands'">
        <QuickCommandsPanel />
      </template>

      <!-- 文件管理面板：SFTP 远程文件管理器 -->
      <template v-else-if="panel.id === 'file-tree'">
        <SftpPanel />
      </template>

      <!-- 资源监控面板：复用 M1b Handle 开 exec channel 采集远端 CPU/内存/磁盘 -->
      <template v-else-if="panel.id === 'resource-monitor'">
        <ResourceMonitorPanel />
      </template>

      <!-- 搜索面板：搜索主窗体终端文本（VSCode 风格，支持大小写/全词/正则，结果列表点击跳转） -->
      <template v-else-if="panel.id === 'search'">
        <SearchPanel />
      </template>

      <!-- SSH 密钥管理面板：密钥生成/导入/推送 + 凭据对库 -->
      <template v-else-if="panel.id === 'ssh-keys'">
        <SshKeysPanel />
      </template>

      <!-- 命令历史：跨 pane 搜索 + 一键重执行 -->
      <template v-else-if="panel.id === 'command-history'">
        <CommandHistoryPanel />
      </template>

      <!-- 未知面板兜底：正常配置下不可达 -->
      <template v-else>
        <section class="generic-section">
          <h4>{{ t(`panel.${panel.id}.title`) }}</h4>
          <p class="placeholder">{{ t("sidePanel.unknown") }}</p>
        </section>
      </template>
    </div>
  </div>
</template>

<style scoped>
.side-panel {
  display: flex;
  flex-direction: column;
  /* 与主窗体同底色，仅靠右侧分隔线划分区域 */
  background: var(--bg-base);
  border-right: 1px solid var(--border);
  flex-shrink: 0;
  overflow: hidden;
}

.side-panel.side-right {
  border-right: none;
  border-left: 1px solid var(--border);
}

/* 嵌入圆角卡片时：表面与轮廓交给外层 .left-cluster / .right-cluster，
   自身不再画底色/边框，避免卡片内出现第二种底色以及和外轮廓重复的线 */
.side-panel.is-embedded {
  background: transparent;
  border-right: none;
  border-left: none;
}

/* 面板标题栏：不再铺一整块亮灰底（var(--border) 在深底上偏亮、与内容区割裂），
   改为与侧栏同底；顶部/底部也不画分隔线——活动栏与侧栏合并成一张卡片后，
   标题、分区标题之间用留白和分组底色区分，线条越少越接近 VSCode 的浮层观感 */
.panel-header {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 36px;
  padding: 0 12px;
  background: transparent;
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

/* 标题栏右侧工具按钮（快速命令面板）：常驻显示，hover 高亮 */
.panel-tools {
  display: flex;
  align-items: center;
  gap: 2px;
  margin-left: auto;
}
.panel-tool {
  width: 22px;
  height: 22px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--fg-dim);
  cursor: default;
  transition: background 0.12s ease, color 0.12s ease;
}
.panel-tool:hover {
  background: var(--border-strong);
  color: var(--fg);
}
.panel-tool svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.panel-content {
  flex: 1;
  overflow: auto;
  padding: 8px 0;
}

/* 会话面板首行就是「主机列表」分区头，本身已是标题条：
   去掉顶部留白，让它紧贴上面的「连接管理」面板标题栏。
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
