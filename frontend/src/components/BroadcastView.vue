<script setup lang="ts">
/**
 * BroadcastView —— 命令群发分块视图（作为「群发」tab 的内容，位于 pane 系统内，
 * 与用户原有的终端 tab 平级共存，互不覆盖）。
 *
 * 渲染：勾选的每台目标主机一块（头部主机名 + 群发目标标 + 实时终端画布）。
 * 执行：每块内嵌 TerminalCanvas，使用该目标的独立群发会话（bc_ 前缀，
 *       挂载时按连接参数幂等 create_session / create_ssh_session → 立即显示提示符）；
 *       底部 BroadcastBar 回车即把命令写入各群发会话 PTY，输出经 session-output
 *       事件实时回显在画布上。独立会话不与主区 tab 共用 PTY，避免双画布争抢 resize
 *       导致输出错乱；群发命令也不会污染 vim/top 等交互会话。
 */
import { computed } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import TerminalCanvas from "./TerminalCanvas.vue";
import { t } from "../lib/i18n";

const session = useSessionStore();

/** 分块网格布局：≤3 台单行铺开（2→左右、3→左中右），≥4 台按 ceil(√n) 列折行 */
const gridStyle = computed(() => {
  const n = session.broadcastTargets.length;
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
    <div v-for="target in session.broadcastTargets" :key="target.key" class="bpane">
      <div class="bpane-head">
        <span class="bpane-dot" />
        <span class="bpane-title">{{ target.label }}</span>
        <span class="bpane-badge">{{ target.kind === "session" ? t("broadcast.tagSession") : t("broadcast.tagHost") }}</span>
      </div>
      <div class="bpane-body">
        <!-- 实时画布：所有目标均为独立 bc_ 会话（携带各自连接参数创建），active=false
             不自动抢焦点，点击分块即可本地键入。 -->
        <TerminalCanvas
          :session-id="target.sessionId"
          :host-id="target.hostId ?? ''"
          :session-name="target.label"
          :shell="target.shell"
          :cwd="target.cwd"
          :ssh="target.ssh"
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
  background: var(--border);
}

.bpane {
  background: var(--bg-panel);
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
  background: var(--bg-elevated);
  border-bottom: 1px solid var(--border);
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
  flex-shrink: 0;
}

.bpane-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--success);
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
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--accent);
  border: 1px solid var(--accent);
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
  background: var(--bg-base);
}
</style>
