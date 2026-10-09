<script setup lang="ts">
/**
 * BroadcastView —— 命令群发分块视图（作为「群发」tab 的内容，位于 pane 系统内，
 * 与用户原有的终端 tab 平级共存，互不覆盖）。
 *
 * 渲染：勾选的每台目标主机一块（头部主机名 + 群发目标标 + 实时终端画布）。
 * 执行：每块内嵌 TerminalCanvas，使用该主机专属的群发会话（bc_<hostId>，
 *       挂载时幂等 create_session → 立即显示提示符）；底部 BroadcastBar 回车
 *       即把命令写入各群发会话 PTY，输出经 session-output 事件实时回显在画布上。
 *       独立会话与用户已开的交互 tab 隔离，群发命令不会污染 vim/top 等会话。
 */
import { computed } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import TerminalCanvas from "./TerminalCanvas.vue";

const session = useSessionStore();

/** 分块网格布局：≤3 台单行铺开（2→左右、3→左中右），≥4 台按 ceil(√n) 列折行 */
const gridStyle = computed(() => {
  const n = session.broadcastTargetHosts.length;
  const cols = n <= 3 ? n : Math.ceil(Math.sqrt(n));
  const rows = Math.ceil(n / cols);
  return {
    gridTemplateColumns: `repeat(${cols}, 1fr)`,
    gridTemplateRows: `repeat($rows, 1fr)`,
  };
});
</script>

<template>
  <div class="broadcast-grid" :style="gridStyle">
    <div v-for="h in session.broadcastTargetHosts" :key="h.id" class="bpane">
      <div class="bpane-head">
        <span class="bpane-dot" />
        <span class="bpane-title">{{ h.name }}</span>
        <span class="bpane-badge">群发目标</span>
      </div>
      <div class="bpane-body">
        <!-- 专属群发会话的实时画布；active=false 不自动抢焦点，点击分块即可本地键入。
             hostId/sessionName/shell 传真实主机信息：避免后端把 bc_ 会话误注册成新主机，
             并让群发会话使用与主机一致的 shell（不传则后端按平台默认起 PowerShell） -->
        <TerminalCanvas
          :session-id="session.broadcastSessionIdOf(h.id)"
          :host-id="h.id"
          :session-name="h.name"
          :shell="h.shell"
          :active="false"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
/* 群发分块：1px 缝隙 + 深底色形成分隔线观感，每块独立头部与实时终端区 */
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

/* 终端画布自绘铺满（无 padding/字体样式，交给 TerminalCanvas 的 DPR 渲染） */
.bpane-body {
  flex: 1;
  min-height: 0;
  display: flex;
  overflow: hidden;
  background: #11111b;
}
</style>
