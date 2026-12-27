<script setup lang="ts">
/**
 * WelcomeView —— 欢迎页内容（应用介绍 + 主操作 + 常用快捷键速查）
 *
 * 两处复用，保证「欢迎标签」与主区空态完全一致：
 * - MainArea：pane 树为空时的空态占位
 * - PaneView：启动占位「欢迎」标签的内容
 * 快捷键取 configStore.shortcuts，用户在设置里改键后同步刷新。
 */
import { computed } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import { usePaneStore } from "../stores/paneStore";
import { useConfigStore } from "../stores/configStore";
import { normalizeCombo, splitCombos } from "../lib/shortcuts";
import { t } from "../lib/i18n";

/** 欢迎页一行：动作说明 + 拆成键帽的组合键 + 悬停提示（多组组合键时列出全部） */
interface WelcomeItem {
  label: string;
  keys: string[];
  title: string;
}

const session = useSessionStore();
const pane = usePaneStore();
const cfg = useConfigStore();

/** 配置里 `Alt+,` 经 splitCombos / normalizeCombo 会变成 `Alt+Comma`，展示时还原成 `,` */
const displayKey = (k: string): string => (k === "Comma" ? "," : k);
const displayCombo = (combo: string): string =>
  combo.split("+").map((k) => displayKey(k.trim())).join("+");

/**
 * 一个动作可能配了多组快捷键（configStore 用逗号分隔，如 newTerminal="Ctrl+Shift+T,Alt+N"），
 * 界面只展示一组：优先展示首选组合（新建会话优先 Alt+N），其余放进 title 供悬停查看。
 */
const splitShortcut = (combos: string, preferred?: string) => {
  const list = splitCombos(combos).map((s) => normalizeCombo(s.trim())).filter(Boolean);
  const hit = preferred ? list.find((c) => c.toLowerCase() === preferred.toLowerCase()) : undefined;
  const shown = hit ?? list[0] ?? "";
  return {
    keys: shown.split("+").map((k) => displayKey(k.trim())).filter(Boolean),
    title:
      list.length > 1
        ? t("welcome.combos", { list: list.map(displayCombo).join(" / ") })
        : displayCombo(shown),
  };
};

/** 空态快捷键速查：前五项读真实配置（改键后自动刷新），第六项是固定的主侧栏开关键（Ctrl+B） */
const welcomeItems = computed<WelcomeItem[]>(() => {
  const sc = cfg.config.shortcuts;
  const fromConfig = (label: string, combos: string, preferred?: string): WelcomeItem => ({
    label,
    ...splitShortcut(combos, preferred),
  });
  return [
    fromConfig(t("welcome.item.newTerminal"), sc.newTerminal, "Alt+N"),
    fromConfig(t("welcome.item.commandPalette"), sc.commandPalette),
    fromConfig(t("welcome.item.search"), sc.search),
    fromConfig(t("welcome.item.settings"), sc.openSettings),
    fromConfig(t("welcome.item.aiMode"), sc.aiMode, "Alt+I"),
    {
      label: t("welcome.item.toggleSidebar"),
      keys: ["Ctrl", "B"],
      title: t("welcome.item.toggleSidebarTitle"),
    },
  ];
});

/** 空态主操作：添加主机（SSH 连接）走全局 NewHostDialog；新建本地终端走默认 shell */
const addHost = () => session.requestCreateHost();
const newLocalTerminal = () => pane.openDefaultTerminal();
</script>

<template>
  <div class="main-placeholder">
    <div class="welcome-head">
      <h1>MyTermBuddy</h1>
      <p class="welcome-desc">{{ t("welcome.desc") }}</p>
    </div>
    <!-- 空态主操作：把「添加主机」提到最显眼处，避免入口藏在侧栏 hover 里 -->
    <div class="welcome-actions">
      <button class="welcome-primary" @click="addHost">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
        {{ t("welcome.addHost") }}
      </button>
      <button class="welcome-secondary" @click="newLocalTerminal">{{ t("welcome.newTerminal") }}</button>
    </div>
    <div class="welcome-shortcuts">
      <div v-for="it in welcomeItems" :key="it.label" class="welcome-row" :title="it.title">
        <span class="welcome-label">{{ it.label }}</span>
        <span class="welcome-keys">
          <template v-for="(k, i) in it.keys" :key="`${it.label}-${i}`">
            <span v-if="i" class="welcome-plus">+</span>
            <kbd class="welcome-key">{{ k }}</kbd>
          </template>
        </span>
      </div>
    </div>
    <p class="welcome-foot">{{ t("welcome.foot") }}</p>
  </div>
</template>

<style scoped>
/* 欢迎页：标题 + 引导语 + 快捷键速查，整体居中 */
.main-placeholder {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 26px;
  padding: 24px;
  overflow: auto;
  color: var(--fg-dim);
  user-select: none;
}

.welcome-head {
  text-align: center;
}
.welcome-head h1 {
  margin: 0 0 6px;
  font-size: calc(var(--ui-font-size) + 9px);
  font-weight: 600;
  color: var(--fg);
}
.welcome-head .welcome-desc {
  margin: 0;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
}

.welcome-actions {
  display: flex;
  flex-direction: column;
  align-items: stretch;
  gap: 10px;
  width: min(280px, 100%);
}
.welcome-primary,
.welcome-secondary {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  width: 100%;
  padding: 9px 16px;
  border-radius: 6px;
  font-family: inherit;
  font-size: calc(var(--ui-font-size) + 1px);
  cursor: pointer;
  transition: filter 0.12s ease, background 0.12s ease;
}
.welcome-primary svg {
  width: 15px;
  height: 15px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.6;
  stroke-linecap: round;
}
.welcome-primary {
  border: 1px solid var(--accent);
  background: var(--accent);
  color: #fff;
  font-weight: 600;
}
.welcome-primary:hover {
  filter: brightness(1.12);
}
.welcome-secondary {
  border: 1px solid var(--border-strong);
  background: var(--bg-elevated);
  color: var(--fg);
}
.welcome-secondary:hover {
  background: var(--bg-hover, var(--bg-elevated));
}

.welcome-shortcuts {
  display: flex;
  flex-direction: column;
  gap: 9px;
  width: min(360px, 100%);
}
.welcome-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 32px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-muted);
}
.welcome-keys {
  display: flex;
  align-items: center;
  gap: 5px;
  flex-shrink: 0;
}
.welcome-key {
  min-width: 22px;
  padding: 2px 7px;
  border: 1px solid var(--border-strong);
  border-bottom-width: 2px;
  border-radius: 5px;
  background: var(--bg-elevated);
  color: var(--fg);
  font-family: inherit;
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.4;
  text-align: center;
}
.welcome-plus {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
.welcome-foot {
  margin: 0;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
}
</style>
