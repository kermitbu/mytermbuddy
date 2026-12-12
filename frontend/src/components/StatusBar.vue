<script setup lang="ts">
/**
 * StatusBar —— 窗体底部状态栏（VSCode 风格）
 *
 * 显示辅助信息：字符编码、界面语言、当前活动会话、已连接主机数、群发状态等；
 * 中间承载从标题栏迁移来的轮换快捷键提示（StatusTips，点击可打开命令中心）。
 * 字符编码取自 Rust `session-list` 推送的会话元数据（后端按 shell 启动参数确定），
 * 不是前端写死的默认值；界面语言取自当前 locale（见 lib/i18n.ts）。
 */
import { computed, onUnmounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import { useAiStore } from "../stores/aiStore";
import { useConfigStore } from "../stores/configStore";
import { t } from "../lib/i18n";
import StatusTips from "./StatusTips.vue";

const pane = usePaneStore();
const session = useSessionStore();
const ai = useAiStore();
const cfg = useConfigStore();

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
 * 手动切换过编码时以覆盖值为准（CP 后缀不再展示，避免与手动值矛盾）。
 */
const activeEncoding = computed(() => {
  const id = pane.activeSessionId;
  if (!id || pane.activeTabIsBroadcast) return "—";
  const override = session.encodingOverrides[id];
  if (override) return override;
  const s = session.sessions.find((x) => x.id === id);
  if (!s?.encoding) return "—";
  return s.codePage ? `${s.encoding} · CP${s.codePage}` : s.encoding;
});

/** 可切换的显示编码：展示名即交给后端的 WHATWG 标签（encoding_rs 大小写不敏感） */
const ENCODINGS = ["UTF-8", "GBK", "GB18030", "Big5", "Shift_JIS", "EUC-JP", "EUC-KR", "Windows-1252"];

/** 只有真实终端会话可以切换编码（设置页 / 群发视图没有单会话字节流） */
const canSwitchEncoding = computed(
  () => pane.activeTabKind === "terminal" && !!pane.activeSessionId && !pane.activeTabIsBroadcast,
);

/** 当前生效的编码名（纯名称，用于菜单打勾；不含 CP 后缀） */
const currentEncodingName = computed(() => {
  const id = pane.activeSessionId;
  if (!id) return "";
  return session.encodingOverrides[id] ?? session.sessions.find((s) => s.id === id)?.encoding ?? "";
});

/**
 * 状态栏向上弹出的菜单：编码 / 语言共用同一套逻辑——
 * 按按钮矩形向上定位并夹在视口内、点菜单外关闭、Esc 关闭。
 * @param menuWidth 菜单宽度估算值，仅用于右侧夹取，避免菜单超出视口
 */
function useStatusMenu(menuWidth: number) {
  const state = ref({ open: false, left: 8, bottom: 30 });
  const btn = ref<HTMLElement | null>(null);
  const menuEl = ref<HTMLElement | null>(null);

  const onDocPointerDown = (e: PointerEvent) => {
    const target = e.target as Node | null;
    if (target && (menuEl.value?.contains(target) || btn.value?.contains(target))) return;
    close();
  };
  const onMenuKeydown = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    close();
  };

  const close = () => {
    if (!state.value.open) return;
    state.value = { ...state.value, open: false };
    window.removeEventListener("pointerdown", onDocPointerDown, true);
    window.removeEventListener("keydown", onMenuKeydown, true);
  };

  const toggle = () => {
    if (state.value.open) {
      close();
      return;
    }
    const rect = btn.value?.getBoundingClientRect();
    // 向上弹出并夹在视口内：状态栏贴底，菜单底边固定在按钮上方 6px
    const left = rect
      ? Math.min(Math.max(8, Math.round(rect.left)), Math.max(8, window.innerWidth - menuWidth))
      : 8;
    const bottom = rect ? Math.max(8, Math.round(window.innerHeight - rect.top + 6)) : 30;
    state.value = { open: true, left, bottom };
    // 下一轮事件循环再挂「点外部关闭」：WebKitGTK 下同一次物理点击里 pointerdown 可能晚于
    // click 派发，同步挂监听会让刚打开的菜单被这次点击自身的 pointerdown 立刻关掉
    setTimeout(() => {
      if (!state.value.open) return;
      window.addEventListener("pointerdown", onDocPointerDown, true);
      window.addEventListener("keydown", onMenuKeydown, true);
    }, 0);
  };

  return { state, btn, menuEl, close, toggle };
}

/** 编码菜单：fixed 定位向上弹出，避免被状态栏或侧栏裁掉 */
const enc = useStatusMenu(200);
const encMenu = enc.state;
const encBtn = enc.btn;
const encMenuEl = enc.menuEl;
const closeEncodingMenu = enc.close;
const toggleEncodingMenu = enc.toggle;

/** 语言菜单：与编码菜单同一套交互，宽度略窄 */
const lang = useStatusMenu(180);
const langMenu = lang.state;
const langBtn = lang.btn;
const langMenuEl = lang.menuEl;
const closeLanguageMenu = lang.close;
const toggleLanguageMenu = lang.toggle;

/** 可切换的界面语言：与设置页「外观 - 语言」同一份配置；菜单用本族语言名，任何界面语言下都可读 */
const LANGUAGES = [
  { id: "zh-CN", label: "简体中文" },
  { id: "en-US", label: "English" },
];

/** 选择界面语言：写入配置后由 configStore 的深 watch 即时 apply（setLocale）并防抖落盘 */
const pickLanguage = (id: string) => {
  closeLanguageMenu();
  cfg.config.language = id;
};

/**
 * 选择编码：交给后端切换该会话的字节流解码（只影响之后的输出），
 * 成功后写入覆盖值让状态栏立刻反映；失败仅记录（编码来自固定列表，失败基本是会话已关）。
 */
const pickEncoding = async (label: string) => {
  const id = pane.activeSessionId;
  closeEncodingMenu();
  if (!id) return;
  try {
    const applied = await invoke<string>("set_session_encoding", { sessionId: id, encoding: label });
    session.setEncodingOverride(id, applied);
  } catch (err) {
    console.error("set_session_encoding failed:", err);
  }
};

onUnmounted(() => {
  closeEncodingMenu();
  closeLanguageMenu();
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
      <button
        ref="encBtn"
        type="button"
        class="sb-item sb-item-btn"
        :class="{ 'sb-item-on': encMenu.open, 'sb-item-dim': !canSwitchEncoding }"
        :title="canSwitchEncoding ? t('statusBar.encodingTip') : t('statusBar.encodingDisabled')"
        @click.stop="toggleEncodingMenu"
        @keydown.enter.prevent="toggleEncodingMenu"
        @keydown.space.prevent="toggleEncodingMenu"
      >
        {{ t("statusBar.encoding") }} <b>{{ activeEncoding }}</b>
      </button>
      <span class="sb-sep" />
      <button
        ref="langBtn"
        type="button"
        class="sb-item sb-item-btn"
        :class="{ 'sb-item-on': langMenu.open }"
        :title="t('statusBar.languageTip')"
        @click.stop="toggleLanguageMenu"
        @keydown.enter.prevent="toggleLanguageMenu"
        @keydown.space.prevent="toggleLanguageMenu"
      >
        {{ t("statusBar.language") }} <b>{{ t("statusBar.localeName") }}</b>
      </button>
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
  <!-- 编码菜单：Teleport 到 body，避免被状态栏高度裁切；fixed 定位按按钮矩形向上弹出 -->
  <Teleport to="body">
    <div
      v-if="encMenu.open"
      ref="encMenuEl"
      class="sb-menu"
      :style="{ left: `${encMenu.left}px`, bottom: `${encMenu.bottom}px` }"
    >
      <div class="sb-menu-title">{{ t("statusBar.encodingMenuTitle") }}</div>
      <template v-if="canSwitchEncoding">
        <button
          v-for="enc in ENCODINGS"
          :key="enc"
          type="button"
          class="sb-menu-item"
          :class="{ 'is-current': currentEncodingName === enc }"
          @click="pickEncoding(enc)"
        >
          <span class="sb-menu-check">{{ currentEncodingName === enc ? "✓" : "" }}</span>
          {{ enc }}
        </button>
        <div class="sb-menu-hint">{{ t("statusBar.encodingMenuHint") }}</div>
      </template>
      <div v-else class="sb-menu-hint">{{ t("statusBar.encodingDisabled") }}</div>
    </div>
  </Teleport>
  <!-- 语言菜单：与编码菜单同样 Teleport 到 body 并向上弹出 -->
  <Teleport to="body">
    <div
      v-if="langMenu.open"
      ref="langMenuEl"
      class="sb-menu"
      :style="{ left: `${langMenu.left}px`, bottom: `${langMenu.bottom}px` }"
    >
      <div class="sb-menu-title">{{ t("statusBar.languageMenuTitle") }}</div>
      <button
        v-for="l in LANGUAGES"
        :key="l.id"
        type="button"
        class="sb-menu-item"
        :class="{ 'is-current': cfg.config.language === l.id }"
        @click="pickLanguage(l.id)"
      >
        <span class="sb-menu-check">{{ cfg.config.language === l.id ? "✓" : "" }}</span>
        {{ l.label }}
      </button>
    </div>
  </Teleport>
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

/* 编码项：文字按钮（保持状态栏原有密度），悬停/展开时给一层底色提示可点 */
.sb-item-btn {
  padding: 1px 4px;
  border: 0;
  border-radius: 3px;
  background: transparent;
  color: inherit;
  font: inherit;
  white-space: nowrap;
  cursor: pointer;
}
.sb-item-btn:hover:not(:disabled) {
  color: var(--fg);
  background: var(--border);
}
.sb-item-btn:disabled {
  cursor: default;
  opacity: 0.6;
}
/* 没有可切换编码的会话：仍可点击（弹出说明），但视觉上弱化 */
.sb-item-dim {
  opacity: 0.65;
}
.sb-item-on {
  color: var(--fg);
  background: var(--border);
}

/* 编码下拉菜单（Teleport 到 body） */
.sb-menu {
  position: fixed;
  z-index: 4000;
  min-width: 156px;
  padding: 4px;
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  background: var(--bg-panel);
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.25);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  user-select: none;
}
.sb-menu-title {
  padding: 4px 8px 2px;
  color: var(--fg-muted);
}
.sb-menu-item {
  display: flex;
  align-items: center;
  width: 100%;
  padding: 3px 8px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}
.sb-menu-item:hover {
  background: var(--border);
}
.sb-menu-item.is-current {
  color: var(--accent);
}
.sb-menu-check {
  width: 12px;
  flex: none;
}
.sb-menu-hint {
  max-width: 208px;
  padding: 6px 8px 2px;
  color: var(--fg-muted);
  line-height: 1.35;
  white-space: normal;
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
