/**
 * termRegistry —— 终端快照注册表（纯前端、非响应式）
 *
 * 用途：搜索面板需要遍历「主窗体当前所有打开终端」的可见文本内容。
 * 终端为 Canvas 2D 自绘，文本来自后端 `session-output` 推送的 `TermSnapshot`
 * （每行 `runs[].text` 拼接 = 可见文本），该快照由 TerminalCanvas 持有（普通变量，非响应式）。
 *
 * 为避免把大快照塞进 Vue 响应式系统（每帧重绘/重渲，性能灾难），这里用独立
 * 的普通 Map 做注册表：TerminalCanvas 收到新快照时登记最新引用，搜索面板按需读取。
 *
 * 数据流向：
 * - TerminalCanvas（session-output 回调）→ registerSnapshot(sessionId, snap)
 * - SearchPanel（点击搜索）→ 遍历 paneStore.collectTabs() → 对每个 tab 的 sessionId 调 getSnapshot
 *
 * 注意：仅登记「当前屏幕可见」内容（前端不持有完整滚动历史）；完整 scrollback 搜索需后端配合。
 */
export interface SnapLine {
  /** grid 绝对屏上行（0=屏顶） */
  row: number;
  /** 游程文本（拼接即得本行可见文本） */
  runs: { text: string }[];
  /** 绝对内容行号（1-based，与搜索结果一致） */
  line_no: number;
  /** 该行内容到达时间（毫秒，Unix epoch；0=无） */
  timestamp: number;
}

export interface TermSnap {
  /** 当前向上滚动行数（0=实时底部）；屏顶行对应的整体历史行索引 = display_offset */
  display_offset: number;
  /** 屏上可见行数（决定跳转时居中偏移） */
  rows: number;
  /** 回看历史实际行数（用于换算 1-based 绝对行号） */
  history_rows: number;
  /** 是否处于 alt-screen（top/vim/less 等应用模式）：前端据此隐藏行号/时间 */
  is_alt: boolean;
  /** 当前屏上可见行（数量 ≈ rows） */
  lines: SnapLine[];
}

const registry = new Map<string, TermSnap>();

/** TerminalCanvas 收到 session-output 时登记最新快照（sessionId 为空则忽略） */
export const registerSnapshot = (sessionId: string, snap: TermSnap): void => {
  if (!sessionId) return;
  registry.set(sessionId, snap);
};

/** 读取某会话最新快照（无输出过的会话返回 null） */
export const getSnapshot = (sessionId: string): TermSnap | null =>
  registry.get(sessionId) ?? null;

/** tab 卸载时清理（避免残留；搜索只遍历现有 tab，残留本身无害，仅求干净） */
export const dropSnapshot = (sessionId: string): void => {
  if (sessionId) registry.delete(sessionId);
};
