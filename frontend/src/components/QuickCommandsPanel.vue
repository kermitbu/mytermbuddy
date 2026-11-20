<script setup lang="ts">
/**
 * QuickCommandsPanel —— 快速命令面板（单级分组 + 折叠 + 新建/删除）
 *
 * 交互与会话面板一致：分区头折叠 / 折叠所有 / 弹窗新建（样式共享 side-panel-shared.css）。
 * 数据：quickCommandStore 内存态（Phase 1 布局）。
 * 发送：▶ / 全局快捷键均已接真实终端（write_session + CR 执行，见 quickCommandStore.sendCommand）。
 * 待做：数据随 config.yaml 持久化（原 Phase 4 后半）、快捷键与标题栏快捷键冲突收编（Phase 9）。
 */
import {
  computed,
  onMounted,
  onUnmounted,
  reactive,
  ref,
} from "vue";
import {
  useQuickCommandStore,
  normalizeShortcutEvent,
  type QuickCommand,
  type QuickCommandGroup,
} from "../stores/quickCommandStore";
import { usePanelStore } from "../stores/panelStore";

const qc = useQuickCommandStore();
const panel = usePanelStore();

/** 分区折叠（false=展开） */
const collapsed = reactive({ list: false });
const toggle = () => (collapsed.list = !collapsed.list);

/** 折叠所有 = 分区收起 + 全部分组折叠；再次点击全部展开 */
const allCollapsed = computed(() => collapsed.list && qc.areAllGroupsCollapsed);
const toggleAll = () => {
  const expand = allCollapsed.value;
  collapsed.list = !expand;
  if (expand) qc.expandAllGroups();
  else qc.collapseAllGroups();
};

// --- 列表展示行：分组行 + 组内命令行 + 根级命令行，扁平化后单循环渲染（避免模板重复） ---
interface GroupRow {
  kind: "group";
  key: string;
  group: QuickCommandGroup;
}
interface CommandRow {
  kind: "command";
  key: string;
  command: QuickCommand;
  /** 缩进层级：组内命令 1，未分组命令 0 */
  depth: number;
}
type Row = GroupRow | CommandRow;

/** 与会话侧栏 GroupTree 对齐：分组标题、组内项、根级项的左缩进与引导线位置 */
const GROUP_INDENT = 14;
const GROUPED_COMMAND_INDENT = 30;
const ROOT_COMMAND_INDENT = 12;
const CARET_CENTER = 8;
const GROUP_GUIDE_LEFT = GROUP_INDENT + CARET_CENTER;

const rows = computed<Row[]>(() => {
  const list: Row[] = [];
  for (const g of qc.groups) {
    list.push({ kind: "group", key: `g-${g.id}`, group: g });
    if (!g.collapsed) {
      for (const c of qc.commandsIn(g.id)) {
        list.push({ kind: "command", key: c.id, command: c, depth: 1 });
      }
    }
  }
  for (const c of qc.rootCommands) {
    list.push({ kind: "command", key: c.id, command: c, depth: 0 });
  }
  return list;
});

// --- 发送提示（已接真实终端：▶ / 快捷键均走 write_session + CR 执行） ---
const sendTip = ref("");
let tipTimer: number | undefined;
const showTip = (msg: string) => {
  sendTip.value = msg;
  window.clearTimeout(tipTimer);
  tipTimer = window.setTimeout(() => (sendTip.value = ""), 2500);
};
const onSend = (command: QuickCommand) => {
  // 主区没有终端内容时不允许把命令输入到终端（图标已禁用，这里兜底）
  if (!panel.hasTerminalContent) {
    showTip("请先打开终端会话并回到主区");
    return;
  }
  void qc.sendCommand(command.id).then((res) => {
    if (!res.ok && !res.target) {
      showTip("请先打开一个终端，再发送快速命令");
      return;
    }
    if (res.ok) {
      showTip(`已发送「${res.name}」到 ${res.target ?? "当前终端"}`);
    } else {
      showTip(`发送失败（${res.target ?? "当前终端"}）：${res.error ?? "未知错误"}`);
    }
  });
};
// 全局快捷键触发的提示（触发逻辑在 store.bindShortcutTrigger，App.vue 绑定；携带真实结果与目标）
const onShortcutTriggered = (e: Event) => {
  const d = (e as CustomEvent<{ name: string; ok: boolean; target: string | null; error?: string }>).detail;
  if (d.ok) {
    showTip(`快捷键已触发「${d.name}」（已发送到 ${d.target ?? "当前终端"}）`);
  } else if (!d.target) {
    showTip("请先打开一个终端，再触发快捷键");
  } else {
    showTip(`快捷键发送失败（${d.target}）：${d.error ?? "未知错误"}`);
  }
};
onMounted(() =>
  window.addEventListener("quick-command-triggered", onShortcutTriggered as EventListener),
);
onUnmounted(() => {
  window.clearTimeout(tipTimer);
  window.removeEventListener("quick-command-triggered", onShortcutTriggered as EventListener);
});

// --- 新建/编辑命令弹窗：分组可填可选；快捷键通过按键录制（Esc 清除） ---
const showCommandDialog = ref(false);
const groupOpen = ref(false);
/** null = 新建，否则为编辑中的命令 id */
const editingId = ref<string | null>(null);
const cmdName = ref("");
const cmdCommand = ref("");
const cmdGroupName = ref("");
const cmdShortcut = ref<string | null>(null);
const openCommandDialog = (command?: QuickCommand) => {
  editingId.value = command?.id ?? null;
  cmdName.value = command?.name ?? "";
  cmdCommand.value = command?.command ?? "";
  cmdGroupName.value = command
    ? qc.groups.find((g) => g.id === command.groupId)?.name ?? ""
    : "";
  cmdShortcut.value = command?.shortcut ?? null;
  showCommandDialog.value = true;
};
const confirmCommand = () => {
  const input = {
    name: cmdName.value,
    command: cmdCommand.value,
    groupName: cmdGroupName.value,
    shortcut: cmdShortcut.value,
  };
  if (editingId.value) qc.updateCommand(editingId.value, input);
  else qc.createCommand(input);
  showCommandDialog.value = false;
};
/** 快捷键录制：捕获按键归一化后存入表单；Esc 清除已录制组合 */
const onShortcutKeydown = (e: KeyboardEvent) => {
  e.preventDefault();
  e.stopPropagation();
  if (e.key === "Escape") {
    cmdShortcut.value = null;
    return;
  }
  const combo = normalizeShortcutEvent(e);
  if (combo) cmdShortcut.value = combo;
};

// --- 新建分组弹窗 ---
const showGroupDialog = ref(false);
const groupNameInput = ref("");
const confirmCreateGroup = () => {
  if (!groupNameInput.value.trim()) return;
  qc.createGroup(groupNameInput.value);
  showGroupDialog.value = false;
};
</script>

<template>
  <div class="quick-panel">
    <section class="sp-section">
      <div class="sp-head" @click="toggle">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.list }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">快速命令</span>
        <div class="sp-tools">
          <button class="sp-tool" title="新建命令" @click.stop="openCommandDialog()">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
          </button>
          <button class="sp-tool" title="新建分组" @click.stop="showGroupDialog = true">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M1.5 3.5h4L7 5h7v7.5H1.5z" /><path d="M8 7v4M6 9h4" /></svg>
          </button>
          <button
            class="sp-tool"
            :title="allCollapsed ? '展开所有' : '折叠所有'"
            @click.stop="toggleAll"
          >
            <svg v-if="allCollapsed" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 4l5 5 5-5" /><path d="M3 8l5 5 5-5" /></svg>
            <svg v-else viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8l5-5 5 5" /><path d="M3 12l5-5 5 5" /></svg>
          </button>
        </div>
      </div>
      <div v-show="!collapsed.list" class="sp-list">
        <template v-for="row in rows" :key="row.key">
          <!-- 分组行：点击折叠组内命令；hover 显示删除 -->
          <div
            v-if="row.kind === 'group'"
            class="qc-group-title"
            @click="qc.toggleGroup(row.group.id)"
          >
            <span class="sp-caret" :class="{ 'is-collapsed': row.group.collapsed }">
              <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
            </span>
            <span class="qc-group-name">{{ row.group.name }}</span>
            <span class="qc-count">{{ qc.commandsIn(row.group.id).length }}</span>
            <button
              class="qc-del"
              title="删除分组（组内命令移到未分组）"
              @click.stop="qc.removeGroup(row.group.id)"
            >×</button>
          </div>
          <!-- 命令行：depth 控制缩进；名称 + 命令预览；hover 显示发送/删除 -->
          <div
            v-else
            class="sp-item qc-item"
            :class="{
              sel: qc.selectedCommandId === row.command.id,
              'in-group': row.depth === 1,
            }"
            :style="{
              paddingLeft: `${row.depth ? GROUPED_COMMAND_INDENT : ROOT_COMMAND_INDENT}px`,
              '--qc-guide-left': `${GROUP_GUIDE_LEFT}px`,
            }"
            :title="row.command.command"
            @click="qc.select(row.command.id)"
          >
            <span v-if="row.command.shortcut" class="qc-key">{{ row.command.shortcut }}</span>
            <span class="qc-name">{{ row.command.name }}</span>
            <span class="qc-cmd">{{ row.command.command }}</span>
            <span class="qc-actions" @click.stop>
              <button
                class="sp-tool"
                :disabled="!panel.hasTerminalContent"
                :title="panel.hasTerminalContent ? '发送到当前终端' : '请先打开终端会话并回到主区'"
                @click.stop="onSend(row.command)"
              >
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.5 3.5l8 4.5-8 4.5z" /></svg>
              </button>
              <button
                class="sp-tool"
                title="编辑命令"
                @click.stop="openCommandDialog(row.command)"
              >
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M11.5 2.5l2 2L6 12l-2.7.7.7-2.7z" /></svg>
              </button>
              <button
                class="sp-tool"
                title="删除命令"
                @click.stop="qc.removeCommand(row.command.id)"
              >
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
              </button>
            </span>
          </div>
        </template>
        <div v-if="!rows.length" class="sp-empty">暂无快速命令，点击 ＋ 新建</div>
      </div>
      <div v-if="sendTip" class="qc-tip">{{ sendTip }}</div>
    </section>
  </div>

  <!-- 新建/编辑命令弹窗 -->
  <Teleport to="body">
    <div v-if="showCommandDialog" class="modal-mask" @click.self="showCommandDialog = false">
      <div class="modal">
        <div class="modal-title">{{ editingId ? "编辑命令" : "新建命令" }}</div>
        <div class="modal-body">
          <p class="modal-desc">
            保存常用命令，点击 ▶ 发送到当前活动终端。名称可空，缺省取命令首词；快捷键录制时避免浏览器/系统保留组合（如 Ctrl+W/T/N）。
          </p>
          <label class="modal-row">
            <span>名称</span>
            <input v-model="cmdName" placeholder="如 清理日志（可空）" @keyup.enter="confirmCommand" />
          </label>
          <label class="modal-row">
            <span>命令</span>
            <input v-model="cmdCommand" placeholder="如 sudo journalctl --vacuum-time=7d" @keyup.enter="confirmCommand" />
          </label>
          <label class="modal-row">
            <span>快捷键</span>
            <div class="shortcut-box">
              <input
                class="shortcut-input"
                :value="cmdShortcut ?? ''"
                placeholder="点击后按下组合键（Esc 清除）"
                readonly
                @keydown="onShortcutKeydown"
              />
              <button
                v-if="cmdShortcut"
                class="shortcut-clear"
                title="清除快捷键"
                @click="cmdShortcut = null"
              >×</button>
            </div>
          </label>
          <label class="modal-row">
            <span>分组</span>
            <div class="group-combo">
              <input
                v-model="cmdGroupName"
                placeholder="选择已有分组或输入新分组（可空）"
                @focus="groupOpen = true"
                @blur="groupOpen = false"
                @keyup.enter="confirmCommand"
              />
              <div v-show="groupOpen" class="group-pop">
                <div
                  v-for="g in qc.groups"
                  :key="g.id"
                  @mousedown.prevent="cmdGroupName = g.name; groupOpen = false"
                >
                  {{ g.name }}
                </div>
              </div>
            </div>
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="showCommandDialog = false">取消</button>
          <button class="btn ok" @click="confirmCommand">{{ editingId ? "保存" : "确定" }}</button>
        </div>
      </div>
    </div>
  </Teleport>

  <!-- 新建分组弹窗 -->
  <Teleport to="body">
    <div v-if="showGroupDialog" class="modal-mask" @click.self="showGroupDialog = false">
      <div class="modal">
        <div class="modal-title">新建分组</div>
        <div class="modal-body">
          <p class="modal-desc">新建一个快速命令分组（如按用途划分：系统状态、网络、日志排查）。</p>
          <label class="modal-row">
            <span>名称</span>
            <input v-model="groupNameInput" placeholder="如 日志排查" @keyup.enter="confirmCreateGroup" />
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="showGroupDialog = false">取消</button>
          <button class="btn ok" @click="confirmCreateGroup">确定</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>

<style scoped>
.quick-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow-y: auto;
}
/* 列表上下留白与历史面板 .ch-list 对齐 */
.quick-panel .sp-list {
  padding: 0 0 8px;
}

/* 分组行：与历史面板日期分隔条同款 sticky 通栏头，hover 才显示删除按钮 */
.qc-group-title {
  position: sticky;
  top: 0;
  z-index: 1;
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 8px 12px 4px 14px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
  background: var(--bg-panel);
  border-bottom: 1px solid var(--border);
  cursor: pointer;
  user-select: none;
}
.qc-group-title:hover,
.qc-group-title:hover .sp-caret {
  color: var(--fg);
}

.qc-group-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.qc-count {
  margin-left: auto;
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--fg-muted);
}

.qc-del {
  display: inline-flex;
  margin-left: 6px;
  width: 18px;
  height: 18px;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: var(--fg-dim);
  border-radius: 4px;
  cursor: default;
  font-size: var(--ui-font-size);
  line-height: 1;
  /* 始终占位：hover/聚焦只切透明度，避免分组名和计数左右跳动 */
  opacity: 0;
  pointer-events: none;
  transition: opacity 0.12s ease;
}
.qc-group-title:hover .qc-del,
.qc-group-title:focus-within .qc-del {
  opacity: 1;
  pointer-events: auto;
}
.qc-del:hover {
  background: var(--border-strong);
  color: var(--danger);
}

/* 命令行：斑马纹 / 底分隔线 / 选中态沿用历史面板，缩进与引导线对齐会话侧栏 */
.quick-panel .sp-item.qc-item {
  position: relative;
  margin: 0;
  padding: 3px 4px;
  border-radius: 0;
  border-bottom: 1px solid var(--border);
  transition: background 0.1s ease;
}
/* 组内命令左侧引导线，对齐分组折叠箭头中心（与会话侧栏 GroupTree 一致） */
.quick-panel .sp-item.qc-item.in-group::before {
  content: "";
  position: absolute;
  left: var(--qc-guide-left, 22px);
  top: 0;
  bottom: 0;
  width: 1px;
  background: var(--border-strong);
  pointer-events: none;
}
.quick-panel .sp-item.qc-item:nth-child(even) {
  background: rgba(127, 127, 127, 0.04);
}
.quick-panel .sp-item.qc-item:hover {
  background: var(--border);
}
.quick-panel .sp-item.qc-item.sel {
  background: rgba(137, 180, 250, 0.18);
  box-shadow: inset 2px 0 0 var(--accent);
}
.quick-panel .sp-item.qc-item.sel:hover {
  background: rgba(137, 180, 250, 0.24);
}

/* 命令行：名称固定宽 + 命令预览截断；hover 才显示操作按钮 */
.qc-name {
  flex-shrink: 0;
  max-width: 45%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
}

.qc-cmd {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
}

.qc-actions {
  display: inline-flex;
  flex-shrink: 0;
  align-items: center;
  gap: 0;
  margin-left: 4px;
  /* 始终占位：hover/聚焦只切透明度，避免名称/命令预览被挤出导致宽度跳动 */
  opacity: 0;
  pointer-events: none;
  transition: opacity 0.12s ease;
}
.qc-item:hover .qc-actions,
.qc-item:focus-within .qc-actions {
  opacity: 1;
  pointer-events: auto;
}
/* 行内操作按钮与历史面板 .ch-act 对齐：26px 容器 + 16px、2px 描边 SVG */
.quick-panel .qc-actions .sp-tool {
  width: 26px;
  height: 26px;
  color: var(--fg-muted);
}
.quick-panel .qc-actions .sp-tool svg {
  width: 16px;
  height: 16px;
  stroke-width: 2;
}

/* 快捷键徽标（行内展示在名称前） */
.qc-key {
  flex-shrink: 0;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--accent);
  background: var(--bg-base);
  border: 1px solid var(--fg-subtle);
  border-radius: 3px;
  padding: 0 4px;
  line-height: 14px;
}

/* 快捷键录制输入：点击聚焦后按下组合键即录制 */
.shortcut-box {
  flex: 1;
  min-width: 0;
  display: flex;
  gap: 6px;
}

.shortcut-input {
  flex: 1;
  min-width: 0;
  background: var(--bg-base);
  border: 1px solid var(--border-strong);
  color: var(--accent);
  border-radius: 4px;
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 5px 8px;
  outline: none;
  font-family: var(--nerd-font);
  cursor: default;
}

.shortcut-input:focus {
  border-color: var(--accent);
}

.shortcut-clear {
  width: 26px;
  flex-shrink: 0;
  border: 1px solid var(--border-strong);
  background: var(--border);
  color: var(--fg);
  border-radius: 4px;
  cursor: default;
  font-size: calc(var(--ui-font-size) - 1px);
}

.shortcut-clear:hover {
  background: var(--border-strong);
}

.qc-tip {
  padding: 0 12px 8px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--success);
}

/* 空状态与历史面板一致 */
.quick-panel .sp-empty {
  padding: 20px 12px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
  text-align: center;
  font-style: normal;
}
</style>
