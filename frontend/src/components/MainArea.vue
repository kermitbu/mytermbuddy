<script setup lang="ts">
/**
 * MainArea —— 主区（终端工作区）
 *
 * Pane 容器 + Tab Bar + Canvas 2D + 多 pane 分屏（PaneView 递归渲染）。
 * - 主区只渲染 pane 工作区：普通终端 tab 与「欢迎」/「群发」/「设置」视图 tab 共存于同一条顶层标签栏
 * - 左栏会话面板选中会话 → watch 联动 paneStore.openSessionTab（已有 tab 激活，没有则新开）
 * - pane 树为空（极端情况：欢迎标签也被关闭）时显示欢迎页；欢迎内容与「欢迎」标签共用 WelcomeView
 */
import { watch, defineAsyncComponent } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import { usePaneStore } from "../stores/paneStore";
import WelcomeView from "./WelcomeView.vue";

// pane 树（含最重的 TerminalCanvas 与设置页）首屏不渲染：pane.root 默认 null，
// 改为按需加载可显著缩小启动期主 bundle。
const PaneView = defineAsyncComponent(() => import("./PaneView.vue"));
const session = useSessionStore();
const pane = usePaneStore();

// 会话面板选中变化 → 打开/激活对应终端 tab（树空时自动建根 leaf）
watch(
  () => session.selectedSessionId,
  () => pane.openSessionTab(session.selectedSession),
  { immediate: true },
);
</script>

<template>
  <div class="main-area">
    <!-- pane 工作区：递归渲染 pane 树（含普通终端 tab 与欢迎/群发/设置视图 tab，共存互不覆盖） -->
    <div class="pane-workspace">
      <PaneView v-if="pane.root" :node="pane.root" />
      <WelcomeView v-else />
    </div>
  </div>
</template>

<style scoped>
.main-area {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  align-items: stretch;
  background: var(--bg-base);
  overflow: hidden;
}

/* pane 工作区占满主区 */
.pane-workspace {
  flex: 1;
  min-width: 0;
  display: flex;
  overflow: hidden;
}
</style>
