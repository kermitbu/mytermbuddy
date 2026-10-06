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
import { computed } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import { usePanelStore } from "../stores/panelStore";
import { getPanelIconSvg } from "./icons";
import SettingsPage from "./SettingsPage.vue";
const session = useSessionStore();
const panel = usePanelStore();

/**
 * 命令群发分块网格布局：
 * ≤3 台单行铺开（2→左右、3→左中右），≥4 台按 ceil(√n) 列折行（4→田字、5~6→3列2行…）
 */
const broadcastGridStyle = computed(() => {
  const n = session.broadcastTargetHosts.length;
  const cols = n <= 3 ? n : Math.ceil(Math.sqrt(n));
  const rows = Math.ceil(n / cols);
  return {
    gridTemplateColumns: `repeat(${cols}, 1fr)`,
    gridTemplateRows: `repeat(${rows}, 1fr)`,
  };
});
</script>

<template>
  <div class="main-area">
    <!-- 主区独立页面（VSCode 风格，如设置；Phase 2 会被正式 Tab 系统替代） -->
    <SettingsPage v-if="panel.mainPage === 'settings'" />
    <template v-else>
      <!-- 命令群发视图：勾选目标后自动分块（不复用会话 pane），Phase 4 在此接各主机实时输出 -->
      <div
        v-if="session.broadcastTargetHosts.length"
        class="broadcast-grid"
        :style="broadcastGridStyle"
      >
        <div
          v-for="h in session.broadcastTargetHosts"
          :key="h.id"
          class="bpane"
        >
          <div class="bpane-head">
            <span class="bpane-dot" />
            <span class="bpane-title">{{ h.name }}</span>
            <span class="bpane-badge">群发目标</span>
          </div>
          <div class="bpane-body">
            <template v-if="session.lastBroadcast">
              <div class="bpane-cmd">$ {{ session.lastBroadcast.command }}</div>
              <div class="bpane-out">
                （Phase 4 接真实执行，此处实时显示 {{ h.name }} 的输出）
              </div>
            </template>
            <div v-else class="bpane-wait">等待群发命令…（在左栏输入并发送）</div>
          </div>
        </div>
      </div>
      <div v-else-if="session.selectedSession" class="main-placeholder">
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

/* 命令群发分块：1px 缝隙 + 深底色形成分隔线观感，每块独立头部与滚动输出区 */
.broadcast-grid {
  width: 100%;
  height: 100%;
  display: grid;
  gap: 1px;
  padding: 1px;
  background: #313244;
}
.bpane {
  background: #181825;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}
.bpane-head {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  background: #1e1e2e;
  border-bottom: 1px solid #313244;
  font-size: 12px;
  color: #cdd6f4;
  flex-shrink: 0;
}
.bpane-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #a6e3a1;
  flex-shrink: 0;
}
.bpane-title {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.bpane-badge {
  margin-left: auto;
  flex-shrink: 0;
  font-size: 10px;
  color: #89b4fa;
  border: 1px solid #89b4fa;
  border-radius: 3px;
  padding: 0 4px;
  line-height: 14px;
}
.bpane-body {
  flex: 1;
  overflow: auto;
  padding: 8px 10px;
  font-family: Consolas, "Courier New", monospace;
  font-size: 12px;
  line-height: 1.6;
  color: #cdd6f4;
}
.bpane-cmd {
  color: #a6e3a1;
  margin-bottom: 6px;
  word-break: break-all;
}
.bpane-out,
.bpane-wait {
  color: #6c7086;
  font-style: italic;
}
.bpane-wait {
  color: #585b70;
}
</style>
