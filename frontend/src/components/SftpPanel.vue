<template>
  <section class="sftp-panel">
    <div class="sftp-toolbar">
      <select v-model="selectedSession" class="sftp-session" :disabled="loading">
        <option value="">选择 SSH 会话…</option>
        <option v-for="s in sessions" :key="s.sessionId" :value="s.sessionId">{{ s.title }}</option>
      </select>
      <button @click="goUp" :disabled="!canGoUp || loading" title="上级目录">↑</button>
      <button @click="goRoot" :disabled="loading" title="根目录">/</button>
      <button @click="refresh" :disabled="!selectedSession || loading" title="刷新">⟳</button>
    </div>
    <div class="sftp-path" v-if="selectedSession">{{ currentPath }}</div>
    <div class="sftp-list" v-if="selectedSession">
      <div
        v-for="e in entries"
        :key="e.name"
        class="sftp-row"
        :class="{ sel: selected === e.name }"
        @click="selected = e.name"
        @dblclick="onDblClick(e)"
      >
        <span class="sftp-icon">{{ e.is_dir ? '📁' : (e.is_symlink ? '🔗' : '📄') }}</span>
        <span class="sftp-name">{{ e.name }}</span>
        <span class="sftp-size">{{ e.is_dir ? '' : formatSize(e.size) }}</span>
        <span class="sftp-mtime">{{ formatMtime(e.mtime) }}</span>
        <span class="sftp-perm">{{ formatPerm(e.permissions) }}</span>
      </div>
      <div v-if="!loading && entries.length === 0" class="sftp-empty">空目录</div>
      <div v-if="loading" class="sftp-empty">加载中…</div>
    </div>
    <div v-if="error" class="sftp-error">{{ error }}</div>
    <div class="sftp-actions" v-if="selectedSession">
      <button @click="mkdir" :disabled="loading">新建目录</button>
      <button @click="upload" :disabled="loading">上传</button>
      <button @click="removeSelected" :disabled="!selected || loading">删除</button>
      <button @click="renameSelected" :disabled="!selected || loading">重命名</button>
      <input ref="fileInput" type="file" style="display:none" @change="onFilePicked" />
    </div>
    <div v-if="!selectedSession" class="sftp-hint">请先在右侧开一个 SSH 终端会话，再选择它进行文件管理。</div>
  </section>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore } from "../stores/paneStore";

interface SftpEntry {
  name: string;
  is_dir: boolean;
  is_symlink: boolean;
  size?: number;
  mtime?: number;
  permissions?: number;
}

const pane = usePaneStore();
const selectedSession = ref("");
const currentPath = ref("/");
const entries = ref<SftpEntry[]>([]);
const selected = ref("");
const loading = ref(false);
const error = ref("");
const fileInput = ref<HTMLInputElement | null>(null);

// 列出所有 SSH 会话（含 ssh 字段的 tab）供选择
const sessions = computed(() => {
  return pane
    .collectTabs()
    .filter((t) => t.tab.ssh)
    .map((t) => ({ sessionId: t.tab.sessionId ?? "", title: t.tab.title }));
});

const canGoUp = computed(
  () => currentPath.value !== "/" && currentPath.value !== "",
);

watch(selectedSession, () => {
  selected.value = "";
  refresh();
});

onMounted(() => {
  // 默认选中第一个可用 SSH 会话
  if (sessions.value.length && !selectedSession.value) {
    selectedSession.value = sessions.value[0].sessionId;
  }
});

async function refresh() {
  if (!selectedSession.value) return;
  loading.value = true;
  error.value = "";
  try {
    const list = await invoke<SftpEntry[]>("sftp_list", {
      sessionId: selectedSession.value,
      path: currentPath.value,
    });
    entries.value = list;
    selected.value = "";
  } catch (e) {
    error.value = String(e);
    entries.value = [];
  } finally {
    loading.value = false;
  }
}

function joinPath(base: string, name: string): string {
  if (base.endsWith("/")) return base + name;
  return base + "/" + name;
}

async function onDblClick(e: SftpEntry) {
  if (e.is_dir) {
    currentPath.value = joinPath(currentPath.value, e.name);
    await refresh();
  } else {
    await download(e);
  }
}

function goUp() {
  if (!canGoUp.value) return;
  const p = currentPath.value.replace(/\/$/, "");
  const idx = p.lastIndexOf("/");
  currentPath.value = idx <= 0 ? "/" : p.slice(0, idx);
  refresh();
}

function goRoot() {
  currentPath.value = "/";
  refresh();
}

async function download(e: SftpEntry) {
  if (!selectedSession.value) return;
  loading.value = true;
  error.value = "";
  try {
    const data = (await invoke<number[]>("sftp_read", {
      sessionId: selectedSession.value,
      path: joinPath(currentPath.value, e.name),
    })) as number[];
    const bytes = new Uint8Array(data);
    const blob = new Blob([bytes]);
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = e.name;
    a.click();
    URL.revokeObjectURL(url);
  } catch (err) {
    error.value = String(err);
  } finally {
    loading.value = false;
  }
}

function mkdir() {
  const name = window.prompt("新建目录名：");
  if (!name || !selectedSession.value) return;
  loading.value = true;
  error.value = "";
  invoke("sftp_mkdir", {
    sessionId: selectedSession.value,
    path: joinPath(currentPath.value, name),
  })
    .then(() => refresh())
    .catch((e) => (error.value = String(e)))
    .finally(() => (loading.value = false));
}

function upload() {
  fileInput.value?.click();
}

async function onFilePicked(ev: Event) {
  const input = ev.target as HTMLInputElement;
  const f = input.files?.[0];
  input.value = "";
  if (!f || !selectedSession.value) return;
  loading.value = true;
  error.value = "";
  try {
    const buf = await f.arrayBuffer();
    const bytes = Array.from(new Uint8Array(buf));
    await invoke("sftp_write", {
      sessionId: selectedSession.value,
      path: joinPath(currentPath.value, f.name),
      data: bytes,
    });
    await refresh();
  } catch (e) {
    error.value = String(e);
  } finally {
    loading.value = false;
  }
}

function removeSelected() {
  if (!selected.value || !selectedSession.value) return;
  if (!window.confirm(`确认删除 ${selected.value}？`)) return;
  loading.value = true;
  error.value = "";
  invoke("sftp_remove", {
    sessionId: selectedSession.value,
    path: joinPath(currentPath.value, selected.value),
  })
    .then(() => refresh())
    .catch((e) => (error.value = String(e)))
    .finally(() => (loading.value = false));
}

function renameSelected() {
  if (!selected.value || !selectedSession.value) return;
  const nn = window.prompt("重命名为：", selected.value);
  if (!nn || nn === selected.value) return;
  loading.value = true;
  error.value = "";
  invoke("sftp_rename", {
    sessionId: selectedSession.value,
    oldPath: joinPath(currentPath.value, selected.value),
    newPath: joinPath(currentPath.value, nn),
  })
    .then(() => refresh())
    .catch((e) => (error.value = String(e)))
    .finally(() => (loading.value = false));
}

function formatSize(s?: number): string {
  if (s === undefined || s === null) return "";
  if (s < 1024) return `${s} B`;
  if (s < 1024 * 1024) return `${(s / 1024).toFixed(1)} KB`;
  return `${(s / 1024 / 1024).toFixed(1)} MB`;
}

function formatMtime(m?: number): string {
  if (m === undefined || m === null) return "";
  return new Date(m * 1000).toLocaleString();
}

function formatPerm(p?: number): string {
  if (p === undefined || p === null) return "";
  return (p & 0o7777).toString(8).padStart(4, "0");
}
</script>

<style scoped>
.sftp-panel {
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  height: 100%;
  box-sizing: border-box;
}
.sftp-toolbar {
  display: flex;
  gap: 4px;
}
.sftp-session {
  flex: 1;
  height: 26px;
  background: var(--bg-base);
  color: var(--fg);
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  font-size: calc(var(--ui-font-size) - 1px);
}
.sftp-toolbar button {
  height: 26px;
  min-width: 26px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  cursor: default;
}
.sftp-path {
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
  word-break: break-all;
}
.sftp-list {
  flex: 1;
  overflow: auto;
  border: 1px solid var(--border);
  border-radius: 4px;
  min-height: 80px;
}
.sftp-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 3px 6px;
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: default;
}
.sftp-row.sel {
  background: var(--accent-soft);
}
.sftp-row:hover {
  background: rgba(255, 255, 255, 0.04);
}
.sftp-icon {
  width: 16px;
  text-align: center;
}
.sftp-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sftp-size {
  width: 64px;
  text-align: right;
  color: var(--fg-muted);
}
.sftp-mtime {
  width: 120px;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.sftp-perm {
  width: 44px;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.sftp-empty {
  padding: 12px;
  color: var(--fg-dim);
  text-align: center;
  font-size: calc(var(--ui-font-size) - 1px);
}
.sftp-error {
  color: var(--danger);
  font-size: calc(var(--ui-font-size) - 2px);
  word-break: break-all;
}
.sftp-actions {
  display: flex;
  gap: 4px;
  flex-wrap: wrap;
}
.sftp-actions button {
  height: 26px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: default;
}
.sftp-hint {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 8px;
}
</style>
