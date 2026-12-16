<!-- 组件职责：主区「文件穿梭」标签页内容——左右两栏各自选择本机/SSH 端点，按规则对比目录差异，
     通过中间穿梭按钮或右键菜单复制/删除文件，并在底部展示同步进度。 -->
<script setup lang="ts">
/**
 * DirComparePanel —— 类 FreeCommander 的双栏文件穿梭与同步视图。
 *
 * - 左右端点下拉：本机 + 已打开 SSH 会话 + 已管理 SSH 主机（SSH 主机显式构造 ssh 对象，不透传 Host）。
 * - 路径栏支持手工输入、「上级」按钮与目录行双击进入；目录行右键菜单也可「进入」。
 * - 文件行按 Nerd Font 图标区分目录/类型，与文件管理面板同一套图标与配色。
 * - 穿梭按钮 / 右键菜单：把选中文件复制到另一侧或删除；底部进度区复用 ferry 进度语义。
 *
 * 性能：对比条目由 store 的 shallowRef 持有，组件只读不写深层字段；右键菜单 Teleport 到 body，
 * 全局 pointerdown 监听在 onUnmounted 对称移除。
 */
import { computed, onMounted, onUnmounted, ref } from "vue";
import { usePaneStore, type PaneNode } from "../stores/paneStore";
import { useSessionStore } from "../stores/sessionStore";
import { useConfigStore } from "../stores/configStore";
import {
  useDirCompareStore,
  type CompareEndpoint,
  type CompareEntry,
} from "../stores/dirCompareStore";
import type { FerryCandidate } from "../stores/ferryStore";
import { fileGlyph, fileGlyphColor } from "../theme/nerdIcons";
import { t } from "../lib/i18n";

const pane = usePaneStore();
const session = useSessionStore();
const cfg = useConfigStore();
const store = useDirCompareStore();

/** 候选：本机 + 已打开的 SSH 会话 + 已管理的 SSH 主机 */
const endpoints = computed<CompareEndpoint[]>(() => {
  const out: CompareEndpoint[] = [
    { key: "local", kind: "local", label: t("dirCompare.local") },
  ];
  const walk = (node: PaneNode | null) => {
    if (!node) return;
    if (node.kind === "leaf") {
      for (const tab of node.tabs) {
        if (tab.kind === "broadcast" || !tab.sessionId || !tab.ssh) continue;
        const candidate: FerryCandidate = {
          key: tab.sessionId,
          kind: "session",
          label: tab.title,
          hostId: tab.hostId ?? "",
          sessionId: tab.sessionId,
          connected: true,
          ssh: { ...tab.ssh },
          credentialId: tab.ssh.credentialId,
        };
        out.push({
          key: tab.sessionId,
          kind: "remote",
          label: tab.title,
          candidate,
        });
      }
    } else {
      walk(node.children[0]);
      walk(node.children[1]);
    }
  };
  walk(pane.root);
  for (const host of session.allHosts) {
    if (host.hostType !== "ssh" || !host.address) continue;
    const candidate: FerryCandidate = {
      key: `host:${host.id}`,
      kind: "host",
      label: host.name,
      hostId: host.id,
      connected: host.connected,
      ssh: {
        host: host.address.trim(),
        port: host.port || 22,
        user: (host.user || "").trim(),
        password: host.password || "",
        group: host.group ?? "",
        displayName: host.name,
        keyId: host.keyId,
        keyData: host.keyData,
        keyPassphrase: host.keyPassphrase,
        x11Forwarding: host.x11Forwarding,
        x11Display: host.x11Display,
        x11Cookie: host.x11Cookie,
      },
      credentialId: host.credentialId,
    };
    out.push({ key: candidate.key, kind: "remote", label: host.name, candidate });
  }
  return out;
});

/** key → 端点（下拉与 store action 共用同一份查找逻辑） */
const findEndpoint = (key: string): CompareEndpoint | undefined =>
  endpoints.value.find((e) => e.key === key);

/** 切换端点时预建连，让用户立即看到连接状态 */
const onEndpointChange = (side: "left" | "right", key: string) => {
  const endpoint = findEndpoint(key);
  if (endpoint) void store.prepareEndpoint(endpoint);
};

/** 执行一次对比（规则读全局配置，改规则后重新点击即生效） */
const runAnalyze = () => {
  void store.analyze(findEndpoint, cfg.config.compareRule);
};

/** 选中条目的相对路径集合；整体替换 Set 以触发响应式 */
const selected = ref<Set<string>>(new Set());
const isSelected = (rel: string) => selected.value.has(rel);
const toggleSelect = (rel: string) => {
  const next = new Set(selected.value);
  if (next.has(rel)) next.delete(rel);
  else next.add(rel);
  selected.value = next;
};
const selectAllOn = (side: "left" | "right") => {
  const next = new Set(selected.value);
  for (const entry of visibleOf(side)) next.add(entry.relPath);
  selected.value = next;
};
const clearSelection = () => {
  selected.value = new Set();
};

/** 每栏显示各自存在的文件，沿用同一份对比结果 */
const visibleOf = (side: "left" | "right"): CompareEntry[] =>
  store.entries.filter((e) => (side === "left" ? e.left : e.right));

/** 状态文案与样式类 */
const statusLabel = (status: CompareEntry["status"]): string =>
  t(`dirCompare.status.${status}`);

/** 人类可读的文件大小 */
const formatSize = (bytes: number): string => {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
};

/** 目录行进入该目录并重新对比：用 relPath 而不是 name，
 *  保证列表把子目录内容也扁平展开时，双击/右键嵌套目录仍能进入正确位置 */
const enterDir = (side: "left" | "right", entry: CompareEntry) => {
  if (!entry.isDir) return;
  const root = side === "left" ? store.leftPath : store.rightPath;
  const next = `${root.replace(/\/+$/, "")}/${entry.relPath}`;
  if (side === "left") store.leftPath = next;
  else store.rightPath = next;
  clearSelection();
  runAnalyze();
};

/** 返回上级目录并重新对比该侧 */
const goUp = (side: "left" | "right") => {
  const path = side === "left" ? store.leftPath : store.rightPath;
  const idx = path.lastIndexOf("/");
  const parent = idx <= 0 ? "/" : path.slice(0, idx);
  if (side === "left") store.leftPath = parent;
  else store.rightPath = parent;
  clearSelection();
  runAnalyze();
};

/** 把选中文件从 from 侧复制到 to 侧 */
const copyTo = (from: "left" | "right", to: "left" | "right") => {
  const source = findEndpoint(from === "left" ? store.leftKey : store.rightKey);
  const target = findEndpoint(to === "left" ? store.leftKey : store.rightKey);
  if (!source || !target) return;
  const paths = [...selected.value];
  closeContextMenu();
  void store.shuttle(source, from, target, paths);
};

/** 删除选中文件（先二次确认） */
const deleteOn = (side: "left" | "right") => {
  const endpoint = findEndpoint(side === "left" ? store.leftKey : store.rightKey);
  if (!endpoint) return;
  closeContextMenu();
  if (!window.confirm(t("dirCompare.confirmDelete", { count: selected.value.size }))) return;
  void store.remove(endpoint, side, [...selected.value]);
};

// ===== 右键菜单（全局挂载，避免被面板裁剪） =====
const ctx = ref<{
  x: number;
  y: number;
  rel: string;
  side: "left" | "right";
  isDir: boolean;
} | null>(null);
const menuEl = ref<HTMLElement | null>(null);

const openContextMenu = (e: MouseEvent, entry: CompareEntry, side: "left" | "right") => {
  e.preventDefault();
  if (!isSelected(entry.relPath)) toggleSelect(entry.relPath);
  ctx.value = { x: e.clientX, y: e.clientY, rel: entry.relPath, side, isDir: entry.isDir };
};
const closeContextMenu = () => {
  ctx.value = null;
};

/** 右键菜单「进入」：仅目录条目出现，行为与双击一致（切到该目录后重新对比） */
const enterFromMenu = () => {
  const menu = ctx.value;
  if (!menu) return;
  const entry = store.entries.find((e) => e.relPath === menu.rel);
  if (!entry || !entry.isDir) return;
  closeContextMenu();
  enterDir(menu.side, entry);
};
const onGlobalPointerDown = (e: PointerEvent) => {
  if (menuEl.value && e.target instanceof Node && menuEl.value.contains(e.target)) return;
  closeContextMenu();
};
const onGlobalKeyDown = (e: KeyboardEvent) => {
  if (e.key === "Escape") closeContextMenu();
};

onMounted(() => {
  window.addEventListener("pointerdown", onGlobalPointerDown, true);
  window.addEventListener("keydown", onGlobalKeyDown);
});
onUnmounted(() => {
  window.removeEventListener("pointerdown", onGlobalPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeyDown);
  void store.dispose();
});

/** 底部进度百分比：按字节计算，总量为 0 时显示不确定态 */
const progressPercent = (): number => {
  const p = store.progress;
  if (!p || p.total <= 0) return 0;
  return Math.min(100, Math.round((p.bytes / p.total) * 100));
};
</script>

<template>
  <div class="dir-compare">
    <div class="dc-toolbar">
      <span class="dc-label">{{ t("dirCompare.rule") }}</span>
      <select v-model="cfg.config.compareRule" class="dc-select">
        <option value="count">{{ t("dirCompare.ruleCount") }}</option>
        <option value="content">{{ t("dirCompare.ruleContent") }}</option>
      </select>
      <button
        type="button"
        class="dc-btn primary"
        :disabled="store.analyzing"
        @click="runAnalyze"
      >
        {{ store.analyzing ? t("dirCompare.analyzing") : t("dirCompare.compare") }}
      </button>
      <span v-if="store.hashedPairs" class="dc-hint">
        {{ t("dirCompare.hashed", { count: store.hashedPairs }) }}
      </span>
      <span class="dc-spacer" />
      <span v-if="store.stats.total" class="dc-hint">
        {{ t("dirCompare.summary", {
          total: store.stats.total,
          leftOnly: store.stats.leftOnly,
          rightOnly: store.stats.rightOnly,
          diff: store.stats.diff,
        }) }}
      </span>
    </div>

    <div class="dc-panes">
      <!-- 左栏 -->
      <section class="dc-pane">
        <header class="dc-pane-head">
          <select
            class="dc-select"
            :value="store.leftKey"
            @change="onEndpointChange('left', ($event.target as HTMLSelectElement).value)"
          >
            <option v-for="ep in endpoints" :key="ep.key" :value="ep.key">{{ ep.label }}</option>
          </select>
          <input
            v-model="store.leftPath"
            class="dc-input"
            type="text"
            :placeholder="t('dirCompare.pathPlaceholder')"
            spellcheck="false"
            @keyup.enter="runAnalyze"
          />
          <button type="button" class="dc-btn tiny" @click="goUp('left')">
            {{ t("dirCompare.up") }}
          </button>
          <button type="button" class="dc-btn tiny" @click="selectAllOn('left')">
            {{ t("dirCompare.selectAll") }}
          </button>
        </header>
        <div class="dc-list">
          <div
            v-for="entry in visibleOf('left')"
            :key="entry.relPath"
            class="dc-row"
            :class="[`status-${entry.status}`, { selected: isSelected(entry.relPath) }]"
            :title="entry.relPath"
            @click="toggleSelect(entry.relPath)"
            @dblclick="enterDir('left', entry)"
            @contextmenu="openContextMenu($event, entry, 'left')"
          >
            <input
              type="checkbox"
              class="dc-check"
              :checked="isSelected(entry.relPath)"
              @click.stop
              @change="toggleSelect(entry.relPath)"
            />
            <span
              class="dc-ico"
              :style="{ color: fileGlyphColor(entry.name, entry.isDir, entry.isSymlink) }"
            >{{ fileGlyph(entry.name, entry.isDir, entry.isSymlink) }}</span>
            <span class="dc-name">{{ entry.name }}</span>
            <span class="dc-size">{{ entry.isDir ? "" : formatSize(entry.size) }}</span>
            <span class="dc-badge">{{ statusLabel(entry.status) }}</span>
          </div>
          <div v-if="!visibleOf('left').length" class="dc-empty">
            {{ t("dirCompare.empty") }}
          </div>
        </div>
      </section>

      <!-- 中间穿梭按钮 -->
      <div class="dc-shuttle">
        <button
          type="button"
          class="dc-shuttle-btn"
          :disabled="store.transferring || !selected.size"
          :title="t('dirCompare.copyToLeft')"
          @click="copyTo('right', 'left')"
        >
          &laquo;
        </button>
        <button
          type="button"
          class="dc-shuttle-btn"
          :disabled="store.transferring || !selected.size"
          :title="t('dirCompare.copyToRight')"
          @click="copyTo('left', 'right')"
        >
          &raquo;
        </button>
        <button
          type="button"
          class="dc-shuttle-btn danger"
          :disabled="store.transferring || !selected.size"
          :title="t('dirCompare.deleteSelected')"
          @click="deleteOn('left')"
        >
          &times;
        </button>
        <button type="button" class="dc-shuttle-btn" :disabled="store.transferring" @click="clearSelection">
          {{ t("dirCompare.clear") }}
        </button>
      </div>

      <!-- 右栏 -->
      <section class="dc-pane">
        <header class="dc-pane-head">
          <select
            class="dc-select"
            :value="store.rightKey"
            @change="onEndpointChange('right', ($event.target as HTMLSelectElement).value)"
          >
            <option v-for="ep in endpoints" :key="ep.key" :value="ep.key">{{ ep.label }}</option>
          </select>
          <input
            v-model="store.rightPath"
            class="dc-input"
            type="text"
            :placeholder="t('dirCompare.pathPlaceholder')"
            spellcheck="false"
            @keyup.enter="runAnalyze"
          />
          <button type="button" class="dc-btn tiny" @click="goUp('right')">
            {{ t("dirCompare.up") }}
          </button>
          <button type="button" class="dc-btn tiny" @click="selectAllOn('right')">
            {{ t("dirCompare.selectAll") }}
          </button>
        </header>
        <div class="dc-list">
          <div
            v-for="entry in visibleOf('right')"
            :key="entry.relPath"
            class="dc-row"
            :class="[`status-${entry.status}`, { selected: isSelected(entry.relPath) }]"
            :title="entry.relPath"
            @click="toggleSelect(entry.relPath)"
            @dblclick="enterDir('right', entry)"
            @contextmenu="openContextMenu($event, entry, 'right')"
          >
            <input
              type="checkbox"
              class="dc-check"
              :checked="isSelected(entry.relPath)"
              @click.stop
              @change="toggleSelect(entry.relPath)"
            />
            <span
              class="dc-ico"
              :style="{ color: fileGlyphColor(entry.name, entry.isDir, entry.isSymlink) }"
            >{{ fileGlyph(entry.name, entry.isDir, entry.isSymlink) }}</span>
            <span class="dc-name">{{ entry.name }}</span>
            <span class="dc-size">{{ entry.isDir ? "" : formatSize(entry.size) }}</span>
            <span class="dc-badge">{{ statusLabel(entry.status) }}</span>
          </div>
          <div v-if="!visibleOf('right').length" class="dc-empty">
            {{ t("dirCompare.empty") }}
          </div>
        </div>
      </section>
    </div>

    <!-- 远端摆渡的同名文件冲突（ferryStore 只处理自己发起的任务，这里就地确认） -->
    <div v-if="store.pendingConflict" class="dc-conflict">
      <span class="dc-conflict-path">
        {{ t("dirCompare.conflict", { path: store.pendingConflict.path }) }}
      </span>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict('overwrite')">
        {{ t("dirCompare.overwrite") }}
      </button>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict('skip')">
        {{ t("dirCompare.skip") }}
      </button>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict('overwrite_all')">
        {{ t("dirCompare.overwriteAll") }}
      </button>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict('skip_all')">
        {{ t("dirCompare.skipAll") }}
      </button>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict('cancel')">
        {{ t("dirCompare.cancelDecision") }}
      </button>
    </div>

    <!-- 底部进度区 -->
    <footer class="dc-bottom">
      <template v-if="store.progress">
        <span class="dc-progress-path">{{ store.progress.path || t("dirCompare.done") }}</span>
        <span class="dc-progress-count">
          {{ t("dirCompare.filesDone", { count: store.progress.files }) }}
        </span>
        <div class="dc-bar">
          <span :style="{ width: `${progressPercent()}%` }" />
        </div>
        <span class="dc-progress-pct">{{ progressPercent() }}%</span>
      </template>
      <span v-else class="dc-hint">{{ t("dirCompare.hint") }}</span>
    </footer>
    <div v-if="store.notice" class="dc-notice">{{ store.notice }}</div>

    <!-- 右键菜单全局挂载 -->
    <Teleport to="body">
      <div
        v-if="ctx"
        ref="menuEl"
        class="dc-ctx-menu"
        :style="{ left: `${ctx.x}px`, top: `${ctx.y}px` }"
        @pointerdown.stop
        @contextmenu.prevent
      >
        <button
          v-if="ctx.isDir"
          type="button"
          class="dc-ctx-item"
          @click="enterFromMenu"
        >
          {{ t("dirCompare.enter") }}
        </button>
        <button
          type="button"
          class="dc-ctx-item"
          @click="copyTo(ctx.side === 'left' ? 'right' : 'left', ctx.side)"
        >
          {{ ctx.side === 'left' ? t("dirCompare.copyToRight") : t("dirCompare.copyToLeft") }}
        </button>
        <button type="button" class="dc-ctx-item danger" @click="deleteOn(ctx.side)">
          {{ t("dirCompare.deleteOnSide") }}
        </button>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.dir-compare {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  padding: 10px 12px;
  gap: 8px;
  font-size: var(--ui-font-size);
  color: var(--fg);
}
.dc-toolbar,
.dc-bottom {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}
.dc-label,
.dc-hint {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
.dc-spacer {
  flex: 1;
}
.dc-select,
.dc-input {
  background: var(--bg-elevated);
  color: var(--fg);
  border: 1px solid var(--border-strong);
  border-radius: 5px;
  padding: 4px 6px;
  font-size: calc(var(--ui-font-size) - 1px);
  outline: none;
}
.dc-input {
  flex: 1;
  min-width: 80px;
  font-family: var(--mono-font, monospace);
}
.dc-btn {
  background: var(--bg-elevated);
  color: var(--fg);
  border: 1px solid var(--border-strong);
  border-radius: 5px;
  padding: 5px 10px;
  cursor: pointer;
  font-size: calc(var(--ui-font-size) - 1px);
}
.dc-btn:hover:not(:disabled) {
  border-color: var(--accent);
}
.dc-btn.primary {
  background: var(--accent);
  color: var(--bg);
  border-color: var(--accent);
}
.dc-btn.tiny {
  padding: 4px 7px;
}
.dc-btn:disabled,
.dc-shuttle-btn:disabled {
  opacity: 0.45;
  cursor: default;
}

/* 左右两栏 + 中间穿梭：各栏独立 contain，避免一栏列表刷新引起全局重排 */
.dc-panes {
  display: flex;
  flex: 1;
  min-height: 0;
  gap: 8px;
  contain: layout;
}
.dc-pane {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  background: var(--bg-elevated);
  contain: paint;
}
.dc-pane-head {
  display: flex;
  gap: 5px;
  padding: 6px;
  border-bottom: 1px solid var(--border-strong);
  flex-shrink: 0;
}
.dc-list {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 2px 0;
}
.dc-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 3px 8px;
  cursor: default;
  user-select: none;
  border-left: 2px solid transparent;
}
.dc-row:hover {
  background: var(--border-strong);
}
.dc-row.selected {
  background: color-mix(in srgb, var(--accent) 18%, transparent);
}
.dc-row.status-leftOnly {
  border-left-color: #e0af68;
}
.dc-row.status-rightOnly {
  border-left-color: #7aa2f7;
}
.dc-row.status-diff {
  border-left-color: #f7768e;
}
.dc-row.status-same {
  border-left-color: transparent;
}
.dc-check {
  flex-shrink: 0;
}
/* 文件/目录图标：与文件管理面板同一套 Nerd Font 字形，颜色由行内 fileGlyphColor 决定 */
.dc-ico {
  width: 16px;
  flex-shrink: 0;
  text-align: center;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) + 1px);
  line-height: 1;
}
.dc-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.dc-size {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  flex-shrink: 0;
}
.dc-badge {
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--fg-dim);
  flex-shrink: 0;
}
.dc-empty {
  padding: 16px;
  text-align: center;
  color: var(--fg-dim);
}

.dc-shuttle {
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 10px;
  flex-shrink: 0;
}
.dc-shuttle-btn {
  width: 34px;
  height: 34px;
  border-radius: 6px;
  border: 1px solid var(--border-strong);
  background: var(--bg-elevated);
  color: var(--fg);
  font-size: 16px;
  cursor: pointer;
}
.dc-shuttle-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}
.dc-shuttle-btn.danger:hover:not(:disabled) {
  border-color: #f7768e;
  color: #f7768e;
}

.dc-conflict {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  padding: 6px;
  border: 1px solid #e0af68;
  border-radius: 6px;
}
.dc-conflict-path {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dc-bottom {
  border-top: 1px solid var(--border-strong);
  padding-top: 6px;
}
.dc-progress-path {
  max-width: 45%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.dc-progress-count,
.dc-progress-pct {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  flex-shrink: 0;
}
.dc-bar {
  flex: 1;
  height: 8px;
  border-radius: 4px;
  background: var(--border-strong);
  overflow: hidden;
}
.dc-bar span {
  display: block;
  height: 100%;
  background: var(--accent);
  transition: width 0.1s linear;
}
.dc-notice {
  flex-shrink: 0;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
</style>

<!-- 右键菜单 Teleport 到 body，需非 scoped 样式 -->
<style>
.dc-ctx-menu {
  position: fixed;
  z-index: 9999;
  min-width: 150px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 8px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
}
.dc-ctx-item {
  display: block;
  width: 100%;
  padding: 6px 10px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--fg);
  text-align: left;
  cursor: default;
  font-size: calc(var(--ui-font-size) - 1px);
}
.dc-ctx-item:hover {
  background: var(--border-strong);
}
.dc-ctx-item.danger:hover {
  color: #f7768e;
}
</style>
