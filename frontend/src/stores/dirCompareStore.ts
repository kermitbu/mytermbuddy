/**
 * DirCompare Store —— 双栏文件穿梭/同步的状态与 IPC 封装。
 *
 * - 左右端点各自可选「本机」或「SSH 会话/主机」；远端连接复用 ferry_prepare 建立的
 *   fe_ 无 PTY 会话，列目录复用 sftp_list，内容一致性复用 dir_compare_hash 流式摘要。
 * - 穿梭传输统一交给后端 dir_compare_transfer_start：本机 tokio::fs 与远端 SFTP 在后端
 *   按 64KB 分块互传，字节不经过前端 IPC（也就没有 25MB 上限）；本 store 只收进度/冲突/
 *   完成/错误事件并展示，冲突决策通过 dir_compare_transfer_resolve 下发。
 * - 不持有大数组深层响应式：条目列表用 shallowRef 整体替换，哈希并发用 generation 丢弃过期结果。
 */
import { defineStore } from "pinia";
import { shallowRef, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { FerryCandidate } from "./ferryStore";
import { t } from "../lib/i18n";

/** 端点类型：本机或远端 */
export type CompareEndpointKind = "local" | "remote";

/** 一个对比端点（由面板构造，SSH 主机候选已显式构造 ssh 对象） */
export interface CompareEndpoint {
  key: string;
  kind: CompareEndpointKind;
  label: string;
  candidate?: FerryCandidate;
}

/** 单条差异记录：左右两侧按相对路径配对 */
export interface CompareEntry {
  relPath: string;
  name: string;
  isDir: boolean;
  isSymlink: boolean;
  size: number;
  left: boolean;
  right: boolean;
  status: "leftOnly" | "rightOnly" | "same" | "diff";
  leftPath: string;
  rightPath: string;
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

/** 拼接「基础路径 + 相对路径」，两端统一用 `/`，Windows 下 Rust 的 Path 同样接受 */
const joinRel = (base: string, rel: string): string =>
  `${base.replace(/\/+$/, "")}/${rel.replace(/^\/+/, "")}`;

/** 生成一次性传输 id（时间戳 + 随机段），避免并发任务撞名 */
const newTransferId = (): string =>
  `dc-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

export const useDirCompareStore = defineStore("dirCompare", () => {
  // ===== state =====
  const leftKey = ref<string>("local");
  const rightKey = ref<string>("local");
  const leftPath = ref<string>("");
  const rightPath = ref<string>("");
  /** 已就绪的远端 key → sessionId */
  const prepared = ref<Record<string, string>>({});
  const connecting = ref<string[]>([]);

  /** 对比结果：整体替换，组件用 shallowRef 直接引用，不做深层 watch */
  const entries = shallowRef<CompareEntry[]>([]);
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
  let generation = 0;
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

  // ===== 列目录（递归扁平化） =====

  /** 单侧目录列举：本机走 local_list，远端走 sftp_list（两者字段一致） */
  const listOne = async (endpoint: CompareEndpoint, path: string): Promise<RawEntry[]> => {
    if (endpoint.kind === "local") {
      return await invoke<RawEntry[]>("local_list", { path });
    }
    const sid = prepared.value[endpoint.key];
    if (!sid) throw new Error(t("dirCompare.notReady", { name: endpoint.label }));
    return await invoke<RawEntry[]>("sftp_list", { sessionId: sid, path });
  };

  /** 递归收集一侧文件/目录，扁平化为「相对路径 → 条目」 */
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

  // ===== 对比分析 =====

  /** 计算单个文件摘要：本机/远端统一走 dir_compare_hash（流式 SHA-256） */
  const hashOf = async (endpoint: CompareEndpoint, fullPath: string): Promise<string> => {
    return await invoke<string>("dir_compare_hash", {
      endpoint: transferEndpointOf(endpoint),
      path: fullPath,
    });
  };

  /**
   * 执行一次对比：先按相对路径配对，再按规则判定状态。
   * content 规则下只对「两侧都有且大小相同」的条目算摘要，4 路并发；
   * generation ++ 后旧任务自动放弃写入，避免快速重开/切路径时结果错乱。
   */
  const analyze = async (find: (key: string) => CompareEndpoint | undefined, rule: string) => {
    if (analyzing.value) return;
    const left = find(leftKey.value);
    const right = find(rightKey.value);
    if (!left || !right) {
      setNotice(t("dirCompare.needEndpoints"));
      return;
    }
    analyzing.value = true;
    generation += 1;
    const gen = generation;
    hashedPairs.value = 0;
    entries.value = [];
    stats.value = { total: 0, leftOnly: 0, rightOnly: 0, same: 0, diff: 0 };
    setNotice("");
    try {
      const leftSid = await prepareEndpoint(left);
      if (leftSid === null || gen !== generation) return;
      const rightSid = await prepareEndpoint(right);
      if (rightSid === null || gen !== generation) return;
      const [leftMap, rightMap] = await Promise.all([
        listTree(left, leftPath.value.trim()),
        listTree(right, rightPath.value.trim()),
      ]);
      if (gen !== generation) return;

      const allKeys = new Set([...leftMap.keys(), ...rightMap.keys()]);
      const result: CompareEntry[] = [];
      const hashPairs: CompareEntry[] = [];
      for (const relPath of allKeys) {
        const l = leftMap.get(relPath);
        const r = rightMap.get(relPath);
        const status: CompareEntry["status"] = !r
          ? "leftOnly"
          : !l
            ? "rightOnly"
            : rule === "content" && l.size === r.size
              ? "diff" // 先标记为待定，哈希完成后改写
              : "same";
        const entry: CompareEntry = {
          relPath,
          name: l?.name ?? r?.name ?? relPath,
          isDir: l?.isDir ?? r?.isDir ?? false,
          isSymlink: l?.isSymlink ?? r?.isSymlink ?? false,
          size: l?.size ?? r?.size ?? 0,
          left: !!l,
          right: !!r,
          status,
          leftPath: l ? joinRel(leftPath.value.trim(), relPath) : "",
          rightPath: r ? joinRel(rightPath.value.trim(), relPath) : "",
        };
        result.push(entry);
        if (rule === "content" && l && r && l.size === r.size && !l.isDir) hashPairs.push(entry);
      }
      entries.value = result;

      if (gen === generation && hashPairs.length) {
        let cursor = 0;
        const workers = Array.from({ length: Math.min(HASH_CONCURRENCY, hashPairs.length) }, () =>
          (async () => {
            while (gen === generation && cursor < hashPairs.length) {
              const entry = hashPairs[cursor++];
              try {
                const [lh, rh] = await Promise.all([
                  hashOf(left, entry.leftPath),
                  hashOf(right, entry.rightPath),
                ]);
                if (gen === generation) entry.status = lh === rh ? "same" : "diff";
              } catch (err) {
                if (gen === generation) setNotice(t("dirCompare.hashFailed", { path: entry.relPath, msg: String(err) }));
              }
              if (gen === generation) {
                hashedPairs.value += 1;
                // 条目对象就地改了 status，整体替换数组以触发 Vue 更新
                entries.value = [...result];
              }
            }
          })(),
        );
        await Promise.all(workers);
      }
      if (gen === generation) recomputeStats();
    } finally {
      if (gen === generation) analyzing.value = false;
    }
  };

  /** 重算差异统计（条目 status 可能被哈希改写） */
  const recomputeStats = () => {
    const next = { total: 0, leftOnly: 0, rightOnly: 0, same: 0, diff: 0 };
    for (const entry of entries.value) {
      next.total += 1;
      next[entry.status] += 1;
    }
    stats.value = next;
  };

  /**
   * 穿梭：把选中文件从 from 侧复制到另一侧。只发一次命令，后端流式处理全部文件，
   * 前端不碰文件字节；进度/冲突/完成由 dir-compare-transfer-* 事件驱动。
   */
  const shuttle = async (
    from: CompareEndpoint,
    fromSide: "left" | "right",
    to: CompareEndpoint,
    selected: string[],
  ): Promise<void> => {
    if (transferring.value) return;
    const files = entries.value.filter(
      (e) => !e.isDir && selected.includes(e.relPath) && (fromSide === "left" ? e.left : e.right),
    );
    if (!files.length) {
      setNotice(t("dirCompare.noSelection"));
      return;
    }
    setNotice("");
    const id = newTransferId();
    transferId.value = id;
    pendingConflict.value = null;
    transferring.value = true;
    progress.value = { path: "", bytes: 0, total: 0, phase: "file", files: 0 };
    const sourceRoot = fromSide === "left" ? leftPath.value.trim() : rightPath.value.trim();
    const targetRoot = fromSide === "left" ? rightPath.value.trim() : leftPath.value.trim();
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
    sideName: "left" | "right",
    selected: string[],
  ): Promise<void> => {
    const targets = entries.value.filter(
      (e) => selected.includes(e.relPath) && (sideName === "left" ? e.left : e.right),
    );
    if (!targets.length) {
      setNotice(t("dirCompare.noSelection"));
      return;
    }
    setNotice("");
    try {
      const root = sideName === "left" ? leftPath.value.trim() : rightPath.value.trim();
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

  /** 清理：面板关闭时回收自建连接 */
  const dispose = async () => {
    generation += 1;
    if (!transferring.value) await releaseEndpoints();
  };

  return {
    leftKey,
    rightKey,
    leftPath,
    rightPath,
    prepared,
    connecting,
    entries,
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
    analyze,
    shuttle,
    remove,
    bindEvents,
    unbindEvents,
    dispose,
  };
});
