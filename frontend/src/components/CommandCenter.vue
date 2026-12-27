<script setup lang="ts">
/**
 * CommandCenter —— 命令中心（Ctrl+Shift+P 浮层）
 *
 * 布局调整后不再常驻标题栏：标题栏腾给「主机标签页」，静置快捷键提示移至底部状态栏。
 * 本组件只在用户按下命令中心快捷键（或点击状态栏提示）时以居中浮层出现，
 * 可搜「命令 / 主机 / 会话 / 历史命令」，↑↓ 选择、Enter 执行、Esc 收起、点击遮罩关闭。
 *
 * 焦点：打开前记录活动元素（通常是终端 IME），关闭时归还，避免用户多点一次。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useConfigStore } from "../stores/configStore";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import { useCommandHistoryStore } from "../stores/commandHistoryStore";
import { useCommandItems } from "../lib/commands";
import { comboMatches, isTypingTarget } from "../lib/shortcuts";
import { t } from "../lib/i18n";

const cfg = useConfigStore();
const pane = usePaneStore();
const session = useSessionStore();
const history = useCommandHistoryStore();
const commandItems = useCommandItems();

interface ResultItem {
  id: string;
  label: string;
  group: string;
  hint?: string;
  run: () => void;
}

const opened = ref(false);
const query = ref("");
const activeIndex = ref(0);
const inputEl = ref<HTMLInputElement | null>(null);
const panelEl = ref<HTMLElement | null>(null);
const listEl = ref<HTMLElement | null>(null);
/** 打开前的焦点元素，关闭时还给终端 / 原输入框 */
let restoreFocus: HTMLElement | null = null;

/** 主机：已有该主机的 tab 就激活，否则按既有逻辑开新终端 */
const openHost = (id: string) => {
  const existing = pane.collectTabs().find((x) => x.tab.hostId === id);
  if (existing) {
    pane.activateTab(existing.paneId, existing.tab.id);
    return;
  }
  const h = session.allHosts.find((x) => x.id === id);
  if (h) session.openHostNewTab(h);
};

/** 与命令历史面板一致：写入活动会话并回车重执行 */
const rerun = (command: string) => {
  const sid = pane.activeSessionId;
  if (!sid) return;
  invoke("write_session", { sessionId: sid, text: `${command}\r` }).catch((err) =>
    console.warn("write_session failed:", err),
  );
};

const results = computed<ResultItem[]>(() => {
  const q = query.value.trim().toLowerCase();
  const hit = (s: string) => !q || s.toLowerCase().includes(q);
  const out: ResultItem[] = [];
  for (const c of commandItems.value) {
    // 按当前语言的文案匹配，英文界面下可按英文搜索
    const label = t(c.labelKey, c.labelParams);
    const group = t(c.groupKey);
    if (hit(label) || hit(group)) {
      out.push({ id: `cmd-${c.id}`, label, group, hint: c.hint, run: c.run });
    }
  }
  for (const h of session.allHosts) {
    if (hit(h.name) || (h.address ? hit(h.address) : false)) {
      out.push({
        id: `host-${h.id}`,
        label: h.name,
        group: t("palette.groupHost"),
        hint: h.address ?? h.shell ?? "",
        run: () => openHost(h.id),
      });
    }
  }
  for (const s of session.sessions) {
    if (hit(s.name)) {
      out.push({
        id: `session-${s.id}`,
        label: s.name,
        group: t("palette.groupSession"),
        run: () => pane.openSessionTab({ id: s.id, name: s.name, hostId: s.hostId }),
      });
    }
  }
  // 历史只在有查询且存在活动终端时出现，避免空查询刷屏、也避免无终端时点了没反应
  if (q && pane.activeSessionId) {
    for (const e of history.search(q).slice(0, 6)) {
      out.push({
        id: `hist-${e.id}`,
        label: e.command,
        group: t("palette.groupHistory"),
        hint: t("palette.rerun"),
        run: () => rerun(e.command),
      });
    }
  }
  return out.slice(0, 40);
});

watch(query, () => {
  activeIndex.value = 0;
});
watch(results, (next) => {
  if (activeIndex.value >= next.length) activeIndex.value = 0;
});

/** 当前可见终端的 IME 承载层：打开前焦点所在菜单项即将卸载时作为回退目标 */
function visibleImeEl(): HTMLElement | null {
  for (const el of document.querySelectorAll<HTMLElement>(".term-ime")) {
    if (el.isConnected && el.offsetParent !== null) return el;
  }
  return null;
}

/** 打开浮层：记录当前焦点，关闭时归还（通常是终端 IME） */
function open() {
  if (opened.value) return;
  restoreFocus = document.activeElement as HTMLElement | null;
  opened.value = true;
  query.value = "";
  activeIndex.value = 0;
  void history.ensureLoaded(); // 按需加载，启动期不读历史
  void nextTick(() => inputEl.value?.focus());
}

/** Esc / 点击遮罩关闭时把焦点还给打开前的元素（通常是终端 IME） */
function close(restore = true) {
  if (!opened.value) return;
  opened.value = false;
  query.value = "";
  activeIndex.value = 0;
  inputEl.value?.blur();
  const el = restoreFocus;
  restoreFocus = null;
  if (restore) (el?.isConnected ? el : visibleImeEl())?.focus();
}

function runItem(item: ResultItem) {
  const el = restoreFocus;
  close(false);
  item.run();
  // 打开搜索/历史面板的命令会自行聚焦其输入框；其它命令没有接管焦点时还给终端
  requestAnimationFrame(() => {
    const active = document.activeElement;
    if (!active || active === document.body) {
      (el?.isConnected ? el : visibleImeEl())?.focus();
    }
  });
}

function scrollActive() {
  void nextTick(() => {
    listEl.value
      ?.querySelector(".cc-item.is-active")
      ?.scrollIntoView({ block: "nearest" });
  });
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === "Escape" || (e.altKey && e.key.toLowerCase() === "h")) {
    e.preventDefault();
    e.stopPropagation();
    close();
  } else if (e.key === "ArrowDown" || (e.altKey && e.key.toLowerCase() === "j")) {
    e.preventDefault();
    e.stopPropagation();
    if (results.value.length) {
      activeIndex.value = (activeIndex.value + 1) % results.value.length;
      scrollActive();
    }
  } else if (e.key === "ArrowUp" || (e.altKey && e.key.toLowerCase() === "k")) {
    e.preventDefault();
    e.stopPropagation();
    if (results.value.length) {
      activeIndex.value =
        (activeIndex.value - 1 + results.value.length) % results.value.length;
      scrollActive();
    }
  } else if (e.key === "Enter" || (e.altKey && e.key.toLowerCase() === "l")) {
    e.preventDefault();
    e.stopPropagation();
    const item = results.value[activeIndex.value];
    if (item) runItem(item);
  }
}

/** 捕获阶段判断「点在浮层面板之外」；contains 判定避免移除 DOM 导致 click 落空 */
function onDocPointerDown(e: PointerEvent) {
  if (!opened.value) return;
  if (panelEl.value?.contains(e.target as Node)) return;
  close();
}

/** 全局快捷键：捕获阶段优先于终端/输入框的 keydown，使终端聚焦时也能呼出命令中心 */
const onGlobalKeydown = (e: KeyboardEvent) => {
  // 其它输入框（如搜索面板）聚焦时不抢快捷键；命令中心自身输入框可再按一次关闭
  if (isTypingTarget(e.target) && e.target !== inputEl.value) return;
  if (comboMatches(e, cfg.config.shortcuts.commandPalette)) {
    e.preventDefault();
    e.stopPropagation();
    opened.value ? close() : open();
  }
};

/** 状态栏轮换提示点击后广播此事件，打开命令中心 */
const onOpenRequest = () => open();

onMounted(() => {
  window.addEventListener("pointerdown", onDocPointerDown, true);
  window.addEventListener("keydown", onGlobalKeydown, true);
  window.addEventListener("mytermbuddy:open-command-center", onOpenRequest);
});

onUnmounted(() => {
  window.removeEventListener("pointerdown", onDocPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeydown, true);
  window.removeEventListener("mytermbuddy:open-command-center", onOpenRequest);
});
</script>

<template>
  <Teleport to="body">
    <div
      v-if="opened"
      class="cc-overlay"
      @mousedown.self="close()"
      @dblclick.stop
    >
      <div ref="panelEl" class="cc-panel" @mousedown.stop @dblclick.stop>
        <div class="cc-search">
          <span class="cc-icon" aria-hidden="true" />
          <input
            ref="inputEl"
            v-model="query"
            class="cc-input"
            type="text"
            :placeholder="t('palette.placeholder')"
            spellcheck="false"
            autocomplete="off"
            @keydown.stop="onKeydown"
          />
        </div>

        <div ref="listEl" class="cc-list">
          <div
            v-for="(it, i) in results"
            :key="it.id"
            class="cc-item"
            :class="{ 'is-active': i === activeIndex }"
            @mouseenter="activeIndex = i"
            @click="runItem(it)"
          >
            <span class="cc-item-group">{{ it.group }}</span>
            <span class="cc-item-label">{{ it.label }}</span>
            <span v-if="it.hint" class="cc-item-hint">{{ it.hint }}</span>
          </div>
          <div v-if="!results.length" class="cc-empty">
            {{ t("palette.empty") }}
          </div>
        </div>

        <div class="cc-foot">
          <span>{{ t("palette.select") }}</span>
          <span>{{ t("palette.run") }}</span>
          <span>{{ t("palette.close") }}</span>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
/* 浮层：半透明遮罩 + 顶部居中的命令面板 */
.cc-overlay {
  position: fixed;
  inset: 0;
  z-index: 10000;
  display: flex;
  justify-content: center;
  align-items: flex-start;
  padding: 12vh 16px 16px;
  background: rgba(0, 0, 0, 0.38);
}

.cc-panel {
  width: min(640px, 92vw);
  max-height: 70vh;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 10px;
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
  color: var(--fg);
}

.cc-search {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 14px;
  height: 44px;
  flex-shrink: 0;
  border-bottom: 1px solid var(--border);
}

/* 纯 CSS 放大镜，避免依赖图标字体 */
.cc-icon {
  flex: none;
  position: relative;
  width: 10px;
  height: 10px;
  border: 1.5px solid currentColor;
  border-radius: 50%;
  color: var(--fg-dim);
}
.cc-icon::after {
  content: "";
  position: absolute;
  right: -4px;
  bottom: -3px;
  width: 5px;
  height: 1.5px;
  background: currentColor;
  transform: rotate(45deg);
}

.cc-input {
  flex: 1;
  min-width: 0;
  height: 100%;
  border: 0;
  outline: 0;
  background: transparent;
  color: var(--fg);
  font: inherit;
  font-size: var(--ui-font-size);
  user-select: text;
}
.cc-input::placeholder {
  color: var(--fg-subtle);
}

.cc-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 6px;
}

.cc-item {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 7px 10px;
  border-radius: 6px;
  color: var(--fg);
  font-size: var(--ui-font-size);
  white-space: nowrap;
  cursor: pointer;
}
.cc-item.is-active {
  background: var(--accent-soft);
}
.cc-item-group {
  flex: none;
  min-width: 40px;
  color: var(--fg-subtle);
  font-size: calc(var(--ui-font-size) - 2px);
}
.cc-item-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}
.cc-item-hint {
  flex: none;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
.cc-empty {
  padding: 18px;
  color: var(--fg-dim);
  font-size: var(--ui-font-size);
  text-align: center;
}

.cc-foot {
  flex-shrink: 0;
  display: flex;
  gap: 16px;
  padding: 7px 14px;
  border-top: 1px solid var(--border);
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  user-select: none;
}
</style>
