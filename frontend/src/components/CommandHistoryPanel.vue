<script setup lang="ts">
/**
 * CommandHistoryPanel —— 命令历史面板（Phase 9）
 *
 * 数据来自 commandHistoryStore（TerminalCanvas 在 Enter 时提交，跨 pane 汇总）。
 * - 顶部搜索框：跨 pane 关键字过滤（由全局快捷键 Ctrl+Shift+P →「打开命令历史」聚焦）；
 * - 每条记录：命令文本 + 时间 + 来源会话标题；
 * - 点击记录（或「执行」按钮）→ 把命令写入当前活动会话并回车，实现一键重执行。
 */
import { computed, onMounted, onBeforeUnmount, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useCommandHistoryStore, shellLabel, type HistoryEntry } from "../stores/commandHistoryStore";
import { usePaneStore } from "../stores/paneStore";
import { takePanelFocus } from "../panelFocus";

const history = useCommandHistoryStore();
// 历史数据按需加载：面板打开才读库（启动期不读）；entries 是 ref，加载完成自动刷新列表
void history.ensureLoaded();
const pane = usePaneStore();

const query = ref("");
const inputEl = ref<HTMLInputElement | null>(null);
/** 重执行失败/无活动会话时的提示文案 */
const hint = ref("");

/** 过滤后的历史（最新在前） */
const items = computed(() => history.search(query.value));

/** sessionId → tab 标题（用于展示来源，找不到（已关闭）时回退省略） */
const tabTitle = (sessionId?: string): string | null => {
  if (!sessionId) return null;
  const hit = pane.collectTabs().find((x) => x.tab.sessionId === sessionId);
  return hit?.tab.title ?? null;
};

/** 时间展示：月-日 时:分 */
const formatTime = (t: number): string =>
  new Date(t).toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });

/** 一键重执行：写入当前活动会话并回车（无活动会话时提示） */
const rerun = (command: string) => {
  const sid = pane.activeSessionId;
  if (!sid) {
    hint.value = "当前没有活动终端，无法执行";
    return;
  }
  hint.value = "";
  invoke("write_session", { sessionId: sid, text: `${command}\r` }).catch((err) => {
    hint.value = `执行失败：${err}`;
  });
};

/** 聚焦搜索框（命令面板跳转过来时触发） */
const focusInput = () => requestAnimationFrame(() => inputEl.value?.focus());
onMounted(() => {
  window.addEventListener("myterm:focus-history", focusInput);
  // 异步 chunk 挂载可能晚于 requestPanelFocus 的 dispatch，这里补消费一次聚焦请求
  if (takePanelFocus("command-history")) focusInput();
});
onBeforeUnmount(() => window.removeEventListener("myterm:focus-history", focusInput));

/** 清空历史（一次性操作，无二次确认：历史可重建且不涉及文件） */
const clearAll = () => {
  history.clear();
  hint.value = "已清空命令历史";
};

/** 删除单条：用于清理误入某一 shell 类的错误记录（避免它继续出现在补全提示里） */
const removeEntry = (entry: HistoryEntry) => {
  history.remove(entry);
  hint.value = "已移除该条历史";
};
</script>

<template>
  <section class="ch-panel">
    <div class="ch-search">
      <input
        ref="inputEl"
        v-model="query"
        class="ch-input"
        type="text"
        placeholder="搜索历史命令（跨所有终端）"
        spellcheck="false"
      />
      <button class="ch-clear" title="清空历史" @click="clearAll">清空</button>
    </div>

    <div class="ch-meta">
      <span>{{ items.length }} 条</span>
      <span v-if="hint" class="ch-hint">{{ hint }}</span>
    </div>

    <div class="ch-list">
      <button
        v-for="entry in items"
        :key="entry.id"
        class="ch-item"
        :title="`执行：${entry.command}`"
        @click="rerun(entry.command)"
      >
        <code class="ch-cmd">{{ entry.command }}</code>
        <div class="ch-sub">
          <span class="ch-time">{{ formatTime(entry.time) }}</span>
          <!-- 来源 shell 徽标：区分命令来自 cmd / Git Bash / PowerShell / SSH（旧数据无来源则不显示） -->
          <span
            v-if="shellLabel(entry.shell)"
            class="ch-shell"
            :title="`来源 shell：${shellLabel(entry.shell)}`"
          >{{ shellLabel(entry.shell) }}</span>
          <!-- 使用次数标记：≥5 次视为高频，用强调色提示；仅 1 次不显示避免噪音 -->
          <span
            v-if="entry.useCount > 1"
            class="ch-count"
            :class="{ frequent: entry.useCount >= 5 }"
            :title="`该命令已执行 ${entry.useCount} 次`"
          >×{{ entry.useCount }}</span>
          <span v-if="tabTitle(entry.sessionId)" class="ch-tab">
            {{ tabTitle(entry.sessionId) }}
          </span>
          <span class="ch-run">执行 ↵</span>
          <!-- 单条删除：只删这一条，用于清理误入当前 shell 类的错误记录 -->
          <span
            class="ch-del"
            title="从历史中移除这一条"
            @click.stop="removeEntry(entry)"
          >×</span>
        </div>
      </button>
      <div v-if="!items.length" class="ch-empty">
        {{ query ? "没有匹配的历史命令" : "还没有命令历史：在终端执行命令后会记录在这里" }}
      </div>
    </div>
  </section>
</template>

<style scoped>
.ch-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
}

.ch-search {
  display: flex;
  gap: 6px;
  padding: 8px 10px;
  border-bottom: 1px solid var(--border);
}

.ch-input {
  flex: 1;
  min-width: 0;
  padding: 5px 8px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
  background: var(--bg-base);
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  outline: none;
}
.ch-input:focus {
  border-color: var(--accent);
}

.ch-clear {
  flex-shrink: 0;
  padding: 4px 9px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-muted);
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  cursor: pointer;
}
.ch-clear:hover {
  color: var(--danger);
  border-color: var(--danger);
}

.ch-meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 10px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
}
.ch-hint {
  color: var(--warning);
}

.ch-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 0 6px 8px;
}

.ch-item {
  display: block;
  width: 100%;
  padding: 6px 8px;
  margin-bottom: 2px;
  text-align: left;
  background: transparent;
  border: none;
  border-radius: 4px;
  cursor: default;
}
.ch-item:hover {
  background: var(--accent-soft);
}

.ch-cmd {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
}

.ch-sub {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 2px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
}
/* 来源 shell 徽标：弱化底色 + 短标签，避免与时间/次数争夺视觉注意力 */
.ch-shell {
  flex-shrink: 0;
  padding: 0 4px;
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font-weight: 600;
}
.ch-count {
  flex-shrink: 0;
  padding: 0 4px;
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font-variant-numeric: tabular-nums;
}
/* 高频命令（≥5 次）：强调色底 + 主题前景，便于一眼识别常用命令 */
.ch-count.frequent {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}
.ch-tab {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 45%;
}
.ch-run {
  margin-left: auto;
  color: var(--accent);
  opacity: 0;
  transition: opacity 0.12s;
}
.ch-item:hover .ch-run {
  opacity: 1;
}
/* 单条删除按钮：默认隐藏，悬停该条时显现，避免干扰正常扫读 */
.ch-del {
  flex-shrink: 0;
  padding: 0 4px;
  color: var(--fg-dim);
  opacity: 0;
  transition: opacity 0.12s, color 0.12s;
}
.ch-item:hover .ch-del {
  opacity: 1;
}
.ch-del:hover {
  color: var(--danger);
}

.ch-empty {
  padding: 20px 12px;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.6;
  color: var(--fg-dim);
  text-align: center;
}
</style>
