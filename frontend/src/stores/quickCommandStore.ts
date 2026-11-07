/**
 * quickCommandStore —— 快速命令面板数据
 *
 * 单级分组（Phase 1 内存态，Phase 4+ 随 config.yaml 持久化）：
 * - 分组可折叠；命令可归属某分组或留在未分组（根级）
 * - 新建命令时分组可填可选：填已有分组名则归入，填新名则自动建组
 * - ▶ 发送为 Phase 4 占位（将来写入当前活动终端 PTY）
 */
import { computed, ref } from "vue";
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

/** Phase 1 自增 id（内存态足够；持久化后改 uuid） */
let idSeq = 0;
const nextId = (prefix: string) => `${prefix}-${Date.now().toString(36)}-${++idSeq}`;

export const useQuickCommandStore = defineStore("quickCommand", () => {
  // --- 数据（含 Phase 1 演示种子） ---
  const groups = ref<QuickCommandGroup[]>([
    { id: "qg-seed-sys", name: "系统状态", collapsed: false },
    { id: "qg-seed-net", name: "网络", collapsed: false },
  ]);
  const commands = ref<QuickCommand[]>([
    { id: "qc-seed-1", name: "运行时长", command: "uptime", groupId: "qg-seed-sys", shortcut: null },
    { id: "qc-seed-2", name: "磁盘占用", command: "df -h", groupId: "qg-seed-sys", shortcut: null },
    { id: "qc-seed-3", name: "内存", command: "free -m", groupId: "qg-seed-sys", shortcut: null },
    { id: "qc-seed-4", name: "监听端口", command: "ss -tlnp", groupId: "qg-seed-net", shortcut: null },
    { id: "qc-seed-5", name: "实时进程", command: "top", groupId: null, shortcut: "Ctrl+Alt+T" },
  ]);

  /** 当前选中（高亮）的命令 */
  const selectedCommandId = ref<string | null>(null);
  /** 最近一次成功发送的快速命令（用于面板轻提示） */
  const lastSent = ref<{ name: string } | null>(null);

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

  /**
   * 发送命令到当前活动终端：写入活动 pane 选中 tab 的 PTY。
   * 命令后补 CR（\r）使其执行——与后端 broadcast_command 一致：ConPTY 行模式需 CR 才触发，
   * LF 仅回显不执行（命令显示但不响应）；已含行尾符则不重复补。
   * 返回真实结果（含目标终端标题与失败原因），调用方据此如实提示，避免"已发送"误导。
   */
  const sendCommand = async (
    id: string,
  ): Promise<{ ok: boolean; name: string; target: string | null; error?: string }> => {
    const command = commands.value.find((c) => c.id === id);
    if (!command) return { ok: false, name: "", target: null };
    const pane = usePaneStore();
    const sid = pane.activeSessionId;
    const target = pane.activeTabTitle;
    if (!sid) return { ok: false, name: command.name, target: null };
    const input = /[\r\n]$/.test(command.command) ? command.command : command.command + "\r";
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
   * TODO(Phase 9): 收编进统一快捷键管理，处理与标题栏快捷键（Ctrl+B/Ctrl+,）的冲突。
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
      void sendCommand(command.id).then((res) =>
        window.dispatchEvent(
          new CustomEvent("quick-command-triggered", {
            detail: { name: res.name, ok: res.ok, target: res.target, error: res.error },
          }),
        ),
      );
    };
    window.addEventListener("keydown", onShortcutKeydown);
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
    sendCommand,
    lastSent,
    bindShortcutTrigger,
  };
});
