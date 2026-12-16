<!-- 组件职责：数据摆渡面板——选择 1 个源端点与 N 个目标端点，指定源/目标路径后流式转发文件与目录 -->
<script setup lang="ts">
/**
 * DataFerryPanel —— 侧栏「数据摆渡」面板内容。
 *
 * 候选构造沿用 BroadcastTargetDialog 的模式：遍历 pane 树取已打开的 SSH 会话，
 * 再取已管理的 SSH 主机（Host 不含 ssh，必须显式构造连接对象）。
 * 本地终端没有 SSH handle，不能作为摆渡端点，两类候选中都过滤掉。
 *
 * 交互：源单选 / 目标多选 → 首次选中即按需建立无 PTY 的 SSH 连接 →
 * 路径可手工输入或用 SFTP 浏览器点选 → 开始后由 ferryStore 接收后端进度/冲突/完成事件。
 */
import { computed, onBeforeUnmount } from "vue";
import { usePaneStore, type PaneNode } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import {
  useFerryStore,
  type FerryCandidate,
} from "../stores/ferryStore";
import { t } from "../lib/i18n";

const pane = usePaneStore();
const session = useSessionStore();
const ferry = useFerryStore();

/** 进度字节数转人类可读文本（面板冷路径，低频调用）。 */
function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

/** 速率转人类可读文本（字节/秒，与 formatBytes 同口径）。 */
function formatSpeed(bps: number): string {
  return `${formatBytes(bps)}/s`;
}

/** 当前文件进度百分比：完成按 100%，跳过不显示进度。 */
function currentPct(p: { phase: string; bytes: number; total: number }): number {
  if (p.phase === "done") return 100;
  if (p.phase === "skip") return 0;
  return p.total > 0 ? Math.min(100, Math.round((p.bytes / p.total) * 100)) : 0;
}

/**
 * 累计已传字节 = 已完成文件之和 + 当前文件的在途字节。
 *
 * 后端 `done` 事件只在该文件 close 落盘后才推送，`doneBytes` 因此只统计已完成文件；
 * 传单个大文件（或目录里第一个大文件）时，若直接展示 `doneBytes` 会在整个过程中恒为 0。
 * 这里把 `phase === "file"` 时的在途字节并入展示值：`done` 后同一份字节已计入
 * `doneBytes`，故不再重复相加。
 */
function accumulatedBytes(p: {
  phase: string;
  bytes: number;
  doneBytes: number;
}): number {
  return p.doneBytes + (p.phase === "file" ? p.bytes : 0);
}

/** 候选①：主区已打开的 SSH 终端 tab（本地 tab 无 ssh，不能作为摆渡端点）。 */
const openSessions = computed<FerryCandidate[]>(() => {
  const out: FerryCandidate[] = [];
  const walk = (node: PaneNode | null) => {
    if (!node) return;
    if (node.kind === "leaf") {
      for (const tab of node.tabs) {
        if (tab.kind === "broadcast" || !tab.sessionId || !tab.ssh) continue;
        out.push({
          key: tab.sessionId,
          kind: "session",
          label: tab.title,
          hostId: tab.hostId ?? "",
          sessionId: tab.sessionId,
          connected: true,
          ssh: { ...tab.ssh },
          credentialId: tab.ssh.credentialId,
        });
      }
    } else {
      walk(node.children[0]);
      walk(node.children[1]);
    }
  };
  walk(pane.root);
  return out;
});

/** 候选②：已管理的 SSH 主机（按配置显式构造 ssh 对象；未连接时由 ferry_prepare 按需建连）。 */
const managedHosts = computed<FerryCandidate[]>(() =>
  session.allHosts
    .filter((h) => h.hostType === "ssh" && h.address)
    .map((h) => ({
      key: `host:${h.id}`,
      kind: "host" as const,
      label: h.name,
      hostId: h.id,
      connected: h.connected,
      ssh: {
        host: h.address!.trim(),
        port: h.port || 22,
        user: (h.user || "").trim(),
        password: h.password || "",
        group: h.group ?? "",
        displayName: h.name,
        keyId: h.keyId,
        keyData: h.keyData,
        keyPassphrase: h.keyPassphrase,
        x11Forwarding: h.x11Forwarding,
        x11Display: h.x11Display,
        x11Cookie: h.x11Cookie,
      },
      credentialId: h.credentialId,
    })),
);

const candidates = computed<FerryCandidate[]>(() => [
  ...openSessions.value,
  ...managedHosts.value,
]);

const candidateMap = computed(() => {
  const map = new Map<string, FerryCandidate>();
  for (const candidate of candidates.value) map.set(candidate.key, candidate);
  return map;
});

/** 目标 key → 展示名（进度条目用）。 */
const labelOf = (key: string): string => candidateMap.value.get(key)?.label ?? key;

/** 端点状态文本：连接中 / 已就绪 / 连接失败 / 原状态。 */
const statusOf = (key: string): string => {
  if (ferry.connecting.includes(key)) return t("ferry.connecting");
  if (ferry.errors[key]) return t("ferry.connectFailed");
  if (ferry.prepared[key]) return t("ferry.ready");
  return candidateMap.value.get(key)?.connected ? t("ferry.connected") : t("ferry.connectable");
};

/** 选择端点后立刻按需连接：浏览与传输都依赖已就绪的 handle。 */
const onSelectSource = (key: string) => {
  ferry.selectSource(key);
  const candidate = candidateMap.value.get(key);
  if (candidate) void ferry.prepare(candidate);
};

const onToggleTarget = (key: string) => {
  if (key === ferry.sourceKey) return;
  ferry.toggleTarget(key);
  if (ferry.targetKeys.includes(key)) {
    const candidate = candidateMap.value.get(key);
    if (candidate) void ferry.prepare(candidate);
  }
};

/** 源下拉变更：选中后按需连接；store 会把该端点从目标列表中移除。 */
const onSourceChange = (event: Event) => {
  const key = (event.target as HTMLSelectElement).value;
  if (key) onSelectSource(key);
};

/** 可添加的目标候选：排除源和被其他目标块占用的端点。 */
const availableTargets = computed(() =>
  candidates.value.filter((c) => c.key !== ferry.sourceKey && !ferry.targetKeys.includes(c.key)),
);

/** 某个目标块的下拉选项：保留自身当前值，排除源与其他块已占用的端点。 */
const targetOptions = (currentKey: string): FerryCandidate[] =>
  candidates.value.filter(
    (c) => c.key === currentKey || (c.key !== ferry.sourceKey && !ferry.targetKeys.includes(c.key)),
  );

/** 添加一个目标块：默认选中第一个可用候选，路径由用户单独填写。 */
const addTarget = () => {
  const candidate = availableTargets.value[0];
  if (candidate) onToggleTarget(candidate.key);
};

const removeTarget = (key: string) => onToggleTarget(key);

/** 目标块内切换机器：保持块位置，清理旧目标的路径。 */
const onTargetChange = (index: number, event: Event) => {
  const nextKey = (event.target as HTMLSelectElement).value;
  const oldKey = ferry.targetKeys[index];
  if (!nextKey || nextKey === oldKey) return;
  ferry.replaceTarget(oldKey, nextKey);
  const candidate = candidateMap.value.get(nextKey);
  if (candidate) void ferry.prepare(candidate);
};

/** 行内目标路径：直接写入该目标的独立路径。 */
const onTargetPathInput = (key: string, event: Event) => {
  ferry.setTargetPath(key, (event.target as HTMLInputElement).value);
};

/** 源路径浏览：确保源端点就绪后打开单列浏览。 */
const openBrowseSource = async () => {
  const key = ferry.sourceKey;
  const candidate = candidateMap.value.get(key);
  if (!candidate) {
    ferry.showNotice(t("ferry.selectSourceFirst"));
    return;
  }
  const ready = ferry.prepared[key] ?? (await ferry.prepare(candidate));
  if (ready) ferry.openBrowse("source", [key]);
};

/** 单个目标的路径浏览：每块独立打开，确定后只写回该目标。 */
const openBrowseTarget = async (key: string) => {
  const candidate = candidateMap.value.get(key);
  if (!candidate) return;
  const ready = ferry.prepared[key] ?? (await ferry.prepare(candidate));
  if (ready) ferry.openBrowse("target", [key], { [key]: candidate.label });
};

/** 传输失败的目标：成功目标的文件数/字节已由进度区展示，不再重复列出。 */
const failedResults = computed(() => ferry.results.filter((r) => !r.ok));

const startTransfer = () => {
  void ferry.start((key) => candidateMap.value.get(key));
};

/** 面板卸载时回收 ferry 自建连接；传输进行中不回收（任务仍持有 handle），已打开会话不受影响。 */
onBeforeUnmount(() => {
  if (!ferry.transferring) void ferry.releasePrepared();
});
</script>

<template>
  <div class="ferry-panel">
    <div class="ferry-tip">{{ t("ferry.tip") }}</div>

    <!-- 上部：源（单选 + 源路径） -->
    <div class="ferry-group">
      <div class="ferry-group-title">{{ t("ferry.source") }}</div>
      <div v-if="candidates.length" class="ferry-source-row">
        <select class="ferry-select" :value="ferry.sourceKey" @change="onSourceChange">
          <option value="">{{ t("ferry.selectSource") }}</option>
          <option v-for="c in candidates" :key="c.key" :value="c.key">{{ c.label }}</option>
        </select>
        <span v-if="ferry.sourceKey" class="ferry-status" :class="{ ready: !!ferry.prepared[ferry.sourceKey] }">
          {{ statusOf(ferry.sourceKey) }}
        </span>
      </div>
      <div v-else class="ferry-empty">{{ t("ferry.noCandidates") }}</div>
      <div class="ferry-field-row ferry-source-path">
        <input
          v-model="ferry.sourcePath"
          class="ferry-input"
          placeholder="/data/source"
          spellcheck="false"
        />
        <button class="ferry-btn small" :disabled="!ferry.sourceKey" @click="openBrowseSource">{{ t("ferry.browse") }}</button>
      </div>
    </div>

    <!-- 下部：目标（每块一个目标：目标主机 + 该目标独立路径） -->
    <div class="ferry-group">
      <div class="ferry-group-head">
        <span class="ferry-group-title">{{ t("ferry.targets", { count: ferry.targetKeys.length }) }}</span>
        <button class="ferry-btn small" :disabled="!availableTargets.length" @click="addTarget">
          {{ t("ferry.addTarget") }}
        </button>
      </div>

      <div v-if="ferry.targetKeys.length" class="ferry-targets">
        <div v-for="(key, index) in ferry.targetKeys" :key="key" class="ferry-target">
          <div class="ferry-target-head">
            <span class="ferry-target-index">{{ index + 1 }}</span>
            <select class="ferry-select" :value="key" @change="onTargetChange(index, $event)">
              <option v-for="c in targetOptions(key)" :key="c.key" :value="c.key">{{ c.label }}</option>
            </select>
            <span class="ferry-status" :class="{ ready: !!ferry.prepared[key] }">{{ statusOf(key) }}</span>
            <button class="ferry-icon-btn" :title="t('ferry.removeTarget')" @click="removeTarget(key)">×</button>
          </div>
          <div class="ferry-field-row">
            <input
              class="ferry-input"
              :value="ferry.targetPaths[key] ?? ''"
              :placeholder="t('ferry.targetPathPlaceholder')"
              spellcheck="false"
              @input="onTargetPathInput(key, $event)"
            />
            <button class="ferry-btn small" @click="openBrowseTarget(key)">{{ t("ferry.browse") }}</button>
          </div>
        </div>
      </div>
      <div v-else class="ferry-empty">{{ t("ferry.emptyTargets") }}</div>
    </div>

    <div class="ferry-actions">
      <button class="ferry-btn" :disabled="!ferry.transferring" @click="ferry.cancel">{{ t("ferry.cancel") }}</button>
      <button
        class="ferry-btn primary"
        :disabled="ferry.transferring"
        @click="startTransfer"
      >
        {{ ferry.transferring ? t("ferry.transferring") : t("ferry.start") }}
      </button>
    </div>

    <div v-if="ferry.notice" class="ferry-notice">{{ ferry.notice }}</div>

    <div v-if="Object.keys(ferry.progress).length" class="ferry-group">
      <div class="ferry-group-title">
        <span>{{ t("ferry.progress") }}</span>
        <!-- 实时速率：让用户能判断是否已跑满链路带宽，而不是只看百分比猜快慢 -->
        <span v-if="ferry.transferring" class="ferry-speed">
          {{ t("ferry.speed") }} {{ formatSpeed(ferry.speedBps) }}
        </span>
      </div>
      <div v-for="(p, key) in ferry.progress" :key="key" class="ferry-progress-item">
        <div class="ferry-progress-head">
          <span>{{ labelOf(key) }}</span>
          <span>
            {{ t("ferry.filesDone", { count: p.files }) }}<template v-if="p.skipped">{{ t("ferry.skippedInline", { count: p.skipped }) }}</template>
          </span>
        </div>
        <div v-if="ferry.transferring" class="ferry-bar">
          <span :style="{ width: `${currentPct(p)}%` }" />
        </div>
        <div class="ferry-progress-path" :title="p.path">
          <template v-if="p.phase === 'skip'">{{ t("ferry.skippedPath", { path: p.path }) }}</template>
          <template v-else-if="p.phase === 'done'">✓ {{ p.path }}</template>
          <template v-else>{{ p.path }}</template>
        </div>
        <div class="ferry-progress-meta">
          {{ t("ferry.accumulated", { size: formatBytes(accumulatedBytes(p)) }) }}
          <template v-if="ferry.transferring && p.phase === 'file' && p.total > 0">{{ t("ferry.currentPercent", { pct: currentPct(p) }) }}</template>
        </div>
        <!-- 停滞提示：进度区停住时给出可解释的原因，而不是让人以为界面卡死 -->
        <div v-if="ferry.transferring && ferry.stalledSeconds > 0" class="ferry-stall">
          {{ t("ferry.stalled", { secs: ferry.stalledSeconds }) }}
        </div>
      </div>
    </div>

    <!-- 成功结果已由进度区汇总，这里只保留失败目标，避免重复展示 -->
    <div v-if="failedResults.length" class="ferry-group">
      <div class="ferry-group-title">{{ t("ferry.failedTargets") }}</div>
      <div v-for="r in failedResults" :key="r.targetKey" class="ferry-result fail">
        <span>{{ labelOf(r.targetKey) }}</span>
        <span>{{ r.message }}</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.ferry-panel {
  padding: 8px 12px 16px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
}
.ferry-tip {
  color: var(--fg-dim);
  line-height: 1.5;
  margin-bottom: 8px;
}
.ferry-group {
  margin-bottom: 12px;
}
.ferry-group-title {
  color: var(--fg-muted);
  font-weight: 600;
  margin-bottom: 4px;
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}
/* 速率读数用等宽数字，数值跳动时不左右抖动 */
.ferry-speed {
  font-weight: 500;
  color: var(--fg-dim);
  font-variant-numeric: tabular-nums;
}
.ferry-list {
  border: 1px solid var(--border);
  border-radius: 4px;
  max-height: 180px;
  overflow-y: auto;
}
.ferry-item {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 26px;
  padding: 0 8px;
  cursor: default;
}
.ferry-item:hover {
  background: var(--border);
}
.ferry-item.active {
  background: var(--accent-soft);
}
.ferry-item.muted {
  opacity: 0.5;
}
/* 目标项：上行是勾选/标签/状态，下行显示该目标的有效路径（过长省略，悬停看全） */
.ferry-item-body {
  flex: 1;
  min-width: 0;
}
.ferry-item-line {
  display: flex;
  align-items: center;
  gap: 6px;
}
.ferry-item-path {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 3px);
  padding-left: 19px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  line-height: 14px;
  margin-bottom: 2px;
}
.ferry-custom {
  flex-shrink: 0;
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--accent);
  border: 1px solid var(--accent);
  border-radius: 3px;
  padding: 0 3px;
  line-height: 13px;
}
.ferry-radio,
.ferry-check {
  width: 13px;
  height: 13px;
  border: 1px solid var(--fg-subtle);
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}
.ferry-radio {
  border-radius: 50%;
}
.ferry-radio.on {
  background: var(--accent);
  border-color: var(--accent);
  box-shadow: inset 0 0 0 3px var(--bg-panel);
}
.ferry-check {
  border-radius: 3px;
}
.ferry-check.on {
  background: var(--accent);
  border-color: var(--accent);
}
.ferry-check svg {
  width: 11px;
  height: 11px;
  fill: none;
  stroke: var(--bg-base);
  stroke-width: 2;
}
.ferry-tag {
  font-size: calc(var(--ui-font-size) - 3px);
  padding: 0 4px;
  border-radius: 3px;
  line-height: 14px;
  border: 1px solid var(--fg-subtle);
  color: var(--fg-muted);
  flex-shrink: 0;
}
.ferry-tag.session {
  color: var(--success);
  border-color: var(--success);
}
.ferry-tag.host {
  color: var(--accent);
  border-color: var(--accent);
}
.ferry-label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex: 1;
}
.ferry-status {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 3px);
  flex-shrink: 0;
}
.ferry-status.ready {
  color: var(--success);
}
.ferry-empty {
  color: var(--fg-dim);
  padding: 6px 8px;
}
.ferry-field {
  display: block;
  margin-bottom: 8px;
}
.ferry-field > span:first-child {
  display: block;
  color: var(--fg-muted);
  margin-bottom: 3px;
}
.ferry-field-row {
  display: flex;
  gap: 4px;
}
.ferry-input {
  flex: 1;
  min-width: 0;
  height: 28px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--bg-panel);
  color: var(--fg);
  padding: 0 8px;
  font-size: calc(var(--ui-font-size) - 1px);
  outline: none;
}
.ferry-input:focus {
  border-color: var(--accent);
}
.ferry-default-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: -2px;
  margin-bottom: 8px;
}
.ferry-note {
  color: var(--fg-dim);
  line-height: 1.5;
  font-size: calc(var(--ui-font-size) - 2px);
}
.ferry-actions {
  display: flex;
  gap: 8px;
  margin-bottom: 10px;
  /* 操作按钮靠右对齐，与侧栏内容右边缘对齐 */
  justify-content: flex-end;
}
.ferry-btn {
  height: 28px;
  padding: 0 12px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-elevated);
  color: var(--fg);
  cursor: default;
  font-size: calc(var(--ui-font-size) - 1px);
}
.ferry-btn:hover:not(:disabled) {
  border-color: var(--accent);
}
.ferry-btn:disabled {
  opacity: 0.5;
}
.ferry-btn.small {
  padding: 0 8px;
}
.ferry-btn.primary {
  background: var(--accent);
  border-color: var(--accent);
  color: var(--bg-base);
}
.ferry-notice {
  color: var(--warning, var(--fg-muted));
  margin-bottom: 10px;
  line-height: 1.5;
}
.ferry-progress-item,
.ferry-result {
  padding: 4px 0;
  border-bottom: 1px solid var(--border);
}
.ferry-progress-head,
.ferry-result {
  display: flex;
  justify-content: space-between;
  gap: 6px;
}
.ferry-progress-path {
  color: var(--fg-dim);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: calc(var(--ui-font-size) - 2px);
}
/* 当前文件进度条 */
.ferry-bar {
  height: 4px;
  margin: 4px 0;
  border-radius: 2px;
  background: var(--border);
  overflow: hidden;
}
.ferry-bar span {
  display: block;
  height: 100%;
  background: var(--accent);
  transition: width 0.2s linear;
}
.ferry-progress-meta {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 3px);
}
/* 停滞提示：比常规元信息更醒目，但不抢失败结果的红色语义 */
.ferry-stall {
  margin-top: 2px;
  color: var(--warning, var(--accent));
  font-size: calc(var(--ui-font-size) - 3px);
}
.ferry-result.fail {
  color: var(--error, var(--fg-muted));
}
/* ===== 新布局：上部源、下部目标块 ===== */
/* 源：下拉 + 连接状态同一行 */
.ferry-source-row {
  display: flex;
  align-items: center;
  gap: 6px;
}
.ferry-source-row .ferry-select {
  flex: 1;
  min-width: 0;
}
.ferry-source-path {
  margin-top: 4px;
}
/* 目标区标题栏：标题 + 添加目标按钮 */
.ferry-group-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 4px;
}
.ferry-group-head .ferry-group-title {
  margin-bottom: 0;
}
/* 通用下拉选择器 */
.ferry-select {
  flex: 1;
  min-width: 0;
  height: 28px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--bg-panel);
  color: var(--fg);
  padding: 0 6px;
  font-size: calc(var(--ui-font-size) - 1px);
  outline: none;
}
.ferry-select:focus {
  border-color: var(--accent);
}
/* 目标块列表：每块对应一台目标 */
.ferry-targets {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-bottom: 6px;
}
.ferry-target {
  border: 1px solid var(--border);
  border-radius: 4px;
  padding: 6px 8px;
  background: var(--bg-panel);
}
.ferry-target-head {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 4px;
}
.ferry-target-head .ferry-select {
  flex: 1;
  min-width: 0;
}
/* 目标序号徽标 */
.ferry-target-index {
  flex-shrink: 0;
  width: 16px;
  height: 16px;
  border-radius: 50%;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: calc(var(--ui-font-size) - 3px);
  display: inline-flex;
  align-items: center;
  justify-content: center;
}
/* 目标块移除按钮 */
.ferry-icon-btn {
  flex-shrink: 0;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 4px;
  background: transparent;
  color: var(--fg-dim);
  cursor: default;
  font-size: 14px;
  line-height: 1;
}
.ferry-icon-btn:hover {
  color: var(--fg);
  border-color: var(--border);
}
</style>
