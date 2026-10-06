/**
 * Session Store —— 会话管理面板的数据（Phase 1 占位，Phase 4 接 Rust 推送真实数据）
 *
 * 三段式结构（类 VSCode 资源管理器）：
 * - 主机分组（hostGroups）：所有管理的主机，按分组（环境）组织，像文件夹分组
 * - 已连接主机（connectedHosts）：connected === true 的主机，第二段列表
 * - 选中主机的会话（selectedHostSessions）：第三段，二级选项
 *
 * 选中态：selectedHostId（第二段选中的主机）→ 决定第三段内容；
 *         selectedSessionId（第三段选中的会话）→ 主窗体 MainArea 切到该会话。
 *
 * 数据 100% 前端占位，不 invoke Rust。
 */
import { defineStore } from "pinia";
import { ref, computed, reactive } from "vue";
import { invoke } from "@tauri-apps/api/core";

export interface Host {
  id: string;
  name: string;
  connected: boolean;
  address?: string;
  user?: string;
  password?: string;
  port?: number;
  /** 本地 shell 种类（"powershell"/"cmd"/"gitbash"/"wsl" 等）；存在时点击直接开本地终端，不走 SSH 会话 */
  shell?: string;
}

export interface HostGroup {
  id: string;
  name: string;
  hosts: Host[];
  children?: HostGroup[];
}

export interface Session {
  id: string;
  hostId: string;
  name: string;
}

/** Phase 1 占位数据：两个环境分组 + 各 2 主机（含 1 个已连接） */
const INITIAL_GROUPS: HostGroup[] = [
  {
    id: "g1",
    name: "生产环境",
    hosts: [
      { id: "h1", name: "prod-web-01", connected: true },
      { id: "h2", name: "prod-db-01", connected: false },
    ],
  },
  {
    id: "g2",
    name: "测试环境",
    hosts: [
      { id: "h3", name: "test-app-01", connected: true },
      { id: "h4", name: "test-app-02", connected: false },
    ],
  },
];

/** Phase 1 占位数据：每个已连接主机的若干会话 */
const INITIAL_SESSIONS: Session[] = [
  { id: "s1", hostId: "h1", name: "bash" },
  { id: "s2", hostId: "h1", name: "vim config" },
  { id: "s3", hostId: "h3", name: "top" },
  { id: "s4", hostId: "h3", name: "logs tail" },
];

export const useSessionStore = defineStore("session", () => {
  // --- state ---
  const hostGroups = ref<HostGroup[]>(INITIAL_GROUPS);
  const sessions = ref<Session[]>(INITIAL_SESSIONS);
  const selectedHostId = ref<string | null>("h1");
  const selectedSessionId = ref<string | null>("s1");

  // --- getters ---
  const allHosts = computed(() => hostGroups.value.flatMap((g) => g.hosts));
  // 已连接主机（第二段列表）：排除本地 shell 主机（它们直接开终端，不进 SSH 会话/群发目标）
  const connectedHosts = computed(() =>
    allHosts.value.filter((h) => h.connected && !h.shell),
  );
  const selectedHost = computed(
    () => allHosts.value.find((h) => h.id === selectedHostId.value) ?? null,
  );
  const selectedHostSessions = computed(() =>
    selectedHostId.value
      ? sessions.value.filter((s) => s.hostId === selectedHostId.value)
      : [],
  );
  const selectedSession = computed(
    () => sessions.value.find((s) => s.id === selectedSessionId.value) ?? null,
  );

  // --- actions ---
  const selectHost = (id: string) => {
    selectedHostId.value = id;
  };
  const selectSession = (id: string) => {
    selectedSessionId.value = id;
  };

  /** 按「/」分隔的路径定位或新建分组（如 环境/区域/集群），逐级缺失则创建，返回最深一层分组 */
  let groupSeq = 0;
  const ensureGroupPath = (path: string): HostGroup => {
    const segments = path
      .split("/")
      .map((s) => s.trim())
      .filter(Boolean);
    let level = hostGroups.value;
    let deepest!: HostGroup;
    for (const seg of segments) {
      let g = level.find((x) => x.name === seg);
      if (!g) {
        g = { id: `g_${Date.now()}_${groupSeq++}`, name: seg, hosts: [] };
        level.push(g);
      }
      deepest = g;
      if (!g.children) g.children = [];
      level = g.children;
    }
    return deepest;
  };

  /** 新建分组：支持「a/b/c」路径式多级创建；整条路径已存在视为无操作，返回是否新建了层级 */
  const createGroup = (name: string): boolean => {
    const path = name.trim();
    if (!path) return false;
    const before = JSON.stringify(hostGroups.value);
    ensureGroupPath(path);
    return JSON.stringify(hostGroups.value) !== before;
  };

  /** 折叠所有分组（含递归子分组），供「折叠/展开所有」使用 */
  const collapseAllGroups = () => {
    const mark = (groups: HostGroup[]) => {
      for (const g of groups) {
        collapsedGroups[g.id] = true;
        if (g.children) mark(g.children);
      }
    };
    mark(hostGroups.value);
  };
  /** 展开所有分组（含递归子分组） */
  const expandAllGroups = () => {
    const mark = (groups: HostGroup[]) => {
      for (const g of groups) {
        collapsedGroups[g.id] = false;
        if (g.children) mark(g.children);
      }
    };
    mark(hostGroups.value);
  };
  /** 树内所有分组是否都已折叠（含递归子分组），用于「折叠/展开所有」按钮状态 */
  const areAllGroupsCollapsed = (): boolean => {
    const all = (groups: HostGroup[]): boolean =>
      groups.every(
        (g) => collapsedGroups[g.id] && (!g.children || all(g.children)),
      );
    return hostGroups.value.length > 0 && all(hostGroups.value);
  };

  /** 新建主机（占位：Phase 1 仅前端生成，默认视为已连接并自动产生一个默认会话；Phase 4 接入 Rust 真实 SSH 连接）。分组可填可选：填已有分组名归入、填新名新建分组 */
  let hostSeq = 0;
  let sessionSeq = 0;
  const createHost = (payload: {
    name: string;
    groupName: string;
    address: string;
    user: string;
    password: string;
    port: number;
  }) => {
    const id = `h_${Date.now()}_${hostSeq++}`;
    const host: Host = {
      id,
      name: payload.name.trim() || `host-${hostGroups.value.length + 1}`,
      connected: true, // Phase 1 占位：新建即视为已连接
      address: payload.address.trim(),
      user: payload.user.trim(),
      password: payload.password,
      port: payload.port,
    };
    const groupName = payload.groupName.trim() || "默认分组";
    // 分组支持「a/b/c」路径：逐级定位或新建，主机归入最深一层
    const group = ensureGroupPath(groupName);
    group.hosts.push(host);
    // 连接成功后活动会话随主机自动出现（Phase 1 占位一个默认 bash 会话）
    const sid = `s_${Date.now()}_${sessionSeq++}`;
    sessions.value.push({ id: sid, hostId: id, name: "bash" });
    selectedHostId.value = id;
    selectedSessionId.value = sid;
  };

  // 每个分组独立折叠（按 id 记录），供递归树组件使用
  const collapsedGroups = reactive<Record<string, boolean>>({});
  const toggleGroup = (id: string) => {
    collapsedGroups[id] = !collapsedGroups[id];
  };

  /** 按 id 递归查找分组 */
  const findGroupById = (
    groups: HostGroup[],
    id: string,
  ): HostGroup | undefined => {
    for (const g of groups) {
      if (g.id === id) return g;
      if (g.children) {
        const found = findGroupById(g.children, id);
        if (found) return found;
      }
    }
    return undefined;
  };

  // 拖拽悬停高亮：全局单一状态（树是递归组件，各实例私有 ref 会导致父子同时高亮、拖完残留）
  const dragOverGroupId = ref<string | null>(null);
  const setDragOverGroup = (id: string | null) => {
    dragOverGroupId.value = id;
  };

  /** 拖拽：把主机从原分组移到目标分组（含嵌套定位与跨层移动）；主机已在目标分组时保持原位不重排 */
  const moveHost = (hostId: string, targetGroupId: string) => {
    const target = findGroupById(hostGroups.value, targetGroupId);
    // 放回原分组（含主机本就直属于目标分组）视为无操作，避免顺序被重排到末尾
    if (target?.hosts.some((h) => h.id === hostId)) return;
    let moved: Host | undefined;
    const removeFrom = (groups: HostGroup[]): boolean => {
      for (const g of groups) {
        const idx = g.hosts.findIndex((h) => h.id === hostId);
        if (idx !== -1) {
          moved = g.hosts.splice(idx, 1)[0];
          return true;
        }
        if (g.children && removeFrom(g.children)) return true;
      }
      return false;
    };
    removeFrom(hostGroups.value);
    if (!target || !moved) return;
    target.hosts.push(moved);
  };

  /** 本地环境分组 id（检测出的 shell 主机归入此分组，点击直接开本地终端） */
  const LOCAL_ENV_GROUP = "local-env";

  /** 检测本机可用 shell，在主机分组下生成「本地环境」子分组（仅保留环境中存在的）。
   *  Tauri 未就绪 / 调用失败时静默跳过，不影响既有会话树。 */
  const initLocalShells = async () => {
    try {
      const shells = await invoke<{ id: string; name: string; available: boolean }[]>(
        "detect_local_shells",
      );
      const avail = shells.filter((s) => s.available);
      let g = hostGroups.value.find((x) => x.id === LOCAL_ENV_GROUP);
      if (!g) {
        g = { id: LOCAL_ENV_GROUP, name: "本地环境", hosts: [] };
        hostGroups.value.push(g);
      }
      g.hosts = avail.map((s) => ({
        id: `local-${s.id}`,
        name: s.name,
        connected: true,
        shell: s.id,
      }));
    } catch (e) {
      console.warn("detect_local_shells failed:", e);
    }
  };

  // --- 命令群发（Phase 1 仅 UI 占位，Phase 4 接 Rust broadcast_command 真实写入多 PTY） ---
  /** 群发目标主机 id 集合（仅已连接主机可勾选；整体替换赋值保证响应式） */
  const broadcastTargetIds = ref<Set<string>>(new Set());
  /** 勾选/取消勾选群发目标主机 */
  const toggleBroadcastTarget = (id: string) => {
    const next = new Set(broadcastTargetIds.value);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    broadcastTargetIds.value = next;
  };
  /** 有效群发目标数：勾选中且当前仍已连接的主机数（掉线自动不计入） */
  const broadcastTargetCount = computed(
    () =>
      allHosts.value.filter(
        (h) => h.connected && broadcastTargetIds.value.has(h.id),
      ).length,
  );
  /** 群发目标主机列表（勾选中且仍已连接），主区分块视图按此渲染 */
  const broadcastTargetHosts = computed(() =>
    allHosts.value.filter(
      (h) => h.connected && broadcastTargetIds.value.has(h.id),
    ),
  );
  /** 最近一次群发的命令（null=尚未群发），主区分块内回显 */
  const lastBroadcast = ref<{ command: string } | null>(null);
  /** 群发命令：Phase 1 占位（无真实 PTY），返回实际送达主机数 */
  const broadcastCommand = (input: string): number => {
    const text = input.trim();
    const count = broadcastTargetCount.value;
    if (!text || !count) return 0;
    lastBroadcast.value = { command: text };
    // TODO(Phase 4): invoke("broadcast_command", { hostIds, input }) 批量写入各会话 PTY，
    // 并按主机订阅输出事件回填到各分块（替换 lastBroadcast 占位回显）
    return count;
  };

  return {
    hostGroups,
    sessions,
    selectedHostId,
    selectedSessionId,
    allHosts,
    connectedHosts,
    selectedHost,
    selectedHostSessions,
    selectedSession,
    selectHost,
    selectSession,
    createHost,
    createGroup,
    collapseAllGroups,
    expandAllGroups,
    areAllGroupsCollapsed,
    moveHost,
    initLocalShells,
    dragOverGroupId,
    setDragOverGroup,
    collapsedGroups,
    toggleGroup,
    broadcastTargetIds,
    toggleBroadcastTarget,
    broadcastTargetCount,
    broadcastTargetHosts,
    lastBroadcast,
    broadcastCommand,
  };
});
