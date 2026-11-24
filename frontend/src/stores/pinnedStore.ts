/**
 * Pinned Store —— 连接「钉住」：保存连接的工作状态，下次启动自动恢复
 *
 * 模型：钉住的对象是「一条连接」（主机 + 本地 shell 种类）；快照字段为所属主机、
 * 本地 shell 种类（SSH 为空）、最近所在目录、tab 名字。
 * 语义：用户主动关闭被钉住的 tab（×、关闭连接、关闭主机）或手动取消钉住时删除快照；
 * 会话被动结束（断线、应用退出触发的 session-ended）不删快照，留待下次启动恢复。
 *
 * 数据流：
 * - 钉住：右键连接 → 按当前 tab 建快照落盘（pinned.json，经 Rust command）；
 * - 运行期：每 10s 扫描一次已钉住的 tab，刷新目录与名字（CMD/PowerShell 查进程真实 cwd，
 *   SSH / Git Bash / WSL 走前端 cd 跟踪链路）——磁盘上永远是最近状态，无需「退出保存」钩子；
 * - 恢复：App.vue 在主机列表加载完成后调用 restore()，逐条重开 tab、还原名字并 cd
 *   进保存的目录（本地经 create_session 的 cwd，SSH 经 create_ssh_session 的远端起始目录）。
 *   主机暂不可用时快照原样保留，不因一次性恢复失败而丢失收藏。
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
/** 落盘防抖（ms）：仅 sweep 周期刷新目录用，连续变化只写最后一次 */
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

  /** 实际写盘：整体覆盖提交（数据量小，几条快照）。取消未执行的防抖，避免旧值覆盖新值 */
  const persistNow = () => {
    if (saveTimer !== undefined) {
      window.clearTimeout(saveTimer);
      saveTimer = undefined;
    }
    invoke("set_pinned_connections", { items: pinned.value }).catch((e) =>
      console.warn("set_pinned_connections failed:", e),
    );
  };

  /** 防抖落盘：仅用于 sweep 周期刷新目录，避免连读抖动反复写盘 */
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
   * - SSH / Git Bash / WSL：前端 cd 跟踪链路（termRegistry）。这些 shell 的进程 cwd
   *   不随 chdir 变化；SSH 的 sftp_cwd 也只返回会话起始 home，均不能代表当前目录。
   */
  const liveCwdCache = new Map<string, string>();
  const resolveCwd = (tab: TermTab): string => {
    const sid = tab.sessionId ?? tab.id;
    // CMD/PowerShell 的 Win32 进程 cwd 随 cd 同步，PEB 查询最准
    if (!tab.ssh && tab.shell && PEB_CWD_SHELLS.has(tab.shell)) {
      return liveCwdCache.get(sid) ?? getSessionCwd(sid) ?? tab.cwd ?? "";
    }
    // SSH / Git Bash / WSL：以终端提交 cd 时记录的目录为准（与文件面板开关解耦）
    return getSessionCwd(sid) ?? liveCwdCache.get(sid) ?? tab.cwd ?? "";
  };

  /**
   * 周期扫描：逐条核对运行期映射与已钉住的快照——
   * - tab 已不存在（如会话被动结束后映射残留）→ 只清运行期映射，快照保留供启动恢复；
   * - tab 存在 → 现查最新目录并刷新快照（目录/名字变化才落盘，避免无谓写盘）。
   */
  const sweep = async () => {
    let changed = false;
    for (const [sid, pinId] of [...sessionPins.entries()]) {
      const hit = findTabBySessionId(sid);
      const item = pinned.value.find((p) => p.id === pinId);
      if (!hit || !item) {
        // 快照常驻：仅解绑运行期映射，不删除 pinned.json 里的收藏
        sessionPins.delete(sid);
        continue;
      }
      const tab = hit.tab;
      // 只有 CMD/PowerShell 需要现查进程 cwd；其余 shell 的进程 cwd 不随 cd 变化
      if (!tab.ssh && tab.shell && PEB_CWD_SHELLS.has(tab.shell)) {
        const live = await invoke<string | null>("session_cwd", { sessionId: sid }).catch(() => null);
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
    persistNow();
    // 钉住即扫一轮：CMD/PowerShell 的真实目录现查补齐（首查前先回落起始目录）
    void sweep();
  };

  /** 按快照 id 解除钉住（唯一删除入口）：删快照并清掉所有指向它的运行期映射 */
  const unpinById = (pinId: string) => {
    pinned.value = pinned.value.filter((p) => p.id !== pinId);
    for (const [sid, id] of [...sessionPins.entries()]) {
      if (id === pinId) sessionPins.delete(sid);
    }
    persistNow();
  };

  /** 解除钉住指定会话（会话树右键菜单入口） */
  const unpinSession = (sessionId: string) => {
    const pinId = sessionPins.get(sessionId);
    sessionPins.delete(sessionId);
    if (pinId) unpinById(pinId);
  };

  /**
   * 会话改名后同步已钉住的快照 title 并立即落盘。
   * 由 sessionStore.renameSession 改名成功后调用——否则要等下一轮 10s sweep 才写盘，
   * 改名后马上退出应用会丢掉新名字（恢复时还是旧名）。非钉住会话调用为 no-op。
   */
  const renameBySession = (sessionId: string, title: string) => {
    const pinId = sessionPins.get(sessionId);
    if (!pinId) return;
    const item = pinned.value.find((p) => p.id === pinId);
    if (!item || item.title === title) return;
    item.title = title;
    persistNow();
  };

  /** 终端 tab 主动关闭回调（paneStore.closeTab 默认路径）：清运行期映射并删快照。
   *  会话被动结束（session-ended）走 closeTab(clearPin=false)，不调本函数，快照保留供启动恢复。 */
  const onTabClosed = (sessionId: string | undefined) => {
    if (!sessionId) return;
    unpinSession(sessionId);
  };

  /**
   * 按单条快照重开 tab，返回新 sessionId；主机已删除 / 类型无法判定返回 null。
   * - 本地 shell 主机：用主机当前 shell 权威值（快照 shell 仅作预设主机兜底），
   *   目录作为起始工作目录传给 create_session；
   * - SSH 主机：用主机配置重建连接参数，目录作为远端起始目录传给 create_ssh_session；
   * - tab 名字原样还原（含序号前缀）。
   */
  const restoreOne = (item: PinnedConnection): string | null => {
    const session = useSessionStore();
    const pane = usePaneStore();
    const host: Host | null = session.findHostById(item.hostId);
    if (!host) return null;
    let sid: string | null = null;
    // 本地 shell 主机的 shell 以主机为准（detect_local_shells 只种可用项）；
    // 手动预设的本地主机无 host.shell，用快照里保存的 shell 兜底
    const shell = host.shell ?? (host.hostType === "local" ? item.shell || undefined : undefined);
    if (shell) {
      sid = pane.openTerminalForHost({
        id: host.id,
        name: host.name,
        shell,
        cwd: item.cwd || undefined,
      });
    } else if (host.hostType === "ssh" && host.address) {
      sid = pane.openTerminalForHost({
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
    }
    if (!sid) return null;
    if (item.title) pane.renameTab(sid, item.title);
    sessionPins.set(sid, item.id);
    return sid;
  };

  /**
   * 启动恢复：主机列表就绪后（App.vue 调用）按快照逐条重开 tab。
   * 主机暂不可用的快照原样保留（不丢弃），不因一次性恢复失败丢失收藏；
   * 恢复出的 tab 已由 restoreOne 重新登记 sessionPins，后续 sweep 可继续跟踪目录与名字。
   */
  const restore = () => {
    for (const item of pinned.value) restoreOne(item);
    startAutoSave();
  };

  return {
    pinned,
    sessionPins,
    load,
    isPinned,
    pinSession,
    unpinById,
    unpinSession,
    renameBySession,
    onTabClosed,
    restore,
    startAutoSave,
  };
});
