//! dir_compare —— 文件穿梭面板的后端支撑：流式 SHA-256 摘要 + 本机/远端统一穿梭传输。
//!
//! 两类能力共用同一组端点描述（`DirCompareEndpoint`）：`local` 走 `tokio::fs`，
//! `remote` 走复用 SSH handle 的 SFTP channel。字节全程留在后端，前端只收到进度事件，
//! 不把文件内容序列化成 JSON 经 IPC 往返，因此不受既有 25MB `TRANSFER_LIMIT` 约束。
//!
//! 核心约束：摘要与传输都按 64KB 有界分块处理，内存占用与文件大小无关；每一块都检查
//! 取消信号；传输支持覆盖/跳过冲突决策（含「应用到全部」）。

use russh_sftp::client::fs::File as SftpFile;
use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

use crate::session::SessionRegistry;
use crate::sftp::open_sftp_for_transfer;

/// 传输分块大小：64KB 缓冲一次性分配后循环复用。
const COPY_CHUNK: usize = 64 * 1024;
/// 进度事件节流阈值：每传 1MB 或每 100ms 最多推一次，避免高频 IPC 冲垮 WebView。
const PROGRESS_BYTES: u64 = 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// 远端 SFTP 单请求超时（秒）：避免慢链路被默认 10 秒超时误杀。
const SFTP_REQUEST_TIMEOUT_SECS: u64 = 60;
/// 路径长度上限（IPC 护栏）。
const MAX_PATH_LEN: usize = 4096;
/// 会话 id 长度上限（IPC 护栏）。
const MAX_SESSION_ID_LEN: usize = 64;
/// 传输 id 长度上限（IPC 护栏）。
const MAX_TRANSFER_ID_LEN: usize = 64;

/// 对比端点描述：由前端传入，`local` 走本机文件系统，`remote` 走已登记的 SSH 会话。
///
/// 字段与前端 `DirCompareEndpointPayload` 严格对应（camelCase）。
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareEndpoint {
    /// 端点类型：仅接受 `local` / `remote`，其它值一律拒绝。
    pub kind: String,
    /// 远端端点已就绪的会话 id（`sftp_prepare` 返回的会话 id 或已打开的 SSH 会话 id）。
    #[serde(default)]
    pub session_id: Option<String>,
    /// 展示名，仅用于错误信息上下文，不参与逻辑。
    #[serde(default)]
    pub display_name: String,
}

/// 本机路径护栏：拒绝 NUL 与 `..` 组件，防止 IPC 传入越界路径。
/// 摘要与传输共用，避免两处规则漂移。
fn checked_local_path(path: &str) -> Result<(), String> {
    if path.contains('\0')
        || Path::new(path)
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("路径含非法组件".into());
    }
    Ok(())
}

// ===== 统一流式穿梭传输 =====

/// 冲突决策（前端传来的字符串经此收窄，禁止信任任意字符串）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransferDecisionKind {
    Overwrite,
    Skip,
    OverwriteAll,
    SkipAll,
    Cancel,
}

impl TransferDecisionKind {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "overwrite" => Ok(Self::Overwrite),
            "skip" => Ok(Self::Skip),
            "overwrite_all" => Ok(Self::OverwriteAll),
            "skip_all" => Ok(Self::SkipAll),
            "cancel" => Ok(Self::Cancel),
            other => Err(format!("unknown transfer decision: {other}")),
        }
    }
}

/// 单次冲突等待结果；`conflict_id` 用于丢弃过期决策。
#[derive(Clone, Copy)]
struct TransferDecision {
    conflict_id: u32,
    kind: TransferDecisionKind,
}

/// 冲突 id 全局单调计数，只需应用生命周期内唯一，Relaxed 足够。
static NEXT_CONFLICT_ID: AtomicU32 = AtomicU32::new(1);

/// 单个传输任务的 channel 端点。
struct DirCompareTask {
    cancel_tx: watch::Sender<bool>,
    decision_tx: watch::Sender<TransferDecision>,
}

/// 传输任务登记表：command handler 只持有 Sender，后台 task 持有 Receiver。
#[derive(Default, Clone)]
pub struct DirCompareRegistry {
    tasks: Arc<StdMutex<HashMap<String, DirCompareTask>>>,
}

impl DirCompareRegistry {
    /// 创建空注册表（main.rs 里 `.manage()` 注入）。
    pub fn new() -> Self {
        Self::default()
    }
}

/// 一端是 reader 还是 writer：本机 `tokio::fs::File` 与远端 SFTP `File` 都实现
/// `AsyncRead`/`AsyncWrite`，这里用枚举包起来，便于在循环里统一调用并显式 close。
enum TransferReader {
    Local(tokio::fs::File),
    Remote(Box<SftpFile>),
}

impl TransferReader {
    async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Local(file) => file.read(buf).await,
            Self::Remote(file) => file.read(buf).await,
        }
    }

    /// 远端 close 会等待服务端确认；本机 drop 即释放句柄。
    async fn close(self) {
        if let Self::Remote(file) = self {
            let _ = file.close().await;
        }
    }
}

enum TransferWriter {
    Local(tokio::fs::File),
    Remote(Box<SftpFile>),
}

impl TransferWriter {
    async fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        match self {
            Self::Local(file) => file.write_all(buf).await,
            Self::Remote(file) => file.write_all(buf).await,
        }
    }

    /// 必须等待落盘确认；远端 `File::close` 等价于 `shutdown`，本机显式 flush。
    async fn close(mut self) -> io::Result<()> {
        match &mut self {
            Self::Local(file) => file.flush().await,
            Self::Remote(_) => match self {
                Self::Remote(file) => file.close().await,
                Self::Local(_) => unreachable!(),
            },
        }
    }
}

/// `dir_compare_transfer_start` 入参：一个起点、一个终点、一组相对路径。
/// 后端逐个复制，所有文件共用一个 transferId，进度/完成事件按该 id 归组。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareTransferParams {
    pub transfer_id: String,
    pub source: DirCompareEndpoint,
    pub source_root: String,
    pub target: DirCompareEndpoint,
    pub target_root: String,
    pub rel_paths: Vec<String>,
}

/// 进度事件。total=0 表示当前文件大小未知；files 为已完成文件数。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareTransferProgress {
    pub transfer_id: String,
    pub path: String,
    pub bytes: u64,
    pub total: u64,
    /// `file`=传输中，`skip`=跳过，`done`=单文件完成
    pub phase: String,
    pub files: u64,
}

/// 冲突事件：目标已存在同名文件，等待用户决策。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareTransferConflict {
    pub transfer_id: String,
    pub conflict_id: u32,
    pub path: String,
    pub src_size: u64,
    pub dst_size: u64,
}

/// 完成事件：无论如何都推一次，前端据此收起进度 UI。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareTransferDone {
    pub transfer_id: String,
    pub cancelled: bool,
    pub files: u64,
    pub bytes: u64,
    pub skipped: u64,
}

/// 任务级错误事件。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareTransferError {
    pub transfer_id: String,
    pub message: String,
}

/// 启动穿梭传输：校验参数 → 登记取消/决策 channel → spawn 后台任务 → 立即返回。
/// 实际流式复制在后台 tokio task 中完成，sync command 内不 await。
#[tauri::command]
pub fn dir_compare_transfer_start(
    app: AppHandle,
    jobs: State<'_, DirCompareRegistry>,
    registry: State<'_, SessionRegistry>,
    params: DirCompareTransferParams,
) -> Result<String, String> {
    if params.transfer_id.is_empty() || params.transfer_id.len() > MAX_TRANSFER_ID_LEN {
        return Err("invalid transfer_id".into());
    }
    if params.source_root.is_empty() || params.source_root.len() > MAX_PATH_LEN {
        return Err("invalid source_root".into());
    }
    if params.target_root.is_empty() || params.target_root.len() > MAX_PATH_LEN {
        return Err("invalid target_root".into());
    }
    if params.rel_paths.is_empty() || params.rel_paths.len() > 5000 {
        return Err("invalid rel_paths".into());
    }
    for endpoint in [&params.source, &params.target] {
        match endpoint.kind.as_str() {
            "local" => {}
            "remote" => {
                let sid = endpoint
                    .session_id
                    .as_deref()
                    .ok_or_else(|| "远端端点缺少 sessionId".to_string())?;
                if sid.is_empty() || sid.len() > MAX_SESSION_ID_LEN {
                    return Err("invalid session_id".into());
                }
                if registry.get_ssh_handle(sid).is_none() {
                    return Err(format!("端点 {} 未连接", endpoint.display_name));
                }
            }
            other => return Err(format!("unknown endpoint kind: {other}")),
        }
    }
    if jobs
        .tasks
        .lock()
        .map_err(|_| "dir_compare registry poisoned".to_string())?
        .contains_key(&params.transfer_id)
    {
        return Err("传输任务已存在".into());
    }

    let (cancel_tx, cancel_rx) = watch::channel(false);
    let (decision_tx, decision_rx) = watch::channel(TransferDecision {
        conflict_id: 0,
        kind: TransferDecisionKind::Cancel,
    });
    jobs.tasks
        .lock()
        .map_err(|_| "dir_compare registry poisoned".to_string())?
        .insert(
            params.transfer_id.clone(),
            DirCompareTask {
                cancel_tx,
                decision_tx,
            },
        );

    let transfer_id = params.transfer_id.clone();
    let app_for_task = app.clone();
    let jobs_for_task = DirCompareRegistry {
        tasks: Arc::clone(&jobs.tasks),
    };
    let handle = tauri::async_runtime::spawn(async move {
        run_transfer(app_for_task, jobs_for_task, params, cancel_rx, decision_rx).await;
    });
    // panic 兜底：JoinHandle 出错时前端收不到任何事件，这里补发 error 并摘除登记。
    let panic_app = app.clone();
    let panic_id = transfer_id.clone();
    let panic_jobs = DirCompareRegistry {
        tasks: Arc::clone(&jobs.tasks),
    };
    tauri::async_runtime::spawn(async move {
        if handle.await.is_err() {
            emit_error(&panic_app, &panic_id, "目录传输任务异常终止（内部错误）");
            drop_task(&panic_jobs, &panic_id);
        }
    });
    Ok(transfer_id)
}

/// 处理冲突弹窗决策，按 conflict_id 匹配，过期决策忽略。
#[tauri::command]
pub fn dir_compare_transfer_resolve(
    jobs: State<'_, DirCompareRegistry>,
    transfer_id: String,
    conflict_id: u32,
    decision: String,
) -> Result<(), String> {
    let kind = TransferDecisionKind::parse(&decision)?;
    let tasks = jobs
        .tasks
        .lock()
        .map_err(|_| "dir_compare registry poisoned".to_string())?;
    let task = tasks
        .get(&transfer_id)
        .ok_or_else(|| "传输任务已结束".to_string())?;
    task.decision_tx
        .send_replace(TransferDecision { conflict_id, kind });
    Ok(())
}

/// 取消传输：在下一个 64KB 块边界停下，已写入的文件不回滚。
#[tauri::command]
pub fn dir_compare_transfer_cancel(
    jobs: State<'_, DirCompareRegistry>,
    transfer_id: String,
) -> Result<(), String> {
    let tasks = jobs
        .tasks
        .lock()
        .map_err(|_| "dir_compare registry poisoned".to_string())?;
    let task = tasks
        .get(&transfer_id)
        .ok_or_else(|| "传输任务已结束".to_string())?;
    task.cancel_tx.send_replace(true);
    Ok(())
}

/// 从登记表摘除任务（幂等）。
fn drop_task(jobs: &DirCompareRegistry, transfer_id: &str) {
    if let Ok(mut tasks) = jobs.tasks.lock() {
        tasks.remove(transfer_id);
    }
}

fn emit_error(app: &AppHandle, transfer_id: &str, message: &str) {
    let _ = app.emit(
        "dir-compare-transfer-error",
        DirCompareTransferError {
            transfer_id: transfer_id.to_string(),
            message: message.to_string(),
        },
    );
}

fn emit_progress(
    app: &AppHandle,
    transfer_id: &str,
    path: &str,
    bytes: u64,
    total: u64,
    phase: &str,
    files: u64,
) {
    let _ = app.emit(
        "dir-compare-transfer-progress",
        DirCompareTransferProgress {
            transfer_id: transfer_id.to_string(),
            path: path.to_string(),
            bytes,
            total,
            phase: phase.to_string(),
            files,
        },
    );
}

/// 把「根目录 + 相对路径」拼成完整路径。相对路径必须是单段或子路径，
/// 拒绝绝对路径、`..`、反斜杠与 NUL，防止越界写入。
fn join_transfer_path(root: &str, rel: &str) -> Result<String, String> {
    if rel.is_empty() || rel.len() > MAX_PATH_LEN || rel.contains(['\0', '\\']) {
        return Err(format!("非法相对路径: {rel}"));
    }
    if Path::new(rel)
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!("非法相对路径: {rel}"));
    }
    Ok(format!("{}/{}", root.trim_end_matches('/'), rel))
}

/// 为远端端点开一条 SFTP channel；本机端点返回 None。
async fn sftp_for(
    registry: &SessionRegistry,
    endpoint: &DirCompareEndpoint,
) -> Result<Option<SftpSession>, String> {
    if endpoint.kind != "remote" {
        return Ok(None);
    }
    let session_id = endpoint
        .session_id
        .as_deref()
        .ok_or_else(|| "远端端点缺少 sessionId".to_string())?;
    let handle = registry
        .get_ssh_handle(session_id)
        .ok_or_else(|| format!("端点 {} 未连接", endpoint.display_name))?;
    let sftp = open_sftp_for_transfer(&handle).await?;
    sftp.set_timeout(SFTP_REQUEST_TIMEOUT_SECS);
    Ok(Some(sftp))
}

/// stat 文件：返回Some(大小)表示存在且是文件；目录/不存在返回 None。
async fn stat_file(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
) -> Result<Option<u64>, String> {
    if endpoint.kind == "local" {
        checked_local_path(path)?;
        match tokio::fs::metadata(path).await {
            Ok(meta) if meta.is_file() => Ok(Some(meta.len())),
            _ => Ok(None),
        }
    } else {
        let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
        match sftp.metadata(path).await {
            Ok(meta) if !meta.file_type().is_dir() => Ok(Some(meta.size.unwrap_or(0))),
            _ => Ok(None),
        }
    }
}

/// 逐级确保目标父目录存在。本机用 `create_dir_all`；远端 SFTP 无 mkdir -p，
/// 逐级 metadata + create_dir。
async fn ensure_parent(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
) -> Result<(), String> {
    let parent = path
        .rsplit_once('/')
        .map(|(p, _)| if p.is_empty() { "/" } else { p })
        .unwrap_or("/");
    if endpoint.kind == "local" {
        checked_local_path(parent)?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("创建本地目录失败: {e}: {parent}"))
    } else {
        let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
        let mut current = String::new();
        for segment in parent.split('/').filter(|s| !s.is_empty()) {
            current.push('/');
            current.push_str(segment);
            if matches!(sftp.metadata(&current).await, Ok(m) if m.file_type().is_dir()) {
                continue;
            }
            sftp.create_dir(&current)
                .await
                .map_err(|e| format!("创建远端目录失败: {e}: {current}"))?;
        }
        Ok(())
    }
}

async fn open_reader(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
) -> Result<TransferReader, String> {
    if endpoint.kind == "local" {
        checked_local_path(path)?;
        let file = tokio::fs::File::open(path)
            .await
            .map_err(|e| format!("打开源文件失败: {e}: {path}"))?;
        Ok(TransferReader::Local(file))
    } else {
        let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
        let file = sftp
            .open(path)
            .await
            .map_err(|e| format!("打开远端源文件失败: {e}: {path}"))?;
        Ok(TransferReader::Remote(Box::new(file)))
    }
}

async fn open_writer(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
) -> Result<TransferWriter, String> {
    if endpoint.kind == "local" {
        checked_local_path(path)?;
        let file = tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .await
            .map_err(|e| format!("创建目标文件失败: {e}: {path}"))?;
        Ok(TransferWriter::Local(file))
    } else {
        let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
        let file = sftp
            .create(path)
            .await
            .map_err(|e| format!("创建远端目标文件失败: {e}: {path}"))?;
        Ok(TransferWriter::Remote(Box::new(file)))
    }
}

#[allow(clippy::too_many_arguments)]
async fn wait_decision(
    app: &AppHandle,
    transfer_id: &str,
    path: &str,
    src_size: u64,
    dst_size: u64,
    sticky: &Option<TransferDecisionKind>,
    decision_rx: &mut watch::Receiver<TransferDecision>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> Result<TransferDecisionKind, String> {
    if let Some(kind) = sticky {
        return Ok(*kind);
    }
    let conflict_id = NEXT_CONFLICT_ID.fetch_add(1, Ordering::Relaxed);
    let _ = app.emit(
        "dir-compare-transfer-conflict",
        DirCompareTransferConflict {
            transfer_id: transfer_id.to_string(),
            conflict_id,
            path: path.to_string(),
            src_size,
            dst_size,
        },
    );
    // 等待期间仍要响应取消：两路都检查，conflict_id 不匹配视为过期继续等。
    loop {
        tokio::select! {
            _ = decision_rx.changed() => {
                let decision = *decision_rx.borrow();
                if decision.conflict_id == conflict_id {
                    return Ok(decision.kind);
                }
            }
            _ = cancel_rx.changed(), if *cancel_rx.borrow() => {
                return Ok(TransferDecisionKind::Cancel);
            }
        }
    }
}

/// 任务主流程：开两端 SFTP（如需要）→ 逐文件流式复制 → 汇总完成事件。
async fn run_transfer(
    app: AppHandle,
    jobs: DirCompareRegistry,
    params: DirCompareTransferParams,
    mut cancel_rx: watch::Receiver<bool>,
    mut decision_rx: watch::Receiver<TransferDecision>,
) {
    let transfer_id = params.transfer_id.as_str();
    let registry = app.state::<SessionRegistry>();
    let source_sftp = match sftp_for(&registry, &params.source).await {
        Ok(sftp) => sftp,
        Err(message) => {
            emit_error(&app, transfer_id, &message);
            drop_task(&jobs, transfer_id);
            return;
        }
    };
    let target_sftp = match sftp_for(&registry, &params.target).await {
        Ok(sftp) => sftp,
        Err(message) => {
            emit_error(&app, transfer_id, &message);
            drop_task(&jobs, transfer_id);
            return;
        }
    };

    let mut files = 0u64;
    let mut bytes_total = 0u64;
    let mut skipped = 0u64;
    let mut sticky: Option<TransferDecisionKind> = None;
    let mut cancelled = false;
    let mut outcome: Result<(), String> = Ok(());

    for rel in &params.rel_paths {
        if *cancel_rx.borrow() {
            cancelled = true;
            break;
        }
        let src_path = match join_transfer_path(&params.source_root, rel) {
            Ok(path) => path,
            Err(message) => {
                outcome = Err(message);
                break;
            }
        };
        let dst_path = match join_transfer_path(&params.target_root, rel) {
            Ok(path) => path,
            Err(message) => {
                outcome = Err(message);
                break;
            }
        };
        let src_size = match stat_file(&params.source, source_sftp.as_ref(), &src_path).await {
            Ok(size) => size,
            Err(message) => {
                outcome = Err(message);
                break;
            }
        };
        let Some(total) = src_size else {
            skipped += 1;
            emit_progress(&app, transfer_id, rel, 0, 0, "skip", files);
            continue;
        };

        let dst_size = match stat_file(&params.target, target_sftp.as_ref(), &dst_path).await {
            Ok(size) => size,
            Err(message) => {
                outcome = Err(message);
                break;
            }
        };
        // 只有「目标已存在文件」才谈冲突；SkipAll 之后仍复制不冲突的文件。
        if dst_size.is_some() {
            let kind = match wait_decision(
                &app,
                transfer_id,
                &dst_path,
                total,
                dst_size.unwrap_or(0),
                &sticky,
                &mut decision_rx,
                &mut cancel_rx,
            )
            .await
            {
                Ok(kind) => kind,
                Err(message) => {
                    outcome = Err(message);
                    break;
                }
            };
            match kind {
                TransferDecisionKind::Skip | TransferDecisionKind::SkipAll => {
                    if kind == TransferDecisionKind::SkipAll {
                        sticky = Some(TransferDecisionKind::SkipAll);
                    }
                    skipped += 1;
                    emit_progress(&app, transfer_id, rel, 0, 0, "skip", files);
                    continue;
                }
                TransferDecisionKind::Cancel => {
                    cancelled = true;
                    break;
                }
                TransferDecisionKind::OverwriteAll => {
                    sticky = Some(TransferDecisionKind::OverwriteAll);
                }
                TransferDecisionKind::Overwrite => {}
            }
        }

        if let Err(message) = ensure_parent(&params.target, target_sftp.as_ref(), &dst_path).await {
            outcome = Err(message);
            break;
        }
        let mut reader = match open_reader(&params.source, source_sftp.as_ref(), &src_path).await {
            Ok(reader) => reader,
            Err(message) => {
                outcome = Err(message);
                break;
            }
        };
        let mut writer = match open_writer(&params.target, target_sftp.as_ref(), &dst_path).await {
            Ok(writer) => writer,
            Err(message) => {
                reader.close().await;
                outcome = Err(message);
                break;
            }
        };

        let mut buf = vec![0u8; COPY_CHUNK];
        let mut sent = 0u64;
        let mut pending = 0u64;
        let mut last_emit = Instant::now();
        let mut file_cancelled = false;
        loop {
            tokio::select! {
                _ = cancel_rx.changed(), if *cancel_rx.borrow() => {
                    file_cancelled = true;
                    break;
                }
                read = reader.read(&mut buf) => {
                    let read = match read {
                        Ok(read) => read,
                        Err(err) => {
                            outcome = Err(format!("读取源文件失败: {err}: {src_path}"));
                            break;
                        }
                    };
                    if read == 0 { break; }
                    if let Err(err) = writer.write_all(&buf[..read]).await {
                        outcome = Err(format!("写入目标文件失败: {err}: {dst_path}"));
                        break;
                    }
                    sent += read as u64;
                    pending += read as u64;
                    if pending >= PROGRESS_BYTES || last_emit.elapsed() >= PROGRESS_INTERVAL {
                        emit_progress(&app, transfer_id, rel, sent, total, "file", files);
                        pending = 0;
                        last_emit = Instant::now();
                    }
                }
            }
        }
        if let Err(err) = writer.close().await {
            if outcome.is_ok() {
                outcome = Err(format!("关闭目标文件失败: {err}: {dst_path}"));
            }
        }
        reader.close().await;
        if file_cancelled {
            cancelled = true;
            break;
        }
        if outcome.is_err() {
            break;
        }
        files += 1;
        bytes_total += sent;
        emit_progress(&app, transfer_id, rel, sent, total, "done", files);
    }

    if let Some(sftp) = source_sftp {
        let _ = sftp.close().await;
    }
    if let Some(sftp) = target_sftp {
        let _ = sftp.close().await;
    }

    if let Err(message) = outcome {
        emit_error(&app, transfer_id, &message);
    } else {
        let _ = app.emit(
            "dir-compare-transfer-done",
            DirCompareTransferDone {
                transfer_id: transfer_id.to_string(),
                cancelled,
                files,
                bytes: bytes_total,
                skipped,
            },
        );
    }
    drop_task(&jobs, transfer_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_transfer_path_rejects_unsafe_relative_paths() {
        assert_eq!(
            join_transfer_path("C:/base", "sub/a.txt").unwrap(),
            "C:/base/sub/a.txt"
        );
        assert!(join_transfer_path("C:/base", "../secret").is_err());
        assert!(join_transfer_path("C:/base", "/abs").is_err());
        assert!(join_transfer_path("C:/base", "a\\b").is_err());
        assert!(join_transfer_path("C:/base", "").is_err());
    }

    #[test]
    fn decision_parse_rejects_unknown() {
        assert_eq!(
            TransferDecisionKind::parse("overwrite_all").unwrap(),
            TransferDecisionKind::OverwriteAll
        );
        assert!(TransferDecisionKind::parse("whatever").is_err());
    }
}
