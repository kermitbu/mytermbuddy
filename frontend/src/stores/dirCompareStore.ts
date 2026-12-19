/**
 * DirCompare Store —— 双栏文件穿梭/同步的状态与 IPC 封装。
 *
 * - 页面内支持多个子标签：每个子标签独立管理一对主机，拥有自己的左右端点、路径、
 *   目录条目、勾选、对比统计、传输进度与冲突决策；切换子标签不串状态。
 * - 左右两侧各自维护端点、当前路径、目录条目与加载状态：任一侧切换机器/进入目录
 *   只刷新本侧，不触碰另一侧；远端连接复用 sftp_prepare 建立的 ep_ 无 PTY 会话，
 *   列目录复用 sftp_list，内容一致性复用 dir_compare_hash 流式摘要。
 * - 本机 Windows 的根用一个虚拟「我的电脑」展示（path 为空串），列表由 local_drives
 *   返回所有盘符，每个盘符就是一条可进入的路径；其它平台根目录为 `/`。
 * - 对比按钮显式触发递归配对：两侧当前目录各递归列树，按相对路径配对并按规则判定
 *   差异；content 规则只对同尺寸文件并发 4 路算摘要。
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

/** 单侧条目状态：none 表示尚未对比（普通目录浏览），其余为对比结果 */
export type CompareStatus = "leftOnly" | "rightOnly" | "same" | "diff" | "none";

/** 单侧列表条目（左右两栏各自维护，互不混用） */
export interface SideEntry {
  /** 相对当前选择路径的相对路径：浏览模式即条目名；对比模式为递归相对路径 */
  relPath: string;
  name: string;
  isDir: boolean;
  isSymlink: boolean;
  size: number;
  status: CompareStatus;
  /** 该条目完整路径（浏览时即根路径 + 名称，日志/进入目录/穿梭直接用） */
  path: string;
}

/** 对比统计（最近一次对比结果；切换任一侧目录会清零） */
export interface CompareStats {
  total: number;
  leftOnly: number;
  rightOnly: number;
  same: number;
  diff: number;
}

/** 穿梭进度（完全由后端事件驱动） */
export interface CompareProgress {
  path: string;
  bytes: number;
  total: number;
  phase: string;
  files: number;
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
  stats: CompareStats;
  analyzing: boolean;
  /** content 规则下已完成的哈希对数，用于界面显示进度 */
  hashedPairs: number;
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

/** 目录遍历得到的扁平文件（含相对路径，统一用 `/` 分隔） */
interface ListedFile {
  relPath: string;
  name: string;
  isDir: boolean;
  isSymlink: boolean;
  size: number;
}

/** 后端列目录条目字段（local_list 与 sftp_list 完全一致，均 snake_case） */
interface RawEntry {
  name: string;
  is_dir: boolean;
  is_symlink: boolean;
  size: number | null;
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
  skipped: number;
}
interface TransferErrorPayload {
  transferId: string;
  message: string;
}

/** 冲突决策字符串（与 Rust TransferDecisionKind::parse 严格对应） */
export type DirCompareDecision = "overwrite" | "skip" | "overwrite_all" | "skip_all" | "cancel";

/** 目录遍历护栏：防止异常软链/深层目录让对比无限进行 */
const MAX_ENTRIES = 5000;
const MAX_DEPTH = 24;
/** 内容哈希并发上限：避免一次发出过多 IPC 冲垮 WebView */
const HASH_CONCURRENCY = 4;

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

/** 空对比统计 */
const emptyStats = (): CompareStats => ({
  total: 0,
  leftOnly: 0,
  rightOnly: 0,
  same: 0,
  diff: 0,
});

/** 子标签内部运行时（不参与渲染：generation 与提示计时器） */
interface TabRuntime {
  compareGeneration: number;
  sideGeneration: Record<SideName, number>;
  /** 连接回收代数：释放在途时自增，用于丢弃“回收之后才连上”的临时连接 */
  releaseGeneration: number;
  noticeTimer: ReturnType<typeof setTimeout> | null;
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
      compareGeneration: 0,
      sideGeneration: { left: 0, right: 0 },
      releaseGeneration: 0,
      noticeTimer: null,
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
      stats: emptyStats(),
      analyzing: false,
      hashedPairs: 0,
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

  /** 让在途对比失效：任一侧切换目录时调用，避免旧的递归对比结果覆盖刚打开的目录 */
  const cancelCompare = (tab: DirCompareTab) => {
    const runtime = runtimeOf(tab);
    runtime.compareGeneration += 1;
    if (tab.analyzing) tab.analyzing = false;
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

  /** 递归收集一侧文件/目录，扁平化为「相对路径 → 条目」（仅对比时使用） */
  const listTree = async (
    tab: DirCompareTab,
    endpoint: CompareEndpoint,
    root: string,
  ): Promise<Map<string, ListedFile>> => {
    const out = new Map<string, ListedFile>();
    const stack: { path: string; rel: string; depth: number }[] = [
      { path: root, rel: "", depth: 0 },
    ];
    while (stack.length && out.size < MAX_ENTRIES) {
      const { path, rel, depth } = stack.pop()!;
      let items: RawEntry[];
      try {
        items = await listOne(tab, endpoint, path);
      } catch (err) {
        setNotice(
          tab,
          t("dirCompare.listFailed", { name: endpoint.label, path, msg: String(err) }),
        );
        break;
      }
      for (const item of items) {
        if (out.size >= MAX_ENTRIES) break;
        const childRel = rel ? `${rel}/${item.name}` : item.name;
        const listed: ListedFile = {
          relPath: childRel,
          name: item.name,
          isDir: item.is_dir,
          isSymlink: item.is_symlink,
          size: item.size ?? 0,
        };
        out.set(childRel, listed);
        if (item.is_dir && depth < MAX_DEPTH) {
          stack.push({ path: joinRel(path, item.name), rel: childRel, depth: depth + 1 });
        }
      }
    }
    return out;
  };

  // ===== 单侧浏览（左右互不影响） =====

  /**
   * 刷新某一侧的目录内容：只更新该子标签的该侧 path / 条目 / loading 状态，另一侧完全不动。
   * - Windows 本机且 path 为空：展示虚拟「我的电脑」，列出所有盘符；
   * - 其它情况：列当前目录的直接子项（local_list / sftp_list）。
   * 任一侧开始浏览都会取消该子标签在途的递归对比，防止旧对比结果回写覆盖新目录。
   */
  const browse = async (
    tab: DirCompareTab,
    side: SideName,
    endpoint: CompareEndpoint,
    rawPath: string,
  ): Promise<void> => {
    cancelCompare(tab);
    const runtime = runtimeOf(tab);
    runtime.sideGeneration[side] += 1;
    const gen = runtime.sideGeneration[side];
    const path = normalizePath(endpoint, rawPath);
    if (side === "left") {
      tab.leftPath = path;
      tab.leftLoading = true;
      tab.leftEntries = [];
    } else {
      tab.rightPath = path;
      tab.rightLoading = true;
      tab.rightEntries = [];
    }
    // 目录变化后旧的对比统计不再对应当前视图
    tab.stats = emptyStats();
    tab.hashedPairs = 0;
    setNotice(tab, "");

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
          status: "none" as const,
          path: drive.path,
        }));
      } else {
        const items = await listOne(tab, endpoint, path);
        if (runtime.sideGeneration[side] !== gen) return;
        entries = items.map((item) => ({
          relPath: item.name,
          name: item.name,
          isDir: item.is_dir,
          isSymlink: item.is_symlink,
          size: item.size ?? 0,
          status: "none" as const,
          path: joinRel(path, item.name),
        }));
      }
      if (runtime.sideGeneration[side] !== gen) return;
      setEntriesOf(tab, side, entries);
    } catch (err) {
      if (runtime.sideGeneration[side] === gen) {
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

  /** 手工输入路径回车或点击上级后，只刷新指定侧 */
  const openPath = async (
    tab: DirCompareTab,
    side: SideName,
    endpoint: CompareEndpoint,
  ): Promise<void> => {
    await browse(tab, side, endpoint, side === "left" ? tab.leftPath : tab.rightPath);
  };

  // ===== 对比分析 =====

  /** 计算单个文件摘要：本机/远端统一走 dir_compare_hash（流式 SHA-256） */
  const hashOf = async (
    tab: DirCompareTab,
    endpoint: CompareEndpoint,
    fullPath: string,
  ): Promise<string> => {
    return await invoke<string>("dir_compare_hash", {
      endpoint: transferEndpointOf(tab, endpoint),
      path: fullPath,
    });
  };

  /**
   * 执行一次对比：对两侧当前目录递归列树，按相对路径配对并按规则判定状态。
   * content 规则下只对「两侧都有且大小相同」的文件算摘要，4 路并发；
   * generation ++ 后旧任务自动放弃写入，避免快速重开/切路径时结果错乱。
   * 结果分别写回该子标签的 leftEntries / rightEntries，各自只含本侧存在的条目。
   */
  const analyze = async (
    tab: DirCompareTab,
    find: (key: string) => CompareEndpoint | undefined,
    rule: string,
  ) => {
    if (tab.analyzing) return;
    const left = find(tab.leftKey);
    const right = find(tab.rightKey);
    if (!left || !right) {
      setNotice(tab, t("dirCompare.needEndpoints"));
      return;
    }
    const leftRoot = normalizePath(left, tab.leftPath);
    const rightRoot = normalizePath(right, tab.rightPath);
    if (!leftRoot || !rightRoot) {
      setNotice(tab, t("dirCompare.needPath"));
      return;
    }
    const runtime = runtimeOf(tab);
    tab.analyzing = true;
    runtime.compareGeneration += 1;
    const gen = runtime.compareGeneration;
    // 取消两侧在途的单侧浏览，避免旧目录结果覆盖对比结果
    runtime.sideGeneration.left += 1;
    runtime.sideGeneration.right += 1;
    tab.leftLoading = false;
    tab.rightLoading = false;
    tab.hashedPairs = 0;
    tab.leftEntries = [];
    tab.rightEntries = [];
    tab.stats = emptyStats();
    setNotice(tab, "");
    try {
      const leftSid = await prepareEndpoint(tab, left);
      if (leftSid === null || gen !== runtime.compareGeneration) return;
      const rightSid = await prepareEndpoint(tab, right);
      if (rightSid === null || gen !== runtime.compareGeneration) return;
      const [leftMap, rightMap] = await Promise.all([
        listTree(tab, left, leftRoot),
        listTree(tab, right, rightRoot),
      ]);
      if (gen !== runtime.compareGeneration) return;

      const allKeys = new Set([...leftMap.keys(), ...rightMap.keys()]);
      const leftResult: SideEntry[] = [];
      const rightResult: SideEntry[] = [];
      const statusRecords: { status: CompareStatus }[] = [];
      const hashTargets: {
        relPath: string;
        leftEntry: SideEntry;
        rightEntry: SideEntry;
        record: { status: CompareStatus };
      }[] = [];

      for (const relPath of allKeys) {
        const l = leftMap.get(relPath);
        const r = rightMap.get(relPath);
        const status: CompareStatus = !r
          ? "leftOnly"
          : !l
            ? "rightOnly"
            : rule === "content" && l.size === r.size
              ? "diff" // 先标记为待定，哈希完成后改写
              : "same";
        const record = { status };
        statusRecords.push(record);
        let leftEntry: SideEntry | undefined;
        let rightEntry: SideEntry | undefined;
        if (l) {
          leftEntry = {
            relPath,
            name: l.name,
            isDir: l.isDir,
            isSymlink: l.isSymlink,
            size: l.size,
            status,
            path: joinRel(leftRoot, relPath),
          };
          leftResult.push(leftEntry);
        }
        if (r) {
          rightEntry = {
            relPath,
            name: r.name,
            isDir: r.isDir,
            isSymlink: r.isSymlink,
            size: r.size,
            status,
            path: joinRel(rightRoot, relPath),
          };
          rightResult.push(rightEntry);
        }
        if (rule === "content" && l && r && l.size === r.size && !l.isDir && leftEntry && rightEntry) {
          hashTargets.push({ relPath, leftEntry, rightEntry, record });
        }
      }
      tab.leftEntries = leftResult;
      tab.rightEntries = rightResult;

      if (gen === runtime.compareGeneration && hashTargets.length) {
        let cursor = 0;
        const workers = Array.from({ length: Math.min(HASH_CONCURRENCY, hashTargets.length) }, () =>
          (async () => {
            while (gen === runtime.compareGeneration && cursor < hashTargets.length) {
              const target = hashTargets[cursor++];
              try {
                const [lh, rh] = await Promise.all([
                  hashOf(tab, left, target.leftEntry.path),
                  hashOf(tab, right, target.rightEntry.path),
                ]);
                if (gen === runtime.compareGeneration) {
                  const nextStatus: CompareStatus = lh === rh ? "same" : "diff";
                  target.record.status = nextStatus;
                  target.leftEntry.status = nextStatus;
                  target.rightEntry.status = nextStatus;
                }
              } catch (err) {
                if (gen === runtime.compareGeneration) {
                  setNotice(tab, t("dirCompare.hashFailed", { path: target.relPath, msg: String(err) }));
                }
              }
              if (gen === runtime.compareGeneration) {
                tab.hashedPairs += 1;
                // 条目对象就地改了 status，整体替换数组以触发 Vue 更新（左右各自替换）
                tab.leftEntries = [...leftResult];
                tab.rightEntries = [...rightResult];
              }
            }
          })(),
        );
        await Promise.all(workers);
      }
      if (gen === runtime.compareGeneration) {
        const next = emptyStats();
        for (const record of statusRecords) {
          next.total += 1;
          if (record.status !== "none") next[record.status] += 1;
        }
        tab.stats = next;
      }
    } finally {
      if (gen === runtime.compareGeneration) tab.analyzing = false;
    }
  };

  /**
   * 穿梭：把 from 侧选中文件复制到另一侧。只发一次命令，后端流式处理全部文件，
   * 前端不碰文件字节；进度/冲突/完成由 dir-compare-transfer-* 事件按 transferId 派发。
   */
  const shuttle = async (
    tab: DirCompareTab,
    from: CompareEndpoint,
    fromSide: SideName,
    to: CompareEndpoint,
    selected: string[],
  ): Promise<void> => {
    if (tab.transferring) return;
    const files = entriesOf(tab, fromSide).filter(
      (entry) => !entry.isDir && selected.includes(entry.relPath),
    );
    if (!files.length) {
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
    tab.progress = { path: "", bytes: 0, total: 0, phase: "file", files: 0 };
    try {
      await invoke("dir_compare_transfer_start", {
        params: {
          transferId: id,
          source: transferEndpointOf(tab, from),
          sourceRoot,
          target: transferEndpointOf(tab, to),
          targetRoot,
          relPaths: files.map((entry) => entry.relPath),
        },
      });
    } catch (err) {
      tab.transferring = false;
      tab.transferId = "";
      setNotice(tab, t("dirCompare.shuttleFailed", { msg: String(err) }), true);
    }
  };

  /** 删除指定侧选中的文件（目录需为空，沿用 local_remove / sftp_remove 语义） */
  const remove = async (
    tab: DirCompareTab,
    side: CompareEndpoint,
    sideName: SideName,
    selected: string[],
  ): Promise<void> => {
    const targets = entriesOf(tab, sideName).filter((entry) => selected.includes(entry.relPath));
    if (!targets.length) {
      setNotice(tab, t("dirCompare.noSelection"));
      return;
    }
    const root = (sideName === "left" ? tab.leftPath : tab.rightPath).trim();
    if (!root) {
      setNotice(tab, t("dirCompare.needPath"));
      return;
    }
    setNotice(tab, "");
    try {
      for (const entry of targets) {
        const path = joinRel(root, entry.relPath);
        if (side.kind === "local") {
          await invoke("local_remove", { path });
        } else {
          await invoke("sftp_remove", {
            sessionId: tab.prepared[side.key],
            path,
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
    } catch (err) {
      setNotice(tab, t("dirCompare.removeFailed", { msg: String(err) }), true);
    }
  };

  // ===== 子标签关闭与页面清理 =====

  /** 清理单个子标签：取消在途对比/列目录并回收自建连接（传输任务持有 Arc，可安全摘除） */
  const releaseTab = async (tab: DirCompareTab) => {
    cancelCompare(tab);
    const runtime = runtimeOf(tab);
    runtime.sideGeneration.left += 1;
    runtime.sideGeneration.right += 1;
    // 先推进回收代数：正在建连的 prepare 返回后会看到代数变化并自行释放
    runtime.releaseGeneration += 1;
    tab.leftLoading = false;
    tab.rightLoading = false;
    await releasePrepared(tab);
  };

  /** 关闭子标签：释放连接；关闭最后一个时补一个空白标签，保证页面始终有内容 */
  const closeTab = (id: string) => {
    const index = tabs.value.findIndex((tab) => tab.id === id);
    if (index < 0) return;
    const target = tabs.value[index];
    void releaseTab(target);
    const next = tabs.value.filter((tab) => tab.id !== id);
    if (!next.length) next.push(createTab());
    tabs.value = next;
    if (activeTabId.value === id) {
      activeTabId.value = next[Math.min(index, next.length - 1)].id;
    }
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
    tab.progress = {
      path: payload.path,
      bytes: payload.bytes,
      total: payload.total,
      phase: payload.phase,
      files: payload.files,
    };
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

  const onDone = (payload: TransferDonePayload) => {
    const tab = tabByTransfer(payload.transferId);
    if (!tab) return;
    tab.transferring = false;
    tab.transferId = "";
    tab.pendingConflict = null;
    tab.progress = {
      path: "",
      bytes: payload.bytes,
      total: payload.bytes,
      phase: "done",
      files: payload.files,
    };
    setNotice(
      tab,
      payload.cancelled
        ? t("dirCompare.cancelled")
        : t("dirCompare.shuttleDone", { count: payload.files }),
    );
  };

  const onError = (payload: TransferErrorPayload) => {
    const tab = tabByTransfer(payload.transferId);
    if (!tab) return;
    tab.transferring = false;
    tab.transferId = "";
    tab.pendingConflict = null;
    setNotice(tab, t("dirCompare.shuttleFailed", { msg: payload.message }), true);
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

  /** 对称注销监听与计时（App.vue onUnmounted 调用） */
  const unbindEvents = () => {
    disposed = true;
    for (const unlisten of unlisteners) unlisten();
    unlisteners = [];
    for (const tab of tabs.value) {
      const runtime = runtimeOf(tab);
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
    toggleSelect,
    selectAll,
    clearSelection,
    selectEndpoint,
    openPath,
    browse,
    analyze,
    shuttle,
    remove,
    resolveConflict,
    bindEvents,
    unbindEvents,
    disposeAll,
  };
});
