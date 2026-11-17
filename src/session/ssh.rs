//! session::ssh —— SSH 会话（russh + 密码登录）
//!
//! 复用与本地会话一致的「统一 SessionHandle」抽象：Tauri command handler 只通过 channel 发请求，
//! 真实字节流在 tokio 后台 task 里处理。SSH 与本地 PTY 的差异仅在「字节源/汇」：
//! - 输出：russh Channel 的 `wait()` 数据 → 移入丢旧队列（DropOldQueue）
//! - 输入：ui_to_backend 的 input_rx → `channel.data(bytes)` 写远端
//! - 尺寸：resize_rx → `channel.window_change`
//! 攒包 / 快照 / 16ms flush 复用与本地一致的 TermState + build_snapshot，前端 TerminalCanvas 无需感知来源。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use russh::client::{self, Config, Handler};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc::Receiver;

use crate::channel::{DropOldQueue, CHANNEL_CAP};
use crate::session::SessionHandle;
use crate::terminal::TermState;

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
    /// 回滚历史行数上限（来自 config.scrollbackLines）
    pub scrollback: usize,
    /// SSH 公钥认证引用（Phase 6 M1）；为 None 时退回密码登录（保留现有 password 方案）
    pub public_key: Option<PublicKeyRef>,
    /// 远端起始目录（文件面板「在新标签打开」传入）：shell 就绪后发一条 cd 进入；
    /// None 用登录默认目录。单引号包裹发送，含单引号的路径直接放弃 cd（防命令注入）。
    pub cwd: Option<String>,
}

/// 公钥认证引用（Phase 6 M1）：私钥可来自加密存储（key_id）或直接内联（key_data）。
/// 作为 Tauri 命令参数反序列化；字段均 `Option` 且 `#[serde(default)]` 宽容解析（前端可只传部分字段）。
#[derive(Clone, serde::Deserialize)]
pub struct PublicKeyRef {
    /// 加密存储 `keys` 命名空间下的密钥 id（优先，私钥不跨境 IPC）
    #[serde(default)]
    pub key_id: Option<String>,
    /// 直接内联私钥内容（OpenSSH/PEM 格式）；与 key_id 二选一
    #[serde(default)]
    pub key_data: Option<String>,
    /// 加密私钥的口令（可选）
    #[serde(default)]
    pub passphrase: Option<String>,
}

/// russh client handler：known_hosts 主机密钥钉固（TOFU，Phase 6 M1）。
///
/// - 首次见到某 `host:port`：接受并记录其公钥（trust on first use）。
/// - 已记录且公钥一致：接受。
/// - 已记录但公钥**变更**：拒绝（防范中间人；比旧版“总是接受”更安全）。
///
/// known_hosts 经 `secrets` 加密存储（namespace `known_hosts` / key `hosts`）。
pub struct SshHandler {
    host: String,
    port: u16,
    app: AppHandle,
    /// `host:port` → OpenSSH 公钥串；连接前预加载，TOFU 时插入并持久化
    known: Arc<std::sync::Mutex<HashMap<String, String>>>,
}

impl Handler for SshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::ssh_key::PublicKey,
    ) -> Result<bool, Self::Error> {
        // 序列化失败按拒绝处理（保守，不裸放行）
        let openssh = match server_public_key.to_openssh() {
            Ok(s) => s,
            Err(_) => return Ok(false),
        };
        let key = format!("{}:{}", self.host, self.port);
        let mut known = self.known.lock().expect("known_hosts lock poisoned");
        match known.get(&key) {
            Some(saved) if *saved == openssh => Ok(true),
            Some(_) => {
                log::warn!("ssh host key CHANGED for {key}; refusing (possible MITM)");
                Ok(false)
            }
            None => {
                known.insert(key.clone(), openssh);
                persist_known_hosts(&self.app, &known);
                log::info!("ssh host key recorded (TOFU) for {key}");
                Ok(true)
            }
        }
    }
}

/// 从加密存储加载 known_hosts（`known_hosts` / `hosts`）。
fn load_known_hosts(app: &AppHandle) -> HashMap<String, String> {
    crate::secrets::open(app)
        .ok()
        .and_then(|s| s.get("known_hosts", "hosts"))
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// 持久化 known_hosts 到加密存储。
fn persist_known_hosts(app: &AppHandle, map: &HashMap<String, String>) {
    if let Ok(store) = crate::secrets::open(app) {
        let _ = store.set(
            "known_hosts",
            "hosts",
            serde_json::to_value(map).unwrap_or(serde_json::Value::Null),
        );
    }
}

/// SSH 认证：优先公钥（public_key 引用），否则密码（保留现有方案）。
async fn authenticate(
    session: &mut client::Handle<SshHandler>,
    params: &SshConnectParams,
    app: &AppHandle,
) -> Result<russh::client::AuthResult, String> {
    if let Some(pk) = &params.public_key {
        let key_data = resolve_private_key(app, pk)?;
        let private = load_private_key(&key_data, pk.passphrase.as_deref())?;
        let key_with_hash = PrivateKeyWithHashAlg::new(Arc::new(private), None);
        session
            .authenticate_publickey(&params.user, key_with_hash)
            .await
            .map_err(|e| format!("ssh 公钥认证失败: {e}"))
    } else {
        session
            .authenticate_password(&params.user, &params.password)
            .await
            .map_err(|e| format!("ssh 认证失败: {e}"))
    }
}

/// 解析私钥来源：key_id 从加密存储 `keys` 命名空间取 `private_key` 字段，否则用内联 key_data。
fn resolve_private_key(app: &AppHandle, pk: &PublicKeyRef) -> Result<String, String> {
    match (&pk.key_id, &pk.key_data) {
        (Some(id), _) => {
            let store = crate::secrets::open(app).map_err(|e| format!("加密存储打开失败: {e}"))?;
            let val = store
                .get("keys", id)
                .ok_or_else(|| format!("未找到密钥 {id}"))?;
            val.get("private_key")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .ok_or_else(|| format!("密钥 {id} 缺失 private_key 字段"))
        }
        (None, Some(d)) => Ok(d.clone()),
        (None, None) => Err("公钥认证缺少私钥来源".into()),
    }
}

/// 解析 / 解密私钥（支持 OpenSSH / PEM；加密私钥透传 passphrase 由 russh 便捷函数处理）。
fn load_private_key(data: &str, passphrase: Option<&str>) -> Result<PrivateKey, String> {
    // 优先 russh 便捷函数：统一处理 OpenSSH / PEM 以及加密私钥（passphrase 透传）
    if let Ok(k) = russh::keys::load_secret_key(data, passphrase) {
        return Ok(k);
    }
    // 回退：直接解析未加密 OpenSSH 格式私钥
    PrivateKey::from_openssh(data).map_err(|e| format!("解析私钥失败: {e}"))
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

    let mut ts = TermState::new_with_history(params.cols, params.rows, params.scrollback);
    ts.set_trace_id(&params.host_id);
    let term_state = Arc::new(std::sync::Mutex::new(ts));

    // 占位 SessionHandle：PTY 字段为 None，关闭走 ssh_close_tx；
    // 连接成功前输入进队缓冲（连接失败随 handle 移除丢弃），不影响主流程。
    let handle = SessionHandle {
        input_tx: input_tx.clone(),
        resize_tx: resize_tx.clone(),
        term: Arc::clone(&term_state),
        child: None,
        ssh_close_tx: Some(close_tx),
    };

    runtime.spawn(ssh_connect_task(
        app, session_id, params, term_state, input_rx, resize_rx, close_rx,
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
    let handler = SshHandler {
        host: params.host.clone(),
        port: params.port,
        app: app.clone(),
        known: Arc::new(std::sync::Mutex::new(load_known_hosts(app))),
    };
    let mut session = client::connect(config, (params.host.as_str(), params.port), handler)
        .await
        .map_err(|e| format!("ssh 连接失败: {e}"))?;

    let auth = authenticate(&mut session, params, app).await?;
    if !auth.success() {
        return Err("ssh 认证失败：凭证错误或认证方式不支持".into());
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

    // 远端起始目录：文件面板「在新标签打开」时带 cwd，shell 就绪后发一条 cd。
    // 用短延时等 shell 完成初始化再写 stdin，否则部分 shell 会丢弃启动瞬间的输入；
    // 单引号包裹路径并拒绝含单引号 / 换行的路径，防注入到远端 shell。冷路径一次性 clone 可接受。
    if let Some(dir) = params.cwd.clone() {
        if !dir.contains('\'') && !dir.contains('\n') && !dir.contains('\r') {
            tokio::time::sleep(Duration::from_millis(120)).await;
            let cmd = format!("cd '{}'\r", dir.trim_end_matches('/'));
            if let Err(e) = channel.data_bytes(cmd.into_bytes()).await {
                log::warn!("ssh 初始 cd 失败（会话仍可用）: {e}");
            }
        } else {
            log::warn!("ssh 初始目录含非法字符，跳过 cd: {dir}");
        }
    }

    // 连接成功：登记会话（host status → connected）
    let mgr = app.state::<crate::session::SessionManager>();
    mgr.register_session(&params.host_id, session_id, &params.display_name);

    // M1b（Phase 6）：暴露底层 russh Handle，供 SFTP / 资源监控在同一连接开额外 channel，
    // 不影响当前交互式 PTY 会话（russh 多 channel 是标准能力）。Arc 共享底层连接。
    let registry = app.state::<crate::session::SessionRegistry>();
    let handle = Arc::new(session);
    registry.attach_ssh_handle(session_id, Arc::clone(&handle));

    ssh_session_task(
        app.clone(),
        session_id.to_string(),
        params.host_id.clone(),
        handle,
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
// 参数较多但拆 builder 反而更糟（CODING_STANDARD §17 明确允许 too_many_arguments）
#[allow(clippy::too_many_arguments)]
async fn ssh_session_task(
    app: AppHandle,
    session_id: String,
    host_id: String,
    _session: Arc<client::Handle<SshHandler>>,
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
                let (snapshot, replies) = {
                    let mut st = term_state.lock().expect("term state poisoned");
                    // 与本地会话一致：先 resize 再解析字节，避免远端按新尺寸重绘的帧
                    // 被按旧尺寸 grid 解析导致光标错位。
                    while let Ok((cols, rows)) = resize_rx.try_recv() {
                        st.resize(cols, rows);
                    }
                    for bytes in pty_out.drain() {
                        st.feed_bytes(&bytes);
                    }
                    // 终端应答（DSR 光标位置报告等）写回远端，否则远端 readline 定位不到光标
                    let replies = st.take_pty_replies();
                    if st.take_dirty() {
                        (Some(st.snapshot(&session_id)), replies)
                    } else {
                        (None, replies)
                    }
                };
                if !replies.is_empty() {
                    let _ = write_half.data(std::io::Cursor::new(replies)).await;
                }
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
    registry.detach_ssh_handle(&session_id);
    mgr.unregister_session(&session_id);
    mgr.set_host_status(&host_id, "disconnected");
    let _ = app.emit("session-ended", session_id.clone());
    log::info!("ssh session ended: {session_id}");
}
