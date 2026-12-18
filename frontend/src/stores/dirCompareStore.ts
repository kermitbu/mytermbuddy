/**
 * DirCompare Store —— 双栏文件穿梭/同步的状态与 IPC 封装。
 *
 * - 左右两侧各自维护端点、当前路径、目录条目与加载状态：任一侧切换机器/进入目录
 *   只刷新本侧，不触碰另一侧；远端连接复用 ferry_prepare 建立的 fe_ 无 PTY 会话，
 *   列目录复用 sftp_list，内容一致性复用 dir_compare_hash 流式摘要。
 * - 本机 Windows 的根用一个虚拟「我的电脑」展示（path 为空串），列表由 local_drives
 *   返回所有盘符，每个盘符就是一条可进入的路径；其它平台根目录为 `/`。
 * - 对比按钮显式触发递归配对：两侧当前目录各递归列树，按相对路径配对并按规则判定
 *   差异；content 规则只对同尺寸文件并发 4 路算摘要。
 * - 穿梭传输统一交给后端 dir_compare_transfer_start：本机 tokio::fs 与远端 SFTP 在后端
 *   按 64KB 分块互传，字节不经过前端 IPC（也就没有 25MB 上限）；本 store 只收进度/冲突/
 *   完成/错误事件并展示，冲突决策通过 dir_compare_transfer_resolve 下发。
 * - 不持有大数组深层响应式：两侧条目列表用 shallowRef 整体替换，哈希并发与单侧列目录
 *   用各自的 generation 丢弃过期结果。
 */
import { defineStore } from "pinia";
import { shallowRef, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { FerryCandidate } from "./ferryStore";
import { t } from "../lib/i18n";

/** 端点类型：本机或远端 */
export type CompareEndpointKind = "local" | "remote";

/** 左右栏标识 */
export type SideName = "left" | "right";

/** 一个对比端点（由面板构造，SSH 主机候选已显式构造 ssh 对象） */
export interface CompareEndpoint {
  key: string;
  kind: CompareEndpointKind;
  label: string;
  candidate?: FerryCandidate;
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

/** ferry_prepare 入参（与 Rust FerryEndpoint 字段严格对应） */
interface FerryEndpointPayload {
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

export const useDirCompareStore = defineStore("dirCompare", () => {
  // ===== state：左右两侧各自独立 =====
  // 端点默认未选择（下拉显示「选择主机」占位，与数据摆渡一致），选择后才列出该侧根目录；
  // 本机不再预选，避免打开面板即隐式访问本机盘符
  const leftKey = ref<string>("");
  const rightKey = ref<string>("");
  const leftPath = ref<string>("");
  const rightPath = ref<string>("");
  /** 单侧目录条目：浏览模式为当前目录直接子项，对比模式为递归配对条目（仅本侧存在的条目） */
  const leftEntries = shallowRef<SideEntry[]>([]);
  const rightEntries = shallowRef<SideEntry[]>([]);
  const leftLoading = ref(false);
  const rightLoading = ref(false);
  /** 已就绪的远端 key → sessionId */
  const prepared = ref<Record<string, string>>({});
  const connecting = ref<string[]>([]);

  /** 对比统计（最近一次对比结果；切换任一侧目录会清零） */
  const stats = ref({ total: 0, leftOnly: 0, rightOnly: 0, same: 0, diff: 0 });
  const analyzing = ref(false);
  /** content 规则下已完成的哈希对数，用于界面显示进度 */
  const hashedPairs = ref(0);
  const notice = ref<string>("");

  /** 穿梭进度（完全由后端事件驱动） */
  const progress = ref<{
    path: string;
    bytes: number;
    total: number;
    phase: string;
    files: number;
  } | null>(null);
  const transferring = ref(false);
  /** 当前传输任务 id（与本面板其它任务隔离） */
  const transferId = ref<string>("");
  /** 待用户决策的冲突 */
  const pendingConflict = ref<{
    conflictId: number;
    path: string;
    srcSize: number;
    dstSize: number;
  } | null>(null);

  let noticeTimer: ReturnType<typeof setTimeout> | null = null;
  let compareGeneration = 0;
  const sideGeneration: Record<SideName, number> = { left: 0, right: 0 };
  let unlisteners: UnlistenFn[] = [];
  let disposed = false;

  /** 短暂提示，自动消失；失败类由调用方决定是否保持 */
  const setNotice = (message: string, sticky = false) => {
    notice.value = message;
    if (noticeTimer !== null) clearTimeout(noticeTimer);
    noticeTimer = null;
    if (message && !sticky) {
      noticeTimer = setTimeout(() => {
        notice.value = "";
        noticeTimer = null;
      }, 5000);
    }
  };

  /** 让在途对比失效：任一侧切换目录时调用，避免旧的递归对比结果覆盖刚打开的目录 */
  const cancelCompare = () => {
    compareGeneration += 1;
    if (analyzing.value) analyzing.value = false;
  };

  const entriesOf = (side: SideName): SideEntry[] =>
    side === "left" ? leftEntries.value : rightEntries.value;

  const setEntriesOf = (side: SideName, entries: SideEntry[]) => {
    if (side === "left") leftEntries.value = entries;
    else rightEntries.value = entries;
  };

  // ===== 端点准备 =====

  /** 构造 ferry_prepare 入参：凭据对主机只传 id，明文由后端从加密 KV 取回 */
  const endpointPayloadOf = (candidate: FerryCandidate): FerryEndpointPayload => ({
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

  /** 构造后端 DirCompareEndpoint：本机无 sessionId，远端取已就绪连接 */
  const transferEndpointOf = (endpoint: CompareEndpoint): DirCompareEndpointPayload => ({
    kind: endpoint.kind,
    sessionId: endpoint.kind === "remote" ? prepared.value[endpoint.key] : undefined,
    displayName: endpoint.label,
  });

  /** 准备远端端点：已连接会话复用 handle，未连接主机按需建连；本机返回空串 */
  const prepareEndpoint = async (endpoint: CompareEndpoint): Promise<string | null> => {
    if (endpoint.kind === "local") return "";
    if (prepared.value[endpoint.key]) return prepared.value[endpoint.key];
    if (!endpoint.candidate) {
      setNotice(t("dirCompare.noCandidate"));
      return null;
    }
    if (connecting.value.includes(endpoint.key)) return null;
    connecting.value.push(endpoint.key);
    try {
      const sessionId = await invoke<string>("ferry_prepare", {
        endpoint: endpointPayloadOf(endpoint.candidate),
      });
      prepared.value[endpoint.key] = sessionId;
      return sessionId;
    } catch (err) {
      setNotice(t("dirCompare.connectFailed", { name: endpoint.label, msg: String(err) }), true);
      return null;
    } finally {
      connecting.value = connecting.value.filter((k) => k !== endpoint.key);
    }
  };

  /** 回收所有 fe_ 前缀的自建连接；已打开的会话不受影响 */
  const releaseEndpoints = async () => {
    for (const sid of Object.values(prepared.value)) {
      if (!sid.startsWith("fe_")) continue;
      try {
        await invoke("ferry_release", { sessionId: sid });
      } catch (err) {
        console.warn("dirCompare: ferry_release failed:", err);
      }
    }
    prepared.value = {};
  };

  // ===== 列目录 =====

  /** 单侧目录列举：本机走 local_list，远端走 sftp_list（两者字段一致） */
  const listOne = async (endpoint: CompareEndpoint, path: string): Promise<RawEntry[]> => {
    if (endpoint.kind === "local") {
      return await invoke<RawEntry[]>("local_list", { path });
    }
    const sid = prepared.value[endpoint.key];
    if (!sid) throw new Error(t("dirCompare.notReady", { name: endpoint.label }));
    return await invoke<RawEntry[]>("sftp_list", { sessionId: sid, path });
  };

  /** 递归收集一侧文件/目录，扁平化为「相对路径 → 条目」（仅对比时使用） */
  const listTree = async (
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
        items = await listOne(endpoint, path);
      } catch (err) {
        setNotice(t("dirCompare.listFailed", { name: endpoint.label, path, msg: String(err) }));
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
   * 刷新某一侧的目录内容：只更新该侧的 path / 条目 / loading 状态，另一侧完全不动。
   * - Windows 本机且 path 为空：展示虚拟「我的电脑」，列出所有盘符；
   * - 其它情况：列当前目录的直接子项（local_list / sftp_list）。
   * 任一侧开始浏览都会取消在途的递归对比，防止旧对比结果回写覆盖新目录。
   */
  const browse = async (side: SideName, endpoint: CompareEndpoint, rawPath: string): Promise<void> => {
    cancelCompare();
    sideGeneration[side] += 1;
    const gen = sideGeneration[side];
    const path = normalizePath(endpoint, rawPath);
    if (side === "left") {
      leftPath.value = path;
      leftLoading.value = true;
      leftEntries.value = [];
    } else {
      rightPath.value = path;
      rightLoading.value = true;
      rightEntries.value = [];
    }
    // 目录变化后旧的对比统计不再对应当前视图
    stats.value = { total: 0, leftOnly: 0, rightOnly: 0, same: 0, diff: 0 };
    hashedPairs.value = 0;
    setNotice("");

    const finishLoading = () => {
      if (sideGeneration[side] !== gen) return;
      if (side === "left") leftLoading.value = false;
      else rightLoading.value = false;
    };

    try {
      const sid = await prepareEndpoint(endpoint);
      if (sid === null || sideGeneration[side] !== gen) {
        finishLoading();
        return;
      }
      let entries: SideEntry[];
      if (endpoint.kind === "local" && IS_WINDOWS && path === "") {
        const drives = await invoke<LocalDrive[]>("local_drives");
        if (sideGeneration[side] !== gen) return;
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
        const items = await listOne(endpoint, path);
        if (sideGeneration[side] !== gen) return;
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
      if (sideGeneration[side] !== gen) return;
      setEntriesOf(side, entries);
    } catch (err) {
      if (sideGeneration[side] === gen) {
        setNotice(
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
  const selectEndpoint = async (side: SideName, endpoint: CompareEndpoint): Promise<void> => {
    const root = rootPathFor(endpoint);
    if (side === "left") leftKey.value = endpoint.key;
    else rightKey.value = endpoint.key;
    await browse(side, endpoint, root);
  };

  /** 手工输入路径回车或点击上级后，只刷新指定侧 */
  const openPath = async (side: SideName, endpoint: CompareEndpoint): Promise<void> => {
    await browse(side, endpoint, side === "left" ? leftPath.value : rightPath.value);
  };

  // ===== 对比分析 =====

  /** 计算单个文件摘要：本机/远端统一走 dir_compare_hash（流式 SHA-256） */
  const hashOf = async (endpoint: CompareEndpoint, fullPath: string): Promise<string> => {
    return await invoke<string>("dir_compare_hash", {
      endpoint: transferEndpointOf(endpoint),
      path: fullPath,
    });
  };

  /**
   * 执行一次对比：对两侧当前目录递归列树，按相对路径配对并按规则判定状态。
   * content 规则下只对「两侧都有且大小相同」的文件算摘要，4 路并发；
   * compareGeneration ++ 后旧任务自动放弃写入，避免快速重开/切路径时结果错乱。
   * 结果分别写回 leftEntries / rightEntries，各自只含本侧存在的条目。
   */
  const analyze = async (find: (key: string) => CompareEndpoint | undefined, rule: string) => {
    if (analyzing.value) return;
    const left = find(leftKey.value);
    const right = find(rightKey.value);
    if (!left || !right) {
      setNotice(t("dirCompare.needEndpoints"));
      return;
    }
    const leftRoot = normalizePath(left, leftPath.value);
    const rightRoot = normalizePath(right, rightPath.value);
    if (!leftRoot || !rightRoot) {
      setNotice(t("dirCompare.needPath"));
      return;
    }
    analyzing.value = true;
    compareGeneration += 1;
    const gen = compareGeneration;
    // 取消两侧在途的单侧浏览，避免旧目录结果覆盖对比结果
    sideGeneration.left += 1;
    sideGeneration.right += 1;
    leftLoading.value = false;
    rightLoading.value = false;
    hashedPairs.value = 0;
    leftEntries.value = [];
    rightEntries.value = [];
    stats.value = { total: 0, leftOnly: 0, rightOnly: 0, same: 0, diff: 0 };
    setNotice("");
    try {
      const leftSid = await prepareEndpoint(left);
      if (leftSid === null || gen !== compareGeneration) return;
      const rightSid = await prepareEndpoint(right);
      if (rightSid === null || gen !== compareGeneration) return;
      const [leftMap, rightMap] = await Promise.all([
        listTree(left, leftRoot),
        listTree(right, rightRoot),
      ]);
      if (gen !== compareGeneration) return;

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
      leftEntries.value = leftResult;
      rightEntries.value = rightResult;

      if (gen === compareGeneration && hashTargets.length) {
        let cursor = 0;
        const workers = Array.from({ length: Math.min(HASH_CONCURRENCY, hashTargets.length) }, () =>
          (async () => {
            while (gen === compareGeneration && cursor < hashTargets.length) {
              const target = hashTargets[cursor++];
              try {
                const [lh, rh] = await Promise.all([
                  hashOf(left, target.leftEntry.path),
                  hashOf(right, target.rightEntry.path),
                ]);
                if (gen === compareGeneration) {
                  const nextStatus: CompareStatus = lh === rh ? "same" : "diff";
                  target.record.status = nextStatus;
                  target.leftEntry.status = nextStatus;
                  target.rightEntry.status = nextStatus;
                }
              } catch (err) {
                if (gen === compareGeneration) {
                  setNotice(t("dirCompare.hashFailed", { path: target.relPath, msg: String(err) }));
                }
              }
              if (gen === compareGeneration) {
                hashedPairs.value += 1;
                // 条目对象就地改了 status，整体替换数组以触发 Vue 更新（左右各自替换）
                leftEntries.value = [...leftResult];
                rightEntries.value = [...rightResult];
              }
            }
          })(),
        );
        await Promise.all(workers);
      }
      if (gen === compareGeneration) {
        const next = { total: 0, leftOnly: 0, rightOnly: 0, same: 0, diff: 0 };
        for (const record of statusRecords) {
          next.total += 1;
          if (record.status !== "none") next[record.status] += 1;
        }
        stats.value = next;
      }
    } finally {
      if (gen === compareGeneration) analyzing.value = false;
    }
  };

  /**
   * 穿梭：把 from 侧选中文件复制到另一侧。只发一次命令，后端流式处理全部文件，
   * 前端不碰文件字节；进度/冲突/完成由 dir-compare-transfer-* 事件驱动。
   */
  const shuttle = async (
    from: CompareEndpoint,
    fromSide: SideName,
    to: CompareEndpoint,
    selected: string[],
  ): Promise<void> => {
    if (transferring.value) return;
    const files = entriesOf(fromSide).filter(
      (e) => !e.isDir && selected.includes(e.relPath),
    );
    if (!files.length) {
      setNotice(t("dirCompare.noSelection"));
      return;
    }
    const sourceRoot = (fromSide === "left" ? leftPath.value : rightPath.value).trim();
    const targetRoot = (fromSide === "left" ? rightPath.value : leftPath.value).trim();
    if (!sourceRoot || !targetRoot) {
      setNotice(t("dirCompare.needPath"));
      return;
    }
    setNotice("");
    const id = newTransferId();
    transferId.value = id;
    pendingConflict.value = null;
    transferring.value = true;
    progress.value = { path: "", bytes: 0, total: 0, phase: "file", files: 0 };
    try {
      await invoke("dir_compare_transfer_start", {
        params: {
          transferId: id,
          source: transferEndpointOf(from),
          sourceRoot,
          target: transferEndpointOf(to),
          targetRoot,
          relPaths: files.map((entry) => entry.relPath),
        },
      });
    } catch (err) {
      transferring.value = false;
      transferId.value = "";
      setNotice(t("dirCompare.shuttleFailed", { msg: String(err) }), true);
    }
  };

  /** 删除指定侧选中的文件（目录需为空，沿用 local_remove / sftp_remove 语义） */
  const remove = async (
    side: CompareEndpoint,
    sideName: SideName,
    selected: string[],
  ): Promise<void> => {
    const targets = entriesOf(sideName).filter((e) => selected.includes(e.relPath));
    if (!targets.length) {
      setNotice(t("dirCompare.noSelection"));
      return;
    }
    const root = (sideName === "left" ? leftPath.value : rightPath.value).trim();
    if (!root) {
      setNotice(t("dirCompare.needPath"));
      return;
    }
    setNotice("");
    try {
      for (const entry of targets) {
        const path = joinRel(root, entry.relPath);
        if (side.kind === "local") {
          await invoke("local_remove", { path });
        } else {
          await invoke("sftp_remove", {
            sessionId: prepared.value[side.key],
            path,
          });
        }
      }
      const removed = new Set(targets.map((entry) => entry.relPath));
      setEntriesOf(
        sideName,
        entriesOf(sideName).filter((entry) => !removed.has(entry.relPath)),
      );
      setNotice(t("dirCompare.removeDone", { count: targets.length }));
    } catch (err) {
      setNotice(t("dirCompare.removeFailed", { msg: String(err) }), true);
    }
  };

  // ===== 后端事件 =====

  const onProgress = (payload: TransferProgressPayload) => {
    if (payload.transferId !== transferId.value) return;
    progress.value = {
      path: payload.path,
      bytes: payload.bytes,
      total: payload.total,
      phase: payload.phase,
      files: payload.files,
    };
  };

  const onConflict = (payload: TransferConflictPayload) => {
    if (payload.transferId !== transferId.value) return;
    pendingConflict.value = {
      conflictId: payload.conflictId,
      path: payload.path,
      srcSize: payload.srcSize,
      dstSize: payload.dstSize,
    };
  };

  /** 把用户决策提交给后端，任务从挂起处继续 */
  const resolveConflict = async (decision: DirCompareDecision) => {
    const pending = pendingConflict.value;
    if (!pending || !transferId.value) return;
    pendingConflict.value = null;
    try {
      await invoke("dir_compare_transfer_resolve", {
        transferId: transferId.value,
        conflictId: pending.conflictId,
        decision,
      });
    } catch (err) {
      pendingConflict.value = pending;
      setNotice(t("dirCompare.resolveFailed", { msg: String(err) }), true);
    }
  };

  const onDone = (payload: TransferDonePayload) => {
    if (payload.transferId !== transferId.value) return;
    transferring.value = false;
    transferId.value = "";
    pendingConflict.value = null;
    progress.value = {
      path: "",
      bytes: payload.bytes,
      total: payload.bytes,
      phase: "done",
      files: payload.files,
    };
    setNotice(
      payload.cancelled
        ? t("dirCompare.cancelled")
        : t("dirCompare.shuttleDone", { count: payload.files }),
    );
  };

  const onError = (payload: TransferErrorPayload) => {
    if (payload.transferId !== transferId.value) return;
    transferring.value = false;
    transferId.value = "";
    pendingConflict.value = null;
    setNotice(t("dirCompare.shuttleFailed", { msg: payload.message }), true);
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
    if (noticeTimer !== null) clearTimeout(noticeTimer);
    noticeTimer = null;
  };

  /** 清理：面板关闭时回收自建连接并取消在途异步任务 */
  const dispose = async () => {
    cancelCompare();
    sideGeneration.left += 1;
    sideGeneration.right += 1;
    leftLoading.value = false;
    rightLoading.value = false;
    if (!transferring.value) await releaseEndpoints();
  };

  return {
    leftKey,
    rightKey,
    leftPath,
    rightPath,
    leftEntries,
    rightEntries,
    leftLoading,
    rightLoading,
    prepared,
    connecting,
    stats,
    analyzing,
    hashedPairs,
    notice,
    progress,
    transferring,
    transferId,
    pendingConflict,
    resolveConflict,
    setNotice,
    prepareEndpoint,
    releaseEndpoints,
    browse,
    selectEndpoint,
    openPath,
    analyze,
    shuttle,
    remove,
    bindEvents,
    unbindEvents,
    dispose,
  };
});
