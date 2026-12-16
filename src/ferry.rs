//! ferry —— 数据摆渡：把源主机的文件/目录经当前机器流式转发到 1~N 台目标主机。
//!
//! 核心约束：中转机**不落磁盘**、**不把整文件读入内存**。每份文件只用一个 256KB 有界缓冲，
//! 从源 SFTP 读出一块就立刻写进目标 SFTP，内存占用与文件大小无关。
//! 端点复用已打开的 SSH 会话底层 Handle；未连接主机由 `ferry_prepare` 按需建立无 PTY 连接，
//! 连接句柄登记在 `SessionRegistry` 中，传输结束后由前端调用 `ferry_release` 回收。

use russh_sftp::client::Config as SftpConfig;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::OpenFlags;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::SeekFrom;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::watch;

use crate::session::ssh::{self, SshConnectParams};
use crate::session::SessionRegistry;
use crate::sftp::open_sftp_with_config;

/// 单次 read 的块大小。256KB 与 SFTP 包上限、写包尺寸对齐：一次读对应一次写包，
/// 每块只有一次往返等待，链路 RTT 越高收益越明显；内存仍与文件大小无关。
const COPY_CHUNK: usize = 256 * 1024;
/// 进度事件节流阈值：每传 1MB 或每 100ms 最多推一次，避免高频 IPC 冲垮 WebView。
const PROGRESS_BYTES: u64 = 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// 无 PTY 连接的最大等待时间，防止异常主机让 `ferry_prepare` 永久挂住。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// 单次摆渡允许的目标数上限（IPC 护栏）。
const MAX_TARGETS: usize = 32;
/// 路径长度上限（IPC 护栏）。
const MAX_PATH_LEN: usize = 4096;
/// 摆渡 SFTP 单请求超时（秒）。russh-sftp 默认 10 秒，且计时从「请求入队」开始：
/// 大文件长跑时链路一旦降速，队尾请求还没轮到就被判超时，整个文件随之中断。
/// 放宽到 60 秒，让慢链路有足够时间排空队列，同时仍能在连接真死时给出错误。
const SFTP_REQUEST_TIMEOUT_SECS: u64 = 60;
/// 摆渡通道的 SFTP 流水线配置（russh-sftp 默认值只适合低延迟交互）。
///
/// 默认 `max_write_packet_len = 32KB` + 16 并发写，意味着上传方向最多只有
/// 512KB 在途：30ms RTT 的链路上理论天花板约 17MB/s，RTT 更大时更差。
/// 这里把写包放大到 256KB、读写并发提到 32（约 8MB/方向在途），
/// 让吞吐由链路带宽而不是往返次数决定；服务端 `limits@openssh.com` 扩展
/// 若声明了更小的读写长度，russh-sftp 会自动钳制到服务端上限。
fn ferry_sftp_config() -> SftpConfig {
    SftpConfig {
        max_packet_len: 256 * 1024,
        max_concurrent_reads: 32,
        max_concurrent_writes: 32,
        max_write_packet_len: 256 * 1024,
        request_timeout_secs: SFTP_REQUEST_TIMEOUT_SECS,
    }
}

/// 冲突决策（前端 `ferry_resolve` 的字符串参数经此枚举收窄，禁止信任任意字符串）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FerryDecisionKind {
    Overwrite,
    Skip,
    OverwriteAll,
    SkipAll,
    /// 从目标文件已有末尾继续写（仅当 `0 < 目标大小 < 源大小`）
    Resume,
    /// 后续所有可续传文件都自动续传，大小已一致的视为完成跳过
    ResumeAll,
    Cancel,
}

impl FerryDecisionKind {
    /// 把前端传来的决策字符串解析为枚举；未知值一律拒绝。
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "overwrite" => Ok(Self::Overwrite),
            "skip" => Ok(Self::Skip),
            "overwrite_all" => Ok(Self::OverwriteAll),
            "skip_all" => Ok(Self::SkipAll),
            "resume" => Ok(Self::Resume),
            "resume_all" => Ok(Self::ResumeAll),
            "cancel" => Ok(Self::Cancel),
            other => Err(format!("unknown ferry decision: {other}")),
        }
    }
}

/// 一次冲突等待的结果：`conflict_id` 用于丢弃过期决策（用户连点多个弹窗时）。
#[derive(Clone, Copy)]
struct FerryDecision {
    conflict_id: u32,
    kind: FerryDecisionKind,
}

/// 冲突 id 全局单调计数器：只需在单次应用生命周期内唯一，Relaxed 足够（不做同步语义）。
static NEXT_CONFLICT_ID: AtomicU32 = AtomicU32::new(1);

/// 单个摆渡任务的 channel 端点（sync command 只持有 Sender，后台 task 持有 Receiver）。
struct FerryTask {
    cancel_tx: watch::Sender<bool>,
    decision_tx: watch::Sender<FerryDecision>,
}

/// 摆渡任务注册表（仿 `sftp::EditWatchRegistry`）：
/// command handler 经此下发取消/决策，后台任务结束时自行摘除。
#[derive(Default, Clone)]
pub struct FerryRegistry {
    tasks: Arc<StdMutex<HashMap<String, FerryTask>>>,
}

impl FerryRegistry {
    /// 创建空注册表（在 main.rs 里 `.manage()` 注入）。
    pub fn new() -> Self {
        Self::default()
    }
}

// ===== IPC 数据结构（字段名 camelCase 与前端严格对应） =====

/// 摆渡端点的公钥引用：字段按前端 camelCase 收发，再转换成会话模块共享的 `PublicKeyRef`。
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FerryPublicKeyRef {
    #[serde(default)]
    key_id: Option<String>,
    #[serde(default)]
    key_data: Option<String>,
    #[serde(default)]
    passphrase: Option<String>,
}

impl From<FerryPublicKeyRef> for ssh::PublicKeyRef {
    fn from(value: FerryPublicKeyRef) -> Self {
        Self {
            key_id: value.key_id,
            key_data: value.key_data,
            passphrase: value.passphrase,
        }
    }
}

/// 摆渡端点：可能是已打开的会话（session_id 存在），也可能是待按需连接的主机。
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryEndpoint {
    /// 已连接会话 id；有值且 handle 存在时直接复用，不再建连。
    #[serde(default)]
    pub session_id: Option<String>,
    /// 主机 id（用于生成 ferry 专属 session id）。
    pub host_id: String,
    /// 展示名（仅日志与事件用）。
    #[serde(default)]
    pub display_name: String,
    /// 主机地址。
    #[serde(default)]
    pub host: String,
    /// SSH 端口。
    #[serde(default)]
    pub port: u16,
    /// 登录用户名。
    #[serde(default)]
    pub user: String,
    /// 登录密码（仅内存使用，绝不写日志）。
    #[serde(default)]
    pub password: String,
    /// 凭据对 id：非空时从加密 KV 取回密码覆盖上方字段。
    #[serde(default)]
    pub credential_id: Option<String>,
    /// 公钥认证引用（keyId / keyData 二选一）。用 ferry 专用结构避免改动共享类型。
    #[serde(default)]
    pub public_key: Option<FerryPublicKeyRef>,
    /// 是否启用 X11（摆渡用不到 X11，按主机配置传入即可）。
    #[serde(default)]
    pub x11_forwarding: Option<bool>,
    #[serde(default)]
    pub x11_display: Option<String>,
    #[serde(default)]
    pub x11_cookie: Option<String>,
}

/// 单个目标：key 用于前端对齐进度条目，session_id 由 ferry_prepare 返回。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryTarget {
    pub key: String,
    #[serde(default)]
    pub label: String,
    pub session_id: String,
    pub path: String,
}

/// ferry_start 入参：一个源 + 多个目标。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryStartParams {
    pub ferry_id: String,
    pub source_session_id: String,
    pub source_path: String,
    pub targets: Vec<FerryTarget>,
}

/// 进度事件。total=0 表示目录递归（总量未知），前端显示不确定进度。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryProgress {
    pub ferry_id: String,
    pub target_key: String,
    pub path: String,
    pub bytes: u64,
    pub total: u64,
    /// 阶段：`file`（正在传）、`skip`（符号链接跳过/冲突跳过）、`done`。
    pub phase: String,
}

/// 冲突事件：目标上已有同名文件，等待用户决策。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryConflict {
    pub ferry_id: String,
    pub conflict_id: u32,
    pub target_key: String,
    pub path: String,
    /// 源文件大小（0 表示服务端未给出，此时不提供续传）
    pub src_size: u64,
    /// 目标上已有文件大小，用于展示与「续传」可用性判断
    pub dst_size: u64,
}

/// 单个目标的传输结果。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryTargetResult {
    pub target_key: String,
    pub ok: bool,
    pub message: String,
    pub files: u64,
    pub bytes: u64,
}

/// 完成事件：无论如何都推一次，前端据此收起进度 UI。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryDone {
    pub ferry_id: String,
    pub cancelled: bool,
    pub results: Vec<FerryTargetResult>,
}

/// 任务级错误（如源 handle 失效、源 SFTP 打不开）。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryError {
    pub ferry_id: String,
    pub message: String,
}

// ===== 命令 =====

/// 为摆渡准备端点：已有会话直接复用 handle，否则建立无 PTY 的 SSH 连接。
///
/// 这是 async command（与 `sftp.rs` 的 SFTP 命令同例）：必须等待 TCP + 认证完成才能返回
/// session id 给前端浏览/传输，handler 本身不阻塞 worker（await 期间让出线程）。
/// 连接只登记 `ssh_handles`，不进 SessionManager 快照、不开 PTY、不产生终端 tab。
///
/// # 参数
/// - `endpoint`：已连接会话 id 或主机连接参数（见 `FerryEndpoint`）。
///
/// # 返回
/// 可用于 `sftp_list` / `ferry_start` 的 session id。
#[tauri::command]
pub async fn ferry_prepare(
    app: AppHandle,
    registry: State<'_, SessionRegistry>,
    endpoint: FerryEndpoint,
) -> Result<String, String> {
    // IPC 护栏：会话 id / 主机 id / 地址 / 用户名 / 密码长度上限
    if endpoint.host_id.is_empty() || endpoint.host_id.len() > 64 {
        return Err("invalid host_id".into());
    }
    if let Some(sid) = &endpoint.session_id {
        if sid.is_empty() || sid.len() > 64 {
            return Err("invalid session_id".into());
        }
        if registry.get_ssh_handle(sid).is_some() {
            return Ok(sid.clone());
        }
    }
    if endpoint.host.is_empty() || endpoint.host.len() > 256 {
        return Err("invalid host".into());
    }
    if endpoint.user.is_empty() || endpoint.user.len() > 128 {
        return Err("invalid user".into());
    }
    if endpoint.password.len() > 256 {
        return Err("password too long".into());
    }
    if endpoint.port == 0 {
        return Err("invalid port".into());
    }

    // 凭据对取密码：`credential_id` 非空时覆盖入参密码（明文仅在本函数内存存在）
    let password = crate::session::resolve_credential_password(
        &app,
        endpoint.password,
        endpoint.credential_id.as_deref(),
    )?;

    let x11 = if endpoint.x11_forwarding.unwrap_or(false) {
        ssh::build_x11_config(
            endpoint.x11_display.as_deref().unwrap_or(""),
            endpoint.x11_cookie.as_deref().unwrap_or(""),
        )
    } else {
        None
    };
    // cols/rows 与 cwd 对无 PTY 连接无意义，给中性值即可；scrollback 也为 0。
    let params = SshConnectParams {
        host_id: endpoint.host_id.clone(),
        display_name: endpoint.display_name,
        host: endpoint.host,
        port: endpoint.port,
        user: endpoint.user,
        password,
        cols: 80,
        rows: 24,
        scrollback: 0,
        public_key: endpoint.public_key.map(Into::into),
        cwd: None,
        x11,
    };
    let handle =
        match tokio::time::timeout(CONNECT_TIMEOUT, ssh::ferry_connect(&app, &params)).await {
            Ok(Ok(handle)) => handle,
            Ok(Err(err)) => return Err(err),
            Err(_) => return Err("SSH 连接超时".into()),
        };
    // ferry 专属前缀：ferry_release 只回收这一前缀的 handle，绝不误关用户打开的会话。
    let session_id = format!("fe_{}_{}", endpoint.host_id, now_millis());
    registry.attach_ssh_handle(&session_id, Arc::clone(&handle));
    Ok(session_id)
}

/// 启动摆渡任务：校验 handle → 登记取消/决策 channel → spawn 后台任务 → 立即返回。
///
/// 这是低频 sync command，不 await；真正的流式传输在 tokio 后台任务里完成。
#[tauri::command]
pub fn ferry_start(
    app: AppHandle,
    jobs: State<'_, FerryRegistry>,
    registry: State<'_, SessionRegistry>,
    params: FerryStartParams,
) -> Result<String, String> {
    if params.ferry_id.is_empty() || params.ferry_id.len() > 64 {
        return Err("invalid ferry_id".into());
    }
    if params.source_path.is_empty() || params.source_path.len() > MAX_PATH_LEN {
        return Err("invalid source_path".into());
    }
    if params.targets.is_empty() || params.targets.len() > MAX_TARGETS {
        return Err("invalid targets".into());
    }
    if registry.get_ssh_handle(&params.source_session_id).is_none() {
        return Err("源端点未连接".into());
    }
    for target in &params.targets {
        if target.session_id.is_empty() || target.session_id.len() > 64 {
            return Err("invalid target session_id".into());
        }
        if target.path.is_empty() || target.path.len() > MAX_PATH_LEN {
            return Err("invalid target path".into());
        }
        if registry.get_ssh_handle(&target.session_id).is_none() {
            return Err(format!("目标 {} 未连接", target.label));
        }
    }
    if jobs
        .tasks
        .lock()
        .map_err(|_| "ferry registry poisoned".to_string())?
        .contains_key(&params.ferry_id)
    {
        return Err("摆渡任务已存在".into());
    }

    let (cancel_tx, cancel_rx) = watch::channel(false);
    let (decision_tx, decision_rx) = watch::channel(FerryDecision {
        conflict_id: 0,
        kind: FerryDecisionKind::Cancel,
    });
    jobs.tasks
        .lock()
        .map_err(|_| "ferry registry poisoned".to_string())?
        .insert(
            params.ferry_id.clone(),
            FerryTask {
                cancel_tx,
                decision_tx,
            },
        );

    let app_for_task = app.clone();
    let ferry_id = params.ferry_id.clone();
    // 只克隆注册表内部的 Arc（引用计数 +1，O(1)），不把借用的 State 带进 'static task。
    // SessionRegistry 本身非 Clone，task 内改用 AppHandle::state 取全局句柄。
    let jobs_for_task = FerryRegistry {
        tasks: Arc::clone(&jobs.tasks),
    };
    let handle = tauri::async_runtime::spawn(async move {
        run_transfer(app_for_task, jobs_for_task, params, cancel_rx, decision_rx).await;
    });
    // 兜底：任务 panic 时 tokio 只把错误放进 JoinHandle，前端收不到任何事件——
    // 表现就是进度区永久停在最后一次事件、「取消」一直可点且没有任何报错。
    // 这里由监督任务等待句柄，异常结束时补发 ferry-error 并摘除任务登记。
    let panic_app = app.clone();
    let panic_ferry_id = ferry_id.clone();
    let panic_jobs = FerryRegistry {
        tasks: Arc::clone(&jobs.tasks),
    };
    tauri::async_runtime::spawn(async move {
        if handle.await.is_err() {
            emit_error(&panic_app, &panic_ferry_id, "摆渡任务异常终止（内部错误）");
            drop_task(&panic_jobs, &panic_ferry_id);
        }
    });
    Ok(ferry_id)
}

/// 处理用户在冲突弹窗里的决策。决策按 conflict_id 匹配，过期决策被忽略。
#[tauri::command]
pub fn ferry_resolve(
    jobs: State<'_, FerryRegistry>,
    ferry_id: String,
    conflict_id: u32,
    decision: String,
) -> Result<(), String> {
    let kind = FerryDecisionKind::parse(&decision)?;
    let tasks = jobs
        .tasks
        .lock()
        .map_err(|_| "ferry registry poisoned".to_string())?;
    let task = tasks
        .get(&ferry_id)
        .ok_or_else(|| "摆渡任务已结束".to_string())?;
    // send_replace：即便任务还没开始 await changed()，最新决策也不会丢。
    task.decision_tx
        .send_replace(FerryDecision { conflict_id, kind });
    Ok(())
}

/// 取消摆渡：在下一个 256KB 块边界停下，已写入的文件不会回滚（目标端保持最后一次完整写入）。
#[tauri::command]
pub fn ferry_cancel(jobs: State<'_, FerryRegistry>, ferry_id: String) -> Result<(), String> {
    let tasks = jobs
        .tasks
        .lock()
        .map_err(|_| "ferry registry poisoned".to_string())?;
    let task = tasks
        .get(&ferry_id)
        .ok_or_else(|| "摆渡任务已结束".to_string())?;
    task.cancel_tx.send_replace(true);
    Ok(())
}

/// 回收 ferry 自建连接。只接受 `fe_` 前缀，避免误关用户打开的 SSH 会话。
///
/// 这里不调用 `Handle::disconnect`：drop 掉最后一个 Arc 后 russh 的 msg sender 关闭，
/// 其 session.run 自然退出并释放 TCP；sync command 内无法 await。
#[tauri::command]
pub fn ferry_release(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<(), String> {
    if !session_id.starts_with("fe_") || session_id.len() > 64 {
        return Err("invalid ferry session_id".into());
    }
    registry.detach_ssh_handle(&session_id);
    Ok(())
}

// ===== 后台传输 =====

/// 任务主流程：源端开一个 SFTP channel，逐个目标独立传输（一个失败不影响其它目标）。
#[allow(clippy::too_many_arguments)]
async fn run_transfer(
    app: AppHandle,
    jobs: FerryRegistry,
    params: FerryStartParams,
    mut cancel_rx: watch::Receiver<bool>,
    mut decision_rx: watch::Receiver<FerryDecision>,
) {
    let ferry_id = &params.ferry_id;
    let registry = app.state::<SessionRegistry>();
    let Some(source_handle) = registry.get_ssh_handle(&params.source_session_id) else {
        emit_error(&app, ferry_id, "源端点连接已断开");
        drop_task(&jobs, ferry_id);
        return;
    };
    let Ok(source_sftp) = open_sftp_with_config(&source_handle, ferry_sftp_config()).await else {
        emit_error(&app, ferry_id, "打开源端 SFTP 失败");
        drop_task(&jobs, ferry_id);
        return;
    };
    // 大文件长跑专用超时（默认 10 秒会误杀慢链路），在开完 channel 后立即生效
    source_sftp.set_timeout(SFTP_REQUEST_TIMEOUT_SECS);

    let mut results = Vec::with_capacity(params.targets.len());
    let mut cancelled = false;
    for target in &params.targets {
        if *cancel_rx.borrow() {
            cancelled = true;
            break;
        }
        let result = transfer_to_target(
            &app,
            &registry,
            &source_sftp,
            &params.source_path,
            target,
            ferry_id,
            &mut cancel_rx,
            &mut decision_rx,
        )
        .await;
        if result.message == "已取消" {
            cancelled = true;
        }
        results.push(result);
    }
    let _ = source_sftp.close().await;

    let _ = app.emit(
        "ferry-done",
        FerryDone {
            ferry_id: ferry_id.clone(),
            cancelled,
            results,
        },
    );
    drop_task(&jobs, ferry_id);
}

/// 从注册表摘除任务（任务结束的统一收尾，幂等由 HashMap::remove 保证）。
fn drop_task(jobs: &FerryRegistry, ferry_id: &str) {
    if let Ok(mut tasks) = jobs.tasks.lock() {
        tasks.remove(ferry_id);
    }
}

/// 推送任务级错误事件（窗口已关时 emit 失败属正常，静默忽略）。
fn emit_error(app: &AppHandle, ferry_id: &str, message: &str) {
    let _ = app.emit(
        "ferry-error",
        FerryError {
            ferry_id: ferry_id.to_string(),
            message: message.to_string(),
        },
    );
}

/// 单个目标传输：开目标 SFTP → 递归/单文件拷贝 → 汇总结果 → 关闭 channel。
#[allow(clippy::too_many_arguments)]
async fn transfer_to_target(
    app: &AppHandle,
    registry: &SessionRegistry,
    source_sftp: &SftpSession,
    source_path: &str,
    target: &FerryTarget,
    ferry_id: &str,
    cancel_rx: &mut watch::Receiver<bool>,
    decision_rx: &mut watch::Receiver<FerryDecision>,
) -> FerryTargetResult {
    let transfer = async {
        let Some(handle) = registry.get_ssh_handle(&target.session_id) else {
            return Err("目标连接已断开".to_string());
        };
        let dst_sftp = open_sftp_with_config(&handle, ferry_sftp_config()).await?;
        // 与源端同一口径：慢链路/大文件不应因默认 10 秒请求超时被误杀
        dst_sftp.set_timeout(SFTP_REQUEST_TIMEOUT_SECS);
        let outcome = transfer_tree(
            app,
            source_sftp,
            &dst_sftp,
            source_path,
            &target.path,
            ferry_id,
            &target.key,
            cancel_rx,
            decision_rx,
        )
        .await;
        let _ = dst_sftp.close().await;
        outcome
    }
    .await;

    match transfer {
        Ok((files, bytes)) => FerryTargetResult {
            target_key: target.key.clone(),
            ok: true,
            message: "完成".into(),
            files,
            bytes,
        },
        Err(message) => FerryTargetResult {
            target_key: target.key.clone(),
            ok: false,
            message,
            files: 0,
            bytes: 0,
        },
    }
}

/// 递归传输目录 / 单文件。返回 (文件数, 字节数)。
///
/// 目录用栈做广度遍历；符号链接一律跳过（不跟随，避免环与越权）。
/// 目标目录已存在时合并（只新增文件），只对同名文件逐个弹冲突确认。
#[allow(clippy::too_many_arguments)]
async fn transfer_tree(
    app: &AppHandle,
    source: &SftpSession,
    target: &SftpSession,
    source_path: &str,
    target_root: &str,
    ferry_id: &str,
    target_key: &str,
    cancel_rx: &mut watch::Receiver<bool>,
    decision_rx: &mut watch::Receiver<FerryDecision>,
) -> Result<(u64, u64), String> {
    let meta = source
        .metadata(source_path)
        .await
        .map_err(|e| format!("读取源路径失败: {e}"))?;

    if target_root.trim().is_empty() {
        return Err("目标路径不能为空".into());
    }

    // 目标路径统一视为「父目录」：最终路径 = 目标/源名称。
    // 若目标末段已经是源名称（用户直接选中最终目录），则不再重复嵌套。
    let source_name = source_path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| format!("无法确定源名称: {source_path}"))?;
    let target_root_trimmed = target_root.trim_end_matches('/');
    let target_is_final_dir = target_root_trimmed
        .rsplit('/')
        .next()
        .map(|last| last == source_name)
        .unwrap_or(false);
    let final_root = if target_is_final_dir {
        target_root_trimmed.to_string()
    } else {
        join_sftp_path(target_root, source_name)?
    };

    // 单文件：最终路径就是 目标目录/源文件名，并确保父目录存在。
    if !meta.file_type().is_dir() {
        if let Some((parent, _)) = final_root.rsplit_once('/') {
            let parent = if parent.is_empty() { "/" } else { parent };
            ensure_dir(target, parent).await?;
        }
        let total = meta.size.unwrap_or(0);
        let bytes = copy_file(
            app,
            source,
            target,
            source_path,
            &final_root,
            ferry_id,
            target_key,
            cancel_rx,
            decision_rx,
            total,
            &mut None,
        )
        .await?;
        return Ok((1, bytes));
    }

    // 目录源：整体复制到 目标/源目录名 下（目标不存在时逐级创建）。
    if final_root.starts_with('/') {
        ensure_dir(target, &final_root).await?;
    }

    let mut stack = VecDeque::with_capacity(16);
    stack.push_back((source_path.to_string(), final_root));
    let mut files = 0u64;
    let mut bytes_total = 0u64;
    let mut sticky: Option<FerryDecisionKind> = None;

    while let Some((src_dir, dst_dir)) = stack.pop_front() {
        if *cancel_rx.borrow() {
            return Err("已取消".into());
        }
        let entries = source
            .read_dir(&src_dir)
            .await
            .map_err(|e| format!("读取源目录失败: {e}: {src_dir}"))?;
        for entry in entries {
            // 服务端 ReadDir 已跳过 . 与 ..，这里仍兜底一次。
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let src_child = entry.path();
            let dst_child = join_sftp_path(&dst_dir, &name)?;
            let file_type = entry.file_type();
            // readdir 返回的类型位可能缺失（Other）或把普通文件误标为链接：
            // 链接/未知类型统一用 STAT 兜底；链接目录或断链跳过，避免环与越权。
            let mut is_dir = file_type.is_dir();
            let mut file_size = entry.metadata().size.unwrap_or(0);
            if file_type.is_symlink() || file_type.is_other() {
                let is_link = file_type.is_symlink();
                match source.metadata(&src_child).await {
                    Ok(meta) if meta.file_type().is_dir() => {
                        if is_link {
                            emit_progress(app, ferry_id, target_key, &src_child, 0, 0, "skip");
                            continue;
                        }
                        is_dir = true;
                    }
                    Ok(meta) if meta.file_type().is_file() => {
                        is_dir = false;
                        file_size = meta.size.unwrap_or(0);
                    }
                    _ => {
                        emit_progress(app, ferry_id, target_key, &src_child, 0, 0, "skip");
                        continue;
                    }
                }
            }
            if is_dir {
                // 目录存在即合并：先 metadata 判断，避免匹配服务端错误码。
                let exists =
                    matches!(target.metadata(&dst_child).await, Ok(m) if m.file_type().is_dir());
                if !exists {
                    target
                        .create_dir(&dst_child)
                        .await
                        .map_err(|e| format!("创建目标目录失败: {e}: {dst_child}"))?;
                }
                stack.push_back((src_child, dst_child));
                continue;
            }

            // sticky 决策只影响「同名冲突」：SkipAll 之后仍要复制不冲突的文件。
            let copied = copy_file(
                app,
                source,
                target,
                &src_child,
                &dst_child,
                ferry_id,
                target_key,
                cancel_rx,
                decision_rx,
                file_size,
                &mut sticky,
            )
            .await?;
            if copied == u64::MAX {
                // 用户选择跳过该文件
                continue;
            }
            files += 1;
            bytes_total += copied;
        }
    }
    Ok((files, bytes_total))
}

/// 逐级创建远端目录（SFTP 没有 mkdir -p）；已存在的层级直接跳过。
async fn ensure_dir(sftp: &SftpSession, path: &str) -> Result<(), String> {
    let mut current = String::new();
    for segment in path.split('/').filter(|s| !s.is_empty()) {
        current.push('/');
        current.push_str(segment);
        if matches!(sftp.metadata(&current).await, Ok(m) if m.file_type().is_dir()) {
            continue;
        }
        sftp.create_dir(&current)
            .await
            .map_err(|e| format!("创建目标目录失败: {e}: {current}"))?;
    }
    Ok(())
}

/// 拼接远端路径：`base/name`，拒绝 name 中含 `/`、`\` 或 `..`（服务端文件名异常时的护栏）。
fn join_sftp_path(base: &str, name: &str) -> Result<String, String> {
    if name.is_empty()
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.len() > MAX_PATH_LEN
    {
        return Err(format!("非法远端文件名: {name}"));
    }
    let trimmed = base.trim_end_matches('/');
    if trimmed.is_empty() {
        Ok(format!("/{name}"))
    } else {
        Ok(format!("{trimmed}/{name}"))
    }
}

/// 复制单个文件：有界 256KB 分块 + 每块 select 取消；目标已存在时等待冲突决策。
///
/// 断点续传：目标已有同名文件且 `0 < 目标大小 < 源大小` 时可选「续传」——源端 seek 到
/// 目标末尾、目标端不截断直接续写，进度从已传字节继续累计。判定只比大小、不做内容校验，
/// 前提是两次之间源文件前缀没变；目标大小已等于源大小视为已完成，续传模式下直接跳过。
///
/// 返回写入字节数（续传时含目标端已存在的部分）；`u64::MAX` 是「用户选择跳过」的哨兵值。
#[allow(clippy::too_many_arguments)]
async fn copy_file(
    app: &AppHandle,
    source: &SftpSession,
    target: &SftpSession,
    src_path: &str,
    dst_path: &str,
    ferry_id: &str,
    target_key: &str,
    cancel_rx: &mut watch::Receiver<bool>,
    decision_rx: &mut watch::Receiver<FerryDecision>,
    total: u64,
    sticky: &mut Option<FerryDecisionKind>,
) -> Result<u64, String> {
    if *cancel_rx.borrow() {
        return Err("已取消".into());
    }

    // 目标现状：Some(size) 表示已有同名文件（非目录），None 表示不存在或是目录。
    // 大小直接用于续传判定与冲突弹窗展示，避免多查一次 metadata。
    let dst_size = match target.metadata(dst_path).await {
        Ok(m) if !m.file_type().is_dir() => Some(m.size.unwrap_or(0)),
        _ => None,
    };
    // 只有「目标已写了一部分且源大小已知」才谈得上续传：相等视为已完成、更大视为异常
    let resumable = matches!(dst_size, Some(dst) if dst > 0 && total > 0 && dst < total);
    let mut resume_from = 0u64;

    if let Some(dst) = dst_size {
        match *sticky {
            // 全部覆盖：走 create（截断）从头写
            Some(FerryDecisionKind::OverwriteAll) => {}
            // 全部跳过
            Some(FerryDecisionKind::SkipAll) => {
                emit_progress(app, ferry_id, target_key, src_path, 0, 0, "skip");
                return Ok(u64::MAX);
            }
            // 全部续传：能续的直接续；空文件从头写；其余（大小已一致 / 目标反而更大）
            // 一律跳过，宁可少传也不在「全部续传」语义下静默覆盖用户已有数据
            Some(FerryDecisionKind::ResumeAll) => {
                if resumable {
                    resume_from = dst;
                } else if dst > 0 {
                    emit_progress(app, ferry_id, target_key, src_path, 0, 0, "skip");
                    return Ok(u64::MAX);
                }
            }
            // 其余情况（正常只有 None）：逐个文件弹窗确认
            _ => {
                let conflict_id = NEXT_CONFLICT_ID.fetch_add(1, Ordering::Relaxed);
                let _ = app.emit(
                    "ferry-conflict",
                    FerryConflict {
                        ferry_id: ferry_id.to_string(),
                        conflict_id,
                        target_key: target_key.to_string(),
                        path: dst_path.to_string(),
                        src_size: total,
                        dst_size: dst,
                    },
                );
                // 等待决策期间仍要响应取消：select! 两路都检查，conflict_id 不匹配视为过期继续等。
                let kind = loop {
                    tokio::select! {
                        _ = decision_rx.changed() => {
                            let decision = *decision_rx.borrow();
                            if decision.conflict_id == conflict_id {
                                break decision.kind;
                            }
                        }
                        _ = cancel_rx.changed(), if *cancel_rx.borrow() => break FerryDecisionKind::Cancel,
                    }
                };
                match kind {
                    FerryDecisionKind::Skip | FerryDecisionKind::SkipAll => {
                        if kind == FerryDecisionKind::SkipAll {
                            *sticky = Some(FerryDecisionKind::SkipAll);
                        }
                        emit_progress(app, ferry_id, target_key, src_path, 0, 0, "skip");
                        return Ok(u64::MAX); // 跳过哨兵：调用方不计入统计
                    }
                    FerryDecisionKind::Cancel => return Err("已取消".into()),
                    FerryDecisionKind::OverwriteAll => {
                        *sticky = Some(FerryDecisionKind::OverwriteAll);
                    }
                    FerryDecisionKind::Overwrite => {}
                    // 续传：大小条件不满足时按跳过处理，不拿覆盖兜底（避免误删已有数据）
                    FerryDecisionKind::Resume | FerryDecisionKind::ResumeAll => {
                        if kind == FerryDecisionKind::ResumeAll {
                            *sticky = Some(FerryDecisionKind::ResumeAll);
                        }
                        if resumable {
                            resume_from = dst;
                        } else {
                            emit_progress(app, ferry_id, target_key, src_path, 0, 0, "skip");
                            return Ok(u64::MAX);
                        }
                    }
                }
            }
        }
    }

    let mut src_file = source
        .open(src_path)
        .await
        .map_err(|e| format!("打开源文件失败: {e}: {src_path}"))?;
    let mut dst_file = if resume_from > 0 {
        // 续传：目标不截断，把写指针移到已有末尾；源端跳到同一偏移继续读
        let mut file = target
            .open_with_flags(dst_path, OpenFlags::WRITE)
            .await
            .map_err(|e| format!("打开目标文件失败: {e}: {dst_path}"))?;
        file.seek(SeekFrom::Start(resume_from))
            .await
            .map_err(|e| format!("目标端定位续传位置失败: {e}: {dst_path}"))?;
        src_file
            .seek(SeekFrom::Start(resume_from))
            .await
            .map_err(|e| format!("源端定位续传位置失败: {e}: {src_path}"))?;
        file
    } else {
        target
            .create(dst_path)
            .await
            .map_err(|e| format!("创建目标文件失败: {e}: {dst_path}"))?
    };

    // 续传：先推一次断点位置，让面板立刻显示从当前百分比继续，而不是等第一块数据
    if resume_from > 0 {
        emit_progress(
            app,
            ferry_id,
            target_key,
            src_path,
            resume_from,
            total,
            "file",
        );
    }

    // 堆上预分配的 256KB 缓冲；拷贝循环里零堆分配，内存与文件大小无关。
    let mut buf = vec![0u8; COPY_CHUNK];
    // 续传时从已有末尾起算，百分比与累计字节都接着上次的进度
    let mut sent = resume_from;
    let mut pending = 0u64;
    let mut last_emit = Instant::now();
    loop {
        tokio::select! {
            _ = cancel_rx.changed(), if *cancel_rx.borrow() => {
                let _ = dst_file.close().await;
                return Err("已取消".into());
            }
            read = src_file.read(&mut buf) => {
                let n = read.map_err(|e| format!("读取源文件失败: {e}: {src_path}"))?;
                if n == 0 { break; }
                dst_file.write_all(&buf[..n])
                    .await
                    .map_err(|e| format!("写入目标文件失败: {e}: {dst_path}"))?;
                sent += n as u64;
                pending += n as u64;
                if pending >= PROGRESS_BYTES || last_emit.elapsed() >= PROGRESS_INTERVAL {
                    emit_progress(app, ferry_id, target_key, src_path, sent, total, "file");
                    pending = 0;
                    last_emit = Instant::now();
                }
            }
        }
    }
    // close() 等待远端落盘确认，不能省；flush 后再 close 保证最后一块提交。
    dst_file
        .flush()
        .await
        .map_err(|e| format!("刷新目标文件失败: {e}"))?;
    dst_file
        .close()
        .await
        .map_err(|e| format!("关闭目标文件失败: {e}"))?;
    emit_progress(app, ferry_id, target_key, src_path, sent, total, "done");
    Ok(sent)
}

/// 推送一条进度事件（节流由调用方按字节/时间控制；冷路径 clone 可接受）。
fn emit_progress(
    app: &AppHandle,
    ferry_id: &str,
    target_key: &str,
    path: &str,
    bytes: u64,
    total: u64,
    phase: &str,
) {
    let _ = app.emit(
        "ferry-progress",
        FerryProgress {
            ferry_id: ferry_id.to_string(),
            target_key: target_key.to_string(),
            path: path.to_string(),
            bytes,
            total,
            phase: phase.to_string(),
        },
    );
}

/// 单调时间戳（毫秒）：仅用于 ferry 会话 id 去重，不需要日历语义。
fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
