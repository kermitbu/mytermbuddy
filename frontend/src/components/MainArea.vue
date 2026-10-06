<script setup lang="ts">
/**
 * MainArea —— 主区（终端区域占位）
 *
 * Phase 1：纯占位（没有 Pane、没有 Tab Bar、没有 Canvas 2D）。
 * Phase 2 才添加 Pane 容器 + Tab Bar + Canvas 灰框 + 拖拽分屏。
 *
 * Phase 3 才接 Rust 后端 PTY + Term + Canvas 真实绘制。
 *
 * 当前根据「会话管理」选中的会话显示占位内容；打开主区页面（如设置）时整页替换占位。
 */
import { useSessionStore } from "../stores/sessionStore";
import { usePanelStore } from "../stores/panelStore";
import { getPanelIconSvg } from "./icons";
import SettingsPage from "./SettingsPage.vue";
const session = useSessionStore();
const panel = usePanelStore();
</script>

<template>
  <div class="main-area">
    <!-- 主区独立页面（VSCode 风格，如设置；Phase 2 会被正式 Tab 系统替代） -->
    <SettingsPage v-if="panel.mainPage === 'settings'" />
    <template v-else>
      <div v-if="session.selectedSession" class="main-placeholder">
        <div class="placeholder-icon" v-html="getPanelIconSvg('sessions')" />
        <div class="placeholder-text">
          <h2>会话：{{ session.selectedSession.name }}</h2>
          <p>主机：{{ session.selectedHost?.name ?? "—" }}</p>
          <p>Phase 2 实现：Pane + Tab Bar + Canvas 2D 灰框 + 拖拽分屏</p>
          <p>Phase 3 实现：本地 PTY + Term + Canvas 真实字符绘制</p>
        </div>
      </div>
      <div v-else class="main-placeholder">
        <div class="placeholder-icon" v-html="getPanelIconSvg('sessions')" />
        <div class="placeholder-text">
          <h2>主区（终端区域）</h2>
          <p>在左侧「会话管理」选择一个会话以打开终端</p>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.main-area {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  background: #11111b;
  overflow: hidden;
}

.main-placeholder {
  text-align: center;
  color: #6c7086;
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
  font-size: 18px;
  color: #cdd6f4;
}

.placeholder-text p {
  margin: 4px 0;
  font-size: 12px;
}
</style>
