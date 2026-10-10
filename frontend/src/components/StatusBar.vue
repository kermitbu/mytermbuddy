<script setup lang="ts">
/**
 * StatusBar —— 窗体底部状态栏（VSCode 风格）
 *
 * 显示辅助信息：字符编码、界面语言、当前活动会话、已连接主机数、群发状态等。
 * 纯前端展示（编码/语言为当前硬编码默认值，后续 Phase 7 config 可覆盖）。
 */
import { computed } from "vue";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";

const pane = usePaneStore();
const session = useSessionStore();

/** 当前活动具体会话的展示名（群发会话 / 无会话时为「无」） */
const activeSessionName = computed(() => {
  const id = pane.activeSessionId;
  if (!id) return "无";
  return session.sessions.find((s) => s.id === id)?.name ?? id;
});

/** 是否处于群发会话（活动会话名标注「群发」语境） */
const inBroadcast = computed(() => pane.activeTabIsBroadcast);
</script>

<template>
  <footer class="status-bar">
    <div class="sb-left">
      <span class="sb-item">编码 <b>UTF-8</b></span>
      <span class="sb-sep" />
      <span class="sb-item">语言 <b>简体中文</b></span>
      <span class="sb-sep" />
      <span class="sb-item">活动会话 <b>{{ activeSessionName }}</b></span>
    </div>
    <div class="sb-right">
      <span class="sb-item" :class="{ 'sb-on': inBroadcast }">
        群发 {{ inBroadcast ? "进行中" : "未启用" }}
      </span>
      <span class="sb-sep" />
      <span class="sb-item">已连接主机 <b>{{ session.connectedHostList.length }}</b></span>
    </div>
  </footer>
</template>

<style scoped>
.status-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 24px;
  flex-shrink: 0;
  padding: 0 12px;
  background: #181825;
  border-top: 1px solid #313244;
  color: #a6adc8;
  font-size: 12px;
  user-select: none;
}

.sb-left,
.sb-right {
  display: flex;
  align-items: center;
  gap: 8px;
}

.sb-item {
  white-space: nowrap;
}

.sb-item b {
  color: #cdd6f4;
  font-weight: 600;
}

.sb-sep {
  width: 1px;
  height: 12px;
  background: #313244;
}

/* 群发进行中：高亮提示 */
.sb-item.sb-on {
  color: #f9e2af;
}
.sb-item.sb-on b {
  color: #f9e2af;
}
</style>
