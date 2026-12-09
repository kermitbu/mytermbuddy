<!-- 组件职责：数据摆渡的同名文件冲突确认弹窗——覆盖 / 跳过 / 全部覆盖 / 全部跳过 / 取消 -->
<script setup lang="ts">
/**
 * FerryConflictDialog —— 逐个文件冲突确认（全局挂载，由 ferryStore.showConflictDialog 控制）。
 *
 * 后端在写目标同名文件前暂停并推 `ferry-conflict` 事件；用户选择经 ferry_resolve 下发，
 * 「全部」决策仅对当前目标任务的后续文件生效（sticky 状态保存在后端任务内）。
 */
import { computed } from "vue";
import { useFerryStore, type FerryDecision } from "../stores/ferryStore";

const ferry = useFerryStore();

const targetLabel = computed(() => {
  const key = ferry.pendingConflict?.targetKey ?? "";
  return key || "目标";
});

const decide = (kind: FerryDecision) => {
  void ferry.resolveConflict(kind);
};

const close = () => decide("cancel");
</script>

<template>
  <Teleport to="body">
    <div class="modal-mask" @click.self="close" v-esc-close="close">
      <div class="modal ferry-conflict-dialog">
        <div class="modal-title">文件已存在</div>
        <div class="modal-body">
          <p class="fc-desc">
            目标 <b>{{ targetLabel }}</b> 上已存在同名文件，请选择处理方式。目录会合并，仅同名文件需要确认。
          </p>
          <div class="fc-path" :title="ferry.pendingConflict?.path">{{ ferry.pendingConflict?.path }}</div>
        </div>
        <div class="modal-actions fc-actions">
          <button class="btn" @click="decide('cancel')">取消</button>
          <button class="btn" @click="decide('skip')">跳过</button>
          <button class="btn" @click="decide('skip_all')">全部跳过</button>
          <button class="btn ok" @click="decide('overwrite')">覆盖</button>
          <button class="btn ok" @click="decide('overwrite_all')">全部覆盖</button>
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
.fc-actions {
  gap: 6px;
}
</style>
