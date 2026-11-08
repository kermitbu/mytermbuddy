<template>
  <section class="monitor-panel">
    <div class="monitor-toolbar">
      <span class="monitor-source" :title="sourceTitle">{{ sourceLabel }}</span>
      <button @click="startPoll" :disabled="!panel.activeSshSessionId" title="立即刷新">⟳</button>
    </div>
    <div v-if="error" class="monitor-error">{{ error }}</div>
    <div v-if="snap && panel.activeSshSessionId" class="monitor-body">
      <div class="gauge">
        <div class="gauge-label">CPU</div>
        <div class="bar"><div class="fill" :style="{ width: clampPct(snap.cpu_percent) }"></div></div>
        <div class="gauge-val">{{ snap.cpu_percent.toFixed(1) }}% · {{ snap.cpu_cores }} 核</div>
      </div>
      <div class="gauge">
        <div class="gauge-label">内存</div>
        <div class="bar"><div class="fill" :style="{ width: memPct }"></div></div>
        <div class="gauge-val">{{ fmtKib(snap.mem_used_kib) }} / {{ fmtKib(snap.mem_total_kib) }}（{{ memPct }}）</div>
      </div>
      <div class="gauge">
        <div class="gauge-label">磁盘 /</div>
        <div class="bar"><div class="fill" :style="{ width: diskPct }"></div></div>
        <div class="gauge-val">{{ fmtBytes(snap.disk_used_bytes) }} / {{ fmtBytes(snap.disk_total_bytes) }}（{{ diskPct }}）</div>
      </div>
      <div class="kv">负载（1/5/15）：{{ snap.load1.toFixed(2) }} / {{ snap.load5.toFixed(2) }} / {{ snap.load15.toFixed(2) }}</div>
      <div class="kv">开机时长：{{ fmtUptime(snap.uptime_secs) }}</div>
      <div class="kv muted">每 2s 刷新 · {{ lastUpdate }}</div>
    </div>
    <div v-if="!snap && !error && panel.activeSshSessionId" class="monitor-empty">等待数据…</div>
    <div v-if="!panel.activeSshSessionId" class="monitor-hint">资源监控跟随主窗体当前 SSH 终端；本地终端或没有 SSH 会话时不显示监控数据。</div>
  </section>
</template>

<script setup lang="ts">
/**
 * ResourceMonitorPanel —— 资源监控（跟随主窗体活动 SSH 终端）
 *
 * - 会话来源由 panelStore.activeSshSessionId 决定：活动 tab 带 ssh 字段才视为可监控会话；
 * - 切换活动 SSH tab 时立即采集新会话并重建 2s 轮询，无需关闭再打开面板；
 * - 活动会话关闭 / 切到本地终端 / 打开设置主题页时停止轮询并清空快照，不残留旧主机数据；
 * - 异步响应按 sessionId 校验，丢弃切换前发出的迟到结果（防止 A 主机数据覆盖 B 主机）。
 */
import { ref, computed, watch, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore } from "../stores/paneStore";
import { usePanelStore } from "../stores/panelStore";

interface ResourceSnapshot {
  cpu_percent: number;
  cpu_cores: number;
  mem_total_kib: number;
  mem_used_kib: number;
  disk_total_bytes: number;
  disk_used_bytes: number;
  load1: number;
  load5: number;
  load15: number;
  uptime_secs: number;
}

const pane = usePaneStore();
const panel = usePanelStore();
const snap = ref<ResourceSnapshot | null>(null);
const error = ref("");
const lastUpdate = ref("");

/** 工具栏来源标签：显示当前跟随的 SSH 连接（不再提供会话下拉） */
const activeTab = computed(() => {
  const sid = panel.activeSshSessionId;
  if (!sid) return null;
  return pane.collectTabs().find((t) => t.tab.sessionId === sid)?.tab ?? null;
});
const sourceLabel = computed(() => {
  const ssh = activeTab.value?.ssh;
  return ssh ? `SSH · ${ssh.user}@${ssh.host}` : "未连接 SSH 会话";
});
const sourceTitle = computed(() => activeTab.value?.title ?? "");

const memPct = computed(() => {
  const s = snap.value;
  if (!s || s.mem_total_kib === 0) return "0%";
  return `${((s.mem_used_kib / s.mem_total_kib) * 100).toFixed(1)}%`;
});

const diskPct = computed(() => {
  const s = snap.value;
  if (!s || s.disk_total_bytes === 0) return "0%";
  return `${((s.disk_used_bytes / s.disk_total_bytes) * 100).toFixed(1)}%`;
});

function clampPct(v: number): string {
  return `${Math.max(0, Math.min(100, v)).toFixed(1)}%`;
}

function fmtKib(kib: number): string {
  if (kib < 1024) return `${kib} KiB`;
  if (kib < 1024 * 1024) return `${(kib / 1024).toFixed(1)} MiB`;
  return `${(kib / 1024 / 1024).toFixed(2)} GiB`;
}

function fmtBytes(b: number): string {
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  if (b < 1024 * 1024 * 1024) return `${(b / 1024 / 1024).toFixed(1)} MB`;
  return `${(b / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

function fmtUptime(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}天 ${h}时 ${m}分`;
  if (h > 0) return `${h}时 ${m}分`;
  return `${m}分`;
}

let timer: number | null = null;

async function fetchOnce() {
  const sid = panel.activeSshSessionId;
  if (!sid) return;
  error.value = "";
  try {
    const s = await invoke<ResourceSnapshot>("monitor_snapshot", { sessionId: sid });
    // 会话已切换 / 关闭：旧请求的结果作废，避免显示上一台主机的数据
    if (panel.activeSshSessionId !== sid) return;
    snap.value = s;
    lastUpdate.value = new Date().toLocaleTimeString();
  } catch (e) {
    if (panel.activeSshSessionId !== sid) return;
    error.value = String(e);
    snap.value = null;
  }
}

function stopPoll() {
  if (timer !== null) {
    clearInterval(timer);
    timer = null;
  }
}

function startPoll() {
  stopPoll();
  const sid = panel.activeSshSessionId;
  if (!sid) {
    // 主窗体不再显示 SSH 会话：停止采集、清空数据，面板保持打开以便切回时无需重开
    snap.value = null;
    error.value = "";
    lastUpdate.value = "";
    return;
  }
  void fetchOnce();
  timer = window.setInterval(() => void fetchOnce(), 2000);
}

watch(() => panel.activeSshSessionId, startPoll);
onMounted(startPoll);
onUnmounted(stopPoll);
</script>

<style scoped>
.monitor-panel {
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  height: 100%;
  box-sizing: border-box;
}
.monitor-toolbar {
  display: flex;
  align-items: center;
  gap: 4px;
}
.monitor-source {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.monitor-toolbar button {
  height: 26px;
  min-width: 26px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  cursor: default;
}
.monitor-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.gauge {
  display: flex;
  flex-direction: column;
  gap: 3px;
}
.gauge-label {
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
}
.bar {
  height: 8px;
  background: var(--border);
  border-radius: 4px;
  overflow: hidden;
}
.fill {
  height: 100%;
  background: var(--accent);
  transition: width 0.4s ease;
}
.gauge-val {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
}
.kv {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
}
.kv.muted {
  color: var(--fg-dim);
}
.monitor-error {
  color: var(--danger);
  font-size: calc(var(--ui-font-size) - 2px);
  word-break: break-all;
}
.monitor-empty,
.monitor-hint {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 8px 0;
}
</style>
