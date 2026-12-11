<script setup lang="ts">
/**
 * SplitBar —— 纯可视分割条（拖拽逻辑由 App.vue 在父容器里处理）
 *
 * 仅负责显示一条可拖拽的竖线，cursor 和 hover 效果。
 * 真正的 pointer 事件处理在 App.vue 里（保证和整个窗口同步）。
 */
</script>

<template>
  <div class="split-bar" />
</template>

<style scoped>
/* VSCode 式分割条：视觉上是一条透明间隙，悬停/拖拽时才出现 1px 强调线。
   左侧卡片与主区之间正是用这条间隙留出「浮层」空隙，不使用实心灰条，避免卡片旁边
   再出现一条与边框竞争的粗线。 */
.split-bar {
  position: relative;
  width: 4px;
  height: 100%;
  background: transparent;
  flex-shrink: 0;
  cursor: col-resize;
}

.split-bar::after {
  content: "";
  position: absolute;
  top: 0;
  bottom: 0;
  left: calc(50% - 0.5px);
  width: 1px;
  background: transparent;
  transition: background-color 0.15s;
}

.split-bar:hover::after,
.split-bar:active::after {
  background: var(--accent);
}
</style>
