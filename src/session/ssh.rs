//! session::ssh —— SSH 会话（russh + 密码登录）
//!
//! 复用与本地会话一致的「统一 SessionHandle」抽象：Tauri command handler 只通过 channel 发请求，
//! 真实字节流在 tokio 后台 task 里处理。SSH 与本地 PTY 的差异仅在「字节源/汇」：
//! - 输出：russh Channel 的 `wait()` 数据 → 移入丢旧队列（DropOldQueue）
//! - 输入：ui_to_backend 的 input_rx → `channel.data(bytes)` 写远端
//! - 尺寸：resize_rx → `channel.window_change`
//! 攒包 / 快照 / 16ms flush 复用与本地一致的 TermState + build_snapshot，前端 TerminalCanvas 无需感知来源。

use std::sync::Arc;
use std::time::Duration;

use russh::client::{self, Config, Handler};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc::Receiver;

use crate::channel::{DropOldQueue, CHANNEL_CAP};
use crate::session::SessionHandle;
use crate::terminal::{build_snapshot, TermState};

/// tick 间隔：终端输出批量攒包周期（16ms ≈ 一帧），与本地会话一致
const FLUSH_INTERVAL_MS: u64 = 16;

/// SSH 连接参数（spawn 时按值 move，零 clone）
pub struct SshConnectParams {
    /// 归属主机 id（前端主机条目，用于状态联动）
    pub host_id: String,
    /// 会话展示名（如 `user@host`），透传给 SessionManager 登记
    pub display_name: String,
    /// 主机地址（IP 或域名）
    pub host: String,
    /// SSH 端口（默认 22）
    pub port: u16,
    /// 登录用户名
    pub user: String,
    /// 登录密码（仅本次连接使用，不落盘；日志禁止打印）
    pub password: String,
    /// 初始列数（PTY 尺寸）
    pub cols: u16,
    /// 初始行数（PTY 尺寸）
    pub rows: u16,
}

/// russh client handler：接受所有主机密钥。
///
/// 开发态不做 known_hosts 校验（容忍自签/未知主机）；Phase 6 接入密钥管理后补主机密钥钉固。
struct SshHandler;

impl Handler for SshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &russh::keys::ssh_key::PublicKey,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

/// 建立 SSH 连接并装配后台 task，返回 command 侧 SessionHandle。
///
/// 连接本身为异步，由调用方（Tauri command）在注入的 tokio runtime 上 spawn 执行，
/// 本函数只做 channel / TermState 准备与 task 装配，立即返回，不阻塞 command handler。
pub fn spawn_ssh_session(
    runtime: &tokio::runtime::Runtime,
    app: AppHandle,
    session_id: String,
    params: SshConnectParams,
) -> SessionHandle {
    // channel 对：输入（tokio mpsc，丢新）+ resize 控制 + 关闭信号（容量小，关闭为一次性）
    let (input_tx, input_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(CHANNEL_CAP);
    let (resize_tx, resize_rx) = tokio::sync::mpsc::channel::<(u16, u16)>(16);
    let (close_tx, close_rx) = tokio::sync::mpsc::channel::<()>(1);

    let term_state = Arc::new(std::sync::Mutex::new(TermState::new(params.cols, params.rows)));

    // 占位 SessionHandle：PTY 字段为 None，关闭走 ssh_close_tx；
    // 连接成功前输入进队缓冲（连接失败随 handle 移除丢弃），不影响主流程。
    let handle = SessionHandle {
        input_tx: input_tx.clone(),
        resize_tx: resize_tx.clone(),
        term: Arc::clone(&term_state),
        master: None,
        child: None,
        ssh_close_tx: Some(close_tx),
    };

    runtime.spawn(ssh_connect_task(
        app,
        session_id,
        params,
        term_state,
        input_rx,
        resize_rx,
        close_rx,
    ));

    handle
}

/// 异步连接 + 装配 SSH 会话后台 task（读/写/攒包三合一）。连接失败仅记日志，
/// 主机状态由调用方在 ensure_ssh_host 置 connecting，失败路径在此转 disconnected。
async fn ssh_connect_task(
    app: AppHandle,
    session_id: String,
    params: SshConnectParams,
    term_state: Arc<std::sync::Mutex<TermState>>,
    input_rx: Receiver<Vec<u8>>,
    resize_rx: Receiver<(u16, u16)>,
    close_rx: Receiver<()>,
) {
    if let Err(e) = connect_and_run(
        &app,
        &session_id,
        &params,
        term_state,
        input_rx,
        resize_rx,
        close_rx,
    )
    .await
    {
        log::error!("ssh connect failed for {session_id}: {e}");
        // 连接失败：主机状态转 disconnected，移除占位会话条目（释放注册表），
        // 并通知前端关闭对应 tab——占位 handle 无人消费输入、无 task 推快照，
        // 前端保留 tab 即得到无法输入/无法滚动的僵尸视图（连接失败原因见 Rust 日志）
        let mgr = app.state::<crate::session::SessionManager>();
        let registry = app.state::<crate::session::SessionRegistry>();
        registry.kill_then_remove(&session_id);
        mgr.set_host_status(&params.host_id, "disconnected");
        mgr.unregister_session(&session_id);
        let _ = app.emit("session-ended", session_id);
    }
}

/// 完成 TCP 连接 → 密码认证 → 开 shell 通道 → 启动读/写/攒包 task。
async fn connect_and_run(
    app: &AppHandle,
    session_id: &str,
    params: &SshConnectParams,
    term_state: Arc<std::sync::Mutex<TermState>>,
    input_rx: Receiver<Vec<u8>>,
    resize_rx: Receiver<(u16, u16)>,
    close_rx: Receiver<()>,
) -> Result<(), String> {
    let config = Arc::new(Config::default());
    let mut session = client::connect(config, (params.host.as_str(), params.port), SshHandler)
        .await
        .map_err(|e| format!("ssh 连接失败: {e}"))?;

    let auth = session
        .authenticate_password(&params.user, &params.password)
        .await
        .map_err(|e| format!("ssh 认证失败: {e}"))?;
    if !auth.success() {
        return Err("ssh 认证失败：密码错误或认证方式不支持".into());
    }

    let channel = session
        .channel_open_session()
        .await
        .map_err(|e| format!("ssh 打开通道失败: {e}"))?;
    channel
        .request_pty(
            true,
            "xterm-256color",
            params.cols as u32,
            params.rows as u32,
            0,
            0,
            &[],
        )
        .await
        .map_err(|e| format!("ssh 申请 PTY 失败: {e}"))?;
    channel
        .request_shell(true)
        .await
        .map_err(|e| format!("ssh 启动 shell 失败: {e}"))?;

    // 连接成功：登记会话（host status → connected），随后启动读/写/攒包 task
    let mgr = app.state::<crate::session::SessionManager>();
    mgr.register_session(&params.host_id, session_id, &params.display_name);

    ssh_session_task(
        app.clone(),
        session_id.to_string(),
        params.host_id.clone(),
        session,
        channel,
        term_state,
        input_rx,
        resize_rx,
        close_rx,
    )
    .await;
    Ok(())
}

/// SSH 会话主循环：单 task 合并「读远端输出」「写本地输入」「攒包推送」「关闭」。
///
/// 读与写共用同一 russh Channel（split 为 read/write 半端：读用 `wait`、写用 `data`/`window_change`，互不冲突）。
/// select! 五路：关闭信号 / 键盘输入 / resize / 16ms tick / 远端数据；任意一路结束即退出。
async fn ssh_session_task(
    app: AppHandle,
    session_id: String,
    host_id: String,
    _session: client::Handle<SshHandler>,
    channel: russh::Channel<russh::client::Msg>,
    term_state: Arc<std::sync::Mutex<TermState>>,
    mut input_rx: Receiver<Vec<u8>>,
    mut resize_rx: Receiver<(u16, u16)>,
    mut close_rx: Receiver<()>,
) {
    // split 为读/写半端：读端 wait() 需 &mut，写端 data/window_change 只需 &self
    let (mut read_half, write_half) = channel.split();

    let pty_out = DropOldQueue::new(CHANNEL_CAP);
    let mut ticker = tokio::time::interval(Duration::from_millis(FLUSH_INTERVAL_MS));

    loop {
        tokio::select! {
            // 关闭信号（用户关 tab / kill_then_remove）：立即退出
            _ = close_rx.recv() => break,
            // 键盘输入：即时写远端（不等 tick，回显延迟最低）；写失败 = 通道已断
            Some(bytes) = input_rx.recv() => {
                if write_half
                    .data(std::io::Cursor::new(bytes))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            // resize：同一分支内同时更新两侧——通知远端 PTY + 重排本地 Term。
            // 缺任一侧都会破坏显示一致性：只通知远端则本地 grid 尺寸不变、dirty 不置位，
            // 下一 tick 不推快照，前端停留在旧网格（已有内容不重排、新输出按旧宽度排版）；
            // 只重排本地则远端仍按旧尺寸排版（与本地会话 term_task 的 resize 分支行为对齐）
            Some((cols, rows)) = resize_rx.recv() => {
                let _ = write_half.window_change(cols as u32, rows as u32, 0, 0).await;
                // resize 内部置 dirty → 下一 tick 推送新快照（快照由 tick 统一 emit，此处不直接发）
                term_state.lock().expect("term state poisoned").resize(cols, rows);
            }
            // 16ms tick：排空远端输出 → Term → 攒包推快照
            _ = ticker.tick() => {
                let snapshot = {
                    let mut st = term_state.lock().expect("term state poisoned");
                    for bytes in pty_out.drain() {
                        st.feed_bytes(&bytes);
                    }
                    // 兜底：排空 select 两次轮询之间到达的 resize（TermState::resize 幂等，重复应用无副作用）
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
                    let _ = app.emit("session-output", snapshot);
                }
            }
            // 远端数据：Data 入丢旧队列；Close/Eof/None → 退出
            msg = read_half.wait() => {
                match msg {
                    Some(russh::ChannelMsg::Data { data }) => {
                        // CryptoVec 转自有 Vec<u8> 存入丢旧队列（按包分配，非逐字符）
                        pty_out.push(data[..].to_vec());
                    }
                    Some(russh::ChannelMsg::Close | russh::ChannelMsg::Eof) | None => break,
                    _ => {}
                }
            }
        }
    }

    // 退出：远端断开或用户关闭 → 移出注册表 + 注销会话 + 主机状态转 disconnected，
    // 并通知前端关闭对应 tab。不同步移出注册表会残留僵尸 handle（Term 常驻内存）；
    // 前端保留 tab 也只会得到无法输入/滚动的死视图，故按 id 幂等关闭。
    let registry = app.state::<crate::session::SessionRegistry>();
    let mgr = app.state::<crate::session::SessionManager>();
    registry.kill_then_remove(&session_id);
    mgr.unregister_session(&session_id);
    mgr.set_host_status(&host_id, "disconnected");
    let _ = app.emit("session-ended", session_id.clone());
    log::info!("ssh session ended: {session_id}");
}
