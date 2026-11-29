/**
 * 光标诊断黑匣子（前端侧，临时排查用）。
 *
 * 事件先攒在本地数组里（零常态 IPC），导出时一次性 trace_batch 推给 Rust，
 * 由后端与 PTY 字节流日志按 epoch-ms 合并排序写入 cursor-trace.log。
 * 用户发现光标错位时调用 markCursorIssue() 写一条 USER_MARK 精确定位时刻。
 */
import { invoke } from "@tauri-apps/api/core";

const MAX = 8000;
const lines: string[] = [];
/** 已推给后端的游标：避免重复推送 */
let flushed = 0;
let lastFlush = 0;
let flushing = false;
/** 诊断记录总开关：由设置页 / 配置文件 enableDiagnostics 控制，关闭时 ct() 直接 no-op */
let enabled = false;

/** 按配置开关诊断记录：开启才入队并推后端，关闭时零开销（不入队、不 IPC） */
export function setTraceEnabled(v: boolean): void {
  enabled = v;
}

/** 把新增的前端事件批量推给后端（每秒最多一次 IPC，零常态开销）。 */
function maybeFlush(force = false): void {
  const now = Date.now();
  if (!force && (now - lastFlush < 1000 || flushing || flushed >= lines.length)) return;
  const batch = lines.slice(flushed);
  if (!batch.length) return;
  flushed = lines.length;
  lastFlush = now;
  flushing = true;
  invoke("trace_batch", { lines: batch })
    .catch((err) => console.warn("trace_batch failed:", err))
    .finally(() => {
      flushing = false;
    });
}

/** 记录一条前端事件（本地数组 + 每秒批量同步到后端实时文件）。关闭诊断时直接跳过。 */
export function ct(event: string): void {
  if (!enabled) return;
  lines.push(`${Date.now()} fe [${sessionTag}] ${event}`);
  if (lines.length > MAX) {
    lines.shift();
    flushed = Math.max(0, flushed - 1);
  }
  maybeFlush();
}

/** 当前活动会话标识（由 TerminalCanvas 更新），用于多 tab 区分。 */
export let sessionTag = "-";

export function setTraceSession(id: string | undefined): void {
  sessionTag = id ?? "-";
}

/** 补齐未同步的前端事件，再让后端合并排序重写文件，返回文件路径。 */
export async function dumpCursorTrace(): Promise<string> {
  if (flushed < lines.length) {
    const batch = lines.slice(flushed);
    flushed = lines.length;
    try {
      await invoke("trace_batch", { lines: batch });
    } catch (err) {
      console.warn("trace_batch failed:", err);
    }
  }
  return await invoke<string>("dump_cursor_trace");
}

/** 用户发现光标错位时调用：写 USER_MARK 锚点并**自动导出**，无需再点导出按钮。 */
export async function markCursorIssue(): Promise<string> {
  const event = "USER_MARK <<< 用户此刻发现光标位置错乱 >>>";
  ct(event);
  try {
    // dumpCursorTrace 会先补齐所有未同步的前端事件，再合并排序重写文件
    const path = await dumpCursorTrace();
    console.info(`[cursor-trace] 已标记并导出: ${path}`);
    return path;
  } catch (err) {
    console.warn("trace_event / dump failed:", err);
    return "";
  }
}
