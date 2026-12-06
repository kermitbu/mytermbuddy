<script setup lang="ts">
/**
 * ThemePage —— 主区独立页面：主题选择（Dock 主题入口）
 *
 * 每个主题以一张预览卡片呈现（背景/面板/强调色 + 终端 ANSI 色条），点击即生效；
 * 选中状态写回 configStore.config.theme，由 deep watch 自动落盘到 config.yaml。
 */
import { onMounted, onUnmounted } from "vue";
import { usePanelStore } from "../stores/panelStore";
import { useConfigStore } from "../stores/configStore";
import { THEMES } from "../theme/theme";

const panel = usePanelStore();
const cfg = useConfigStore();

/** 关闭页面：复用 selectPanel 的切换语义（当前已开 → 关闭并取消图标高亮） */
const close = () => panel.selectPanel("theme");

/** 选择主题（写配置 → watch 自动 apply + 落盘） */
const choose = (id: string) => {
  if (cfg.config.theme !== id) cfg.config.theme = id;
};

// Esc 关闭页面（与设置页保持一致的操作习惯）
const onKeydown = (e: KeyboardEvent) => {
  if (e.key === "Escape") close();
};
onMounted(() => window.addEventListener("keydown", onKeydown));
onUnmounted(() => window.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div class="theme-page">
    <header class="tp-head-row">
      <h1 class="page-title">主题</h1>
      <button class="close-btn" title="关闭 (Esc)" @click="close">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 3l10 10M13 3L3 13" /></svg>
      </button>
    </header>

    <div class="theme-body">
      <p class="tp-note">
        选择配色风格，立即应用到界面与终端；主题保存在 config.yaml 中，重启后保持。
      </p>
      <div class="theme-grid">
        <button
          v-for="t in THEMES"
          :key="t.id"
          class="theme-card"
          :class="{ selected: cfg.config.theme === t.id }"
          :title="`使用 ${t.label}`"
          @click="choose(t.id)"
        >
          <!-- 预览：用主题自身色板绘制，不依赖当前全局变量 -->
          <div class="card-preview" :style="{ background: t.ui.base }">
            <div class="preview-panel" :style="{ background: t.ui.panel, borderColor: t.ui.border }">
              <span class="dot" :style="{ background: t.ui.accent }" />
              <span class="dot" :style="{ background: t.ui.danger }" />
              <span class="dot" :style="{ background: t.ui.success }" />
              <span class="preview-fg" :style="{ color: t.ui.fg }">Aa</span>
              <span class="preview-muted" :style="{ color: t.ui.fgDim }">终端</span>
            </div>
            <!-- 终端 16 色板，直观看出 ANSI 配色差异 -->
            <div class="ansi-strip">
              <span v-for="(c, i) in t.term.ansi16" :key="i" :style="{ background: c }" />
            </div>
          </div>
          <div class="card-meta">
            <div class="card-title-row">
              <span class="card-title">{{ t.label }}</span>
              <span v-if="cfg.config.theme === t.id" class="card-check">✓</span>
            </div>
            <div class="card-desc">{{ t.desc }}</div>
          </div>
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.theme-page {
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.tp-head-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 24px;
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}

.page-title {
  margin: 0;
  font-size: calc(var(--ui-font-size) + 2px);
  font-weight: 600;
  color: var(--fg);
}

.close-btn {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: var(--fg-muted);
  border-radius: 4px;
  cursor: default;
  transition: background 0.12s ease, color 0.12s ease;
}
.close-btn:hover {
  background: var(--border-strong);
  color: var(--fg);
}
.close-btn svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
}

.theme-body {
  flex: 1;
  overflow-y: auto;
  padding: 16px 24px 24px;
}

.tp-note {
  max-width: 900px;
  margin: 0 auto 16px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
}

.theme-grid {
  max-width: 900px;
  margin: 0 auto;
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
  gap: 14px;
}

.theme-card {
  display: flex;
  flex-direction: column;
  /* 显式 stretch：个别 WebView2/浏览器内核对 <button> 上的 flex 子项默认收缩为内容宽，
     导致预览区只占卡片一半宽度；声明 stretch 并给子项 100% 宽双保险，保证铺满整卡 */
  align-items: stretch;
  padding: 0;
  border: 1px solid var(--border);
  border-radius: 8px;
  overflow: hidden;
  background: var(--bg-panel);
  cursor: pointer;
  text-align: left;
  transition: border-color 0.15s, transform 0.12s;
}
.theme-card:hover {
  border-color: var(--border-strong);
  transform: translateY(-1px);
}
.theme-card.selected {
  border-color: var(--accent);
  box-shadow: 0 0 0 1px var(--accent) inset;
}

.card-preview {
  width: 100%;
  padding: 10px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.preview-panel {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 7px 9px;
  border: 1px solid;
  border-radius: 5px;
}
.dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
}
.preview-fg {
  margin-left: 4px;
  font-size: var(--ui-font-size);
  font-weight: 600;
}
.preview-muted {
  margin-left: auto;
  font-size: calc(var(--ui-font-size) - 2px);
}

.ansi-strip {
  display: flex;
  gap: 3px;
}
.ansi-strip span {
  flex: 1;
  height: 6px;
  border-radius: 2px;
}

.card-meta {
  width: 100%;
  padding: 9px 12px 11px;
  border-top: 1px solid var(--border);
}
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.card-title {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--fg);
}
.card-check {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--accent);
}
.card-desc {
  margin-top: 3px;
  font-size: 11.5px;
  color: var(--fg-dim);
}
</style>
