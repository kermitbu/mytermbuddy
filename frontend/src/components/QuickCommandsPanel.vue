<script setup lang="ts">
/**
 * QuickCommandsPanel —— 快速命令面板（单级分组 + 折叠 + 右键编辑/删除）
 *
 * 行样式与命令历史面板一致：命令主体 + 右侧快捷键 + 最右执行箭头；编辑/删除收敛到右键菜单。
 * 面板标题与「新建命令 / 新建分组 / 折叠所有」按钮由 SidePanel 标题栏承载，本面板通过全局事件响应。
 * 交互：分组头折叠 / 命令行右键编辑删除 / 分组行右键删除。
 * 数据：quickCommandStore 通过 SQLite（mytermbuddy.db）持久化，启动加载、变更防抖回写。
 * 发送：▶ / 全局快捷键均已接真实终端（write_session + CR 执行，见 quickCommandStore.sendCommand）。
 * 待做：快捷键与标题栏快捷键冲突收编（Phase 9）。
 */
import { computed, onMounted, onUnmounted, ref } from "vue";
import {
  useQuickCommandStore,
  normalizeShortcutEvent,
  type QuickCommand,
  type QuickCommandGroup,
} from "../stores/quickCommandStore";
import { usePanelStore } from "../stores/panelStore";
import { t } from "../lib/i18n";

const qc = useQuickCommandStore();
const panel = usePanelStore();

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

/** 与会话侧栏 GroupTree 对齐：分组标题、组内项、根级项的左缩进。
 *  组内命令 30px 相对分组标题 14px 有 16px 落差，视觉偏深；按 UI 字号（13px）
 *  的半个字符宽（≈7px）回收，命令名与分组标题的层级关系仍清晰。 */
const GROUP_INDENT = 14;
const GROUPED_COMMAND_INDENT = 23;
const ROOT_COMMAND_INDENT = 12;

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
    showTip(t("quickCmd.needTerminal"));
    return;
  }
  void qc.sendCommand(command.id).then((res) => {
    // 含占位符的命令已弹出参数填写表单，这一次没有发送，结果提示交给提交后的事件
    if (res.needInput) return;
    if (!res.ok && !res.target) {
      showTip(t("quickCmd.noTerminalSend"));
      return;
    }
    if (res.ok) {
      showTip(t("quickCmd.sent", { name: res.name, target: res.target ?? t("quickCmd.currentTerminal") }));
    } else {
      showTip(
        t("quickCmd.sendFailed", {
          target: res.target ?? t("quickCmd.currentTerminal"),
          error: res.error ?? t("quickCmd.unknownError"),
        }),
      );
    }
  });
};
// 全局快捷键触发的提示（触发逻辑在 store.bindShortcutTrigger，App.vue 绑定；携带真实结果与目标）
const onShortcutTriggered = (e: Event) => {
  const d = (e as CustomEvent<{ name: string; ok: boolean; target: string | null; error?: string }>).detail;
  if (d.ok) {
    showTip(
      t("quickCmd.shortcutSent", {
        name: d.name,
        target: d.target ?? t("quickCmd.currentTerminal"),
      }),
    );
  } else if (!d.target) {
    showTip(t("quickCmd.shortcutNoTerminal"));
  } else {
    showTip(
      t("quickCmd.shortcutFailed", {
        target: d.target,
        error: d.error ?? t("quickCmd.unknownError"),
      }),
    );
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

// --- 标题栏工具按钮：由 SidePanel 的面板标题栏转发到这里 ---
/** 折叠/展开所有分组（原列表级折叠已随内部标题行移除） */
const toggleAllGroups = () => {
  if (qc.areAllGroupsCollapsed) qc.expandAllGroups();
  else qc.collapseAllGroups();
};
const onPanelAction = (e: Event) => {
  const action = (e as CustomEvent<"new-command" | "new-group" | "toggle-all">).detail;
  if (action === "new-command") openCommandDialog();
  else if (action === "new-group") showGroupDialog.value = true;
  else if (action === "toggle-all") toggleAllGroups();
};
onMounted(() =>
  window.addEventListener("mytermbuddy:quick-command-action", onPanelAction as EventListener),
);
onUnmounted(() =>
  window.removeEventListener("mytermbuddy:quick-command-action", onPanelAction as EventListener),
);

// --- 右键菜单：命令编辑/删除、分组删除（与命令历史面板交互一致，Teleport 避免被列表裁剪） ---
type CtxTarget =
  | { kind: "command"; command: QuickCommand }
  | { kind: "group"; group: QuickCommandGroup };
const ctxMenu = ref<{ x: number; y: number; target: CtxTarget } | null>(null);
const ctxMenuEl = ref<HTMLElement | null>(null);

const openCtx = (target: CtxTarget, ev: MouseEvent) => {
  ev.preventDefault();
  ev.stopPropagation();
  // 定位到鼠标位置，不超出视口右下
  const maxX = window.innerWidth - 150;
  const maxY = window.innerHeight - 90;
  ctxMenu.value = {
    x: Math.min(ev.clientX, maxX),
    y: Math.min(ev.clientY + 2, maxY),
    target,
  };
};
const closeCtx = () => (ctxMenu.value = null);
/** 面板根元素：全局 pointerdown 据此判断点击是否发生在面板外 */
const panelRootEl = ref<HTMLElement | null>(null);
const onCtxGlobalPointerDown = (ev: PointerEvent) => {
  // 右键菜单：点菜单外（菜单自身 @pointerdown.stop 放行）关闭
  if (ctxMenu.value) {
    if (ctxMenuEl.value && ev.target instanceof Node && ctxMenuEl.value.contains(ev.target)) return;
    closeCtx();
  }
  // 选中态：点击面板外（其它面板 / 终端区 / 弹窗）取消，与主机列表点击别处取消选中一致；
  // 点面板内部（含命令行选中、折叠）不打扰
  const node = ev.target instanceof Node ? ev.target : null;
  if (node && panelRootEl.value?.contains(node)) return;
  qc.clearSelect();
};
const onCtxGlobalKeyDown = (ev: KeyboardEvent) => {
  if (ev.key === "Escape" && ctxMenu.value) {
    closeCtx();
    ev.preventDefault();
  }
};
const ctxEditCommand = () => {
  const target = ctxMenu.value?.target;
  if (target?.kind === "command") openCommandDialog(target.command);
  closeCtx();
};
const ctxDeleteCommand = () => {
  const target = ctxMenu.value?.target;
  if (target?.kind === "command") qc.removeCommand(target.command.id);
  closeCtx();
};
const ctxDeleteGroup = () => {
  const target = ctxMenu.value?.target;
  if (target?.kind === "group") qc.removeGroup(target.group.id);
  closeCtx();
};
onMounted(() => {
  window.addEventListener("pointerdown", onCtxGlobalPointerDown, true);
  window.addEventListener("keydown", onCtxGlobalKeyDown);
});
onUnmounted(() => {
  window.removeEventListener("pointerdown", onCtxGlobalPointerDown, true);
  window.removeEventListener("keydown", onCtxGlobalKeyDown);
});
</script>

<template>
  <div ref="panelRootEl" class="quick-panel">
    <section class="sp-section">
      <div class="sp-list">
        <template v-for="row in rows" :key="row.key">
          <!-- 分组行：点击折叠组内命令；右键菜单提供删除分组 -->
          <div
            v-if="row.kind === 'group'"
            class="qc-group-title"
            @click="qc.toggleGroup(row.group.id)"
            @contextmenu.prevent="openCtx({ kind: 'group', group: row.group }, $event)"
          >
            <span class="sp-caret" :class="{ 'is-collapsed': row.group.collapsed }">
              <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
            </span>
            <span class="qc-group-name">{{ row.group.name }}</span>
            <span class="qc-count">{{ t("quickCmd.count", { count: qc.commandsIn(row.group.id).length }) }}</span>
          </div>
          <!-- 命令行：与历史面板同款行布局 —— 主体 + 右侧快捷键 + 最右执行箭头 -->
          <div
            v-else
            class="ch-row qc-row"
            :class="{ 'is-selected': qc.selectedCommandId === row.command.id }"
            :style="{ paddingLeft: `${row.depth ? GROUPED_COMMAND_INDENT : ROOT_COMMAND_INDENT}px` }"
            @click="qc.select(row.command.id)"
            @contextmenu.prevent="openCtx({ kind: 'command', command: row.command }, $event)"
          >
            <div class="ch-body">
              <div class="qc-text">
                <code class="qc-name" :title="row.command.name">{{ row.command.name }}</code>
                <code class="qc-cmd" :title="row.command.command">{{ row.command.command }}</code>
              </div>
              <div class="ch-meta">
                <span
                  v-if="row.command.shortcut"
                  class="qc-key"
                  :title="t('quickCmd.shortcutTitle', { shortcut: row.command.shortcut })"
                >{{ row.command.shortcut }}</span>
              </div>
            </div>
            <div class="ch-actions">
              <button
                class="ch-act qc-send"
                :disabled="!panel.hasTerminalContent"
                :title="panel.hasTerminalContent ? t('quickCmd.sendTitle') : t('quickCmd.needTerminal')"
                @click.stop="onSend(row.command)"
              >
                <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 8h8M9.5 4.5L13 8l-3.5 3.5" /></svg>
              </button>
            </div>
          </div>
        </template>
        <div v-if="!rows.length" class="sp-empty">{{ t("quickCmd.empty") }}</div>
      </div>
      <div v-if="sendTip" class="qc-tip">{{ sendTip }}</div>
    </section>
  </div>

  <!-- 右键菜单（Teleport 到 body，避免被列表 overflow 裁剪） -->
  <Teleport to="body">
    <div
      v-if="ctxMenu"
      ref="ctxMenuEl"
      class="qc-ctx"
      :style="{ left: `${ctxMenu.x}px`, top: `${ctxMenu.y}px` }"
      @pointerdown.stop
    >
      <template v-if="ctxMenu?.target.kind === 'command'">
        <button class="ctx-item" @click="ctxEditCommand">{{ t("quickCmd.editCommand") }}</button>
        <div class="ctx-sep" />
        <button class="ctx-item ctx-danger" @click="ctxDeleteCommand">{{ t("quickCmd.deleteCommand") }}</button>
      </template>
      <template v-else>
        <button class="ctx-item ctx-danger" @click="ctxDeleteGroup">{{ t("quickCmd.deleteGroup") }}</button>
      </template>
    </div>
  </Teleport>

  <!-- 新建/编辑命令弹窗 -->
  <Teleport to="body">
    <div
      v-if="showCommandDialog"
      class="modal-mask"
      @click.self="showCommandDialog = false"
      v-esc-close="() => (showCommandDialog = false)"
    >
      <div class="modal">
        <div class="modal-title">{{ editingId ? t("quickCmd.editCommand") : t("quickCmd.newCommand") }}</div>
        <div class="modal-body">
          <p class="modal-desc">
            {{ t("quickCmd.dialogDesc") }}
          </p>
          <label class="modal-row">
            <span>{{ t("quickCmd.name") }}</span>
            <input v-model="cmdName" :placeholder="t('quickCmd.namePlaceholder')" @keyup.enter="confirmCommand" />
          </label>
          <label class="modal-row">
            <span>{{ t("quickCmd.command") }}</span>
            <input v-model="cmdCommand" :placeholder="t('quickCmd.commandPlaceholder')" @keyup.enter="confirmCommand" />
          </label>
          <!-- 占位符说明放在表单里：语法只能从这里被发现，写进提示比写进文档更有效 -->
          <p class="qc-arg-hint">{{ t("quickCmd.placeholderHint") }}</p>
          <label class="modal-row">
            <span>{{ t("quickCmd.shortcut") }}</span>
            <div class="shortcut-box">
              <input
                class="shortcut-input"
                data-esc-ignore
                :value="cmdShortcut ?? ''"
                :placeholder="t('quickCmd.shortcutPlaceholder')"
                readonly
                @keydown="onShortcutKeydown"
              />
              <button
                v-if="cmdShortcut"
                class="shortcut-clear"
                :title="t('quickCmd.clearShortcut')"
                @click="cmdShortcut = null"
              >×</button>
            </div>
          </label>
          <label class="modal-row">
            <span>{{ t("quickCmd.group") }}</span>
            <div class="group-combo">
              <input
                v-model="cmdGroupName"
                :placeholder="t('quickCmd.groupPlaceholder')"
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
          <button class="btn" @click="showCommandDialog = false">{{ t("quickCmd.cancel") }}</button>
          <button class="btn ok" @click="confirmCommand">{{ editingId ? t("quickCmd.save") : t("quickCmd.ok") }}</button>
        </div>
      </div>
    </div>
  </Teleport>

  <!-- 新建分组弹窗 -->
  <Teleport to="body">
    <div
      v-if="showGroupDialog"
      class="modal-mask"
      @click.self="showGroupDialog = false"
      v-esc-close="() => (showGroupDialog = false)"
    >
      <div class="modal">
        <div class="modal-title">{{ t("quickCmd.newGroup") }}</div>
        <div class="modal-body">
          <p class="modal-desc">{{ t("quickCmd.groupDialogDesc") }}</p>
          <label class="modal-row">
            <span>{{ t("quickCmd.name") }}</span>
            <input v-model="groupNameInput" :placeholder="t('quickCmd.groupNamePlaceholder')" @keyup.enter="confirmCreateGroup" />
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="showGroupDialog = false">{{ t("quickCmd.cancel") }}</button>
          <button class="btn ok" @click="confirmCreateGroup">{{ t("quickCmd.ok") }}</button>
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

/* 占位符说明：紧贴命令输入行下方，弱化色以不抢表单主体 */
.qc-arg-hint {
  margin: -2px 0 8px;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 3px);
  line-height: 1.5;
}

/* 命令行：与历史面板 .ch-row 同款（斑马纹 / 底分隔线 / 选中态），组内仅用缩进表达层级
   （不画竖向引导线：命令行本身有底分隔线与斑马纹，再叠加竖线视觉噪音） */
.quick-panel .ch-row.qc-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 0;
  margin: 0 6px;
  padding: 3px 4px;
  border-radius: 0;
  border-bottom: 1px solid var(--border);
  transition: background 0.1s ease;
}
.quick-panel .ch-row.qc-row:nth-child(even) { background: rgba(127, 127, 127, 0.04); }
.quick-panel .ch-row.qc-row:hover { background: var(--border); }
.quick-panel .ch-row.qc-row.is-selected {
  background: rgba(137, 180, 250, 0.18);
  box-shadow: inset 2px 0 0 var(--accent);
}
.quick-panel .ch-row.qc-row.is-selected:hover { background: rgba(137, 180, 250, 0.24); }

/* 命令主体：对齐历史面板 .ch-body，左侧名称 + 命令预览，右侧时间位显示快捷键 */
.qc-row .ch-body {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 4px 2px;
  text-align: left;
}
.qc-text {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 8px;
}
.qc-name {
  flex-shrink: 0;
  max-width: 45%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--fg);
  font-family: inherit;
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
.qc-row .ch-meta {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  font-size: calc(var(--ui-font-size) - 2px);
}
/* 快捷键徽标：占据历史面板 .ch-time 的位置 */
.qc-key {
  flex-shrink: 0;
  white-space: nowrap;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--accent);
  background: var(--bg-base);
  border: 1px solid var(--fg-subtle);
  border-radius: 3px;
  /* 内边距放宽（左右 6px）+ line-height:1 让文字在框内垂直居中，不再贴边显挤 */
  padding: 2px 6px;
  line-height: 1;
}

/* 右侧执行箭头：与历史面板 .ch-actions / .ch-act 同款，hover 整行才浮现 */
.qc-row .ch-actions {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  margin-left: 4px;
}
.qc-row .ch-act {
  width: 26px;
  height: 26px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: none;
  color: var(--fg-muted);
  cursor: pointer;
  /* 默认隐藏但保留 26px 占位，hover 整行才浮现（与历史面板箭头一致） */
  opacity: 0;
  transition: color 0.12s, transform 0.12s, opacity 0.12s;
}
.qc-row .ch-act svg {
  width: 16px;
  height: 16px;
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.qc-row .ch-act:disabled { cursor: default; }
.qc-row:hover .ch-act:not(:disabled) { opacity: 1; color: var(--accent); transform: scale(1.1); }
.qc-row .ch-act:hover:not(:disabled) { transform: scale(1.2); }

/* 右键菜单：与命令历史面板 .ch-ctx 同款 */
.qc-ctx {
  position: fixed;
  z-index: 1000;
  min-width: 140px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  font-size: calc(var(--ui-font-size) - 1px);
}
.qc-ctx .ctx-item {
  width: 100%;
  text-align: left;
  padding: 5px 10px;
  background: transparent;
  border: none;
  border-radius: 4px;
  color: var(--fg);
  cursor: default;
  white-space: nowrap;
}
.qc-ctx .ctx-item:hover { background: var(--border-strong); }
.qc-ctx .ctx-item.ctx-danger { color: var(--danger); }
.qc-ctx .ctx-item.ctx-danger:hover { background: var(--danger); color: #fff; }
.qc-ctx .ctx-sep { height: 1px; margin: 3px 4px; background: var(--border); }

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
