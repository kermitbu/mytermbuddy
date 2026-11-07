/**
 * commandHistoryStore —— 命令历史（Phase 9「会话历史：跨 pane 搜索 + 一键重执行」）
 *
 * 采集方式：TerminalCanvas 在按键发送时维护当前命令行缓冲，Enter 时提交一条记录；
 * 因此天然覆盖所有 pane / 所有会话（跨 pane 统一存储），无需后端参与。
 *
 * 存储：localStorage（最多 500 条，同命令再次执行只保留最新一条）。
 * 说明：这是「输入回显」级别的近似记录，shell 里用方向键调历史、行内编辑时光标位置
 * 可能与缓冲不一致；作为快速重执行列表足够，精确语义应由 shell 自己的 history 提供。
 */
import { defineStore } from "pinia";
import { ref } from "vue";

/** 一条命令历史 */
export interface HistoryEntry {
  /** 自增 id（列表 key，不参与业务） */
  id: number;
  /** 命令原文（已 trim） */
  command: string;
  /** 来源会话 id（可能为空：群发/已关闭会话） */
  sessionId?: string;
  /** 执行时间（毫秒） */
  time: number;
}

const STORAGE_KEY = "myterm.commandHistory";
/** 历史上限：远超日常回溯需求，同时避免 localStorage 无限膨胀 */
const MAX_ENTRIES = 500;

/** 从 localStorage 读取（损坏时回退空列表，不影响启动） */
const loadEntries = (): HistoryEntry[] => {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) || "[]");
    if (!Array.isArray(raw)) return [];
    return raw.filter(
      (e): e is HistoryEntry =>
        !!e && typeof e.command === "string" && typeof e.time === "number",
    );
  } catch {
    return [];
  }
};

export const useCommandHistoryStore = defineStore("commandHistory", () => {
  /** 最新在前 */
  const entries = ref<HistoryEntry[]>(loadEntries());
  /** 当前是否已有命令（面板可据此显示空状态） */
  const isEmpty = () => entries.value.length === 0;

  /** 写入 localStorage（失败静默：历史丢失不应影响终端使用） */
  const persist = () => {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(entries.value));
    } catch {
      /* ignore quota / privacy mode */
    }
  };

  /** 新增一条：去重（同命令只保留最新）+ 截断到上限 */
  const add = (command: string, sessionId?: string) => {
    const cmd = command.trim();
    if (!cmd) return;
    const id = (entries.value[0]?.id ?? 0) + 1;
    entries.value = [
      { id, command: cmd, sessionId, time: Date.now() },
      ...entries.value.filter((e) => e.command !== cmd),
    ].slice(0, MAX_ENTRIES);
    persist();
  };

  /** 按关键字过滤（跨 pane：命令文本 + 可选会话过滤留给面板/调用方） */
  const search = (keyword: string): HistoryEntry[] => {
    const q = keyword.trim().toLowerCase();
    if (!q) return entries.value;
    return entries.value.filter((e) => e.command.toLowerCase().includes(q));
  };

  /** 清空历史 */
  const clear = () => {
    entries.value = [];
    persist();
  };

  return { entries, isEmpty, add, search, clear };
});
