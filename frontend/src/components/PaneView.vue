<script setup lang="ts">
/**
 * PaneView —— 主区 pane 树递归渲染组件
 *
 * 组件职责：
 * - split 节点：按方向（horizontal 左右 / vertical 上下）渲染两个子 PaneView + 可拖拽分割条（调 ratio）
 * - leaf 节点：渲染 TabBar（tab 点击激活 / × 关闭 / 右键拆分菜单 / HTML5 拖拽）+ Canvas 2D 灰框占位
 * - tab 拖到 pane 边缘 25% 区域 → 该边缘分屏；拖到中心 → 移动到该 pane（指示遮罩由 paneStore.dropHint 驱动）
 *
 * props：
 * - node：当前子树的根节点（PaneLeaf | PaneSplit）
 *
 * 说明：Phase 2 Canvas 不画真实字符，仅灰框 + 居中提示；Phase 3 接 Rust grid 快照后替换绘制逻辑。
 */
import { ref, computed, onUnmounted } from "vue";
import { usePaneStore, type PaneNode, type TermTab } from "../stores/paneStore";

defineOptions({ name: "PaneView" });

const props = defineProps<{ node: PaneNode }>();
const store = usePaneStore();

// ========== 分割条拖拽（仅 split 分支） ==========

/** 正在拖拽的分割条所属 split id（null = 未拖拽） */
const draggingSplitId = ref<string | null>(null);

/** 分割条 pointerdown：锁定指针，开始拖拽 */
const onDividerDown = (e: PointerEvent, node: PaneNode) => {
  if (node.kind !== "split") return;
  draggingSplitId.value = node.id;
  (e.target as HTMLElement).setPointerCapture(e.pointerId);
  document.body.style.cursor = node.direction === "horizontal" ? "col-resize" : "row-resize";
  document.body.style.userSelect = "none";
  e.preventDefault();
};

/** 分割条 pointermove：按方向把鼠标位置换算成占比（以父 split 容器为基准） */
const onDividerMove = (e: PointerEvent) => {
  if (!draggingSplitId.value) return;
  const divider = e.currentTarget as HTMLElement;
  const parent = divider.parentElement;
  if (!parent) return;
  const rect = parent.getBoundingClientRect();
  // 按 split 方向取对应坐标轴换算占比（horizontal 左右分屏用 X，vertical 上下分屏用 Y）
  const isHorizontal = parent.classList.contains("dir-horizontal");
  const ratio = isHorizontal
    ? (e.clientX - rect.left) / rect.width
    : (e.clientY - rect.top) / rect.height;
  store.setSplitRatio(draggingSplitId.value, ratio);
};

/** 分割条拖拽结束：恢复光标与选区 */
const onDividerUp = () => {
  if (!draggingSplitId.value) return;
  draggingSplitId.value = null;
  document.body.style.cursor = "";
  document.body.style.userSelect = "";
};

// ========== tab 右键拆分菜单（仅 leaf 分支） ==========

/** 菜单状态：记录菜单针对的 tab 与屏幕坐标（null = 关闭） */
const menu = ref<{ tab: TermTab; x: number; y: number } | null>(null);

/** 打开右键菜单（顺带激活该 tab） */
const openTabMenu = (e: MouseEvent, tab: TermTab) => {
  menu.value = { tab, x: e.clientX, y: e.clientY };
  if (props.node.kind === "leaf") store.activateTab(props.node.id, tab.id);
};

/** 关闭菜单 */
const closeTabMenu = () => {
  menu.value = null;
};

/** 菜单项点击：执行拆分后关闭菜单 */
const splitFromMenu = (direction: "horizontal" | "vertical") => {
  if (!menu.value || props.node.kind !== "leaf") return;
  store.splitTab(props.node.id, menu.value.tab.id, direction);
  closeTabMenu();
};

/** 当前 pane 的活动 tab（leaf 分支渲染用；局部变量承接 props.node 让类型收窄在回调内生效） */
const activeTab = computed(() => {
  const node = props.node;
  return node.kind === "leaf"
    ? (node.tabs.find((t) => t.id === node.activeTabId) ?? null)
    : null;
});

// ========== 全局监听：点击任意处 / Esc 关闭右键菜单（随实例卸载移除，避免树收缩后监听泄漏） ==========
const onGlobalPointerDown = () => closeTabMenu();
const onGlobalKeyDown = (e: KeyboardEvent) => {
  if (e.key === "Escape") closeTabMenu();
};
window.addEventListener("pointerdown", onGlobalPointerDown, true); // 捕获阶段：先于 tab 点击关闭
window.addEventListener("keydown", onGlobalKeyDown);
onUnmounted(() => {
  window.removeEventListener("pointerdown", onGlobalPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeyDown);
});
</script>

<template>
  <!-- 分裂节点：两个子树 + 中间可拖拽分割条 -->
  <div v-if="node.kind === 'split'" class="pane-split" :class="`dir-${node.direction}`">
    <section class="split-child" :style="{ flexBasis: `${node.ratio * 100}%` }">
      <PaneView :node="node.children[0]" />
    </section>
    <div
      class="split-divider"
      @pointerdown="onDividerDown($event, node)"
      @pointermove="onDividerMove"
      @pointerup="onDividerUp"
      @pointercancel="onDividerUp"
    />
    <section class="split-child" :style="{ flexBasis: `${(1 - node.ratio) * 100}%` }">
      <PaneView :node="node.children[1]" />
    </section>
  </div>

  <!-- 叶子节点：TabBar + Canvas 显示区 -->
  <div
    v-else
    class="pane-leaf"
    :class="{ 'is-active': node.id === store.activePaneId }"
    @pointerdown="store.activatePane(node.id)"
  >
    <!-- Tab Bar：tab 点击激活 / × 关闭 / 可拖拽 / 右键拆分菜单 -->
    <div class="pane-tabbar">
      <div
        v-for="t in node.tabs"
        :key="t.id"
        class="t-tab"
        :class="{ 'is-active': t.id === node.activeTabId }"
        draggable="true"
        @click="store.activateTab(node.id, t.id)"
        @dragstart="store.beginTabDrag(node.id, t.id, $event)"
        @dragend="store.endTabDrag()"
        @contextmenu.prevent="openTabMenu($event, t)"
      >
        <span class="t-title">{{ t.title }}</span>
        <span class="t-close" title="关闭" @click.stop="store.closeTab(node.id, t.id)">×</span>
      </div>
    </div>

    <!-- Canvas 显示区：拖放落点判定 + 放置指示 + 灰框占位 -->
    <div
      class="pane-body"
      @dragover="store.dragOverPane(node.id, $event)"
      @dragleave="store.dragLeavePane(node.id)"
      @drop.prevent="store.dropOnPane(node.id)"
    >
      <canvas class="term-canvas" />
      <div v-if="activeTab" class="canvas-hint">
        <p class="hint-title">{{ activeTab.title }}</p>
        <p class="hint-sub">Canvas 2D 占位 · Phase 3 接 Rust grid 真实渲染</p>
      </div>
      <div v-else class="canvas-empty">无标签页 · 拖入 tab 或从左侧「会话管理」打开</div>

      <!-- tab 拖放放置指示（边缘分屏区 / 中心移动区） -->
      <div
        v-if="store.dropHint?.paneId === node.id"
        class="drop-indicator"
        :class="`edge-${store.dropHint.edge}`"
      />
    </div>

    <!-- tab 右键拆分菜单（Teleport 到 body，避免被 overflow 裁剪） -->
    <Teleport to="body">
      <div
        v-if="menu"
        class="tab-ctx-menu"
        :style="{ left: `${menu.x}px`, top: `${menu.y}px` }"
        @pointerdown.stop
      >
        <button class="ctx-item" @click="splitFromMenu('horizontal')">向右拆分</button>
        <button class="ctx-item" @click="splitFromMenu('vertical')">向下拆分</button>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
/* ===== split：按方向排列两个子树，child 用 flex-basis 百分比控制占比 ===== */
.pane-split {
  display: flex;
  width: 100%;
  height: 100%;
  overflow: hidden;
}
.pane-split.dir-horizontal {
  flex-direction: row;
}
.pane-split.dir-vertical {
  flex-direction: column;
}
.split-child {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  flex-grow: 0;
  flex-shrink: 0;
}

/* 分割条：1px 视觉 + 5px 命中区（半透明延伸），hover 高亮 */
.split-divider {
  position: relative;
  flex: 0 0 1px;
  background: #313244;
  z-index: 2;
}
.dir-horizontal > .split-divider {
  cursor: col-resize;
  margin: 0 -2px;
  width: 5px;
}
.dir-vertical > .split-divider {
  cursor: row-resize;
  margin: -2px 0;
  height: 5px;
}
.split-divider:hover {
  background: #89b4fa;
}

/* ===== leaf：上 TabBar 下显示区 ===== */
.pane-leaf {
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  background: #181825;
}

/* TabBar：VSCode 风格，活动 tab 顶部蓝条 */
.pane-tabbar {
  display: flex;
  align-items: stretch;
  gap: 1px;
  padding: 4px 6px 0;
  background: #1e1e2e;
  border-bottom: 1px solid #313244;
  flex-shrink: 0;
  overflow-x: auto;
}
.t-tab {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 5px 8px 5px 10px;
  max-width: 180px;
  font-size: 12px;
  color: #a6adc8;
  background: transparent;
  border: 1px solid transparent;
  border-bottom: none;
  border-radius: 6px 6px 0 0;
  cursor: pointer;
  user-select: none;
  white-space: nowrap;
}
.t-tab:hover {
  background: #31324466;
}
.t-tab.is-active {
  color: #cdd6f4;
  background: #181825;
  border-color: #313244;
  box-shadow: inset 0 2px 0 #89b4fa;
}
.t-title {
  overflow: hidden;
  text-overflow: ellipsis;
}
.t-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  border-radius: 4px;
  font-size: 14px;
  line-height: 1;
  color: #6c7086;
  flex-shrink: 0;
}
.t-close:hover {
  background: #45475a;
  color: #cdd6f4;
}

/* 显示区：canvas 灰框占满，提示文字居中 */
.pane-body {
  position: relative;
  flex: 1;
  min-height: 0;
  padding: 4px;
  overflow: hidden;
}
.term-canvas {
  width: 100%;
  height: 100%;
  display: block;
  background: #11111b;
  border: 1px solid #313244;
  border-radius: 6px;
  /* CODING_STANDARD 9.8：Canvas 独立成绘制层，布局变化不影响外部 */
  contain: paint;
}
.canvas-hint {
  position: absolute;
  inset: 4px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  pointer-events: none;
}
.hint-title {
  font-size: 14px;
  color: #cdd6f4;
}
.hint-sub {
  font-size: 11px;
  color: #6c7086;
}
.canvas-empty {
  position: absolute;
  inset: 4px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 12px;
  color: #585b70;
  pointer-events: none;
}

/* 放置指示：中心=整块高亮，四边=对应半区高亮（蓝色半透明 + 描边） */
.drop-indicator {
  position: absolute;
  pointer-events: none;
  background: rgba(137, 180, 250, 0.16);
  border: 2px solid #89b4fa;
  border-radius: 6px;
  z-index: 3;
}
.drop-indicator.edge-center {
  inset: 4px;
}
.drop-indicator.edge-left {
  left: 4px;
  top: 4px;
  bottom: 4px;
  width: 50%;
}
.drop-indicator.edge-right {
  right: 4px;
  top: 4px;
  bottom: 4px;
  width: 50%;
}
.drop-indicator.edge-top {
  top: 4px;
  left: 4px;
  right: 4px;
  height: 50%;
}
.drop-indicator.edge-bottom {
  bottom: 4px;
  left: 4px;
  right: 4px;
  height: 50%;
}
</style>

<!-- 右键菜单：Teleport 到 body，需非 scoped 样式 -->
<style>
.tab-ctx-menu {
  position: fixed;
  z-index: 9999;
  min-width: 120px;
  padding: 4px;
  background: #1e1e2e;
  border: 1px solid #45475a;
  border-radius: 8px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
}
.ctx-item {
  display: block;
  width: 100%;
  padding: 6px 12px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: #cdd6f4;
  font-size: 12px;
  text-align: left;
  cursor: pointer;
}
.ctx-item:hover {
  background: #45475a;
}
</style>
