/**
 * commandHistoryStore —— 命令历史（Phase 9「会话历史：跨 pane 搜索 + 一键重执行」）
 *
 * 采集方式：TerminalCanvas 在按键发送时维护当前命令行缓冲，Enter 时提交一条记录；
 * 因此天然覆盖所有 pane / 所有会话（跨 pane 统一存储）。
 *
 * 存储：后端 SQLite（history.db，与 config.yaml 同目录、同一「便携优先」策略）。
 * 说明：这是「输入回显」级别的近似记录，shell 里用方向键调历史、行内编辑时光标位置
 * 可能与缓冲不一致；作为快速重执行列表足够，精确语义应由 shell 自己的 history 提供。
 */
import { defineStore } from "pinia";
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";

/** 一条命令历史（字段与 Rust HistoryEntry 对齐，camelCase） */
export interface HistoryEntry {
  /** 数据库自增 id（列表 key，不参与业务） */
  id: number;
  /** 命令原文（已 trim） */
  command: string;
  /** 来源会话 id（可能为空：群发/已关闭会话） */
  sessionId?: string;
  /** 执行时间（毫秒） */
  time: number;
  /** 该命令累计执行次数（1=首次；面板据此标记高频命令） */
  useCount: number;
}

/** 历史上限（与后端 MAX_ENTRIES 保持一致） */
const MAX_ENTRIES = 500;

export const useCommandHistoryStore = defineStore("commandHistory", () => {
  /** 最新在前 */
  const entries = ref<HistoryEntry[]>([]);
  /** 是否已从数据库加载过（避免重复拉取） */
  let loaded = false;

  /** 从 SQLite 加载全部历史（启动时调用一次；失败回退空列表，不影响终端使用） */
  const ensureLoaded = async () => {
    if (loaded) return;
    loaded = true;
    try {
      entries.value = await invoke<HistoryEntry[]>("history_list");
    } catch (e) {
      console.warn("加载命令历史失败：", e);
    }
  };

  /** 新增一条：本地先乐观累加次数并置顶，后端落库后用真实条目回填 */
  const add = (command: string, sessionId?: string) => {
    const cmd = command.trim();
    if (!cmd) return;
    const prev = entries.value.find((e) => e.command === cmd);
    // 负数占位 id：首次新建时临时唯一，落库后替换为数据库 id
    const optimistic: HistoryEntry = {
      id: prev?.id ?? -Date.now(),
      command: cmd,
      sessionId,
      time: Date.now(),
      useCount: (prev?.useCount ?? 0) + 1,
    };
    entries.value = [
      optimistic,
      ...entries.value.filter((e) => e.command !== cmd),
    ].slice(0, MAX_ENTRIES);
    invoke<HistoryEntry>("history_add", { command: cmd, sessionId: sessionId ?? null })
      .then((saved) => {
        const idx = entries.value.findIndex((e) => e.command === cmd);
        if (idx >= 0) entries.value[idx] = saved;
      })
      .catch((e) => console.warn("保存命令历史失败：", e));
  };

  /** 按关键字过滤（数据已全量在内存，≤500 条，前端过滤足够快） */
  const search = (keyword: string): HistoryEntry[] => {
    const q = keyword.trim().toLowerCase();
    if (!q) return entries.value;
    return entries.value.filter((e) => e.command.toLowerCase().includes(q));
  };

  /** 清空历史：先清内存（界面立即反馈），再异步删库 */
  const clear = () => {
    entries.value = [];
    invoke("history_clear").catch((e) => console.warn("清空命令历史失败：", e));
  };

  /** 是否为空（面板空状态） */
  const isEmpty = () => entries.value.length === 0;

  return { entries, ensureLoaded, isEmpty, add, search, clear };
});
