//! ferry —— 数据摆渡：把源主机的文件/目录经当前机器流式转发到 1~N 台目标主机。
//!
//! 核心约束：中转机**不落磁盘**、**不把整文件读入内存**。每份文件只用一个 256KB 有界缓冲，
//! 从源 SFTP 读出一块就立刻写进目标 SFTP，内存占用与文件大小无关。
//! 端点复用已打开的 SSH 会话底层 Handle；未连接主机由 `ferry_prepare` 按需建立无 PTY 连接，
//! 连接句柄登记在 `SessionRegistry` 中，传输结束后由前端调用 `ferry_release` 回收。

use russh::client::Handle;
use russh_sftp::client::Config as SftpConfig;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::OpenFlags;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::SeekFrom;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch, Mutex as AsyncMutex};
use tokio::task::JoinSet;

use crate::session::ssh::{self, SshConnectParams, SshHandler};
use crate::session::SessionRegistry;
use crate::sftp::open_sftp_with_config;

/// 单次 read 的块大小。256KB 与 SFTP 包上限、写包尺寸对齐：一次读对应一次写包，
/// 每块只有一次往返等待，链路 RTT 越高收益越明显；内存仍与文件大小无关。
const COPY_CHUNK: usize = 256 * 1024;
/// 进度事件节流阈值：每传 1MB 或每 100ms 最多推一次，避免高频 IPC 冲垮 WebView。
const PROGRESS_BYTES: u64 = 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// 文件池的并发 worker 数。每个 worker 独立持有一对 SFTP 通道（源/目标各一条），
/// 服务端因此由多个 sftp-server 进程并行处理请求，而不是在同一条通道上排队；
/// 4 是「跨公网大文件」与「局域网海量小文件」之间的折中，再多则服务端进程与内存开销放大。
const FILE_WORKERS: usize = 4;
/// 文件任务队列容量：生产者最多超前枚举这么多个文件，兼作背压（内存与目录规模无关）。
const JOB_QUEUE: usize = 256;
/// 单个 worker 通道的 SFTP 流水线深度：4 个 worker 合计 32，与调参前的单通道并发持平。
const WORKER_PIPELINE: usize = 8;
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
/// 控制通道（目录遍历 / 建目录）的 SFTP 流水线配置（russh-sftp 默认值只适合低延迟交互）。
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

/// worker 通道参数：流水线深度按 worker 数摊分（`WORKER_PIPELINE`），
/// 避免 4 个 worker 各自开 32 并发把在途内存放大 4 倍；写包尺寸保持 256KB。
fn worker_sftp_config() -> SftpConfig {
    SftpConfig {
        max_packet_len: 256 * 1024,
        max_concurrent_reads: WORKER_PIPELINE,
        max_concurrent_writes: WORKER_PIPELINE,
        max_write_packet_len: 256 * 1024,
        request_timeout_secs: SFTP_REQUEST_TIMEOUT_SECS,
    }
}

/// 单个摆渡任务的 channel 端点（sync command 只持有 Sender，后台 task 持有 Receiver）。
struct FerryTask {
    cancel_tx: watch::Sender<bool>,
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

/// 进度事件（池化后的聚合口径）。
///
/// `bytes` 是该目标的累计已传字节（已完成文件 + 各 worker 在途），
/// `files`/`skipped`/`active` 也由后端统一计数：并行传输时前端无法再按单文件事件自增，
/// 否则多个 worker 的进度会互相覆盖。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FerryProgress {
    pub ferry_id: String,
    pub target_key: String,
    /// 最近一次有进展的文件路径
    pub path: String,
    /// 累计已传字节（含已完成与在途）
    pub bytes: u64,
    /// 已知总量：单文件源为文件大小，目录源为 0（不做预扫描）
    pub total: u64,
    /// 阶段：`file`（传输中）、`done`（该目标结束）
    pub phase: String,
    /// 已完成文件数
    pub files: u64,
    /// 已跳过条目数（符号链接、冲突跳过、目标已完整）
    pub skipped: u64,
    /// 在途文件数（大于 1 表示正在并行传输）
    pub active: u64,
}

/// 文件池里的一个任务：源路径 + 目标路径 + 源大小（续传与冲突判定用，0 表示未知）。
struct FileJob {
    src: String,
    dst: String,
    size: u64,
}

/// 单文件复制结果。
enum CopyOutcome {
    /// 正常完成，值为写入字节数（续传时含目标端已存在的部分）
    Done(u64),
    /// 用户选择跳过（同名冲突里的跳过 / 全部跳过 / 目标已完整）
    Skipped,
}

/// 事件节流状态：上次推送时刻 + 上次推送的数值快照（字节、文件数、跳过数、在途数）。
struct EmitGate {
    last_at: Instant,
    last: (u64, u64, u64, u64),
}

/// 目标级聚合进度：worker 只更新原子量，推送由 `emit()` 统一节流。
///
/// 池化后不再存在「单一在途文件」：字节数是该目标的累计值（已完成 + 各 worker 在途），
/// 文件数/跳过数/在途数也在这里统一计数，前端只做展示。
struct TargetProgress {
    done_bytes: AtomicU64,
    files: AtomicU64,
    skipped: AtomicU64,
    active: AtomicU64,
    /// 每个 worker 当前文件的在途字节（下标 = worker 序号，文件结束归零）
    in_flight: Box<[AtomicU64]>,
    /// 单文件源的已知总量；目录源为 0（不做预扫描，避免多走一遍树）
    total: AtomicU64,
    /// 最近一次有进展的文件路径
    last_path: StdMutex<String>,
    emit_gate: StdMutex<EmitGate>,
}

impl TargetProgress {
    fn new(workers: usize) -> Self {
        Self {
            done_bytes: AtomicU64::new(0),
            files: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            active: AtomicU64::new(0),
            in_flight: (0..workers).map(|_| AtomicU64::new(0)).collect(),
            total: AtomicU64::new(0),
            last_path: StdMutex::new(String::new()),
            // last 用「不可能出现的快照」初始化，并把上次推送时刻回拨到节流窗口之前，
            // 保证第一次采样一定推送（否则前 100ms 的进度会被时间窗口吞掉）
            emit_gate: StdMutex::new(EmitGate {
                last_at: Instant::now() - PROGRESS_INTERVAL,
                last: (u64::MAX, 0, 0, 0),
            }),
        }
    }

    /// 累计字节 = 已完成文件 + 各 worker 在途字节。
    fn bytes(&self) -> u64 {
        let in_flight: u64 = self
            .in_flight
            .iter()
            .map(|v| v.load(Ordering::Relaxed))
            .sum();
        self.done_bytes.load(Ordering::Relaxed) + in_flight
    }

    fn set_path(&self, path: &str) {
        if let Ok(mut current) = self.last_path.lock() {
            *current = path.to_string();
        }
    }

    fn snapshot(&self) -> (u64, u64, u64, u64) {
        (
            self.bytes(),
            self.files.load(Ordering::Relaxed),
            self.skipped.load(Ordering::Relaxed),
            self.active.load(Ordering::Relaxed),
        )
    }

    /// 推送聚合进度：数值未变不推；有变化也最多每 100ms 或每 1MB 推一次。
    /// `force` 仅供目标收尾时用，跳过节流直接推一次最终快照。
    fn emit(&self, app: &AppHandle, ferry_id: &str, target_key: &str, phase: &str, force: bool) {
        let snapshot = self.snapshot();
        {
            let Ok(mut gate) = self.emit_gate.lock() else {
                return;
            };
            if !force {
                let changed = snapshot != gate.last;
                let advanced = snapshot.0.saturating_sub(gate.last.0) >= PROGRESS_BYTES;
                if !changed || (gate.last_at.elapsed() < PROGRESS_INTERVAL && !advanced) {
                    return;
                }
            }
            gate.last = snapshot;
            gate.last_at = Instant::now();
        }
        let path = self.last_path.lock().map(|p| p.clone()).unwrap_or_default();
        let _ = app.emit(
            "ferry-progress",
            FerryProgress {
                ferry_id: ferry_id.to_string(),
                target_key: target_key.to_string(),
                path,
                bytes: snapshot.0,
                total: self.total.load(Ordering::Relaxed),
                phase: phase.to_string(),
                files: snapshot.1,
                skipped: snapshot.2,
                active: snapshot.3,
            },
        );
    }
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
    jobs.tasks
        .lock()
        .map_err(|_| "ferry registry poisoned".to_string())?
        .insert(params.ferry_id.clone(), FerryTask { cancel_tx });

    let app_for_task = app.clone();
    let ferry_id = params.ferry_id.clone();
    // 只克隆注册表内部的 Arc（引用计数 +1，O(1)），不把借用的 State 带进 'static task。
    // SessionRegistry 本身非 Clone，task 内改用 AppHandle::state 取全局句柄。
    let jobs_for_task = FerryRegistry {
        tasks: Arc::clone(&jobs.tasks),
    };
    let handle = tauri::async_runtime::spawn(async move {
        run_transfer(app_for_task, jobs_for_task, params, cancel_rx).await;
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

/// 任务主流程：逐个目标独立传输（一个失败不影响其它目标）。
///
/// 目标之间仍串行：每个目标都要把源数据完整读一遍，并发跑只会让几个目标争抢同一条源链路，
/// 总时长不变还更难定位瓶颈。真正的并发在目标内部的文件池（见 `transfer_tree`）。
#[allow(clippy::too_many_arguments)]
async fn run_transfer(
    app: AppHandle,
    jobs: FerryRegistry,
    params: FerryStartParams,
    mut cancel_rx: watch::Receiver<bool>,
) {
    let ferry_id = &params.ferry_id;
    let registry = app.state::<SessionRegistry>();
    let Some(source_handle) = registry.get_ssh_handle(&params.source_session_id) else {
        emit_error(&app, ferry_id, "源端点连接已断开");
        drop_task(&jobs, ferry_id);
        return;
    };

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
            &source_handle,
            &params.source_path,
            target,
            ferry_id,
            &mut cancel_rx,
        )
        .await;
        if result.message == "已取消" {
            cancelled = true;
        }
        results.push(result);
    }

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

/// 单个目标传输：解析路径 → 文件池并发拷贝 → 汇总结果。
#[allow(clippy::too_many_arguments)]
async fn transfer_to_target(
    app: &AppHandle,
    registry: &SessionRegistry,
    source_handle: &Arc<Handle<SshHandler>>,
    source_path: &str,
    target: &FerryTarget,
    ferry_id: &str,
    cancel_rx: &mut watch::Receiver<bool>,
) -> FerryTargetResult {
    let transfer = async {
        let Some(dst_handle) = registry.get_ssh_handle(&target.session_id) else {
            return Err("目标连接已断开".to_string());
        };
        transfer_tree(
            app,
            source_handle,
            &dst_handle,
            source_path,
            &target.path,
            ferry_id,
            &target.key,
            cancel_rx,
        )
        .await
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

/// 递归传输目录 / 单文件（文件池模型）。返回 (成功文件数, 成功字节数)。
///
/// 生产者遍历源目录并把文件投进有界队列，`FILE_WORKERS` 个 worker 从队列取文件并发传输，
/// 每个 worker 独立持有源/目标 SFTP 通道（服务端因此有多个 sftp-server 进程并行处理）。
/// 符号链接一律跳过（不跟随，避免环与越权）；目标目录已存在时合并，
/// 同名文件按内置策略处理（续传 / 已完成跳过 / 目标更大则保留），不再弹窗询问。
#[allow(clippy::too_many_arguments)]
async fn transfer_tree(
    app: &AppHandle,
    src_handle: &Arc<Handle<SshHandler>>,
    dst_handle: &Arc<Handle<SshHandler>>,
    source_path: &str,
    target_root: &str,
    ferry_id: &str,
    target_key: &str,
    cancel_rx: &mut watch::Receiver<bool>,
) -> Result<(u64, u64), String> {
    // 控制通道：元数据、目录遍历、建目录。文件数据由各 worker 自己的通道搬运，
    // 两者分开可避免遍历/建目录的小请求与上百 MB 的读写挤在同一条流水线上。
    let ctl_src = open_sftp_with_config(src_handle, ferry_sftp_config()).await?;
    ctl_src.set_timeout(SFTP_REQUEST_TIMEOUT_SECS);
    let ctl_dst = open_sftp_with_config(dst_handle, ferry_sftp_config()).await?;
    ctl_dst.set_timeout(SFTP_REQUEST_TIMEOUT_SECS);

    let meta = ctl_src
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
        .ok_or_else(|| format!("无法确定源名称: {source_path}"))?
        .to_string();
    let target_root_trimmed = target_root.trim_end_matches('/');
    let target_is_final_dir = target_root_trimmed
        .rsplit('/')
        .next()
        .map(|last| last == source_name.as_str())
        .unwrap_or(false);
    let final_root = if target_is_final_dir {
        target_root_trimmed.to_string()
    } else {
        join_sftp_path(target_root, &source_name)?
    };

    let is_dir = meta.file_type().is_dir();
    // 单文件源用不到并行（一个文件只能由一个 worker 搬），只开一个 worker，
    // 避免为了一个文件还去建 2×FILE_WORKERS 条 SFTP 通道。
    let worker_count = if is_dir { FILE_WORKERS } else { 1 };
    let progress = Arc::new(TargetProgress::new(worker_count));
    // 单文件源总量已知，进度条能显示百分比；目录源不预扫描（会多走一遍整棵树）
    if !is_dir {
        progress
            .total
            .store(meta.size.unwrap_or(0), Ordering::Relaxed);
    }

    // 本地 abort：全局取消与「任一 worker 出错」都汇总到这里，worker 与生产者只监听一个信号。
    let (abort_tx, abort_rx) = watch::channel(false);
    let mut global_cancel = cancel_rx.clone();
    let abort_for_cancel = abort_tx.clone();
    let cancel_fwd = tokio::spawn(async move {
        // 先补一次「启动前已取消」：clone 出来的 receiver 收不到克隆之前发生的变化，
        // 漏掉这次检查会让 worker 在已取消的任务上继续跑完整个队列
        if *global_cancel.borrow() {
            let _ = abort_for_cancel.send(true);
            return;
        }
        while global_cancel.changed().await.is_ok() {
            if *global_cancel.borrow() {
                let _ = abort_for_cancel.send(true);
                break;
            }
        }
    });

    // 文件池：每个 FileJob 只会被一个 worker 取走（mpsc 单消费者），
    // 因此同一个文件永远不会被两个 worker 同时写。
    let (job_tx, job_rx) = mpsc::channel::<FileJob>(JOB_QUEUE);
    let job_rx = Arc::new(AsyncMutex::new(job_rx));

    // 生产者：单文件源直接投一个任务；目录源交给后台任务边遍历边投递。
    let producer = if is_dir {
        if final_root.starts_with('/') {
            ensure_dir(&ctl_dst, &final_root).await?;
        }
        let app = app.clone();
        let ferry_id = ferry_id.to_string();
        let target_key = target_key.to_string();
        let progress = Arc::clone(&progress);
        let abort = abort_rx.clone();
        let src_root = source_path.to_string();
        let dst_root = final_root.clone();
        Some(tokio::spawn(async move {
            let outcome = walk_into_pool(
                &ctl_src,
                &ctl_dst,
                &src_root,
                &dst_root,
                job_tx,
                &abort,
                &app,
                &ferry_id,
                &target_key,
                &progress,
            )
            .await;
            let _ = ctl_src.close().await;
            let _ = ctl_dst.close().await;
            outcome
        }))
    } else {
        if let Some((parent, _)) = final_root.rsplit_once('/') {
            let parent = if parent.is_empty() { "/" } else { parent };
            ensure_dir(&ctl_dst, parent).await?;
        }
        let job = FileJob {
            src: source_path.to_string(),
            dst: final_root.clone(),
            size: meta.size.unwrap_or(0),
        };
        job_tx
            .send(job)
            .await
            .map_err(|_| "文件池已关闭".to_string())?;
        // 单文件没有后续任务：投完即关队尾，worker 取到后队列为空自然退出
        drop(job_tx);
        // 控制通道已用完（单文件不再遍历），尽早关闭，避免目标端多挂两条空闲通道
        let _ = ctl_src.close().await;
        let _ = ctl_dst.close().await;
        None
    };

    let mut workers = JoinSet::new();
    for worker in 0..worker_count {
        let app = app.clone();
        let ferry_id = ferry_id.to_string();
        let target_key = target_key.to_string();
        let src_handle = Arc::clone(src_handle);
        let dst_handle = Arc::clone(dst_handle);
        let progress = Arc::clone(&progress);
        let job_rx = Arc::clone(&job_rx);
        let abort_tx = abort_tx.clone();
        let mut abort_rx = abort_rx.clone();
        workers.spawn(async move {
            // 每个 worker 独立开一对通道：服务端多个 sftp-server 进程并行，互不排队
            let src = match open_sftp_with_config(&src_handle, worker_sftp_config()).await {
                Ok(session) => session,
                Err(e) => {
                    let _ = abort_tx.send(true);
                    return Err(e);
                }
            };
            src.set_timeout(SFTP_REQUEST_TIMEOUT_SECS);
            let dst = match open_sftp_with_config(&dst_handle, worker_sftp_config()).await {
                Ok(session) => session,
                Err(e) => {
                    let _ = abort_tx.send(true);
                    return Err(e);
                }
            };
            dst.set_timeout(SFTP_REQUEST_TIMEOUT_SECS);
            let outcome = worker_loop(
                &app,
                &src,
                &dst,
                &job_rx,
                &progress,
                worker,
                &ferry_id,
                &target_key,
                &mut abort_rx,
            )
            .await;
            let _ = src.close().await;
            let _ = dst.close().await;
            // 真实错误要拖停其它 worker；「已取消」是正常收尾，不再广播
            if matches!(&outcome, Err(e) if e != "已取消") {
                let _ = abort_tx.send(true);
            }
            outcome
        });
    }

    // 生产者的 send 依赖「接收端已关闭」来退出：本作用域这份 Arc 必须提前丢弃，
    // 否则所有 worker 都退出后队列仍被认为是打开的，生产者会卡在满队列的 send 上。
    drop(job_rx);

    let mut first_err: Option<String> = None;
    if let Some(prod) = producer {
        match prod.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => first_err = Some(e),
            Err(e) => first_err = Some(format!("目录遍历任务异常: {e}")),
        }
    }
    if first_err.is_some() {
        let _ = abort_tx.send(true);
    }
    while let Some(joined) = workers.join_next().await {
        match joined {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if e != "已取消" && first_err.is_none() {
                    first_err = Some(e);
                }
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(format!("传输 worker 异常: {e}"));
                }
            }
        }
    }
    cancel_fwd.abort();

    let files = progress.files.load(Ordering::Relaxed);
    let bytes = progress.done_bytes.load(Ordering::Relaxed);
    if let Some(err) = first_err {
        progress.emit(app, ferry_id, target_key, "file", true);
        return Err(err);
    }
    if *abort_rx.borrow() {
        progress.emit(app, ferry_id, target_key, "file", true);
        return Err("已取消".into());
    }
    progress.emit(app, ferry_id, target_key, "done", true);
    Ok((files, bytes))
}

/// 目录生产者：广度遍历源目录，建好目标目录后把文件投进池子。
///
/// 队列有界（`JOB_QUEUE`）：worker 跟不上时 `send` 会 await，遍历随之暂停，
/// 内存占用与目录规模无关。符号链接 / 断链按「跳过」计数。
#[allow(clippy::too_many_arguments)]
async fn walk_into_pool(
    source: &SftpSession,
    target: &SftpSession,
    source_root: &str,
    target_root: &str,
    tx: mpsc::Sender<FileJob>,
    abort: &watch::Receiver<bool>,
    app: &AppHandle,
    ferry_id: &str,
    target_key: &str,
    progress: &TargetProgress,
) -> Result<(), String> {
    let mut stack = VecDeque::with_capacity(16);
    stack.push_back((source_root.to_string(), target_root.to_string()));
    while let Some((src_dir, dst_dir)) = stack.pop_front() {
        if *abort.borrow() {
            return Ok(());
        }
        let entries = source
            .read_dir(&src_dir)
            .await
            .map_err(|e| format!("读取源目录失败: {e}: {src_dir}"))?;
        for entry in entries {
            if *abort.borrow() {
                return Ok(());
            }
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
                            progress.skipped.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        is_dir = true;
                    }
                    Ok(meta) if meta.file_type().is_file() => {
                        is_dir = false;
                        file_size = meta.size.unwrap_or(0);
                    }
                    _ => {
                        progress.skipped.fetch_add(1, Ordering::Relaxed);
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

            let job = FileJob {
                src: src_child,
                dst: dst_child,
                size: file_size,
            };
            // 队列满时在这里 await：worker 跟不上就暂时不再遍历，天然背压
            if tx.send(job).await.is_err() {
                // 所有 worker 都已退出（取消/出错），生产者随之收工
                return Ok(());
            }
            progress.emit(app, ferry_id, target_key, "file", false);
        }
    }
    Ok(())
}

/// 单个 worker：从池里取文件 → 传输 → 更新聚合进度，直到队列关闭或被取消。
#[allow(clippy::too_many_arguments)]
async fn worker_loop(
    app: &AppHandle,
    source: &SftpSession,
    target: &SftpSession,
    job_rx: &AsyncMutex<mpsc::Receiver<FileJob>>,
    progress: &TargetProgress,
    worker: usize,
    ferry_id: &str,
    target_key: &str,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<(), String> {
    loop {
        if *abort_rx.borrow() {
            return Ok(());
        }
        let job = {
            let mut rx = job_rx.lock().await;
            // 等任务时也要能被取消打断，否则队列空着时 worker 无法结束
            tokio::select! {
                job = rx.recv() => job,
                _ = abort_rx.changed() => None,
            }
        };
        if *abort_rx.borrow() {
            return Ok(());
        }
        let Some(job) = job else {
            return Ok(());
        };
        progress.active.fetch_add(1, Ordering::Relaxed);
        progress.set_path(&job.src);
        progress.emit(app, ferry_id, target_key, "file", false);
        let result = copy_file(
            app, source, target, &job, ferry_id, target_key, abort_rx, progress, worker,
        )
        .await;
        progress.active.fetch_sub(1, Ordering::Relaxed);
        progress.in_flight[worker].store(0, Ordering::Relaxed);
        match result {
            Ok(CopyOutcome::Done(n)) => {
                progress.done_bytes.fetch_add(n, Ordering::Relaxed);
                progress.files.fetch_add(1, Ordering::Relaxed);
            }
            Ok(CopyOutcome::Skipped) => {
                progress.skipped.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => return Err(e),
        }
        progress.emit(app, ferry_id, target_key, "file", false);
    }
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

/// 复制单个文件：有界 256KB 分块 + 每块响应取消；目标已存在时按内置策略处理，不弹窗。
///
/// 内置冲突策略（只比大小、不做内容校验）：
/// - 目标为空或不存在 → 新建并从头写；
/// - `0 < 目标大小 < 源大小` → 从目标末尾续传，进度从已传字节继续累计；
/// - 目标大小 ≥ 源大小（含源大小未知）→ 视为已完成/异常，跳过并保留目标，
///   宁可少传也不在无人确认的情况下静默覆盖用户已有数据。
///
/// 续传前提是两次之间源文件前缀未变；判定只看大小，无法校验内容。
///
/// 进度只写聚合原子量（`progress.in_flight[worker]`），事件由 `TargetProgress::emit` 节流推送；
/// 文件结束后由调用方累加 `done_bytes` / `files` / `skipped`。
#[allow(clippy::too_many_arguments)]
async fn copy_file(
    app: &AppHandle,
    source: &SftpSession,
    target: &SftpSession,
    job: &FileJob,
    ferry_id: &str,
    target_key: &str,
    cancel_rx: &mut watch::Receiver<bool>,
    progress: &TargetProgress,
    worker: usize,
) -> Result<CopyOutcome, String> {
    let src_path = job.src.as_str();
    let dst_path = job.dst.as_str();
    let total = job.size;
    if *cancel_rx.borrow() {
        return Err("已取消".into());
    }

    // 目标现状：Some(size) 表示已有同名文件（非目录），None 表示不存在或是目录。
    // 大小仅用于内置冲突策略的续传判定，不必像弹窗那样展示给用户。
    let dst_size = match target.metadata(dst_path).await {
        Ok(m) if !m.file_type().is_dir() => Some(m.size.unwrap_or(0)),
        _ => None,
    };
    // 只有「目标已写了一部分且源大小已知」才谈得上续传：相等视为已完成、更大视为异常。
    let resumable = matches!(dst_size, Some(dst) if dst > 0 && total > 0 && dst < total);
    // 内置冲突策略：空文件新建、部分文件续传、已达/超过源大小的跳过保留，绝不静默覆盖。
    let mut resume_from = 0u64;
    if let Some(dst) = dst_size {
        if resumable {
            resume_from = dst;
        } else if dst > 0 {
            // 目标非空但不满足续传条件（大小已一致 / 目标反而更大 / 源大小未知），
            // 一律跳过并保留目标，避免在无人确认的情况下覆盖已有数据。
            return Ok(CopyOutcome::Skipped);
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

    // 续传时先把断点位置写进在途字节：面板立刻显示从当前进度继续，而不是等第一块数据
    if let Some(slot) = progress.in_flight.get(worker) {
        slot.store(resume_from, Ordering::Relaxed);
    }

    // 堆上预分配的 256KB 缓冲；拷贝循环里零堆分配，内存与文件大小无关。
    let mut buf = vec![0u8; COPY_CHUNK];
    // 续传时从已有末尾起算，累计字节接着上次的进度
    let mut sent = resume_from;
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
                if let Some(slot) = progress.in_flight.get(worker) {
                    slot.store(sent, Ordering::Relaxed);
                }
                progress.emit(app, ferry_id, target_key, "file", false);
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
    Ok(CopyOutcome::Done(sent))
}

/// 单调时间戳（毫秒）：仅用于 ferry 会话 id 去重，不需要日历语义。
fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
