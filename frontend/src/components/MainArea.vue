<script setup lang="ts">
/**
 * MainArea —— 主区（终端工作区）
 *
 * Pane 容器 + Tab Bar + Canvas 2D + 多 pane 分屏（PaneView 递归渲染）。
 * - 渲染优先级：设置页(mainPage) > pane 工作区（含普通终端 tab 与「群发」视图 tab，二者共存）
 * - 左栏会话面板选中会话 → watch 联动 paneStore.openSessionTab（已有 tab 激活，没有则新开）
 * - pane 树为空（启动未连会话 / 关掉最后一个 tab）时显示欢迎页：应用图标 + 快捷键速查，
 *   键位取自 configStore.shortcuts，随用户在设置里改键同步刷新
 *
 * 已接 Rust 后端 PTY + Term + Canvas 真实绘制。
 */
import { watch, computed, defineAsyncComponent } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import { usePanelStore } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import { useConfigStore } from "../stores/configStore";
import { normalizeCombo, splitCombos } from "../lib/shortcuts";
import { t } from "../lib/i18n";
// 设置页 / pane 树（含最重的 TerminalCanvas）首屏都不渲染：
// mainPage 默认 null、pane.root 默认 null，改为按需加载可显著缩小启动期主 bundle。
const SettingsPage = defineAsyncComponent(() => import("./SettingsPage.vue"));
const PaneView = defineAsyncComponent(() => import("./PaneView.vue"));
const session = useSessionStore();
const panel = usePanelStore();
const pane = usePaneStore();
const cfg = useConfigStore();

// 会话面板选中变化 → 打开/激活对应终端 tab（树空时自动建根 leaf）
watch(
  () => session.selectedSessionId,
  () => pane.openSessionTab(session.selectedSession),
  { immediate: true },
);

/** 欢迎页一行：动作说明 + 拆成键帽的组合键 + 悬停提示（多组组合键时列出全部） */
interface WelcomeItem {
  label: string;
  keys: string[];
  title: string;
}
/** 配置里 `Ctrl+,` 经 splitCombos / normalizeCombo 会变成 `Ctrl+Comma`，展示时还原成 `,` */
const displayKey = (k: string): string => (k === "Comma" ? "," : k);
const displayCombo = (combo: string): string =>
  combo.split("+").map((k) => displayKey(k.trim())).join("+");
/**
 * 一个动作可能配了多组快捷键（configStore 用逗号分隔，如 newTerminal="Ctrl+Shift+T,Alt+N"），
 * 界面只展示一组：优先展示首选组合（新建会话优先 Alt+N），其余放进 title 供悬停查看。
 * 拆分复用 shortcuts.ts 的 splitCombos，避免把 `Ctrl+,` 里的逗号误当成组合分隔符。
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
/** 空态快捷键速查：前四项读真实配置（改键后自动刷新），第五项是固定的主侧栏开关键（Ctrl+B） */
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
  <div class="main-area">
    <!-- 主区独立页面（VSCode 风格，如设置） -->
    <SettingsPage v-if="panel.mainPage === 'settings'" />
    <!-- pane 工作区：递归渲染 pane 树（含普通终端 tab 与「群发」视图 tab，二者共存互不覆盖）；
    树空（启动未连会话 / 最后一个 tab 关闭）显示欢迎页与快捷键速查 -->
    <div v-else class="pane-workspace">
      <PaneView v-if="pane.root" :node="pane.root" />
      <div v-else class="main-placeholder">
        <div class="welcome-head">
          <img class="welcome-logo" src="/app-icon.png" alt="MyTerm" />
          <div class="welcome-intro">
            <h1>MyTerm</h1>
            <p class="welcome-desc">{{ t("welcome.desc") }}</p>
          </div>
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

/* 空态欢迎页：图标 + 引导语 + 快捷键速查，整体居中；只在 pane 树为空时出现 */
.main-placeholder {
  flex: 1;
  min-width: 0;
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
  display: flex;
  align-items: center;
  gap: 22px;
  text-align: left;
}
.welcome-logo {
  width: 72px;
  height: 72px;
  flex-shrink: 0;
  object-fit: contain;
  border-radius: 12px;
}
.welcome-intro h1 {
  margin: 0 0 6px;
  font-size: calc(var(--ui-font-size) + 9px);
  font-weight: 600;
  color: var(--fg);
}
.welcome-intro p {
  margin: 0;
  font-size: calc(var(--ui-font-size) + 2px);
  color: var(--fg-muted);
}
.welcome-intro .welcome-desc {
  margin-top: 10px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
}

/* 空态主操作：主按钮填强调色、次按钮描边，紧挨引导语下方，第一时间可见 */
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
/* 键帽：贴合主题的浅底 + 底边略厚，模拟桌面应用里的快捷键提示 */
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
