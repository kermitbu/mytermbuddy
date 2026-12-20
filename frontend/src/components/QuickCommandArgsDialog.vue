<!-- 组件职责：快速命令含 {{参数}} 时的参数填写弹窗（全局挂载，▶ 与全局快捷键共用） -->
<script setup lang="ts">
/**
 * QuickCommandArgsDialog —— 快速命令参数填写弹窗。
 *
 * 显隐由 quickCommandStore.pendingPrompt 控制：App.vue 全局挂载一次并 Teleport 到 body，
 * 与当前面板、侧栏显隐无关（全局快捷键触发时面板可能是收起的）。
 * ▶ 与快捷键都走 sendCommand，命中 {{参数}} / {{参数:默认值}} 时置位 pendingPrompt 并暂停发送，
 * 本弹窗收集填写值后再提交；取消则什么都不发送。
 *
 * 同名占位符只出现一行（一次输入替换所有同名位置），默认值预填在输入框里。
 * 不做类型校验、不保存填写历史（非目标），值原样替换进命令。
 */
import { nextTick, ref, watch } from "vue";
import { useQuickCommandStore } from "../stores/quickCommandStore";
import { t } from "../lib/i18n";

const qc = useQuickCommandStore();

/** 参数名 → 当前输入值（每次打开按默认值重建） */
const values = ref<Record<string, string>>({});

watch(
  () => qc.pendingPrompt,
  (req) => {
    if (!req) return;
    const draft: Record<string, string> = {};
    for (const f of req.fields) draft[f.name] = f.default;
    values.value = draft;
    // 打开即聚焦首个输入框：回车可直接发送，键盘流不被打断。
    // 这里按容器查询而非模板 ref：v-for 里的函数 ref 在模板中拿不到 ref 变量本身。
    void nextTick(() => {
      document.querySelector<HTMLInputElement>(".qc-args-dialog input")?.focus();
    });
  },
);

const submit = () => void qc.submitPrompt({ ...values.value });
const cancel = () => qc.cancelPrompt();
</script>

<template>
  <Teleport to="body">
    <div v-if="qc.pendingPrompt" class="modal-mask" @click.self="cancel" v-esc-close="cancel">
      <div class="modal qc-args-dialog" role="dialog" aria-modal="true">
        <div class="modal-title">{{ t("dialog.qcArgs.title", { name: qc.pendingPrompt.name }) }}</div>
        <div class="modal-body">
          <p class="modal-desc">{{ t("dialog.qcArgs.desc") }}</p>
          <label v-for="f in qc.pendingPrompt.fields" :key="f.name" class="modal-row qc-arg-row">
            <span :title="f.name">{{ f.name }}</span>
            <input
              v-model="values[f.name]"
              type="text"
              spellcheck="false"
              :placeholder="f.default || t('dialog.qcArgs.emptyHint')"
              @keydown.enter.prevent="submit"
            />
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="cancel">{{ t("dialog.qcArgs.cancel") }}</button>
          <button class="btn ok" @click="submit">{{ t("dialog.qcArgs.send") }}</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>
<style scoped>
.qc-args-dialog {
  width: 460px;
}

.qc-arg-row {
  margin-bottom: 8px;
}

/* 参数名可能比「端口」这类短标签长，给标签更宽的固定列，避免与输入框挤在一起 */
.qc-arg-row > span {
  width: 96px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--nerd-font);
}
</style>
