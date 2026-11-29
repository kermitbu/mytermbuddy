/**
 * historyTrie —— 命令历史前缀树（Trie / Prefix Tree）
 *
 * 用途：启动时把高频历史（最多 5000 条）建成前缀索引，键入时按前缀 O(命令长度)
 * 查表，直接拿到「使用次数最高的若干条」候选，避免每次按键都对全量列表过滤排序。
 *
 * 结构：每个节点保存 `child`（下一字符映射）与 `hits`（经过该前缀的候选，
 * 构建时按使用次数降序写入并截断到 SUGGEST_CAP）。因此查询一个前缀只需沿路径
 * 走到对应节点，`hits` 天然就是排好序的结果，无需再排序。
 *
 * 匹配规则：大小写不敏感（Windows 终端命令习惯），命令按小写建树；
 * 返回的仍是原文条目（保留原始大小写）。
 */
import type { HistoryEntry } from "../stores/commandHistoryStore";

/** 每个节点保留的候选上限：够一个下拉框展示即可，控制内存占用
 * （同一条命令在多个 shell 类各占一条，故比展示条数留出余量） */
const SUGGEST_CAP = 16;

interface TrieNode {
  child: Map<string, TrieNode>;
  hits: HistoryEntry[];
}

const node = (): TrieNode => ({ child: new Map(), hits: [] });

export class HistoryTrie {
  private root = node();

  /**
   * 删除一条候选（按「命令 + shell」匹配）：沿途各节点的 hits 都移除，
   * 用于清理误入某类 shell 的错误记录，删除后提示立即失效。
   */
  remove(entry: HistoryEntry) {
    let cur = this.root;
    for (const ch of entry.command.toLowerCase()) {
      const next = cur.child.get(ch);
      if (!next) return;
      cur = next;
      const idx = cur.hits.findIndex(
        (e) => e.command === entry.command && e.shell === entry.shell,
      );
      if (idx >= 0) cur.hits.splice(idx, 1);
    }
  }

  /** 全量重建（启动加载 / 清空历史时用）；传入顺序无关，节点内会按次数归位 */
  build(entries: HistoryEntry[]) {
    this.root = node();
    for (const entry of entries) this.insert(entry);
  }

  /** 插入或更新一条：沿途每个节点的候选都按 useCount 降序归位 */
  insert(entry: HistoryEntry) {
    let cur = this.root;
    for (const ch of entry.command.toLowerCase()) {
      let next = cur.child.get(ch);
      if (!next) {
        next = node();
        cur.child.set(ch, next);
      }
      cur = next;
      placeHit(cur.hits, entry);
    }
  }

  /**
   * 按前缀取建议：只返回比输入更长的命令（完全相同的命令没有可补全内容）。
   * `prefix` 已由调用方 trim，这里只做小写归一。
   * 节点内本就按使用次数排好序，这里只按前缀截取；shell 分类过滤由 store 负责。
   */
  suggest(prefix: string, limit: number): HistoryEntry[] {
    const key = prefix.trim().toLowerCase();
    if (!key) return [];
    let cur = this.root;
    for (const ch of key) {
      const next = cur.child.get(ch);
      if (!next) return [];
      cur = next;
    }
    return cur.hits
      .filter((e) => e.command.toLowerCase().length > key.length)
      .slice(0, limit);
  }
}

/** 把候选按「使用次数降序、次数相同时间新的在前」放进节点，容量封顶 SUGGEST_CAP */
function placeHit(list: HistoryEntry[], entry: HistoryEntry) {
  // 同「命令 + shell」先移除旧条目（重复执行后次数变了，需要重新排序），避免出现两条；
  // 不同 shell 的同名命令保留为独立候选（前端展示时再按命令合并，同源优先）
  const old = list.findIndex((e) => e.command === entry.command && e.shell === entry.shell);
  if (old >= 0) list.splice(old, 1);
  let i = 0;
  while (i < list.length && list[i].useCount >= entry.useCount) i++;
  if (i >= SUGGEST_CAP) return; // 排不进前 SUGGEST_CAP，丢弃
  list.splice(i, 0, entry);
  if (list.length > SUGGEST_CAP) list.pop();
}
