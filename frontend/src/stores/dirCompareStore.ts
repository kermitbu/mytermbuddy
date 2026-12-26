/**
 * DirCompare Store —— 双栏文件穿梭/同步的状态与 IPC 封装。
 *
 * - 页面内支持多个子标签：每个子标签独立管理一对主机，拥有自己的左右端点、路径、
 *   目录条目、勾选、同步进入开关、传输进度与冲突决策；切换子标签不串状态。
 * - 左右两侧各自维护端点、当前路径、目录条目与加载状态：任一侧切换机器/进入目录
 *   只刷新本侧，不触碰另一侧；远端连接复用 sftp_prepare 建立的 ep_ 无 PTY 会话，
 *   列目录复用 sftp_list。
 * - 本机 Windows 的根用一个虚拟「我的电脑」展示（path 为空串），列表由 local_drives
 *   返回所有盘符，每个盘符就是一条可进入的路径；其它平台根目录为 `/`。
 * - 同步进入由面板层实现：一侧进入直接子目录时，按另一侧当前目录的同名子目录跟随。
 * - 穿梭传输统一交给后端 dir_compare_transfer_start：本机 tokio::fs 与远端 SFTP 在后端
 *   按 64KB 分块互传，字节不经过前端 IPC（也就没有 25MB 上限）；本 store 只收进度/冲突/
 *   完成/错误事件并按 transferId 派发给对应子标签，冲突决策通过
 *   dir_compare_transfer_resolve 下发。
 * - 不持有大数组深层响应式：子标签对象用 shallowReactive，条目列表整体替换；
 *   哈希并发与单侧列目录用各自子标签的 generation 丢弃过期结果。
 */
import { defineStore } from "pinia";
import { computed, ref, shallowReactive, shallowRef } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { t } from "../lib/i18n";

/** 隐藏文件开关的持久化键：左右各自独立，重启后保留用户上次的选择 */
const SHOW_HIDDEN_LEFT_KEY = "dirCompare.showHiddenLeft";
const SHOW_HIDDEN_RIGHT_KEY = "dirCompare.showHiddenRight";
const readShowHidden = (key: string): boolean => localStorage.getItem(key) === "1";

/** 穿梭过程中目标侧列表的刷新间隔（毫秒）：让新落盘条目及时出现，
 *  又不会把远端目标目录的 READDIR 打成高频轮询拖慢传输本身 */
const LIVE_REFRESH_INTERVAL_MS = 800;

/** 端点类型：本机或远端 */
export type CompareEndpointKind = "local" | "remote";

/** 左右栏标识 */
export type SideName = "left" | "right";

/** 远端主机候选（已打开的 SSH 会话或连接管理中的主机） */
export interface RemoteCandidate {
  key: string;
  kind: "session" | "host";
  label: string;
  hostId: string;
  sessionId?: string;
  connected: boolean;
  ssh?: {
    host: string;
    port: number;
    user: string;
    password?: string;
    group?: string;
    displayName?: string;
    keyId?: string;
    keyData?: string;
    keyPassphrase?: string;
    x11Forwarding?: boolean;
    x11Display?: string;
    x11Cookie?: string;
  };
  credentialId?: string;
}

/** 一个对比端点（由面板构造，SSH 主机候选已显式构造 ssh 对象） */
export interface CompareEndpoint {
  key: string;
  kind: CompareEndpointKind;
  label: string;
  candidate?: RemoteCandidate;
}

/** 单侧列表条目（左右两栏各自维护，互不混用） */
export interface SideEntry {
  /** 相对当前选择路径的相对路径：即条目名（同名目录同步按它匹配） */
  relPath: string;
  name: string;
  isDir: boolean;
  isSymlink: boolean;
  size: number;
  /** 该条目完整路径（浏览时即根路径 + 名称，日志/进入目录/穿梭直接用） */
  path: string;
  /** 是否隐藏条目（`.` 开头或 Windows 隐藏属性）：由后端判定，展示层据此过滤 */
  hidden: boolean;
}

/** 穿梭进度（完全由后端事件驱动） */
export interface CompareProgress {
  path: string;
  bytes: number;
  total: number;
  phase: string;
  files: number;
  /** 已原样重建的软链数：与 files 一起构成「已完成条目数」 */
  links: number;
  /** 当前处于传输中的条目数（后端并行 worker 活跃数） */
  active: number;
  /** 本批任务的条目总数（后端展开后确定），0 表示尚未确定 */
  totalFiles: number;
  /** 本批任务累计已写字节，用于折算实时速度 */
  moved: number;
  /** 已用时长（毫秒）：传输中由前端计时器每 500ms 刷新，完成后固定为总耗时 */
  elapsedMs: number;
}

/** 待用户决策的冲突 */
export interface PendingConflict {
  conflictId: number;
  path: string;
  srcSize: number;
  dstSize: number;
}

/** 一个文件穿梭子标签的完整状态 */
export interface DirCompareTab {
  id: string;
  leftKey: string;
  rightKey: string;
  leftPath: string;
  rightPath: string;
  /** 单侧目录条目：浏览模式为当前目录直接子项，对比模式为递归配对条目（仅本侧存在的条目） */
  leftEntries: SideEntry[];
  rightEntries: SideEntry[];
  leftLoading: boolean;
  rightLoading: boolean;
  /** 已就绪的远端 key → sessionId */
  prepared: Record<string, string>;
  connecting: string[];
  /** 同步进入：一侧进入子目录时，另一侧自动跟随进入同名子目录（每个子标签独立开关） */
  syncFollow: boolean;
  /** 是否显示隐藏文件：左右各自独立（每个子标签独立开关），切换时重新列目录生效；
   *  只影响列表展示，穿梭复制始终包含隐藏项 */
  showHiddenLeft: boolean;
  showHiddenRight: boolean;
  notice: string;
  progress: CompareProgress | null;
  transferring: boolean;
  /** 当前传输任务 id（与其它子标签隔离） */
  transferId: string;
  pendingConflict: PendingConflict | null;
  /** 每侧独立的选择集：左右同名条目互不影响 */
  selectedLeft: Set<string>;
  selectedRight: Set<string>;
}

/** 后端列目录条目字段（local_list 与 sftp_list 完全一致，均 snake_case） */
interface RawEntry {
  name: string;
  is_dir: boolean;
  is_symlink: boolean;
  size: number | null;
  hidden: boolean;
}

/** 后端 local_drives 返回条目 */
interface LocalDrive {
  name: string;
  path: string;
}

/** sftp_prepare 入参（与 Rust SftpEndpoint 字段严格对应） */
interface SftpEndpointPayload {
  sessionId?: string;
  hostId: string;
  displayName: string;
  host: string;
  port: number;
  user: string;
  password: string;
  credentialId?: string;
  publicKey?: { keyId?: string; keyData?: string; passphrase?: string };
}

/** 后端 DirCompareEndpoint 入参（字段 camelCase，与 Rust serde 严格对应） */
interface DirCompareEndpointPayload {
  kind: CompareEndpointKind;
  sessionId?: string;
  displayName: string;
}

/** 后端流式传输事件 payload */
interface TransferProgressPayload {
  transferId: string;
  path: string;
  bytes: number;
  total: number;
  phase: string;
  files: number;
  links: number;
  active: number;
  totalFiles: number;
  moved: number;
}
interface TransferConflictPayload {
  transferId: string;
  conflictId: number;
  path: string;
  srcSize: number;
  dstSize: number;
}
interface TransferDonePayload {
  transferId: string;
  cancelled: boolean;
  files: number;
  bytes: number;
  /** 原样重建的软链数：与 files 分开统计 */
  links: number;
  skipped: number;
}
interface TransferErrorPayload {
  transferId: string;
  message: string;
}

/** 冲突决策字符串（与 Rust TransferDecisionKind::parse 严格对应） */
export type DirCompareDecision = "overwrite" | "skip" | "overwrite_all" | "skip_all" | "cancel";

/** 当前前端运行平台是否为 Windows（本机虚拟「我的电脑」盘符列表只在 Windows 成立） */
const IS_WINDOWS = typeof navigator !== "undefined" && /win/i.test(navigator.platform);

/** 拼接「基础路径 + 相对路径」，两端统一用 `/`，Windows 下 Rust 的 Path 同样接受 */
const joinRel = (base: string, rel: string): string =>
  `${base.replace(/\/+$/, "")}/${rel.replace(/^\/+/, "")}`;

/** 规范化用户/侧栏传入的路径：Windows 本机统一 `/`，裸盘符 `C:` 补成 `C:/` */
const normalizePath = (endpoint: CompareEndpoint, raw: string): string => {
  let path = raw.trim();
  if (endpoint.kind === "local" && IS_WINDOWS) {
    path = path.replace(/\\/g, "/");
    if (/^[A-Za-z]:$/.test(path)) path += "/";
  }
  return path;
};

/** 端点选中的根路径：Windows 本机为虚拟「我的电脑」（空串，列出盘符），其它为 `/` */
const rootPathFor = (endpoint: CompareEndpoint): string =>
  endpoint.kind === "local" && IS_WINDOWS ? "" : "/";

/** 生成一次性传输 id（时间戳 + 随机段），避免并发任务撞名 */
const newTransferId = (): string =>
  `dc-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

/** 子标签内部运行时（不参与渲染：代数与提示计时器） */
interface TabRuntime {
  sideGeneration: Record<SideName, number>;
  /** 连接回收代数：释放在途时自增，用于丢弃“回收之后才连上”的临时连接 */
  releaseGeneration: number;
  noticeTimer: ReturnType<typeof setTimeout> | null;
  /** 传输耗时计时器与开始时刻：进度事件不一定每秒都来，靠定时器让「已用」持续走表 */
  elapsedTimer: ReturnType<typeof setInterval> | null;
  startedAt: number;
  /** 最近一次穿梭的落点（目标侧 / 端点 / 当时的目标路径）：
   *  传输过程中与结束后据此刷新目标侧列表，避免「复制成功但右栏还是旧内容」 */
  transferTarget: { side: SideName; endpoint: CompareEndpoint; path: string } | null;
  /** 传输中目标侧刷新的节流状态：在途定时器与上次实际刷新时刻 */
  liveRefreshTimer: ReturnType<typeof setTimeout> | null;
  lastLiveRefreshAt: number;
}

export const useDirCompareStore = defineStore("dirCompare", () => {
  // ===== 子标签 =====
  const tabs = shallowRef<DirCompareTab[]>([]);
  const activeTabId = ref<string>("");
  /** 子标签运行时状态（WeakMap 不参与 Vue 响应式，避免 generation 触发渲染） */
  const runtimes = new WeakMap<DirCompareTab, TabRuntime>();
  let tabSeq = 0;
  let unlisteners: UnlistenFn[] = [];
  let disposed = false;

  const runtimeOf = (tab: DirCompareTab): TabRuntime => {
    const existing = runtimes.get(tab);
    if (existing) return existing;
    const created: TabRuntime = {
      sideGeneration: { left: 0, right: 0 },
      releaseGeneration: 0,
      noticeTimer: null,
      elapsedTimer: null,
      startedAt: 0,
      transferTarget: null,
      liveRefreshTimer: null,
      lastLiveRefreshAt: 0,
    };
    runtimes.set(tab, created);
    return created;
  };

  /**
   * 新建子标签：浅响应式只为端点/路径/进度等顶层字段建立依赖，
   * 条目数组与选择集整体替换，避免对上千条条目做深层代理。
   */
  const createTab = (): DirCompareTab => {
    const tab = shallowReactive<DirCompareTab>({
      id: `dc-tab-${++tabSeq}`,
      leftKey: "",
      rightKey: "",
      leftPath: "",
      rightPath: "",
      leftEntries: [],
      rightEntries: [],
      leftLoading: false,
      rightLoading: false,
      prepared: {},
      connecting: [],
      syncFollow: false,
      showHiddenLeft: readShowHidden(SHOW_HIDDEN_LEFT_KEY),
      showHiddenRight: readShowHidden(SHOW_HIDDEN_RIGHT_KEY),
      notice: "",
      progress: null,
      transferring: false,
      transferId: "",
      pendingConflict: null,
      selectedLeft: new Set<string>(),
      selectedRight: new Set<string>(),
    });
    runtimeOf(tab);
    return tab;
  };

  const first = createTab();
  tabs.value = [first];
  activeTabId.value = first.id;

  /** 当前激活的子标签：始终至少存在一个（关闭最后一个时会补一个空白标签） */
  const activeTab = computed<DirCompareTab>(() => {
    return tabs.value.find((tab) => tab.id === activeTabId.value) ?? tabs.value[0];
  });

  const setActiveTab = (id: string) => {
    if (tabs.value.some((tab) => tab.id === id)) activeTabId.value = id;
  };

  const addTab = (): DirCompareTab => {
    const tab = createTab();
    tabs.value = [...tabs.value, tab];
    activeTabId.value = tab.id;
    return tab;
  };

  // ===== 提示与取消 =====

  /** 短暂提示，自动消失；失败类由调用方决定是否保持 */
  const setNotice = (tab: DirCompareTab, message: string, sticky = false) => {
    const runtime = runtimeOf(tab);
    tab.notice = message;
    if (runtime.noticeTimer !== null) clearTimeout(runtime.noticeTimer);
    runtime.noticeTimer = null;
    if (message && !sticky) {
      runtime.noticeTimer = setTimeout(() => {
        tab.notice = "";
        runtime.noticeTimer = null;
      }, 5000);
    }
  };

  // ===== 传输计时 =====

  /** 停止计时并返回本次耗时（毫秒）；重复调用幂等，未开始过则返回进度里的旧值 */
  const stopElapsed = (tab: DirCompareTab): number => {
    const runtime = runtimeOf(tab);
    if (runtime.elapsedTimer !== null) {
      clearInterval(runtime.elapsedTimer);
      runtime.elapsedTimer = null;
    }
    const elapsed = runtime.startedAt ? Date.now() - runtime.startedAt : 0;
    runtime.startedAt = 0;
    return elapsed || tab.progress?.elapsedMs || 0;
  };

  /**
   * 开始计时：每 500ms 把已用时长写回进度对象。
   * 进度事件只随数据块到来，列表/建目录阶段可能长时间没有事件，靠定时器让「已用」持续走表。
   */
  const startElapsed = (tab: DirCompareTab) => {
    const runtime = runtimeOf(tab);
    stopElapsed(tab);
    runtime.startedAt = Date.now();
    runtime.elapsedTimer = setInterval(() => {
      const progress = tab.progress;
      // 完成态由 onDone 固定总耗时，这里不再覆盖
      if (!progress || progress.phase === "done" || !runtime.startedAt) return;
      tab.progress = { ...progress, elapsedMs: Date.now() - runtime.startedAt };
    }, 500);
  };

  const entriesOf = (tab: DirCompareTab, side: SideName): SideEntry[] =>
    side === "left" ? tab.leftEntries : tab.rightEntries;
  const setEntriesOf = (tab: DirCompareTab, side: SideName, entries: SideEntry[]) => {
    if (side === "left") tab.leftEntries = entries;
    else tab.rightEntries = entries;
  };

  // ===== 选择集 =====

  const selectionOf = (tab: DirCompareTab, side: SideName): Set<string> =>
    side === "left" ? tab.selectedLeft : tab.selectedRight;

  const setSelectionOf = (tab: DirCompareTab, side: SideName, next: Set<string>) => {
    if (side === "left") tab.selectedLeft = next;
    else tab.selectedRight = next;
  };

  const toggleSelect = (tab: DirCompareTab, side: SideName, rel: string) => {
    const next = new Set(selectionOf(tab, side));
    if (next.has(rel)) next.delete(rel);
    else next.add(rel);
    setSelectionOf(tab, side, next);
  };

  const selectAll = (tab: DirCompareTab, side: SideName, entries: SideEntry[]) => {
    const next = new Set(selectionOf(tab, side));
    for (const entry of entries) next.add(entry.relPath);
    setSelectionOf(tab, side, next);
  };

  /** 清空指定侧选择；不传 side 时两侧都清空 */
  const clearSelection = (tab: DirCompareTab, side?: SideName) => {
    if (!side || side === "left") tab.selectedLeft = new Set();
    if (!side || side === "right") tab.selectedRight = new Set();
  };

  // ===== 端点准备 =====

  /** 构造 sftp_prepare 入参：凭据对只传 id，明文由后端从加密 KV 取回 */
  const endpointPayloadOf = (candidate: RemoteCandidate): SftpEndpointPayload => ({
    sessionId: candidate.sessionId,
    hostId: candidate.hostId,
    displayName: candidate.label,
    host: candidate.ssh?.host ?? "",
    port: candidate.ssh?.port ?? 22,
    user: candidate.ssh?.user ?? "",
    password: candidate.ssh?.password ?? "",
    credentialId: candidate.credentialId,
    publicKey: candidate.ssh?.keyId
      ? { keyId: candidate.ssh.keyId }
      : candidate.ssh?.keyData
        ? { keyData: candidate.ssh.keyData, passphrase: candidate.ssh.keyPassphrase }
        : undefined,
  });

  /** 构造后端 DirCompareEndpoint：本机无 sessionId，远端取该子标签已就绪连接 */
  const transferEndpointOf = (
    tab: DirCompareTab,
    endpoint: CompareEndpoint,
  ): DirCompareEndpointPayload => ({
    kind: endpoint.kind,
    sessionId: endpoint.kind === "remote" ? tab.prepared[endpoint.key] : undefined,
    displayName: endpoint.label,
  });

  /** 准备远端端点：已连接会话复用 handle，未连接主机按需建连；本机返回空串 */
  const prepareEndpoint = async (
    tab: DirCompareTab,
    endpoint: CompareEndpoint,
  ): Promise<string | null> => {
    if (endpoint.kind === "local") return "";
    const existing = tab.prepared[endpoint.key];
    if (existing) return existing;
    if (!endpoint.candidate) {
      setNotice(tab, t("dirCompare.noCandidate"));
      return null;
    }
    if (tab.connecting.includes(endpoint.key)) return null;
    tab.connecting = [...tab.connecting, endpoint.key];
    const runtime = runtimeOf(tab);
    const releasedGen = runtime.releaseGeneration;
    try {
      const sessionId = await invoke<string>("sftp_prepare", {
        endpoint: endpointPayloadOf(endpoint.candidate),
      });
      // 建连期间用户关闭了子标签/页面：新连接立即回收，避免成为无人持有的孤儿
      if (runtime.releaseGeneration !== releasedGen) {
        await releaseSession(sessionId);
        return null;
      }
      tab.prepared = { ...tab.prepared, [endpoint.key]: sessionId };
      return sessionId;
    } catch (err) {
      setNotice(
        tab,
        t("dirCompare.connectFailed", { name: endpoint.label, msg: String(err) }),
        true,
      );
      return null;
    } finally {
      tab.connecting = tab.connecting.filter((key) => key !== endpoint.key);
    }
  };

  /** 回收单个临时连接：只处理 ep_ 前缀，复用的已打开会话必须保持不动 */
  const releaseSession = async (sid: string) => {
    if (!sid.startsWith("ep_")) return;
    try {
      await invoke("sftp_release", { sessionId: sid });
    } catch (err) {
      console.warn("dirCompare: sftp_release failed:", err);
    }
  };

  /** 回收该子标签自建的 ep_ 连接；已打开的会话不受影响 */
  const releasePrepared = async (tab: DirCompareTab) => {
    const ids = Object.values(tab.prepared);
    tab.prepared = {};
    for (const sid of ids) await releaseSession(sid);
  };

  // ===== 列目录 =====

  /** 单侧目录列举：本机走 local_list，远端走 sftp_list（两者字段一致） */
  const listOne = async (
    tab: DirCompareTab,
    endpoint: CompareEndpoint,
    path: string,
  ): Promise<RawEntry[]> => {
    if (endpoint.kind === "local") {
      return await invoke<RawEntry[]>("local_list", { path });
    }
    const sid = tab.prepared[endpoint.key];
    if (!sid) throw new Error(t("dirCompare.notReady", { name: endpoint.label }));
    return await invoke<RawEntry[]>("sftp_list", { sessionId: sid, path });
  };

  // ===== 单侧浏览（左右互不影响） =====

  /**
   * 刷新某一侧的目录内容：只更新该子标签的该侧 path / 条目 / loading 状态，另一侧完全不动。
   * - Windows 本机且 path 为空：展示虚拟「我的电脑」，列出所有盘符；
   * - 其它情况：列当前目录的直接子项（local_list / sftp_list）。
   * - `keepNotice`：传输结束后台刷新用，保留「已复制 N 个文件」提示不被清空。
   * - `silent`：复制过程中的静默刷新，不动 path / loading、不清空旧条目、失败不提示，
   *   避免目标栏在复制过程中反复闪 loading 或把用户滚走的视图拽回顶部。
   */
  const browse = async (
    tab: DirCompareTab,
    side: SideName,
    endpoint: CompareEndpoint,
    rawPath: string,
    options?: { keepNotice?: boolean; silent?: boolean },
  ): Promise<void> => {
    const runtime = runtimeOf(tab);
    runtime.sideGeneration[side] += 1;
    const gen = runtime.sideGeneration[side];
    const path = normalizePath(endpoint, rawPath);
    const silent = options?.silent === true;
    if (!silent) {
      if (side === "left") {
        tab.leftPath = path;
        tab.leftLoading = true;
        tab.leftEntries = [];
      } else {
        tab.rightPath = path;
        tab.rightLoading = true;
        tab.rightEntries = [];
      }
    }
    if (!options?.keepNotice) setNotice(tab, "");

    const finishLoading = () => {
      if (runtime.sideGeneration[side] !== gen) return;
      if (side === "left") tab.leftLoading = false;
      else tab.rightLoading = false;
    };

    try {
      const sid = await prepareEndpoint(tab, endpoint);
      if (sid === null || runtime.sideGeneration[side] !== gen) {
        finishLoading();
        return;
      }
      let entries: SideEntry[];
      if (endpoint.kind === "local" && IS_WINDOWS && path === "") {
        const drives = await invoke<LocalDrive[]>("local_drives");
        if (runtime.sideGeneration[side] !== gen) return;
        entries = drives.map((drive) => ({
          relPath: drive.path,
          name: drive.name,
          isDir: true,
          isSymlink: false,
          size: 0,
          path: drive.path,
          hidden: false,
        }));
      } else {
        const items = await listOne(tab, endpoint, path);
        if (runtime.sideGeneration[side] !== gen) return;
        // 隐藏文件开关关闭时直接不进列表：全选/穿梭/删除都基于 entries，
        // 在源头过滤可保证三者与显示完全一致，无需各处重复判断。
        const showHidden =
          side === "left" ? tab.showHiddenLeft : tab.showHiddenRight;
        entries = items
          .filter((item) => showHidden || !item.hidden)
          .map((item) => ({
            relPath: item.name,
            name: item.name,
            isDir: item.is_dir,
            isSymlink: item.is_symlink,
            size: item.size ?? 0,
            path: joinRel(path, item.name),
            hidden: item.hidden,
          }));
      }
      if (runtime.sideGeneration[side] !== gen) return;
      setEntriesOf(tab, side, entries);
    } catch (err) {
      // 静默刷新失败不打扰用户：原位保留旧列表，等下一次进度事件再试
      if (!silent && runtime.sideGeneration[side] === gen) {
        setNotice(
          tab,
          t("dirCompare.listFailed", {
            name: endpoint.label,
            path: path || t("dirCompare.thisPc"),
            msg: String(err),
          }),
        );
      }
    } finally {
      finishLoading();
    }
  };

  /** 切换某一侧机器：重置该侧根路径并自动列出根目录内容（另一侧不动） */
  const selectEndpoint = async (
    tab: DirCompareTab,
    side: SideName,
    endpoint: CompareEndpoint,
  ): Promise<void> => {
    clearSelection(tab, side);
    if (side === "left") tab.leftKey = endpoint.key;
    else tab.rightKey = endpoint.key;
    await browse(tab, side, endpoint, rootPathFor(endpoint));
  };

  // ===== 传输中的目标侧刷新 =====

  /** 停止传输中目标侧刷新的待执行计时（结束/取消/释放时调用） */
  const stopLiveRefresh = (tab: DirCompareTab) => {
    const runtime = runtimeOf(tab);
    if (runtime.liveRefreshTimer !== null) {
      clearTimeout(runtime.liveRefreshTimer);
      runtime.liveRefreshTimer = null;
    }
  };

  /**
   * 静默刷新目标侧：复制过程中让新落盘的目录/文件逐步出现在目标栏。
   * 只在目标栏仍停留在落点目录、且该侧没有其它列目录在途时执行——
   * 否则会把用户主动导航到的目录拽回落点，或与用户自己的刷新互相覆盖。
   */
  const refreshTargetQuietly = (tab: DirCompareTab) => {
    const runtime = runtimeOf(tab);
    const target = runtime.transferTarget;
    if (!target || !tab.transferring) return;
    const current = (target.side === "left" ? tab.leftPath : tab.rightPath).trim();
    if (current !== target.path.trim()) return;
    if (target.side === "left" ? tab.leftLoading : tab.rightLoading) return;
    runtime.lastLiveRefreshAt = Date.now();
    void browse(tab, target.side, target.endpoint, target.path, {
      keepNotice: true,
      silent: true,
    });
  };

  /**
   * 按节流间隔排队一次目标侧刷新：进度事件每完成一个文件就来一条，
   * 不能每条都列目录；计时器在途时直接复用，同一时刻最多一次待执行刷新。
   */
  const scheduleTargetRefresh = (tab: DirCompareTab) => {
    const runtime = runtimeOf(tab);
    if (!runtime.transferTarget || !tab.transferring) return;
    if (runtime.liveRefreshTimer !== null) return;
    const wait = LIVE_REFRESH_INTERVAL_MS - (Date.now() - runtime.lastLiveRefreshAt);
    if (wait <= 0) {
      refreshTargetQuietly(tab);
      return;
    }
    runtime.liveRefreshTimer = setTimeout(() => {
      runtime.liveRefreshTimer = null;
      refreshTargetQuietly(tab);
    }, wait);
  };

  /**
   * 穿梭：把 from 侧选中的文件/目录复制到另一侧。只发一次命令，目录由后端递归展开，
   * 前端不传文件清单也不碰字节；进度/冲突/完成由 dir-compare-transfer-* 事件按 transferId 派发。
   */
  const shuttle = async (
    tab: DirCompareTab,
    from: CompareEndpoint,
    fromSide: SideName,
    to: CompareEndpoint,
    selected: string[],
  ): Promise<void> => {
    if (tab.transferring) return;
    const selectedSet = new Set(selected);
    const chosen = entriesOf(tab, fromSide).filter((entry) => selectedSet.has(entry.relPath));
    const files = chosen.filter((entry) => !entry.isDir).map((entry) => entry.relPath);
    const dirPaths = chosen.filter((entry) => entry.isDir).map((entry) => entry.relPath);
    if (!files.length && !dirPaths.length) {
      setNotice(tab, t("dirCompare.noSelection"));
      return;
    }
    const sourceRoot = (fromSide === "left" ? tab.leftPath : tab.rightPath).trim();
    const targetRoot = (fromSide === "left" ? tab.rightPath : tab.leftPath).trim();
    if (!sourceRoot || !targetRoot) {
      setNotice(tab, t("dirCompare.needPath"));
      return;
    }
    setNotice(tab, "");
    const id = newTransferId();
    tab.transferId = id;
    tab.pendingConflict = null;
    tab.transferring = true;
    tab.progress = {
      path: "",
      bytes: 0,
      total: 0,
      phase: "file",
      files: 0,
      links: 0,
      active: 0,
      totalFiles: 0,
      moved: 0,
      elapsedMs: 0,
    };
    startElapsed(tab);
    // 记录落点：完成/失败事件回来后据此刷新目标侧列表，否则界面仍停留在复制前的目录内容
    const toSide: SideName = fromSide === "left" ? "right" : "left";
    runtimeOf(tab).transferTarget = { side: toSide, endpoint: to, path: targetRoot };
    try {
      await invoke("dir_compare_transfer_start", {
        params: {
          transferId: id,
          source: transferEndpointOf(tab, from),
          sourceRoot,
          target: transferEndpointOf(tab, to),
          targetRoot,
          relPaths: files,
          dirPaths,
        },
      });
    } catch (err) {
      tab.transferring = false;
      tab.transferId = "";
      runtimeOf(tab).transferTarget = null;
      setNotice(tab, t("dirCompare.shuttleFailed", { msg: String(err) }), true);
      return;
    }
    // 复制已启动：先静默刷一次落点目录，之后随进度事件按节流间隔持续刷新，
    // 让新落盘的目录/文件在复制过程中就出现在目标栏，而不是等整批结束才可见。
    // 保留 transferTarget，刷新不得清掉结束时的落点信息。
    scheduleTargetRefresh(tab);
  };

  /**
   * 删除指定侧选中的条目：目录按递归删除处理（连同其中的文件与子目录），
   * 与面板确认弹窗「目录会连同内容一起删除」的提示一致。
   */
  const remove = async (
    tab: DirCompareTab,
    side: CompareEndpoint,
    sideName: SideName,
    selected: string[],
  ): Promise<boolean> => {
    const targets = entriesOf(tab, sideName).filter((entry) => selected.includes(entry.relPath));
    if (!targets.length) {
      setNotice(tab, t("dirCompare.noSelection"));
      return false;
    }
    const root = (sideName === "left" ? tab.leftPath : tab.rightPath).trim();
    if (!root) {
      setNotice(tab, t("dirCompare.needPath"));
      return false;
    }
    setNotice(tab, "");
    try {
      for (const entry of targets) {
        const path = joinRel(root, entry.relPath);
        // recursive=true：目录连同内容一起删除，避免「目录不为空」直接失败
        if (side.kind === "local") {
          await invoke("local_remove", { path, recursive: true });
        } else {
          await invoke("sftp_remove", {
            sessionId: tab.prepared[side.key],
            path,
            recursive: true,
          });
        }
      }
      const removed = new Set(targets.map((entry) => entry.relPath));
      setEntriesOf(
        tab,
        sideName,
        entriesOf(tab, sideName).filter((entry) => !removed.has(entry.relPath)),
      );
      setNotice(tab, t("dirCompare.removeDone", { count: targets.length }));
      return true;
    } catch (err) {
      // 部分删除可能已生效：刷新该侧列表同步真实状态，返回 false 让调用方保留勾选
      await browse(tab, sideName, side, root, { keepNotice: true }).catch(() => {});
      setNotice(tab, t("dirCompare.removeFailed", { msg: String(err) }), true);
      return false;
    }
  };

  // ===== 子标签关闭与页面清理 =====

  /** 清理单个子标签：取消在途列目录并回收自建连接（传输任务持有 Arc，可安全摘除） */
  const releaseTab = async (tab: DirCompareTab) => {
    const runtime = runtimeOf(tab);
    runtime.sideGeneration.left += 1;
    runtime.sideGeneration.right += 1;
    // 先推进回收代数：正在建连的 prepare 返回后会看到代数变化并自行释放
    runtime.releaseGeneration += 1;
    stopElapsed(tab);
    stopLiveRefresh(tab);
    runtime.transferTarget = null;
    tab.leftLoading = false;
    tab.rightLoading = false;
    await releasePrepared(tab);
  };

  /**
   * 关闭子标签：释放连接，返回被关的是否是最后一个子标签。
   * 关掉最后一个时由调用方连「文件穿梭」主标签一起关闭（与会话标签关掉最后一个即关掉容器的语义一致），
   * 这里仍补一个空白标签维持「始终有一个子标签」的不变量，再次打开面板直接可用。
   */
  const closeTab = (id: string): boolean => {
    const index = tabs.value.findIndex((tab) => tab.id === id);
    if (index < 0) return false;
    const target = tabs.value[index];
    void releaseTab(target);
    const next = tabs.value.filter((tab) => tab.id !== id);
    const closedLast = next.length === 0;
    if (closedLast) next.push(createTab());
    tabs.value = next;
    if (activeTabId.value === id) {
      activeTabId.value = next[Math.min(index, next.length - 1)].id;
    }
    return closedLast;
  };

  /** 页面关闭：所有子标签释放连接，但保留状态供下次打开时继续 */
  const disposeAll = async () => {
    for (const tab of tabs.value) {
      await releaseTab(tab);
      const runtime = runtimeOf(tab);
      if (runtime.noticeTimer !== null) {
        clearTimeout(runtime.noticeTimer);
        runtime.noticeTimer = null;
      }
    }
  };
  // ===== 后端事件 =====

  /** 按 transferId 找到所属子标签；关闭/结束后找不到则忽略 */
  const tabByTransfer = (transferId: string): DirCompareTab | undefined =>
    tabs.value.find((tab) => tab.transferId === transferId);

  const onProgress = (payload: TransferProgressPayload) => {
    const tab = tabByTransfer(payload.transferId);
    if (!tab) return;
    // 终态之后到达的进度事件一律丢弃：否则底栏会被最后一条「单条目完成」覆盖成
    // 文件路径、统计与进度条也会跟着退回，看起来像还在传单文件。
    const current = tab.progress?.phase;
    if (current === "done" || current === "cancelled" || current === "error") return;
    tab.progress = {
      path: payload.path,
      bytes: payload.bytes,
      total: payload.total,
      phase: payload.phase,
      files: payload.files,
      links: payload.links,
      active: payload.active,
      totalFiles: payload.totalFiles,
      moved: payload.moved,
      // 计时由 startElapsed 的定时器维护，进度事件只覆盖后端字段
      elapsedMs: tab.progress?.elapsedMs ?? 0,
    };
    // 每来一条进度就排队一次目标侧刷新（内部节流），让新条目边传边出现
    scheduleTargetRefresh(tab);
  };

  const onConflict = (payload: TransferConflictPayload) => {
    const tab = tabByTransfer(payload.transferId);
    if (!tab) return;
    tab.pendingConflict = {
      conflictId: payload.conflictId,
      path: payload.path,
      srcSize: payload.srcSize,
      dstSize: payload.dstSize,
    };
  };

  /** 把用户决策提交给后端，任务从挂起处继续 */
  const resolveConflict = async (tab: DirCompareTab, decision: DirCompareDecision) => {
    const pending = tab.pendingConflict;
    if (!pending || !tab.transferId) return;
    tab.pendingConflict = null;
    try {
      await invoke("dir_compare_transfer_resolve", {
        transferId: tab.transferId,
        conflictId: pending.conflictId,
        decision,
      });
    } catch (err) {
      tab.pendingConflict = pending;
      setNotice(tab, t("dirCompare.resolveFailed", { msg: String(err) }), true);
    }
  };

  /**
   * 取消当前传输：后端在下一个块边界停下，已写入的文件保留（不回滚）。
   * 只发取消信号，真正的收尾（清空 transferring、发 done(cancelled)）仍由事件驱动，
   * 保证界面状态与后端一致。
   */
  const cancelTransfer = async (tab: DirCompareTab) => {
    const transferId = tab.transferId;
    if (!transferId) return;
    try {
      await invoke("dir_compare_transfer_cancel", { transferId });
    } catch (err) {
      setNotice(tab, t("dirCompare.cancelFailed", { msg: String(err) }), true);
    }
  };

  /**
   * 传输收尾后刷新目标侧列表：复制/失败都可能已在目标落盘（部分成功），
   * 不刷新会让右栏继续显示复制前的内容，看起来像「提示成功但没复制」。
   * 用 keepNotice 保留结果提示，避免刷新把它清掉。
   */
  const refreshAfterTransfer = (tab: DirCompareTab) => {
    const runtime = runtimeOf(tab);
    const target = runtime.transferTarget;
    runtime.transferTarget = null;
    if (!target) return;
    void browse(tab, target.side, target.endpoint, target.path, { keepNotice: true });
  };

  /**
   * 完成提示：软链条数与被跳过条数各自独立成句，四种组合分别对应一条文案，
   * 只有确实发生时才追加对应从句，避免出现「跳过 0 个」这类噪音。
   */
  const transferDoneMessage = (payload: TransferDonePayload): string => {
    const count = payload.files;
    const links = payload.links ?? 0;
    const skipped = payload.skipped;
    if (links > 0 && skipped > 0) {
      return t("dirCompare.shuttleDoneLinksSkipped", { count, links, skipped });
    }
    if (links > 0) return t("dirCompare.shuttleDoneLinks", { count, links });
    if (skipped > 0) return t("dirCompare.shuttleDoneSkipped", { count, skipped });
    return t("dirCompare.shuttleDone", { count });
  };

  const onDone = (payload: TransferDonePayload) => {
    const tab = tabByTransfer(payload.transferId);
    if (!tab) return;
    stopLiveRefresh(tab);
    tab.transferring = false;
    tab.transferId = "";
    tab.pendingConflict = null;
    const elapsedMs = stopElapsed(tab);
    const previous = tab.progress;
    tab.progress = {
      path: "",
      bytes: payload.bytes,
      total: payload.bytes,
      // 用户取消也走 done 事件：phase 区分开，底栏才不会把「已取消」写成「复制完成」
      phase: payload.cancelled ? "cancelled" : "done",
      files: payload.files,
      links: payload.links,
      active: 0,
      // 总数沿用传输中的值；缺失时用「完成 + 跳过」回填，避免完成态显示 0/0
      totalFiles: previous?.totalFiles || payload.files + payload.links + payload.skipped,
      moved: payload.bytes,
      elapsedMs,
    };
    // 软链与跳过项各自独立成句：只有在确实发生时才追加对应从句，避免提示里出现「0 个」
    const message = payload.cancelled ? t("dirCompare.cancelled") : transferDoneMessage(payload);
    setNotice(tab, message);
    refreshAfterTransfer(tab);
  };

  const onError = (payload: TransferErrorPayload) => {
    const tab = tabByTransfer(payload.transferId);
    if (!tab) return;
    stopLiveRefresh(tab);
    tab.transferring = false;
    tab.transferId = "";
    tab.pendingConflict = null;
    const elapsedMs = stopElapsed(tab);
    // 失败不是「复制完成」：把进度标成 error 并清空进行中计数，底栏据此显示「已中止」，
    // 同时保留已完成的条目数与耗时，便于判断失败前已经复制了多少
    if (tab.progress) {
      tab.progress = { ...tab.progress, path: "", phase: "error", active: 0, elapsedMs };
    }
    setNotice(tab, t("dirCompare.shuttleFailed", { msg: payload.message }), true);
    // 出错前可能已写入部分文件，目标侧同样需要重新列目录
    refreshAfterTransfer(tab);
  };

  /** 注册传输事件（App.vue onMounted 调用一次），单个失败不影响其它监听 */
  const bindEvents = () => {
    const add = async <T>(name: string, handler: (event: { payload: T }) => void) => {
      try {
        const unlisten = await listen<T>(name, handler);
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      } catch (err) {
        console.warn(`dirCompare: listen ${name} failed:`, err);
      }
    };
    void add<TransferProgressPayload>("dir-compare-transfer-progress", (e) => onProgress(e.payload));
    void add<TransferConflictPayload>("dir-compare-transfer-conflict", (e) => onConflict(e.payload));
    void add<TransferDonePayload>("dir-compare-transfer-done", (e) => onDone(e.payload));
    void add<TransferErrorPayload>("dir-compare-transfer-error", (e) => onError(e.payload));
  };

  /** 切换某侧隐藏文件开关：更新子标签状态并持久化，调用方随后重新 browse 当前路径生效 */
  const setShowHidden = (tab: DirCompareTab, side: SideName, value: boolean) => {
    const key = side === "left" ? SHOW_HIDDEN_LEFT_KEY : SHOW_HIDDEN_RIGHT_KEY;
    if (side === "left") tab.showHiddenLeft = value;
    else tab.showHiddenRight = value;
    localStorage.setItem(key, value ? "1" : "0");
  };

  /** 对称注销监听与计时（App.vue onUnmounted 调用） */
  const unbindEvents = () => {
    disposed = true;
    for (const unlisten of unlisteners) unlisten();
    unlisteners = [];
    for (const tab of tabs.value) {
      const runtime = runtimeOf(tab);
      stopElapsed(tab);
      stopLiveRefresh(tab);
      if (runtime.noticeTimer !== null) {
        clearTimeout(runtime.noticeTimer);
        runtime.noticeTimer = null;
      }
    }
  };

  return {
    tabs,
    activeTabId,
    activeTab,
    addTab,
    closeTab,
    setActiveTab,
    setShowHidden,
    toggleSelect,
    selectAll,
    clearSelection,
    selectEndpoint,
    browse,
    shuttle,
    remove,
    resolveConflict,
    cancelTransfer,
    bindEvents,
    unbindEvents,
    disposeAll,
  };
});
