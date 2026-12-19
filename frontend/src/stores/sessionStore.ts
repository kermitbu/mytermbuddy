/**
 * Session Store —— 连接管理面板的数据（主机/会话以 Rust SessionManager 推送为准）
 *
 * 两段式结构（类 VSCode 资源管理器）：
 * - 主机分组（hostGroups）：所有管理的主机，按分组（环境）组织，像文件夹分组
 * - 已连接主机树（connectedHostList + hostSessions）：主机为父节点，展开即列出该主机
 *   下的会话子节点；原先平级的「已连接主机」与「连接」两段已整合为一棵可展开树
 *
 * 选中态：selectedHostId（树中选中的主机）、selectedSessionId（树中选中的会话）；
 *         selectedSession → 主窗体 MainArea 切到该会话。
 */
import { defineStore } from "pinia";
import { ref, computed, reactive } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { usePaneStore, type PaneNode, type TermTab } from "./paneStore";
import { t } from "../lib/i18n";

export interface Host {
  id: string;
  name: string;
  /** 用户备注（≤255 字符）：悬停主机项时以 tooltip 展示；为空不显示 */
  remark?: string;
  connected: boolean;
  address?: string;
  user?: string;
  password?: string;
  port?: number;
  /** 本地 shell 种类（"powershell"/"cmd"/"gitbash"/"wsl" 等）；存在时点击直接开本地终端，不走 SSH 会话 */
  shell?: string;
  /** 连接状态（来自 Rust SessionManager）：connected/connecting/disconnected/preset */
  status?: string;
  /** 运行时标记：远程主机曾连上过，断线后仍留在连接树里显示红点（不持久化，重启后重置） */
  everConnected?: boolean;
  /** 活跃会话数（badge 显示，来自 Rust session-list 事件） */
  sessionCount?: number;
  /** 主机类型（local/ssh/preset），用于图标与分流 */
  hostType?: string;
  /** 所属分组路径（多级用 / 分隔），来自 Rust，前端据此渲染嵌套分组 */
  group?: string;
  /** 用户为连接挑选的图标 codepoint（Nerd Fonts nf-linux-* 等）；存在时覆盖默认 hostGlyph 逻辑 */
  icon?: number;
  /** 用户为连接图标挑选的颜色（十六进制，如 #89b4fa）；存在时侧栏/标签页图标用该色，否则沿用默认 */
  iconColor?: string;
  /** 认证方式：password=密码登录；key=引用密钥库密钥（keyId）；key_inline=内联私钥（keyData）；credential=引用凭据对（credentialId，明文密码只在后端加密存储） */
  authMethod?: "password" | "key" | "key_inline" | "credential";
  /** 密钥库中的密钥 id（authMethod=key 时使用） */
  keyId?: string;
  /** 凭据对 id（authMethod=credential 时使用；密码明文仅存后端加密 KV） */
  credentialId?: string;
  /** 内联私钥内容（authMethod=key_inline 时使用；经后端 secrets 加密落盘，前端仅编辑/连接时持有） */
  keyData?: string;
  /** 私钥/加密私钥的口令（可选） */
  keyPassphrase?: string;
  /** 是否对该 SSH 主机启用 X11 转发（仅 SSH 主机有效） */
  x11Forwarding?: boolean;
  /** 本地 X Server DISPLAY（如 127.0.0.1:0.0 / 127.0.0.1:6000），仅回环地址允许 */
  x11Display?: string;
  /** X11 认证 cookie（敏感，经 Rust 加密 KV 落盘，可空以适配禁用访问控制的 X Server） */
  x11Cookie?: string;
}

/** 数据库 hosts 表中的一条持久化配置；密码/私钥由 Rust 加密 KV 保存，host_list 时才合并进返回值 */
export interface HostRecord {
  hostId: string;
  name: string;
  remark: string;
  groupPath: string;
  hostType: string;
  address: string;
  port: number;
  username: string;
  authMethod: string;
  keyId: string;
  credentialId: string;
  icon: number | null;
  iconColor: string;
  password: string;
  keyData: string;
  keyPassphrase: string;
  x11Forwarding: boolean;
  x11Display: string;
  x11Cookie: string;
}

/** Rust SessionManager 推送的主机条目（字段名与 serde 序列化对齐） */
export interface RustHost {
  host_id: string;
  host_type: string;
  display_name: string;
  host_addr: string;
  status: string;
  session_count: number;
  last_connected_at: number | null;
  group: string;
}

/** Rust SessionManager 推送的会话条目 */
export interface RustSession {
  session_id: string;
  host_id: string;
  display_name: string;
  status: string;
  is_active: boolean;
  created_at: number;
  /** 会话字节流实际编码（如 UTF-8），由后端按 shell 种类/启动参数确定 */
  encoding: string;
  /** Windows 代码页编号；非 Windows 控制台会话为 0 */
  code_page: number;
}

/** `session-list` 事件 / `list_sessions` 命令完整载荷 */
export interface RustSessionList {
  hosts: RustHost[];
  sessions: RustSession[];
}

/** 群发目标条目（弹窗选择后生成，驱动 BroadcastView 网格与 broadcastCommand）。
 *  所有目标均建独立 bc_ 会话，不与主区已开 tab 共用 PTY，避免两个不同尺寸画布争抢 resize
 *  导致输出错乱、空行随机。
 * - kind 'session'：来自主区已打开的终端 tab（复制其连接参数另建独立会话）
 * - kind 'host'：来自已管理主机（按其连接参数建独立会话） */
export interface BroadcastTarget {
  /** 唯一键（v-for / 去重）：session 取原 sessionId，host 取 `host:<hostId>` */
  key: string;
  kind: "session" | "host";
  /** 展示名（会话标题或主机名） */
  label: string;
  /** 独立群发会话 id（bc_ 前缀，由 close_broadcast 统一回收） */
  sessionId: string;
  /** 归属主机 id（透传 create_session / create_ssh_session） */
  hostId?: string;
  /** shell 种类（本地会话透传 create_session 启动正确 shell） */
  shell?: string;
  /** 本地 shell 起始工作目录（透传 create_session） */
  cwd?: string;
  /** SSH 连接信息：存在时 TerminalCanvas 调 create_ssh_session 建独立 SSH 会话 */
  ssh?: TermTab["ssh"];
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
  /** 字节流编码（来自 Rust session-list）；状态栏据此显示真实值 */
  encoding?: string;
  /** Windows 代码页编号（0 表示无代码页概念） */
  codePage?: number;
  /** 会话已断开（SSH 远程断线后 tab 保留、后端注册表已清理）：来自主区 tab 派生，
   *  连接树据此显示断开态样式；重连换绑新 sessionId 后走 Rust 正常列表，标记消失 */
  dead?: boolean;
}

/** 拖拽放置位置：into=嵌套进目标分组；before/after=作为目标节点的同级前/后插入 */
export type DropPosition = "into" | "before" | "after";

/**
 * 会话显示名（主区子标签与连接列表共用）：
 * 开启「主机子标签栏」时，自动生成的「序号. 主机名」去掉与父级重复的主机名，
 * 只保留「会话 N / 连接 N」；自定义改名或未开启时原样返回。
 * @param name 会话标题（tab.title / s.name）
 * @param hostName 所属主机名，用于判断原标题是否只是「序号. 主机名」
 * @param isSsh 是否 SSH 连接（决定前缀用「连接」还是「会话」）
 * @param hostSubTabs 是否开启主机子标签栏
 */
export const sessionTabLabel = (
  name: string,
  hostName: string | undefined,
  isSsh: boolean,
  hostSubTabs: boolean,
): string => {
  if (!hostSubTabs) return name;
  const m = /^(\d+)\.\s+(.+)$/.exec(name);
  // 仅改写「序号. 主机名」这种自动标题；改名后的自定义名称原样展示
  if (!m || !hostName || m[2] !== hostName) return name;
  return `${t(isSsh ? "sessionStore.tabLabel.connection" : "sessionStore.tabLabel.session")} ${m[1]}`;
};

/** 无分组主机的承载容器 id：name 为空、不渲染分组标题，仅作为根级主机列表 */
export const ROOT_GROUP_ID = "__root__";

/** 本地环境分组名（Rust 种子本地 shell 时的默认分组路径，禁止删除） */
export const LOCAL_ENV_GROUP = "本地环境";

/**
 * 分组显示名：本地环境分组名是与后端共用的标识值（用于等值比较与 protected 判定），
 * 不能直接翻译，因此只在展示层按当前语言替换。
 */
export const groupDisplayName = (name: string): string =>
  name === LOCAL_ENV_GROUP ? t("sessionStore.localEnvGroup") : name;

/** 主机备注长度上限（与后端 `hosts::validate` 的 255 字符校验一致） */
export const HOST_REMARK_MAX = 255;

/**
 * 备注归一化：去首尾空白，按 Unicode 码点截断到 255 字符（避免 slice 拆开代理对产生孤立半字符）；
 * 空串返回 undefined，表示该主机没有备注。
 */
export const clampHostRemark = (raw?: string): string | undefined => {
  const v = (raw ?? "").trim();
  return v ? Array.from(v).slice(0, HOST_REMARK_MAX).join("") : undefined;
};

export const useSessionStore = defineStore("session", () => {
  // --- state ---
  // 主区 pane 树（引入以按主机汇总已开终端；paneStore 不反向依赖本 store，无循环引用）
  const pane = usePaneStore();
  // 主机/会话列表以 Rust SessionManager 推送的真实数据为准（initSessionSync 拉取 + 订阅 session-list）；
  // 不预置占位假数据，避免会话面板出现无真实连接的伪主机。
  const hostGroups = ref<HostGroup[]>([]);
  const sessions = ref<Session[]>([]);
  const selectedHostId = ref<string | null>(null);
  const selectedSessionId = ref<string | null>(null);
  /**
   * 标题栏主机标签切换时置 true：连接列表照常跟随选中会话，
   * 但左侧「主机列表」不显示对应主机高亮。用户显式点击侧栏 / pane / 子标签时复位。
   */
  const suppressHostListHighlight = ref(false);

  // --- getters ---
  const allHosts = computed(() => hostGroups.value.flatMap((g) => g.hosts));
  /**
   * 本机已安装的 shell：后端 detect_local_shells 只把 available 的项 seed 成 local-* 主机，
   * 因此这里天然过滤掉未安装的 pwsh；WSL 各发行版也以 local-wsl-<发行版> 形式列入。
   * id 去掉 local- 前缀后可直接作为 defaultShell / create_session 的 shell 参数。
   */
  const localShells = computed(() =>
    allHosts.value
      .filter((h) => h.hostType === "local" && h.id.startsWith("local-"))
      .map((h) => ({ id: h.id.slice("local-".length), name: h.name })),
  );
  // 已连接主机（群发/SSH 目标用）：真实数据源下本地 shell 也视为已连接，纳入目标
  const connectedHosts = computed(() => allHosts.value.filter((h) => h.connected));
  /**
   * 「已连接主机树」的父节点列表：真实数据源下所有 connected 主机均列出
   * （本地 shell 始终可开终端，直接计入；预设/SSH 主机按 connected 标记显示）。
   * 每个节点展开后由 `hostSessions(host.id)` 提供会话子项；状态栏也用它统计数量。
   */
  const connectedHostList = computed<Host[]>(() => allHosts.value.filter((h) => h.connected));
  /**
   * 主区仍有打开标签的主机 id（含「连接中尚未注册」的会话）。
   * 连接树用它保留主机行：同一主机并发连接时关掉其中一个，后端会话数归零会先把主机
   * 置为 disconnected；若只按 connected / everConnected 过滤，另一个还在连接的会话会让
   * 整个主机从连接列表消失。以主区 tab 为准可保证「关一个会话只少一行会话」。
   */
  const hostIdsWithOpenTabs = computed<Set<string>>(() => {
    const ids = new Set<string>();
    const walk = (node: PaneNode | null) => {
      if (!node) return;
      if (node.kind === "leaf") {
        for (const t of node.tabs) {
          if (t.kind === "broadcast") continue;
          if (t.hostId) {
            ids.add(t.hostId);
            continue;
          }
          // 无 hostId 的旧标签（如从连接树打开的 SSH 会话）：按 sessionId 反查归属主机
          if (t.sessionId) {
            const hit = sessions.value.find((s) => s.id === t.sessionId);
            if (hit?.hostId) ids.add(hit.hostId);
          }
        }
        return;
      }
      walk(node.children[0]);
      walk(node.children[1]);
    };
    walk(pane.root);
    return ids;
  });
  /**
   * 连接树父节点：当前已连接主机 + 曾连上但已断开的远程主机（红点）+ 主区仍有打开标签的主机
   * （后者覆盖「连接中」这类后端尚未注册会话的过渡态）。与 connectedHostList 分开：
   * 后者供状态栏「已连接主机」计数，不能把断线/连接中算进去。
   * 用 everConnected 而非「所有 SSH 主机」，避免从未连过的配置也挤进连接列表。
   */
  const connectionTreeHosts = computed<Host[]>(() =>
    allHosts.value.filter(
      (h) =>
        h.connected ||
        hostIdsWithOpenTabs.value.has(h.id) ||
        // 断线保留只针对「还有会话/标签可重连」的主机：
        // 用户主动关闭最后一个 tab 后，会话已注销、hostSessions 为空，不再保留空主机节点；
        // 远程意外断线时 tab 仍保留为断开态，hostSessions 能查到它，红点节点继续显示。
        (h.everConnected === true &&
          !!h.address &&
          h.status === "disconnected" &&
          hostSessions(h.id).length > 0),
    ),
  );
  const selectedHost = computed(
    () => allHosts.value.find((h) => h.id === selectedHostId.value) ?? null,
  );
  /**
   * 指定主机的「会话」列表（可展开 tree 中主机节点的子项数据源，按 hostId 任意查询）。
   * - 本地 shell 主机（host.shell 存在）→ 动态取自主区已开终端 tab，按 hostId 汇总，
   *   因此一个主机可显示多个 cmd（双击多次 = 多个 tab），与 SSH 主机行为一致。
   * - 其余主机 → 沿用 Rust 推送的会话列表。
   */
  const hostSessions = (hostId: string): Session[] => {
    if (!hostId) return [];
    const host = allHosts.value.find((h) => h.id === hostId);
    if (host?.shell) {
      const out: Session[] = [];
      const walk = (node: PaneNode | null) => {
        if (!node) return;
        if (node.kind === "leaf") {
          for (const t of node.tabs) {
            if (t.hostId === hostId) out.push({ id: t.id, hostId, name: t.title });
          }
        } else {
          walk(node.children[0]);
          walk(node.children[1]);
        }
      };
      walk(pane.root);
      return out;
    }
    // SSH 主机：Rust 会话列表为主；已断开但 tab 保留的会话（远程断线，后端注册表已
    // 清理、session-list 不再包含）从主区 tab 派生补齐，保证连接列表不清除该连接，
    // 点击树中条目 → openSessionTab 激活既有 tab → 自动重连。与本地 shell 主机同机制。
    // 主区 tab 是标题的权威来源：用户改名后后端会话名不会回传，这里用同 sessionId 的
    // tab 标题覆盖显示名，保证连接列表与窗格子标签始终一致（也避免改名释放序号后出现重名）。
    const tabTitles = new Map<string, string>();
    const tabSessions: Session[] = [];
    const walk = (node: PaneNode | null) => {
      if (!node) return;
      if (node.kind === "leaf") {
        for (const t of node.tabs) {
          // 不能要求 t.ssh：从连接列表 / 命令中心按已有 sessionId 激活（openSessionTab）
          // 创建的 tab 不带 ssh 字段，若排除它们，标题就无法覆盖 Rust 推送的旧 display_name，
          // 连接列表会显示已关闭会话的旧名，点击却仍按 sessionId 跳到改名后的 tab。
          if (t.hostId !== hostId || !t.sessionId) continue;
          if (!tabTitles.has(t.sessionId)) tabTitles.set(t.sessionId, t.title);
          tabSessions.push({
            id: t.sessionId,
            hostId,
            name: t.title,
            dead: t.disconnected === true,
          });
        }
      } else {
        walk(node.children[0]);
        walk(node.children[1]);
      }
    };
    walk(pane.root);
    const live = sessions.value
      .filter((s) => s.hostId === hostId)
      .map((s) => {
        const title = tabTitles.get(s.id);
        return title ? { ...s, name: title } : s;
      });
    const seen = new Set(live.map((s) => s.id));
    const out = [...live];
    for (const t of tabSessions) {
      if (seen.has(t.id)) continue;
      seen.add(t.id);
      out.push(t);
    }
    return out;
  };
  /** 选中主机的会话列表：保留给 `selectedSession` / MainArea 联动，委托给通用查询 */
  const selectedHostSessions = computed<Session[]>(() =>
    hostSessions(selectedHostId.value ?? ""),
  );
  const selectedSession = computed(
    () => selectedHostSessions.value.find((s) => s.id === selectedSessionId.value) ?? null,
  );

  // --- actions ---
  const selectHost = (id: string) => {
    selectedHostId.value = id;
    // 显式选中主机（点击主机/会话、右键、pane 联动）恢复主机列表高亮
    suppressHostListHighlight.value = false;
  };
  /** 清空主机选中态（点击分组 / 空白处时调用），不影响当前会话与主区 */
  const clearHostSelection = () => {
    selectedHostId.value = null;
  };
  const selectSession = (id: string) => {
    selectedSessionId.value = id;
    const s = sessions.value.find((x) => x.id === id);
    if (s) selectedHostId.value = s.hostId;
  };
  /**
   * 重命名会话：shell 会话的标题权威来源是主区 tab（连接树子节点动态读取它），故优先改 tab 标题，
   * 改名即与左侧连接树、主区 tab 双向联动；静态 SSH 会话无 tab，则改静态会话列表。
   */
  const renameSession = (id: string, name: string) => {
    const trimmed = name.trim();
    if (!trimmed) return;
    pane.renameTab(id, trimmed);
    const s = sessions.value.find((x) => x.id === id);
    if (s) s.name = trimmed;
  };

  /**
   * 关闭指定「连接」（侧栏连接树右键「关闭」）：委托 paneStore 按 tab.id/sessionId 定位并关后端 PTY；
   * 静态会话列表（SSH）同步移除，避免等待后端推送期间残留。
   */
  const closeSession = (id: string) => {
    pane.closeSessionById(id);
    sessions.value = sessions.value.filter((s) => s.id !== id);
  };

  /** 编辑已存在主机的连接配置（IP/用户/密码/端口/分组/显示名）：更新前端 Host 对象，
   *  分组变化时移动并持久化；同步已开 tab 的 ssh/shell 配置（下次新建该主机终端用新参数，
   *  已建立连接不自动重连，符合终端工具常理）。密码留空则保留原值（编辑时不回显、不清空）。 */
  const editingHostId = ref<string | null>(null);
  const openEditHost = (h: Host) => {
    editingHostId.value = h.id;
    showNewHostDialog.value = true; // 编辑也从全局弹窗打开（弹窗已提升为 App 级组件，不依赖侧栏）
  };

  /**
   * 复制 SSH 主机：直接用源主机配置新增一条记录（新 id、名称加「副本」），不弹窗、不自动连接。
   * 凭据与 X11 配置一并复制，落库后立即可在分组树中看到；原主机不受影响。
   */
  const requestDuplicateHost = (h: Host) => {
    const used = new Set(allHosts.value.map((x) => x.name));
    const base = (h.name || t("sessionStore.defaultConnectionName")).slice(0, 240); // 留出「 - 副本N」后缀余量，后端名称上限 256
    let name = `${base}${t("sessionStore.duplicateSuffix")}`;
    let i = 2;
    while (used.has(name)) name = `${base}${t("sessionStore.duplicateSuffixN", { i: i++ })}`;
    createHost(
      {
        name,
        groupName: hostCurrentPath(h.id).join("/") || h.group || "",
        remark: h.remark,
        address: h.address,
        user: h.user,
        password: h.password,
        port: h.port,
        icon: h.icon,
        iconColor: h.iconColor,
        authMethod: h.authMethod,
        keyId: h.keyId,
        keyData: h.keyData,
        keyPassphrase: h.keyPassphrase,
        x11Forwarding: h.x11Forwarding,
        x11Display: h.x11Display,
        x11Cookie: h.x11Cookie,
      },
      false,
    );
  };

  /**
   * 删除连接：从分组树递归移除该主机、清选中/编辑态、关闭其所有已开终端 tab，
   * 并同步后端 remove_host（清注册表）。删除不可逆，调用方（右键菜单）应先确认。
   */
  const deleteHost = (id: string) => {
    const loc = findLocation(hostGroups.value, id);
    if (loc) loc.list.splice(loc.index, 1);
    if (selectedHostId.value === id) selectedHostId.value = null;
    if (editingHostId.value === id) {
      editingHostId.value = null;
      showNewHostDialog.value = false;
    }
    // 关闭该主机下所有已开终端 tab（清理运行中会话视图）
    pane.closeHostTabs(id);
    // 清掉引用该主机的本地静态会话（SSH 占位会话），避免孤儿项
    sessions.value = sessions.value.filter((s) => s.hostId !== id);
    // 同步后端注册表（失败仅告警，不阻断前端删除）
    invoke("remove_host", { hostId: id }).catch((e) => console.warn("remove_host failed:", e));
    // 同步删除数据库记录与加密凭据，避免重启后主机又出现
    invoke("host_remove", { hostId: id }).catch((e) => console.warn("host_remove failed:", e));
  };
  /**
   * 「添加主机」弹窗显隐（store 级布尔，由侧栏「主机列表」分区头的「添加主机」按钮打开）。
   * 弹窗 DOM 已提升为 App 级 NewHostDialog 组件（Teleport 到 body），故与侧栏是否可见无关；
   * requestCreateHost 仅置此布尔 + 清编辑态，调用方无需（也不应）联动侧栏显隐。
   */
  const showNewHostDialog = ref(false);
  const requestCreateHost = () => {
    editingHostId.value = null; // 确保是「新建」而非「编辑」残留态
    showNewHostDialog.value = true;
  };
  /**
   * 为主机打开一个新终端 tab（双击分组树主机 / 双击主区 tab 标题「再开一个」共用，单一来源）。
   * 关键：`Host` 不含 `ssh` 连接对象，必须显式构造 `ssh` 再传给 `openTerminalForHost`（见 TS 规约 §3.6）；
   * 直接透传 `Host` 会让 `tab.ssh` 为空、后端回退本地 shell（如 PowerShell）。SSH 主机构造 ssh 对象，本地主机传 shell。
   */
  /** 判断 SSH 主机是否缺少登录凭据（密码 / 密钥库引用 / 内联私钥 / 凭据对引用） */
  const hasCredential = (h: Host): boolean => {
    if (h.authMethod === "key") return !!h.keyId;
    if (h.authMethod === "key_inline") return !!(h.keyData && h.keyData.trim());
    if (h.authMethod === "credential") return !!h.credentialId;
    return !!(h.password && h.password.length > 0);
  };

  /** 连接时因缺少凭据而打开编辑弹窗；NewHostDialog 保存后据此自动继续连接 */
  const connectAfterHostEdit = ref(false);

  /**
   * 命令级连接失败的本地状态收敛（如凭据不存在、参数校验失败）。
   * 这类失败由 `create_ssh_session` 直接返回 Err，后端不会推 session-list，
   * 前端若不处理，连接树会一直停在「连接中」。这里把主机置回未连接，
   * 具体原因由调用方展示在终端断开遮罩上。
   */
  const markHostConnectFailed = (hostId: string) => {
    const walk = (groups: HostGroup[]): boolean => {
      for (const g of groups) {
        const h = g.hosts.find((x) => x.id === hostId);
        if (h) {
          h.status = "disconnected";
          h.connected = false;
          return true;
        }
        if (g.children?.length && walk(g.children)) return true;
      }
      return false;
    };
    walk(hostGroups.value);
  };

  const openHostNewTab = (h: Host): string => {
    // SSH 主机缺少凭据时先引导补全：打开编辑弹窗，保存后自动继续连接
    if (h.hostType === "ssh" && h.address && !hasCredential(h)) {
      editingHostId.value = h.id;
      connectAfterHostEdit.value = true;
      showNewHostDialog.value = true;
      return "";
    }
    const sid = pane.openTerminalForHost(
      h.hostType === "ssh" && h.address
        ? {
            id: h.id,
            name: h.name,
            ssh: { host: h.address.trim(), port: h.port || 22, user: (h.user || "").trim(), password: h.password || "", group: h.group ?? "", displayName: h.name, keyId: h.authMethod === "key" ? h.keyId : undefined, credentialId: h.credentialId, keyData: h.authMethod === "key_inline" ? h.keyData : undefined, keyPassphrase: h.keyPassphrase, x11Forwarding: h.x11Forwarding, x11Display: h.x11Display, x11Cookie: h.x11Cookie },
          }
        : { id: h.id, name: h.name, shell: h.shell },
    );
    selectHost(h.id);
    selectSession(sid);
    return sid;
  };
  const updateHost = (
    id: string,
    patch: {
      name: string;
      remark?: string;
      groupName: string;
      address?: string;
      user?: string;
      password?: string;
      port?: number;
      icon?: number;
      iconColor?: string;
      authMethod?: "password" | "key" | "key_inline" | "credential";
      keyId?: string;
      credentialId?: string;
      keyData?: string;
      keyPassphrase?: string;
      x11Forwarding?: boolean;
      x11Display?: string;
      /** cookie 留空表示沿用原值（敏感，不回填明文） */
      x11Cookie?: string;
    },
  ) => {
    const host = findHostById(id);
    if (!host) return;
    const name = patch.name.trim() || host.name;
    host.name = name;
    if (patch.remark !== undefined) host.remark = clampHostRemark(patch.remark);
    if (patch.address !== undefined) host.address = patch.address;
    if (patch.user !== undefined) host.user = patch.user;
    host.password = patch.password && patch.password.length ? patch.password : host.password;
    if (patch.port !== undefined) host.port = patch.port;
    if (patch.icon !== undefined) host.icon = patch.icon;
    if (patch.iconColor !== undefined) host.iconColor = patch.iconColor || undefined;
    if (patch.authMethod !== undefined) host.authMethod = patch.authMethod;
    if (patch.keyId !== undefined) host.keyId = patch.keyId;
    if (patch.credentialId !== undefined) host.credentialId = patch.credentialId;
    // 内联私钥 / 私钥口令不回填明文：编辑时传空串表示「沿用原值」，避免误清已保存凭据
    // （与 password / x11Cookie 同理）。否则 key_inline 主机编辑后私钥丢失、无法连接。
    host.keyData = patch.keyData && patch.keyData.length ? patch.keyData : host.keyData;
    host.keyPassphrase =
      patch.keyPassphrase && patch.keyPassphrase.length ? patch.keyPassphrase : host.keyPassphrase;
    if (patch.x11Forwarding !== undefined) host.x11Forwarding = patch.x11Forwarding;
    if (patch.x11Display !== undefined) host.x11Display = patch.x11Display;
    // cookie 留空沿用原值（编辑时不回填明文），避免误清已保存的 cookie
    host.x11Cookie = patch.x11Cookie && patch.x11Cookie.length ? patch.x11Cookie : host.x11Cookie;
    const newPath = (patch.groupName || "").split("/").map((s) => s.trim()).filter(Boolean);
    const oldPath = hostCurrentPath(id);
    const changed = newPath.length !== oldPath.length || newPath.some((s, i) => s !== oldPath[i]);
    if (changed) {
      moveHostToPath(host, newPath);
      setHostGroup(id, newPath.join("/"));
    }
    pane.updateHostConnection(id, {
      name,
      address: host.address,
      user: host.user,
      password: host.password,
      port: host.port,
      keyId: host.keyId,
      credentialId: host.credentialId,
      keyData: host.keyData,
      keyPassphrase: host.keyPassphrase,
      x11Forwarding: host.x11Forwarding,
      x11Display: host.x11Display,
      x11Cookie: host.x11Cookie,
    });
    // 以树中真实路径为准同步 Host.group，保证下次打开连接传给后端的 group 与数据库一致
    host.group = hostCurrentPath(id).join("/");
    saveHost(host);
  };

  /** 主机快速重命名（主机列表内联改名）：只改显示名，同步已开 tab 标题并落库；空名或未变化不写入 */
  const renameHost = (id: string, rawName: string) => {
    const host = findHostById(id);
    if (!host) return;
    const name = rawName.trim();
    if (!name || name === host.name) return;
    host.name = name;
    pane.updateHostConnection(id, { name });
    saveHost(host);
  };

  /** 无分组容器：不参与分组下拉与折叠状态，只承载根级主机；始终排在最前 */
  const ensureRootGroup = (): HostGroup => {
    const found = hostGroups.value.find((g) => g.id === ROOT_GROUP_ID);
    if (found) return found;
    const root: HostGroup = { id: ROOT_GROUP_ID, name: "", hosts: [] };
    hostGroups.value.unshift(root);
    return root;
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

  /**
   * 删除分组（含子分组）。组内有主机时由调用方选择：
   * - 默认：主机迁移到上一级分组（根级即「无分组」）；
   * - deleteHosts=true：连同主机及其已开终端一并删除。
   * 分组本身不落库，只由主机的 group 路径派生出树，迁移/删除主机后同步持久化即可。
   */
  const deleteGroup = (groupId: string, opts: { deleteHosts?: boolean } = {}) => {
    if (groupId === ROOT_GROUP_ID) return;
    type Found = { group: HostGroup; siblings: HostGroup[]; parent: HostGroup | null; parentPath: string };
    const find = (list: HostGroup[], id: string, parentPath: string, parent: HostGroup | null): Found | null => {
      for (const g of list) {
        if (g.id === id) return { group: g, siblings: list, parent, parentPath };
        const childPath = parentPath ? `${parentPath}/${g.name}` : g.name;
        const hit = g.children ? find(g.children, id, childPath, g) : null;
        if (hit) return hit;
      }
      return null;
    };
    const found = find(hostGroups.value, groupId, "", null);
    if (!found) return;
    const { group, siblings, parent, parentPath } = found;
    // 本地环境分组由本机 shell 自动生成，禁止删除
    if ((parentPath ? `${parentPath}/${group.name}` : group.name) === LOCAL_ENV_GROUP) return;
    // 收集子树内所有主机，再按调用方选择迁移或删除
    const hosts: Host[] = [];
    const collect = (node: HostGroup) => {
      hosts.push(...node.hosts);
      for (const c of node.children ?? []) collect(c);
    };
    collect(group);
    if (opts.deleteHosts) {
      // 连同主机删除：deleteHost 内部会关闭终端并同步 remove_host / host_remove
      for (const h of hosts) deleteHost(h.id);
    } else {
      const dest = parent ?? ensureRootGroup();
      const destPath = parent ? parentPath : "";
      for (const h of hosts) {
        h.group = destPath;
        dest.hosts.push(h);
        setHostGroup(h.id, destPath);
      }
    }
    group.hosts = [];
    const idx = siblings.indexOf(group);
    if (idx >= 0) siblings.splice(idx, 1);
  };

  /** 折叠所有分组（含递归子分组），供「折叠/展开所有」使用 */
  const collapseAllGroups = () => {
    const mark = (groups: HostGroup[]) => {
      for (const g of groups) {
        if (g.id === ROOT_GROUP_ID) continue;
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
        if (g.id === ROOT_GROUP_ID) continue;
        collapsedGroups[g.id] = false;
        if (g.children) mark(g.children);
      }
    };
    mark(hostGroups.value);
  };
  /** 树内所有分组是否都已折叠（含递归子分组），用于「折叠/展开所有」按钮状态 */
  const areAllGroupsCollapsed = (): boolean => {
    const real = (groups: HostGroup[]): HostGroup[] =>
      groups.filter((g) => g.id !== ROOT_GROUP_ID);
    const all = (groups: HostGroup[]): boolean =>
      real(groups).every(
        (g) => collapsedGroups[g.id] && (!g.children || all(g.children)),
      );
    return real(hostGroups.value).length > 0 && all(hostGroups.value);
  };

  /** 新建主机：已接入 Rust 真实 SSH 连接，默认视为已连接并自动产生一个默认会话。分组可填可选：填已有分组名归入、填新名新建分组。
   *  openTerminal=false 供「复制主机」使用：只保存配置，不自动发起真实连接。 */
  let hostSeq = 0;
  let sessionSeq = 0;
  const createHost = (
    payload: {
      name: string;
      remark?: string;
      groupName: string;
      address?: string;
      user?: string;
      password?: string;
      port?: number;
      icon?: number;
      iconColor?: string;
      authMethod?: "password" | "key" | "key_inline" | "credential";
      keyId?: string;
      credentialId?: string;
      keyData?: string;
      keyPassphrase?: string;
      x11Forwarding?: boolean;
      x11Display?: string;
      x11Cookie?: string;
    },
    openTerminal = true,
  ) => {
    // 带地址 = SSH 真实连接目标；无地址 = 本地预设主机
    const isSsh = !!(payload.address && payload.address.trim());
    const id = `h_${Date.now()}_${hostSeq++}`;
    const name =
      payload.name.trim() ||
      (isSsh ? `${payload.user}@${payload.address ?? ""}` : `host-${hostGroups.value.length + 1}`);
    const host: Host = {
      id,
      name,
      remark: clampHostRemark(payload.remark),
      connected: false,
      hostType: isSsh ? "ssh" : "local",
      address: payload.address,
      user: payload.user,
      password: payload.password,
      port: payload.port,
      icon: payload.icon,
      iconColor: payload.iconColor || undefined,
      status: isSsh ? "connecting" : undefined,
      authMethod: payload.authMethod,
      keyId: payload.keyId,
      credentialId: payload.credentialId,
      keyData: payload.keyData,
      keyPassphrase: payload.keyPassphrase,
      x11Forwarding: payload.x11Forwarding,
      x11Display: payload.x11Display,
      x11Cookie: payload.x11Cookie,
    };
    const groupName = payload.groupName.trim();
    // 分组留空 = 不建任何分组，主机直接放到根级；填了路径才逐级定位或新建
    const group = groupName ? ensureGroupPath(groupName) : ensureRootGroup();
    host.group = groupName;
    group.hosts.push(host);
    // 主机配置落库：重启后由 host_list 恢复，前端不再临时注入任何预设连接
    saveHost(host);
    selectedHostId.value = id;
    // 复制场景只保存配置：不建 tab、不发起连接，避免误连生产主机
    if (!openTerminal) return;
    if (isSsh) {
      // SSH：开终端 tab，TerminalCanvas 挂载时调 create_ssh_session 建立真实连接（幂等）；
      // 不预置假会话，会话由 Rust 连接成功后经 session-list 推送
      const sid = pane.openTerminalForHost({
        id,
        name,
        ssh: {
          host: payload.address ?? "",
          port: payload.port || 22,
          user: payload.user || "",
          password: payload.password || "",
          group: groupName,
          displayName: name,
          keyId: payload.keyId,
          credentialId: payload.credentialId,
          keyData: payload.keyData,
          keyPassphrase: payload.keyPassphrase,
          x11Forwarding: payload.x11Forwarding,
          x11Display: payload.x11Display,
          x11Cookie: payload.x11Cookie,
        },
      });
      selectedSessionId.value = sid;
    } else {
      // 本地预设：add_host 登记 + 开本地 tab（缺省 bash）
      const sid = pane.openTerminalForHost({ id, name, shell: "bash" });
      invoke("add_host", { hostId: id, name, group: groupName }).catch(
        (e) => console.warn("add_host failed:", e),
      );
      selectedSessionId.value = sid;
    }
  };

  /** Host（运行时状态）→ HostRecord（数据库记录），只带可持久化字段 */
  const toRecord = (h: Host, groupPath: string): HostRecord => ({
    hostId: h.id,
    name: h.name,
    remark: h.remark || "",
    groupPath,
    // 以「是否有地址」为准判定 SSH：session-list 推来的 host_type 可能是 unknown，
    // 存错会让重启后 openHostNewTab 回退到本地 shell
    hostType: h.address ? "ssh" : h.hostType === "preset" ? "preset" : "local",
    address: h.address || "",
    port: h.port || 22,
    username: h.user || "",
    authMethod: h.authMethod || "password",
    keyId: h.keyId || "",
    credentialId: h.credentialId || "",
    icon: h.icon ?? null,
    iconColor: h.iconColor || "",
    password: h.password || "",
    keyData: h.keyData || "",
    keyPassphrase: h.keyPassphrase || "",
    x11Forwarding: h.x11Forwarding || false,
    x11Display: h.x11Display || "",
    x11Cookie: h.x11Cookie || "",
  });

  /** HostRecord（数据库记录）→ Host（运行时状态）；连接状态随后由 session-list 事件补齐 */
  const fromRecord = (r: HostRecord): Host => ({
    id: r.hostId,
    name: r.name,
    remark: r.remark || undefined,
    connected: false,
    hostType: r.hostType || "ssh",
    address: r.address || undefined,
    user: r.username || undefined,
    password: r.password || undefined,
    port: r.port || 22,
    icon: r.icon ?? undefined,
    iconColor: r.iconColor || undefined,
    authMethod: (r.authMethod as Host["authMethod"]) || "password",
    keyId: r.keyId || undefined,
    credentialId: r.credentialId || undefined,
    keyData: r.keyData || undefined,
    keyPassphrase: r.keyPassphrase || undefined,
    x11Forwarding: r.x11Forwarding || false,
    x11Display: r.x11Display || undefined,
    x11Cookie: r.x11Cookie || undefined,
    group: r.groupPath,
    status: "disconnected",
  });

  /** 把一条主机配置写入数据库（新建 / 编辑后调用）；失败只告警，不撤销前端内存态 */
  const saveHost = (h: Host) => {
    const path = hostCurrentPath(h.id);
    const groupPath = path.length ? path.join("/") : h.group || "";
    invoke("host_save", { host: toRecord(h, groupPath) }).catch((e) =>
      console.warn("host_save failed:", e),
    );
  };

  /** 启动时从数据库加载主机清单：数据库是主机配置的唯一来源，
   *  session-list 只负责补连接状态，避免事件先到时把主机构造成缺凭据的占位条目 */
  const loadHostsFromDb = async () => {
    try {
      const records = await invoke<HostRecord[]>("host_list");
      for (const r of records) {
        if (findHostById(r.hostId)) continue;
        const path = (r.groupPath || "")
          .split("/")
          .map((s) => s.trim())
          .filter(Boolean);
        const group = path.length ? ensureGroupPath(path.join("/")) : ensureRootGroup();
        group.hosts.push(fromRecord(r));
      }
    } catch (e) {
      console.warn("host_list failed:", e);
    }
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

    /** 按 id 递归查找主机（编辑主机弹窗预填用） */
    const findHostById = (id: string): Host | null => {
      const walk = (groups: HostGroup[]): Host | null => {
        for (const g of groups) {
          const h = g.hosts.find((x) => x.id === id);
          if (h) return h;
          if (g.children) {
            const r = walk(g.children);
            if (r) return r;
          }
        }
        return null;
      };
      return walk(hostGroups.value);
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

  /** 拖到树空白区（根级）：分组提到根级末尾；主机变成无分组的根级主机。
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
    const root = ensureRootGroup();
    if (loc.parentGroup?.id === ROOT_GROUP_ID) {
      loc.list.splice(loc.index, 0, moved);
      return;
    }
    root.hosts.push(moved as Host);
    (moved as Host).group = "";
    setHostGroup((moved as Host).id, "");
  };

  /**
   * 本地环境分组名（Rust 种子本地 shell 时的默认分组路径）
   * 已提升为模块级常量 LOCAL_ENV_GROUP，供组件判断是否受保护
   */

  /**
   * 启动会话数据同步：先从主机库加载配置，再订阅 `session-list` 事件持续更新连接状态。
   * 主机配置以数据库为准；Rust SessionManager 只推送会话/状态，事件到达时按 id 合并
   * （更新状态、按 group 移动、补新增本地 shell 主机）。Tauri 未就绪时静默跳过，不阻塞面板渲染。
   */
  const initSessionSync = async () => {
    // 数据库主机先入树，后续事件只覆盖状态字段，不会把带凭据的配置降级成占位条目
    await loadHostsFromDb();
    try {
      // 先订阅再拉快照：后端在启动期可能有「后台深度检测」（Git Bash 非标路径 / WSL 发行版枚举）
      // 通过 session-list 事件补推，先建立监听可避免事件早于订阅而漏更新的竞态。
      const unlisten = await listen<RustSessionList>("session-list", (e) => {
        applySessionList(e.payload);
      });
      const list = await invoke<RustSessionList>("list_sessions");
      applySessionList(list);
      // 组件卸载保护：store 单例通常不卸载，但保留反注册能力避免潜在泄漏
      void unlisten;
    } catch (e) {
      console.warn("session-list sync failed:", e);
    }
  };

  /**
   * 把 Rust 推送的全量列表合并进前端分组树（按主机 id 对齐）：
   * - 已存在的主机：更新 connected/sessionCount/status；若 Rust 分组路径与当前位置不一致则移动到目标分组；
   * - Rust 中存在、树中不存在的主机（如新种子的本地 shell）：按 group 路径建组并加入；
   * - 树中存在、Rust 中不存在的主机（客户端手动预设，Rust 未掌握）：保留不动。
   * 同时用 Rust 会话列表覆盖 `sessions`（非 shell 主机的段3 取此；shell 主机段3 仍取主区 tab）。
   */
  const applySessionList = (list: RustSessionList) => {
    const remaining = new Map(list.hosts.map((h) => [h.host_id, h]));
    // 收集树中现有主机及其当前分组路径
    const cur: { host: Host; path: string[] }[] = [];
    const walk = (groups: HostGroup[], path: string[]) => {
      for (const g of groups) {
        // 无分组容器名为空，不参与路径拼接，根级主机的路径就是空数组
        const p = g.name ? [...path, g.name] : path;
        for (const h of g.hosts) cur.push({ host: h, path: p });
        if (g.children) walk(g.children, p);
      }
    };
    walk(hostGroups.value, []);
    for (const c of cur) {
      const rh = remaining.get(c.host.id);
      if (!rh) continue; // 客户端预设：Rust 不掌握，保留
      c.host.connected = rh.status !== "disconnected";
      c.host.sessionCount = rh.session_count;
      c.host.status = rh.status;
      c.host.hostType = rh.host_type;
      // 只有真正建立过会话（connected）才算「曾连上」，断线后仍留在连接树里标红。
      // 不能把 connecting 算进去：连接中关闭 tab 时后端尚未注册会话，若此时置位，
      // 后续 disconnected + 零会话会留下一个只有主机信息的空节点。
      // 以 host_addr 判定远程，不依赖后端可能返回 unknown 的 host_type。
      if (rh.status === "connected" && rh.host_addr) {
        c.host.everConnected = true;
      }
      // 后端 host_addr 形如 "ip:port"，必须拆出纯地址；否则二次打开会把 ":port" 当主机名 → os error 11001
      const ci = rh.host_addr.lastIndexOf(":");
      c.host.address = ci > 0 ? rh.host_addr.slice(0, ci) : rh.host_addr;
      if (ci > 0) {
        const p = Number(rh.host_addr.slice(ci + 1));
        if (p) c.host.port = p;
      }
      const target = rh.group ? rh.group.split("/").map((s) => s.trim()).filter(Boolean) : [];
      const same = target.length === c.path.length && target.every((s, i) => s === c.path[i]);
      if (!same) moveHostToPath(c.host, target);
      remaining.delete(c.host.id);
    }
    // 只补本地 shell 主机（由系统检测动态生成、不入库）；SSH 等受管主机一律从 SQLite 加载，
    // session-list 不再凭空创建缺凭据的条目
    for (const rh of remaining.values()) {
      if (rh.host_type !== "local") continue;
      const host: Host = {
        id: rh.host_id,
        name: rh.display_name,
        connected: rh.status !== "disconnected",
        sessionCount: rh.session_count,
        status: rh.status,
        hostType: rh.host_type,
        address: (() => { const i = rh.host_addr.lastIndexOf(":"); return i > 0 ? rh.host_addr.slice(0, i) : rh.host_addr; })(),
        port: (() => { const i = rh.host_addr.lastIndexOf(":"); const p = i > 0 ? Number(rh.host_addr.slice(i + 1)) : 0; return p || 22; })(),
        shell: rh.host_id.startsWith("local-") ? rh.host_id.slice("local-".length) : undefined,
        group: rh.group,
      };
      const path = rh.group ? rh.group.split("/").map((s) => s.trim()).filter(Boolean) : [];
      const g = path.length ? ensureGroupPath(path.join("/")) : ensureRootGroup();
      g.hosts.push(host);
    }
    // 会话列表覆盖（非 shell 主机段3 使用；shell 主机段3 由主区 tab 动态汇总）
    sessions.value = list.sessions.map((s) => ({
      id: s.session_id,
      hostId: s.host_id,
      name: s.display_name,
      encoding: s.encoding,
      codePage: s.code_page,
    }));
  };

  /** 计算主机当前所在分组的完整路径（组名数组，从根到父）；无分组容器名为空，不计入路径 */
  const hostCurrentPath = (id: string): string[] => {
    const chain: string[] = [];
    let p = parentGroupOf(id);
    while (p) {
      if (p.name) chain.unshift(p.name);
      const gp = parentGroupOf(p.id);
      if (!gp) break;
      p = gp;
    }
    return chain;
  };

  /** 把主机移动到目标分组路径；路径为空 = 无分组，放入根级容器 */
  const moveHostToPath = (host: Host, path: string[]) => {
    const loc = findLocation(hostGroups.value, host.id);
    if (!loc) return;
    loc.list.splice(loc.index, 1); // 先从原父分组移除
    const g = path.length ? ensureGroupPath(path.join("/")) : ensureRootGroup();
    g.hosts.push(host);
  };

  /** 分组变化（拖拽归类 / 编辑弹窗改分组）：同步 Rust 运行期状态与数据库分组路径 */
  const setHostGroup = (hostId: string, group: string) => {
    const host = findHostById(hostId);
    if (host) host.group = group;
    invoke("set_host_group", { hostId, group }).catch((e) => console.warn("set_host_group failed:", e));
    invoke("host_set_group", { hostId, group }).catch((e) => console.warn("host_set_group failed:", e));
  };

  // --- 命令群发（Rust broadcast_command 真实写入多 PTY） ---
  /** 群发目标列表（弹窗选择后整体写入；每个目标自带会话标识，可复用已开会话或新开 bc_ 会话） */
  const broadcastTargets = ref<BroadcastTarget[]>([]);
  /** 后端群发会话 id（create_broadcast 返回）；broadcast_command 按此 id 扇出，
   *  体现「群发 = 单一会话对象关联多个已连接主机」的数据模型 */
  const broadcastSessionId = ref<string>("");
  /** 群发目标选择弹窗显隐（全局，由顶部「会话」菜单触发，App.vue 挂载弹窗） */
  const showBroadcastDialog = ref(false);
  /** 弹窗确认后整体替换群发目标：先关旧群发（回收其独立 bc_ 会话，避免 PTY 泄漏），
   *  再在后端建新群发会话（记录成员）并开「群发」tab。空列表则关 tab（取消当前群发）。
   *  create_broadcast 失败仅记日志，仍按本地目标兜底。 */
  const setBroadcastTargets = async (targets: BroadcastTarget[]) => {
    // 目标整体替换：旧群发的 bc_ 会话必须显式回收，否则注册表堆积孤儿 PTY
    if (broadcastSessionId.value) {
      try {
        await invoke("close_broadcast", { broadcastId: broadcastSessionId.value });
      } catch (e) {
        console.warn("close_broadcast failed:", e);
      }
      broadcastSessionId.value = "";
    }
    broadcastTargets.value = targets;
    if (targets.length === 0) {
      pane.closeBroadcastTab();
      return;
    }
    try {
      broadcastSessionId.value = await invoke<string>("create_broadcast", {
        members: targets.map((t) => ({ hostId: t.hostId ?? "", sessionId: t.sessionId })),
      });
    } catch (e) {
      console.warn("create_broadcast failed:", e);
      broadcastSessionId.value = "";
    }
    pane.openBroadcastTab();
  };
  /** 清空所有群发目标（关闭「群发」视图 tab 时调用，终止当前群发操作并回收后端群发会话） */
  const clearBroadcastTargets = () => {
    if (broadcastTargets.value.length === 0) return;
    const id = broadcastSessionId.value;
    broadcastTargets.value = [];
    broadcastSessionId.value = "";
    pane.closeBroadcastTab();
    if (id) invoke("close_broadcast", { broadcastId: id }).catch((e) => console.warn("close_broadcast failed:", e));
  };
  /** 有效群发目标数（= 已选目标条数） */
  const broadcastTargetCount = computed(() => broadcastTargets.value.length);

  /**
   * 手动切换的显示编码（sessionId → 编码名，仅内存态）：
   * 状态栏「编码」菜单写入，展示时优先于后端推送的会话元数据。
   * 只影响之后的输出（后端原始字节未留存，历史画面无法重新解码）。
   */
  const encodingOverrides = ref<Record<string, string>>({});
  const setEncodingOverride = (sessionId: string, encoding: string) => {
    encodingOverrides.value = { ...encodingOverrides.value, [sessionId]: encoding };
  };
  /** 群发命令：把命令真实写入后端群发会话关联的全部目标 PTY（后端按 broadcast_id 扇出，
   *  所有目标均为独立 bc_ 会话），后端追加换行执行。返回后端实际送达数。 */
  const broadcastCommand = async (input: string): Promise<number> => {
    const text = input.trim();
    if (!text || !broadcastSessionId.value) return 0;
    return await invoke<number>("broadcast_command", {
      broadcastId: broadcastSessionId.value,
      input: text,
    });
  };

  return {
    hostGroups,
    sessions,
    selectedHostId,
    selectedSessionId,
    suppressHostListHighlight,
    allHosts,
    localShells,
    connectedHosts,
    connectedHostList,
    connectionTreeHosts,
    hostSessions,
    selectedHost,
    selectedHostSessions,
    selectedSession,
    selectHost,
    clearHostSelection,
    selectSession,
    renameSession,
    closeSession,
    createHost,
    findHostById,
    editingHostId,
    openEditHost,
    requestDuplicateHost,
    deleteHost,
    updateHost,
    renameHost,
    showNewHostDialog,
    connectAfterHostEdit,
    requestCreateHost,
    openHostNewTab,
    markHostConnectFailed,
    createGroup,
    deleteGroup,
    collapseAllGroups,
    expandAllGroups,
    areAllGroupsCollapsed,
    initSessionSync,
    setHostGroup,
    hostCurrentPath,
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
    broadcastTargets,
    broadcastSessionId,
    showBroadcastDialog,
    setBroadcastTargets,
    clearBroadcastTargets,
    broadcastTargetCount,
    broadcastCommand,
    encodingOverrides,
    setEncodingOverride,
  };
});
