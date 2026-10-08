//! session —— 会话域：SessionRegistry + Tauri commands（一个 command 一个功能）
//!
//! Phase 3 仅本地 PTY 单机多会话：每个终端 tab 一个 sessionId，对应一个
//! SessionHandle（独立 PTY + Term + channel 对，见 `local::spawn_local_session`）。
//! Session trait 统一抽象留给 Phase 4 SessionManager 正式化。
//!
//! channel 方向约定（架构铁律第 5 条）：
//! - input_tx（ui_to_backend，丢新）：command sync handler 里 try_send，满了直接丢
//! - resize_tx：低频控制消息，同样是 try_send 丢新
//!
//! 所有 command 都是同步的（无 await），持锁完成操作后立即释放，
//! 不存在跨 await 持锁问题。

pub mod local;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use portable_pty::{Child, MasterPty, PtySize};
use tauri::{AppHandle, State};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::Sender;

use crate::session::local::ShellKind;
use crate::terminal::keys::{KeyEvent, key_event_to_bytes};

/// 一个活会话的句柄：command 侧通过它投递输入 / 调整尺寸 / 终止进程
pub struct SessionHandle {
    /// ui_to_backend 发送端（容量 256，丢新——用户输入保持有序，满了丢最新）
    pub input_tx: Sender<Vec<u8>>,
    /// Term 尺寸调整通道（cols, rows）
    pub resize_tx: Sender<(u16, u16)>,
    /// PTY master（portable-pty 返回类型即 Box<dyn MasterPty + Send>；
    /// 只在 command 同步持注册表锁期间访问，无需 Sync）
    pub master: Box<dyn MasterPty + Send>,
    /// PTY 子进程（kill 需要 &mut，Mutex 包裹）
    pub child: Mutex<Box<dyn Child + Send + Sync>>,
}

/// 全局会话注册表：sessionId → SessionHandle
#[derive(Default)]
pub struct SessionRegistry {
    sessions: Mutex<HashMap<String, SessionHandle>>,
}

impl SessionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册新会话；同 id 已存在则由调用方决定走 resize（幂等）
    pub fn insert(&self, session_id: String, handle: SessionHandle) {
        self.sessions
            .lock()
            .expect("session registry poisoned")
            .insert(session_id, handle);
    }

    pub fn contains(&self, session_id: &str) -> bool {
        self.sessions
            .lock()
            .expect("session registry poisoned")
            .contains_key(session_id)
    }

    /// 闭包式短锁访问（command 均为同步调用，闭包内禁止 await）
    fn with_handle<R>(&self, session_id: &str, f: impl FnOnce(&SessionHandle) -> R) -> Option<R> {
        let guard = self.sessions.lock().expect("session registry poisoned");
        guard.get(session_id).map(f)
    }

    /// 投递输入字节（满则丢新，返回是否入队成功）
    pub fn send_input(&self, session_id: &str, bytes: Vec<u8>) -> bool {
        self.with_handle(session_id, |h| h.input_tx.try_send(bytes).is_ok()).unwrap_or(false)
    }

    /// 终端尺寸调整：Term grid（走 channel）+ PTY master（直接调）同步改
    pub fn resize(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), String> {
        self.with_handle(session_id, |h| {
            h.master
                .resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
                .map_err(|e| e.to_string())?;
            // 满则丢新：resize 低频，窗口拖动中丢中间帧无影响
            let _ = h.resize_tx.try_send((cols, rows));
            Ok(())
        })
        .unwrap_or_else(|| Err(format!("session not found: {session_id}")))
    }

    /// 关闭并移除会话：先移出注册表（拿到所有权）再 kill 子进程，
    /// PTY 断开后 read task 读到 EOF → Term task 自然退出
    pub fn kill_then_remove(&self, session_id: &str) -> bool {
        let handle = {
            let mut guard = self.sessions.lock().expect("session registry poisoned");
            guard.remove(session_id)
        };
        match handle {
            Some(h) => {
                if let Ok(mut child) = h.child.lock() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                true
            }
            None => false,
        }
    }
}

// ===== Tauri commands =====

/// 创建本地 PTY 会话（幂等：同 id 已存在则只调整尺寸）
///
/// `shell` 显式指定 shell 种类（"powershell"/"cmd"/"gitbash"/"wsl" 等）；
/// 省略时按 session_id 前缀 `local-<kind>` 推导，再否则取平台默认。
#[tauri::command]
pub fn create_session(
    runtime: State<'_, Arc<Runtime>>,
    registry: State<'_, SessionRegistry>,
    app: AppHandle,
    session_id: String,
    cols: u16,
    rows: u16,
    shell: Option<String>,
) -> Result<(), String> {
    // IPC 数据校验（安全第 11 条）：尺寸合理上限，防止异常值撑爆 grid
    let cols = cols.clamp(2, 500);
    let rows = rows.clamp(2, 200);
    if session_id.is_empty() || session_id.len() > 64 {
        return Err("invalid session_id".into());
    }
    if registry.contains(&session_id) {
        log::debug!("create_session: {session_id} already exists, resize to {cols}x{rows}");
        return registry.resize(&session_id, cols, rows);
    }
    // shell 种类推导：显式 > session id 前缀 > 平台默认
    let shell_kind = match shell.as_deref() {
        Some(s) => ShellKind::parse(s).unwrap_or_else(ShellKind::default),
        None if session_id.starts_with("local-") => {
            ShellKind::parse(&session_id["local-".len()..]).unwrap_or_else(ShellKind::default)
        }
        None => ShellKind::default(),
    };
    log::info!("create_session: spawning local session {session_id} ({cols}x{rows}) shell={shell_kind:?}");
    let handle = local::spawn_local_session(&runtime, app, session_id.clone(), shell_kind, cols, rows)
        .inspect_err(|e| log::error!("create_session: spawn failed for {session_id}: {e}"))?;
    log::info!("create_session: session {session_id} ready");
    registry.insert(session_id, handle);
    Ok(())
}

/// 键盘输入：key_event_to_bytes 纯函数映射后写入 ui_to_backend（丢新策略）
#[tauri::command]
pub fn handle_input(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    key: String,
    ctrl: bool,
    alt: bool,
    shift: bool,
) -> Result<(), String> {
    // key 长度校验：单字符或命名键（如 "ArrowUp"），超长视为非法事件直接忽略
    if key.is_empty() || key.len() > 32 {
        return Ok(());
    }
    if let Some(bytes) = key_event_to_bytes(KeyEvent { key: &key, ctrl, alt, shift }) {
        if !registry.send_input(&session_id, bytes) {
            return Err(format!("session not found or queue full: {session_id}"));
        }
    }
    Ok(())
}

/// 直写字节流到 PTY stdin（IME 组合输入/粘贴类文本；Phase 4 群发命令复用）
#[tauri::command]
pub fn write_session(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    text: String,
) -> Result<(), String> {
    // 文本长度上限 4KB：超过视为异常调用
    if text.len() > 4096 {
        return Err("text too long".into());
    }
    if !registry.send_input(&session_id, text.into_bytes()) {
        return Err(format!("session not found or queue full: {session_id}"));
    }
    Ok(())
}

/// 终端尺寸调整
#[tauri::command]
pub fn resize_session(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let cols = cols.clamp(2, 500);
    let rows = rows.clamp(2, 200);
    registry.resize(&session_id, cols, rows)
}

/// 关闭会话：kill 子进程并从注册表移除
#[tauri::command]
pub fn close_session(registry: State<'_, SessionRegistry>, session_id: String) -> Result<(), String> {
    registry.kill_then_remove(&session_id);
    Ok(())
}
