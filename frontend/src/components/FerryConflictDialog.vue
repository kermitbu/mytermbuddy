<!-- 组件职责：数据摆渡的同名文件冲突确认弹窗——续传 / 覆盖 / 跳过 / 取消（含各自的「全部」变体） -->
<script setup lang="ts">
/**
 * FerryConflictDialog —— 逐个文件冲突确认（全局挂载，由 ferryStore.showConflictDialog 控制）。
 *
 * 后端在写目标同名文件前暂停并推 `ferry-conflict` 事件；用户选择经 ferry_resolve 下发，
 * 「全部」决策仅对当前目标任务的后续文件生效（sticky 状态保存在后端任务内）。
 *
 * 断点续传：目标已有部分数据（0 < 目标大小 < 源大小）时才展示「续传」按钮；
 * 大小已一致或目标反而更大时不提供续传，避免把不完整的判断写进用户数据。
 */
import { computed } from "vue";
import { useFerryStore, type FerryDecision } from "../stores/ferryStore";
import { t } from "../lib/i18n";

const ferry = useFerryStore();

const targetLabel = computed(() => {
  const key = ferry.pendingConflict?.targetKey ?? "";
  return key || t("dialog.ferryConflict.targetFallback");
});

/** 源/目标大小：仅用于展示与续传可用性判断（后端会再校验一次） */
const srcSize = computed(() => ferry.pendingConflict?.srcSize ?? 0);
const dstSize = computed(() => ferry.pendingConflict?.dstSize ?? 0);
/** 目标已写了一部分且源大小已知，才谈得上续传 */
const canResume = computed(() => dstSize.value > 0 && srcSize.value > 0 && dstSize.value < srcSize.value);

/** 字节数转人类可读文本（弹窗冷路径，低频调用）。 */
function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

const decide = (kind: FerryDecision) => {
  void ferry.resolveConflict(kind);
};

const close = () => decide("cancel");
</script>

<template>
  <Teleport to="body">
    <div class="modal-mask" @click.self="close" v-esc-close="close">
      <div class="modal ferry-conflict-dialog">
        <div class="modal-title">{{ t("dialog.ferryConflict.title") }}</div>
        <div class="modal-body">
          <p class="fc-desc">{{ t("dialog.ferryConflict.descPrefix") }}<b>{{ targetLabel }}</b>{{ t("dialog.ferryConflict.descSuffix") }}</p>
          <div class="fc-path" :title="ferry.pendingConflict?.path">{{ ferry.pendingConflict?.path }}</div>
          <template v-if="canResume">
            <p class="fc-size">{{ t("dialog.ferryConflict.sizeInfo", { dst: formatBytes(dstSize), src: formatBytes(srcSize) }) }}</p>
            <p class="fc-hint">{{ t("dialog.ferryConflict.resumeHint") }}</p>
          </template>
        </div>
        <div class="modal-actions fc-actions">
          <button class="btn" @click="decide('cancel')">{{ t("dialog.ferryConflict.cancel") }}</button>
          <template v-if="canResume">
            <button class="btn ok" @click="decide('resume')">{{ t("dialog.ferryConflict.resume") }}</button>
            <button class="btn ok" @click="decide('resume_all')">{{ t("dialog.ferryConflict.resumeAll") }}</button>
          </template>
          <button class="btn" @click="decide('skip')">{{ t("dialog.ferryConflict.skip") }}</button>
          <button class="btn" @click="decide('skip_all')">{{ t("dialog.ferryConflict.skipAll") }}</button>
          <button class="btn" @click="decide('overwrite')">{{ t("dialog.ferryConflict.overwrite") }}</button>
          <button class="btn" @click="decide('overwrite_all')">{{ t("dialog.ferryConflict.overwriteAll") }}</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>
<style scoped>
.ferry-conflict-dialog {
  width: 460px;
  max-width: 94vw;
}
.fc-desc {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
  line-height: 1.6;
}
.fc-desc b {
  color: var(--accent);
}
.fc-path {
  margin-top: 8px;
  padding: 6px 8px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--bg-base);
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.fc-size {
  margin-top: 8px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
}
.fc-hint {
  margin-top: 4px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
  line-height: 1.5;
}
.fc-actions {
  gap: 6px;
  flex-wrap: wrap;
  justify-content: flex-end;
}
</style>
