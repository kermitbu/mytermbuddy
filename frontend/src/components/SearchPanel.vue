<script setup lang="ts">
/**
 * SearchPanel —— 搜索「主窗体终端文本」（VSCode 风格，已接 Rust 全缓冲区搜索）
 *
 * 行为：
 * - 检索当前所有打开终端 tab 的「屏幕可见内容」（前端仅持有可见快照，见 termRegistry）
 * - 支持：区分大小写 / 全词匹配 / 正则表达式（与 VSCode 搜索框一致）
 * - 结果按匹配逐个列出：所属 tab 标题 + 行号 + 整行文本（命中片段黄色高亮）
 * - 点击结果 → 激活该 tab 并将匹配行滚动到视口居中（invoke term_scroll_to）
 *
 * 范围说明：搜索「完整缓冲区」（历史 scrollback + 可见区，由后端 term_search_buffer 导出），
 *   不再受限于事件流推送的可见快照；超长输出也能全量查找，命中后跳转回终端对应行。
 */
import { ref, watch, onMounted, onBeforeUnmount, nextTick } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore } from "../stores/paneStore";
import { usePanelStore } from "../stores/panelStore";
import {
  getSnapshot,
  setSearchHighlights,
  setActiveSearchMatch,
  clearSearchHighlights,
  SEARCH_HIGHLIGHT_EVENT,
  SEARCH_LOCATE_EVENT,
  type SearchLocateDetail,
} from "../stores/termRegistry";
import { takePanelFocus } from "../lib/panelFocus";
import { t } from "../lib/i18n";

const pane = usePaneStore();
const panel = usePanelStore();

/** 通知所有终端画布重绘高亮（termRegistry 是非响应式普通 Map，必须显式标脏） */
const notifySearchHighlight = () =>
  window.dispatchEvent(new CustomEvent(SEARCH_HIGHLIGHT_EVENT));
/** 结果列表中当前跳转项（与主界面高亮联动） */
const activeKey = ref("");
const resultKey = (r: MatchResult): string =>
  `${r.sessionId}:${r.lineNo}:${r.start}:${r.end}`;

/** 搜索输入框：供全局快捷键 Ctrl+Shift+F / Alt+F 打开面板后自动聚焦 */
const searchInputEl = ref<HTMLInputElement | null>(null);
onMounted(() => {
  window.addEventListener("mytermbuddy:focus-search", onFocusSearchRequest);
  // 异步 chunk 挂载可能晚于 requestPanelFocus 的 dispatch，这里补消费一次请求（可能带预填内容）
  const req = takePanelFocus("search");
  if (req.focus) {
    if (req.query) applyExternalQuery(req.query);
    focusSearchInput();
  }
});
onBeforeUnmount(() => {
  window.removeEventListener("mytermbuddy:focus-search", onFocusSearchRequest);
});
/** 面板可能尚未挂载完成，延迟一帧再聚焦 */
function focusSearchInput() {
  requestAnimationFrame(() => searchInputEl.value?.focus());
}

/**
 * 带入外部内容（终端右键「搜索」时的选中文本）：直接赋给 query，
 * 由下方既有的防抖 watch 触发搜索，不必另开一条重搜路径。
 */
function applyExternalQuery(text: string) {
  query.value = text;
}
/** 已挂载的面板收到聚焦请求：detail 里可能带着要搜的内容，先预填再聚焦 */
function onFocusSearchRequest(e: Event) {
  const q = (e as CustomEvent<{ query?: string }>).detail?.query;
  if (q) applyExternalQuery(q);
  focusSearchInput();
}

const query = ref("");
const caseSensitive = ref(false);
const wholeWord = ref(false);
const useRegex = ref(false);
const results = ref<MatchResult[]>([]);
const error = ref("");
/** 是否展开「搜索选项」：由搜索框左侧 › 箭头统一控制（原右下角 … 按钮已移除，两处入口重复） */
const showOpts = ref(false);
/** 搜索范围：all=全部打开的终端；active=仅当前活动终端（默认，贴合「搜当前这个终端」的直觉） */
const scope = ref<"all" | "active">("active");
/** 结果上限，防止海量输出卡顿 */
const limit = ref(500);

/**
 * 搜索侧栏依附主窗体活动终端：每个会话保存自己的查询与结果，
 * 切 tab 时保存当前状态、恢复目标会话状态（没搜过则是初始态），不自动重搜。
 */
interface TabSearchState {
  query: string;
  caseSensitive: boolean;
  wholeWord: boolean;
  useRegex: boolean;
  scope: "all" | "active";
  limit: number;
  results: MatchResult[];
  error: string;
  activeKey: string;
  showOpts: boolean;
}
const tabStates = new Map<string, TabSearchState>();
let currentSid = "";
/** 恢复状态时抑制防抖重搜（query 等 ref 被批量赋值会触发 watch） */
let restoring = false;
const emptySearchState = (): TabSearchState => ({
  query: "",
  caseSensitive: false,
  wholeWord: false,
  useRegex: false,
  scope: "active",
  limit: 500,
  results: [],
  error: "",
  activeKey: "",
  showOpts: false,
});

const saveTabState = (sid: string): void => {
  if (!sid) return;
  tabStates.set(sid, {
    query: query.value,
    caseSensitive: caseSensitive.value,
    wholeWord: wholeWord.value,
    useRegex: useRegex.value,
    scope: scope.value,
    limit: limit.value,
    results: results.value,
    error: error.value,
    activeKey: activeKey.value,
    showOpts: showOpts.value,
  });
};

/** 只把当前活动会话的命中画到画布：切 tab 后旧会话的高亮不再残留 */
const syncCanvasHighlights = (): void => {
  clearSearchHighlights();
  if (currentSid) {
    const matches = results.value
      .filter((r) => r.sessionId === currentSid)
      .map((r) => ({ lineNo: r.lineNo, start: r.start, end: r.end }));
    if (matches.length) {
      setSearchHighlights(currentSid, matches);
      const active = results.value.find((r) => resultKey(r) === activeKey.value);
      if (active) {
        setActiveSearchMatch(currentSid, {
          lineNo: active.lineNo,
          start: active.start,
          end: active.end,
        });
      }
    }
  }
  notifySearchHighlight();
};

const applyTabState = (sid: string): void => {
  const s = sid ? (tabStates.get(sid) ?? emptySearchState()) : emptySearchState();
  restoring = true;
  query.value = s.query;
  caseSensitive.value = s.caseSensitive;
  wholeWord.value = s.wholeWord;
  useRegex.value = s.useRegex;
  scope.value = s.scope;
  limit.value = s.limit;
  results.value = s.results;
  error.value = s.error;
  activeKey.value = s.activeKey;
  showOpts.value = s.showOpts;
  void nextTick(() => {
    restoring = false;
  });
  syncCanvasHighlights();
};

watch(
  () => pane.activeSessionId,
  (sid) => {
    if (sid === currentSid) return;
    saveTabState(currentSid);
    currentSid = sid ?? "";
    applyTabState(currentSid);
  },
  { immediate: true },
);

interface MatchResult {
  sessionId: string;
  paneId: string;
  tabId: string;
  tabTitle: string;
  /** 命中行在内容中的滚动坐标（0=最新底行，正=历史区；用于跳转：term_scroll_to 的 offset） */
  absLine: number;
  /** 1-based 绝对行号（从上往下递增，仅展示用） */
  lineNo: number;
  /** 整行可见文本 */
  rowText: string;
  /** 命中起点/终点（列，用于高亮） */
  start: number;
  end: number;
}

/** 后端 term_search_buffer 返回的完整缓冲区（历史+可见） */
interface TermBuffer {
  session_id: string;
  cols: number;
  rows: number;
  history_rows: number;
  lines: { line_no: number; abs_line: number; text: string }[];
}

/** 转义正则特殊字符（非正则模式时按字面量匹配） */
const escapeRegex = (s: string): string =>
  s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** 构造 RegExp；正则非法时返回 null 并置 error */
const buildRegex = (): RegExp | null => {
  const q = query.value;
  if (!q) return null;
  let src = useRegex.value ? q : escapeRegex(q);
  if (wholeWord.value) src = `\\b(?:${src})\\b`;
  try {
    return new RegExp(src, caseSensitive.value ? "" : "i");
  } catch (e) {
    error.value = t("search.invalidRegex", { msg: (e as Error).message });
    return null;
  }
};

/** 执行搜索：遍历目标终端的完整缓冲区（历史+可见），逐行匹配收集命中。
 * 改用后端 term_search_buffer 导出的完整缓冲区，而非事件流推送的可见快照——
 * 这样即使内容已滚上去（scrollback）也能搜到，契合「超长输出不好找才搜索」的诉求。 */
const runSearch = async () => {
  error.value = "";
  results.value = [];
  activeKey.value = "";
  // 查询/选项变化后先撤掉旧高亮；只下发当前活动会话的命中由 syncCanvasHighlights 统一处理
  syncCanvasHighlights();
  // 设置/主题整页或没有终端会话时不发起搜索（图标已禁用，快捷键/自动重搜也走这里）
  if (!panel.hasTerminalContent) {
    error.value = t("search.needTerminal");
    return;
  }
  const re = buildRegex();
  if (!re) return;
  const tabs = pane.collectTabs();
  const activeSid = pane.activeSessionId;
  const max = Math.max(1, Number(limit.value) || 500);
  // 并行拉取目标会话的完整缓冲区（范围=active 时只拉当前终端），失败忽略该会话
  const loaded = await Promise.all(
    tabs.map(async ({ paneId, tab }) => {
      if (tab.kind === "broadcast") return null;
      const sid = tab.sessionId;
      if (!sid) return null;
      if (scope.value === "active" && sid !== activeSid) return null;
      const buf = await invoke<TermBuffer>("term_search_buffer", { sessionId: sid })
        .catch(() => null);
      return buf ? { paneId, tab, buf } : null;
    }),
  );
  const gre = new RegExp(re.source, re.flags.includes("g") ? re.flags : re.flags + "g");
  const out: MatchResult[] = [];
  outer: for (const item of loaded) {
    if (!item) continue;
    const { paneId, tab, buf } = item;
    const sid = tab.sessionId;
    if (!sid) continue;
    for (const line of buf.lines) {
      const text = line.text;
      gre.lastIndex = 0;
      let m: RegExpExecArray | null;
      while ((m = gre.exec(text))) {
        out.push({
          sessionId: sid,
          paneId,
          tabId: tab.id,
          tabTitle: tab.title,
          absLine: line.abs_line,
          lineNo: line.line_no,
          rowText: text,
          start: m.index,
          end: m.index + m[0].length,
        });
        if (m[0].length === 0) gre.lastIndex++; // 空匹配防死循环
        if (out.length >= max) break outer; // 达到上限提前结束
      }
    }
  }
  results.value = out;
  syncCanvasHighlights();
};

/** 点击结果：标记当前命中并通知画布重绘，再激活 tab + 滚动匹配行到视口居中。
 *  若命中位于折叠区（或目标会话正处于折叠虚拟视图），先由画布同步受理定位事件：
 *  自动展开对应命令并在虚拟视口中居中，此时不再调用后端的 term_scroll_to。 */
const jump = (r: MatchResult) => {
  activeKey.value = resultKey(r);
  setActiveSearchMatch(r.sessionId, { lineNo: r.lineNo, start: r.start, end: r.end });
  notifySearchHighlight();
  pane.activateTab(r.paneId, r.tabId);
  const locate = new CustomEvent<SearchLocateDetail>(SEARCH_LOCATE_EVENT, {
    detail: { sessionId: r.sessionId, lineNo: r.lineNo },
    cancelable: true,
  });
  if (!window.dispatchEvent(locate)) return;
  const snap = getSnapshot(r.sessionId);
  const rows = snap?.rows ?? 0;
  // 终端坐标下「屏上行 row」的滚动坐标 = display_offset - row，故命中点居中需令
  // display_offset = 命中滚动坐标 + ⌊rows/2⌋；term_scroll_to 的 offset 即 display_offset。
  const offset = Math.max(0, r.absLine + Math.floor(rows / 2));
  invoke("term_scroll_to", { sessionId: r.sessionId, offset }).catch(() => {});
};

/** 转义 HTML，避免行文本里的 < > & 破坏高亮结构 */
const escapeHtml = (s: string): string =>
  s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" }[c] as string));

/** 生成带 <mark> 的高亮 HTML */
const highlightHtml = (text: string, start: number, end: number): string =>
  escapeHtml(text.slice(0, start)) +
  "<mark>" +
  escapeHtml(text.slice(start, end)) +
  "</mark>" +
  escapeHtml(text.slice(end));

// 输入/选项变化即实时搜索（防抖 150ms）；切 tab 恢复状态时批量赋值不触发重搜
let timer: ReturnType<typeof setTimeout> | null = null;
watch(
  [query, caseSensitive, wholeWord, useRegex, scope, limit],
  () => {
    if (restoring) return;
    if (timer) clearTimeout(timer);
    timer = setTimeout(runSearch, 150);
  },
  { immediate: false },
);
onBeforeUnmount(() => {
  if (timer) clearTimeout(timer);
  // 搜索面板关闭后不再保留画布上的高亮
  clearSearchHighlights();
  notifySearchHighlight();
});
</script>

<template>
  <div class="search-panel">
    <div class="search-bar">
      <div class="search-input-row">
        <button
          class="expand"
          :class="{ open: showOpts }"
          :title="t('search.toggleOptions')"
          @click="showOpts = !showOpts"
        >›</button>
        <div class="input-wrap">
          <input
            ref="searchInputEl"
            v-model="query"
            class="q"
            type="text"
            :disabled="!panel.hasTerminalContent"
            :placeholder="panel.hasTerminalContent ? t('search.placeholder') : t('search.placeholderNoTerminal')"
            @keyup.enter="runSearch"
          />
          <div class="toggles">
            <button
              class="tg"
              :class="{ active: caseSensitive }"
              :title="t('search.caseSensitive')"
              @click="caseSensitive = !caseSensitive"
            >Aa</button>
            <button
              class="tg tg-word"
              :class="{ active: wholeWord }"
              :title="t('search.wholeWord')"
              @click="wholeWord = !wholeWord"
            >ab</button>
            <button
              class="tg"
              :class="{ active: useRegex }"
              :title="t('search.regex')"
              @click="useRegex = !useRegex"
            >.*</button>
          </div>
        </div>
      </div>

      <div class="meta-row">
        <span class="meta">
          <span v-if="error" class="err">{{ error }}</span>
          <span v-else-if="query">{{ t("search.resultCount", { count: results.length }) }}{{ results.length >= (Number(limit) || 500) ? "+" : "" }}</span>
        </span>
      </div>

      <div class="opts" v-if="showOpts">
        <label class="opt">
          <span class="opt-label">{{ t("search.scope") }}</span>
          <select v-model="scope">
            <option value="all">{{ t("search.scopeAll") }}</option>
            <option value="active">{{ t("search.scopeActive") }}</option>
          </select>
        </label>
        <label class="opt">
          <span class="opt-label">{{ t("search.limit") }}</span>
          <input v-model.number="limit" class="num" type="number" min="1" step="100" />
        </label>
        <button class="rescan" :disabled="!panel.hasTerminalContent" @click="runSearch">↻ {{ t("search.rescan") }}</button>
      </div>
    </div>

    <div class="results">
      <div
        v-for="(r, i) in results"
        :key="i"
        class="res"
        :class="{ active: activeKey === resultKey(r) }"
        @click="jump(r)"
      >
        <div class="res-head">
          <span class="res-tab">{{ r.tabTitle }}</span>
          <span class="res-line-no">{{ t("search.lineNo", { line: r.lineNo }) }}</span>
        </div>
        <div class="res-line" v-html="highlightHtml(r.rowText, r.start, r.end)"></div>
      </div>
      <div v-if="query && !results.length && !error" class="empty">{{ t("search.noMatch") }}</div>
      <div v-if="!query" class="hint">
        {{ t("search.hint") }}
      </div>
    </div>
  </div>
</template>

<style scoped>
.search-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  font-size: calc(var(--ui-font-size) - 1px);
}
/* 顶部条：留白与 .sftp-toolbar 对齐（侧栏卡片内贴边，不额外套内边距） */
.search-bar {
  padding: 4px 8px 4px 10px;
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}
/* VSCode 风格：左侧展开箭头 + 输入框（框内右侧 Aa/ab/.* 切换按钮） */
.search-input-row {
  display: flex;
  align-items: center;
  gap: 4px;
}
/* 左侧展开箭头（对应 VSCode 搜索框左侧 >） */
.expand {
  flex-shrink: 0;
  width: 16px;
  height: 26px;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) + 1px);
  line-height: 1;
  cursor: default;
  display: flex;
  align-items: center;
  justify-content: center;
  transition: transform 0.12s ease;
}
.expand.open {
  transform: rotate(90deg);
}
.expand:hover {
  color: var(--fg);
}
.input-wrap {
  position: relative;
  flex: 1;
  min-width: 0;
}
/* 输入框：沿用文件管理路径框的「底横线」风格（无方正外框，聚焦时横线转 accent 并加粗） */
.q {
  width: 100%;
  height: 26px;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  background: transparent;
  color: var(--fg);
  font-family: inherit;
  font-size: calc(var(--ui-font-size) - 1px);
  /* 右侧预留图标区宽度，避免输入文字被按钮遮挡 */
  padding: 2px 84px 3px 2px;
  outline: none;
  box-sizing: border-box;
  transition: border-color 0.15s ease;
}
.q:focus {
  border-bottom: 2px solid var(--accent);
  padding-bottom: 2px; /* 补偿加粗 1px，避免聚焦时文字上跳 */
}
.q:disabled {
  opacity: 0.45;
  border-bottom-style: dashed;
}
.toggles {
  position: absolute;
  right: 2px;
  top: 50%;
  transform: translateY(-50%);
  display: flex;
  align-items: center;
  gap: 2px;
}
/* 选项切换按钮：尺寸与共享的 .sp-tool 图标按钮一致（20×20 / hover 弱底） */
.tg {
  min-width: 20px;
  height: 20px;
  padding: 0 4px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  font-family: var(--nerd-font);
  cursor: default;
  display: flex;
  align-items: center;
  justify-content: center;
  line-height: 1;
}
.tg:hover {
  background: var(--border);
  color: var(--fg);
}
/* 激活态：蓝色高亮（VSCode 风格） */
.tg.active {
  color: var(--accent);
  background: var(--accent-soft);
}
/* 全词匹配图标：ab 带下划线（对齐 VSCode codicon-whole-word） */
.tg-word {
  text-decoration: underline;
  text-underline-offset: 3px;
}
.meta-row {
  display: flex;
  align-items: center;
  min-height: 20px;
  margin-top: 4px;
}
.meta {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
.err {
  color: var(--danger);
}
.opts {
  margin-top: 6px;
  padding: 8px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--bg-panel);
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.opt {
  display: flex;
  align-items: center;
  gap: 8px;
}
.opt-label {
  width: 32px;
  color: var(--fg-muted);
}
.opt select,
.opt .num {
  flex: 1;
  height: 24px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--bg-elevated);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 0 6px;
  outline: none;
}
.opt select:focus,
.opt .num:focus {
  border-color: var(--accent);
}
.rescan {
  height: 24px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: default;
}
.rescan:hover {
  border-color: var(--accent);
  color: var(--fg);
}
/* 结果列表：与文件列表同构——行间不画分隔线，靠留白与 hover 弱底区分 */
.results {
  flex: 1;
  overflow: auto;
  padding: 2px 0 6px;
}
.res {
  padding: 4px 12px;
  cursor: default;
}
.res:hover {
  background: var(--border);
}
/* 当前跳转到主界面的结果：与 .sp-item.sel 同一套选中样式（accent 弱填充 + 2px 左条） */
.res.active {
  background: rgba(137, 180, 250, 0.14);
  box-shadow: inset 2px 0 0 var(--accent);
}
.res-head {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 2px;
}
.res-tab {
  color: var(--accent);
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* 行号等次要信息：与文件列表的 size / mtime 列同为 -2px 弱色 */
.res-line-no {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  flex-shrink: 0;
}
.res-line {
  color: var(--fg);
  white-space: pre-wrap;
  word-break: break-all;
  font-family: var(--nerd-font);
  line-height: 1.5;
}
.res-line :deep(mark) {
  background: var(--warning);
  color: var(--bg-base);
  border-radius: 2px;
  padding: 0 1px;
}
/* 空态 / 引导文案：对齐共享的 .sp-empty（4px 12px、弱色斜体） */
.empty,
.hint {
  padding: 4px 12px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
  font-style: italic;
  line-height: 1.6;
}
</style>
