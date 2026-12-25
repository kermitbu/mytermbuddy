<script setup lang="ts">
/**
 * GitAiToast —— `git commit` 回车时的「AI 生成提交信息」气泡（右下角）
 *
 * 触发：TerminalCanvas 拦截到裸 `git commit` 回车后由 gitAiStore 控制显隐；
 * 交互：AI 生成（读暂存区 diff → 生成信息 → 写回终端执行）或直接执行原命令。
 * 气泡不自动消失——自动补发回车可能在用户离开时意外触发提交。
 */
import { useGitAiStore } from "../stores/gitAiStore";
import { t } from "../lib/i18n";

const gitAi = useGitAiStore();

/** 功能号输入框回车生成：IME 组字确认交给输入法上屏，不触发生成 */
const onIssueEnter = (e: KeyboardEvent) => {
  if (e.isComposing || e.keyCode === 229) return;
  e.stopPropagation();
  e.preventDefault();
  void gitAi.generate();
};
</script>

<template>
  <Transition name="ga-toast">
    <div v-if="gitAi.visible" class="ga-toast" role="dialog" aria-live="polite">
      <div class="ga-head">
        <span class="ga-mark" aria-hidden="true">
          <svg viewBox="0 0 16 16">
            <path d="M8 1.5l1.2 3.3L12.5 6l-3.3 1.2L8 10.5 6.8 7.2 3.5 6l3.3-1.2z" />
            <path d="M12.5 10.5l.6 1.6 1.6.6-1.6.6-.6 1.6-.6-1.6-1.6-.6 1.6-.6z" />
          </svg>
        </span>
        <span class="ga-title">{{ t("gitai.toast.title") }}</span>
        <button
          class="ga-close"
          :title="t('gitai.toast.close')"
          :disabled="gitAi.loading"
          @click="gitAi.runOriginal()"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 3l10 10M13 3L3 13" /></svg>
        </button>
      </div>

      <p v-if="gitAi.loading" class="ga-desc ga-loading">{{ t("gitai.toast.generating") }}</p>
      <p v-else class="ga-desc">{{ t("gitai.toast.desc") }}</p>
      <p v-if="gitAi.error" class="ga-error">{{ gitAi.error }}</p>

      <!-- 提交信息格式里用到 {id} 时才需要功能号；预填设置里的默认值，可当场改 -->
      <label v-if="gitAi.needsIssue" class="ga-issue">
        <span class="ga-issue-label">{{ t("gitai.toast.issue") }}</span>
        <input
          v-model="gitAi.issue"
          class="ga-issue-input"
          type="text"
          spellcheck="false"
          :disabled="gitAi.loading"
          :placeholder="t('gitai.toast.issuePlaceholder')"
          @keydown.enter="onIssueEnter"
        />
      </label>

      <div class="ga-actions">
        <button class="ga-action ghost" :disabled="gitAi.loading" @click="gitAi.runOriginal()">
          {{ t("gitai.toast.run") }}
        </button>
        <button class="ga-action primary" :disabled="gitAi.loading" @click="gitAi.generate()">
          {{ gitAi.error ? t("gitai.toast.retry") : t("gitai.toast.generate") }}
        </button>
      </div>
    </div>
  </Transition>
</template>

<style scoped>
/* 与快捷键冲突气泡同层：固定在状态栏上方 */
.ga-toast {
  position: fixed;
  right: 16px;
  bottom: 46px;
  z-index: 2000;
  width: 340px;
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  border: 1px solid var(--accent);
  border-radius: 8px;
  background: var(--bg-elevated);
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.28);
  cursor: default;
}

.ga-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.ga-mark {
  width: 16px;
  height: 16px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--accent);
}
.ga-mark svg {
  width: 14px;
  height: 14px;
  fill: currentColor;
  stroke: none;
}

.ga-title {
  flex: 1;
  font-size: calc(var(--ui-font-size) - 1px);
  font-weight: 600;
  color: var(--fg);
}

.ga-close {
  width: 20px;
  height: 20px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: var(--fg-muted);
  border-radius: 4px;
  cursor: default;
}
.ga-close:hover:not(:disabled) {
  background: var(--hover);
  color: var(--fg);
}
.ga-close:disabled {
  opacity: 0.5;
}
.ga-close svg {
  width: 10px;
  height: 10px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.6;
  stroke-linecap: round;
}

.ga-desc {
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.5;
  color: var(--fg-muted);
  word-break: break-word;
}
.ga-loading {
  color: var(--accent);
}

.ga-error {
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.45;
  color: var(--danger);
  word-break: break-word;
  max-height: 96px;
  overflow-y: auto;
}

.ga-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

/* 功能号输入：与动作按钮同排上方，输入框吃掉剩余宽度 */
.ga-issue {
  display: flex;
  align-items: center;
  gap: 8px;
}
.ga-issue-label {
  flex-shrink: 0;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
}
.ga-issue-input {
  flex: 1;
  min-width: 0;
  padding: 3px 8px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-panel);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  font-family: inherit;
}
.ga-issue-input:focus {
  outline: none;
  border-color: var(--accent);
}
.ga-issue-input:disabled {
  opacity: 0.55;
}

.ga-action {
  padding: 4px 10px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-panel);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 2px);
  cursor: pointer;
}
.ga-action:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}
.ga-action:disabled {
  opacity: 0.55;
}
.ga-action.primary {
  border-color: var(--accent);
  background: var(--accent);
  color: var(--bg-base);
  font-weight: 600;
}
.ga-action.primary:hover:not(:disabled) {
  color: var(--bg-base);
  filter: brightness(1.08);
}

.ga-toast-enter-active,
.ga-toast-leave-active {
  transition: opacity 0.18s ease, transform 0.18s ease;
}
.ga-toast-enter-from,
.ga-toast-leave-to {
  opacity: 0;
  transform: translateY(8px);
}
</style>
