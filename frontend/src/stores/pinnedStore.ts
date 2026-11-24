/**
 * Pinned Store —— 连接「钉住」：把已开终端的连接状态持久化，下次启动自动恢复
 *
 * 模型：钉住的对象是「连接列表里的具体连接」（主机下的会话节点），每条快照 = 一个 tab。
 * 快照字段：所属主机、本地 shell 种类（SSH 为空）、最近所在目录、tab 名字。
 *
 * 数据流：
 * - 钉住：右键连接 → 按当前 tab 建快照落盘（pinned.json，经 Rust command）；
 * - 运行期：每 10s 扫描一次已钉住的 tab，刷新目录与名字（CMD/PowerShell 查进程真实 cwd，
 *   SSH 查 sftp_cwd，Git Bash/WSL 走前端 cd 跟踪链路）——因此应用关闭时磁盘上永远是
 *   最近状态，无需专门的「退出保存」钩子；关 tab 时解除钉住（钉住跟随「当前打开的连接」）；
 * - 启动恢复：App.vue 在主机列表加载完成后调用 restore()，逐条重开 tab、还原名字并 cd
 *   进保存的目录（本地经 create_session 的 cwd，SSH 经 create_ssh_session 的远端起始目录）。
 *
 * 为什么不用 config.yaml：config.yaml 每次保存由带注释模板整体重写，高频变动的钉住数据
 * 会把模板搅乱；独立 pinned.json 读写互不干扰（Rust 侧 pinned.rs）。
 */
import { defineStore } from "pinia";
import { reactive, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore, type TermTab } from "./paneStore";
import { useSessionStore, type Host } from "./sessionStore";
import { getSessionCwd } from "./termRegistry";

/** 单条钉住的连接快照（字段与 Rust pinned::PinnedConnection 对齐） */
export interface PinnedConnection {
  /** 稳定 id（解除钉住 / 恢复映射用） */
  id: string;
  /** 所属主机 id */
  hostId: string;
  /** 本地 shell 种类（cmd/gitbash/wsl-<发行版>…）；SSH 会话为空串 */
  shell?: string;
  /** 最近一次记录的所在目录（本地为本地路径、SSH 为远端路径）；空 = 未记录 */
  cwd?: string;
  /** 保存时的 tab 名字（恢复时原样还原） */
  title: string;
}

/** 需要查进程真实 cwd 的 shell：chdir 会同步到 Win32 进程 cwd，PEB 查询最准。
 *  Git Bash(MSYS2)/WSL 进程 cwd 不随 cd 变化，查了是启动时的旧值，必须排除。 */
const PEB_CWD_SHELLS = new Set(["cmd", "powershell", "pwsh"]);

/** 目录同步周期（ms）：关闭应用前的最后一次刷新最多滞后该时长 */
const SWEEP_INTERVAL_MS = 10_000;
/** 落盘防抖（ms）：连学多个目录变化只写最后一次 */
const PERSIST_DEBOUNCE_MS = 300;

let seq = 0;

export const usePinnedStore = defineStore("pinned", () => {
  /** 持久化快照列表（pinned.json 的前端镜像） */
  const pinned = ref<PinnedConnection[]>([]);
  /** 运行期映射：sessionId → 快照 id（钉住 / 恢复时登记，tab 关闭即解除）。
   *  reactive Map：连接树的钉住标识 / 右键菜单文案据此响应式刷新。 */
  const sessionPins = reactive(new Map<string, string>());

  let saveTimer: number | undefined;
  let sweepTimer: number | undefined;

  /** 防抖落盘：整体覆盖提交（数据量小，几条快照） */
  const persist = () => {
    if (saveTimer !== undefined) window.clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => {
      saveTimer = undefined;
      invoke("set_pinned_connections", { items: pinned.value }).catch((e) =>
        console.warn("set_pinned_connections failed:", e),
      );
    }, PERSIST_DEBOUNCE_MS);
  };

  /** 启动加载（App.vue 在恢复前调用；失败按空列表继续，不阻断启动） */
  const load = async () => {
    try {
      const items = await invoke<PinnedConnection[]>("get_pinned_connections");
      pinned.value = Array.isArray(items) ? items : [];
    } catch (e) {
      console.warn("get_pinned_connections failed:", e);
      pinned.value = [];
    }
  };

  const isPinned = (sessionId: string): boolean => sessionPins.has(sessionId);

  /** 由会话 id 定位主区 tab：本地会话 id = tab.id，SSH 会话 id = tab.sessionId */
  const findTabBySessionId = (sessionId: string): { paneId: string; tab: TermTab } | null =>
    usePaneStore().collectTabs().find(
      (x) => x.tab.sessionId === sessionId || x.tab.id === sessionId,
    ) ?? null;

  /**
   * 读取 tab 当前所在目录（尽力而为，取不到回退 tab 创建时记录的起始目录）：
   * - CMD/PowerShell：进程真实 cwd（PEB，脚本内 cd 也能跟上），值由 sweep 现查后缓存；
   * - Git Bash/WSL：前端 cd 跟踪链路（termRegistry，文件面板跟随过才有记录）；
   * - SSH：sftp_cwd 现查远端目录（sweep 内异步执行），失败回退 cd 跟踪。
   */
  const liveCwdCache = new Map<string, string>();
  const resolveCwd = (tab: TermTab): string => {
    const sid = tab.sessionId ?? tab.id;
    if (tab.ssh || !tab.shell) return liveCwdCache.get(sid) ?? getSessionCwd(sid) ?? tab.cwd ?? "";
    if (PEB_CWD_SHELLS.has(tab.shell)) return liveCwdCache.get(sid) ?? tab.cwd ?? "";
    return getSessionCwd(sid) ?? tab.cwd ?? "";
  };

  /**
   * 周期扫描：逐条核对已钉住的会话——
   * - tab 已被关闭 → 解除钉住（钉住跟随「当前打开的连接」，关闭前的状态已持续保存）；
   * - tab 存在 → 现查最新目录并刷新快照（目录/名字变化才落盘，避免无谓写盘）。
   */
  const sweep = async () => {
    let changed = false;
    for (const [sid, pinId] of [...sessionPins.entries()]) {
      const hit = findTabBySessionId(sid);
      const item = pinned.value.find((p) => p.id === pinId);
      if (!hit || !item) {
        sessionPins.delete(sid);
        if (item) {
          pinned.value = pinned.value.filter((p) => p.id !== pinId);
          changed = true;
        }
        continue;
      }
      const tab = hit.tab;
      // 现查目录：本地控制台 shell 走进程 cwd，SSH 走 sftp_cwd（失败静默回退旧值）
      if (!tab.ssh && tab.shell && PEB_CWD_SHELLS.has(tab.shell)) {
        const live = await invoke<string | null>("session_cwd", { sessionId: sid }).catch(() => null);
        if (live) liveCwdCache.set(sid, live);
      } else if (tab.ssh) {
        const live = await invoke<string>("sftp_cwd", { sessionId: sid }).catch(() => "");
        if (live) liveCwdCache.set(sid, live);
      }
      const cwd = resolveCwd(tab);
      if (item.cwd !== cwd) {
        item.cwd = cwd;
        changed = true;
      }
      if (item.title !== tab.title) {
        item.title = tab.title;
        changed = true;
      }
    }
    if (changed) persist();
  };

  /** 启动周期扫描（restore 末尾调用一次；重复调用安全） */
  const startAutoSave = () => {
    if (sweepTimer !== undefined) return;
    sweepTimer = window.setInterval(() => void sweep(), SWEEP_INTERVAL_MS);
  };

  /** 钉住指定会话：按当前 tab 建快照（主机 / shell / 目录 / 名字），立即扫描一次补齐目录 */
  const pinSession = (sessionId: string) => {
    if (sessionPins.has(sessionId)) return;
    const hit = findTabBySessionId(sessionId);
    if (!hit) return;
    const tab = hit.tab;
    if (tab.kind === "broadcast" || !tab.hostId) return;
    const item: PinnedConnection = {
      id: `p_${Date.now()}_${seq++}`,
      hostId: tab.hostId,
      shell: tab.shell ?? "",
      cwd: resolveCwd(tab),
      title: tab.title,
    };
    pinned.value.push(item);
    sessionPins.set(sessionId, item.id);
    persist();
    // 钉住即扫一轮：CMD/PowerShell / SSH 的真实目录现查补齐（首查前先回落起始目录）
    void sweep();
  };

  /** 解除钉住指定会话：删快照 + 清映射 */
  const unpinSession = (sessionId: string) => {
    const pinId = sessionPins.get(sessionId);
    sessionPins.delete(sessionId);
    if (!pinId) return;
    pinned.value = pinned.value.filter((p) => p.id !== pinId);
    persist();
  };

  /** tab 关闭回调（paneStore.closeTab 调用）：已钉住的会话随 tab 关闭一起解除 */
  const onTabClosed = (sessionId: string | undefined) => {
    if (!sessionId || !sessionPins.has(sessionId)) return;
    unpinSession(sessionId);
  };

  /**
   * 启动恢复：主机列表就绪后（App.vue 调用）按快照逐条重开 tab——
   * - 本地 shell 主机：用主机当前的 shell 权威值（快照里的 shell 仅作预设主机兜底），
   *   目录作为起始工作目录传给 create_session；
   * - SSH 主机：用主机配置重建连接参数，目录作为远端起始目录传给 create_ssh_session；
   * - tab 名字原样还原（含序号前缀）。
   * 主机已删除 / shell 已不可用 / 无法判定的快照直接丢弃（主机不在了没有恢复意义）。
   */
  const restore = () => {
    const session = useSessionStore();
    const pane = usePaneStore();
    const keep: PinnedConnection[] = [];
    for (const item of pinned.value) {
      const host: Host | null = session.findHostById(item.hostId);
      if (!host) continue;
      // 本地 shell 主机的 shell 以主机为准（detect_local_shells 只种可用项）；
      // 手动预设的本地主机无 host.shell，用快照里保存的 shell 兜底
      const shell = host.shell ?? (host.hostType === "local" ? item.shell || undefined : undefined);
      if (shell) {
        const sid = pane.openTerminalForHost({
          id: host.id,
          name: host.name,
          shell,
          cwd: item.cwd || undefined,
        });
        if (item.title) pane.renameTab(sid, item.title);
        sessionPins.set(sid, item.id);
        keep.push(item);
        continue;
      }
      if (host.hostType === "ssh" && host.address) {
        const sid = pane.openTerminalForHost({
          id: host.id,
          name: host.name,
          cwd: item.cwd || undefined,
          ssh: {
            host: host.address.trim(),
            port: host.port || 22,
            user: (host.user || "").trim(),
            password: host.password || "",
            group: host.group ?? "",
            displayName: host.name,
            keyId: host.keyId,
            keyData: host.keyData,
            keyPassphrase: host.keyPassphrase,
            x11Forwarding: host.x11Forwarding,
            x11Display: host.x11Display,
            x11Cookie: host.x11Cookie,
          },
        });
        if (item.title) pane.renameTab(sid, item.title);
        sessionPins.set(sid, item.id);
        keep.push(item);
      }
    }
    if (keep.length !== pinned.value.length) {
      pinned.value = keep;
      persist();
    }
    startAutoSave();
  };

  return {
    pinned,
    sessionPins,
    load,
    isPinned,
    pinSession,
    unpinSession,
    onTabClosed,
    restore,
    startAutoSave,
  };
});
