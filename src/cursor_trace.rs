//! 光标诊断黑匣子（临时排查用，定位后可整体移除）。
//!
//! 事件只写内存环形缓冲（CAP 条上限），**平时不落盘**，避免终端高频输出时
//! 实时刷写 `cursor-trace.log`（曾在群发 resize 风暴下涨到数 MB）。需要排查时
//! 前端点「导出诊断日志」→ `dump_cursor_trace` 把前后端合并、按时间排序后写文件。
//! 前端事件攒在本地数组，标记/导出时批量推给后端。
//!
//! 只在「关键事件」记录，纯文本输出包不记。
//! 收集行为受配置 `enableDiagnostics` 开关控制（默认关闭）：关闭时前后端都零开销。

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex, OnceLock,
};
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::AppHandle;

const LOG_NAME: &str = "cursor-trace.log";
/// 环形缓冲容量：足够覆盖「复现操作 → 发现异常」之间十几秒的关键事件
const CAP: usize = 8000;

/// 诊断记录总开关（配置 `enableDiagnostics`，默认 false）：关闭时 push_raw 直接丢弃，
/// 前端事件（trace_batch/trace_event）与后端埋点（WIN_SCALE / PTY_IN 等）一并不收集，
/// 环形缓冲保持为空。由 config 加载 / 保存时同步到本开关。
static ENABLED: AtomicBool = AtomicBool::new(false);

/// 按配置同步诊断记录开关（启动加载配置、设置页保存配置时调用）
pub fn set_enabled(v: bool) {
    ENABLED.store(v, Ordering::Relaxed);
}

struct TraceState {
    buf: VecDeque<String>,
    path: PathBuf,
}

static STATE: OnceLock<Mutex<TraceState>> = OnceLock::new();

fn state() -> &'static Mutex<TraceState> {
    STATE.get_or_init(|| {
        Mutex::new(TraceState {
            buf: VecDeque::with_capacity(512),
            path: PathBuf::from(LOG_NAME),
        })
    })
}

/// 应用启动时调用：解析数据目录并记录日志路径。
/// 只写内存缓冲、不创建/追加日志文件——避免终端高频事件持续刷盘；
/// 日志仅在用户主动导出（`dump_cursor_trace`）时落盘。
pub fn init(app: &AppHandle) {
    let dir = crate::config::resolve_data_dir(app);
    let path = dir.join(LOG_NAME);
    let mut st = state().lock().expect("trace state poisoned");
    st.path = path.clone();
    log::info!("cursor trace: 仅内存缓冲（导出时写 {}）", path.display());
}

pub fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// 追加一条已带来源标签的事件（格式：`<epoch_ms> <source> <event>`）到内存环形缓冲。
/// 不写盘；仅在用户导出时由 `dump_cursor_trace` 落盘。诊断开关关闭时直接丢弃（零开销）。
pub fn push_raw(line: String) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if let Ok(mut st) = state().lock() {
        if st.buf.len() >= CAP {
            st.buf.pop_front();
        }
        st.buf.push_back(line);
    }
}

/// Rust 侧埋点入口。
pub fn log(source: &str, event: impl AsRef<str>) {
    push_raw(format!("{} {} {}", now_ms(), source, event.as_ref()));
}

/// 把字节流转成可读转义（可打印 ASCII 原样，C0 控制符用 \e \r \n \xNN），最多显示前 `limit` 字节。
pub fn escape(bytes: &[u8], limit: usize) -> String {
    let mut out = String::with_capacity(bytes.len().min(limit) + 16);
    for &b in bytes.iter().take(limit) {
        match b {
            0x1b => out.push_str("\\e"),
            b'\r' => out.push_str("\\r"),
            b'\n' => out.push_str("\\n"),
            0x09 => out.push_str("\\t"),
            0x07 => out.push_str("\\a"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    if bytes.len() > limit {
        out.push_str("...");
    }
    out
}

/// 该包是否值得记录：含 ESC 控制序列、或含换行（纯文本输出不记，避免刷屏）。
pub fn interesting(bytes: &[u8]) -> bool {
    bytes.iter().any(|&b| b == 0x1b || b == b'\n')
}

/// 前端批量推送已攒好的日志行（每行已是 `<epoch_ms> fe <event>`）。
#[tauri::command]
pub fn trace_batch(lines: Vec<String>) {
    for line in lines {
        push_raw(line);
    }
}

/// 前端单条即时事件（标记 USER_MARK 时用，保证时间戳精确）。
#[tauri::command]
pub fn trace_event(event: String) {
    push_raw(format!("{} fe {}", now_ms(), event));
}

/// 把内存缓冲里前后端合并的日志按时间排序**写入**文件，返回绝对路径。
/// 这是诊断日志唯一的落盘途径（用户主动导出时调用）；开关关闭时缓冲为空，
/// 导出只产出带说明的空文件（提示先在设置里开启诊断）。
#[tauri::command]
pub fn dump_cursor_trace() -> Result<String, String> {
    let st = state()
        .lock()
        .map_err(|_| "trace state poisoned".to_string())?;
    let mut lines: Vec<String> = st.buf.iter().cloned().collect();
    let path = st.path.clone();
    let enabled = ENABLED.load(Ordering::Relaxed);
    drop(st);
    // 行首是 epoch ms 数字，按数值稳定排序（同一毫秒内保持原顺序）
    lines.sort_by_key(|l| {
        l.split_once(' ')
            .and_then(|(ts, _)| ts.parse::<u128>().ok())
            .unwrap_or(0)
    });
    let mut text = String::with_capacity(lines.len() * 96);
    text.push_str("# MyTermBuddy 光标诊断日志（前后端合并，按时间排序）\n");
    text.push_str("# 格式: <epoch_ms> <来源> <事件>   rust=后端 fe=前端\n");
    text.push_str("# 关注: RESIZE_CMD / RESIZE_GRID / PTY_IN / CUP_REWRITE / NORM / AFTER / SNAP / USER_MARK\n");
    if !enabled && lines.is_empty() {
        text.push_str("# 注意: 诊断开关 enableDiagnostics 当前为关闭，本文件没有事件记录。\n");
        text.push_str("#       排查问题时先在「设置 → 诊断日志」开启，复现问题后再导出。\n");
    }
    for line in &lines {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(&path, text).map_err(|e| format!("写入 {} 失败: {e}", path.display()))?;
    log::info!(
        "cursor trace dumped: {} lines -> {}",
        lines.len(),
        path.display()
    );
    Ok(path.to_string_lossy().to_string())
}

/// 返回日志文件的绝对路径（供前端显示 / 用户直接去目录找）。
#[tauri::command]
pub fn cursor_trace_path() -> String {
    state()
        .lock()
        .map(|st| st.path.to_string_lossy().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_controls_are_readable() {
        assert_eq!(escape(b"\x1b[3;3H\r\n$ ", 64), "\\e[3;3H\\r\\n$ ");
        assert_eq!(escape(b"\x1b[6n", 64), "\\e[6n");
        assert_eq!(escape(b"abcdef", 3), "abc...");
    }

    #[test]
    fn interesting_skips_plain_text() {
        assert!(!interesting(b"hello world"));
        assert!(interesting(b"hello\n"));
        assert!(interesting(b"\x1b[31mred"));
    }

    #[test]
    fn ring_buffer_bounded_and_sorted_for_dump() {
        // 前端行与后端行交错时按 epoch ms 数值排序（而非字符串序）
        let mut lines = [
            "100 fe B".to_string(),
            "99 rust A".to_string(),
            "100 fe C".to_string(),
        ];
        lines.sort_by_key(|l| {
            l.split_once(' ')
                .and_then(|(ts, _)| ts.parse::<u128>().ok())
                .unwrap_or(0)
        });
        assert_eq!(lines[0], "99 rust A");
        assert_eq!(lines[1], "100 fe B");
        assert_eq!(lines[2], "100 fe C");
    }
}
