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
import { usePaneStore, type PaneNode } from "./paneStore";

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

/** 拖拽放置位置：into=嵌套进目标分组；before/after=作为目标节点的同级前/后插入 */
export type DropPosition = "into" | "before" | "after";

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
  // 主区 pane 树（引入以按主机汇总已开终端；paneStore 不反向依赖本 store，无循环引用）
  const pane = usePaneStore();
  const hostGroups = ref<HostGroup[]>(INITIAL_GROUPS);
  const sessions = ref<Session[]>(INITIAL_SESSIONS);
  const selectedHostId = ref<string | null>("h1");
  const selectedSessionId = ref<string | null>("s1");

  // --- getters ---
  const allHosts = computed(() => hostGroups.value.flatMap((g) => g.hosts));
  // 已连接主机（群发/SSH 目标用）：排除本地 shell 主机（它们直接开终端，不走 SSH 会话/群发目标）
  const connectedHosts = computed(() =>
    allHosts.value.filter((h) => h.connected && !h.shell),
  );
  /**
   * 第二段「已连接主机」展示列表：
   * - 已连接的非 shell 主机（h1/h3 等）始终在列；
   * - 本地 shell 主机（PowerShell/CMD）首次双击打开终端（主区产生 tab）后自动出现，
   *   关闭其所有 tab 后移出——与用户预期「双击打开则已连接列表中增加一条」一致。
   */
  const connectedHostList = computed<Host[]>(() => {
    const opened = new Set<string>();
    const walk = (node: PaneNode | null) => {
      if (!node) return;
      if (node.kind === "leaf") {
        for (const t of node.tabs) if (t.hostId) opened.add(t.hostId);
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(pane.root);
    return allHosts.value.filter(
      (h) => h.connected && (!h.shell || opened.has(h.id)),
    );
  });
  const selectedHost = computed(
    () => allHosts.value.find((h) => h.id === selectedHostId.value) ?? null,
  );
  /**
   * 选中主机的「会话」列表（第三段）：
   * - 本地 shell 主机（host.shell 存在）→ 动态取自主区已开终端 tab，按 hostId 汇总，
   *   因此一个主机可显示多个 cmd（双击多次 = 多个 tab），与 SSH 主机行为一致。
   * - 占位 SSH 主机（无 shell）→ 沿用静态会话列表（Phase 4 接真实连接后改为动态）。
   */
  const selectedHostSessions = computed<Session[]>(() => {
    const hid = selectedHostId.value;
    if (!hid) return [];
    const host = allHosts.value.find((h) => h.id === hid);
    if (host?.shell) {
      const out: Session[] = [];
      const walk = (node: PaneNode | null) => {
        if (!node) return;
        if (node.kind === "leaf") {
          for (const t of node.tabs) {
            if (t.hostId === hid) out.push({ id: t.id, hostId: hid, name: t.title });
          }
        } else {
          walk(node.children[0]);
          walk(node.children[1]);
        }
      };
      walk(pane.root);
      return out;
    }
    return sessions.value.filter((s) => s.hostId === hid);
  });
  const selectedSession = computed(
    () => selectedHostSessions.value.find((s) => s.id === selectedSessionId.value) ?? null,
  );

  // --- actions ---
  const selectHost = (id: string) => {
    selectedHostId.value = id;
  };
  const selectSession = (id: string) => {
    selectedSessionId.value = id;
    const s = sessions.value.find((x) => x.id === id);
    if (s) selectedHostId.value = s.hostId;
  };
  /**
   * 重命名会话：shell 会话的标题权威来源是主区 tab（第三段动态读取它），故优先改 tab 标题，
   * 改名即与左侧「会话」列表、主区 tab 双向联动；静态 SSH 会话无 tab，则改静态会话列表。
   */
  const renameSession = (id: string, name: string) => {
    const trimmed = name.trim();
    if (!trimmed) return;
    pane.renameTab(id, trimmed);
    const s = sessions.value.find((x) => x.id === id);
    if (s) s.name = trimmed;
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

  // 拖拽悬停高亮：全局单一状态（递归树各实例私有 ref 会造成父子同时高亮、拖完残留）。
  // 带位置信息：into=嵌套进目标分组；before/after=作为目标节点的同级前/后插入（上下重排）。
  const dragOver = ref<{ id: string; position: DropPosition } | null>(null);
  const setDragOver = (t: { id: string; position: DropPosition } | null) => {
    dragOver.value = t;
  };
  /** 当前正在拖拽的节点（dragover 阶段 dataTransfer 不可读类型，需在 store 记住源，用于判定「拖回父级=提取」 */
  const draggingId = ref<string | null>(null);
  const draggingType = ref<"host" | "group" | null>(null);
  const setDragging = (id: string | null, type: "host" | "group" | null) => {
    draggingId.value = id;
    draggingType.value = type;
  };

  /** 递归定位节点（host 或 group）在树中的位置，返回其所在数组、下标与父分组 */
  const findLocation = (
    groups: HostGroup[],
    id: string,
    parentGroup: HostGroup | null = null,
  ): { node: Host | HostGroup; list: (Host | HostGroup)[]; index: number; parentGroup: HostGroup | null } | null => {
    for (let i = 0; i < groups.length; i++) {
      const g = groups[i];
      if (g.id === id) return { node: g, list: groups, index: i, parentGroup };
      const hi = g.hosts.findIndex((h) => h.id === id);
      if (hi !== -1) return { node: g.hosts[hi], list: g.hosts, index: hi, parentGroup: g };
      if (g.children && g.children.length) {
        const r = findLocation(g.children, id, g);
        if (r) return r;
      }
    }
    return null;
  };

  /** 判断 ancestorId 是否为 nodeId 的祖先（含间接），用于阻止把分组拖进自身子树 */
  const isDescendant = (ancestorId: string, nodeId: string): boolean => {
    const a = findGroupById(hostGroups.value, ancestorId);
    if (!a) return false;
    let found = false;
    const walk = (groups: HostGroup[]) => {
      for (const g of groups) {
        if (g.id === nodeId) {
          found = true;
          return;
        }
        if (g.children) walk(g.children);
      }
    };
    walk(a.children ?? []);
    return found;
  };

  /** 根级空白 drop 区的虚拟 id（与真实分组 id 不会冲突） */
  const ROOT_DROP_ID = "__root__";

  /** 查节点（host 或 group）的直接父分组；group 在根级时返回 null */
  const parentGroupOf = (id: string): HostGroup | null => {
    let found: HostGroup | null = null;
    const walk = (groups: HostGroup[], parent: HostGroup | null) => {
      for (const g of groups) {
        if (g.id === id || g.hosts.some((h) => h.id === id)) {
          found = parent;
          return;
        }
        if (g.children) walk(g.children, g);
      }
    };
    walk(hostGroups.value, null);
    return found;
  };

  /**
   * 通用拖拽移动：把 dragType 节点（host/group）移动到目标位置。
   * - position="into"：作为目标分组的子级（host→hosts，group→children，末尾追加）
   * - position="before"/"after"：作为目标节点（targetType）的同级前/后插入（上下重排）
   * 不合法组合按直觉回退：host 落 group 上→归入该 group；group 落 host 上→作为该 host 所在分组的子分组。
   */
  const moveNode = (
    dragId: string,
    dragType: "host" | "group",
    targetId: string,
    targetType: "host" | "group",
    position: DropPosition,
  ) => {
    if (dragId === targetId) return;
    // 不能把分组移入自身或后代（会破坏树）
    if (dragType === "group" && isDescendant(dragId, targetId)) return;

    // into 且 host 已在目标分组：无操作，避免被重排到末尾
    if (position === "into" && dragType === "host") {
      const tg = findGroupById(hostGroups.value, targetId);
      if (tg && tg.hosts.some((h) => h.id === dragId)) return;
    }

    const loc = findLocation(hostGroups.value, dragId);
    if (!loc) return;
    const [moved] = loc.list.splice(loc.index, 1);
    if (!moved) return;

    if (position === "into") {
      const tg = findGroupById(hostGroups.value, targetId);
      if (!tg) {
        loc.list.splice(loc.index, 0, moved);
        return;
      }
      if (dragType === "host") tg.hosts.push(moved as Host);
      else {
        tg.children = tg.children ?? [];
        tg.children.push(moved as HostGroup);
      }
      return;
    }

    // before / after：插入目标同级列表
    const tloc = findLocation(hostGroups.value, targetId);
    if (!tloc) {
      loc.list.splice(loc.index, 0, moved);
      return;
    }
    let list: (Host | HostGroup)[] = tloc.list;
    let idx = tloc.index;
    if (dragType === "host") {
      if (targetType === "host") {
        idx = position === "before" ? tloc.index : tloc.index + 1;
      } else {
        // host 拖到分组同级位置（before/after）= 提取意图：
        // 目标是嵌套子分组 → 提到其父分组的 hosts 末尾（上移一层）；
        // 目标已在根级（host 无法放根级）→ 回退归入该分组
        const tg = findGroupById(hostGroups.value, targetId);
        if (!tg) {
          loc.list.splice(loc.index, 0, moved);
          return;
        }
        const gp = parentGroupOf(targetId);
        if (gp) {
          gp.hosts.push(moved as Host);
        } else {
          // 目标已在根级（host 无法放根级）：若 host 本就属于该分组则原位还原（no-op），否则归入
          if (loc.parentGroup === tg) {
            loc.list.splice(loc.index, 0, moved);
            return;
          }
          tg.hosts.push(moved as Host);
        }
        return;
      }
    } else {
      if (targetType === "group") {
        idx = position === "before" ? tloc.index : tloc.index + 1;
      } else {
        // group 拖到 host 同级位置 → 作为该 host 所在分组的子分组（前→首，后→尾）
        const tg = findGroupById(hostGroups.value, targetId);
        if (!tg) {
          loc.list.splice(loc.index, 0, moved);
          return;
        }
        tg.children = tg.children ?? [];
        idx = position === "before" ? 0 : tg.children.length;
        list = tg.children;
      }
    }
    list.splice(idx, 0, moved);
  };

  /** 拖到树空白区（根级）：分组提到根级末尾；主机提到其顶层祖先分组的 hosts 末尾。
   *  已处于该目标位置时还原原位（no-op），避免拖一下就被重排到末尾。 */
  const moveNodeToRoot = (dragId: string, dragType: "host" | "group") => {
    if (!dragId) return;
    const loc = findLocation(hostGroups.value, dragId);
    if (!loc) return;
    const [moved] = loc.list.splice(loc.index, 1);
    if (!moved) return;
    if (dragType === "group") {
      // 已在根级 = no-op，插回原位
      if (hostGroups.value.includes(moved as HostGroup)) {
        loc.list.splice(loc.index, 0, moved);
        return;
      }
      hostGroups.value.push(moved as HostGroup);
      return;
    }
    // host 沿父分组链上溯到顶层根分组；已在顶层分组 = no-op，插回原位
    let top = loc.parentGroup;
    if (top) {
      let up = parentGroupOf(top.id);
      while (up) {
        top = up;
        up = parentGroupOf(top.id);
      }
      if (loc.parentGroup === top) {
        loc.list.splice(loc.index, 0, moved);
        return;
      }
    }
    if (top) top.hosts.push(moved as Host);
    else if (hostGroups.value.length) hostGroups.value[0].hosts.push(moved as Host);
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
    connectedHostList,
    selectedHost,
    selectedHostSessions,
    selectedSession,
    selectHost,
    selectSession,
    renameSession,
    createHost,
    createGroup,
    collapseAllGroups,
    expandAllGroups,
    areAllGroupsCollapsed,
    initLocalShells,
    dragOver,
    setDragOver,
    draggingId,
    draggingType,
    setDragging,
    isDescendant,
    parentGroupOf,
    ROOT_DROP_ID,
    moveNode,
    moveNodeToRoot,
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
