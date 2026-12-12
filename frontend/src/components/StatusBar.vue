<script setup lang="ts">
/**
 * StatusBar —— 窗体底部状态栏（VSCode 风格）
 *
 * 显示辅助信息：字符编码、界面语言、当前活动会话、已连接主机数、群发状态等；
 * 中间承载从标题栏迁移来的轮换快捷键提示（StatusTips，点击可打开命令中心）。
 * 字符编码取自 Rust `session-list` 推送的会话元数据（后端按 shell 启动参数确定），
 * 不是前端写死的默认值；界面语言取自当前 locale（见 lib/i18n.ts）。
 */
import { computed } from "vue";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import { useAiStore } from "../stores/aiStore";
import { t } from "../lib/i18n";
import StatusTips from "./StatusTips.vue";

const pane = usePaneStore();
const session = useSessionStore();
const ai = useAiStore();

/** 当前活动具体会话的展示名（群发会话 / 无会话时为「无」） */
const activeSessionName = computed(() => {
  const id = pane.activeSessionId;
  if (!id) return t("statusBar.none");
  return session.sessions.find((s) => s.id === id)?.name ?? id;
});

/**
 * 当前活动会话的真实字节流编码。
 * CMD 会话启动时后端执行 chcp 65001，显示「UTF-8 · CP65001」；其余会话显示编码名；
 * 群发会话 / 无会话 / 尚未收到 session-list 时显示「—」，避免把默认值误报成真实值。
 */
const activeEncoding = computed(() => {
  const id = pane.activeSessionId;
  if (!id || pane.activeTabIsBroadcast) return "—";
  const s = session.sessions.find((x) => x.id === id);
  if (!s?.encoding) return "—";
  return s.codePage ? `${s.encoding} · CP${s.codePage}` : s.encoding;
});

/** 是否处于群发会话（活动会话名标注「群发」语境） */
const inBroadcast = computed(() => pane.activeTabIsBroadcast);

/**
 * AI 模式入口按钮：
 * - 只有活动 tab 是终端且带真实会话时才可用（设置页 / 群发视图没有可交互会话，
 *   与 App.vue 里 aiMode 快捷键的守卫一致）；
 * - 点击走 ai.toggle：同一会话再点 = 退出，切到别的会话点击 = 切到该会话；
 * - 进入后 TerminalCanvas 的 watch(aiActive) 会把焦点交还终端 IME 层，可直接打字。
 */
const canUseAi = computed(() => pane.activeTabKind === "terminal" && !!pane.activeSessionId);
const aiActive = computed(
  () => ai.visible && !!pane.activeSessionId && ai.targetSessionId === pane.activeSessionId,
);
const toggleAi = () => {
  if (!canUseAi.value) return;
  ai.toggle(pane.activeSessionId ?? undefined);
};
</script>

<template>
  <footer class="status-bar">
    <div class="sb-left">
      <span class="sb-item">{{ t("statusBar.encoding") }} <b>{{ activeEncoding }}</b></span>
      <span class="sb-sep" />
      <span class="sb-item">{{ t("statusBar.language") }} <b>{{ t("statusBar.localeName") }}</b></span>
      <span class="sb-sep" />
      <span class="sb-item">{{ t("statusBar.activeSession") }} <b>{{ activeSessionName }}</b></span>
    </div>
    <!-- 中间：轮换快捷键提示（原标题栏命令中心的静置提示） -->
    <StatusTips />
    <div class="sb-right">
      <button
        type="button"
        class="sb-ai"
        :class="{ 'sb-ai-on': aiActive }"
        :disabled="!canUseAi"
        :title="canUseAi ? t('statusBar.aiModeTip') : t('statusBar.aiModeDisabled')"
        @click="toggleAi"
      >
        <svg class="sb-ai-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path
            d="M7.2 1.8l1.3 3.1 3.1 1.3-3.1 1.3-1.3 3.1-1.3-3.1L2.8 6.2l3.1-1.3zM12.4 9.6l.8 1.9 1.9.8-1.9.8-.8 1.9-.8-1.9-1.9-.8 1.9-.8z"
          />
        </svg>
        {{ aiActive ? t("statusBar.aiModeOn") : t("statusBar.aiMode") }}
      </button>
      <span class="sb-sep" />
      <span class="sb-item" :class="{ 'sb-on': inBroadcast }">
        {{ t("statusBar.broadcast") }}
        {{ inBroadcast ? t("statusBar.broadcastOn") : t("statusBar.broadcastOff") }}
      </span>
      <span class="sb-sep" />
      <span class="sb-item">
        {{ t("statusBar.connectedHosts") }} <b>{{ session.connectedHostList.length }}</b>
      </span>
    </div>
  </footer>
</template>

<style scoped>
.status-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  min-height: 24px;
  flex-shrink: 0;
  padding: 0 12px;
  background: var(--bg-panel);
  border-top: 1px solid var(--border);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  user-select: none;
}

.sb-left,
.sb-right {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
}

.sb-item {
  white-space: nowrap;
}

.sb-item b {
  color: var(--fg);
  font-weight: 600;
}

.sb-sep {
  width: 1px;
  height: 12px;
  background: var(--border);
}

/* 群发进行中：高亮提示 */
.sb-item.sb-on {
  color: var(--warning);
}
.sb-item.sb-on b {
  color: var(--warning);
}

/* AI 模式入口：常驻可点击，开启时用 accent 描边提示当前处于 AI 模式 */
.sb-ai {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 1px 6px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: transparent;
  color: var(--fg-muted);
  font: inherit;
  white-space: nowrap;
  cursor: pointer;
}
.sb-ai:hover:not(:disabled) {
  color: var(--fg);
  border-color: var(--border-strong);
}
.sb-ai:disabled {
  opacity: 0.45;
  cursor: default;
}
.sb-ai-on {
  color: var(--accent);
  border-color: var(--accent);
}
.sb-ai-icon {
  width: 12px;
  height: 12px;
  fill: currentColor;
  flex-shrink: 0;
}
</style>
