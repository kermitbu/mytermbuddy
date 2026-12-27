/**
 * quickCommandStore —— 快速命令面板数据（SQLite 持久化）
 *
 * - 分组/命令存 mytermbuddy.db，由 quick_command_list / quick_command_save 读写；
 * - 不做任何预置：首次启动只把空快照落库置位，之后以库中数据为准（包括用户主动清空）；
 * - 旧版本曾写入一批 id 以 qc-seed- / qg-seed- 开头的预置命令与分组，读取时清理掉；
 * - 选中态与发送提示为纯 UI 状态，不持久化。
 */
import { computed, nextTick, ref, watch } from "vue";
import { defineStore } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore } from "./paneStore";

/** 快速命令条目：name 用于侧栏显示，command 为实际发送内容 */
export interface QuickCommand {
  id: string;
  name: string;
  command: string;
  /** 所属分组 id，null = 未分组 */
  groupId: string | null;
  /** 触发快捷键（归一化如 Ctrl+Alt+1），null = 未设置 */
  shortcut: string | null;
}

/** 快捷键归一化：修饰键顺序固定 Ctrl+Alt+Shift+Meta，主键单字符转大写（录制与全局匹配共用同一规则） */
export const normalizeShortcutEvent = (e: KeyboardEvent): string => {
  const key = e.key;
  // 纯修饰键按下不算组合
  if (key === "Control" || key === "Alt" || key === "Shift" || key === "Meta") return "";
  const parts: string[] = [];
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  if (e.metaKey) parts.push("Meta");
  parts.push(key.length === 1 ? key.toUpperCase() : key);
  return parts.join("+");
};

/** 快速命令分组（单级，折叠状态保存在内存） */
export interface QuickCommandGroup {
  id: string;
  name: string;
  /** true = 收起组内命令 */
  collapsed: boolean;
}

/** 自增 id：仅保证单次会话内唯一，落库后作为稳定主键使用 */
let idSeq = 0;
const nextId = (prefix: string) => `${prefix}-${Date.now().toString(36)}-${++idSeq}`;

/** 占位符语法：{{参数}} 与 {{参数:默认值}}；名字不允许含花括号与冒号，默认值可含除花括号外的任意字符 */
const PLACEHOLDER_RE = /\{\{\s*([^{}:]+?)\s*(?::([^{}]*))?\s*\}\}/g;

/** 一个待填写的参数：同名占位符共用一项（一次输入替换所有同名位置） */
export interface PlaceholderField {
  name: string;
  default: string;
}

/**
 * 解析命令里的占位符，按首次出现顺序返回去重后的参数列表。
 * 没有占位符返回空数组（调用方据此原样发送）。
 */
export const parsePlaceholders = (command: string): PlaceholderField[] => {
  const fields = new Map<string, string>();
  for (const m of command.matchAll(PLACEHOLDER_RE)) {
    const name = m[1].trim();
    if (!name || fields.has(name)) continue;
    fields.set(name, (m[2] ?? "").trim());
  }
  return [...fields].map(([name, def]) => ({ name, default: def }));
};

/** 用填写值替换所有占位符：未提供值的参数回落到默认值（无默认值则为空串） */
export const fillPlaceholders = (command: string, values: Record<string, string>): string =>
  command.replace(PLACEHOLDER_RE, (_all, rawName: string, def?: string) => {
    const name = rawName.trim();
    return values[name] ?? (def ?? "").trim();
  });

/** 旧版本预置数据的 id 前缀：现在不再预置任何命令，读取时清掉遗留项 */
const LEGACY_SEED_PREFIXES = ["qc-seed-", "qg-seed-"];
const isLegacySeed = (id: string) => LEGACY_SEED_PREFIXES.some((p) => id.startsWith(p));

/** 与后端 quick_commands.rs 的快照结构一致 */
interface QuickCommandSnapshot {
  initialized: boolean;
  groups: QuickCommandGroup[];
  commands: QuickCommand[];
}

export const useQuickCommandStore = defineStore("quickCommand", () => {
  // --- 数据：先空，ensureLoaded 从 SQLite 读入或写入种子 ---
  const groups = ref<QuickCommandGroup[]>([]);
  const commands = ref<QuickCommand[]>([]);

  /** 当前选中（高亮）的命令 */
  const selectedCommandId = ref<string | null>(null);
  /** 最近一次成功发送的快速命令（用于面板轻提示） */
  const lastSent = ref<{ name: string } | null>(null);
  /**
   * 等待用户填写参数的请求（命令里含 {{参数}}）：非空时由全局对话框渲染表单。
   * 纯 UI 状态，不入库；取消即清空、不发送。
   */
  const pendingPrompt = ref<{
    commandId: string;
    name: string;
    fields: PlaceholderField[];
  } | null>(null);

  // --- SQLite 持久化 ---
  let hydrating = false;
  let loadPromise: Promise<void> | null = null;
  let saveTimer: ReturnType<typeof setTimeout> | null = null;

  /** 全量回写；force 供首次种子落库使用（此时 hydrating 仍为 true） */
  const persist = async (force = false) => {
    if (hydrating && !force) return;
    const snapshot: QuickCommandSnapshot = {
      initialized: true,
      groups: groups.value,
      commands: commands.value,
    };
    try {
      await invoke("quick_command_save", { snapshot });
    } catch (e) {
      console.warn("快速命令保存失败：", e);
    }
  };

  /** 防抖：连续新建/编辑/折叠只落库一次 */
  const schedulePersist = () => {
    if (hydrating) return;
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => { void persist(); }, 200);
  };

  /** 启动时读取；首次启动（initialized=false）只写空快照置位，不再预置任何命令 */
  const ensureLoaded = (): Promise<void> => {
    if (loadPromise) return loadPromise;
    loadPromise = (async () => {
      hydrating = true;
      try {
        const snapshot = await invoke<QuickCommandSnapshot>("quick_command_list");
        if (!snapshot.initialized) {
          groups.value = [];
          commands.value = [];
          await persist(true);
        } else {
          // 清理旧版本预置项；原本挂在预置分组下的用户命令改为未分组，避免因分组消失被隐藏
          const seedGroupIds = new Set(
            snapshot.groups.filter((g) => isLegacySeed(g.id)).map((g) => g.id),
          );
          let cleaned = seedGroupIds.size > 0;
          const keptGroups = snapshot.groups.filter((g) => !seedGroupIds.has(g.id));
          const keptCommands: QuickCommand[] = [];
          for (const c of snapshot.commands) {
            if (isLegacySeed(c.id)) {
              cleaned = true;
              continue;
            }
            if (c.groupId && seedGroupIds.has(c.groupId)) {
              cleaned = true;
              keptCommands.push({ ...c, groupId: null });
            } else {
              keptCommands.push(c);
            }
          }
          groups.value = keptGroups;
          commands.value = keptCommands;
          if (cleaned) await persist(true);
        }
      } catch (e) {
        console.warn("快速命令加载失败，本次以空列表继续：", e);
      } finally {
        // 等 watcher 排空后再解除 hydrating，避免加载本身触发一次无谓回写
        await nextTick();
        hydrating = false;
      }
    })();
    return loadPromise;
  };

  // 分组/命令任一字段变更（含折叠状态）都回写；选中态不入库
  watch([groups, commands], schedulePersist, { deep: true });
  void ensureLoaded();

  // --- 查询 ---
  /** 未分组（根级）命令 */
  const rootCommands = computed(() => commands.value.filter((c) => c.groupId === null));
  /** 某分组下的命令（在模板/计算属性中调用，响应式依赖自动跟踪） */
  const commandsIn = (groupId: string) => commands.value.filter((c) => c.groupId === groupId);
  const areAllGroupsCollapsed = computed(
    () => groups.value.length > 0 && groups.value.every((g) => g.collapsed),
  );

  // --- 操作 ---
  /** 新建分组（同名忽略） */
  const createGroup = (name: string) => {
    const trimmed = name.trim();
    if (!trimmed || groups.value.some((g) => g.name === trimmed)) return;
    groups.value.push({ id: nextId("qg"), name: trimmed, collapsed: false });
  };

  /** 解析分组输入：已有名归入，新名自动建组，空则未分组；返回分组 id（新建/编辑共用） */
  const ensureGroup = (groupName: string): string | null => {
    const name = groupName.trim();
    if (!name) return null;
    const existing = groups.value.find((g) => g.name === name);
    if (existing) return existing.id;
    const group: QuickCommandGroup = { id: nextId("qg"), name, collapsed: false };
    groups.value.push(group);
    return group.id;
  };

  /** 命令表单输入（新建与编辑共用结构） */
  interface CommandInput {
    name: string;
    command: string;
    groupName: string;
    shortcut: string | null;
  }

  /** 新建命令：分组可填可选；名称缺省取命令首词 */
  const createCommand = (input: CommandInput) => {
    const command = input.command.trim();
    if (!command) return;
    commands.value.push({
      id: nextId("qc"),
      name: input.name.trim() || command.split(/\s+/)[0],
      command,
      groupId: ensureGroup(input.groupName),
      shortcut: input.shortcut?.trim() || null,
    });
  };

  /** 编辑命令：字段整体更新（规则同新建；快捷键传 null 清除） */
  const updateCommand = (id: string, input: CommandInput) => {
    const command = commands.value.find((c) => c.id === id);
    const text = input.command.trim();
    if (!command || !text) return;
    command.name = input.name.trim() || text.split(/\s+/)[0];
    command.command = text;
    command.groupId = ensureGroup(input.groupName);
    command.shortcut = input.shortcut?.trim() || null;
  };

  /** 删除命令（不影响分组） */
  const removeCommand = (id: string) => {
    commands.value = commands.value.filter((c) => c.id !== id);
    if (selectedCommandId.value === id) selectedCommandId.value = null;
  };

  /** 删除分组：组内命令上移到未分组（不丢数据） */
  const removeGroup = (id: string) => {
    commands.value = commands.value.map((c) =>
      c.groupId === id ? { ...c, groupId: null } : c,
    );
    groups.value = groups.value.filter((g) => g.id !== id);
  };

  /** 折叠/展开单个分组 */
  const toggleGroup = (id: string) => {
    const group = groups.value.find((g) => g.id === id);
    if (group) group.collapsed = !group.collapsed;
  };

  const collapseAllGroups = () => groups.value.forEach((g) => (g.collapsed = true));
  const expandAllGroups = () => groups.value.forEach((g) => (g.collapsed = false));

  /** 选中命令（高亮） */
  const select = (id: string) => (selectedCommandId.value = id);
  /** 取消选中：点击面板外其它区域时调用，与主机列表「点击别处取消选中」的交互一致 */
  const clearSelect = () => (selectedCommandId.value = null);

  /**
   * 发送命令到当前活动终端：写入活动 pane 选中 tab 的 PTY。
   * 命令后补 CR（\r）使其执行——与后端 broadcast_command 一致：ConPTY 行模式需 CR 才触发，
   * LF 仅回显不执行（命令显示但不响应）；已含行尾符则不重复补。
   * 返回真实结果（含目标终端标题与失败原因），调用方据此如实提示，避免"已发送"误导。
   */
  const sendCommand = async (
    id: string,
    values?: Record<string, string>,
  ): Promise<{
    ok: boolean;
    name: string;
    target: string | null;
    error?: string;
    /** true = 命令含占位符、已弹表单等待填写，本次没有发送 */
    needInput?: boolean;
  }> => {
    const command = commands.value.find((c) => c.id === id);
    if (!command) return { ok: false, name: "", target: null };
    const pane = usePaneStore();
    const sid = pane.activeSessionId;
    const target = pane.activeTabTitle;
    if (!sid) return { ok: false, name: command.name, target: null };
    // 含占位符且尚未拿到填写值：先弹表单，命令暂不发送（取消则彻底不发）
    const fields = parsePlaceholders(command.command);
    if (fields.length && !values) {
      pendingPrompt.value = { commandId: id, name: command.name, fields };
      return { ok: false, name: command.name, target, needInput: true };
    }
    const text = fields.length && values ? fillPlaceholders(command.command, values) : command.command;
    const input = /[\r\n]$/.test(text) ? text : text + "\r";
    try {
      await invoke("write_session", { sessionId: sid, text: input });
      lastSent.value = { name: command.name };
      return { ok: true, name: command.name, target };
    } catch (e) {
      console.warn("quick command send failed:", e);
      return { ok: false, name: command.name, target, error: String(e) };
    }
  };

  /**
   * 快捷键直触发命令（全局 keydown，App.vue 挂载时绑定一次）：
   * 输入框聚焦时不拦截（保证正常打字）；命中即走 ▶ 发送流程并广播事件供面板提示。
   * TODO(Phase 9): 收编进统一快捷键管理，处理与标题栏快捷键（Ctrl+B/Alt+,）的冲突。
   */
  // 幂等绑定：避免重复调用导致同一个快捷键被多发（小 store 单例，挂匿名函数无法移除，故存引用 + 加锁）
  let shortcutListenerBound = false;
  let onShortcutKeydown: ((e: KeyboardEvent) => void) | null = null;
  const bindShortcutTrigger = () => {
    if (shortcutListenerBound) return; // 已绑过直接返回，防止重复绑定
    shortcutListenerBound = true;
    onShortcutKeydown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      )
        return;
      const combo = normalizeShortcutEvent(e);
      if (!combo) return;
      const command = commands.value.find((c) => c.shortcut === combo);
      if (!command) return;
      e.preventDefault();
      void sendCommand(command.id).then((res) => {
        // 含占位符的命令已经弹出填写表单，结果提示交给表单提交后再广播
        if (res.needInput) return;
        window.dispatchEvent(
          new CustomEvent("quick-command-triggered", {
            detail: { name: res.name, ok: res.ok, target: res.target, error: res.error },
          }),
        );
      });
    };
    window.addEventListener("keydown", onShortcutKeydown);
  };

  /** 取消填写参数：什么都不发送 */
  const cancelPrompt = () => {
    pendingPrompt.value = null;
  };

  /**
   * 提交参数表单：用填写值替换占位符后走同一条发送流程（▶ 与全局快捷键共用）。
   * 发送结果按快捷键触发事件广播，面板收起时也不会漏提示。
   */
  const submitPrompt = async (values: Record<string, string>) => {
    const req = pendingPrompt.value;
    pendingPrompt.value = null;
    if (!req) return;
    const res = await sendCommand(req.commandId, values);
    window.dispatchEvent(
      new CustomEvent("quick-command-triggered", {
        detail: { name: res.name, ok: res.ok, target: res.target, error: res.error },
      }),
    );
  };

  return {
    groups,
    commands,
    selectedCommandId,
    rootCommands,
    commandsIn,
    areAllGroupsCollapsed,
    createGroup,
    createCommand,
    updateCommand,
    removeCommand,
    removeGroup,
    toggleGroup,
    collapseAllGroups,
    expandAllGroups,
    select,
    clearSelect,
    sendCommand,
    lastSent,
    pendingPrompt,
    cancelPrompt,
    submitPrompt,
    bindShortcutTrigger,
  };
});
