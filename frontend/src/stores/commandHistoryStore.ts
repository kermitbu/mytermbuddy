/**
 * commandHistoryStore —— 命令历史（跨 pane 搜索 + 一键重执行）
 *
 * 采集方式：TerminalCanvas 在按键发送时维护当前命令行缓冲，Enter 时以终端画面上的
 * 实际输入行为准（可覆盖 shell 侧 Tab 补全/预测补全这类不经过 keydown 的字符），
 * 因此天然覆盖所有 pane / 所有会话（跨 pane 统一存储）。
 *
 * 存储：后端 SQLite（history.db，与 config.yaml 同目录、同一「便携优先」策略）。
 * 说明：这是「输入回显」级别的近似记录；行内编辑（把光标移到中间再改）与多行命令
 * 无法从画面可靠还原，此时回退按键缓冲。作为快速重执行列表足够，精确语义应由
 * shell 自己的 history 提供。
 */
import { defineStore } from "pinia";
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { HistoryTrie } from "../lib/historyTrie";

/** 一条命令历史（字段与 Rust HistoryEntry 对齐，camelCase） */
export interface HistoryEntry {
  /** 数据库自增 id（列表 key，不参与业务） */
  id: number;
  /** 命令原文（已 trim） */
  command: string;
  /** 来源会话 id（可能为空：群发/已关闭会话） */
  sessionId?: string;
  /** 来源 shell 类型（cmd / gitbash / powershell / ssh …；空串=旧数据未知） */
  shell: string;
  /** 执行时间（毫秒） */
  time: number;
  /** 该命令累计执行次数（1=首次；面板据此标记高频命令） */
  useCount: number;
  /** 是否为 AI 模式输入的提示词（面板显示机器人图标，且不进入 shell 补全） */
  ai?: boolean;
}

/** 历史面板展示上限（与后端 LIST_LIMIT 保持一致） */
const MAX_ENTRIES = 500;
/** 命令补全集上限（与后端 FREQUENT_LIMIT 保持一致） */
const FREQUENT_LIMIT = 5000;

/** 去重键：同一条命令在「不同 shell」中是两条独立记录，各自累计次数 */
export const entryKey = (command: string, shell: string): string => `${shell}\u0000${command}`;

/** 归一 shell 标识（统一小写，避免 PowerShell / powershell 分裂成两种） */
const normalizeShell = (shell?: string): string => (shell ?? "").trim().toLowerCase();

/**
 * shell 标识 → 5 类之一：cmd / powershell / gitbash / wsl / ssh（与后端 `shell_class` 一致）。
 * WSL 各发行版（wsl-ubuntu-24.04…）统一算 wsl；本地 bash 视为 Git Bash；未知来源返回空串。
 * 补全时只展示「与当前会话同一类」的命令，避免在 CMD 里提示 Git Bash 的历史。
 */
export const shellClass = (shell?: string): string => {
  const s = normalizeShell(shell);
  if (!s) return "";
  if (s.startsWith("wsl")) return "wsl";
  if (s.startsWith("ssh")) return "ssh";
  if (s === "cmd") return "cmd";
  if (s.includes("powershell") || s === "pwsh") return "powershell";
  if (s.includes("gitbash") || s.includes("git_bash") || s === "bash") return "gitbash";
  return "";
};

/**
 * shell 类型 → 界面短标签（弹窗徽标 / 历史面板用）。
 * 空串表示旧数据未记录来源，返回空串让调用方隐藏徽标。
 */
export const shellLabel = (shell?: string): string => {
  const known: Record<string, string> = {
    cmd: "CMD",
    powershell: "PS",
    gitbash: "Bash",
    wsl: "WSL",
    ssh: "SSH",
  };
  return known[shellClass(shell)] ?? "";
};

export const useCommandHistoryStore = defineStore("commandHistory", () => {
  /** 最新在前（面板用，最多 500 条） */
  const entries = ref<HistoryEntry[]>([]);
  /** 是否已从数据库加载过（避免重复拉取） */
  let loaded = false;
  /** 高频命令前缀树（普通变量：只被输入逻辑读取，不需要响应式） */
  let trie: HistoryTrie | null = null;
  /** 乐观条目 id 序列（每次 add 自增，保证每条乐观占位唯一，不落库时也是唯一的） */
  let optSeq = 0;

  /** 重建前缀树；传入顺序无关，节点内会按使用次数归位 */
  const buildTrie = (list: HistoryEntry[]) => {
    trie = new HistoryTrie();
    // AI 提示词不是 shell 命令，不参与输入补全
    trie.build(list.filter((e) => !e.ai));
  };

  /**
   * 空闲时段补全高频命令集（最多 5000 条）。
   *
   * 全量高频集跨 IPC 传输大 JSON + 主线程同步建前缀树，放到空闲时段；
   * 先只用最近 500 条建一棵可用的小树，这里再补齐全量候选。
   */
  const loadFrequentInIdle = () => {
    const run = async () => {
      try {
        const frequent = await invoke<HistoryEntry[]>("history_frequent", {
          limit: FREQUENT_LIMIT,
        });
        // 加载期间用户可能已执行新命令，合并后再建树，避免丢掉这批候选
        const merged = new Map<string, HistoryEntry>();
        for (const e of frequent) merged.set(entryKey(e.command, e.shell), e);
        for (const e of entries.value) {
          const key = entryKey(e.command, e.shell);
          if (!merged.has(key)) merged.set(key, e);
        }
        buildTrie([...merged.values()]);
      } catch (err) {
        console.warn("加载高频命令失败：", err);
      }
    };
    const idle = (
      window as unknown as {
        requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number;
      }
    ).requestIdleCallback;
    if (typeof idle === "function") {
      idle.call(window, () => void run(), { timeout: 2000 });
    } else {
      window.setTimeout(() => void run(), 0);
    }
  };

  /** 加载中的 Promise：并发触发时复用，避免重复 IPC */
  let loading: Promise<void> | null = null;

  /**
   * 按需加载历史（启动期不调用）：首个终端挂载 / 历史面板打开 / 首次补全或写入时触发。
   * - 先拉最近 500 条建小前缀树并填充面板，全量高频集留到空闲时段；
   * - 后端每次 INSERT 新记录，单条 use_count=1；前端按 command+shell 聚合累计次数；
   * - 加载期间用户可能已提交命令，乐观条目（负 id）保留在最前，list 追加在后，完整时间线。
   */
  const ensureLoaded = (): Promise<void> => {
    if (loaded) return Promise.resolve();
    if (loading) return loading;
    loading = (async () => {
      try {
        const list = await invoke<HistoryEntry[]>("history_list");
        // 后端每次 INSERT 新记录，单条 use_count=1；前端按 command+shell 聚合累计次数
        const useCountMap = new Map<string, number>();
        for (const e of list) {
          const k = entryKey(e.command, e.shell);
          useCountMap.set(k, (useCountMap.get(k) ?? 0) + 1);
        }
        const enriched = list.map((e) => ({
          ...e,
          useCount: useCountMap.get(entryKey(e.command, e.shell)) ?? 1,
        }));
        // 乐观条目（id<0）保留在最前，list 追加在后——后端不去重，时间线完整保留
        const pending = entries.value.filter((e) => e.id < 0);
        entries.value = [...pending, ...enriched].slice(0, MAX_ENTRIES);
        loaded = true;
      } catch (err) {
        console.warn("加载命令历史失败：", err);
      }
      // 失败时也用内存已有条目建树（至少让补全可用），并允许下次重试
      buildTrie(entries.value);
      if (loaded) loadFrequentInIdle();
    })().finally(() => {
      loading = null;
    });
    return loading;
  };

  /** 新增一条：本地乐观占位（唯一负 id）立即置顶，后端每次 INSERT 新记录返回唯一真实 id，落库后精确替换 */
  const add = (command: string, sessionId?: string, shell?: string, ai = false) => {
    const cmd = command.trim();
    if (!cmd) return;
    void ensureLoaded();
    const sh = shellClass(shell);
    const key = entryKey(cmd, sh);
    // useCount：同命令累计执行次数（供前缀树补全排序）
    const prev = entries.value.find((e) => entryKey(e.command, e.shell) === key);
    const optId = -(++optSeq);
    const optimistic: HistoryEntry = {
      id: optId,
      command: cmd,
      sessionId,
      shell: sh,
      time: Date.now(),
      useCount: (prev?.useCount ?? 0) + 1,
      ai,
    };
    entries.value = [optimistic, ...entries.value].slice(0, MAX_ENTRIES);
    if (!ai) trie?.insert(optimistic);
    invoke<HistoryEntry>("history_add", {
      command: cmd,
      sessionId: sessionId ?? null,
      shell: sh || null,
      ai,
    })
      .then((saved) => {
        // 精确替换这一条乐观占位 —— 后端每次 INSERT 新记录，saved.id 唯一，不会冲突。
        // 后端单条 use_count 固定为 1，保留前端乐观累计的 useCount 给 trie 排序用。
        entries.value = entries.value.map((e) =>
          e.id === optId ? { ...saved, useCount: e.useCount } : e,
        );
      })
      .catch((e) => console.warn("保存命令历史失败：", e));
  };

  /** 按关键字过滤（数据已全量在内存，≤500 条，前端过滤足够快） */
  const search = (keyword: string): HistoryEntry[] => {
    const q = keyword.trim().toLowerCase();
    if (!q) return entries.value;
    return entries.value.filter((e) => e.command.toLowerCase().includes(q));
  };

  /**
   * 前缀补全：返回使用次数最高的若干条候选（前缀树查询，O(前缀长度)）。
   * 严格按 shell 类隔离：只展示与当前会话同一类（cmd/powershell/gitbash/wsl/ssh）的命令，
   * 未记录来源的旧数据（空串）不参与提示；同一条命令在多个 shell 都有记录时只展示一条。
   * `sessionId` 可选传入，返回结果中的条目已自带 sessionId 字段供调用方做二次排序加权
   * （如 TerminalCanvas 在候选列表里把「当前 tab 最近执行过」的命令置顶）。
   */
  const suggest = (prefix: string, limit = 8, shell?: string, sessionId?: string): HistoryEntry[] => {
    // 首次补全时兜底触发加载；本次可能返回空，加载完成后 TerminalCanvas 会重算候选
    void ensureLoaded();
    const cls = shellClass(shell);
    // 多取一倍候选：跨 shell 重复命令会被过滤/合并，仍能凑满 limit
    const hits = trie?.suggest(prefix, limit * 2) ?? [];
    const out: HistoryEntry[] = [];
    for (const hit of hits) {
      if (hit.ai) continue; // AI 提示词不参与 shell 补全
      if (cls && hit.shell !== cls) continue; // 只提示当前 shell 类别的命令
      if (out.some((x) => x.command === hit.command)) continue;
      out.push(hit);
      if (out.length >= limit) break;
    }
    return out;
  };

  /** 清空历史：排在按需加载完成之后执行，避免迟到的 history_list 把刚清空的界面回填 */
  const clear = () => {
    void ensureLoaded().then(() => {
      entries.value = [];
      buildTrie([]);
      invoke("history_clear").catch((e) => console.warn("清空命令历史失败：", e));
    });
  };

  /**
   * 删除单条历史（按 id）：同样排在加载之后，避免删除结果被迟到的 history_list 复活。
   * 尚未落库的乐观占位项（负 id）无需调后端。
   */
  const remove = (entry: HistoryEntry) => {
    void ensureLoaded().then(() => {
      entries.value = entries.value.filter((e) => e.id !== entry.id);
      trie?.remove(entry);
      if (entry.id <= 0) return;
      invoke("history_remove", { id: entry.id }).catch((e) =>
        console.warn("删除命令历史失败：", e),
      );
    });
  };

  /**
   * 批量删除（按 id 列表）：排在加载之后，避免迟到的 history_list 把刚删的条目复活。
   * ids 为空时不调后端。未落库的负 id 条目直接从前端移除即可。
   */
  const removeMany = (ids: number[]) => {
    const set = new Set(ids);
    if (!set.size) return;
    void ensureLoaded().then(() => {
      const removed: HistoryEntry[] = [];
      entries.value = entries.value.filter((e) => {
        if (set.has(e.id)) {
          removed.push(e);
          return false;
        }
        return true;
      });
      removed.forEach((e) => trie?.remove(e));
      const persistedIds = ids.filter((id) => id > 0);
      if (persistedIds.length) {
        invoke("history_remove_many", { ids: persistedIds }).catch((e) =>
          console.warn("批量删除命令历史失败：", e),
        );
      }
    });
  };

  /** 是否为空（面板空状态） */
  const isEmpty = () => entries.value.length === 0;

  return { entries, ensureLoaded, isEmpty, add, search, suggest, remove, removeMany, clear };
});
