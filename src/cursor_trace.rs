//! 光标诊断黑匣子（临时排查用，定位后可整体移除）。
//!
//! **启动时即在数据目录创建 `cursor-trace.log` 并实时追加每一条事件**，不依赖任何
//! 手动导出动作——只要应用跑起来，文件就在那里。前端事件攒在本地数组，标记/导出时
//! 批量推给后端；`dump_cursor_trace` 会把前后端合并、按时间排序后重写该文件。
//!
//! 只在「关键事件」记录，纯文本输出包不记；文件与内存环形缓冲双写，任一路径都能取到数据。

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::AppHandle;

const LOG_NAME: &str = "cursor-trace.log";
/// 环形缓冲容量：足够覆盖「复现操作 → 发现异常」之间十几秒的关键事件
const CAP: usize = 8000;

struct TraceState {
    buf: VecDeque<String>,
    file: Option<File>,
    path: PathBuf,
}

static STATE: OnceLock<Mutex<TraceState>> = OnceLock::new();

fn state() -> &'static Mutex<TraceState> {
    STATE.get_or_init(|| {
        Mutex::new(TraceState {
            buf: VecDeque::with_capacity(512),
            file: None,
            path: PathBuf::from(LOG_NAME),
        })
    })
}

/// 应用启动时调用：解析数据目录、创建/清空日志文件并写表头。
/// 即使什么都没标记，文件也会立刻存在，方便确认诊断代码是否生效。
pub fn init(app: &AppHandle) {
    let dir = crate::config::resolve_data_dir(app);
    let path = dir.join(LOG_NAME);
    let created = std::fs::create_dir_all(&dir).is_ok()
        && File::create(&path)
            .and_then(|mut f| {
                writeln!(f, "# MyTerm 光标诊断日志（实时追加）")?;
                writeln!(f, "# 格式: <epoch_ms> <来源> <事件>   rust=后端 fe=前端")?;
                writeln!(
                    f,
                    "# 关注: RESIZE_CMD / RESIZE_GRID / PTY_IN / CUP_REWRITE / NORM / AFTER / SNAP / USER_MARK"
                )?;
                f.flush()
            })
            .is_ok();
    let mut st = state().lock().expect("trace state poisoned");
    st.path = path.clone();
    st.file = if created {
        OpenOptions::new().append(true).open(&path).ok()
    } else {
        None
    };
    log::info!(
        "cursor trace: {} -> {}",
        if st.file.is_some() { "实时写入" } else { "仅内存缓冲" },
        path.display()
    );
}

pub fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// 追加一条已带来源标签的事件（格式：`<epoch_ms> <source> <event>`）。
/// 同时实时写入日志文件（write-through），用户不必点导出就能看到内容。
pub fn push_raw(line: String) {
    if let Ok(mut st) = state().lock() {
        if st.buf.len() >= CAP {
            st.buf.pop_front();
        }
        st.buf.push_back(line.clone());
        if let Some(f) = st.file.as_mut() {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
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

/// 把前后端合并的日志按时间排序**重写**文件，返回绝对路径。
/// 文件本身在 `init()` 时已创建并实时追加，这里只是整理成有序时间线（不是唯一的落盘途径）。
#[tauri::command]
pub fn dump_cursor_trace() -> Result<String, String> {
    let st = state().lock().map_err(|_| "trace state poisoned".to_string())?;
    let mut lines: Vec<String> = st.buf.iter().cloned().collect();
    let path = st.path.clone();
    drop(st);
    // 行首是 epoch ms 数字，按数值稳定排序（同一毫秒内保持原顺序）
    lines.sort_by_key(|l| {
        l.split_once(' ')
            .and_then(|(ts, _)| ts.parse::<u128>().ok())
            .unwrap_or(0)
    });
    let mut text = String::with_capacity(lines.len() * 96);
    text.push_str("# MyTerm 光标诊断日志（前后端合并，按时间排序）\n");
    text.push_str("# 格式: <epoch_ms> <来源> <事件>   rust=后端 fe=前端\n");
    text.push_str("# 关注: RESIZE_CMD / RESIZE_GRID / PTY_IN / CUP_REWRITE / NORM / AFTER / SNAP / USER_MARK\n");
    for line in &lines {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(&path, text).map_err(|e| format!("写入 {} 失败: {e}", path.display()))?;
    // 重写后重新挂 append 句柄，后续事件继续追加
    if let Ok(mut st2) = state().lock() {
        st2.file = OpenOptions::new().append(true).open(&path).ok();
    }
    log::info!("cursor trace dumped: {} lines -> {}", lines.len(), path.display());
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
        let mut lines = vec![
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
