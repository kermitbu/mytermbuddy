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

/** 是否已开始群发：已选目标即视为群发中（关闭群发 tab 时目标会被清空） */
const broadcasting = computed(() => session.broadcastTargetCount > 0);

/**
 * 群发按钮：
 * - 未群发 → 打开「选择群发目标」弹窗（与会话面板的新建群发按钮同一入口）；
 * - 群发中 → 切到群发视图 tab（已有则激活，并把目标数更新到标题）。
 * 不做「再点一次结束群发」：多机同时写入被误点终止的代价太大，
 * 结束仍走关闭群发 tab / 群发视图内的关闭。
 */
const onBroadcastClick = () => {
  if (broadcasting.value) pane.openBroadcastTab();
  else session.showBroadcastDialog = true;
};
const broadcastTip = computed(() =>
  broadcasting.value
    ? t("statusBar.broadcastTipOn", { count: session.broadcastTargetCount })
    : t("statusBar.broadcastTip"),
);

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
        class="sb-btn"
        :class="{ 'sb-ai-on': aiActive }"
        :disabled="!canUseAi"
        :title="canUseAi ? t('statusBar.aiModeTip') : t('statusBar.aiModeDisabled')"
        @click="toggleAi"
      >
        <svg class="sb-icon" viewBox="0 0 16 16" aria-hidden="true">
          <path
            d="M7.2 1.8l1.3 3.1 3.1 1.3-3.1 1.3-1.3 3.1-1.3-3.1L2.8 6.2l3.1-1.3zM12.4 9.6l.8 1.9 1.9.8-1.9.8-.8 1.9-.8-1.9-1.9-.8 1.9-.8z"
          />
        </svg>
        {{ aiActive ? t("statusBar.aiModeOn") : t("statusBar.aiMode") }}
      </button>
      <span class="sb-sep" />
      <button
        type="button"
        class="sb-btn"
        :class="{ 'sb-bc-on': broadcasting }"
        :title="broadcastTip"
        @click="onBroadcastClick"
      >
        {{ t("statusBar.broadcast") }}
        {{ broadcasting ? t("statusBar.broadcastOn") : t("statusBar.broadcastOff") }}
      </button>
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

/* 状态栏按钮（AI 模式 / 群发）：常驻可点击，悬停加深描边；开启时用主题色描边提示状态 */
.sb-btn {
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
.sb-btn:hover:not(:disabled) {
  color: var(--fg);
  border-color: var(--border-strong);
}
.sb-btn:disabled {
  opacity: 0.45;
  cursor: default;
}
/* AI 模式开启：accent 描边 */
.sb-ai-on {
  color: var(--accent);
  border-color: var(--accent);
}
/* 群发进行中：warning 描边，与群发提示的告警语义一致 */
.sb-bc-on {
  color: var(--warning);
  border-color: var(--warning);
}
.sb-icon {
  width: 12px;
  height: 12px;
  fill: currentColor;
  flex-shrink: 0;
}
</style>
