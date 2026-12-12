<template>
  <section class="monitor-panel">
    <header class="m-head">
      <span class="m-src" :title="sourceTitle">
        <span class="m-dot" :class="target?.kind ?? 'none'"></span>
        <span class="m-src-text">{{ sourceLabel }}</span>
      </span>
      <button
        class="m-refresh"
        :class="{ spinning: refreshing }"
        :disabled="!target || refreshing"
        :title="t('monitor.refresh')"
        :aria-label="t('monitor.refresh')"
        @click="manualRefresh"
      >
        <svg viewBox="0 0 24 24" width="13" height="13" aria-hidden="true">
          <path
            d="M23 4v6h-6M20.49 15a9 9 0 1 1-2.12-9.36L23 10"
            fill="none"
            stroke="currentColor"
            stroke-width="2.2"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
      </button>
    </header>

    <div v-if="error" class="m-error">{{ error }}</div>

    <template v-else-if="target && snap">
      <!-- 环形仪表：CPU / 内存 -->
      <div class="m-rings">
        <div v-for="r in rings" :key="r.key" class="ring">
          <svg class="ring-svg" viewBox="0 0 72 72">
            <circle class="ring-track" cx="36" cy="36" r="30" />
            <circle
              class="ring-fill"
              cx="36"
              cy="36"
              r="30"
              :stroke="gaugeColor(r.pct)"
              :stroke-dasharray="RING_C"
              :stroke-dashoffset="RING_C * (1 - r.pct / 100)"
            />
          </svg>
          <div class="ring-center">
            <span class="ring-pct">{{ Math.round(r.pct) }}<i>%</i></span>
          </div>
          <div class="ring-label">{{ r.label }}</div>
          <div class="ring-sub" :title="r.sub">{{ r.sub }}</div>
        </div>
      </div>

      <!-- CPU 趋势：近 2 分钟（每 2s 一次） -->
      <div class="m-card m-spark">
        <div class="m-card-head">
          <span class="m-card-title">{{ t("monitor.cpuTrend") }}</span>
          <span class="m-card-hint">{{ t("monitor.peakHint", { peak: peak.toFixed(0) }) }}</span>
        </div>
        <svg class="spark" viewBox="0 0 100 40" preserveAspectRatio="none">
          <line class="spark-grid" x1="0" y1="10" x2="100" y2="10" />
          <line class="spark-grid" x1="0" y1="20" x2="100" y2="20" />
          <line class="spark-grid" x1="0" y1="30" x2="100" y2="30" />
          <path v-if="spark.area" class="spark-area" :d="spark.area" />
          <path v-if="spark.line" class="spark-line" :d="spark.line" />
          <circle v-if="spark.last" class="spark-dot" :cx="spark.last.x" :cy="spark.last.y" r="1.6" />
        </svg>
      </div>

      <!-- 负载 + 运行信息 -->
      <div class="m-card m-load">
        <div class="m-card-head">
          <span class="m-card-title">{{ t("monitor.load") }}</span>
          <span class="m-card-hint">{{ t("monitor.cores", { count: snap.cpu_cores }) }}</span>
        </div>
        <div class="load-row">
          <div v-for="l in loads" :key="l.k" class="load-cell">
            <span class="load-k">{{ l.k }}</span>
            <span class="load-v" :style="{ color: gaugeColor(l.pct) }">{{ l.v.toFixed(2) }}</span>
          </div>
        </div>
        <div class="m-card-foot">
          <span>{{ t("monitor.uptime", { uptime: fmtUptime(snap.uptime_secs) }) }}</span>
          <span>{{ lastUpdate }}</span>
        </div>
      </div>

      <!-- 磁盘：按挂载点 / 文件系统逐个列出（根分区 / 系统盘在最前） -->
      <div class="m-card m-disk">
        <div class="m-card-head">
          <span class="m-card-title">{{ t("monitor.disks") }}</span>
          <span class="m-card-hint">{{ t("monitor.diskCount", { count: diskRows.length }) }}</span>
        </div>
        <div
          v-for="d in diskRows"
          :key="d.mount"
          class="disk-row"
          :title="`${d.fs} · ${t('monitor.used', { size: fmtBytes(d.used_bytes) })} / ${t('monitor.total', { size: fmtBytes(d.total_bytes) })}`"
        >
          <div class="disk-row-head">
            <span class="disk-mount">{{ d.mount }}</span>
            <span class="disk-pct" :style="{ color: gaugeColor(d.pct) }">{{ d.pct.toFixed(0) }}%</span>
          </div>
          <div class="disk-bar">
            <div
              class="disk-fill"
              :style="{ width: `${d.pct}%`, background: gaugeColor(d.pct) }"
            ></div>
          </div>
          <div class="disk-foot">{{ fmtBytes(d.used_bytes) }} / {{ fmtBytes(d.total_bytes) }}</div>
        </div>
        <div v-if="!diskRows.length" class="m-card-foot">
          <span>{{ t("monitor.disksEmpty") }}</span>
        </div>
      </div>
    </template>

    <div v-else-if="target" class="m-empty">{{ t("monitor.collecting") }}</div>
    <div v-else class="m-hint">
      {{ t("monitor.hint") }}
    </div>
  </section>
</template>

<script setup lang="ts">
/**
 * ResourceMonitorPanel —— 资源监控（跟随主窗体活动终端）
 *
 * 数据来源由 panelStore.monitorTarget 决定：
 * - SSH 会话：`monitor_snapshot`（远端 exec 读 /proc 与 df）；
 * - 本地会话：`local_monitor_snapshot`（Rust 端 sysinfo 采集本机）。
 * 两者返回同一结构，渲染逻辑完全共用。
 *
 * 交互细节：
 * - 切换活动 tab / 关闭会话 / 打开设置页时立刻重建轮询并清空旧快照，
 *   异步响应按 sessionId 校验，丢弃切换前发出的迟到结果（防止 A 主机数据盖到 B 主机）；
 * - 每 2s 轮询一次，同时保留最近 60 个 CPU 采样点画趋势线（约 2 分钟）。
 */
import { ref, computed, watch, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore } from "../stores/paneStore";
import { usePanelStore } from "../stores/panelStore";
import { t } from "../lib/i18n";

interface DiskUsage {
  /** 挂载点（Linux 如 `/`、`/home`；Windows 为盘符 `C:\`） */
  mount: string;
  /** 文件系统或设备名（`/dev/nvme0n1p2`、`ext4`、`NTFS`） */
  fs: string;
  total_bytes: number;
  used_bytes: number;
}

interface ResourceSnapshot {
  cpu_percent: number;
  cpu_cores: number;
  mem_total_kib: number;
  mem_used_kib: number;
  /** 已过滤虚拟文件系统，根分区 / 系统盘排最前 */
  disks: DiskUsage[];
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
/** 手动刷新中：按钮图标转一圈做即时反馈（轮询刷新不转，避免每 2s 闪一下） */
const refreshing = ref(false);

/** 环形仪表半径/周长（viewBox 72×72，r=30） */
const RING_C = 2 * Math.PI * 30;
/** 趋势图采样上限：60 × 2s ≈ 2 分钟 */
const HIST_MAX = 60;
/** CPU 历史采样（本地/远端切换时清空，避免两台机器数据混在一条线里） */
const history = ref<number[]>([]);

const target = computed(() => panel.monitorTarget);

/** 当前跟随的终端 tab（取标题做 tooltip） */
const activeTab = computed(() => {
  const sid = target.value?.sessionId;
  if (!sid) return null;
  return pane.collectTabs().find((t) => t.tab.sessionId === sid)?.tab ?? null;
});
const sourceLabel = computed(() => {
  const tg = target.value;
  if (!tg) return t("monitor.noTerminal");
  if (tg.kind === "local") return t("monitor.localHost");
  const ssh = activeTab.value?.ssh;
  return ssh ? `${ssh.user}@${ssh.host}` : t("monitor.sshSession");
});
const sourceTitle = computed(() =>
  target.value?.kind === "local" ? t("monitor.localTitle") : activeTab.value?.title ?? "",
);
const clamp = (v: number) => Math.max(0, Math.min(100, v));
const memPct = computed(() => {
  const s = snap.value;
  if (!s || s.mem_total_kib === 0) return 0;
  return clamp((s.mem_used_kib / s.mem_total_kib) * 100);
});
/** 磁盘列表：后端已剔虚拟文件系统、根分区 / 系统盘置顶，这里只补百分比 */
const diskRows = computed(() =>
  (snap.value?.disks ?? []).map((d) => ({
    ...d,
    pct: d.total_bytes > 0 ? clamp((d.used_bytes / d.total_bytes) * 100) : 0,
  })),
);

/** 用量分档配色：常规 accent，偏高 warning，接近打满 danger */
function gaugeColor(pct: number): string {
  if (pct >= 90) return "var(--danger)";
  if (pct >= 70) return "var(--warning)";
  return "var(--accent)";
}

/** 两个环形仪表的展示数据 */
const rings = computed(() => {
  const s = snap.value;
  return [
    {
      key: "cpu",
      label: "CPU",
      pct: s ? clamp(s.cpu_percent) : 0,
      sub: s ? t("monitor.cores", { count: s.cpu_cores }) : "—",
    },
    {
      key: "mem",
      label: t("monitor.memory"),
      pct: memPct.value,
      sub: s ? `${fmtKib(s.mem_used_kib)} / ${fmtKib(s.mem_total_kib)}` : "—",
    },
  ];
});

/** 负载三档：按核数归一成百分比上色（1m/5m/15m 分别判断） */
const loads = computed(() => {
  const s = snap.value;
  if (!s) return [];
  const cores = Math.max(1, s.cpu_cores);
  return [
    { k: "1m", v: s.load1, pct: (s.load1 / cores) * 100 },
    { k: "5m", v: s.load5, pct: (s.load5 / cores) * 100 },
    { k: "15m", v: s.load15, pct: (s.load15 / cores) * 100 },
  ];
});

const peak = computed(() => (history.value.length ? Math.max(...history.value) : 0));

/** 历史采样 → SVG 折线与面积路径（viewBox 100×40，尾部留 2px 内边距） */
const spark = computed(() => {
  const data = history.value;
  if (data.length < 2) return { line: "", area: "", last: null as null | { x: number; y: number } };
  const w = 100;
  const h = 40;
  const pts = data.map((v, i) => {
    const x = (i / (data.length - 1)) * w;
    const y = h - 2 - (clamp(v) / 100) * (h - 4);
    return { x, y };
  });
  const line = pts.map((p, i) => `${i === 0 ? "M" : "L"}${p.x.toFixed(2)} ${p.y.toFixed(2)}`).join(" ");
  const area = `${line} L${w} ${h} L0 ${h} Z`;
  return { line, area, last: pts[pts.length - 1] };
});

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
  if (d > 0) return t("monitor.uptimeDays", { d, h, m });
  if (h > 0) return t("monitor.uptimeHours", { h, m });
  return t("monitor.uptimeMinutes", { m });
}

let timer: number | null = null;

async function fetchOnce() {
  const tg = target.value;
  if (!tg) return;
  error.value = "";
  try {
    const s =
      tg.kind === "ssh"
        ? await invoke<ResourceSnapshot>("monitor_snapshot", { sessionId: tg.sessionId })
        : await invoke<ResourceSnapshot>("local_monitor_snapshot");
    // 会话已切换 / 关闭：旧请求的结果作废，避免显示上一台主机的数据
    const now = target.value;
    if (!now || now.sessionId !== tg.sessionId || now.kind !== tg.kind) return;
    snap.value = s;
    lastUpdate.value = new Date().toLocaleTimeString();
    history.value = [...history.value, clamp(s.cpu_percent)].slice(-HIST_MAX);
  } catch (e) {
    const now = target.value;
    if (!now || now.sessionId !== tg.sessionId) return;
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
  if (!target.value) {
    // 主窗体不再显示终端：停止采集、清空数据，面板保持打开以便切回时无需重开
    snap.value = null;
    error.value = "";
    lastUpdate.value = "";
    history.value = [];
    return;
  }
  void fetchOnce();
  timer = window.setInterval(() => void fetchOnce(), 2000);
}

/** 手动刷新：至少转 350ms，避免本地采集瞬间完成时看不出点击反馈 */
async function manualRefresh() {
  if (!target.value || refreshing.value) return;
  refreshing.value = true;
  try {
    await Promise.all([fetchOnce(), new Promise((resolve) => setTimeout(resolve, 350))]);
  } finally {
    refreshing.value = false;
  }
}

watch(
  () => {
    const tg = target.value;
    return tg ? `${tg.kind}:${tg.sessionId}` : "";
  },
  () => {
    snap.value = null;
    history.value = [];
    startPoll();
  },
);
onMounted(startPoll);
onUnmounted(stopPoll);
</script>

<style scoped>
.monitor-panel {
  padding: 10px 10px 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  height: 100%;
  box-sizing: border-box;
  overflow-y: auto;
}
/* ===== 顶部来源条 ===== */
.m-head {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 8px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--bg-elevated);
}
.m-src {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 6px;
}
.m-src-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.m-dot {
  width: 7px;
  height: 7px;
  flex: none;
  border-radius: 50%;
  background: var(--fg-dim);
}
.m-dot.local {
  background: var(--success);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--success) 22%, transparent);
}
.m-dot.ssh {
  background: var(--accent);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 22%, transparent);
}
.m-refresh {
  width: 24px;
  height: 24px;
  flex: none;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  /* 幽灵图标按钮：默认无框无底，仅保留圆形热区；悬停时才浮出极淡的圆形底色 */
  border: none;
  border-radius: 50%;
  background: transparent;
  color: var(--fg-muted);
  cursor: default;
  transition: color 0.15s ease, background 0.15s ease, transform 0.15s ease;
}
.m-refresh:hover:not(:disabled) {
  color: var(--accent);
  background: var(--bg-base);
}
.m-refresh:active:not(:disabled) {
  transform: scale(0.92);
}
.m-refresh:disabled {
  opacity: 0.45;
}
.m-refresh.spinning svg {
  animation: m-spin 0.7s linear infinite;
}
@keyframes m-spin {
  to {
    transform: rotate(360deg);
  }
}

/* ===== 环形仪表 ===== */
.m-rings {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 10px;
}
.ring {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  padding: 8px 6px 6px;
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--bg-elevated);
}
.ring-svg {
  width: 84px;
  height: 84px;
  transform: rotate(-90deg);
}
.ring-track {
  fill: none;
  stroke: var(--border);
  stroke-width: 7;
}
.ring-fill {
  fill: none;
  stroke-width: 7;
  stroke-linecap: round;
  transition: stroke-dashoffset 0.5s cubic-bezier(0.4, 0, 0.2, 1), stroke 0.3s ease;
}
.ring-center {
  position: absolute;
  top: 8px;
  left: 0;
  right: 0;
  height: 84px;
  display: flex;
  align-items: center;
  justify-content: center;
  pointer-events: none;
}
.ring-pct {
  font-size: calc(var(--ui-font-size) + 4px);
  font-variant-numeric: tabular-nums;
  color: var(--fg);
}
.ring-pct i {
  font-style: normal;
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--fg-dim);
  margin-left: 1px;
}
.ring-label {
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
}
.ring-sub {
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: calc(var(--ui-font-size) - 4px);
  color: var(--fg-dim);
  font-variant-numeric: tabular-nums;
}

/* ===== 通用卡片 ===== */
.m-card {
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--bg-elevated);
  padding: 8px 9px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.m-card-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}
.m-card-title {
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
}
.m-card-hint,
.m-card-foot {
  font-size: calc(var(--ui-font-size) - 4px);
  color: var(--fg-dim);
  font-variant-numeric: tabular-nums;
}
.m-card-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

/* ===== CPU 趋势 ===== */
.m-spark {
  gap: 4px;
}
.spark {
  width: 100%;
  height: 52px;
  display: block;
  overflow: visible;
}
.spark-grid {
  stroke: var(--border);
  stroke-width: 1;
  vector-effect: non-scaling-stroke;
  opacity: 0.6;
}
.spark-area {
  fill: var(--accent);
  opacity: 0.16;
}
.spark-line {
  fill: none;
  stroke: var(--accent);
  stroke-width: 1.6;
  stroke-linejoin: round;
  stroke-linecap: round;
  vector-effect: non-scaling-stroke;
}
.spark-dot {
  fill: var(--accent);
}

/* ===== 磁盘（按挂载点逐条） ===== */
.disk-row {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 4px 0;
}
.disk-row + .disk-row {
  border-top: 1px dashed var(--border);
}
.disk-row-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}
.disk-mount {
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
  color: var(--fg);
}
.disk-pct {
  flex: none;
  font-variant-numeric: tabular-nums;
}
.disk-foot {
  color: var(--fg-muted);
  font-variant-numeric: tabular-nums;
}
.disk-bar {
  height: 7px;
  border-radius: 4px;
  background: var(--border);
  overflow: hidden;
}
.disk-fill {
  height: 100%;
  border-radius: 4px;
  transition: width 0.5s cubic-bezier(0.4, 0, 0.2, 1), background 0.3s ease;
}

/* ===== 负载 ===== */
.load-row {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 6px;
}
.load-cell {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 1px;
  padding: 5px 0 3px;
  border: 1px solid var(--border);
  border-radius: 7px;
  background: var(--bg-base);
}
.load-k {
  font-size: calc(var(--ui-font-size) - 5px);
  color: var(--fg-dim);
}
.load-v {
  font-size: calc(var(--ui-font-size) - 1px);
  font-variant-numeric: tabular-nums;
}

/* ===== 状态提示 ===== */
.m-error {
  color: var(--danger);
  font-size: calc(var(--ui-font-size) - 2px);
  word-break: break-all;
  padding: 4px 2px;
}
.m-empty,
.m-hint {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.6;
  padding: 6px 2px;
}
.m-empty {
  animation: m-pulse 1.6s ease-in-out infinite;
}
@keyframes m-pulse {
  0%,
  100% {
    opacity: 0.55;
  }
  50% {
    opacity: 1;
  }
}
</style>
