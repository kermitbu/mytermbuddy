<script setup lang="ts">
/**
 * CommandPalette —— 命令面板（Phase 9）
 *
 * 触发：配置项 shortcuts.commandPalette（默认 Ctrl+Shift+P），全局捕获阶段监听，
 * 因此终端持有焦点时也能呼出（终端自身的 keydown 不会吞掉这个组合键）。
 *
 * 交互：输入过滤 → ↑/↓ 选择 → Enter 执行 → Esc 关闭；点击条目也可执行。
 * 命令集合来自 commands.ts 的 useCommandItems()，与标题栏命令中心共用；
 * 新增命令只需往那份列表里加一项。
 */
import { computed, nextTick, onMounted, onUnmounted, ref } from "vue";
import { useConfigStore } from "../stores/configStore";
import { comboMatches, isTypingTarget } from "../shortcuts";
import { useCommandItems } from "../commands";

const cfg = useConfigStore();

const visible = ref(false);
const query = ref("");
const activeIndex = ref(0);
const inputEl = ref<HTMLInputElement | null>(null);

/** 命令集合：与标题栏命令中心共用同一份定义（见 commands.ts） */
const commands = useCommandItems();

/** 过滤：按 label / group 不区分大小写包含匹配，空查询显示全部 */
const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  if (!q) return commands.value;
  return commands.value.filter(
    (c) => c.label.toLowerCase().includes(q) || c.group.toLowerCase().includes(q),
  );
});

const open = () => {
  visible.value = true;
  query.value = "";
  activeIndex.value = 0;
  nextTick(() => inputEl.value?.focus());
};

const close = () => (visible.value = false);

/** 执行选中命令并关闭面板 */
const runActive = () => {
  const item = filtered.value[activeIndex.value];
  if (!item) return;
  close();
  item.run();
};

/** 过滤结果变化时把高亮项复位到第一项，避免索引越界 */
const onInput = () => (activeIndex.value = 0);

const move = (delta: number) => {
  const n = filtered.value.length;
  if (!n) return;
  activeIndex.value = (activeIndex.value + delta + n) % n;
  nextTick(() => {
    // 让高亮项始终在可视区内（长列表时键盘导航不乱跳）
    document
      .querySelector(`.cp-item[data-index="${activeIndex.value}"]`)
      ?.scrollIntoView({ block: "nearest" });
  });
};

/** 面板内键盘：↑/↓/Alt+J/K 选择、Enter/Alt+L 执行、Esc 关闭 */
const onKeydown = (e: KeyboardEvent) => {
  if (e.key === "Escape" || (e.altKey && e.key.toLowerCase() === "h")) {
    e.preventDefault();
    e.stopPropagation();
    close();
  } else if (e.key === "ArrowDown" || (e.altKey && e.key.toLowerCase() === "j")) {
    e.preventDefault();
    e.stopPropagation();
    move(1);
  } else if (e.key === "ArrowUp" || (e.altKey && e.key.toLowerCase() === "k")) {
    e.preventDefault();
    e.stopPropagation();
    move(-1);
  } else if (e.key === "Enter" || (e.altKey && e.key.toLowerCase() === "l")) {
    e.preventDefault();
    e.stopPropagation();
    runActive();
  }
};

/** 全局快捷键：捕获阶段优先于终端/输入框的 keydown */
const onGlobalKeydown = (e: KeyboardEvent) => {
  // 其它输入框（含标题栏命令中心）聚焦时不抢 Ctrl+Shift+P；本面板自己的输入框仍可再按一次关闭
  if (isTypingTarget(e.target) && e.target !== inputEl.value) return;
  if (comboMatches(e, cfg.config.shortcuts.commandPalette)) {
    e.preventDefault();
    e.stopPropagation();
    visible.value ? close() : open();
  }
};

onMounted(() => window.addEventListener("keydown", onGlobalKeydown, true));
onUnmounted(() => window.removeEventListener("keydown", onGlobalKeydown, true));
</script>

<template>
  <div v-if="visible" class="cp-overlay" @pointerdown.self="close">
    <div class="cp-panel" role="dialog" aria-label="命令面板">
      <input
        ref="inputEl"
        v-model="query"
        class="cp-input"
        type="text"
        placeholder="输入命令名称…"
        spellcheck="false"
        @input="onInput"
        @keydown="onKeydown"
      />
      <div class="cp-list">
        <button
          v-for="(item, i) in filtered"
          :key="item.id"
          class="cp-item"
          :class="{ active: i === activeIndex }"
          :data-index="i"
          @pointermove="activeIndex = i"
          @click="runActive"
        >
          <span class="cp-label">{{ item.label }}</span>
          <span class="cp-meta">
            <span v-if="item.hint" class="cp-hint">{{ item.hint }}</span>
            <span class="cp-group">{{ item.group }}</span>
          </span>
        </button>
        <div v-if="!filtered.length" class="cp-empty">没有匹配的命令</div>
      </div>
    </div>
  </div>
</template>

<style scoped>
/* 遮罩：轻微压暗背景，点击空白处关闭 */
.cp-overlay {
  position: fixed;
  inset: 0;
  z-index: 400;
  display: flex;
  justify-content: center;
  align-items: flex-start;
  padding-top: 12vh;
  background: rgba(0, 0, 0, 0.35);
}

.cp-panel {
  width: min(620px, 90vw);
  max-height: 60vh;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: var(--bg-panel);
  border: 1px solid var(--border-strong);
  border-radius: 8px;
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
}

.cp-input {
  width: 100%;
  padding: 11px 14px;
  font-size: var(--ui-font-size);
  color: var(--fg);
  background: var(--bg-base);
  border: none;
  border-bottom: 1px solid var(--border);
  outline: none;
}

.cp-list {
  flex: 1;
  overflow-y: auto;
  padding: 4px;
}

.cp-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  width: 100%;
  padding: 7px 10px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--fg);
  font-size: 12.5px;
  text-align: left;
  cursor: default;
}
.cp-item.active {
  background: var(--accent-soft);
}

.cp-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.cp-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}
.cp-hint {
  padding: 1px 5px;
  border-radius: 3px;
  background: var(--bg-elevated);
  border: 1px solid var(--border);
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
  font-family: var(--nerd-font);
}
.cp-group {
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
}

.cp-empty {
  padding: 18px;
  text-align: center;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
}
</style>
