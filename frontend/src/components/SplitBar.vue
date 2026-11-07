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
.split-bar {
  width: 4px;
  height: 100%;
  background: var(--border);
  flex-shrink: 0;
  cursor: col-resize;
  transition: background-color 0.15s;
}

.split-bar:hover,
.split-bar:active {
  background: var(--accent);
}
</style>
