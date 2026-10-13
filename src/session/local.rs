//! session::local —— 本地 PTY 会话：spawn shell + 读/写双 task 装配
//!
//! 每个会话恰好 2 个后台任务（CODING_STANDARD 9.6.5 任务数红线）：
//! - PTY read task（tokio spawn_blocking）：阻塞读 PTY 输出 → DropOldQueue（丢旧）
//! - Term task（tokio spawn）：持有 Term + writer，16ms tick 排空队列 →
//!   parser.advance 攒包 → grid 快照 → `session-output` event 推送；select 分支
//!   即时消费键盘输入（写 writer）与 resize 请求（term.resize）。
//!
//! 零 clone 约束：PTY 字节 Vec 全程 move 传递；快照字符串按 run 粒度分配。

use std::io::{Read, Write};
use std::time::Duration;

use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};
use tauri::{AppHandle, Emitter, Manager};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::Receiver;

use crate::channel::{DropOldQueue, CHANNEL_CAP};
use crate::terminal::{build_snapshot, TermState};

/// tick 间隔：终端输出批量攒包周期（16ms ≈ 一帧）
const FLUSH_INTERVAL_MS: u64 = 16;

/// PTY 输出队列容量（丢旧上限，来自 channel.rs 统一常量）
const PTY_QUEUE_CAP: usize = CHANNEL_CAP;

/// 本地 shell 种类（Windows 检测 powershell/cmd/gitbash/wsl；类 Unix 检测 bash/zsh/fish/sh）
#[derive(Clone, Copy, Debug)]
pub enum ShellKind {
    Powershell,
    Pwsh,
    Cmd,
    GitBash,
    Wsl,
    /// 类 Unix 默认：走 $SHELL（或回退 /bin/bash）
    UnixShell,
}

impl ShellKind {
    /// 由 session id 后缀 / 显式字符串解析（"powershell"→Powershell 等）；未知 → None
    pub fn parse(s: &str) -> Option<ShellKind> {
        Some(match s {
            "powershell" => ShellKind::Powershell,
            "pwsh" => ShellKind::Pwsh,
            "cmd" => ShellKind::Cmd,
            "gitbash" => ShellKind::GitBash,
            "wsl" => ShellKind::Wsl,
            "unix" => ShellKind::UnixShell,
            _ => return None,
        })
    }

    /// 平台默认 shell：Windows → PowerShell，类 Unix → $SHELL
    pub fn default() -> ShellKind {
        if cfg!(windows) {
            ShellKind::Powershell
        } else {
            ShellKind::UnixShell
        }
    }
}

/// 单个 shell 检测结果（Tauri event/command payload）
#[derive(serde::Serialize, Clone)]
pub struct LocalShell {
    pub id: String,
    pub name: String,
    pub available: bool,
}

/// 检测环境中存在的本地 shell（按平台给候选清单，逐个判定可用性）
#[tauri::command]
pub fn detect_local_shells() -> Vec<LocalShell> {
    #[cfg(windows)]
    {
        let candidates = [
            ("powershell", "PowerShell"),
            ("pwsh", "PowerShell 7"),
            ("cmd", "命令提示符 (CMD)"),
            ("gitbash", "Git Bash"),
            ("wsl", "WSL"),
        ];
        candidates
            .iter()
            .map(|(id, name)| LocalShell {
                id: id.to_string(),
                name: name.to_string(),
                available: shell_available(id),
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        let candidates = [
            ("bash", "Bash"),
            ("zsh", "Zsh"),
            ("fish", "Fish"),
            ("sh", "Sh"),
        ];
        candidates
            .iter()
            .map(|(id, name)| LocalShell {
                id: id.to_string(),
                name: name.to_string(),
                available: shell_available(id),
            })
            .collect()
    }
}

/// 环境中是否存在某 shell（按 id 探测可执行文件 / 已知安装路径）
fn shell_available(id: &str) -> bool {
    #[cfg(windows)]
    {
        match id {
            "powershell" => {
                exe_in_path("powershell.exe")
                    || path_exists("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe")
            }
            "pwsh" => {
                exe_in_path("pwsh.exe") || path_exists("C:\\Program Files\\PowerShell\\7\\pwsh.exe")
            }
            "cmd" => path_exists("C:\\Windows\\System32\\cmd.exe"),
            "gitbash" => {
                path_exists("C:\\Program Files\\Git\\bin\\bash.exe")
                    || path_exists("C:\\Program Files (x86)\\Git\\bin\\bash.exe")
                    || exe_in_path("bash.exe")
            }
            "wsl" => exe_in_path("wsl.exe") || path_exists("C:\\Windows\\System32\\wsl.exe"),
            _ => false,
        }
    }
    #[cfg(not(windows))]
    {
        exe_in_path(id)
    }
}

/// PATH 中是否存在可执行（纯文件系统扫描，**不 spawn 进程**）。
///
/// 早期实现用 `cmd /c where`（类 Unix 用 `sh -c command -v`）探测，每次检测都会真的弹出一个
/// 可见 `cmd` 控制台窗口（一闪而逝），且进程启动 + 慢 PATH 扫描累积出 2~3 秒延迟。
/// 改为直接遍历 PATH 目录判定文件存在，杜绝闪窗并让检测瞬时完成。
fn exe_in_path(name: &str) -> bool {
    let path_env = std::env::var("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_env) {
        if dir.join(name).is_file() {
            return true;
        }
        // Windows 下 name 可能未带扩展名，补常见可执行扩展名兜底（调用方多已带 .exe，命中上面分支）
        #[cfg(windows)]
        if std::path::Path::new(name).extension().is_none() {
            for ext in ["exe", "cmd", "bat", "com"] {
                if dir.join(format!("{name}.{ext}")).is_file() {
                    return true;
                }
            }
        }
    }
    false
}

/// 文件/目录是否存在（探测已知安装路径，避免依赖 PATH）
fn path_exists(p: &str) -> bool {
    std::path::Path::new(p).exists()
}

/// 构造 shell 启动命令（按种类选择可执行与启动参数）
fn shell_command(shell: ShellKind) -> CommandBuilder {
    match shell {
        ShellKind::Powershell => {
            let mut cmd = CommandBuilder::new("powershell.exe");
            cmd.arg("-NoLogo");
            cmd
        }
        ShellKind::Pwsh => {
            let mut cmd = CommandBuilder::new("pwsh.exe");
            cmd.arg("-NoLogo");
            cmd
        }
        ShellKind::Cmd => CommandBuilder::new("cmd.exe"),
        ShellKind::GitBash => {
            // Git 安装路径（优先 64 位），以 login shell 启动，避免缺少 HOME/环境变量
            let git = if path_exists("C:\\Program Files\\Git\\bin\\bash.exe") {
                "C:\\Program Files\\Git\\bin\\bash.exe"
            } else if path_exists("C:\\Program Files (x86)\\Git\\bin\\bash.exe") {
                "C:\\Program Files (x86)\\Git\\bin\\bash.exe"
            } else {
                "bash.exe"
            };
            let mut cmd = CommandBuilder::new(git);
            cmd.args(["--login", "-i"]);
            cmd
        }
        ShellKind::Wsl => CommandBuilder::new("wsl.exe"),
        ShellKind::UnixShell => {
            let sh = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
            let mut cmd = CommandBuilder::new(sh);
            cmd.env("TERM", "xterm-256color");
            cmd
        }
    }
}

/// 创建本地 PTY 会话：spawn shell + 启动读/Term 双任务，返回 command 侧句柄
pub fn spawn_local_session(
    runtime: &Runtime,
    app: AppHandle,
    session_id: String,
    shell: ShellKind,
    cols: u16,
    rows: u16,
) -> Result<super::SessionHandle, String> {
    let pty_system = NativePtySystem::default();
    let pair = pty_system
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("openpty failed: {e}"))?;

    let child = pair
        .slave
        .spawn_command(shell_command(shell))
        .map_err(|e| format!("spawn shell failed: {e}"))?;
    // 父进程侧不再需要 slave（shell 已持有），立即释放句柄
    drop(pair.slave);

    // 防御：ConPTY 偶发输出泵冻结（子进程存活但输出停在初始序列，resize 后才恢复）。
    // 创建后立即做一次真实尺寸变化再复原，强制 conhost 刷新输出泵，消除首屏黑屏。
    let shrink = PtySize {
        rows: rows.saturating_sub(1).max(2),
        cols,
        pixel_width: 0,
        pixel_height: 0,
    };
    let _ = pair.master.resize(shrink);
    let _ = pair.master.resize(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    });

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("clone reader failed: {e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("take writer failed: {e}"))?;

    // channel 对：输出（丢旧队列）+ 输入（tokio mpsc，丢新）+ resize 控制通道
    let (input_tx, input_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(PTY_QUEUE_CAP);
    let (resize_tx, resize_rx) = tokio::sync::mpsc::channel::<(u16, u16)>(16);
    let pty_out = std::sync::Arc::new(DropOldQueue::new(PTY_QUEUE_CAP));

    // Term 状态共享句柄：term_task 独占锁做攒包/快照；滚动 command 短锁改 display_offset
    let term_state = std::sync::Arc::new(std::sync::Mutex::new(TermState::new(cols, rows)));

    // PTY 死亡通知（read task → term task，容量 1 一次性信号）：shell 退出/读错误时
    // term_task 立即收尾，避免 16ms tick 空转 + 注册表残留僵尸会话
    // （僵尸会话表现为：输入写入即失败、滚动置脏但无快照重推、面板仍显示已连接）
    let (dead_tx, dead_rx) = tokio::sync::mpsc::channel::<()>(1);

    // PTY read task：阻塞读放 spawn_blocking，不占 async worker 线程
    let out_for_reader = std::sync::Arc::clone(&pty_out);
    runtime.spawn_blocking(move || pty_read_loop(reader, &out_for_reader, dead_tx));

    // Term task：Term + writer 独占，tick 攒包推送
    runtime.spawn(term_task(
        session_id.clone(),
        app,
        std::sync::Arc::clone(&term_state),
        writer,
        pty_out,
        input_rx,
        resize_rx,
        dead_rx,
    ));

    Ok(super::SessionHandle {
        input_tx,
        resize_tx,
        term: term_state,
        master: Some(pair.master),
        child: Some(std::sync::Mutex::new(child)),
        ssh_close_tx: None,
    })
}

/// PTY 读循环：read → move 进丢旧队列；读到 EOF/错误即结束并通知 term task（PTY 已断）
fn pty_read_loop(
    mut reader: Box<dyn Read + Send>,
    out: &DropOldQueue,
    dead_tx: tokio::sync::mpsc::Sender<()>,
) {
    // 栈上固定缓冲（9.6.2/9.6.4：热路径禁 Box、缓冲预分配）
    let mut buf = [0u8; 4096];
    let mut first = true;
    let mut early_count = 0u32; // 诊断：前 3 个数据包打点（正常时 PowerShell 提示符在首包后 0.2s 内到达）
    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                log::info!("pty_read_loop: EOF");
                break;
            }
            Ok(n) => {
                // 诊断日志：首个数据包证明 ConPTY 输出管道已通
                if first {
                    first = false;
                    log::info!("pty_read_loop: first {} bytes received", n);
                } else if early_count < 2 {
                    early_count += 1;
                    log::info!(
                        "pty_read_loop: packet +{} bytes (early {})",
                        n,
                        early_count + 1
                    );
                }
                out.push(Vec::from(&buf[..n]));
            }
            Err(e) => {
                log::warn!("pty_read_loop: read error: {e}");
                break;
            }
        }
    }
    // PTY 已断（shell 退出或读错误）：通知 term task 收尾（容量 1，满则丢弃无妨）
    let _ = dead_tx.try_send(());
}

/// Term 主循环：16ms tick 攒包推快照 + select 即时处理输入/resize/PTY 死亡。
/// state 由滚动 command 共享（Arc<Mutex>）：锁段内纯同步操作，不跨 await。
async fn term_task(
    session_id: String,
    app: AppHandle,
    state: std::sync::Arc<std::sync::Mutex<TermState>>,
    mut writer: Box<dyn Write + Send>,
    pty_out: std::sync::Arc<DropOldQueue>,
    mut input_rx: Receiver<Vec<u8>>,
    mut resize_rx: Receiver<(u16, u16)>,
    mut dead_rx: Receiver<()>,
) {
    let mut ticker = tokio::time::interval(Duration::from_millis(FLUSH_INTERVAL_MS));
    let mut first_emit = true; // 诊断：证明快照推送链路已通
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                // 锁段：排空 PTY 字节 + resize + 快照生成（dirty 由 TermState 内部标记）
                let snapshot = {
                    let mut st = state.lock().expect("term state poisoned");
                    // 排空 PTY 字节（move 语义零 clone）；只要有新输出 feed_bytes 内部就置脏，
                    // 否则快照永不重推、前端停在首帧，终端表现为「卡死不响应」
                    for bytes in pty_out.drain() {
                        st.feed_bytes(&bytes);
                    }
                    // resize 请求在 tick 内排空（Term grid 重排后需重推快照）
                    while let Ok((cols, rows)) = resize_rx.try_recv() {
                        st.resize(cols, rows);
                    }
                    if st.take_dirty() {
                        Some(build_snapshot(st.term(), &session_id))
                    } else {
                        None
                    }
                };
                if let Some(snapshot) = snapshot {
                    // 诊断日志：仅首帧打点，避免 60fps 刷屏
                    if first_emit {
                        first_emit = false;
                        log::info!("term_task: first snapshot emitted for {session_id}");
                    }
                    // 无订阅者/窗口关闭时 emit 失败，静默即可
                    // 事件名不能含 `.`（Tauri v2 仅允许字母数字与 - / : _）
                    let _ = app.emit("session-output", snapshot);
                }
            }
            Some(bytes) = input_rx.recv() => {
                // 键盘输入即时写入（不等 tick，保证回显延迟最低）；写失败 = PTY 已死
                if writer.write_all(&bytes).and_then(|_| writer.flush()).is_err() {
                    break;
                }
            }
            Some((cols, rows)) = resize_rx.recv() => {
                // 立即路径的 resize：置脏即可，快照由下一 tick 统一推送
                state.lock().expect("term state poisoned").resize(cols, rows);
            }
            // PTY 死亡（shell 退出 / 读错误）：会话已终结，跳出主循环收尾
            _ = dead_rx.recv() => break,
        }
    }

    // 收尾：PTY 已断或写失败 → 会话终结。移出注册表 + 注销会话，并通知前端关闭对应 tab。
    // 若不做清理：注册表残留僵尸会话（滚动置脏但无 tick 推快照、输入写入即失败），
    // session-list 仍显示该主机「已连接」，前端 tab 成为无法输入/无法滚动的死视图。
    // unregister 幂等（用户已手动关过 tab 时为 no-op），session-ended 前端亦按 id 幂等关闭。
    let registry = app.state::<crate::session::SessionRegistry>();
    let mgr = app.state::<crate::session::SessionManager>();
    registry.kill_then_remove(&session_id);
    mgr.unregister_session(&session_id);
    let _ = app.emit("session-ended", session_id.clone());
    log::info!("local session ended: {session_id}");
}
