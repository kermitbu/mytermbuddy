<script setup lang="ts">
/**
 * ShortcutConflictToast —— 启动时的「快捷键冲突」气泡（右下角）
 *
 * 触发时机：配置加载完成（cfg.loaded）后检查一次，有冲突才出现；之后用户改键不再弹气泡，
 * 改键时的即时反馈由设置页的行内红色标记负责（避免边输入边弹窗）。
 * 12 秒后自动淡出，也可点 × 关闭；点「去设置」直接打开设置标签页。
 *
 * 冲突判定见 lib/shortcutConflicts.ts（检测应用内重复绑定及占用终端保留 shell 控制键，
 * 系统级抢占无法感知）。
 */
import { computed, onUnmounted, ref, watch } from "vue";
import { useConfigStore } from "../stores/configStore";
import { usePanelStore } from "../stores/panelStore";
import { detectShortcutConflicts } from "../lib/shortcutConflicts";
import { t } from "../lib/i18n";

const cfg = useConfigStore();
const panel = usePanelStore();

const visible = ref(false);
/** 只在启动时播报一次（模块内组件单实例，用普通变量即可） */
let announced = false;
let hideTimer: number | undefined;

const conflicts = computed(() => detectShortcutConflicts(cfg.config.shortcuts));
/** 气泡里只列组合键，具体被哪个动作占用在设置页看 */
const comboList = computed(() => conflicts.value.map((c) => c.combo).join(", "));

const dismiss = () => {
  visible.value = false;
  if (hideTimer !== undefined) {
    window.clearTimeout(hideTimer);
    hideTimer = undefined;
  }
};

const openSettings = () => {
  dismiss();
  // 指定落到「快捷键」分类：写入待跳转分类后再打开设置，设置页挂载时消费
  panel.pendingSettingsSection = "shortcuts";
  panel.selectPanel("settings");
};

watch(
  () => [cfg.loaded, conflicts.value.length] as const,
  ([loaded, count]) => {
    if (!loaded || announced || !count) return;
    announced = true;
    visible.value = true;
    hideTimer = window.setTimeout(dismiss, 12000);
  },
  { immediate: true },
);

onUnmounted(() => {
  if (hideTimer !== undefined) window.clearTimeout(hideTimer);
});
</script>

<template>
  <Transition name="sc-toast">
    <div v-if="visible" class="sc-toast" role="status" aria-live="polite">
      <div class="sc-head">
        <span class="sc-mark" aria-hidden="true">!</span>
        <span class="sc-title">{{ t("shortcut.toast.title", { count: conflicts.length }) }}</span>
        <button class="sc-close" :title="t('shortcut.toast.close')" @click="dismiss">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 3l10 10M13 3L3 13" /></svg>
        </button>
      </div>
      <p class="sc-desc">{{ t("shortcut.toast.desc", { list: comboList }) }}</p>
      <button class="sc-action" @click="openSettings">{{ t("shortcut.toast.action") }}</button>
    </div>
  </Transition>
</template>

<style scoped>
/* 右下角气泡：固定在状态栏上方，不与弹窗层（1000+）抢占 */
.sc-toast {
  position: fixed;
  right: 16px;
  bottom: 46px;
  z-index: 2000;
  width: 320px;
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  border: 1px solid var(--danger);
  border-radius: 8px;
  background: var(--bg-elevated);
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.28);
  cursor: default;
}

.sc-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.sc-mark {
  width: 16px;
  height: 16px;
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: 50%;
  background: var(--danger);
  color: var(--bg-base);
  font-size: calc(var(--ui-font-size) - 3px);
  font-weight: 700;
}

.sc-title {
  flex: 1;
  font-size: calc(var(--ui-font-size) - 1px);
  font-weight: 600;
  color: var(--fg);
}

.sc-close {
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
.sc-close:hover {
  background: var(--hover);
  color: var(--fg);
}
.sc-close svg {
  width: 10px;
  height: 10px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.6;
  stroke-linecap: round;
}

.sc-desc {
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.5;
  color: var(--fg-muted);
  word-break: break-word;
}

.sc-action {
  align-self: flex-end;
  padding: 4px 10px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-panel);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 2px);
  cursor: pointer;
}
.sc-action:hover {
  border-color: var(--danger);
  color: var(--danger);
}

.sc-toast-enter-active,
.sc-toast-leave-active {
  transition: opacity 0.18s ease, transform 0.18s ease;
}
.sc-toast-enter-from,
.sc-toast-leave-to {
  opacity: 0;
  transform: translateY(8px);
}
</style>
