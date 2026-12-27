<script setup lang="ts">
/**
 * CommandHistoryPanel —— 命令历史面板（浏览器历史风格）
 *
 * 数据来自 commandHistoryStore（TerminalCanvas 在 Enter 时提交，跨 pane 汇总）。
 * - 顶部搜索框：跨 pane 关键字过滤；
 * - 每行左侧常驻 checkbox：多选删除，选中 > 0 时 meta 行显示批量操作；
 * - 每行右侧：▶ 执行箭头 + ⋯ 三点子菜单（删除 / 加入快速命令）；
 * - 按日期分组：今天 / 昨天 / 本周内 / 本月内 / 更早，倒序排列。
 */
import { computed, onMounted, onBeforeUnmount, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import {
  useCommandHistoryStore,
  shellClass,
  entryKey,
  type HistoryEntry,
} from "../stores/commandHistoryStore";
import { useQuickCommandStore } from "../stores/quickCommandStore";
import { usePaneStore } from "../stores/paneStore";
import { useAiStore } from "../stores/aiStore";
import { nf, hostGlyph, glyphColor, NERD_FONT_FAMILY, NERD } from "../theme/nerdIcons";
import { takePanelFocus } from "../lib/panelFocus";
import { t } from "../lib/i18n";

const history = useCommandHistoryStore();
const qc = useQuickCommandStore();
void history.ensureLoaded();
const pane = usePaneStore();
const ai = useAiStore();

const query = ref("");
const inputEl = ref<HTMLInputElement | null>(null);
const hint = ref("");

/** 面板只展示最近 30 天的命令；更早记录仍留在库中，终端候选补全不受影响 */
const RECENT_DAYS = 30;
const RECENT_MS = RECENT_DAYS * 24 * 60 * 60 * 1000;

/** 提示统一入口：设文案 + 2.5 秒后自动消失；新提示会重置计时 */
let hintTimer: ReturnType<typeof setTimeout> | null = null;
const setHint = (msg: string) => {
  hint.value = msg;
  if (hintTimer) clearTimeout(hintTimer);
  if (msg) hintTimer = setTimeout(() => { hint.value = ""; }, 2500);
};

/** 批量模式：关闭时左侧显示 shell 图标，开启时换成 checkbox */
const batchMode = ref(false);
/** 选中集合（Set 快判重/删改；每次改后 new Set 触发响应式） */
const selectedIds = ref<Set<number>>(new Set());
/** 普通模式单行选中：点击行即高亮并显示左侧竖线，跟快速命令 .sel 观感一致 */
const selectedHistoryKey = ref<string | null>(null);
/** 合并连续重复后的一行历史对应唯一 key，同时用于列表渲染与选中判定 */
const rowKey = (entry: DisplayEntry) => entry.allIds.join(",");
/** 普通模式下点击行只更新视觉选中态；批量模式仍由 checkbox 控制 selectedIds */
const selectRow = (entry: DisplayEntry) => {
  if (!batchMode.value) selectedHistoryKey.value = rowKey(entry);
};

/**
 * HistoryEntry → Nerd Fonts codepoint + 品牌色。
 * 优先通过 sessionId 追到 paneStore 里的 tab，用 hostGlyph 完全匹配 tab 栏图标；
 * 找不到 tab 时按 shell 字段粗略映射。颜色取 nerdIcons 里的 GLYPH_COLORS。
 */
function entryGlyph(e: HistoryEntry): { cp: number; color: string } {
  // 优先：sessionId → tab → hostGlyph（跟 tab 栏完全一致）
  if (e.sessionId) {
    const tab = pane.collectTabs().find((t) => t.tab.sessionId === e.sessionId)?.tab;
    if (tab) {
      const cp = hostGlyph({ shell: tab.shell, ssh: tab.ssh, hostType: tab.ssh ? "ssh" : undefined });
      return { cp, color: glyphColor(cp) };
    }
  }
  // fallback：按 shell 字段分 5 类
  const cls = shellClass(e.shell);
  let cp: number;
  if (cls === "ssh") cp = NERD.linux;
  else if (cls === "gitbash") cp = NERD.gitbash;
  else if (cls === "powershell") cp = NERD.powershell;
  else if (cls === "cmd") cp = NERD.cmd;
  else cp = NERD.terminal;
  return { cp, color: glyphColor(cp) };
}

/** 三点子菜单：{ x, y, entry } 或 null */
const ctxMenu = ref<{ x: number; y: number; entry: DisplayEntry } | null>(null);
const ctxMenuEl = ref<HTMLElement | null>(null);

/** 历史条目 + 连续重复次数（仅面板显示层用，不回写 store） */
interface DisplayEntry extends HistoryEntry {
  /** 这一行合并了多少条连续相同命令（1 = 没合并） */
  repeat: number;
  /** 组内所有 entry id（删除/选中时需要全部处理） */
  allIds: number[];
}

/** 连续合并后的显示条目：只有**相邻 + 同命令 + 同 shell**才合并，
 *  中间被别的命令隔开的相同命令各自独立显示（跟 Chrome 历史一样）。 */
const items = computed<DisplayEntry[]>(() => {
  // 先按关键字过滤，再只保留最近 30 天；连续重复合并在过滤后的序列上进行，
  // 避免把 30 天前和今天的同名命令错误地合并成一行。
  const cutoff = Date.now() - RECENT_MS;
  const raw = history.search(query.value).filter((e) => e.time >= cutoff);
  if (!raw.length) return raw.map((e) => ({ ...e, repeat: 1, allIds: [e.id] }));
  const out: DisplayEntry[] = [];
  let cur: DisplayEntry = { ...raw[0], repeat: 1, allIds: [raw[0].id] };
  for (let i = 1; i < raw.length; i++) {
    const e = raw[i];
    if (
      entryKey(cur.command, cur.shell) === entryKey(e.command, e.shell) &&
      !!cur.ai === !!e.ai
    ) {
      cur = { ...cur, time: e.time, repeat: cur.repeat + 1, allIds: [...cur.allIds, e.id] };
    } else {
      out.push(cur);
      cur = { ...e, repeat: 1, allIds: [e.id] };
    }
  }
  out.push(cur);
  return out;
});
const selectedCount = computed(() => selectedIds.value.size);

/** 全选框状态：当前过滤结果的每一行（组）是否都全部选中 */
const allSelectedInFilter = computed(() => {
  if (!items.value.length) return false;
  return items.value.every((e) => e.allIds.every((id) => selectedIds.value.has(id)));
});

/** 日期分组 key → 展示标题（固定 5 组，顺序从上到下） */
type DateGroupKey = "today" | "yesterday" | "thisWeek" | "thisMonth" | "older";
const DATE_GROUP_ORDER: DateGroupKey[] = ["today", "yesterday", "thisWeek", "thisMonth", "older"];
/** 日期分组 key → 展示标题（文案随语言切换：在 computed 内调用，保持响应式） */
function dateGroupLabel(k: DateGroupKey): string {
  switch (k) {
    case "today":
      return t("cmdHistory.today");
    case "yesterday":
      return t("cmdHistory.yesterday");
    case "thisWeek":
      return t("cmdHistory.thisWeek");
    case "thisMonth":
      return t("cmdHistory.thisMonth");
    case "older":
      return t("cmdHistory.older");
  }
}

/** 把时间戳分到五个日期组之一（本地时区判断） */
function dateGroupKey(ms: number): DateGroupKey {
  const d = new Date(ms);
  const now = new Date();
  // 归零到当天 00:00
  const dayStart = (dt: Date) => new Date(dt.getFullYear(), dt.getMonth(), dt.getDate());
  const dDay = dayStart(d).getTime();
  const nDay = dayStart(now).getTime();
  const diffDays = Math.round((nDay - dDay) / 86400000);
  if (diffDays === 0) return "today";
  if (diffDays === 1) return "yesterday";
  // 本周（ISO 周一为周首；简化：7 天内就算本周）
  if (diffDays < 7) return "thisWeek";
  // 本月：同年同月
  if (d.getFullYear() === now.getFullYear() && d.getMonth() === now.getMonth()) return "thisMonth";
  return "older";
}

/** 日期分组后的历史（组内保持倒序，items 已倒序所以直接顺序消费即可） */
const grouped = computed(() => {
  const map: Record<DateGroupKey, DisplayEntry[]> = {
    today: [], yesterday: [], thisWeek: [], thisMonth: [], older: [],
  };
  for (const e of items.value) {
    map[dateGroupKey(e.time)].push(e);
  }
  return DATE_GROUP_ORDER
    .filter((k) => map[k].length > 0)
    .map((k) => ({ key: k, label: dateGroupLabel(k), entries: map[k] }));
});

/** 折叠状态按日期分组 key 保存；默认全部展开，点击日期标题切换 */
const collapsedGroups = ref<Set<DateGroupKey>>(new Set());
const isGroupCollapsed = (key: DateGroupKey) => collapsedGroups.value.has(key);
const toggleGroup = (key: DateGroupKey) => {
  const next = new Set(collapsedGroups.value);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  collapsedGroups.value = next;
};

/** 时间展示：同组内只显示 HH:mm，今天 14:30 / 昨天 10:15 / 更早带月日 */
function formatItemTime(e: HistoryEntry): string {
  const grp = dateGroupKey(e.time);
  const d = new Date(e.time);
  const hh = d.toLocaleString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false });
  if (grp === "today" || grp === "yesterday") return hh;
  const md = d.toLocaleString("zh-CN", { month: "2-digit", day: "2-digit" });
  return `${md} ${hh}`;
}

/** 选中/取消一整组 DisplayEntry（allIds 全部入/出） */
const toggleSelect = (entry: DisplayEntry) => {
  const s = selectedIds.value;
  const allIn = entry.allIds.every((id) => s.has(id));
  if (allIn) entry.allIds.forEach((id) => s.delete(id));
  else entry.allIds.forEach((id) => s.add(id));
  selectedIds.value = new Set(s);
};
const selectAllFiltered = () => {
  const s = new Set(selectedIds.value);
  items.value.forEach((e) => e.allIds.forEach((id) => s.add(id)));
  selectedIds.value = s;
};
const selectNone = () => { selectedIds.value = new Set(); };

/** 行选中状态：'none'（全不选）| 'partial'（部分选）| 'all'（全选） */
function rowSelectState(entry: DisplayEntry): "none" | "partial" | "all" {
  let hasSome = false;
  let hasMissing = false;
  for (const id of entry.allIds) {
    if (selectedIds.value.has(id)) hasSome = true;
    else hasMissing = true;
  }
  if (!hasSome) return "none";
  if (hasMissing) return "partial";
  return "all";
}

/** 一键执行 */
const rerun = (command: string, isAi = false) => {
  const sid = pane.activeSessionId;
  if (!sid) { setHint(t("cmdHistory.noActiveTerminal")); return; }
  // AI 提示词不是 shell 命令：重新进入 AI 模式并回填，由用户确认后再发送
  if (isAi) {
    ai.open(sid);
    ai.input = command;
    setHint(t("cmdHistory.aiFilled"));
    return;
  }
  invoke("write_session", { sessionId: sid, text: `${command}\r` }).catch((err) => {
    setHint(t("cmdHistory.runFailed", { msg: String(err) }));
  });
};

/** ========== 三点子菜单（Teleport + 全局关闭监听） ========== */
function openCtx(e: DisplayEntry, ev: MouseEvent) {
  ev.preventDefault();
  ev.stopPropagation();
  // 定位：鼠标位置，不超出视口右下
  const maxX = window.innerWidth - 140;
  const maxY = window.innerHeight - 120;
  ctxMenu.value = {
    x: Math.min(ev.clientX, maxX),
    y: Math.min(ev.clientY + 2, maxY),
    entry: e,
  };
}
function closeCtx() { ctxMenu.value = null; }
function onCtxGlobalPointerDown(ev: PointerEvent) {
  if (!ctxMenu.value) return;
  if (ctxMenuEl.value && ev.target instanceof Node && ctxMenuEl.value.contains(ev.target)) return;
  closeCtx();
}
function onCtxGlobalKeyDown(ev: KeyboardEvent) {
  if (ev.key === "Escape" && ctxMenu.value) { closeCtx(); ev.preventDefault(); }
}

/** 子菜单：删除一整组（allIds 全部删掉） */
function ctxDelete() {
  if (!ctxMenu.value) return;
  const ids = ctxMenu.value.entry.allIds;
  if (ids.length === 1) {
    history.remove({ ...ctxMenu.value.entry, id: ids[0] });
  } else {
    history.removeMany(ids);
  }
  // 同步从 selectedIds 里移除这些 id
  if (selectedIds.value.size) {
    const s = new Set(selectedIds.value);
    ids.forEach((id) => s.delete(id));
    selectedIds.value = s;
  }
  setHint(ids.length > 1 ? t("cmdHistory.removedMany", { count: ids.length }) : t("cmdHistory.removedOne"));
  closeCtx();
}
/** 子菜单：加入快速命令（默认未分组，name 取命令首词） */
function ctxAddToQuick() {
  if (!ctxMenu.value) return;
  const cmd = ctxMenu.value.entry.command;
  qc.createCommand({
    name: cmd.trim().split(/\s+/)[0],
    command: cmd,
    groupName: "",
    shortcut: null,
  });
  setHint(t("cmdHistory.addedToQuick"));
  closeCtx();
}
/** 子菜单：进入批量选择模式 */
function ctxToggleBatch() {
  closeCtx();
  batchMode.value = true;
}
/** 子菜单（批量模式下）：批量删除已选中 */
function ctxBulkDelete() {
  closeCtx();
  bulkDelete();
}

/** Esc：关子菜单 → 批量模式退出 → 清空选中 */
function onKeyDown(ev: KeyboardEvent) {
  if (ev.key === "Escape") {
    if (ctxMenu.value) { closeCtx(); ev.preventDefault(); return; }
    if (batchMode.value) { batchMode.value = false; selectedIds.value = new Set(); ev.preventDefault(); return; }
    if (selectedIds.value.size) { selectNone(); ev.preventDefault(); }
  }
}

/** 批量删除：按 selectedIds 调 store.removeMany，清空选中 + 退出批量模式 */
function bulkDelete() {
  if (!selectedIds.value.size) return;
  const ids = Array.from(selectedIds.value);
  history.removeMany(ids);
  selectedIds.value = new Set();
  batchMode.value = false;
  setHint(t("cmdHistory.deletedMany", { count: ids.length }));
}

/** 清空全部历史 */
const clearAll = () => {
  history.clear();
  selectedIds.value = new Set();
  setHint(t("cmdHistory.cleared"));
};

/** 聚焦搜索框 */
const focusInput = () => requestAnimationFrame(() => inputEl.value?.focus());
onMounted(() => {
  window.addEventListener("mytermbuddy:focus-history", focusInput);
  if (takePanelFocus("command-history").focus) focusInput();
  window.addEventListener("keydown", onKeyDown);
  window.addEventListener("pointerdown", onCtxGlobalPointerDown, true);
});
onBeforeUnmount(() => {
  window.removeEventListener("mytermbuddy:focus-history", focusInput);
  window.removeEventListener("keydown", onKeyDown);
  window.removeEventListener("pointerdown", onCtxGlobalPointerDown, true);
  if (hintTimer) clearTimeout(hintTimer);
});
</script>

<template>
  <section class="ch-panel">
    <!-- 搜索栏：有输入时按钮变「清除搜索」，无输入时才显示「清空历史」 -->
    <div class="ch-search">
      <input
        ref="inputEl"
        v-model="query"
        class="ch-input"
        type="text"
        :placeholder="t('cmdHistory.searchPlaceholder')"
        :title="t('cmdHistory.searchTitle', { days: RECENT_DAYS })"
        spellcheck="false"
      />
      <template v-if="!selectedCount">
        <button
          v-if="query"
          class="ch-clear"
          :title="t('cmdHistory.clearSearchTitle')"
          @click="query = ''"
        >{{ t("cmdHistory.clearSearch") }}</button>
        <button
          v-else
          class="ch-clear"
          :title="t('cmdHistory.clearAllTitle')"
          @click="clearAll"
        >{{ t("cmdHistory.clearAll") }}</button>
      </template>
    </div>

    <!-- meta 行：无选中时只显示 hint；有选中时显示全选 + 批量删除 + 取消 -->
    <div class="ch-meta">
      <template v-if="!selectedCount">
        <span v-if="batchMode" class="ch-batch-indicator">{{ t("cmdHistory.batchMode") }}</span>
        <Transition name="ch-hint-fade">
          <span v-if="hint" class="ch-hint">{{ hint }}</span>
        </Transition>
      </template>
      <template v-else>
        <label class="ch-select-all" @click.stop>
          <input
            type="checkbox"
            :checked="allSelectedInFilter"
            :indeterminate="selectedCount > 0 && !allSelectedInFilter"
            @change="allSelectedInFilter ? selectNone() : selectAllFiltered()"
          />
          <span>{{ t("cmdHistory.selectedCount", { selected: selectedCount, total: items.length }) }}</span>
        </label>
        <div class="ch-batch-actions">
          <button
            class="ch-batch-del"
            :title="t('cmdHistory.bulkDeleteTitle')"
            @click="bulkDelete"
          >{{ t("cmdHistory.deleteSelected", { count: selectedCount }) }}</button>
          <button
            class="ch-batch-cancel"
            :title="t('cmdHistory.exitBatchTitle')"
            @click="batchMode = false; selectNone()"
          >{{ t("cmdHistory.cancel") }}</button>
        </div>
      </template>
    </div>

    <!-- 列表：按日期分组，组内倒序（items 本身已倒序） -->
    <div class="ch-list">
      <template v-for="grp in grouped" :key="grp.key">
        <button
          class="ch-date-sep"
          type="button"
          :aria-expanded="!isGroupCollapsed(grp.key)"
          :title="isGroupCollapsed(grp.key) ? t('cmdHistory.expandGroup') : t('cmdHistory.collapseGroup')"
          @click="toggleGroup(grp.key)"
        >
          <span class="ch-date-caret" :class="{ 'is-collapsed': isGroupCollapsed(grp.key) }">
            <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
          </span>
          <span class="ch-date-label">{{ grp.label }}</span>
          <span class="ch-date-count">{{ t("cmdHistory.entryCount", { count: grp.entries.length }) }}</span>
        </button>
        <div
          v-for="entry in isGroupCollapsed(grp.key) ? [] : grp.entries"
          :key="rowKey(entry)"
          class="ch-row"
          :class="{
            'is-selected':
              rowSelectState(entry) !== 'none' ||
              (!batchMode && selectedHistoryKey === rowKey(entry)),
          }"
          @click="selectRow(entry)"
          @contextmenu.prevent="openCtx(entry, $event)"
        >
          <!-- 左侧：批量模式显示 checkbox，正常模式显示 Nerd Font shell/host 图标（跟 tab 栏一致） -->
          <input
            v-if="batchMode"
            type="checkbox"
            class="ch-checkbox"
            :checked="rowSelectState(entry) === 'all'"
            :indeterminate="rowSelectState(entry) === 'partial'"
            @click.stop
            @change="toggleSelect(entry)"
          />
          <!-- AI 提示词：与终端提示符同一枚 Nerd Font 机器人图标（按主题 accent 着色） -->
          <span
            v-else-if="entry.ai"
            class="ch-shell-icon"
            :title="t('cmdHistory.aiPromptTitle')"
            :style="{ fontFamily: NERD_FONT_FAMILY, color: 'var(--accent)' }"
            >{{ nf(NERD.robot) }}</span
          >
          <span
            v-else
            class="ch-shell-icon"
            :title="entry.shell"
            :style="{
              fontFamily: NERD_FONT_FAMILY,
              color: entryGlyph(entry).color,
            }"
          >{{ nf(entryGlyph(entry).cp) }}</span>

          <!-- 命令主体（纯展示，执行用右侧箭头按钮）：一行两列 —— 左命令省略，右时间 -->
          <div class="ch-body">
            <code class="ch-cmd" :title="entry.command">{{ entry.command }}</code>
            <div class="ch-meta">
              <span class="ch-time">{{ formatItemTime(entry) }}</span>
            </div>
          </div>

          <!-- 右侧：repeat>1 默认显示数字徽章；hover 整行时变成执行箭头 -->
          <div class="ch-actions">
            <button
              class="ch-act ch-count-badge"
              :class="{ 'has-repeat': entry.repeat > 1 }"
              :title="
                entry.ai
                  ? t('cmdHistory.resendAi')
                  : entry.repeat > 1
                    ? t('cmdHistory.repeatTitle', { count: entry.repeat })
                    : t('cmdHistory.runTitle')
              "
              @click.stop="rerun(entry.command, entry.ai)"
            >
              <!-- 默认态：只有 repeat>1 才渲染数字徽章，repeat=1 默认空占位 -->
              <template v-if="entry.repeat > 1">
                <span class="badge-num" :class="{ overflow: entry.repeat > 99 }">
                  {{ entry.repeat > 99 ? '∞' : entry.repeat }}
                </span>
              </template>
              <!-- hover 态箭头：始终渲染，默认 opacity=0 隐藏；hover 整行时浮现 -->
              <svg class="badge-arrow" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 8h8M9.5 4.5L13 8l-3.5 3.5"/></svg>
            </button>
          </div>
        </div>
      </template>

      <div v-if="!items.length" class="ch-empty">
        {{
          query
            ? t("cmdHistory.emptyNoMatch", { days: RECENT_DAYS })
            : t("cmdHistory.emptyNoHistory", { days: RECENT_DAYS })
        }}
      </div>
    </div>

    <!-- 右键菜单（Teleport 到 body，避免被列表 overflow 裁剪） -->
    <Teleport to="body">
      <div
        v-if="ctxMenu"
        ref="ctxMenuEl"
        class="ch-ctx"
        :style="{ left: `${ctxMenu.x}px`, top: `${ctxMenu.y}px` }"
        @pointerdown.stop
      >
        <template v-if="!batchMode">
          <button class="ctx-item" @click="ctxAddToQuick">{{ t("cmdHistory.addToQuick") }}</button>
          <button class="ctx-item" @click="ctxToggleBatch">{{ t("cmdHistory.batchSelect") }}</button>
          <div class="ctx-sep" />
          <button
            class="ctx-item ctx-danger"
            @click="ctxDelete"
          >{{ ctxMenu.entry.repeat > 1 ? t("cmdHistory.deleteMany", { count: ctxMenu.entry.repeat }) : t("cmdHistory.deleteOne") }}</button>
        </template>
        <template v-else>
          <button
            class="ctx-item ctx-danger"
            :disabled="!selectedCount"
            @click="ctxBulkDelete"
          >{{ t("cmdHistory.deleteSelected", { count: selectedCount }) }}</button>
          <button class="ctx-item" @click="closeCtx()">{{ t("cmdHistory.exitBatch") }}</button>
        </template>
      </div>
    </Teleport>
  </section>
</template>

<style scoped>
/* ========== 基础结构 ========== */
.ch-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
}

.ch-search {
  display: flex;
  gap: 6px;
  padding: 6px 10px 2px;
  flex-shrink: 0;
}
/* 搜索框：Material 底横线风格（跟 SftpPanel 路径输入框一致） */
.ch-input {
  flex: 1;
  min-width: 0;
  height: 26px;
  padding: 2px 2px 3px;
  background: transparent;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  color: var(--fg);
  font-family: inherit;
  font-size: calc(var(--ui-font-size) - 1px);
  outline: none;
  transition: border-color 0.15s ease, border-width 0.15s ease;
}
.ch-input:focus {
  border-bottom: 2px solid var(--accent);
  padding-bottom: 2px; /* 补偿加粗 1px，避免聚焦时文字上跳 */
}
.ch-input::placeholder {
  color: var(--fg-dim);
  opacity: 0.7;
}

.ch-clear {
  flex-shrink: 0;
  padding: 3px 10px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-muted);
  background: transparent;
  border: none;
  border-radius: 4px;
  cursor: pointer;
  align-self: center;
  transition: background 0.12s ease, color 0.12s ease;
}
.ch-clear:hover { background: var(--border-strong); color: var(--danger); }

/* meta 行：无选中时几乎隐藏（只留 hint），有选中时贴在搜索框下方，紧凑 */
.ch-meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 10px 2px;
  min-height: 0;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
  flex-shrink: 0;
}
.ch-hint { color: var(--warning); }
/* hint 淡入淡出 */
.ch-hint-fade-enter-active,
.ch-hint-fade-leave-active {
  transition: opacity 0.3s ease;
}
.ch-hint-fade-enter-from,
.ch-hint-fade-leave-to {
  opacity: 0;
}
.ch-batch-indicator {
  color: var(--accent);
  font-weight: 500;
}

/* ========== 列表 ========== */
.ch-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding-bottom: 8px; /* 只保留底部留白，让 sticky date-sep 贴顶 */
}

/* 日期分隔：可点击折叠/展开，sticky 保留贴顶 */
.ch-date-sep {
  position: sticky;
  top: 0;
  z-index: 1;
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 8px 12px 4px;
  font: inherit;
  font-size: calc(var(--ui-font-size) - 2px);
  text-align: left;
  color: var(--fg-muted);
  background: var(--bg-panel);
  border: 0;
  cursor: pointer;
}
.ch-date-sep:hover .ch-date-label { color: var(--fg); }
.ch-date-sep:hover .ch-date-caret { color: var(--fg); }
/* 与侧栏 .sp-caret 一致：16px 容器 + 14px、2px 线宽 SVG chevron */
.ch-date-caret {
  width: 16px;
  height: 16px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  color: var(--fg-dim);
  transition: color 0.12s ease;
}
.ch-date-caret .chev {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition: transform 0.12s ease;
}
/* 展开态朝下，折叠时逆时针 90° 指向右侧 */
.ch-date-caret.is-collapsed .chev { transform: rotate(-90deg); }
.ch-date-label {
  font-weight: 600;
  letter-spacing: 0.04em;
  text-transform: uppercase;
  color: var(--fg-muted);
}
.ch-date-count {
  margin-left: auto;
  color: var(--fg-muted);
}

/* 行：checkbox | 命令主体(flex:1) | 右侧按钮组 */
.ch-row {
  display: flex;
  align-items: center;
  gap: 0;
  padding: 3px 4px;
  margin: 0 6px;
  border-radius: 0;
  border-bottom: 1px solid var(--border);
  transition: background 0.1s ease;
}
/* 斑马纹：偶数行叠一层很淡的底色，让列表感立刻出来 */
.ch-row:nth-child(even) {
  background: rgba(127, 127, 127, 0.04);
}
.ch-row:hover { background: var(--border); }
.ch-row.is-selected {
  background: rgba(137, 180, 250, 0.18);
  box-shadow: inset 2px 0 0 var(--accent);
}
.ch-row.is-selected:hover { background: rgba(137, 180, 250, 0.24); }

/* 命令主体：一行两列 —— 左命令省略，右时间+repeat（纯展示，执行用右侧 .ch-act 箭头按钮） */
.ch-body {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 4px 2px;
  text-align: left;
}
.ch-cmd {
  display: block;
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
}
.ch-meta {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: calc(var(--ui-font-size) - 2px);
}

/* 时间：比命令次要但要清晰可读，用 fg-dim 保证对比度 */
.ch-time {
  flex-shrink: 0;
  font-variant-numeric: tabular-nums;
  color: var(--fg-dim);
}

/* shell 图标徽章（正常模式左侧）：Nerd Font 字符 */
.ch-shell-icon {
  flex-shrink: 0;
  width: 20px;
  height: 20px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  margin: 0 8px 0 6px;
  font-size: 16px;
  line-height: 1;
  opacity: 0.85;
}
.ch-row:hover .ch-shell-icon { opacity: 1; }

/* 批量模式下 checkbox 跟 shell 图标占同一位 */
.ch-checkbox {
  flex-shrink: 0;
  width: 14px;
  height: 14px;
  margin: 0 8px 0 6px;
  accent-color: var(--accent);
  cursor: pointer;
}

/* 右侧按钮区：始终占一位，hover 整行时内部切换显示 */
.ch-actions {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  gap: 0;
  margin-left: 4px;
}
.ch-act {
  width: 26px;
  height: 26px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: none;
  color: var(--fg-muted);
  cursor: pointer;
  position: relative;
  transition: color 0.12s, transform 0.12s, opacity 0.12s;
}
.ch-act svg {
  width: 16px;
  height: 16px;
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

/* ===== count-badge：repeat>1 默认显示数字，hover 变箭头；repeat=1 默认隐藏，hover 才出箭头 ===== */
.ch-count-badge {
  /* repeat=1 时默认什么都不显示 —— 只有 badge-arrow 在里面，opacity 交给下面控制 */
}
.ch-count-badge .badge-arrow {
  position: absolute;
  opacity: 0;           /* 默认隐藏箭头 */
  transform: scale(0.7);
  transition: opacity 0.12s, transform 0.12s, color 0.12s;
}
/* repeat>1：默认显示数字徽章（胶囊形，有边框保证在任意主题下都清晰可见） */
.ch-count-badge.has-repeat .badge-num {
  font-size: calc(var(--ui-font-size) - 3px);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  color: var(--fg-dim);
  padding: 1px 5px;
  border-radius: 10px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  line-height: 1;
}
.ch-count-badge.has-repeat .badge-num.overflow {
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--warning);
  border-color: var(--warning);
}
/* ===== hover 切换 ===== */
/* repeat=1：hover 整行 → 箭头淡入 */
.ch-row:hover .ch-count-badge .badge-arrow {
  opacity: 1;
  transform: scale(1);
  color: var(--accent);
}
/* repeat>1：hover 整行 → 数字淡出，箭头淡入 */
.ch-row:hover .ch-count-badge.has-repeat .badge-num {
  opacity: 0;
  transform: scale(0.7);
  transition: opacity 0.12s, transform 0.12s;
}
.ch-row:hover .ch-count-badge.has-repeat .badge-arrow {
  opacity: 1;
  transform: scale(1);
  color: var(--accent);
}
/* 鼠标移到按钮本身：箭头放大 */
.ch-row:hover .ch-count-badge:hover .badge-arrow {
  transform: scale(1.2);
}

/* ========== 批量操作 meta 行 ========== */
.ch-meta > .ch-select-all {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
  cursor: pointer;
  user-select: none;
}
.ch-meta > .ch-select-all input[type="checkbox"] {
  width: 13px; height: 13px; accent-color: var(--accent);
}
.ch-meta > .ch-select-all:hover { color: var(--fg); }

.ch-batch-actions { display: flex; gap: 2px; }
.ch-batch-del,
.ch-batch-cancel {
  padding: 3px 10px;
  font-size: calc(var(--ui-font-size) - 2px);
  border-radius: 4px;
  cursor: pointer;
  background: transparent;
  border: none;
  transition: background 0.12s ease, color 0.12s ease;
}
.ch-batch-del { color: var(--danger); }
.ch-batch-del:hover { background: var(--border-strong); }
.ch-batch-cancel { color: var(--fg-muted); }
.ch-batch-cancel:hover { background: var(--border-strong); color: var(--fg); }

/* ========== 三点子菜单（Teleport，跟 side-panel-shared.css 的 ctx 风格对齐） ========== */
.ch-ctx {
  position: fixed;
  z-index: 1000;
  min-width: 140px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  font-size: calc(var(--ui-font-size) - 1px);
}
.ch-ctx .ctx-item {
  width: 100%;
  text-align: left;
  padding: 5px 10px;
  background: transparent;
  border: none;
  border-radius: 4px;
  color: var(--fg);
  cursor: default;
}
.ch-ctx .ctx-item:hover { background: var(--border-strong); }
.ch-ctx .ctx-item:disabled { opacity: 0.45; cursor: default; background: transparent; }
.ch-ctx .ctx-item.ctx-danger { color: var(--danger); }
.ch-ctx .ctx-item.ctx-danger:hover:not(:disabled) { background: var(--danger); color: #fff; }
.ch-ctx .ctx-sep {
  height: 1px;
  margin: 3px 4px;
  background: var(--border);
}

/* ========== 空状态 ========== */
.ch-empty {
  padding: 20px 12px;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.6;
  color: var(--fg-dim);
  text-align: center;
}
</style>
