<template>
  <section class="monitor-panel">
    <div class="monitor-toolbar">
      <select v-model="selectedSession" class="monitor-session" :disabled="loading">
        <option value="">选择 SSH 会话…</option>
        <option v-for="s in sessions" :key="s.sessionId" :value="s.sessionId">{{ s.title }}</option>
      </select>
    </div>
    <div v-if="error" class="monitor-error">{{ error }}</div>
    <div v-if="snap" class="monitor-body">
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
    <div v-if="!snap && !error" class="monitor-empty">等待数据…</div>
    <div v-if="!selectedSession" class="monitor-hint">请选择右侧终端中已连接的 SSH 会话进行监控。</div>
  </section>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore } from "../stores/paneStore";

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
const selectedSession = ref("");
const snap = ref<ResourceSnapshot | null>(null);
const error = ref("");
const loading = ref(false);
const lastUpdate = ref("");

// 列出所有 SSH 会话（含 ssh 字段的 tab）供选择；默认选中当前活动会话
const sessions = computed(() => {
  return pane
    .collectTabs()
    .filter((t) => t.tab.ssh)
    .map((t) => ({ sessionId: t.tab.sessionId ?? "", title: t.tab.title }));
});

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
  if (!selectedSession.value) return;
  loading.value = true;
  error.value = "";
  try {
    const s = await invoke<ResourceSnapshot>("monitor_snapshot", {
      sessionId: selectedSession.value,
    });
    snap.value = s;
    lastUpdate.value = new Date().toLocaleTimeString();
  } catch (e) {
    error.value = String(e);
    snap.value = null;
  } finally {
    loading.value = false;
  }
}

function startPoll() {
  if (timer !== null) clearInterval(timer);
  if (!selectedSession.value) {
    snap.value = null;
    return;
  }
  fetchOnce();
  timer = window.setInterval(fetchOnce, 2000);
}

function stopPoll() {
  if (timer !== null) {
    clearInterval(timer);
    timer = null;
  }
}

watch(selectedSession, startPoll);

onMounted(() => {
  // 默认选中当前活动 SSH 会话，否则首个可用会话
  const active = sessions.value.find((s) => s.sessionId === pane.activeSessionId);
  if (active) selectedSession.value = active.sessionId;
  else if (sessions.value.length) selectedSession.value = sessions.value[0].sessionId;
  startPoll();
});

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
.monitor-session {
  width: 100%;
  height: 26px;
  background: var(--bg-base);
  color: var(--fg);
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  font-size: calc(var(--ui-font-size) - 1px);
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
