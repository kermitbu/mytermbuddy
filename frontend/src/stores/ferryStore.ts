/**
 * Ferry Store —— 数据摆渡（源主机 → 多目标主机的流式文件中转）状态与 IPC 封装。
 *
 * - 候选（已打开 SSH 会话 / 已管理 SSH 主机）的选取由 DataFerryPanel 计算，本 store 只持有
 *   选中的源、目标、路径与传输状态，避免组件间出现互相冲突的副本。
 * - 端点按需连接：已连接会话直接复用其 sessionId；未连接主机经 ferry_prepare 建立无 PTY
 *   连接，返回的 fe_ 前缀 sessionId 同时供 sftp_list 浏览与 ferry_start 传输使用。
 * - 后端事件 ferry.progress / ferry.conflict / ferry.done / ferry.error 在此统一接收并转成状态。
 */
import { defineStore } from "pinia";
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { t } from "../lib/i18n";

/** 端点类型：会话 = 主区已开 SSH tab，主机 = 已管理的 SSH 主机配置 */
export type FerryCandidateKind = "session" | "host";

/** 摆渡端点候选（由面板构造，Host 不含 ssh，必须显式构造连接对象） */
export interface FerryCandidate {
  key: string;
  kind: FerryCandidateKind;
  label: string;
  hostId: string;
  /** 已连接会话 id；存在时 ferry_prepare 直接复用，不再建连 */
  sessionId?: string;
  connected: boolean;
  ssh: {
    host: string;
    port: number;
    user: string;
    password: string;
    group: string;
    displayName: string;
    keyId?: string;
    keyData?: string;
    keyPassphrase?: string;
    x11Forwarding?: boolean;
    x11Display?: string;
    x11Cookie?: string;
  } | null;
  credentialId?: string;
}

/** ferry_prepare 入参：与 Rust FerryEndpoint 字段严格对应 */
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
  x11Forwarding?: boolean;
  x11Display?: string;
  x11Cookie?: string;
}

/** 进度事件 payload（与 Rust FerryProgress 对应） */
interface FerryProgressPayload {
  ferryId: string;
  targetKey: string;
  path: string;
  bytes: number;
  total: number;
  phase: string;
}

/** 冲突事件 payload（与 Rust FerryConflict 对应） */
interface FerryConflictPayload {
  ferryId: string;
  conflictId: number;
  targetKey: string;
  path: string;
  /** 源文件大小（0 表示服务端未给出，此时不提供续传） */
  srcSize: number;
  /** 目标已有文件大小 */
  dstSize: number;
}

/** 单目标结果（与 Rust FerryTargetResult 对应） */
export interface FerryTargetResult {
  targetKey: string;
  ok: boolean;
  message: string;
  files: number;
  bytes: number;
}

/** 完成事件 payload（与 Rust FerryDone 对应） */
interface FerryDonePayload {
  ferryId: string;
  cancelled: boolean;
  results: FerryTargetResult[];
}

/** 错误事件 payload（与 Rust FerryError 对应） */
interface FerryErrorPayload {
  ferryId: string;
  message: string;
}

/** SFTP 浏览条目：复用 sftp_list 返回结构，Rust SftpEntry 用 snake_case 字段 */
export interface FerrySftpEntry {
  name: string;
  is_dir: boolean;
  is_symlink: boolean;
  size: number | null;
}

/** 冲突弹窗待决策项 */
export interface FerryPendingConflict {
  conflictId: number;
  targetKey: string;
  path: string;
  /** 源文件大小（0 表示未知） */
  srcSize: number;
  /** 目标已有文件大小 */
  dstSize: number;
}

/** 冲突决策：与 Rust FerryDecisionKind::parse 的字符串严格对应 */
export type FerryDecision =
  | "overwrite"
  | "skip"
  | "overwrite_all"
  | "skip_all"
  | "resume"
  | "resume_all"
  | "cancel";

/** 生成一次性 ferry id：时间戳 + 随机段，避免并发任务撞名。 */
const newFerryId = (): string =>
  `ferry-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

export const useFerryStore = defineStore("ferry", () => {
  // ===== state =====
  const sourceKey = ref<string>("");
  const targetKeys = ref<string[]>([]);
  const sourcePath = ref<string>("");
  /** 目标路径的共享默认值；未单独指定的目标继承它 */
  const targetPath = ref<string>("");
  /** 目标 key → 单独指定的路径（覆盖默认值），由多目标浏览弹窗写入 */
  const targetPaths = ref<Record<string, string>>({});

  /** 候选 key → 已就绪的 sessionId（已有会话 id 或 fe_ 自建 id） */
  const prepared = ref<Record<string, string>>({});
  /** 连接中的候选 key 集合（展示「连接中…」） */
  const connecting = ref<string[]>([]);
  /** 连接失败的候选 key → 原因 */
  const errors = ref<Record<string, string>>({});

  const transferring = ref(false);
  const ferryId = ref<string>("");
  /** 目标 key → 聚合进度（文件事件高频，只累计计数与当前文件，不保存逐文件列表） */
  const progress = ref<
    Record<
      string,
      {
        /** 当前/最近一个文件路径 */
        path: string;
        /** 当前文件已传字节 */
        bytes: number;
        /** 当前文件总字节（0 表示未知） */
        total: number;
        /** 当前阶段：file / done / skip */
        phase: string;
        /** 已完成文件数 */
        files: number;
        /** 已跳过条目数 */
        skipped: number;
        /** 已完成文件的累计字节（不含在途文件；面板展示时另加当前文件已传部分） */
        doneBytes: number;
      }
    >
  >({});
  const results = ref<FerryTargetResult[]>([]);
  const cancelled = ref(false);
  const notice = ref<string>("");
  /** 连续无进度事件的秒数：仅在传输中且超过 STALL_HINT_SECS 时大于 0，面板据此提示「停滞」 */
  const stalledSeconds = ref(0);
  /** 全局传输速率（字节/秒）：由各目标累计字节差分估算，约每 600ms 更新一次 */
  const speedBps = ref(0);

  const showBrowseDialog = ref(false);
  const browseMode = ref<"source" | "target">("source");
  /** 当前正在浏览的端点 key（source 模式用，决定用哪个 prepared sessionId 列目录） */
  const browseKey = ref<string>("");
  /** 本次浏览涉及的目标 key 列表（target 模式为全部选中目标） */
  const browseKeys = ref<string[]>([]);
  /** 目标 key → 展示名（弹窗多列标题用，由面板打开浏览时传入） */
  const browseLabels = ref<Record<string, string>>({});
  const showConflictDialog = ref(false);
  const pendingConflict = ref<FerryPendingConflict | null>(null);

  let unlisteners: UnlistenFn[] = [];
  let disposed = false;

  // ===== 临时提示（自动消失，避免错误提示一直挂在界面上） =====

  /** 通用提示存活时长：够读完一句错误，又不会永久占据面板。 */
  const NOTICE_TTL = 5000;
  /** 端点「连接失败」标记存活时长：比通用提示略长，便于对照列表定位失败端点。 */
  const ERROR_TTL = 8000;
  /** 停滞提示阈值：正常传输时后端每 100ms 最多推一次进度，连续这么久没有任何事件即视为停滞。 */
  const STALL_HINT_SECS = 30;
  /** 速率采样窗口：后端进度按 1MB/100ms 节流，取 600ms 做差分既不抖动又能反映真实速率。 */
  const SPEED_SAMPLE_MS = 600;
  /** 速率闲置阈值：超过这么久没有任何进度事件即认为流量中断，速率归零。 */
  const SPEED_IDLE_MS = 1500;

  let noticeTimer: ReturnType<typeof setTimeout> | null = null;
  const errorTimers = new Map<string, ReturnType<typeof setTimeout>>();
  /** 停滞看门狗：传输中每秒比对「最近一次进度事件时间」，事件恢复后自动清零。 */
  let watchdogTimer: ReturnType<typeof setInterval> | null = null;
  /** 最近一次收到进度事件的时间戳（毫秒）；非响应式，只供看门狗计算。 */
  let lastProgressAt = 0;

  /** 速率采样基线：时刻与当时的全局累计字节（非响应式，只供速率估算）。 */
  let speedSampleAt = 0;
  let speedSampleBytes = 0;
  /** 指数平滑后的速率（字节/秒）：抵消单次采样窗口内的抖动。 */
  let speedSmoothed = 0;

  /** 全局累计字节：已完成文件之和 + 各目标在途文件，口径与面板展示一致。 */
  const globalDoneBytes = (): number =>
    Object.values(progress.value).reduce(
      (sum, p) => sum + p.doneBytes + (p.phase === "file" ? p.bytes : 0),
      0,
    );

  /**
   * 用累计字节差分更新速率。
   *
   * 只在采样窗口（600ms）到达时算一次瞬时速率，再与上一次做 0.5 指数平滑：
   * 后端进度事件本身按 1MB/100ms 节流，直接按事件间隔算会剧烈跳变。
   */
  const sampleSpeed = () => {
    const now = Date.now();
    const total = globalDoneBytes();
    if (speedSampleAt === 0) {
      speedSampleAt = now;
      speedSampleBytes = total;
      return;
    }
    const elapsed = now - speedSampleAt;
    if (elapsed < SPEED_SAMPLE_MS) return;
    const instant = ((total - speedSampleBytes) * 1000) / elapsed;
    speedSmoothed = speedSmoothed === 0 ? instant : speedSmoothed * 0.5 + instant * 0.5;
    speedBps.value = Math.max(0, Math.round(speedSmoothed));
    speedSampleAt = now;
    speedSampleBytes = total;
  };

  /** 清空速率状态：新一轮开始、任务结束或流量中断时调用。 */
  const resetSpeed = () => {
    speedSampleAt = 0;
    speedSampleBytes = 0;
    speedSmoothed = 0;
    speedBps.value = 0;
  };

  /**
   * 统一提示入口：新提示重置计时，到点自动清空。
   *
   * `sticky` 用于失败类提示：错误信息不能被 5 秒计时吞掉，否则用户只看到
   * 进度区停在半路却没有任何原因（失败目标列表在面板下方，容易漏看）。
   */
  const setNotice = (message: string, sticky = false) => {
    notice.value = message;
    if (noticeTimer !== null) clearTimeout(noticeTimer);
    noticeTimer = null;
    if (message && !sticky) {
      noticeTimer = setTimeout(() => {
        notice.value = "";
        noticeTimer = null;
      }, NOTICE_TTL);
    }
  };

  /** 清空提示并撤销计时（面板关闭 / 新一轮操作前调用）。 */
  const clearNotice = () => {
    if (noticeTimer !== null) clearTimeout(noticeTimer);
    noticeTimer = null;
    notice.value = "";
  };

  /** 停止停滞看门狗并清空计数（传输结束 / 监听注销时调用）。 */
  const stopWatchdog = () => {
    if (watchdogTimer !== null) clearInterval(watchdogTimer);
    watchdogTimer = null;
    stalledSeconds.value = 0;
  };

  /** 启动停滞看门狗：每秒计算距上次进度事件的间隔，只有超过阈值才写入 stalledSeconds。 */
  const startWatchdog = () => {
    stopWatchdog();
    lastProgressAt = Date.now();
    watchdogTimer = setInterval(() => {
      const secs = Math.floor((Date.now() - lastProgressAt) / 1000);
      stalledSeconds.value = secs >= STALL_HINT_SECS ? secs : 0;
      // 长时间没有进度事件时速率必须归零：否则面板会一直挂着断流前的最后一个读数。
      if (speedSampleAt !== 0 && Date.now() - speedSampleAt >= SPEED_IDLE_MS) resetSpeed();
    }, 1000);
  };

  /** 标记端点连接失败，同时安排自动恢复为「可连接」；重试时先清旧标记。 */
  const setEndpointError = (key: string, message: string) => {
    clearEndpointError(key);
    errors.value[key] = message;
    errorTimers.set(
      key,
      setTimeout(() => {
        delete errors.value[key];
        errorTimers.delete(key);
      }, ERROR_TTL),
    );
  };

  /** 清除单个端点的失败标记与计时（重试开始 / 连接成功时调用）。 */
  const clearEndpointError = (key: string) => {
    const timer = errorTimers.get(key);
    if (timer !== undefined) clearTimeout(timer);
    errorTimers.delete(key);
    delete errors.value[key];
  };

  /** 读取某目标的有效路径：单独指定优先，否则继承共享默认值。 */
  const effectiveTargetPath = (key: string): string =>
    (targetPaths.value[key] ?? targetPath.value).trim();

  // ===== actions =====

  /** 构造 ferry_prepare 入参：凭据对主机只传 id，明文由后端从加密 KV 取回。 */
  const endpointOf = (candidate: FerryCandidate): FerryEndpointPayload => ({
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
        ? {
            keyData: candidate.ssh.keyData,
            passphrase: candidate.ssh.keyPassphrase,
          }
        : undefined,
    x11Forwarding: candidate.ssh?.x11Forwarding,
    x11Display: candidate.ssh?.x11Display,
    x11Cookie: candidate.ssh?.x11Cookie,
  });

  /** 准备端点：已连接会话复用 handle；未连接主机按需连接。返回可用于 SFTP 的 sessionId。 */
  const prepare = async (candidate: FerryCandidate): Promise<string | null> => {
    const existing = prepared.value[candidate.key];
    if (existing) return existing;
    if (connecting.value.includes(candidate.key)) return null;
    connecting.value.push(candidate.key);
    clearEndpointError(candidate.key);
    try {
      const sessionId = await invoke<string>("ferry_prepare", {
        endpoint: endpointOf(candidate),
      });
      prepared.value[candidate.key] = sessionId;
      clearEndpointError(candidate.key);
      return sessionId;
    } catch (err) {
      setEndpointError(candidate.key, String(err));
      setNotice(t("ferryStore.connectFailed", { name: candidate.label, msg: String(err) }));
      return null;
    } finally {
      connecting.value = connecting.value.filter((k) => k !== candidate.key);
    }
  };

  /** 单选源端点：同一端点不能既做源又做目标，设为源时从目标列表移除并清理其路径。 */
  const selectSource = (key: string) => {
    sourceKey.value = key;
    if (targetKeys.value.includes(key)) {
      targetKeys.value = targetKeys.value.filter((k) => k !== key);
      delete targetPaths.value[key];
    }
  };

  /** 多选目标端点（源端点不能同时作为目标，避免自己传自己）。 */
  const toggleTarget = (key: string) => {
    if (key === sourceKey.value) return;
    targetKeys.value = targetKeys.value.includes(key)
      ? targetKeys.value.filter((k) => k !== key)
      : [...targetKeys.value, key];
  };

  /** 替换某个目标块对应的机器：保持块位置，清理旧目标的路径覆盖。 */
  const replaceTarget = (oldKey: string, newKey: string) => {
    if (oldKey === newKey) return;
    const index = targetKeys.value.indexOf(oldKey);
    if (index < 0) return;
    if (newKey === sourceKey.value || targetKeys.value.includes(newKey)) return;
    const next = targetKeys.value.slice();
    next[index] = newKey;
    targetKeys.value = next;
    delete targetPaths.value[oldKey];
  };

  /** 清空全部选择（面板重新打开时调用，避免残留上一次的端点）。 */
  const clearSelection = () => {
    sourceKey.value = "";
    targetKeys.value = [];
    sourcePath.value = "";
    targetPath.value = "";
    targetPaths.value = {};
    browseKeys.value = [];
    browseLabels.value = {};
    progress.value = {};
    results.value = [];
    clearNotice();
    cancelled.value = false;
  };

  /** 开始摆渡：确保所有选中端点就绪，再一次性提交给后端后台任务。 */
  const start = async (find: (key: string) => FerryCandidate | undefined) => {
    if (transferring.value) return;
    const source = find(sourceKey.value);
    if (!source) {
      setNotice(t("ferryStore.needSource"));
      return;
    }
    if (!sourcePath.value.trim()) {
      setNotice(t("ferryStore.needSourcePath"));
      return;
    }
    if (targetKeys.value.length === 0) {
      setNotice(t("ferryStore.needTarget"));
      return;
    }
    // 逐目标校验：每台机器可单独指定路径，未指定的继承共享默认值。
    if (targetKeys.value.some((key) => !effectiveTargetPath(key))) {
      setNotice(t("ferryStore.needTargetPath"));
      return;
    }
    const sourceSession = await prepare(source);
    if (!sourceSession) return;

    const targets: { key: string; label: string; sessionId: string; path: string }[] = [];
    for (const key of targetKeys.value) {
      const candidate = find(key);
      if (!candidate) continue;
      const sid = await prepare(candidate);
      if (!sid) return;
      targets.push({
        key: candidate.key,
        label: candidate.label,
        sessionId: sid,
        path: effectiveTargetPath(candidate.key),
      });
    }
    if (targets.length === 0) return;

    const id = newFerryId();
    ferryId.value = id;
    transferring.value = true;
    cancelled.value = false;
    clearNotice();
    progress.value = {};
    results.value = [];
    resetSpeed();
    // 传输期间每秒比对进度事件时间：长时间没有任何事件时面板提示「停滞」，事件恢复即自动清零
    startWatchdog();
    try {
      await invoke("ferry_start", {
        params: {
          ferryId: id,
          sourceSessionId: sourceSession,
          sourcePath: sourcePath.value.trim(),
          targets,
        },
      });
    } catch (err) {
      transferring.value = false;
      stopWatchdog();
      setNotice(t("ferryStore.startFailed", { msg: String(err) }));
    }
  };

  /** 取消当前摆渡（后端在下一个 256KB 块边界退出）。 */
  const cancel = async () => {
    if (!ferryId.value) return;
    try {
      await invoke("ferry_cancel", { ferryId: ferryId.value });
    } catch (err) {
      setNotice(t("ferryStore.cancelFailed", { msg: String(err) }));
    }
  };

  /** 提交冲突决策，后端任务从挂起处继续。 */
  const resolveConflict = async (decision: FerryDecision) => {
    const pending = pendingConflict.value;
    if (!pending || !ferryId.value) return;
    showConflictDialog.value = false;
    pendingConflict.value = null;
    try {
      await invoke("ferry_resolve", {
        ferryId: ferryId.value,
        conflictId: pending.conflictId,
        decision,
      });
    } catch (err) {
      // 提交失败时恢复弹窗，避免后端任务一直停在冲突等待处。
      pendingConflict.value = pending;
      showConflictDialog.value = true;
      setNotice(t("ferryStore.resolveFailed", { msg: String(err) }));
    }
  };

  /** 打开浏览弹窗：target 模式传入全部目标 key，弹窗内按 key 分列同步浏览。 */
  const openBrowse = (
    mode: "source" | "target",
    keys: string[],
    labels: Record<string, string> = {},
  ) => {
    browseMode.value = mode;
    browseKeys.value = keys.slice();
    browseLabels.value = { ...labels };
    browseKey.value = keys[0] ?? "";
    showBrowseDialog.value = true;
  };

  /** SFTP 列目录：返回条目与错误文本，由调用方决定展示方式（多列浏览需逐列显示错误）。 */
  const listDirectoryResult = async (
    sessionId: string,
    path: string,
  ): Promise<{ entries: FerrySftpEntry[]; error: string }> => {
    try {
      return { entries: await invoke<FerrySftpEntry[]>("sftp_list", { sessionId, path }), error: "" };
    } catch (err) {
      return { entries: [], error: String(err) };
    }
  };

  /** source 单列浏览的便捷封装：失败弹短暂提示并返回空列表。 */
  const listDirectory = async (sessionId: string, path: string): Promise<FerrySftpEntry[]> => {
    const result = await listDirectoryResult(sessionId, path);
    if (result.error) setNotice(t("ferryStore.listDirFailed", { msg: result.error }));
    return result.entries;
  };

  /** source 模式浏览完成：把选中的路径写回源输入框并关窗。 */
  const applyBrowsePath = (path: string) => {
    sourcePath.value = path;
    showBrowseDialog.value = false;
  };

  /** 设置单个目标的路径覆盖（弹窗确定时逐目标调用）。 */
  const setTargetPath = (key: string, path: string) => {
    targetPaths.value[key] = path;
  };

  /** 多目标浏览完成：一次性写入各目标的路径并关窗。 */
  const applyBrowsePaths = (paths: Record<string, string>) => {
    for (const [key, path] of Object.entries(paths)) setTargetPath(key, path);
    showBrowseDialog.value = false;
  };

  /** 把某个路径应用到本次全部选中目标（弹窗列内「应用到全部」）。 */
  const applyTargetPathToAll = (path: string) => {
    for (const key of targetKeys.value) setTargetPath(key, path);
  };

  /** 清空所有逐目标覆盖，全部回退到共享默认路径。 */
  const clearTargetPathOverrides = () => {
    targetPaths.value = {};
  };

  /** 回收所有 ferry 自建连接（fe_ 前缀）；已打开会话的 handle 不受影响。 */
  const releasePrepared = async () => {
    for (const sid of Object.values(prepared.value)) {
      if (!sid.startsWith("fe_")) continue;
      try {
        await invoke("ferry_release", { sessionId: sid });
      } catch (err) {
        console.warn("ferry_release failed:", err);
      }
    }
    prepared.value = {};
  };

  // ===== 后端事件回调（由 App.vue 统一注册/注销监听） =====

  const onProgress = (payload: FerryProgressPayload) => {
    if (payload.ferryId !== ferryId.value) return;
    // 收到任何进度事件（含 done/skip）都说明链路还在动，重置停滞看门狗
    lastProgressAt = Date.now();
    if (stalledSeconds.value !== 0) stalledSeconds.value = 0;
    // 每个目标只保留一份聚合状态：文件事件只更新当前文件，done/skip 累加计数。
    const current = progress.value[payload.targetKey] ?? {
      path: "",
      bytes: 0,
      total: 0,
      phase: "file",
      files: 0,
      skipped: 0,
      doneBytes: 0,
    };
    if (payload.phase === "done") {
      current.files += 1;
      current.doneBytes += payload.bytes;
    } else if (payload.phase === "skip") {
      current.skipped += 1;
    } else {
      // 正在传输：更新当前文件的已传字节与总量
      current.bytes = payload.bytes;
      current.total = payload.total;
    }
    current.path = payload.path;
    current.phase = payload.phase;
    // 整体替换对象，确保 Vue 能感知嵌套字段变化
    progress.value[payload.targetKey] = { ...current };
    // 任一目标产生进度都会推动全局累计字节，速率据此更新
    sampleSpeed();
  };

  const onConflict = (payload: FerryConflictPayload) => {
    if (payload.ferryId !== ferryId.value) return;
    pendingConflict.value = {
      conflictId: payload.conflictId,
      targetKey: payload.targetKey,
      path: payload.path,
      srcSize: payload.srcSize,
      dstSize: payload.dstSize,
    };
    showConflictDialog.value = true;
  };

  const onDone = (payload: FerryDonePayload) => {
    if (payload.ferryId !== ferryId.value) return;
    transferring.value = false;
    stopWatchdog();
    resetSpeed();
    cancelled.value = payload.cancelled;
    results.value = payload.results;
    const failed = payload.results.filter((r) => !r.ok && r.message !== "已取消").length;
    // 失败信息常驻（sticky）：进度区会停在最后一个文件的百分比，错误不能再被 5 秒计时吞掉
    setNotice(
      payload.cancelled
        ? t("ferryStore.cancelled")
        : failed > 0
          ? t("ferryStore.finishedWithFailures", { count: failed })
          : t("ferryStore.done"),
      failed > 0,
    );
  };

  const onError = (payload: FerryErrorPayload) => {
    if (payload.ferryId !== ferryId.value) return;
    transferring.value = false;
    stopWatchdog();
    resetSpeed();
    setNotice(t("ferryStore.failed", { msg: payload.message }), true);
  };

  /** 注册 ferry 事件监听（App.vue onMounted 调用一次）。
   *  Tauri v2 事件名不允许包含 `.`，统一改用连字符；
   *  逐个注册并捕获异常，避免单个事件失败导致后续事件全部监听不到。 */
  const bindEvents = () => {
    const add = async <T>(name: string, handler: (event: { payload: T }) => void) => {
      try {
        const unlisten = await listen<T>(name, handler);
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      } catch (err) {
        console.warn(`listen ${name} failed:`, err);
      }
    };
    // 进度事件节流由后端控制（1MB/100ms），这里只做一次浅赋值，不合并大对象。
    void add<FerryProgressPayload>("ferry-progress", (e) => onProgress(e.payload));
    void add<FerryConflictPayload>("ferry-conflict", (e) => onConflict(e.payload));
    void add<FerryDonePayload>("ferry-done", (e) => onDone(e.payload));
    void add<FerryErrorPayload>("ferry-error", (e) => onError(e.payload));
  };

  /** 对称注销全部事件监听（App.vue onUnmounted 调用）。 */
  const unbindEvents = () => {
    disposed = true;
    for (const unlisten of unlisteners) unlisten();
    unlisteners = [];
    stopWatchdog();
    clearNotice();
    for (const key of [...errorTimers.keys()]) clearEndpointError(key);
  };

  /** 供组件主动展示短暂提示（统一走自动消失入口，禁止直接改 notice）。 */
  const showNotice = setNotice;

  return {
    // state
    sourceKey,
    targetKeys,
    sourcePath,
    targetPath,
    targetPaths,
    effectiveTargetPath,
    prepared,
    connecting,
    errors,
    transferring,
    ferryId,
    progress,
    results,
    cancelled,
    notice,
    stalledSeconds,
    speedBps,
    showBrowseDialog,
    browseMode,
    browseKey,
    browseKeys,
    browseLabels,
    showConflictDialog,
    pendingConflict,
    // actions
    prepare,
    selectSource,
    toggleTarget,
    replaceTarget,
    clearSelection,
    start,
    cancel,
    resolveConflict,
    openBrowse,
    listDirectory,
    listDirectoryResult,
    applyBrowsePath,
    setTargetPath,
    applyBrowsePaths,
    applyTargetPathToAll,
    clearTargetPathOverrides,
    showNotice,
    releasePrepared,
    bindEvents,
    unbindEvents,
  };
});
