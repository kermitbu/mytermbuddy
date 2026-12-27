/**
 * Pane Store —— 主区 pane 树 + 终端 tab 管理
 *
 * 核心模型：二叉树分屏（类 VSCode 编辑器布局）
 * - 叶子（PaneLeaf）= 一个 Pane 容器，内含若干 tab（终端会话标签）
 * - 分裂（PaneSplit）= 两个子节点按方向（horizontal 左右 / vertical 上下）排列，ratio 控制占比
 * - 拆分即「把某 tab 所在 leaf 的位置替换为一个 split」，关闭收空 leaf 时树自动收缩
 *
 * 联动关系：
 * - 左栏会话面板选中会话 → MainArea watch → openSessionTab（已有则激活，没有则开新 tab）
 * - tab 拖拽分屏用 HTML5 drag/drop：dragover 在 pane 边缘 25% 区域显示放置指示，drop 执行移动/分屏
 *
 * 性能注意（CODING_STANDARD 第 9 节）：
 * - 树形操作（拆分/收缩）用不可变重建（节点数 < 10，成本可忽略）；单 leaf 内的 tab 增删用就地 mutate
 * - dropHint 是跨 pane 实例的单一放置指示状态（同 sessionStore.dragOverGroupId 的设计动机）
 */
import { defineStore } from "pinia";
import { ref, computed } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useSessionStore } from "./sessionStore";
import { useConfigStore } from "./configStore";
import { usePinnedStore } from "./pinnedStore";
import { emitSessionMeta, getHostCwd, getSessionCwdInfo, PEB_CWD_SHELLS } from "./termRegistry";
import { t } from "../lib/i18n";

/** cd 跟踪值陈旧阈值：超过此时长才用 PEB 进程 cwd 覆盖最近一次 cd 跟踪（DEF-09） */
const CWD_TRACK_STALE_MS = 2000;
/** 本机是否 Windows：决定进程 cwd 是否可信（unix 的 /proc/<pid>/cwd 始终跟随 shell） */
const IS_WINDOWS = /win/i.test(typeof navigator === "undefined" ? "" : navigator.platform);

/** 终端 tab（每个 tab 对应一个真实后端会话/PTY，sessionId 全局唯一） */
export interface TermTab {
  id: string;
  title: string;
  /** 关联的后端会话 id（= create_session 的 session_id，全局唯一，用于定位/关闭 PTY）；
   *  群发视图 / 设置页 tab 无对应单会话，可省略 */
  sessionId?: string;
  /** 所属主机 id（本地 shell 主机或 SSH 主机），用于会话面板按主机汇总已开终端 */
  hostId?: string;
  /** shell 种类（"powershell"/"cmd"/…），本地环境必有；透传给 create_session 启动正确 shell */
  shell?: string;
  /** 本地 shell 起始工作目录（资源管理器右键「用 MyTermBuddy 打开」时传入，缺省用 shell 默认目录） */
  cwd?: string;
  /** SSH 连接信息：存在时为 SSH 会话，TerminalCanvas 挂载时调 create_ssh_session 建立真实连接；
   *  不含本地 shell（本地走 shell 字段）；密码仅本次连接使用，不落盘 */
  ssh?: {
    host: string;
    port: number;
    user: string;
    password: string;
    group: string;
    displayName: string;
    /** 密钥库密钥 id（与 keyData 二选一） */
    keyId?: string;
    /** 凭据对 id（秘钥库 credentials）：非空时后端从加密存储取密码，前端不持明文 */
    credentialId?: string;
    /** 内联私钥内容 */
    keyData?: string;
    /** 私钥口令（可选） */
    keyPassphrase?: string;
    /** 是否启用 X11 转发（来自主机配置，仅 SSH 主机有效） */
    x11Forwarding?: boolean;
    /** 本地 X Server DISPLAY（仅回环地址允许） */
    x11Display?: string;
    /** X11 认证 cookie（敏感，仅本次连接使用，不落盘） */
    x11Cookie?: string;
  };
  /** tab 类型：terminal=普通终端；broadcast=命令群发分块视图；settings=设置页视图；
   *  feedback=反馈与建议页视图；welcome=启动占位欢迎页（无会话，打开连接时被复用替换）。
   *  后四者无对应单会话，关闭时不调 close_session */
  kind?: "terminal" | "broadcast" | "settings" | "feedback" | "dir-compare" | "welcome";
  /** 用户为这个标签单独设置的强调色（hex）；不设置时图标/色条沿用主机品牌色与主题 accent */
  tagColor?: string;
  /** SSH 会话已断开（远程主动断线 / 连接失败）：tab 保留展示冻结画面，不清列表；
   *  重新激活该 tab 时自动按原参数重连（rebindSession 换绑新 sessionId 后清除本标记）。
   *  本地 shell 退出不置位（用户 exit 即关 tab，维持原行为）。 */
  disconnected?: boolean;
  /** 最近一次 SSH 连接失败原因（后端 ssh-connect-error 事件）：显示在断开遮罩上，
   *  让用户知道是网络、认证还是 PTY 环节出错；重连时清空。 */
  sshError?: string;
}

/** 叶子节点：一个 Pane 容器（TabBar + Canvas 显示区） */
export interface PaneLeaf {
  kind: "leaf";
  id: string;
  tabs: TermTab[];
  activeTabId: string | null;
}

/** 分裂节点：两个子节点按方向排列 */
export interface PaneSplit {
  kind: "split";
  id: string;
  /** horizontal = 左右分屏；vertical = 上下分屏 */
  direction: "horizontal" | "vertical";
  /** 第一个子节点占比（0~1，分割条可拖拽调整） */
  ratio: number;
  children: [PaneNode, PaneNode];
}

export type PaneNode = PaneLeaf | PaneSplit;

/** tab 拖到 pane 内的落点区域：中心=移动到该 pane，四边=在该边缘分屏 */
export type DropEdge = "center" | "top" | "bottom" | "left" | "right";

/** tab 拖拽数据类型标记（dataTransfer 自定义 type，dragover 阶段通过 types 识别来源） */
const TAB_MIME = "application/x-mytermbuddy-tab";

/** 标题栏「主机标签」分组 key：群发视图 / 设置页 / 无法解析主机归属的标签各自成组 */
export const BROADCAST_HOST_KEY = "__broadcast__";
export const SETTINGS_HOST_KEY = "__settings__";
export const FEEDBACK_HOST_KEY = "__feedback__";
/** 文件穿梭页在标题栏分组里的哨兵 key（无对应 SSH/本机会话） */
export const DIR_COMPARE_HOST_KEY = "__dir_compare__";
/** 欢迎页占位标签的标题栏分组 key（激活时主标签栏只显示它一个） */
export const WELCOME_HOST_KEY = "__welcome__";
export const OTHER_HOST_KEY = "__other__";

/** 标题栏主机标签分组：同一主机的所有已开会话归为一组（浏览器式标签页） */
export interface HostTabGroup {
  /** 分组 key：主机 id / BROADCAST_HOST_KEY / OTHER_HOST_KEY */
  key: string;
  /** 主机 id（群发/未知分组为 null） */
  hostId: string | null;
  /** 组内会话及其所在 pane（按视觉顺序，左→右、上→下） */
  tabs: { paneId: string; tab: TermTab }[];
}

/** 每个主机分组最近一次激活的标签（切走再切回时优先回到它）；模块级非响应式缓存 */
const lastHostTab = new Map<string, { paneId: string; tabId: string }>();

/** 放置指示最小占比阈值：边缘 25% 区域触发分屏 */
const EDGE_ZONE = 0.25;

/** 分割条可拖到的占比上下限（保证每个 pane 有最小可用面积） */
const RATIO_MIN = 0.15;
const RATIO_MAX = 0.85;

// --- 纯函数树操作（不可变重建 split 分支，leaf 对象原样复用以便后续 mutate） ---

/** 生成自增 id（pane/tab 共用计数器，避免 Date.now() 同毫秒碰撞） */
let seq = 0;
const nextId = (prefix: string) => `${prefix}_${seq++}`;

/** 构造一个只含指定 tabs 的叶子 */
const makeLeaf = (tabs: TermTab[]): PaneLeaf => ({
  kind: "leaf",
  id: nextId("pane"),
  tabs,
  activeTabId: tabs.length ? tabs[tabs.length - 1].id : null,
});

/** 在目标 leaf 的位置插入一个 split（side 决定新 leaf 放在原 leaf 的前/后）；找不到目标则原样返回（调用方保证树非空） */
const insertSplit = (
  node: PaneNode,
  paneId: string,
  direction: PaneSplit["direction"],
  side: "before" | "after",
  newLeaf: PaneLeaf,
): PaneNode => {
  if (node.kind === "leaf") {
    if (node.id !== paneId) return node;
    const children: [PaneNode, PaneNode] =
      side === "before" ? [newLeaf, node] : [node, newLeaf];
    return { kind: "split", id: nextId("split"), direction, ratio: 0.5, children };
  }
  // split：递归重建，任一侧命中即替换该侧（children 元素恒非空，递归结果也恒非空）
  const [a, b] = node.children;
  const na = insertSplit(a, paneId, direction, side, newLeaf);
  if (na !== a) return { ...node, children: [na, b] };
  const nb = insertSplit(b, paneId, direction, side, newLeaf);
  if (nb !== b) return { ...node, children: [a, nb] };
  return node;
};

/** 从树中移除指定 leaf 并收缩空 split（只剩一个 child 的 split 用 child 顶替）；树空返回 null */
const removeLeaf = (node: PaneNode | null, paneId: string): PaneNode | null => {
  if (!node) return null;
  if (node.kind === "leaf") return node.id === paneId ? null : node;
  const [a, b] = node.children;
  const na = removeLeaf(a, paneId);
  const nb = removeLeaf(b, paneId);
  if (na && nb) return { ...node, children: [na, nb] };
  return na ?? nb; // 一侧被移除 → 用另一侧顶替本 split
};

/** 深度优先查找 leaf */
const findLeaf = (node: PaneNode | null, paneId: string): PaneLeaf | null => {
  if (!node) return null;
  if (node.kind === "leaf") return node.id === paneId ? node : null;
  return findLeaf(node.children[0], paneId) ?? findLeaf(node.children[1], paneId);
};

/** 查找第一个 leaf（树收缩/新 tab 落位兜底用） */
const firstLeaf = (node: PaneNode | null): PaneLeaf | null => {
  if (!node) return null;
  if (node.kind === "leaf") return node;
  return firstLeaf(node.children[0]) ?? firstLeaf(node.children[1]);
};

/**
 * 按深度优先顺序收集所有 leaf（children[0] 是左/上、children[1] 是右/下，
 * 与 PaneView 的渲染顺序一致），供跨 pane 的全局 tab 切换使用。
 * 导出供单测验证顺序，不参与响应式。
 */
export const collectLeaves = (node: PaneNode | null): PaneLeaf[] => {
  if (!node) return [];
  if (node.kind === "leaf") return [node];
  return [...collectLeaves(node.children[0]), ...collectLeaves(node.children[1])];
};

/** 按会话 id 查找已开的 tab（返回 tab 所在 leaf id，用于激活定位） */
const findTabBySession = (
  node: PaneNode | null,
  sessionId: string,
): { paneId: string; tab: TermTab } | null => {
  if (!node) return null;
  if (node.kind === "leaf") {
    const tab = node.tabs.find((t) => t.sessionId === sessionId);
    return tab ? { paneId: node.id, tab } : null;
  }
  return findTabBySession(node.children[0], sessionId) ?? findTabBySession(node.children[1], sessionId);
};

export const usePaneStore = defineStore("pane", () => {
  // --- state ---

  /** pane 树根（null = 主区无任何 pane，显示空态占位） */
  const root = ref<PaneNode | null>(null);

  /** 活动 pane（新 tab 的落位目标；点击 pane / 激活 tab 时更新） */
  const activePaneId = ref<string | null>(null);

  /** tab 拖拽时的放置指示（单一数据源：{paneId, edge}，供目标 pane 渲染高亮遮罩） */
  const dropHint = ref<{ paneId: string; edge: DropEdge } | null>(null);

  /**
   * 「隐藏 tab」主机集合（连接列表主机行的显隐按钮写入）：
   * 集合内的主机，其终端 tab 不在主区 TabBar 展示标签，仅激活中的那个 tab 例外——
   * 用户在连接列表点选该主机某个会话时 activateTab 使其激活 → 临时可见，切走即再次隐藏。
   * 整体替换 Set 保证 ref 触发响应式；仅内存态，tab 不持久化，重启后自然失效。
   */
  const hiddenHostTabs = ref<Set<string>>(new Set());

  /** 切换某主机 tab 的隐藏状态（SessionPanel 主机行显隐按钮入口） */
  const toggleHostTabsHidden = (hostId: string) => {
    const next = new Set(hiddenHostTabs.value);
    if (next.has(hostId)) next.delete(hostId);
    else next.add(hostId);
    hiddenHostTabs.value = next;
  };

  // --- 标题栏主机分组标签 ---

  /** 解析标签所属主机分组 key：群发视图 / 设置页独立成组；无 hostId 时按会话反查；仍未知归入「其他」 */
  const hostKeyOf = (tab: TermTab): string => {
    if (tab.kind === "broadcast") return BROADCAST_HOST_KEY;
    if (tab.kind === "settings") return SETTINGS_HOST_KEY;
    if (tab.kind === "feedback") return FEEDBACK_HOST_KEY;
    if (tab.kind === "dir-compare") return DIR_COMPARE_HOST_KEY;
    if (tab.kind === "welcome") return WELCOME_HOST_KEY;
    if (tab.hostId) return tab.hostId;
    if (tab.sessionId) {
      const hit = useSessionStore().sessions.find((s) => s.id === tab.sessionId);
      if (hit?.hostId) return hit.hostId;
    }
    return OTHER_HOST_KEY;
  };

  /** 标签是否在标签栏可见：被隐藏主机的标签只展示其激活中的那个（与 barTabs 规则一致） */
  const tabVisible = (leaf: PaneLeaf, t: TermTab) =>
    !(t.hostId && hiddenHostTabs.value.has(t.hostId) && t.id !== leaf.activeTabId);

  /**
   * 标题栏主机标签的自定义顺序（分组 key 数组），仅当前运行期有效、不持久化。
   * 关闭掉的分组 key 残留在数组里无副作用：排序时只按仍存在的分组取值，未知 key 直接忽略。
   */
  const hostTabOrder = ref<string[]>([]);

  /** 按 hostTabOrder 排序主机标签分组：记录过的按记录位置，未记录的按自然出现顺序追加到末尾 */
  const applyHostTabOrder = (groups: HostTabGroup[]): HostTabGroup[] => {
    if (!hostTabOrder.value.length) return groups;
    const pos = new Map<string, number>();
    hostTabOrder.value.forEach((key, i) => pos.set(key, i));
    return groups
      .map((g, i) => ({ g, i, p: pos.get(g.key) ?? Number.MAX_SAFE_INTEGER }))
      .sort((a, b) => a.p - b.p || a.i - b.i)
      .map((x) => x.g);
  };

  /**
   * 标题栏主机标签分组：按 pane 树视觉顺序（左→右、上→下）遍历所有标签，
   * 同主机的会话归入一个分组，首次出现决定分组顺序（浏览器式标签页）；
   * 再叠加用户拖拽得到的 hostTabOrder 覆盖顺序。
   */
  const hostTabGroups = computed<HostTabGroup[]>(() => {
    const out: HostTabGroup[] = [];
    const index = new Map<string, HostTabGroup>();
    for (const leaf of collectLeaves(root.value)) {
      for (const tab of leaf.tabs) {
        if (!tabVisible(leaf, tab)) continue;
        const key = hostKeyOf(tab);
        let group = index.get(key);
        if (!group) {
          group = {
            key,
            hostId:
              key === BROADCAST_HOST_KEY ||
              key === SETTINGS_HOST_KEY ||
              key === FEEDBACK_HOST_KEY ||
              key === DIR_COMPARE_HOST_KEY ||
              key === WELCOME_HOST_KEY ||
              key === OTHER_HOST_KEY
                ? null
                : key,
            tabs: [],
          };
          index.set(key, group);
          out.push(group);
        }
        group.tabs.push({ paneId: leaf.id, tab });
      }
    }
    return applyHostTabOrder(out);
  });

  /** 当前活动主机分组 key（活动 pane 的激活标签所属主机）；无标签时为 null */
  const activeHostKey = computed<string | null>(() => {
    const leaf = activePaneId.value ? findLeaf(root.value, activePaneId.value) : firstLeaf(root.value);
    const tab = leaf?.tabs.find((t) => t.id === leaf.activeTabId) ?? leaf?.tabs[0];
    return tab ? hostKeyOf(tab) : null;
  });

  /** 当前活动会话所属的真实主机 id（用于 Alt+N「在当前主机会话下再开一个」）。
   *  与 activeHostKey 不同：这里排除 broadcast/other 哨兵值，并校验主机确实存在于主机库，
   *  避免选中已移除主机时误建无效会话；无 tab / 无 hostId / 反查不到时返回 null。 */
  const activeHostId = computed<string | null>(() => {
    const key = activeHostKey.value;
    if (
      !key ||
      key === BROADCAST_HOST_KEY ||
      key === SETTINGS_HOST_KEY ||
      key === FEEDBACK_HOST_KEY ||
      key === DIR_COMPARE_HOST_KEY ||
      key === WELCOME_HOST_KEY ||
      key === OTHER_HOST_KEY
    )
      return null;
    // activeHostKey 即 hostKeyOf(tab)：优先 tab.hostId、否则经 session 反查，已是真实主机 id
    const exists = useSessionStore().allHosts.some((h) => h.id === key);
    return exists ? key : null;
  });

  /** 点击标题栏主机标签：优先回到该主机上次激活的标签，其次活动 pane 内它的标签，最后首个 */
  const activateHost = (key: string) => {
    const group = hostTabGroups.value.find((g) => g.key === key);
    if (!group || !group.tabs.length) return;
    const last = lastHostTab.get(key);
    const remembered =
      last && group.tabs.find((x) => x.paneId === last.paneId && x.tab.id === last.tabId);
    const inActivePane = group.tabs.find((x) => x.paneId === activePaneId.value);
    const target = remembered ?? inActivePane ?? group.tabs[0];
    // 主标签切换：连接列表照常联动（activateTab 会同步 selectedHostId/selectedSessionId），
    // 但左侧「主机列表」不显示该主机的选中高亮；用户显式点击侧栏或 pane 后恢复联动
    activateTab(target.paneId, target.tab.id);
    useSessionStore().suppressHostListHighlight = true;
  };

  /** 关闭标题栏主机标签：关闭该主机下全部会话（前端标签 + 后端 PTY） */
  const closeHostGroup = (key: string) => {
    const group = hostTabGroups.value.find((g) => g.key === key);
    if (!group) return;
    if (key === BROADCAST_HOST_KEY) {
      closeBroadcastTab();
      return;
    }
    // 先拷贝再逐个关：closeTab 会就地 splice，直接遍历会漏关
    for (const { paneId, tab } of [...group.tabs]) {
      closeTab(paneId, tab.id);
      if ((tab.kind ?? "terminal") === "terminal" && tab.sessionId) {
        invoke("close_session", { sessionId: tab.sessionId, hostId: tab.hostId }).catch((e) =>
          console.warn(`close_session failed for ${tab.sessionId}:`, e),
        );
      }
    }
    lastHostTab.delete(key);
  };

  /**
   * 批量关闭主机标签分组（标题栏右键菜单的「关闭其他 / 左侧 / 右侧」共用）。
   * 调用方按当前渲染顺序自行算好要关的 key，这里只负责逐个走统一的关闭路径。
   */
  const closeHostGroups = (keys: string[]) => {
    for (const key of keys) closeHostGroup(key);
  };

  /**
   * 拖拽重排标题栏主机标签：把 `dragKey` 移到 `targetKey` 之前 / 之后。
   *
   * 以当前渲染顺序（已含既有自定义顺序）为基准重写整个顺序数组，
   * 这样首次拖拽时其余标签的既有位置也会被一并固化，后续新增主机自然落到末尾。
   */
  const moveHostTab = (dragKey: string, targetKey: string, side: "before" | "after") => {
    if (dragKey === targetKey) return;
    const keys = hostTabGroups.value.map((g) => g.key).filter((k) => k !== dragKey);
    const idx = keys.indexOf(targetKey);
    if (idx < 0) return;
    keys.splice(side === "before" ? idx : idx + 1, 0, dragKey);
    hostTabOrder.value = keys;
  };

  /**
   * 当前被拖拽的 tab（模块级普通变量，非响应式：拖拽源信息只需在 drop 时消费一次，
   * 无需驱动视图；dataTransfer 仅作跨组件兜底标识）
   */
  let dragPayload: { paneId: string; tabId: string } | null = null;

  // --- 内部工具 ---

  /** 修正某 leaf 的 activeTabId（目标被移除时回退到最后一个 tab） */
  const fixActiveTab = (leaf: PaneLeaf, removedTabId: string) => {
    if (leaf.activeTabId !== removedTabId) return;
    leaf.activeTabId = leaf.tabs.length ? leaf.tabs[leaf.tabs.length - 1].id : null;
  };

  /**
   * 让左侧「已连接主机 / 会话」选中态跟随指定 pane（缺省为当前活动 pane）的激活 tab。
   * 关闭激活 tab 后必须调用：leaf 已回退到另一个 tab，若不同步选中，
   * 侧栏高亮会消失，但键盘输入实际已落到回退的 tab 上（状态与所见不一致）。
   * 树已空（没有任何 tab）时清空选中焦点。
   */
  const syncActiveSelection = (paneId: string | null = activePaneId.value) => {
    const leaf = paneId ? findLeaf(root.value, paneId) : firstLeaf(root.value);
    const tab = leaf?.tabs.find((t) => t.id === leaf.activeTabId) ?? leaf?.tabs[0];
    if (!leaf || !tab) {
      const session = useSessionStore();
      session.selectedHostId = null;
      session.selectedSessionId = null;
      return;
    }
    activateTab(leaf.id, tab.id);
  };

  /** 从 leaf 移除 tab；leaf 变空则收缩树；返回该 tab（供移动/拆分复用），找不到返回 null */
  const takeTab = (paneId: string, tabId: string): TermTab | null => {
    const leaf = findLeaf(root.value, paneId);
    if (!leaf) return null;
    const idx = leaf.tabs.findIndex((t) => t.id === tabId);
    if (idx === -1) return null;
    const [tab] = leaf.tabs.splice(idx, 1);
    fixActiveTab(leaf, tabId);
    if (!leaf.tabs.length) {
      root.value = removeLeaf(root.value, paneId);
      if (activePaneId.value === paneId) activePaneId.value = firstLeaf(root.value)?.id ?? null;
    }
    return tab;
  };

  /** 把 tab 放入 leaf 并激活该 pane（放哪不管树形，只动 leaf 内部） */
  const putTab = (paneId: string, tab: TermTab) => {
    const leaf = findLeaf(root.value, paneId);
    if (!leaf) return;
    // 欢迎页只是启动占位：新 tab 落到同一 pane 时直接顶替它，等效「复用主标签」
    const welcomeIdx = leaf.tabs.findIndex((t) => t.kind === "welcome");
    if (welcomeIdx !== -1) leaf.tabs.splice(welcomeIdx, 1);
    leaf.tabs.push(tab);
    leaf.activeTabId = tab.id;
    activePaneId.value = paneId;
  };

  // --- actions ---

  /**
   * 点击 pane 任意区域 → 设为活动 pane（新 tab 落位目标），
   * 同时让侧栏选中跟随该 pane 的激活 tab。
   * 全局同一时刻只有一个活动 pane，否则会出现「终端 A 有光标、侧栏却选中 B」的分裂状态。
   */
  const activatePane = (paneId: string) => {
    activePaneId.value = paneId;
    syncActiveSelection(paneId);
  };

  /**
   * 点击 tab → 激活该 tab 并把所在 pane 设为活动 pane。
   * 同时让左栏「已连接主机」（selectedHostId）与「会话」（selectedSessionId）
   * 跟随当前 tab 高亮：本地 shell tab 直接用 tab.hostId；SSH 占位 tab 无 hostId 时
   * 退而从 sessionStore.sessions 按 sessionId 反查 hostId。
   */
  const activateTab = (paneId: string, tabId: string) => {
    const leaf = findLeaf(root.value, paneId);
    if (!leaf) return;
    leaf.activeTabId = tabId;
    activePaneId.value = paneId;

    const tab = leaf.tabs.find((t) => t.id === tabId);
    if (!tab) return;
    // 记录该主机分组最近激活的标签，供标题栏主机标签切回时恢复
    lastHostTab.set(hostKeyOf(tab), { paneId, tabId });
    const session = useSessionStore();
    let hid: string | null = tab.hostId ?? null;
    if (!hid) {
      const s = session.sessions.find((x) => x.id === tab.sessionId);
      hid = s?.hostId ?? null;
    }
    session.selectedHostId = hid;
    session.selectedSessionId = tab.sessionId ?? null;
    // 点击 pane / 子标签属于显式切换，恢复主机列表高亮联动
    session.suppressHostListHighlight = false;
  };

  /**
   * 会话面板选中会话 → 打开/激活对应 tab：
   * - 已有该会话的 tab → 激活其 pane + tab（不重复开）
   * - 没有 → 在活动 pane 开新 tab；无活动 pane 时落到第一个 leaf；树为空则建根 leaf
   */
  const openSessionTab = (session: { id: string; name: string; hostId?: string } | null) => {
    if (!session) return;
    const existing = findTabBySession(root.value, session.id);
    if (existing) {
      // 已经是「活动 pane 的活动 tab」时无需再激活：主标签切换时 activateHost 已同步好选中态，
      // 这里若重复 activateTab 会把 suppressHostListHighlight 复位，导致主机列表又亮起来
      const leaf = findLeaf(root.value, existing.paneId);
      if (leaf?.activeTabId === existing.tab.id && activePaneId.value === existing.paneId) return;
      activateTab(existing.paneId, existing.tab.id);
      return;
    }
    const target =
      (activePaneId.value ? findLeaf(root.value, activePaneId.value) : null) ??
      firstLeaf(root.value);
    // 带上 hostId：标题栏主机标签分组无需等 session-list 事件即可归位
    const tab: TermTab = {
      id: nextId("tab"),
      title: session.name,
      sessionId: session.id,
      hostId: session.hostId,
    };
    if (target) {
      putTab(target.id, tab);
    } else {
      const leaf = makeLeaf([tab]);
      root.value = leaf;
      activePaneId.value = leaf.id;
    }
  };

  /**
   * 为主机分配下一个可复用的标签序号：
   * 扫描所有 pane 中属于该主机的 tab，已带「N. 」标题的序号视为占用，
   * 返回最小可用正整数。用户把 tab 改成不带序号的标题后，原序号自动释放，
   * 后续新建 / 复制的会话会优先复用它。
   */
  const allocHostTabNumber = (hostId: string): number => {
    const used = new Set<number>();
    const walk = (node: PaneNode | null) => {
      if (!node) return;
      if (node.kind === "leaf") {
        for (const t of node.tabs) {
          if (t.hostId !== hostId) continue;
          const m = /^(\d+)\.\s+/.exec(t.title);
          if (m) used.add(Number(m[1]));
        }
        return;
      }
      walk(node.children[0]);
      walk(node.children[1]);
    };
    walk(root.value);
    let n = 1;
    while (used.has(n)) n++;
    return n;
  };

  /**
   * 为主机开一个「新终端」：永远新建独立 tab（全局唯一 sessionId），**不复用**已有 tab。
   *
   * 与 `openSessionTab`（选中已有会话时切换，不新建）的区别：本函数用于双击/右键「打开」主机，
   * 语义是「再开一个终端」，因此同一主机可开多个（本地 cmd 双击多次 = 多个 cmd tab），
   * 行为向 SSH 主机一致（一个主机多个会话）。
   *
   * # 参数
   * - host：{ id, name, shell? }；shell 为 shell 种类（本地环境必有，SSH 占位主机暂无）。
   *
   * # 返回
   * 新 tab 的 sessionId（调用方据此同步会话面板选中态）。
   */
  const openTerminalForHost = (host: {
    id: string;
    name: string;
    shell?: string;
    ssh?: TermTab["ssh"];
    /** 本地 shell 起始目录（资源管理器右键打开目录时使用） */
    cwd?: string;
  }): string => {
    const sessionId = `term-${seq++}`;
    // 序号取该主机当前最小可用值：关闭后空出的号、改名后释放的号都会被复用
    const n = allocHostTabNumber(host.id);
    // 统一带序号标题：本地 shell 走 sessionName(=title)，SSH 走 ssh.displayName；两者用同一带编号
    // 标题，保证「连接」列表里本地/远程会话都显示一致的内容色序号（此前 SSH 会话名缺序号）。
    const title = `${n}. ${host.name}`;
    const tab: TermTab = {
      id: sessionId,
      title,
      sessionId,
      hostId: host.id,
      shell: host.shell,
      cwd: host.cwd,
      ssh: host.ssh ? { ...host.ssh, displayName: title } : host.ssh,
    };
    const target =
      (activePaneId.value ? findLeaf(root.value, activePaneId.value) : null) ??
      firstLeaf(root.value);
    if (target) {
      putTab(target.id, tab);
    } else {
      const leaf = makeLeaf([tab]);
      root.value = leaf;
      activePaneId.value = leaf.id;
    }
    return sessionId;
  };

  /** 群发视图 tab 的固定 id（全局唯一，树上只应存在一个） */
  const BROADCAST_TAB_ID = "broadcast-view";

  /**
   * 解析新建终端使用的 shell：配置值必须是本机已安装项，未安装时回退到 PowerShell →
   * CMD → 首个已安装项。不在这里回写配置（设置页 watch 会修正），只保证当前操作能启动。
   */
  const resolveDefaultShell = () => {
    const options = useSessionStore().localShells;
    const configured = useConfigStore().config.defaultShell;
    const hit = options.find((o) => o.id === configured);
    if (hit) return hit;
    return (
      options.find((o) => o.id === "powershell") ??
      options.find((o) => o.id === "cmd") ??
      options[0] ?? { id: "powershell", name: "PowerShell" }
    );
  };

  /** 在活动 pane 新建本地终端 tab（shell 取自设置项 defaultShell） */
  const openDefaultTerminal = (): string => {
    const shell = resolveDefaultShell();
    const hostId = `local-${shell.id}`;
    // 同主机（同 shell）再开终端时沿用本次运行期该主机最近一次目录：
    // 与「+」同一开关（newTabInheritCwd），关闭时不继承；取不到记录传 undefined 让后端用 shell 默认目录
    const inherited = useConfigStore().config.newTabInheritCwd ? getHostCwd(hostId) : null;
    return openTerminalForHost({
      id: hostId,
      name: shell.name,
      shell: shell.id,
      cwd: inherited ?? undefined,
    });
  };

  /** 智能新建终端（Alt+N / Ctrl+Shift+T）：当前有活动主机会话时，在该主机下再开一个会话
   *  （复用 sessionStore.openHostNewTab，SSH 参数构造 / 缺凭据引导 / 选中态联动均在其内完成）；
   *  没有任何主机连接（活动 tab 解析不出真实 hostId）时才回退到默认配置的本地终端。
   *  仅改快捷键入口语义；命令面板「新建终端」与空 pane 双击仍走 openDefaultTerminal 保持不变。 */
  const newTerminalSmart = (): string => {
    const hid = activeHostId.value;
    if (hid) {
      const store = useSessionStore();
      const host = store.allHosts.find((h) => h.id === hid);
      if (host) return store.openHostNewTab(host);
    }
    return openDefaultTerminal();
  };

  /** 资源管理器右键「用 MyTermBuddy 打开」：在活动 pane 新建本地 tab，并以指定目录为起始工作目录。
   *  shell 取设置项 defaultShell（与「新建终端」一致，避免两处默认值不一致）。 */
  const openDirectoryTab = (dir: string): string => {
    const shell = resolveDefaultShell();
    return openTerminalForHost({
      id: `local-${shell.id}`,
      name: shell.name,
      shell: shell.id,
      cwd: dir,
    });
  };

  /** 终端 tab 基础名（去掉标题里的「序号. 」前缀），复制时据此拼新序号 */
  const tabBaseName = (tab: TermTab): string =>
    tab.title.replace(/^\d+\.\s*/, "") || t("paneStore.defaultTabName");

  /**
   * 读取会话的当前工作目录，供新建子标签 / 双击 tab / 双击空白沿用目录使用（尽力而为）。
   * - unix 本地会话：shell 就是 PTY 子进程，现查 session_cwd（/proc/<pid>/cwd）即真值，
   *   优先于前端 cd 跟踪值（z / pushd / 脚本内 cd 也能反映）。
   * - Windows 本地 PEB 类 shell（cmd / PowerShell）：进程 cwd 随 cd 同步，现查 session_cwd；
   *   但最近一次有效 cd 跟踪值更晚时以跟踪值为准（alt-screen 期间进程 cwd 会停住，DEF-09）。
   * - Windows Git Bash / WSL、SSH：进程 cwd 不随 chdir 变化或不可查，用前端提交 cd 时记录的跟踪值。
   * - 以上都取不到：回退到源 tab 创建时目录（tab.cwd），不静默回家目录（DEF-09 / DEF-69）。
   * invoke 失败只 console.warn 不弹 toast：这是尽力而为的取值，不该打断新建交互。
   */
  const resolveLiveCwd = async (tab: TermTab): Promise<string> => {
    const sid = tab.sessionId ?? tab.id;
    const tracked = getSessionCwdInfo(sid);
    // SSH 远端目录无法现查（只能读跟踪值），单独短路
    if (tab.ssh) return tracked?.path ?? tab.cwd ?? "";
    try {
      const live = await invoke<string | null>("session_cwd", { sessionId: sid });
      if (live && live.trim()) {
        // unix：shell 就是 PTY 子进程，/proc/<pid>/cwd 即真实目录（z / pushd / 脚本内 cd 都能反映），
        // 比前端「提交 cd 时记录」更可信，直接采用
        if (!IS_WINDOWS) return live;
        // Windows：进程 cwd 只有 PEB 类 shell（cmd / PowerShell）随 cd 变化；
        // Git Bash / WSL 的进程 cwd 停在启动目录，仅在缺少跟踪值时兜底
        const peb = PEB_CWD_SHELLS.has(tab.shell ?? "");
        if ((peb || !tracked) && (!tracked || Date.now() - tracked.at > CWD_TRACK_STALE_MS)) return live;
        return tracked?.path ?? live;
      }
    } catch (err) {
      console.warn(`session_cwd failed for ${sid}, fallback to tracked cwd:`, err);
    }
    // 取不到「当前目录」时回退到源 tab 创建时目录，不再静默回家（DEF-09）
    return tracked?.path ?? tab.cwd ?? "";
  };

  /**
   * 复制 tab：以相同的 shell / SSH 连接参数 / 标签色新开一个后端会话，
   * 新 tab 紧挨原 tab 右侧插入并激活（与「新建终端」使用的独立 sessionId 语义一致）。
   * 群发视图 tab 无对应单会话，不支持复制，返回 null。
   *
   * # cwdOverride 起始目录覆写（可选）
   * - 省略：沿用源 tab 创建时记录的 cwd（右键「复制」等既有入口，行为不变）；
   * - 非空字符串：用该目录作为新会话起始目录（加号入口传入源会话的 live cwd）；
   * - null / 空串：不指定目录 → 新 tab.cwd 为 undefined → 后端用家目录（取不到源目录时的兜底）；
   *
   * # useDefaultTitle 标题口径（可选）
   * - false / 省略：沿用源 tab 标题基础名（右键「复制标签页」、双击空白的语义）；
   * - true：取主机默认名重新编号，不沿用源 tab 的自定义标题（加号新建子标签，只沿用目录）。
   */
  const duplicateTab = (
    paneId: string,
    tabId: string,
    cwdOverride?: string | null,
    useDefaultTitle = false,
  ): string | null => {
    const leaf = findLeaf(root.value, paneId);
    const tab = leaf?.tabs.find((t) => t.id === tabId);
    if (!leaf || !tab || tab.kind === "broadcast" || !tab.hostId) return null;
    const sessionId = `term-${seq++}`;
    // 复制同样走最小可用序号，避免关闭 2 后复制出 4 这类跳号
    const n = allocHostTabNumber(tab.hostId);
    // 加号新建只沿用目录、不沿用自定义名；主机已删除时取不到默认名，回退源标题基础名
    const hostName = useDefaultTitle
      ? useSessionStore().findHostById(tab.hostId)?.name
      : undefined;
    const title = `${n}. ${hostName || tabBaseName(tab)}`;
    const copy: TermTab = {
      id: sessionId,
      title,
      sessionId,
      hostId: tab.hostId,
      shell: tab.shell,
      // 未传覆写 → 沿用源 tab.cwd；传 ""/null → undefined（家目录）；否则用覆写值
      cwd: cwdOverride === undefined ? tab.cwd : cwdOverride || undefined,
      // SSH 会话需深拷贝并刷新展示名（密码/密钥参数原样沿用，仅本次连接使用）
      ssh: tab.ssh ? { ...tab.ssh, displayName: title } : undefined,
      // 标签色属于用户给这个标签做的标记，复制标签页时一并沿用
      tagColor: tab.tagColor,
    };
    leaf.tabs.splice(leaf.tabs.indexOf(tab) + 1, 0, copy);
    // 复用 activateTab：同时联动左侧主机的选中高亮与会话选中态
    activateTab(paneId, copy.id);
    return sessionId;
  };

  /** 打开/激活「命令群发」视图 tab：在活动 leaf 新建一个 broadcast 类型 tab 并激活，
   * 已有则直接激活。原有终端 tab 不受影响——群发不再覆盖整个主区，用户仍可随时切回先前打开的 tab。 */
  const openBroadcastTab = () => {
    // 用容器对象持有结果：闭包内捕获的 `let` 在外部 if 处会被 TS 收窄成 never，容器属性可规避
    const slot: { v: { paneId: string; tab: TermTab } | null } = { v: null };
    const walk = (node: PaneNode | null) => {
      if (!node || slot.v) return;
      if (node.kind === "leaf") {
        const t = node.tabs.find((x) => x.kind === "broadcast");
        if (t) slot.v = { paneId: node.id, tab: t };
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(root.value);
    const count = useSessionStore().broadcastTargets.length;
    if (slot.v) {
      slot.v.tab.title = t("paneStore.broadcastTabTitle", { count });
      activateTab(slot.v.paneId, slot.v.tab.id);
      return;
    }
    const tab: TermTab = { id: BROADCAST_TAB_ID, title: t("paneStore.broadcastTabTitle", { count }), kind: "broadcast" };
    const target =
      (activePaneId.value ? findLeaf(root.value, activePaneId.value) : null) ?? firstLeaf(root.value);
    if (target) {
      putTab(target.id, tab);
      activateTab(target.id, tab.id);
    } else {
      const leaf = makeLeaf([tab]);
      root.value = leaf;
      activePaneId.value = leaf.id;
    }
  };

  /** 关闭群发视图 tab（目标全部取消勾选时调用），仅移除该视图 tab，不动任何终端 tab */
  const closeBroadcastTab = () => {
    const slot: { v: { paneId: string; tabId: string } | null } = { v: null };
    const walk = (node: PaneNode | null) => {
      if (!node || slot.v) return;
      if (node.kind === "leaf") {
        const t = node.tabs.find((x) => x.kind === "broadcast");
        if (t) slot.v = { paneId: node.id, tabId: t.id };
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(root.value);
    if (slot.v) closeTab(slot.v.paneId, slot.v.tabId);
  };

  /** 设置页 tab 的固定 id（全局唯一，树上只应存在一个） */
  const SETTINGS_TAB_ID = "settings-view";

  /**
   * 打开/激活「设置」tab：在活动 leaf 新建一个 settings 类型 tab 并激活，
   * 已存在（重复按 Ctrl+, / 点活动栏齿轮 / 命令中心入口）则直接激活，不重复开。
   * 设置页自身不带关闭按钮，关闭走标签栏的 × 或 Ctrl+W（见 PaneView / closeActiveTab）。
   */
  const openSettingsTab = () => {
    const slot: { v: { paneId: string; tabId: string } | null } = { v: null };
    const walk = (node: PaneNode | null) => {
      if (!node || slot.v) return;
      if (node.kind === "leaf") {
        const t = node.tabs.find((x) => x.kind === "settings");
        if (t) slot.v = { paneId: node.id, tabId: t.id };
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(root.value);
    if (slot.v) {
      activateTab(slot.v.paneId, slot.v.tabId);
      return;
    }
    const tab: TermTab = {
      id: SETTINGS_TAB_ID,
      title: t("settings.title"),
      kind: "settings",
    };
    const target =
      (activePaneId.value ? findLeaf(root.value, activePaneId.value) : null) ?? firstLeaf(root.value);
    if (target) {
      putTab(target.id, tab);
      activateTab(target.id, tab.id);
    } else {
      const leaf = makeLeaf([tab]);
      root.value = leaf;
      activePaneId.value = leaf.id;
    }
  };

  /** 反馈页 tab 的固定 id（全局唯一，树上只应存在一个） */
  const FEEDBACK_TAB_ID = "feedback-view";

  /**
   * 打开/激活「反馈与建议」tab：与设置页同为主区页面型标签，
   * 已存在则直接激活，不重复开。
   */
  const openFeedbackTab = () => {
    const slot: { v: { paneId: string; tabId: string } | null } = { v: null };
    const walk = (node: PaneNode | null) => {
      if (!node || slot.v) return;
      if (node.kind === "leaf") {
        const t = node.tabs.find((x) => x.kind === "feedback");
        if (t) slot.v = { paneId: node.id, tabId: t.id };
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(root.value);
    if (slot.v) {
      activateTab(slot.v.paneId, slot.v.tabId);
      return;
    }
    const tab: TermTab = {
      id: FEEDBACK_TAB_ID,
      title: t("feedback.title"),
      kind: "feedback",
    };
    const target =
      (activePaneId.value ? findLeaf(root.value, activePaneId.value) : null) ?? firstLeaf(root.value);
    if (target) {
      putTab(target.id, tab);
      activateTab(target.id, tab.id);
    } else {
      const leaf = makeLeaf([tab]);
      root.value = leaf;
      activePaneId.value = leaf.id;
    }
  };

  /** 文件穿梭页 tab 的固定 id（全局唯一，树上只应存在一个） */
  const DIR_COMPARE_TAB_ID = "dir-compare-view";

  /**
   * 打开/激活「文件穿梭」tab：双栏对比与穿梭同步的主区页面型标签。
   * 已存在时只激活，避免重复开；复用设置/反馈页的建 tab 流程，不关联任何会话。
   */
  const openDirCompareTab = () => {
    const slot: { v: { paneId: string; tabId: string } | null } = { v: null };
    const walk = (node: PaneNode | null) => {
      if (!node || slot.v) return;
      if (node.kind === "leaf") {
        const t = node.tabs.find((x) => x.kind === "dir-compare");
        if (t) slot.v = { paneId: node.id, tabId: t.id };
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(root.value);
    if (slot.v) {
      activateTab(slot.v.paneId, slot.v.tabId);
      return;
    }
    const tab: TermTab = {
      id: DIR_COMPARE_TAB_ID,
      title: t("panel.dir-compare.title"),
      kind: "dir-compare",
    };
    const target =
      (activePaneId.value ? findLeaf(root.value, activePaneId.value) : null) ?? firstLeaf(root.value);
    if (target) {
      putTab(target.id, tab);
      activateTab(target.id, tab.id);
    } else {
      const leaf = makeLeaf([tab]);
      root.value = leaf;
      activePaneId.value = leaf.id;
    }
  };

  /** 当前活动会话 id（活动 pane 的选中 tab；无活动 pane 时取首个 leaf 的选中 tab），快速命令发送目标用 */
  const activeSessionId = computed<string | null>(() => {
    const leaf = activePaneId.value ? findLeaf(root.value, activePaneId.value) : firstLeaf(root.value);
    const tab = leaf?.tabs.find((t) => t.id === leaf.activeTabId) ?? leaf?.tabs[0];
    return tab?.sessionId ?? null;
  });

  /** 当前活动 tab 的标题（如 "1. WSL"），快速命令发送提示展示「发到哪个终端」，避免发错终端却显示"已发送" */
  const activeTabTitle = computed<string | null>(() => {
    const leaf = activePaneId.value ? findLeaf(root.value, activePaneId.value) : firstLeaf(root.value);
    const tab = leaf?.tabs.find((t) => t.id === leaf.activeTabId) ?? leaf?.tabs[0];
    return tab?.title ?? null;
  });

  /** 当前活动 tab 的类型（terminal / broadcast / settings）：外部据此判断主区当前展示内容，
   *  如设置 tab 激活时全局快捷键不再进入 AI 模式。 */
  const activeTabKind = computed<TermTab["kind"]>(() => {
    const leaf = activePaneId.value ? findLeaf(root.value, activePaneId.value) : firstLeaf(root.value);
    const tab = leaf?.tabs.find((t) => t.id === leaf.activeTabId) ?? leaf?.tabs[0];
    return tab?.kind ?? "terminal";
  });

  /** 当前激活的 tab 是否为「群发」视图 tab：底部群发输入框仅在此为 true 时显示，
   *  使发送窗口跟随群发 tab（切走即隐藏，切回即显示）。 */
  const activeTabIsBroadcast = computed(() => activeTabKind.value === "broadcast");

  /** 关闭 tab：从 leaf 移除；空 leaf 收缩树；活动 pane 失效时回退到第一个 leaf。
   *  关闭「群发」视图 tab 时同步清空群发勾选（终止当前群发操作）；
   *  终端 tab 关闭默认同步清理固定快照（等同一个 tab 被用户主动关闭）；
   *  `clearPin=false` 仅供会话被动结束（后端 session-ended）调用——此时应保留快照供启动恢复，
   *  否则应用退出时后端会话终止会连带清掉收藏。 */
  const closeTab = (paneId: string, tabId: string, clearPin = true) => {
    const leaf = findLeaf(root.value, paneId);
    if (!leaf) return;
    const idx = leaf.tabs.findIndex((t) => t.id === tabId);
    if (idx === -1) return;
    const tab = leaf.tabs[idx];
    const wasActiveTabInActivePane = leaf.activeTabId === tabId && activePaneId.value === paneId;
    leaf.tabs.splice(idx, 1);
    fixActiveTab(leaf, tabId);
    if (tab?.kind === "broadcast") {
      useSessionStore().clearBroadcastTargets();
    } else if (
      clearPin &&
      tab?.kind !== "settings" &&
      tab?.kind !== "feedback" &&
      tab?.kind !== "dir-compare" &&
      tab?.kind !== "welcome"
    ) {
      // 主动关闭终端 tab → 同步清理固定（会话 id：本地 = tab.id，SSH = tab.sessionId）
      // 设置/反馈/欢迎 tab 无对应会话，不清任何固定快照
      usePinnedStore().onTabClosed(tab?.sessionId ?? tabId);
    }
    if (!leaf.tabs.length) {
      root.value = removeLeaf(root.value, paneId);
      if (activePaneId.value === paneId) activePaneId.value = firstLeaf(root.value)?.id ?? null;
      // 关掉最后一个 tab（整棵树空了）：用欢迎标签补位，主区不留白
      if (!root.value) ensureWelcomeTab();
    }
    if (wasActiveTabInActivePane) syncActiveSelection();
  };

  /** 树中是否存在除「欢迎」占位以外的 tab（会话 / 群发 / 设置 / 反馈） */
  const hasRealTabs = (node: PaneNode | null = root.value): boolean => {
    if (!node) return false;
    if (node.kind === "leaf") return node.tabs.some((t) => t.kind !== "welcome");
    return hasRealTabs(node.children[0]) || hasRealTabs(node.children[1]);
  };

  /**
   * 启动占位：当前没有任何真实 tab 时打开一个「欢迎」标签（类似浏览器的新标签页）。
   * 之后打开连接落到同一 pane 时由 putTab 直接顶替；有固定会话恢复时不会走到这里。
   */
  const ensureWelcomeTab = () => {
    if (hasRealTabs()) return;
    const tab: TermTab = { id: nextId("tab"), title: t("welcome.tabTitle"), kind: "welcome" };
    const leaf = root.value ? firstLeaf(root.value) : null;
    if (leaf) {
      if (leaf.tabs.some((x) => x.kind === "welcome")) return;
      leaf.tabs.push(tab);
      leaf.activeTabId = tab.id;
      activePaneId.value = leaf.id;
      return;
    }
    const created = makeLeaf([tab]);
    root.value = created;
    activePaneId.value = created.id;
  };

  /**
   * 子标签切换：在「当前主机」的标签内前进 / 后退一位，末尾与开头循环相连。
   *
   * 范围只限当前主机：pane 内二级标签栏展示的也是该主机的会话，两者语义必须一致；
   * 跨主机切换由主标签快捷键（nextMainTab / prevMainTab）负责，键位不同、职责不重叠。
   * 分屏后同主机的会话可能分布在不同 pane，因此按 pane 树视觉顺序（DFS，左→右、上→下）展平；
   * 当前主机只有一个标签时不做任何事（守住了跨主机语义，避免看起来像主标签切换）。
   * 定位当前 tab 用 activePaneId + activeTabId（而非 sessionId，broadcast tab 无 sessionId）；
   * 找不到锚点（如刚关掉最后一个 tab）时退到序列首项 / 末项，仍可用。
   */
  const stepTab = (delta: 1 | -1) => {
    const group = hostTabGroups.value.find((g) => g.key === activeHostKey.value);
    const flat: { paneId: string; tabId: string }[] = group
      ? group.tabs.map(({ paneId, tab }) => ({ paneId, tabId: tab.id }))
      : [];
    if (flat.length <= 1) return; // 当前主机只有一个标签时无可切换
    const activeLeaf = collectLeaves(root.value).find((l) => l.id === activePaneId.value);
    const cur = flat.findIndex(
      (item) => item.paneId === activePaneId.value && item.tabId === activeLeaf?.activeTabId,
    );
    // 找不到锚点（活动 pane 无 tab / 刚关闭）时：next 落到首项、prev 落到末项
    const base = cur < 0 ? (delta === 1 ? -1 : 0) : cur;
    const target = flat[(base + delta + flat.length) % flat.length];
    activateTab(target.paneId, target.tabId);
  };

  /** 当前主机的下一个子标签（组内末尾 → 组内开头） */
  const nextTab = () => stepTab(1);

  /** 当前主机的上一个子标签（组内开头 → 组内末个） */
  const prevTab = () => stepTab(-1);

  /**
   * 主标签（标题栏主机标签页）切换：按标题栏从左到右的分组顺序循环。
   * 与点击标题栏标签同一条路径（activateHost 会回到该主机最近激活的会话），
   * 只有一主机时不做任何事。
   */
  const stepHostTab = (delta: 1 | -1) => {
    const groups = hostTabGroups.value;
    if (groups.length <= 1) return;
    const cur = groups.findIndex((g) => g.key === activeHostKey.value);
    // 找不到锚点（活动标签刚被关闭等）时：next 落到首组、prev 落到末组
    const base = cur < 0 ? (delta === 1 ? -1 : 0) : cur;
    activateHost(groups[(base + delta + groups.length) % groups.length].key);
  };

  /** 下一个主标签（标题栏 → 右侧主机；末尾 → 开头） */
  const nextMainTab = () => stepHostTab(1);

  /** 上一个主标签（标题栏 → 左侧主机；开头 → 末尾） */
  const prevMainTab = () => stepHostTab(-1);

  /** 关闭活动 pane 的活动 tab（Alt+Q / Ctrl+W 等全局快捷键入口）。
   *  必须与主区 × 按钮走同一条清理链路：同步关闭后端会话并传 hostId，
   *  否则 SSH 连接中关闭时后端状态留在 connecting，连接列表会残留空主机节点。 */
  const closeActiveTab = () => {
    const leaf = activePaneId.value ? findLeaf(root.value, activePaneId.value) : null;
    if (!leaf || !leaf.activeTabId) return;
    const tab = leaf.tabs.find((t) => t.id === leaf.activeTabId);
    if (!tab) return;
    closeTab(leaf.id, tab.id);
    if ((tab.kind ?? "terminal") === "terminal" && tab.sessionId) {
      invoke("close_session", { sessionId: tab.sessionId, hostId: tab.hostId }).catch((e) =>
        console.warn(`close_session failed for ${tab.sessionId}:`, e),
      );
    }
  };

  /**
   * 重命名 tab：遍历整棵树定位 tab 并改标题。主区 tab 与左侧「会话」列表（shell 主机动态读取
   * 此标题）共用同一字段，故改名一处即两处联动。
   * 定位同时匹配 tab.id 与 sessionId：主区右键改名传 tab.id，而连接列表改名按 sessionId 调用
   * （renameSession），两类 tab 的 id 与 sessionId 未必相同（openSessionTab 创建的 tab 二者不同），
   * 只认 tab.id 会导致后者改不到标题、连接列表仍显示旧名。
   * 改名后派发 SESSION_META_EVENT：固定快照等订阅方据此实时同步（事件驱动，不再靠周期扫描）。
   */
  const renameTab = (tabId: string, name: string) => {
    const walk = (node: PaneNode | null): boolean => {
      if (!node) return false;
      if (node.kind === "leaf") {
        const t = node.tabs.find((x) => x.id === tabId || x.sessionId === tabId);
        if (t) {
          t.title = name;
          emitSessionMeta({ sessionId: t.sessionId ?? t.id, title: name });
          return true;
        }
        return false;
      }
      return walk(node.children[0]) || walk(node.children[1]);
    };
    walk(root.value);
  };

  /**
   * 设置/清除单个 tab 的标签颜色（hex；null = 恢复默认）。与 renameTab 一样遍历整棵树
   * 就地 mutate，分屏/拖动复用同一个 tab 对象，颜色因此天然跟着 tab 走。
   * 颜色只存在于内存中的 pane 树：tab 本身不持久化，重启后标签会重新创建，无需落盘。
   */
  const setTabColor = (tabId: string, color: string | null) => {
    const walk = (node: PaneNode | null): boolean => {
      if (!node) return false;
      if (node.kind === "leaf") {
        const t = node.tabs.find((x) => x.id === tabId);
        if (t) {
          if (color) t.tagColor = color;
          else delete t.tagColor;
          return true;
        }
        return false;
      }
      return walk(node.children[0]) || walk(node.children[1]);
    };
    walk(root.value);
  };

  /**
   * 同步已开终端 tab 的 SSH 连接配置（编辑主机后调用）：按 hostId 找到所有 tab，
   * 更新其 ssh 字段（密码/地址/用户/端口/显示名），并刷新 title 显示名（保留编号前缀）。
   * 已建立的 PTY 连接不自动重连，下次「打开」该主机会用新参数建连。
   */
  const updateHostConnection = (
    hostId: string,
    patch: {
      name?: string;
      address?: string;
      user?: string;
      password?: string;
      port?: number;
      keyId?: string;
      credentialId?: string;
      keyData?: string;
      keyPassphrase?: string;
      x11Forwarding?: boolean;
      x11Display?: string;
      x11Cookie?: string;
    },
  ) => {
    const walk = (node: PaneNode | null): void => {
      if (!node) return;
      if (node.kind === "leaf") {
        for (const t of node.tabs) {
          if (t.hostId !== hostId) continue;
          if (t.ssh) {
            if (patch.address !== undefined) t.ssh.host = patch.address;
            if (patch.user !== undefined) t.ssh.user = patch.user;
            if (patch.password !== undefined) t.ssh.password = patch.password;
            if (patch.port !== undefined) t.ssh.port = patch.port;
            if (patch.name !== undefined) t.ssh.displayName = patch.name;
            if (patch.keyId !== undefined) t.ssh.keyId = patch.keyId;
            if (patch.credentialId !== undefined) t.ssh.credentialId = patch.credentialId;
            if (patch.keyData !== undefined) t.ssh.keyData = patch.keyData;
            if (patch.keyPassphrase !== undefined) t.ssh.keyPassphrase = patch.keyPassphrase;
            if (patch.x11Forwarding !== undefined) t.ssh.x11Forwarding = patch.x11Forwarding;
            if (patch.x11Display !== undefined) t.ssh.x11Display = patch.x11Display;
            if (patch.x11Cookie !== undefined) t.ssh.x11Cookie = patch.x11Cookie;
          }
          if (patch.name !== undefined) {
            const prefix = t.title.includes(". ") ? t.title.split(". ")[0] : "";
            t.title = prefix ? `${prefix}. ${patch.name}` : patch.name;
          }
        }
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(root.value);
  };

  /**
   * 关闭某主机下所有已开终端 tab（删除主机时调用，清理其运行中的会话视图）。
   * 先整树收集 (paneId, tabId) 再逐个 closeTab：closeTab 会就地 splice，
   * 同 leaf 的多个 tab 按收集顺序逐个关，直到最后一个才收缩空 leaf，故不会漏关。
   */
  /**
   * 关闭某主机下所有已开终端 tab（删除主机时调用，清理其运行中会话视图）。
   * 先整树收集 (paneId, tabId) 再逐个 closeTab：closeTab 会就地 splice，
   * 同 leaf 的多个 tab 按收集顺序逐个关，直到最后一个才收缩空 leaf，故不会漏关。
   * 关 tab 后同步关闭后端 PTY 会话：只关前端 tab 会在 SessionRegistry 留下孤儿
   * term_task/PTY/子进程（× 按钮路径 closeTabAndSession 本就关闭，此处对齐）。
   */
  const closeHostTabs = (hostId: string) => {
    const hits: { paneId: string; tabId: string; sessionId?: string; kind?: TermTab["kind"] }[] = [];
    const walk = (node: PaneNode | null) => {
      if (!node) return;
      if (node.kind === "leaf") {
        for (const t of node.tabs)
          if (t.hostId === hostId)
            hits.push({ paneId: node.id, tabId: t.id, sessionId: t.sessionId, kind: t.kind });
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(root.value);
    for (const h of hits) closeTab(h.paneId, h.tabId);
    for (const h of hits) {
      // 群发视图 / 设置页 tab 无对应单会话；已关过的会话后端幂等（kill_then_remove 返回 false）
      if ((h.kind ?? "terminal") === "terminal" && h.sessionId) {
        invoke("close_session", { sessionId: h.sessionId, hostId }).catch((e) =>
          console.warn(`close_session failed for ${h.sessionId}:`, e),
        );
      }
    }
  };

  /**
   * 按「连接」id 关闭会话（侧栏连接树右键「关闭」）：
   * 本地 shell 会话的 id 是 tab.id，SSH/后端会话的 id 是 sessionId，统一按两者匹配主区 tab。
   * 找到 tab → closeTab + close_session（与 × 按钮路径一致）；找不到 → 直接关后端 PTY。
   */
  const closeSessionById = (id: string) => {
    const walk = (
      node: PaneNode | null,
    ): {
      paneId: string;
      tabId: string;
      sessionId?: string;
      hostId?: string;
      kind?: TermTab["kind"];
    } | null => {
      if (!node) return null;
      if (node.kind === "leaf") {
        const t = node.tabs.find((x) => x.id === id || x.sessionId === id);
        return t
          ? { paneId: node.id, tabId: t.id, sessionId: t.sessionId, hostId: t.hostId, kind: t.kind }
          : null;
      }
      return walk(node.children[0]) ?? walk(node.children[1]);
    };
    const hit = walk(root.value);
    if (!hit) {
      invoke("close_session", { sessionId: id, hostId: null }).catch((e) =>
        console.warn(`close_session failed for ${id}:`, e),
      );
      return;
    }
    closeTab(hit.paneId, hit.tabId);
    if ((hit.kind ?? "terminal") === "terminal" && hit.sessionId) {
      invoke("close_session", { sessionId: hit.sessionId, hostId: hit.hostId }).catch((e) =>
        console.warn(`close_session failed for ${hit.sessionId}:`, e),
      );
    }
  };

  /**
   * 标记 SSH 会话已断开（session-ended 事件、且对应 tab 带 ssh 参数时调用）：
   * tab 保留（展示冻结画面），连接树条目不清除；重新激活 tab 时由 TerminalCanvas
   * 自动调 rebindSession 重连。找不到 tab（用户已手动关过）时为 no-op。
   */
  const markSessionDisconnected = (sessionId: string) => {
    const hit = findTabBySession(root.value, sessionId);
    if (hit?.tab.ssh) hit.tab.disconnected = true;
  };

  /** 记录 SSH 连接失败原因（后端 ssh-connect-error 事件）：仅 SSH tab 生效。
   *  与 markSessionDisconnected 配合，在断开遮罩上展示具体原因。 */
  const setSshError = (sessionId: string, message: string) => {
    const hit = findTabBySession(root.value, sessionId);
    if (hit?.tab.ssh) hit.tab.sshError = message;
  };

  /**
   * SSH 断线重连：给原 tab 换绑一个全新 sessionId（旧会话后端注册表已清理），
   * 清除断开标记并返回新 id；TerminalCanvas 拿新 id 重新 create_ssh_session。
   * tab.id 不变 → PaneView 的 :key 不变 → TerminalCanvas 组件不重挂载，冻结画面保留。
   * 找不到 tab / 非 SSH tab 返回空串（调用方据此放弃重连）。
   */
  const rebindSession = (oldSessionId: string): string => {
    const hit = findTabBySession(root.value, oldSessionId);
    if (!hit?.tab.ssh) return "";
    const newId = `term-${seq++}`;
    hit.tab.sessionId = newId;
    hit.tab.disconnected = false;
    hit.tab.sshError = undefined;
    return newId;
  };

  /**
   * 右键 tab 拆分（分屏入口一）：把该 tab 移到原 pane 右侧（horizontal）或下侧（vertical）的新 pane。
   * 流程：先按目标 leaf 位置插入 split（新 leaf 持有该 tab），再从原 leaf 摘走 tab（空则收缩）。
   */
  const splitTab = (paneId: string, tabId: string, direction: PaneSplit["direction"]) => {
    const tree = root.value;
    const leaf = findLeaf(tree, paneId);
    const tab = leaf?.tabs.find((t) => t.id === tabId);
    if (!tree || !leaf || !tab) return;
    // 源 pane 只有一个 tab 时保留原 leaf 不摘 tab，否则 takeTab 会清空原 leaf 并收缩掉刚插入的 split
    const singleTab = leaf.tabs.length === 1;
    const newLeaf = makeLeaf(singleTab ? [] : [tab]);
    root.value = insertSplit(tree, paneId, direction, "after", newLeaf);
    if (singleTab) {
      activePaneId.value = paneId;
    } else {
      takeTab(paneId, tabId);
      activePaneId.value = newLeaf.id;
    }
  };

  /** 分割条拖拽 → 更新 split 占比（按 id 深度查找后就地 mutate，仅改一个数字） */
  const setSplitRatio = (splitId: string, ratio: number) => {
    const walk = (node: PaneNode | null): PaneSplit | null => {
      if (!node) return null;
      if (node.kind === "split") {
        if (node.id === splitId) return node;
        return walk(node.children[0]) ?? walk(node.children[1]);
      }
      return null;
    };
    const target = walk(root.value);
    if (target) {
      target.ratio = Math.max(RATIO_MIN, Math.min(RATIO_MAX, ratio));
    }
  };

  // --- tab 拖拽分屏（分屏入口二） ---

  /** tab dragstart：记录拖拽源（模块变量）+ 写入 dataTransfer（跨组件识别） */
  const beginTabDrag = (paneId: string, tabId: string, e: DragEvent) => {
    dragPayload = { paneId, tabId };
    e.dataTransfer?.setData(TAB_MIME, tabId);
    if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
  };

  /** tab dragend（drop 之外松手/取消）：清空拖拽源与放置指示 */
  const endTabDrag = () => {
    dragPayload = null;
    dropHint.value = null;
  };

  /**
   * pane dragover：计算落点区域并刷新放置指示。
   * 落点判定（相对 pane 显示区）：四边 25% 内为边缘分屏区，其余为中心移动区。
   */
  const dragOverPane = (paneId: string, e: DragEvent) => {
    if (!dragPayload || !e.dataTransfer?.types.includes(TAB_MIME)) return;
    e.preventDefault(); // 允许 drop
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const rx = (e.clientX - rect.left) / rect.width;
    const ry = (e.clientY - rect.top) / rect.height;
    let edge: DropEdge = "center";
    if (rx < EDGE_ZONE) edge = "left";
    else if (rx > 1 - EDGE_ZONE) edge = "right";
    else if (ry < EDGE_ZONE) edge = "top";
    else if (ry > 1 - EDGE_ZONE) edge = "bottom";
    dropHint.value = { paneId, edge };
  };

  /** pane 拖离（drop 之外离开）：只清自己 pane 的指示，避免拖到别的 pane 时闪烁 */
  const dragLeavePane = (paneId: string) => {
    if (dropHint.value?.paneId === paneId) dropHint.value = null;
  };

  /**
   * pane drop：按落点执行「中心=移动 tab 到该 pane」或「边缘=在该边缘分屏」。
   * 统一模式：新 leaf 持有 tab 先插入树，再从源 leaf 摘走（空则收缩）。
   */
  const dropOnPane = (targetPaneId: string) => {
    const payload = dragPayload;
    const edge = dropHint.value?.edge ?? "center";
    dropHint.value = null;
    if (!payload) return;
    const { paneId: fromPaneId, tabId } = payload;
    if (fromPaneId === targetPaneId && edge === "center") return; // 拖回原 pane 中心：无操作

    const tree = root.value;
    const leaf = findLeaf(tree, fromPaneId);
    const tab = leaf?.tabs.find((t) => t.id === tabId);
    if (!tree || !tab) return;

    if (edge === "center") {
      // 移动到目标 pane（不改变树形）
      putTab(targetPaneId, tab);
      takeTab(fromPaneId, tabId);
      return;
    }

    // 边缘分屏：top/bottom → vertical（上下），left/right → horizontal（左右）
    const direction: PaneSplit["direction"] =
      edge === "top" || edge === "bottom" ? "vertical" : "horizontal";
    const side: "before" | "after" = edge === "top" || edge === "left" ? "before" : "after";
    // 源 pane 只有一个 tab 时保留原 leaf 不摘 tab，避免空 leaf 被收缩导致分屏消失与终端重挂载
    const singleTab = findLeaf(tree, fromPaneId)?.tabs.length === 1;
    const newLeaf = makeLeaf(singleTab ? [] : [tab]);
    root.value = insertSplit(tree, targetPaneId, direction, side, newLeaf);
    if (singleTab) {
      activePaneId.value = fromPaneId;
    } else {
      takeTab(fromPaneId, tabId);
      activePaneId.value = newLeaf.id;
    }
  };

  /**
   * tab 落到另一个 tab 上（同 pane 的 TabBar 内）：重排顺序。
   * 仅处理「同 leaf 内」的重排；跨 pane 的 tab 移动仍由 pane 显示区 drop 负责。
   */
  const dropOnTab = (targetPaneId: string, targetTabId: string) => {
    const payload = dragPayload;
    if (!payload) return;
    const { paneId: fromPaneId, tabId: fromTabId } = payload;
    if (fromPaneId !== targetPaneId) {
      // 跨 pane 落到目标 tab 上：不吞掉 drop，按中心移动复用 pane 级 drop 逻辑
      dropHint.value = { paneId: targetPaneId, edge: "center" };
      dropOnPane(targetPaneId);
      dragPayload = null;
      return;
    }
    dragPayload = null;
    dropHint.value = null;
    const leaf = findLeaf(root.value, targetPaneId);
    if (!leaf) return;
    const fromIdx = leaf.tabs.findIndex((t) => t.id === fromTabId);
    const toIdx = leaf.tabs.findIndex((t) => t.id === targetTabId);
    if (fromIdx === -1 || toIdx === -1 || fromIdx === toIdx) return;
    const tabs = leaf.tabs.slice();
    const [moved] = tabs.splice(fromIdx, 1);
    tabs.splice(toIdx, 0, moved);
    leaf.tabs = tabs;
  };

  /**
   * 遍历整个 pane 树，收集所有已开 tab 及其所属 leaf（供搜索面板定位 sessionId/paneId/tabId）。
   * 群发视图 tab（kind==='broadcast'）无单会话，搜索时跳过。
   */
  const collectTabs = (): { paneId: string; tab: TermTab }[] => {
    const out: { paneId: string; tab: TermTab }[] = [];
    const walk = (n: PaneNode | null) => {
      if (!n) return;
      if (n.kind === "leaf") {
        for (const t of n.tabs) out.push({ paneId: n.id, tab: t });
      } else {
        walk(n.children[0]);
        walk(n.children[1]);
      }
    };
    walk(root.value);
    return out;
  };

  return {
    // state
    root,
    activePaneId,
    dropHint,
    hiddenHostTabs,
    // actions
    activatePane,
    toggleHostTabsHidden,
    activateTab,
    collectTabs,
    hostKeyOf,
    hostTabGroups,
    activeHostKey,
    activeHostId,
    activateHost,
    closeHostGroup,
    closeHostGroups,
    moveHostTab,
    openSessionTab,
    openTerminalForHost,
    openDirectoryTab,
    openDefaultTerminal,
    newTerminalSmart,
    duplicateTab,
    resolveLiveCwd,
    openBroadcastTab,
    closeBroadcastTab,
    openSettingsTab,
    openFeedbackTab,
    openDirCompareTab,
    closeTab,
    closeActiveTab,
    nextTab,
    prevTab,
    nextMainTab,
    prevMainTab,
    closeSessionById,
    markSessionDisconnected,
    ensureWelcomeTab,
    hasRealTabs,
    setSshError,
    rebindSession,
    renameTab,
    setTabColor,
    updateHostConnection,
    closeHostTabs,
    splitTab,
    setSplitRatio,
    beginTabDrag,
    endTabDrag,
    dragOverPane,
    dragLeavePane,
    dropOnPane,
    dropOnTab,
    activeSessionId,
    activeTabTitle,
    activeTabKind,
    activeTabIsBroadcast,
  };
});
