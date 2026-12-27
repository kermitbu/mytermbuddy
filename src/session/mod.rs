//! session —— 会话域：SessionRegistry + Tauri commands（一个 command 一个功能）
//!
//! 本地 PTY 单机多会话：每个终端 tab 一个 sessionId，对应一个
//! SessionHandle（独立 PTY + Term + channel 对，见 `local::spawn_local_session`）。
//! Session trait 统一抽象由 SessionManager 统一承载。
//!
//! channel 方向约定（架构铁律第 5 条）：
//! - input_tx（ui_to_backend，丢新）：command sync handler 里 try_send，满了直接丢
//! - interrupt_tx（中断优先通道，容量 1）：`0x03` 专属，避免被普通输入挤出队列（DEF-63）
//! - resize_tx：低频控制消息，同样是 try_send 丢新
//!
//! 所有 command 都是同步的（无 await），持锁完成操作后立即释放，
//! 不存在跨 await 持锁问题。

pub mod local;

/// SSH 会话（russh + 密码/公钥登录），与 local 同享 SessionHandle 抽象。
pub mod ssh;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use portable_pty::Child;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::Sender;

use crate::session::local::LocalShell;
use crate::session::local::ShellKind;
use crate::terminal::keys::{key_event_to_bytes, KeyEvent};
use crate::terminal::{build_export_text, build_full_buffer, TermBuffer, TermLines};

/// 终端滚动请求：统一走会话内有序通道（与 input/resize 同构）。
///
/// 前端有多个滚动入口（滚轮合并、滚动条拖拽、打字回底），此前都是 fire-and-forget
/// invoke 并发抢 `term.lock()`，`scroll_to(0)` 可能被在途相对滚动覆盖（DEF-05）。
/// 收进同一 FIFO 后，按提交序执行，先到先处理。
#[derive(Clone, Copy, Debug)]
pub enum ScrollRequest {
    /// 相对滚动：正 delta 回看历史，负 delta 向实时区
    Delta(i32),
    /// 绝对滚动到 offset：0=实时底部，max=历史最顶
    To(usize),
}

/// 一个活会话的句柄：command 侧通过它投递输入 / 调整尺寸 / 滚动 / 终止进程。
///
/// 本地 PTY 与 SSH 复用同一结构：PTY 用 `child` 持有进程句柄，master 由 term_task
/// 独占（见下方 resize 说明）；SSH 无本地进程，对应字段为 `None`，关闭改走
/// `ssh_close_tx` 信号（后台 task 收到后关闭 channel）。
pub struct SessionHandle {
    /// ui_to_backend 发送端（容量 256，丢新——用户输入保持有序，满了丢最新）
    pub input_tx: Sender<Vec<u8>>,
    /// 中断信号（0x03）优先通道（容量 1）：普通输入塞满 input_tx 时仍能送达 Ctrl+C（DEF-63）
    pub interrupt_tx: Sender<()>,
    /// Term 尺寸调整通道（cols, rows）
    pub resize_tx: Sender<(u16, u16)>,
    /// 滚动请求通道（有序 FIFO）：滚轮 / 滚动条 / 打字回底按提交序执行，避免竞态覆盖（DEF-05）
    pub scroll_tx: Sender<ScrollRequest>,
    /// Term 状态共享句柄（term_task 持锁攒包/快照；滚动 command 短锁访问，
    /// std Mutex 锁段内无 await，不阻塞 tick 排空）
    pub term: Arc<Mutex<crate::terminal::TermState>>,
    /// PTY 子进程（kill 需要 &mut，Mutex 包裹）。SSH 会话为 None。
    pub child: Option<Mutex<Box<dyn Child + Send + Sync>>>,
    /// SSH 会话关闭信号：存在时 kill_then_remove 发送该信号，由 SSH 后台 task 关闭 channel 并退出。
    /// 本地 PTY 为 None（关闭走 `child.kill`）。
    pub ssh_close_tx: Option<Sender<()>>,
}

/// 全局会话注册表：sessionId → SessionHandle
#[derive(Default)]
pub struct SessionRegistry {
    sessions: Mutex<HashMap<String, SessionHandle>>,
    /// SSH 会话底层 russh Handle（供 SFTP / 资源监控复用同一连接开额外 channel）。
    /// 用 Arc 共享（russh Handle 自身不可 Clone）：注册表与后台 task 各持一份，refcount 归零时连接关闭。
    ssh_handles:
        Mutex<HashMap<String, Arc<russh::client::Handle<crate::session::ssh::SshHandler>>>>,
}

/// 单次 `term_fetch_lines` 的最大行数上限：视口补行一次只缺几十行，超过上限视为异常调用。
pub const TERM_FETCH_LINES_MAX: usize = 4096;

impl SessionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册新会话；同 id 已存在时由调用方决定（现为 refresh 重推快照，不再 resize）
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

    /// 本地会话 shell 进程的当前工作目录（文件管理面板打开时现查）。
    /// SSH 会话无本地进程、读取失败（如提权 shell）均返回 None，由前端回退到起始目录。
    pub fn process_cwd(&self, session_id: &str) -> Result<Option<String>, String> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| "session registry poisoned".to_string())?;
        let Some(handle) = sessions.get(session_id) else {
            return Err(format!("session not found: {session_id}"));
        };
        let Some(child) = handle.child.as_ref() else {
            return Ok(None);
        };
        let child = child
            .lock()
            .map_err(|_| "child lock poisoned".to_string())?;
        let Some(pid) = child.process_id() else {
            return Ok(None);
        };
        Ok(crate::session::local::process_cwd(pid))
    }

    /// 登记 SSH 会话底层 russh Handle，供 SFTP / 资源监控在同一连接开额外 channel。
    pub fn attach_ssh_handle(
        &self,
        session_id: &str,
        handle: Arc<russh::client::Handle<crate::session::ssh::SshHandler>>,
    ) {
        self.ssh_handles
            .lock()
            .expect("ssh handles poisoned")
            .insert(session_id.to_string(), handle);
    }

    /// 取 SSH 会话底层 russh Handle 的克隆（Arc 共享，不影响原会话）；无则 None。
    /// 预留给 M5 SFTP / M6 资源监控（在同一连接开额外 channel）。
    #[allow(dead_code)]
    pub fn get_ssh_handle(
        &self,
        session_id: &str,
    ) -> Option<Arc<russh::client::Handle<crate::session::ssh::SshHandler>>> {
        self.ssh_handles
            .lock()
            .expect("ssh handles poisoned")
            .get(session_id)
            .cloned()
    }

    /// 会话结束时摘除底层 russh Handle（与 kill_then_remove 配套）。
    pub fn detach_ssh_handle(&self, session_id: &str) {
        self.ssh_handles
            .lock()
            .expect("ssh handles poisoned")
            .remove(session_id);
    }

    /// 闭包式短锁访问（command 均为同步调用，闭包内禁止 await）
    fn with_handle<R>(&self, session_id: &str, f: impl FnOnce(&SessionHandle) -> R) -> Option<R> {
        let guard = self.sessions.lock().expect("session registry poisoned");
        guard.get(session_id).map(f)
    }

    /// 投递输入字节：普通输入走丢新 FIFO；中断信号 `0x03` 走容量 1 的优先通道，
    /// 避免编译高频输出/大量在途输入把 Ctrl+C 挤出队列（DEF-63）。
    pub fn send_input(&self, session_id: &str, bytes: Vec<u8>) -> bool {
        self.with_handle(session_id, |h| {
            if bytes.as_slice() == [0x03] {
                // 通道已满说明已有中断在途，重复 Ctrl+C 视为送达，无需排队
                return match h.interrupt_tx.try_send(()) {
                    Ok(()) | Err(tokio::sync::mpsc::error::TrySendError::Full(())) => true,
                    Err(tokio::sync::mpsc::error::TrySendError::Closed(())) => false,
                };
            }
            h.input_tx.try_send(bytes).is_ok()
        })
        .unwrap_or(false)
    }

    /// 切换输出解码编码：label 为编码名（UTF-8 / GBK / Big5 / Shift_JIS …），
    /// 交给 encoding_rs 按 WHATWG 标签解析；返回规范化后的编码名供状态栏展示。
    /// 只影响之后的输出，历史字符无法回改。
    pub fn set_encoding(&self, session_id: &str, label: &str) -> Result<String, String> {
        let encoding = encoding_rs::Encoding::for_label(label.trim().as_bytes())
            .ok_or_else(|| format!("unsupported encoding: {label}"))?;
        self.with_handle(session_id, |h| {
            let mut st = h.term.lock().expect("term state poisoned");
            st.set_encoding(encoding).to_string()
        })
        .ok_or_else(|| format!("session not found: {session_id}"))
    }

    /// 终端尺寸调整：只投递到 resize_tx，由 term_task 在字节流边界上统一应用。
    ///
    /// 不在 command 线程直接调 `master.resize`：那会让 ConPTY 立刻按新尺寸重绘，
    /// 而 Term grid 要等到下一个 tick 才改尺寸，重绘帧就可能按【旧尺寸】解析，
    /// 光标被错放到中间尺寸的行列上——readline 随后按错误位置补画提示符，
    /// 表现为「最大化/恢复几次后多出 `$` 行」。统一由 term_task 处理可保证
    /// 「先解析已缓冲字节（旧尺寸）→ 再改 PTY 与 grid」的顺序确定。
    pub fn resize(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), String> {
        crate::cursor_trace::log(
            "rust",
            format!("[{}] RESIZE_CMD cols={} rows={}", session_id, cols, rows),
        );
        self.with_handle(session_id, |h| {
            // 尺寸与当前 grid 完全一致：直接忽略。即使不改变行列，ConPTY 也会因 resize
            // 触发整屏重绘、shell 收到 SIGWINCH 重排提示符；重复下发就是「切 tab / 打开
            // 设置返回后 Git Bash 光标漂移」的高危来源。真正变化才继续往下走。
            {
                let st = h.term.lock().expect("term state poisoned");
                let (cur_cols, cur_rows) = st.size();
                if cur_cols == cols && cur_rows == rows {
                    crate::cursor_trace::log(
                        "rust",
                        format!("[{}] RESIZE_NOOP cols={} rows={}", session_id, cols, rows),
                    );
                    return;
                }
            }
            // 满则丢新：resize 低频，窗口拖动中丢中间帧无影响
            let _ = h.resize_tx.try_send((cols, rows));
        })
        .ok_or_else(|| format!("session not found: {session_id}"))
    }

    /// 请求重推一帧快照（不改变尺寸）。供 `create_session` / `create_ssh_session`
    /// 对「已存在会话」的重复创建使用：组件重挂载后需要一次快照重绘，但绝不能借此
    /// 把活动 PTY 缩到前端传入的占位尺寸。返回会话是否存在。
    pub fn refresh(&self, session_id: &str) -> bool {
        self.with_handle(session_id, |h| {
            h.term
                .lock()
                .expect("term state poisoned")
                .request_refresh();
        })
        .is_some()
    }

    /// 终端滚动（相对）：正 delta 回看历史，负 delta 向实时区。
    /// 投递到会话内有序通道而非直接抢 term 锁，保证与 scroll_to 的提交序（DEF-05）。
    pub fn term_scroll(&self, session_id: &str, delta: i32) -> Result<(), String> {
        let tx = self
            .with_handle(session_id, |h| h.scroll_tx.clone())
            .ok_or_else(|| format!("session not found: {session_id}"))?;
        tx.try_send(ScrollRequest::Delta(delta))
            .map_err(|e| format!("enqueue scroll failed: {e}"))
    }

    /// 终端滚动（绝对）：offset 0=实时底部，max=历史最顶；滚动条拖拽用。
    /// 与相对滚动共用同一有序通道，后发先至时按提交序执行（DEF-05）。
    pub fn term_scroll_to(&self, session_id: &str, offset: usize) -> Result<(), String> {
        let tx = self
            .with_handle(session_id, |h| h.scroll_tx.clone())
            .ok_or_else(|| format!("session not found: {session_id}"))?;
        tx.try_send(ScrollRequest::To(offset))
            .map_err(|e| format!("enqueue scroll_to failed: {e}"))
    }

    /// 导出完整缓冲区（历史+可见）供搜索：短锁访问 Term 状态构建，不依赖事件流快照
    pub fn search_buffer(&self, session_id: &str) -> Option<TermBuffer> {
        self.with_handle(session_id, |h| {
            let st = h.term.lock().expect("term state poisoned");
            build_full_buffer(st.term(), session_id)
        })
    }

    /// 导出完整缓冲区（历史+可见）为纯文本：短锁遍历 Term grid 拼字符串后立即释放，
    /// 文件 IO 在锁外做。长历史导出期间该会话的 16ms 推送会短暂延后，写完即恢复。
    pub fn export_text(&self, session_id: &str) -> Result<(String, usize), String> {
        self.with_handle(session_id, |h| {
            let st = h.term.lock().expect("term state poisoned");
            build_export_text(st.term())
        })
        .ok_or_else(|| format!("session not found: {session_id}"))
    }

    /// 按绝对行号取行（折叠视图补齐视口外行）：短锁读取 Term grid，不改变滚动/脏状态。
    ///
    /// 边界：单次最多 `TERM_FETCH_LINES_MAX` 行，超出直接拒绝，避免前端异常请求一次性
    /// 锁住 term 长时间序列化整段历史。
    pub fn fetch_lines(&self, session_id: &str, line_nos: &[u32]) -> Result<TermLines, String> {
        if line_nos.len() > TERM_FETCH_LINES_MAX {
            return Err(format!(
                "too many lines requested: {} > {TERM_FETCH_LINES_MAX}",
                line_nos.len()
            ));
        }
        self.with_handle(session_id, |h| {
            let st = h.term.lock().expect("term state poisoned");
            TermLines {
                session_id: session_id.to_string(),
                lines: st.fetch_lines(line_nos),
            }
        })
        .ok_or_else(|| format!("session not found: {session_id}"))
    }

    /// 清屏：清可见区与回滚历史（与 shell clear 的屏幕效果一致，不写入 PTY）
    pub fn clear_screen(&self, session_id: &str) -> Result<(), String> {
        self.with_handle(session_id, |h| {
            h.term.lock().expect("term state poisoned").clear_screen();
        })
        .ok_or_else(|| format!("session not found: {session_id}"))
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
                // 本地 PTY：kill 子进程（PTY 断开 → read task EOF → term task 退出）
                if let Some(child) = &h.child {
                    if let Ok(mut child) = child.lock() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
                // SSH：发送关闭信号，后台 task 关闭 channel 并触发清理（unregister + host 状态）
                if let Some(tx) = &h.ssh_close_tx {
                    let _ = tx.try_send(());
                }
                true
            }
            None => false,
        }
    }
}

// ===== SessionManager：主机/会话列表（会话面板真实数据源） =====

/// 主机条目（会话面板第一段「主机列表」每一行的数据源）。
///
/// 与 PROMPT_TEMPLATE 后端数据模型一致：host_type 区分本地 shell / SSH 预设，
/// status 区分 ✓已连接 / ●连接中 / ✕已断开 / ⚙预设未连，session_count 用于 badge。
/// group 为分组路径（支持「环境/区域」多级，用 `/` 分隔），前端据此渲染嵌套分组树。
#[derive(Clone, serde::Serialize)]
pub struct HostEntry {
    /// 主机唯一标识（本地 shell 形如 `local-<shellId>`，由前端按此 id 关联会话）
    pub host_id: String,
    /// 主机类型：`local`（本机 shell） / `ssh`（SSH 预设） / `preset`（未连接预设）
    pub host_type: String,
    /// 展示名（如 `PowerShell` / `prod-web-01`）
    pub display_name: String,
    /// 主机地址（本地 shell 为空，SSH 为 IP/域名）
    pub host_addr: String,
    /// 连接状态：`connected` / `connecting` / `disconnected` / `preset`
    pub status: String,
    /// 活跃会话数（badge 显示）
    pub session_count: u32,
    /// 最近一次连接时间戳（毫秒；断连时展示用），无则 null
    pub last_connected_at: Option<u64>,
    /// 本地 shell 的可执行命令覆盖（gitbash 非固定路径 / wsl 发行版需要；其余为 None，启动命令由后端推导）
    pub exec_path: Option<String>,
    /// 所属分组路径（多级用 `/` 分隔，如 `生产环境/华东`）
    pub group: String,
}

/// 会话条目（会话面板第三段「会话详情」每一行的数据源）。
#[derive(Clone, serde::Serialize)]
pub struct SessionInfo {
    /// 会话唯一标识（= create_session 的 session_id，对应一个 PTY）
    pub session_id: String,
    /// 归属主机 id
    pub host_id: String,
    /// 展示名（如 `1. PowerShell` / `top`）
    pub display_name: String,
    /// 会话状态：`active` / `connecting` / `disconnected`
    pub status: String,
    /// 是否为当前活动会话（主区对应 tab 激活中）
    pub is_active: bool,
    /// 创建时间戳（毫秒）
    pub created_at: u64,
    /// 会话字节流实际编码（如 `UTF-8`）；由后端按 shell 种类/启动参数确定，供状态栏显示真实值
    pub encoding: String,
    /// Windows 代码页编号（CMD 显式 chcp 65001 后为 65001；非 Windows 控制台会话为 0）
    pub code_page: u32,
}

/// 群发成员：一个已连接主机 + 其目标 PTY 会话。
///
/// `host_id` 体现「群发关联哪些已连接主机」；`session_id` 是真正投递命令的独立 PTY
/// 会话（`bc_` 前缀，不与主区已开 tab 共用，避免双画布争抢 resize）。
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BroadcastMember {
    pub host_id: String,
    pub session_id: String,
}

/// 群发会话：在后端建模为**单一会话对象**，关联多个已连接主机。
///
/// 与前端 `broadcastTargets` 一一对应（members 即各目标会话）。仅作数据模型，
/// 不进 `session-list` 快照、不在左侧面板展示；网格分块仍按 members 逐个渲染，
/// 概念上与「一个群发会话关联多个已连接主机」保持一致。
#[derive(Clone, serde::Serialize)]
pub struct BroadcastSession {
    /// 群发会话唯一标识（`broadcast-<ts>`）
    pub id: String,
    /// 成员列表：每个成员关联一个已连接主机及其目标 PTY 会话
    pub members: Vec<BroadcastMember>,
}

/// `session-list` 事件 / `list_sessions` 命令的完整载荷（全量快照）
#[derive(Clone, serde::Serialize)]
pub struct SessionList {
    /// 全部主机条目
    pub hosts: Vec<HostEntry>,
    /// 全部活跃会话条目
    pub sessions: Vec<SessionInfo>,
}

/// 当前 Unix 毫秒时间戳（冷路径，仅状态变更时调用，无性能顾虑）
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 本地 shell 主机所属分组名（与前端 `LOCAL_ENV_GROUP` 一致）
const LOCAL_ENV_GROUP: &str = "本地环境";

/// 生成本地 shell 主机在「本地环境」分组内的展示次序：
/// CMD → PowerShell → Git Bash → WSL（同类变体紧随其后：管理员 CMD 归 CMD、
/// PowerShell 7 归 PowerShell），未知 id 排末尾。
///
/// 仅按 `host_id` 的 `local-` 后缀分类，与展示名无关，故改名不会打乱顺序。
fn local_shell_order(host_id: &str) -> u8 {
    match host_id.strip_prefix("local-") {
        Some("cmd") | Some("admincmd") => 0,
        Some("powershell") | Some("pwsh") => 1,
        Some("gitbash") => 2,
        Some(id) if id.starts_with("wsl-") => 3,
        _ => u8::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::{local_shell_order, LOCAL_ENV_GROUP};

    /// DEF-63 AC1：普通输入队列饱和时 `0x03` 仍走中断优先通道送达，重复 Ctrl+C 视为已在途。
    #[test]
    fn interrupt_bypasses_full_input_queue() {
        use super::{SessionHandle, SessionRegistry};
        use crate::terminal::TermState;
        use std::sync::{Arc, Mutex};

        let (input_tx, _input_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(1);
        let (interrupt_tx, mut interrupt_rx) = tokio::sync::mpsc::channel::<()>(1);
        let (resize_tx, _resize_rx) = tokio::sync::mpsc::channel::<(u16, u16)>(1);
        let (scroll_tx, _scroll_rx) = tokio::sync::mpsc::channel::<super::ScrollRequest>(1);
        // 先塞满普通输入队列
        assert!(input_tx.try_send(b"a".to_vec()).is_ok());
        assert!(!input_tx.try_send(b"b".to_vec()).is_ok());
        let registry = SessionRegistry::new();
        registry.insert(
            "s1".into(),
            SessionHandle {
                input_tx,
                interrupt_tx,
                resize_tx,
                scroll_tx,
                term: Arc::new(Mutex::new(TermState::new_with_history(20, 4, 20))),
                child: None,
                ssh_close_tx: None,
            },
        );
        assert!(registry.send_input("s1", vec![0x03]));
        assert_eq!(interrupt_rx.try_recv(), Ok(()));
        // 中断已在途时重复 Ctrl+C 不报错、不阻塞
        assert!(registry.send_input("s1", vec![0x03]));
        // 普通输入仍然满则丢新
        assert!(!registry.send_input("s1", b"c".to_vec()));
    }

    /// DEF-05 AC3：滚动请求经同一 FIFO 通道按提交序执行，`scroll_to(0)` 不被在途 delta 覆盖。
    #[test]
    fn scroll_requests_execute_in_submission_order() {
        use super::ScrollRequest;
        use crate::terminal::TermState;

        let (tx, mut rx) = tokio::sync::mpsc::channel::<ScrollRequest>(8);
        // 提交序：回看 5 行 → 打字回底 → 再回看 2 行
        tx.try_send(ScrollRequest::Delta(5)).unwrap();
        tx.try_send(ScrollRequest::To(0)).unwrap();
        tx.try_send(ScrollRequest::Delta(2)).unwrap();

        let mut st = TermState::new_with_history(20, 4, 20);
        for i in 0..20 {
            st.feed_bytes(format!("line-{i:02}\r\n").as_bytes());
        }
        let _ = st.snapshot("p"); // 消费批次时间，只关心滚动状态

        while let Ok(req) = rx.try_recv() {
            match req {
                ScrollRequest::Delta(d) => st.scroll(d),
                ScrollRequest::To(off) => st.scroll_to(off),
            }
        }
        assert_eq!(
            st.snapshot("p").display_offset,
            2,
            "最终 offset 应反映提交序最后一条请求（回看 2 行）"
        );
    }

    #[test]
    fn local_shell_order_groups_cmd_powershell_gitbash_wsl() {
        // 四类主次序
        assert!(local_shell_order("local-cmd") < local_shell_order("local-powershell"));
        assert!(local_shell_order("local-powershell") < local_shell_order("local-gitbash"));
        assert!(local_shell_order("local-gitbash") < local_shell_order("local-wsl-Ubuntu-22.04"));
        // 同类变体归到对应类别
        assert_eq!(
            local_shell_order("local-admincmd"),
            local_shell_order("local-cmd")
        );
        assert_eq!(
            local_shell_order("local-pwsh"),
            local_shell_order("local-powershell")
        );
        // 多个 WSL 发行版同类
        assert_eq!(
            local_shell_order("local-wsl-Debian"),
            local_shell_order("local-wsl-Ubuntu-22.04")
        );
        // 非本地主机 / 未知 id 排末尾
        assert_eq!(local_shell_order("h_ssh_01"), u8::MAX);
        assert_eq!(local_shell_order("local-unknown"), u8::MAX);
        assert_eq!(LOCAL_ENV_GROUP, "本地环境");
    }

    #[test]
    fn snapshot_orders_local_env_group_by_shell() {
        let mgr = super::SessionManager::new();
        // 故意乱序 seed，验证快照仍按固定 shell 次序输出
        let shells = [
            ("wsl-Ubuntu-22.04", "Ubuntu-22.04"),
            ("gitbash", "Git Bash"),
            ("pwsh", "PowerShell 7"),
            ("powershell", "PowerShell"),
            ("admincmd", "命令提示符（管理员CMD）"),
            ("cmd", "命令提示符 (CMD)"),
        ];
        mgr.seed_local_shells(
            &shells
                .iter()
                .map(|(id, name)| super::local::LocalShell {
                    id: (*id).into(),
                    name: (*name).into(),
                    available: true,
                    exec_path: None,
                })
                .collect::<Vec<_>>(),
        );
        let names: Vec<String> = mgr
            .snapshot()
            .hosts
            .into_iter()
            .map(|h| h.display_name)
            .collect();
        assert_eq!(
            names,
            vec![
                "命令提示符 (CMD)",
                "命令提示符（管理员CMD）",
                "PowerShell",
                "PowerShell 7",
                "Git Bash",
                "Ubuntu-22.04",
            ]
        );
    }
}

/// 由主机类型与活跃会话数推导连接状态（单一事实来源，保证前端「已连接」列表随会话开关刷新）：
/// - 预设主机（`preset`）无真实 SSH 连接，固定 `preset`；
/// - 其余主机：有活跃会话 → `connected`，会话归零 → `disconnected`。
fn derive_status(host_type: &str, session_count: u32) -> String {
    if host_type == "preset" {
        return "preset".into();
    }
    if session_count == 0 {
        "disconnected".into()
    } else {
        "connected".into()
    }
}

/// 会话管理器：维护主机条目 + 会话条目，状态变更时经 Tauri event 推送全量快照。
///
/// # 线程安全
/// 内部用 `std::sync::Mutex` 保护（command 均为同步调用，持锁做短操作后立即释放，
/// 无跨 await 持锁）。AppHandle 存于独立 Mutex，emit 时克隆（Arc 内部，O(1)）后释放，
/// 不与其他锁形成嵌套竞争。
pub struct SessionManager {
    inner: Mutex<SessionManagerInner>,
    /// 用于推送 `session-list` 事件；setup 阶段注入（Tauri 未就绪前为 None）
    app: Mutex<Option<AppHandle>>,
}

/// SessionManager 内部可变状态（持锁访问）
struct SessionManagerInner {
    /// 主机条目表（按 host_id 索引）
    hosts: std::collections::HashMap<String, HostEntry>,
    /// 会话条目表（按 session_id 索引）
    sessions: std::collections::HashMap<String, SessionInfo>,
    /// 群发会话表（按 broadcast id 索引）；仅数据模型，不进 session-list 快照
    broadcasts: std::collections::HashMap<String, BroadcastSession>,
}

impl SessionManager {
    /// 新建空管理器（AppHandle 在 Tauri setup 阶段注入）
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(SessionManagerInner {
                hosts: std::collections::HashMap::new(),
                sessions: std::collections::HashMap::new(),
                broadcasts: std::collections::HashMap::new(),
            }),
            app: Mutex::new(None),
        }
    }

    /// 注入 AppHandle（Tauri setup 阶段调用一次，用于后续 emit 事件）
    pub fn set_app(&self, app: AppHandle) {
        *self.app.lock().expect("session manager app poisoned") = Some(app);
    }

    /// 用本机可用 shell 初始化本地主机条目（setup 阶段调用）。
    ///
    /// 每个可用 shell 生成一个 `local-<shellId>` 主机（如 `local-cmd` / `local-powershell`），
    /// 归入「本地环境」分组；初始状态 `disconnected`（尚无活跃会话），打开终端后会话数 +1，状态转 `connected`。
    /// 注意 host_id 必须带 `local-` 前缀：前端据此解析 `shell` 种类、后端 `create_session` 回退推导也依赖此前缀。
    pub fn seed_local_shells(&self, shells: &[LocalShell]) {
        let mut inner = self.inner.lock().expect("session manager poisoned");
        for s in shells {
            if !s.available {
                continue;
            }
            let host_id = format!("local-{}", s.id);
            if let Some(existing) = inner.hosts.get_mut(&host_id) {
                // 后台深度检测后到：启动期快速 seed 没拿到 exec_path 时补齐具体启动命令，
                // 避免每次新建该终端都重新走一遍完整路径探测（含 spawn 外部进程）。
                if existing.exec_path.is_none() && s.exec_path.is_some() {
                    existing.exec_path = s.exec_path.clone();
                }
                continue;
            }
            inner.hosts.insert(
                host_id.clone(),
                HostEntry {
                    host_id,
                    host_type: "local".into(),
                    display_name: s.name.clone(),
                    host_addr: String::new(),
                    status: derive_status("local", 0),
                    session_count: 0,
                    last_connected_at: None,
                    exec_path: s.exec_path.clone(),
                    group: LOCAL_ENV_GROUP.into(),
                },
            );
        }
    }

    /// 后台深度检测完成后 seed：等价于 `seed_local_shells` + 主动推送一次 `session-list`，
    /// 让前端在启动稍后阶段补上 Git Bash（非标路径）/ WSL 各发行版主机，无需刷新即可见。
    pub fn seed_local_shells_and_notify(&self, shells: &[LocalShell]) {
        self.seed_local_shells(shells);
        self.emit_list();
    }

    /// 取某主机的可执行命令覆盖（无则返回 None，由调用方按 ShellKind 推导默认命令）。
    pub fn host_exec(&self, host_id: &str) -> Option<String> {
        self.inner
            .lock()
            .expect("session manager poisoned")
            .hosts
            .get(host_id)
            .and_then(|h| h.exec_path.clone())
    }

    /// 注册一个会话（默认 UTF-8 / 无代码页）：SSH 等非 Windows 控制台会话使用。
    ///
    /// # 参数
    /// - `host_id`：会话归属主机（本地 shell 为 `local-<shellId>`；未知 id 则补建占位主机）
    /// - `session_id`：PTY 会话标识（= create_session 的入参）
    /// - `display_name`：会话展示名（如 `1. PowerShell`）
    pub fn register_session(&self, host_id: &str, session_id: &str, display_name: &str) {
        self.register_session_with_encoding(host_id, session_id, display_name, "UTF-8", 0);
    }

    /// 注册一个会话并登记其字节流编码：确保归属主机存在，会话数 +1，追加会话条目后推送列表。
    ///
    /// 本地 CMD 启动时显式 `chcp 65001`，编码元数据据此写入，供状态栏显示真实值；
    /// 其余会话走 `register_session` 的默认值。
    ///
    /// # 参数
    /// - `host_id`：会话归属主机（本地 shell 为 `local-<shellId>`；未知 id 则补建占位主机）
    /// - `session_id`：PTY 会话标识（= create_session 的入参）
    /// - `display_name`：会话展示名（如 `1. PowerShell`）
    /// - `encoding`：会话字节流实际编码名（如 `UTF-8`）
    /// - `code_page`：Windows 代码页编号；非 Windows 控制台会话传 0
    pub fn register_session_with_encoding(
        &self,
        host_id: &str,
        session_id: &str,
        display_name: &str,
        encoding: &str,
        code_page: u32,
    ) {
        {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            let host = inner
                .hosts
                .entry(host_id.to_string())
                .or_insert_with(|| HostEntry {
                    host_id: host_id.to_string(),
                    host_type: "unknown".into(),
                    display_name: host_id.to_string(),
                    host_addr: String::new(),
                    status: derive_status("unknown", 0),
                    session_count: 0,
                    last_connected_at: None,
                    exec_path: None,
                    group: "未分组".into(),
                });
            host.session_count += 1;
            host.status = derive_status(&host.host_type, host.session_count);
            host.last_connected_at = Some(now_ms());
            inner.sessions.insert(
                session_id.to_string(),
                SessionInfo {
                    session_id: session_id.to_string(),
                    host_id: host_id.to_string(),
                    display_name: display_name.to_string(),
                    status: "active".into(),
                    is_active: true,
                    created_at: now_ms(),
                    encoding: encoding.to_string(),
                    code_page,
                },
            );
        }
        self.emit_list();
    }

    /// 注销一个会话：移除会话条目，归属主机会话数 -1；会话归零时状态转 `disconnected`
    /// （前端「已连接」列表据此移除该主机），preset 主机固定保持 `preset`。
    pub fn unregister_session(&self, session_id: &str) {
        {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            if let Some(info) = inner.sessions.remove(session_id) {
                if let Some(host) = inner.hosts.get_mut(&info.host_id) {
                    host.session_count = host.session_count.saturating_sub(1);
                    host.status = derive_status(&host.host_type, host.session_count);
                }
            }
        }
        self.emit_list();
    }

    /// 查询某主机当前登记的会话数（关闭连接中 tab 时判断是否还有其它会话）
    pub fn host_session_count(&self, host_id: &str) -> usize {
        let inner = self.inner.lock().expect("session manager poisoned");
        inner
            .sessions
            .values()
            .filter(|s| s.host_id == host_id)
            .count()
    }

    /// 修改主机所属分组（前端拖拽归类后调用），随后推送列表让前端重建嵌套分组树。
    pub fn set_host_group(&self, host_id: &str, group: &str) {
        {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            if let Some(host) = inner.hosts.get_mut(host_id) {
                host.group = group.to_string();
            }
        }
        self.emit_list();
    }

    /// 新增预设主机（前端「新建主机」调用，无 SSH 地址；真实 SSH 连接见 ensure_ssh_host）。
    pub fn add_host(&self, host_id: &str, name: &str, group: &str) {
        {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            inner
                .hosts
                .entry(host_id.to_string())
                .or_insert_with(|| HostEntry {
                    host_id: host_id.to_string(),
                    host_type: "preset".into(),
                    display_name: name.to_string(),
                    host_addr: String::new(),
                    status: "preset".into(),
                    session_count: 0,
                    last_connected_at: None,
                    exec_path: None,
                    group: group.to_string(),
                });
        }
        self.emit_list();
    }

    /// 删除主机条目（前端「删除连接」调用）：从注册表移除该 host_id 并广播最新列表。
    /// 仅清理元数据；该主机已开的 PTY 会话由前端负责关闭（见 frontend deleteHost → closeHostTabs）。
    pub fn remove_host(&self, host_id: &str) {
        {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            inner.hosts.remove(host_id);
        }
        self.emit_list();
    }

    /// 新增/更新 SSH 主机条目（前端「新建主机」调用，真实 SSH 连接目标）。
    ///
    /// 与 `add_host`（preset）不同：SSH 主机带地址与端口，初始状态 `connecting`，
    /// 连接成功后由 `register_session` 依据会话数转 `connected`，失败由调用方转 `disconnected`。
    pub fn ensure_ssh_host(&self, host_id: &str, name: &str, addr: &str, port: u16, group: &str) {
        {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            let entry = inner
                .hosts
                .entry(host_id.to_string())
                .or_insert_with(|| HostEntry {
                    host_id: host_id.to_string(),
                    host_type: "ssh".into(),
                    display_name: name.to_string(),
                    host_addr: String::new(),
                    status: "connecting".into(),
                    session_count: 0,
                    last_connected_at: None,
                    exec_path: None,
                    group: group.to_string(),
                });
            entry.host_type = "ssh".into();
            entry.display_name = name.to_string();
            entry.host_addr = format!("{addr}:{port}");
            entry.group = group.to_string();
            entry.status = "connecting".into();
        }
        self.emit_list();
    }

    /// 直接设置主机连接状态（会话数为零时关 tab / 连接中取消，绕过 session_count 推导）。
    pub fn set_host_status(&self, host_id: &str, status: &str) {
        {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            if let Some(host) = inner.hosts.get_mut(host_id) {
                host.status = status.to_string();
            }
        }
        self.emit_list();
    }

    /// 按当前会话数重新推导主机连接状态，并推送列表。
    ///
    /// 同一 SSH 主机可同时存在多个会话（如多个 opencode tab）。任一会话连接失败或远端断开时，
    /// 不能把整台主机硬置为 `disconnected`——其余会话仍在工作，连接列表的点应保持绿色。
    /// 有活跃会话 → `connected`，会话归零 → `disconnected`（preset 主机固定 `preset`）。
    pub fn recompute_host_status(&self, host_id: &str) {
        {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            if let Some(host) = inner.hosts.get_mut(host_id) {
                host.status = derive_status(&host.host_type, host.session_count);
            }
        }
        self.emit_list();
    }

    /// 创建/替换一个群发会话：记录其成员（每个成员 = 一个已连接主机 + 目标 PTY 会话），
    /// 返回群发会话 id。群发在后端表现为**单一会话对象**，关联多个已连接主机。
    pub fn create_broadcast(&self, members: Vec<BroadcastMember>) -> String {
        let id = format!("broadcast-{}", now_ms());
        let mut inner = self.inner.lock().expect("session manager poisoned");
        inner.broadcasts.insert(
            id.clone(),
            BroadcastSession {
                id: id.clone(),
                members,
            },
        );
        id
    }

    /// 取群发会话的成员列表（broadcast_command 据此扇出到各目标 PTY 会话）。
    pub fn broadcast_members(&self, broadcast_id: &str) -> Option<Vec<BroadcastMember>> {
        let inner = self.inner.lock().expect("session manager poisoned");
        inner
            .broadcasts
            .get(broadcast_id)
            .map(|b| b.members.clone())
    }

    /// 关闭群发会话：移除记录，并 kill 其全部 `bc_` 成员会话。
    /// 所有群发目标均为独立 `bc_` 会话，群发结束后统一回收，避免注册表里堆积孤儿 PTY。
    pub fn close_broadcast(&self, registry: &SessionRegistry, broadcast_id: &str) {
        let members = {
            let mut inner = self.inner.lock().expect("session manager poisoned");
            inner.broadcasts.remove(broadcast_id).map(|b| b.members)
        };
        if let Some(members) = members {
            for m in members {
                // 回收群发专属的独立会话；主区 tab 的原会话不在成员列表内，不受影响
                if m.session_id.starts_with("bc_") {
                    registry.kill_then_remove(&m.session_id);
                }
            }
        }
    }

    /// 生成当前全量快照（冷路径，调用频率低，clone 可接受）
    pub fn snapshot(&self) -> SessionList {
        let inner = self.inner.lock().expect("session manager poisoned");
        let mut hosts: Vec<HostEntry> = inner.hosts.values().cloned().collect();
        let mut sessions: Vec<SessionInfo> = inner.sessions.values().cloned().collect();
        // 稳定排序：主机按 group；「本地环境」组内按固定 shell 次序，其余分组按 display_name；
        // 会话按 host_id→created_at。前端按推送顺序插入分组树，故这里决定最终展示顺序。
        hosts.sort_by(|a, b| {
            a.group.cmp(&b.group).then_with(|| {
                if a.group == LOCAL_ENV_GROUP {
                    local_shell_order(&a.host_id)
                        .cmp(&local_shell_order(&b.host_id))
                        .then(a.display_name.cmp(&b.display_name))
                } else {
                    a.display_name.cmp(&b.display_name)
                }
            })
        });
        sessions.sort_by(|a, b| {
            a.host_id
                .cmp(&b.host_id)
                .then(a.created_at.cmp(&b.created_at))
        });
        SessionList { hosts, sessions }
    }

    /// 推送 `session-list` 事件（Tauri 事件名按规范 `{domain}.{action}`）。
    /// 无订阅者 / 窗口关闭时 emit 失败属正常，静默忽略。
    fn emit_list(&self) {
        let app = self
            .app
            .lock()
            .expect("session manager app poisoned")
            .clone();
        if let Some(app) = app {
            let _ = app.emit("session-list", self.snapshot());
        }
    }
}

// ===== Tauri commands =====

/// 创建本地 PTY 会话（幂等：同 id 已存在则只调整尺寸）
///
/// `shell` 显式指定 shell 种类（"powershell"/"cmd"/"gitbash"/"wsl" 等）；
/// 省略时按 session_id 前缀 `local-<kind>` 推导，再否则取平台默认。
/// 创建本地 PTY 会话（幂等：同 id 已存在则只调整尺寸）
///
/// `shell` 显式指定 shell 种类（"powershell"/"cmd"/"gitbash"/"wsl" 等）；
/// 省略时按 session_id 前缀 `local-<kind>` 推导，再否则取平台默认。
/// `host_id` 为归属主机标识（本地 shell 形如 `local-<shellId>`），`display_name` 为会话展示名。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn create_session(
    runtime: State<'_, Arc<Runtime>>,
    registry: State<'_, SessionRegistry>,
    manager: State<'_, SessionManager>,
    config: State<'_, crate::config::ConfigState>,
    app: AppHandle,
    session_id: String,
    host_id: String,
    cols: u16,
    rows: u16,
    shell: Option<String>,
    display_name: String,
    cwd: Option<String>,
) -> Result<(), String> {
    // IPC 数据校验（安全第 11 条）：尺寸合理上限，防止异常值撑爆 grid
    let cols = cols.clamp(2, 500);
    let rows = rows.clamp(2, 200);
    if session_id.is_empty() || session_id.len() > 64 {
        return Err("invalid session_id".into());
    }
    if host_id.is_empty() || host_id.len() > 64 {
        return Err("invalid host_id".into());
    }
    if registry.contains(&session_id) {
        // 组件重挂载（如从设置页 / 主题页返回）会再次 create；此时后台 tab 处于
        // display:none，量不到真实几何，传进来的往往是 80x24 占位尺寸。若照旧 resize，
        // 活动 PTY 会被缩到占位尺寸，切回该 tab 再放大 → 两次 SIGWINCH 触发 Git Bash
        // 重排提示符，正是「切 tab 后光标跑位」的高危路径。这里只请求重推一帧快照
        // 供前端重绘，真实尺寸统一由可见后的 resize_session 显式校准。
        log::debug!("create_session: {session_id} already exists, refresh only");
        registry.refresh(&session_id);
        return Ok(());
    }
    // shell 种类推导：显式 > session id 前缀 > 平台默认
    let shell_kind = match shell.as_deref() {
        Some(s) => ShellKind::parse(s).unwrap_or_else(ShellKind::default),
        None if session_id.starts_with("local-") => {
            ShellKind::parse(&session_id["local-".len()..]).unwrap_or_else(ShellKind::default)
        }
        None => ShellKind::default(),
    };
    log::info!(
        "create_session: spawning local session {session_id} ({cols}x{rows}) shell={shell_kind:?}"
    );
    // 本地 shell 主机可能在后台深度检测阶段才确定具体启动命令（非标 gitbash 路径 / wsl 发行版），
    // 从已 seed 的主机条目取 exec 覆盖，优先于按 ShellKind 推导的默认命令。
    let mut exec_override = if host_id.starts_with("local-") {
        manager.host_exec(&host_id)
    } else {
        None
    };
    // 管理员 CMD：以 gsudo 提权运行（内嵌终端经 gsudo 桥接 UAC 后的提权 CMD 的 I/O）。
    // gsudo 缺失则友好提示，避免静默失败。
    if shell_kind == ShellKind::AdminCmd {
        match crate::session::local::find_gsudo(&app) {
            // 提权 CMD 同样是 cmd.exe，需一并切 CP65001 才能让中文输出为 UTF-8；
            // 并同步设带尾随空格的 PROMPT（$S），保持与普通 CMD 的输入视觉一致。
            // 命令整体作为 /K 的单个参数（引号内空格由 split_cmd 保留）。
            Some(g) => {
                exec_override = Some(format!(
                    "\"{}\" cmd.exe /D /K \"chcp 65001 >nul & prompt $P$G$S\"",
                    g
                ))
            }
            None => {
                return Err(
                    "未找到 gsudo，无法以管理员身份启动 CMD。请将 gsudo.exe 放入应用目录/PATH，或以管理员身份运行 MyTermBuddy。"
                        .into(),
                )
            }
        }
    }
    // 参数对象传入：本地会话启动所需的参数统一装进 LocalSessionSpec，
    // 避免 spawn 函数参数列表过长（clippy too_many_arguments）
    let handle = local::spawn_local_session(
        &runtime,
        app,
        local::LocalSessionSpec {
            session_id: session_id.clone(),
            shell: shell_kind,
            exec_override,
            cols,
            rows,
            cwd,
            scrollback: config.scrollback_lines(),
            shell_enhancement: config.shell_enhancement(),
        },
    )
    .inspect_err(|e| log::error!("create_session: spawn failed for {session_id}: {e}"))?;
    log::info!("create_session: session {session_id} ready");
    registry.insert(session_id.clone(), handle);
    // 登记到 SessionManager：归属主机会话数 +1，并推送 session-list 更新面板。
    // 群发专用会话（bc_ 前缀）是分块的执行容器而非用户资产：不注册、不推送，
    // 否则 session-list 同步会在「已连接主机」里凭空长出 bc_ 主机。
    // 编码元数据随列表一同下发，状态栏据此显示该会话的真实编码（替代前端硬编码 UTF-8）。
    if !session_id.starts_with("bc_") {
        let (encoding, code_page) = shell_kind.encoding();
        manager.register_session_with_encoding(
            &host_id,
            &session_id,
            &display_name,
            encoding,
            code_page,
        );
    }
    Ok(())
}

/// 凭据对 → 明文密码：id 长度校验后从加密 KV 取回，明文只在本函数内存存在。
///
/// `credential_id` 为空 / None 时原样返回传入密码；非空但凭据缺失 / 未设密码直接报错，
/// 避免拿着空密码去触发服务端认证失败。SSH 会话与临时 SFTP 连接共用此护栏。
pub(crate) fn resolve_credential_password(
    app: &tauri::AppHandle,
    password: String,
    credential_id: Option<&str>,
) -> Result<String, String> {
    let Some(cid) = credential_id.filter(|s| !s.is_empty()) else {
        return Ok(password);
    };
    if cid.len() > 128 {
        return Err("invalid credential id".into());
    }
    let store = crate::secrets::open(app)?;
    let v = store
        .get("credentials", cid)
        .ok_or_else(|| format!("凭据 {cid} 不存在"))?;
    let resolved = v
        .get("password")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if resolved.is_empty() {
        return Err(format!("凭据 {cid} 未设置密码"));
    }
    Ok(resolved)
}

/// 创建 SSH 会话（密码登录）：幂等——同 session_id 已存在则只调整尺寸。
///
/// 连接为异步，command handler 仅做参数校验 + 占位主机状态（connecting）+ 装配后台 task，
/// 立即返回 `Ok(())`；真实连接结果经 `session-list` 事件联动（connected / disconnected）。
/// 使用 `runtime` 注入的 tokio runtime spawn 连接 task，handler 本身不 `.await`（CODING_STANDARD 5.3）。
/// 前端「新建主机」弹窗按 camelCase 传参，与 Rust 签名严格匹配。
// 参数较多但拆 builder 反而更糟（CODING_STANDARD §17 明确允许 too_many_arguments）
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn create_ssh_session(
    runtime: State<'_, Arc<Runtime>>,
    registry: State<'_, SessionRegistry>,
    manager: State<'_, SessionManager>,
    config: State<'_, crate::config::ConfigState>,
    app: AppHandle,
    session_id: String,
    host_id: String,
    host: String,
    port: u16,
    user: String,
    password: String,
    // 凭据对引用（authMethod=credential 的主机）：非空时从秘钥库加密存储取回密码覆盖上方入参，
    // 明文不经前端回传；None / 空串 = 不使用凭据对
    credential_id: Option<String>,
    cols: u16,
    rows: u16,
    display_name: String,
    group: String,
    public_key: Option<ssh::PublicKeyRef>,
    // 远端起始目录（文件面板「在新标签打开」传入）：shell 就绪后发一条 cd 进入；None 用登录默认目录
    cwd: Option<String>,
    // X11 转发：是否启用 + 本地 DISPLAY + cookie（来自主机配置；cookie 敏感，禁止日志打印）
    x11_forwarding: Option<bool>,
    x11_display: Option<String>,
    x11_cookie: Option<String>,
) -> Result<(), String> {
    // IPC 数据校验（安全第 11 条）：尺寸合理上限 + 关键字段非空/长度护栏，禁止信任前端输入
    let cols = cols.clamp(2, 500);
    let rows = rows.clamp(2, 200);
    if session_id.is_empty() || session_id.len() > 64 {
        return Err("invalid session_id".into());
    }
    if host_id.is_empty() || host_id.len() > 64 {
        return Err("invalid host_id".into());
    }
    if host.is_empty() || host.len() > 256 {
        return Err("invalid host".into());
    }
    if user.is_empty() || user.len() > 128 {
        return Err("invalid user".into());
    }
    // 密码仅做长度护栏（禁止落盘、日志不打印），其余交给服务端认证
    if password.len() > 256 {
        return Err("password too long".into());
    }
    // 凭据对解析抽成 helper，供临时 SFTP 连接复用同一套护栏与解密流程。
    let password = resolve_credential_password(&app, password, credential_id.as_deref())?;
    // 公钥引用护栏：内联私钥长度上限、key_id 长度（过大直接拒绝，避免异常内存占用）
    if let Some(pk) = &public_key {
        if let Some(d) = &pk.key_data {
            if d.len() > 16384 {
                return Err("key data too long".into());
            }
        }
        if let Some(id) = &pk.key_id {
            if id.is_empty() || id.len() > 128 {
                return Err("invalid key id".into());
            }
        }
    }
    // 远端起始目录护栏：仅长度限制；内容由远端 shell 自行解析，非法目录最坏 cd 失败，
    // 用单引号包裹发送（见 ssh.rs），不允许内嵌单引号，防命令注入到远端 shell。
    if let Some(d) = &cwd {
        if d.len() > 4096 {
            return Err("cwd too long".into());
        }
    }
    // X11 护栏：长度上限 + 启用时必须提供 DISPLAY（IP 地址 / cookie 的回环校验在 ssh 模块完成，
    // cookie 绝不写日志）。未启用时忽略 DISPLAY/cookie，兼容旧前端不传这些参数。
    if let Some(d) = &x11_display {
        if d.len() > 256 {
            return Err("x11 display too long".into());
        }
    }
    if let Some(c) = &x11_cookie {
        if c.len() > 1024 {
            return Err("x11 cookie too long".into());
        }
    }
    // X11 是附加能力：勾选转发但 DISPLAY 留空时按「不启用 X11」降级处理，不阻断 SSH 连接。
    // 下方 build_x11_config 对空/非法 DISPLAY 返回 None，语义与此一致；
    // 不再因 DISPLAY 为空直接 Err（否则前端已允许留空保存、点开连接却报 "正在建立连接" 后无会话）。
    // 幂等：已存在的会话只请求重推快照（原因同 create_session：重挂载传入的尺寸
    // 可能是占位值，不能据此 resize 活动 PTY，避免切 tab 时多一次 SIGWINCH）
    if registry.contains(&session_id) {
        registry.refresh(&session_id);
        return Ok(());
    }
    // 先置主机状态 connecting（面板即时显示 ●），连接结果由后台 task 覆盖
    manager.ensure_ssh_host(&host_id, &display_name, &host, port, &group);
    // 若本次通过密钥库中的某把密钥登录，把 host_id 追加到该密钥的 bindings（去重），
    // 便于 SSH 密钥面板展示「该密钥绑定了几个主机」。
    if let Some(pk) = &public_key {
        if let Some(kid) = &pk.key_id {
            crate::key_manager::add_key_binding(&app, kid, &host_id);
        }
    }
    // 仅在启用且 DISPLAY 合法时构造 X11Config；解析失败在 ssh 模块记日志并降级为不启用，
    // 不阻断 SSH 连接本身（X11 是附加能力）。
    let x11 = if x11_forwarding.unwrap_or(false) {
        ssh::build_x11_config(
            x11_display.as_deref().unwrap_or(""),
            x11_cookie.as_deref().unwrap_or(""),
        )
    } else {
        None
    };
    // 主机默认进入路径按 host_id 从 hosts 表直查：所有 SSH 连接入口（普通连接 / 固定连接恢复 /
    // 群发会话 / 文件面板新标签）统一生效，无需给 create_ssh_session 增加 IPC 参数。
    // 显式 cwd 存在时由 ssh.rs 优先使用，此处查询仍安全但不会注入。
    let default_path = app
        .try_state::<crate::hosts::HostState>()
        .and_then(|hs| crate::hosts::default_path_for_host(&hs, &host_id).ok())
        .flatten();
    let params = ssh::SshConnectParams {
        host_id,
        display_name,
        host,
        port,
        user,
        password,
        cols,
        rows,
        scrollback: config.scrollback_lines(),
        public_key: public_key.clone(),
        cwd,
        default_path,
        x11,
    };
    let handle = ssh::spawn_ssh_session(&runtime, app, session_id.clone(), params);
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
    if let Some(bytes) = key_event_to_bytes(KeyEvent {
        key: &key,
        ctrl,
        alt,
        shift,
    }) {
        if !registry.send_input(&session_id, bytes) {
            return Err(format!("session not found or queue full: {session_id}"));
        }
    }
    Ok(())
}

/// 直写字节流到 PTY stdin（IME 组合输入/粘贴类文本；群发命令复用）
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

/// 密码提示候选采用：取回凭据对密码，直接写入会话 stdin 并回车。
///
/// 为什么放在后端：明文不经过前端（返回值与事件都不含密码），避免密码停留在 WebView
/// 内存或开发者工具里；与 `write_session` 共用同一条输入通道，保证幂等有序。
///
/// - `session_id`：目标会话（密码提示所在的本地 / SSH 会话）
/// - `credential_id`：秘钥库 `credentials` 命名空间的凭据 id
#[tauri::command]
pub fn credential_fill_password(
    app: AppHandle,
    registry: State<'_, SessionRegistry>,
    session_id: String,
    credential_id: String,
) -> Result<(), String> {
    if credential_id.is_empty() || credential_id.len() > 128 {
        return Err("invalid credential id".into());
    }
    let password = resolve_credential_password(&app, String::new(), Some(&credential_id))?;
    // 凭据创建时已限制 1024 字符；这里再兜一次，避免异常数据写爆通道
    if password.is_empty() || password.len() > 1024 {
        return Err("invalid credential password".into());
    }
    let mut bytes = password.into_bytes();
    bytes.push(b'\r');
    if !registry.send_input(&session_id, bytes) {
        return Err(format!("session not found or queue full: {session_id}"));
    }
    Ok(())
}

/// 切换会话显示编码（状态栏「编码」菜单）：返回后端规范化后的编码名。
///
/// 编码按会话独立：每个会话有自己的 TermState 与解码器，互不影响。
/// 切换后由后端用保存的原始输出重建 grid 重放，切换前的画面按新编码重新渲染，
/// 不清屏也不向 PTY 写 Ctrl+L（画面内容由重放恢复，shell 侧无感知）。
#[tauri::command]
pub fn set_session_encoding(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    encoding: String,
) -> Result<String, String> {
    registry.set_encoding(&session_id, &encoding)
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

/// 清屏：清可见区与回滚历史（与 shell clear 的屏幕效果一致）。
///
/// 不向 PTY 写 Ctrl+L/clear 命令，避免 shell 侧再插入空行或命令回显；
/// 直接修改本地 grid 后由 term_task 推新快照重绘。
#[tauri::command]
pub fn clear_session(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<(), String> {
    registry.clear_screen(&session_id)
}

/// 关闭会话：kill 子进程并从注册表移除，同时从 SessionManager 注销（会话数 -1，推送列表）。
///
/// `host_id` 可选：前端关 tab 时传入，用于在「连接中尚未注册会话」的场景里立即把主机
/// 置回 disconnected 并推送列表——否则连接任务要等失败/超时才补发状态，连接列表会
/// 残留一个零会话的主机节点数秒。若该主机仍有其它会话，则不改状态。
#[tauri::command]
pub fn close_session(
    registry: State<'_, SessionRegistry>,
    manager: State<'_, SessionManager>,
    session_id: String,
    host_id: Option<String>,
) -> Result<(), String> {
    registry.kill_then_remove(&session_id);
    manager.unregister_session(&session_id);
    if let Some(host_id) = host_id {
        if manager.host_session_count(&host_id) == 0 {
            manager.set_host_status(&host_id, "disconnected");
        }
    }
    Ok(())
}

/// 获取全量主机/会话列表快照（面板初始化时拉取一次；后续变更由 `session-list` 事件推送）。
///
/// # 返回
/// 当前所有 HostEntry + SessionInfo 的全量快照。
#[tauri::command]
pub fn list_sessions(manager: State<'_, SessionManager>) -> SessionList {
    manager.snapshot()
}

/// 查询本地会话 shell 进程的当前工作目录（文件管理面板打开时「现进入」当前目录）。
///
/// 返回 `Ok(None)` 表示 SSH 会话无本地进程或读取失败，前端回退到会话起始目录。
#[tauri::command]
pub fn session_cwd(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<Option<String>, String> {
    registry.process_cwd(&session_id)
}

/// 修改主机所属分组（前端拖拽归类后调用）。分组路径支持「环境/区域」多级（`/` 分隔）。
///
/// # 参数
/// - `host_id`：目标主机标识
/// - `group`：新分组路径（如 `生产环境/华东`）
#[tauri::command]
pub fn set_host_group(manager: State<'_, SessionManager>, host_id: String, group: String) {
    manager.set_host_group(&host_id, &group);
}

/// 新增预设主机（前端「新建主机」调用；无 SSH 地址；真实 SSH 连接见 ensure_ssh_host）。
///
/// # 参数
/// - `host_id`：前端生成的唯一标识
/// - `name`：展示名
/// - `group`：所属分组路径
#[tauri::command]
pub fn add_host(manager: State<'_, SessionManager>, host_id: String, name: String, group: String) {
    manager.add_host(&host_id, &name, &group);
}

/// 删除主机（前端「删除连接」调用；仅清注册表元数据，已开 PTY 由前端关闭）。
#[tauri::command]
pub fn remove_host(manager: State<'_, SessionManager>, host_id: String) {
    manager.remove_host(&host_id);
}

/// 创建群发会话（数据模型层）：记录成员（每个成员 = 一个已连接主机 + 目标 PTY 会话）。
///
/// 与前端 `broadcastTargets` 一一对应；群发在后端表现为单一会话对象。返回群发会话 id，
/// 后续 `broadcast_command` 按此 id 扇出。网格分块仍由前端按 members 逐个渲染。
///
/// # 参数
/// - `members`：目标成员列表（`hostId` + `sessionId`）
#[tauri::command]
pub fn create_broadcast(
    manager: State<'_, SessionManager>,
    members: Vec<BroadcastMember>,
) -> Result<String, String> {
    Ok(manager.create_broadcast(members))
}

/// 关闭群发会话（数据模型层）：移除记录并回收其专属 `bc_` 成员会话。
///
/// # 参数
/// - `broadcast_id`：群发会话 id
#[tauri::command]
pub fn close_broadcast(
    registry: State<'_, SessionRegistry>,
    manager: State<'_, SessionManager>,
    broadcast_id: String,
) {
    manager.close_broadcast(&registry, &broadcast_id);
}

/// 命令群发：把同一命令写入某群发会话关联的全部目标 PTY（追加换行使其执行）。
///
/// 群发在后端建模为单一会话对象（`create_broadcast` 创建），此处按 `broadcast_id`
/// 取出成员并扇出。所有成员均为独立 `bc_` 会话，不与主区 tab 共用 PTY：既避免
/// 两个不同尺寸画布争抢 resize 导致输出错乱，也不会污染 vim/top 等交互会话。
///
/// # 参数
/// - `broadcast_id`：群发会话 id
/// - `input`：要群发的命令文本（长度上限 4KB，超出视为异常）
///
/// # 返回
/// 实际送达的会话数（会话不存在或队列满则不计入）。
///
/// # 性能
/// 低频操作（用户回车触发），内部遍历成员逐个 try_send，无 batch 需求。
#[tauri::command]
pub fn broadcast_command(
    registry: State<'_, SessionRegistry>,
    manager: State<'_, SessionManager>,
    broadcast_id: String,
    input: String,
) -> Result<u32, String> {
    // IPC 校验：文本长度上限 4KB（与安全第 11 条一致）
    if input.len() > 4096 {
        return Err("broadcast input too long".into());
    }
    let members = match manager.broadcast_members(&broadcast_id) {
        Some(m) if !m.is_empty() => m,
        _ => return Ok(0),
    };
    if input.trim().is_empty() {
        return Ok(0);
    }
    // 命令后追加回车（CR），使其在各会话 PTY 中立即执行：ConPTY 输入按行模式处理，
    // 需要 CR 才触发执行；LF 只会被回显不执行（命令显示在画布上但 shell 无响应）
    let mut bytes = input.into_bytes();
    bytes.push(b'\r');
    let mut delivered = 0u32;
    for m in members {
        // 复用 SessionRegistry 的输入投递（丢新策略），满则跳过该会话
        if registry.send_input(&m.session_id, bytes.clone()) {
            delivered += 1;
        }
    }
    Ok(delivered)
}

/// 终端滚动（相对）：正 delta 回看历史，负 delta 向实时区（前端滚轮，每次 ±3 行）。
/// 滚动只改 display_offset 不动 grid，term_task 下一 tick 推送滚动后的新快照。
///
/// # 性能
/// 高频操作（滚轮 ~60 次/秒），实现为纯内存 scroll_display + 短锁，无 IO。
#[tauri::command]
pub fn term_scroll(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    delta: i32,
) -> Result<(), String> {
    registry.term_scroll(&session_id, delta)
}

/// 终端滚动（绝对）：滚动条点击/拖拽，直接跳到指定 offset（0=实时底部）。
#[tauri::command]
pub fn term_scroll_to(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    offset: u32,
) -> Result<(), String> {
    registry.term_scroll_to(&session_id, offset as usize)
}

/// 取会话完整缓冲区（历史+可见）用于搜索：覆盖事件流快照仅含可见行的局限，
/// 支持在超长输出里全量查找（含已滚上去的历史区）。
#[tauri::command]
pub fn term_search_buffer(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Option<TermBuffer> {
    registry.search_buffer(&session_id)
}

/// 导出结果：前端据此提示「已保存到 xxx（N 行）」。
#[derive(serde::Serialize)]
pub struct ExportTextResult {
    /// 实际写入的路径（前端保存对话框返回值）
    pub path: String,
    /// 写入行数（已去掉整体尾部空行）
    pub lines: u32,
    /// 文件字节数
    pub bytes: u64,
}

/// 把会话完整缓冲区（历史 + 可见）导出为 UTF-8 纯文本文件。
///
/// # 参数
/// - `session_id`：会话 id
/// - `path`：保存对话框返回的目标路径（父目录须已存在）
///
/// # 返回
/// 实际路径、行数、字节数；会话不存在或写入失败返回错误字符串。
///
/// # 原子性
/// 先写同目录临时文件再 rename 覆盖目标：写到一半失败不会破坏已存在的同名文件，
/// 也不留下半成品（失败时删临时文件）。
///
/// # 性能
/// 用户点击触发的冷路径：持 term 锁构建完整文本（与搜索面板 `term_search_buffer` 同口径），
/// 释放后再写盘，不涉及 16ms 推送热路径。
#[tauri::command]
pub fn session_export_text(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
) -> Result<ExportTextResult, String> {
    let (text, lines) = registry.export_text(&session_id)?;
    write_text_atomic(&path, &text)?;
    Ok(ExportTextResult {
        path,
        lines: lines as u32,
        bytes: text.len() as u64,
    })
}

/// 原子写文本：同目录临时文件 + rename 覆盖目标，失败清理临时文件。
fn write_text_atomic(path: &str, text: &str) -> Result<(), String> {
    let target = std::path::Path::new(path);
    let dir = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => {
            if !p.is_dir() {
                return Err(format!("目标目录不存在：{}", p.display()));
            }
            p.to_path_buf()
        }
        _ => std::path::PathBuf::from("."),
    };
    let name = target
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("无效的保存路径：{path}"))?;
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    // 写临时文件失败（空间不足 / 无权限）也要清掉半成品，目录里不留垃圾
    if let Err(e) = std::fs::write(&tmp, text) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入文件失败：{e}"));
    }
    std::fs::rename(&tmp, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("保存文件失败：{e}")
    })
}

/// 按绝对内容行号取行（前端折叠视图补齐当前快照窗口外的行）。
///
/// # 参数
/// - `session_id`：会话 id
/// - `line_nos`：1-based 绝对行号列表；越界行忽略，单次上限 4096 行
///
/// # 返回
/// 合法行号的游程与时间戳；会话不存在或请求超限返回错误字符串。
///
/// # 性能
/// 只在折叠视图视口缺行时低频触发，短锁只读 grid，不影响 16ms 推送热路径。
#[tauri::command]
pub fn term_fetch_lines(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    line_nos: Vec<u32>,
) -> Result<TermLines, String> {
    registry.fetch_lines(&session_id, &line_nos)
}
