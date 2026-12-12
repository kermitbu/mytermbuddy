<!-- 组件职责：数据摆渡的 SFTP 路径浏览弹窗——源单列浏览；目标多列同步浏览并分别选路径 -->
<script setup lang="ts">
/**
 * FerryBrowseDialog —— 摆渡路径浏览器（全局挂载，由 ferryStore.showBrowseDialog 控制）。
 *
 * - source 模式：单列浏览源路径（沿用原有逻辑）。
 * - target 模式：按本次选中的目标 key 分列，同时列出各目标目录，分别点选路径；
 *   每列可「应用到全部」，确定时一次性提交所有列的路径，取消/Esc/遮罩不改动任何路径。
 * 复用现有 `sftp_list` 命令列目录，不引入新后端接口；会话 id 取 ferryStore 中已就绪的端点。
 */
import { computed, onMounted, ref } from "vue";
import { useFerryStore, type FerrySftpEntry } from "../stores/ferryStore";
import { t } from "../lib/i18n";

const ferry = useFerryStore();
const isTargetMode = computed(() => ferry.browseMode === "target");

// ===== source 模式：单列（保持原有交互） =====
const path = ref<string>("/");
const loading = ref(false);
const selectedFile = ref("");
const listing = ref<FerrySftpEntry[]>([]);

const sourceInitialPath = computed(() => ferry.sourcePath.trim() || "/");

const load = async () => {
  const sessionId = ferry.prepared[ferry.browseKey];
  if (!sessionId) {
    ferry.showNotice(t("dialog.ferry.endpointNotReady"));
    return;
  }
  loading.value = true;
  const entries = await ferry.listDirectory(sessionId, path.value);
  sortDirsFirst(entries);
  listing.value = entries;
  loading.value = false;
};

const enter = (name: string) => {
  path.value = path.value.endsWith("/") ? `${path.value}${name}` : `${path.value}/${name}`;
  selectedFile.value = "";
  void load();
};

const goParent = () => {
  if (path.value === "/") return;
  const idx = path.value.lastIndexOf("/");
  path.value = idx <= 0 ? "/" : path.value.slice(0, idx);
  selectedFile.value = "";
  void load();
};

const choose = (entry: FerrySftpEntry) => {
  if (entry.is_dir) enter(entry.name);
  else selectedFile.value = entry.name;
};

const confirmSource = () => {
  const finalPath = selectedFile.value
    ? `${path.value.replace(/\/$/, "")}/${selectedFile.value}`
    : path.value;
  ferry.applyBrowsePath(finalPath);
};

// ===== target 模式：多列同步浏览 =====
interface BrowseColumn {
  key: string;
  label: string;
  sessionId: string;
  /** 打开弹窗时的初始路径：用于确定时判断是否真的改过，避免给未改动的列加上覆盖标记 */
  initialPath: string;
  path: string;
  loading: boolean;
  selectedFile: string;
  listing: FerrySftpEntry[];
  error: string;
}

const columns = ref<Record<string, BrowseColumn>>({});
const columnList = computed(() => Object.values(columns.value));

/** 列目录 + 目录优先排序（文件树习惯）。 */
function sortDirsFirst(entries: FerrySftpEntry[]) {
  entries.sort((a, b) => {
    if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
    return a.name.localeCompare(b.name);
  });
}

/** 列的最终路径：选中文件时拼上文件名，否则用当前目录。 */
const finalPathOf = (col: BrowseColumn): string =>
  col.selectedFile ? `${col.path.replace(/\/$/, "")}/${col.selectedFile}` : col.path;

const loadColumn = async (key: string) => {
  const col = columns.value[key];
  if (!col) return;
  if (!col.sessionId) {
    col.error = t("dialog.ferry.endpointNotReadyShort");
    return;
  }
  col.loading = true;
  col.error = "";
  // 单列失败只记在该列，不阻断其它目标的浏览。
  const result = await ferry.listDirectoryResult(col.sessionId, col.path);
  col.error = result.error;
  sortDirsFirst(result.entries);
  col.listing = result.entries;
  col.loading = false;
};

const initColumns = async () => {
  const next: Record<string, BrowseColumn> = {};
  for (const key of ferry.browseKeys) {
    const sessionId = ferry.prepared[key] ?? "";
    const initialPath = ferry.effectiveTargetPath(key) || "/";
    next[key] = {
      key,
      label: ferry.browseLabels[key] || key,
      sessionId,
      initialPath,
      path: initialPath,
      loading: false,
      selectedFile: "",
      listing: [],
      error: sessionId ? "" : t("dialog.ferry.endpointNotReadyShort"),
    };
  }
  columns.value = next;
  // 冷路径：一次性并行列出全部目标目录，各列独立 loading，不阻塞 UI。
  await Promise.all(ferry.browseKeys.map((key) => loadColumn(key)));
};

const enterColumn = (key: string, name: string) => {
  const col = columns.value[key];
  if (!col) return;
  col.path = col.path.endsWith("/") ? `${col.path}${name}` : `${col.path}/${name}`;
  col.selectedFile = "";
  void loadColumn(key);
};

const goParentColumn = (key: string) => {
  const col = columns.value[key];
  if (!col || col.path === "/") return;
  const idx = col.path.lastIndexOf("/");
  col.path = idx <= 0 ? "/" : col.path.slice(0, idx);
  col.selectedFile = "";
  void loadColumn(key);
};

const chooseColumn = (key: string, entry: FerrySftpEntry) => {
  const col = columns.value[key];
  if (!col) return;
  if (entry.is_dir) enterColumn(key, entry.name);
  else col.selectedFile = entry.name;
};

/** 把该列的路径应用到本次全部目标：同步各列输入框，但不重新列目录（避免二次 IPC）。 */
const applyAllFrom = (key: string) => {
  const col = columns.value[key];
  if (!col) return;
  const value = finalPathOf(col);
  ferry.applyTargetPathToAll(value);
  for (const other of columnList.value) {
    other.path = value;
    other.selectedFile = "";
  }
  ferry.showNotice(t("dialog.ferry.appliedToAll", { count: ferry.targetKeys.length }));
};

/** 确定：只提交真正改过的列；加载失败的列不产生覆盖，自动继承默认路径。 */
const confirmTargets = () => {
  const paths: Record<string, string> = {};
  for (const col of columnList.value) {
    if (col.error) continue;
    const value = finalPathOf(col);
    if (value !== col.initialPath) paths[col.key] = value;
  }
  ferry.applyBrowsePaths(paths);
};

const confirm = () => {
  if (isTargetMode.value) confirmTargets();
  else confirmSource();
};

const close = () => {
  ferry.showBrowseDialog = false;
};

onMounted(() => {
  if (isTargetMode.value) void initColumns();
  else {
    path.value = sourceInitialPath.value;
    void load();
  }
});
</script>

<template>
  <Teleport to="body">
    <div class="modal-mask" @click.self="close" v-esc-close="close">
      <div class="modal ferry-browse-dialog" :class="{ multi: isTargetMode && ferry.browseKeys.length > 1 }">
        <div class="modal-title">
          {{ isTargetMode
            ? (ferry.browseKeys.length > 1
                ? t("dialog.ferry.titleMulti", { count: ferry.browseKeys.length })
                : t("dialog.ferry.titleSingle", { name: ferry.browseLabels[ferry.browseKeys[0]] || "" }))
            : t("dialog.ferry.titleSource") }}
        </div>
        <div class="modal-body">
          <!-- source 模式：单列 -->
          <template v-if="!isTargetMode">
            <div class="fb-path-row">
              <button class="fb-btn" :title="t('dialog.ferry.up')" @click="goParent">↑</button>
              <input v-model="path" class="fb-path" spellcheck="false" @keydown.enter="load" />
              <button class="fb-btn" :title="t('dialog.ferry.refresh')" @click="load">{{ t("dialog.ferry.refresh") }}</button>
            </div>
            <div class="fb-list">
              <div v-if="loading" class="fb-empty">{{ t("dialog.ferry.loading") }}</div>
              <div
                v-for="entry in listing"
                :key="`${path}/${entry.name}`"
                class="fb-item"
                :class="{ chosen: selectedFile === entry.name }"
                @click="choose(entry)"
              >
                <span class="fb-icon">{{ entry.is_dir ? "📁" : "📄" }}</span>
                <span class="fb-name">{{ entry.name }}</span>
                <span v-if="entry.is_symlink" class="fb-link">{{ t("dialog.ferry.symlink") }}</span>
              </div>
              <div v-if="!loading && listing.length === 0" class="fb-empty">{{ t("dialog.ferry.emptyDir") }}</div>
            </div>
            <div class="fb-hint">{{ t("dialog.ferry.sourceHint") }}</div>
          </template>

          <!-- target 模式：每目标一列，同步浏览 -->
          <template v-else>
            <!-- 单目标时列撑满弹窗，与源路径弹窗保持同宽；多目标时保持 260px 分列 -->
            <div class="fb-columns" :class="{ single: ferry.browseKeys.length === 1 }">
              <div v-for="col in columnList" :key="col.key" class="fb-col">
                <div class="fb-col-head">
                  <span class="fb-col-title" :title="col.label">{{ col.label }}</span>
                  <button
                    v-if="ferry.browseKeys.length > 1"
                    class="fb-apply"
                    :title="t('dialog.ferry.applyAllTitle')"
                    @click="applyAllFrom(col.key)"
                  >
                    {{ t("dialog.ferry.applyAll") }}
                  </button>
                </div>
                <div class="fb-path-row">
                  <button class="fb-btn" :title="t('dialog.ferry.up')" @click="goParentColumn(col.key)">↑</button>
                  <input v-model="col.path" class="fb-path" spellcheck="false" @keydown.enter="loadColumn(col.key)" />
                  <button class="fb-btn" :title="t('dialog.ferry.refresh')" @click="loadColumn(col.key)">{{ t("dialog.ferry.refresh") }}</button>
                </div>
                <div v-if="col.error" class="fb-col-error">{{ col.error }}</div>
                <div class="fb-list">
                  <div v-if="col.loading" class="fb-empty">{{ t("dialog.ferry.loading") }}</div>
                  <div
                    v-for="entry in col.listing"
                    :key="`${col.key}/${col.path}/${entry.name}`"
                    class="fb-item"
                    :class="{ chosen: col.selectedFile === entry.name }"
                    @click="chooseColumn(col.key, entry)"
                  >
                    <span class="fb-icon">{{ entry.is_dir ? "📁" : "📄" }}</span>
                    <span class="fb-name">{{ entry.name }}</span>
                    <span v-if="entry.is_symlink" class="fb-link">{{ t("dialog.ferry.symlink") }}</span>
                  </div>
                  <div v-if="!col.loading && col.listing.length === 0 && !col.error" class="fb-empty">{{ t("dialog.ferry.emptyDir") }}</div>
                </div>
              </div>
            </div>
            <div class="fb-hint">{{ t("dialog.ferry.targetHint") }}</div>
          </template>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="close">{{ t("dialog.ferry.cancel") }}</button>
          <button class="btn ok" @click="confirm">{{ t("dialog.ferry.ok") }}</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>
<style scoped>
.ferry-browse-dialog {
  width: 480px;
  max-width: 92vw;
}
.ferry-browse-dialog.multi {
  width: min(92vw, 1200px);
}
.fb-path-row {
  display: flex;
  gap: 6px;
  margin-bottom: 8px;
}
.fb-path {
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
.fb-path:focus {
  border-color: var(--accent);
}
.fb-btn {
  min-width: 34px;
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-elevated);
  color: var(--fg);
  cursor: default;
  font-size: calc(var(--ui-font-size) - 1px);
}
.fb-btn:hover {
  border-color: var(--accent);
}
/* 目录列表固定高度：文件多少都保持弹窗尺寸稳定，超出后内部滚动 */
.fb-list {
  height: 320px;
  overflow-y: auto;
  border: 1px solid var(--border);
  border-radius: 4px;
}
.fb-item {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 26px;
  padding: 0 8px;
  cursor: default;
  font-size: calc(var(--ui-font-size) - 1px);
}
.fb-item:hover {
  background: var(--border);
}
.fb-item.chosen {
  background: var(--accent-soft);
}
.fb-icon {
  width: 16px;
  text-align: center;
}
.fb-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex: 1;
}
.fb-link {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 3px);
}
.fb-empty,
.fb-hint {
  color: var(--fg-dim);
  padding: 8px;
  font-size: calc(var(--ui-font-size) - 2px);
}
/* 多列同步浏览：每目标一列，横向滚动容纳最多 32 台 */
.fb-columns {
  display: flex;
  gap: 8px;
  overflow-x: auto;
  padding-bottom: 4px;
}
.fb-col {
  flex: 0 0 260px;
  min-width: 0;
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 8px;
  background: var(--bg-panel);
}
/* 单目标浏览：取消固定列宽，撑满弹窗，与源路径弹窗观感一致 */
.fb-columns.single .fb-col {
  flex: 1 1 100%;
}
.fb-col-head {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 8px;
}
.fb-col-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 600;
  color: var(--fg);
}
.fb-apply {
  flex-shrink: 0;
  height: 24px;
  padding: 0 6px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: transparent;
  color: var(--accent);
  cursor: default;
  font-size: calc(var(--ui-font-size) - 2px);
}
.fb-apply:hover {
  background: var(--accent-soft);
}
.fb-col-error {
  color: var(--error, var(--fg-muted));
  font-size: calc(var(--ui-font-size) - 2px);
  margin-bottom: 6px;
  line-height: 1.4;
}
.fb-col .fb-list {
  height: 300px;
}
</style>
