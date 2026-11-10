<script setup lang="ts">
/**
 * MainArea —— 主区（终端工作区）
 *
 * Phase 2：Pane 容器 + Tab Bar + Canvas 2D 灰框占位 + 多 pane 分屏（PaneView 递归渲染）。
 * - 渲染优先级：设置页(mainPage) > pane 工作区（含普通终端 tab 与「群发」视图 tab，二者共存）
 * - 左栏会话面板选中会话 → watch 联动 paneStore.openSessionTab（已有 tab 激活，没有则新开）
 * - pane 树为空时显示空态占位
 *
 * Phase 3 才接 Rust 后端 PTY + Term + Canvas 真实绘制。
 */
import { watch, defineAsyncComponent } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import { usePanelStore } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import { getPanelIconSvg } from "./icons";
// 设置页 / 主题页 / pane 树（含最重的 TerminalCanvas）首屏都不渲染：
// mainPage 默认 null、pane.root 默认 null，改为按需加载可显著缩小启动期主 bundle。
const SettingsPage = defineAsyncComponent(() => import("./SettingsPage.vue"));
const ThemePage = defineAsyncComponent(() => import("./ThemePage.vue"));
const PaneView = defineAsyncComponent(() => import("./PaneView.vue"));
const session = useSessionStore();
const panel = usePanelStore();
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
    <!-- 主区独立页面（VSCode 风格，如设置/主题） -->
    <SettingsPage v-if="panel.mainPage === 'settings'" />
    <ThemePage v-else-if="panel.mainPage === 'theme'" />
    <!-- pane 工作区：递归渲染 pane 树（含普通终端 tab 与「群发」视图 tab，二者共存互不覆盖）；
    // 树空显示占位 -->
    <div v-else class="pane-workspace">
      <PaneView v-if="pane.root" :node="pane.root" />
      <div v-else class="main-placeholder">
        <div class="placeholder-icon" v-html="getPanelIconSvg('sessions')" />
        <div class="placeholder-text">
          <h2>主区（终端区域）</h2>
          <p>在左侧「会话管理」选择一个会话以打开终端</p>
        </div>
      </div>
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

.main-placeholder {
  flex: 1;
  text-align: center;
  align-self: center;
  color: var(--fg-dim);
}

.placeholder-icon {
  margin-bottom: 16px;
  display: flex;
  justify-content: center;
}
.placeholder-icon :deep(.codicon) {
  width: 48px;
  height: 48px;
}

.placeholder-text h2 {
  margin: 0 0 12px 0;
  font-size: calc(var(--ui-font-size) + 5px);
  color: var(--fg);
}

.placeholder-text p {
  margin: 4px 0;
  font-size: calc(var(--ui-font-size) - 1px);
}
</style>
