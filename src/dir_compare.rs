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
use std::collections::{HashMap, HashSet};
use std::io;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{watch, Mutex as TokioMutex};

use crate::session::SessionRegistry;
use crate::sftp::open_sftp_for_transfer;

/// 单任务内的并行 worker 数：多文件传输时隐藏 stat/open/close 的往返延迟。
/// 取 4 是在「小文件批量收益」与「远端连接/内存压力」之间的折中；冲突弹窗由全局
/// 决策锁串行化，因此并发不影响用户一次只处理一个冲突的体验。
const TRANSFER_WORKERS: usize = 4;
/// 传输分块大小：256KB，与 `open_sftp_for_transfer` 的 256KB 首选写包对齐——
/// 一次读满即一个 SFTP WRITE 包，避免读块与写包大小错配导致的二次拆包。
/// 缓冲由每个 worker 分配一次后跨文件循环复用。
const COPY_CHUNK: usize = 256 * 1024;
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
/// 目录递归展开上限（文件 + 目录总数）：防止病态目录树耗尽内存、拖垮 WebView。
const MAX_EXPANDED_ENTRIES: usize = 20_000;
/// Windows DOS 隐藏属性位，与 `local_fs` 的隐藏判定保持一致。
#[cfg(windows)]
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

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
/// 普通文件与目录分开传：后端只递归展开目录，文件沿用既有的单文件流式复制；
/// 所有条目共用一个 transferId，进度/完成事件按该 id 归组。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareTransferParams {
    pub transfer_id: String,
    pub source: DirCompareEndpoint,
    pub source_root: String,
    pub target: DirCompareEndpoint,
    pub target_root: String,
    /// 选中的普通文件相对路径。
    pub rel_paths: Vec<String>,
    /// 选中的目录相对路径：后端递归展开，前端不逐层列举、不回传文件清单。
    #[serde(default)]
    pub dir_paths: Vec<String>,
    /// 源侧「显示隐藏文件」开关：关闭时递归跳过隐藏条目，与浏览列表保持一致。
    #[serde(default)]
    pub include_hidden: bool,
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
    let selection_count = params.rel_paths.len() + params.dir_paths.len();
    if selection_count == 0 || selection_count > 5000 {
        return Err("invalid selection".into());
    }
    // 在 handler 内就把越界相对路径挡掉，避免任务起来后才发 error 事件。
    for rel in params.rel_paths.iter().chain(params.dir_paths.iter()) {
        join_transfer_path(&params.source_root, rel).map_err(|_| format!("非法相对路径: {rel}"))?;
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

/// 推送任务完成事件；目录展开阶段的中止与正常结束共用此出口，保证前端只收一次 done。
fn emit_done(
    app: &AppHandle,
    transfer_id: &str,
    cancelled: bool,
    files: u64,
    bytes: u64,
    skipped: u64,
) {
    let _ = app.emit(
        "dir-compare-transfer-done",
        DirCompareTransferDone {
            transfer_id: transfer_id.to_string(),
            cancelled,
            files,
            bytes,
            skipped,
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

// ===== 目录递归展开 =====

/// 递归展开结果：`files` 交给并行传输，`dirs` 在目标端显式创建（含空目录）。
struct ExpandedPaths {
    files: Vec<String>,
    dirs: Vec<String>,
    /// 已收集的相对路径，避免目录与文件重叠时重复传输。
    seen: HashSet<String>,
}

impl ExpandedPaths {
    fn new() -> Self {
        Self {
            files: Vec::new(),
            dirs: Vec::new(),
            seen: HashSet::new(),
        }
    }

    /// 收一条相对路径，重复项直接忽略；超过展开上限即报错，防止病态目录树拖垮传输。
    fn push(&mut self, rel: String, is_dir: bool) -> Result<(), String> {
        if !self.seen.insert(rel.clone()) {
            return Ok(());
        }
        if self.seen.len() > MAX_EXPANDED_ENTRIES {
            return Err(format!("目录展开条目数超过上限 {MAX_EXPANDED_ENTRIES}"));
        }
        if is_dir {
            self.dirs.push(rel);
        } else {
            self.files.push(rel);
        }
        Ok(())
    }
}

/// 单条目录条目的最小信息，本地与远端列目录统一成这个形状供递归使用。
struct ListedEntry {
    name: String,
    is_dir: bool,
    is_symlink: bool,
    hidden: bool,
}

/// 隐藏判定：与 `local_fs` / `sftp` 的列目录规则一致——`.` 开头一律隐藏；
/// Windows 本机额外取 DOS 隐藏属性位，远端 SFTP 协议只透出名字规则。
fn entry_is_hidden(name: &str, meta: Option<&std::fs::Metadata>) -> bool {
    #[cfg(windows)]
    let dos_hidden = meta.is_some_and(|m| m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0);
    #[cfg(not(windows))]
    let dos_hidden = {
        let _ = meta;
        false
    };
    dos_hidden || name.starts_with('.')
}

/// 列出某一级目录的直接子项。本机走 tokio 异步 IO，远端复用已开的 SFTP channel。
/// 远端 `read_dir` 已自动跳过 `.` / `..`，本机再显式挡一次异常文件系统条目。
async fn list_dir_entries(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
) -> Result<Vec<ListedEntry>, String> {
    if endpoint.kind == "local" {
        checked_local_path(path)?;
        let mut rd = tokio::fs::read_dir(path)
            .await
            .map_err(|e| format!("读取目录失败: {e}: {path}"))?;
        let mut out = Vec::new();
        while let Some(item) = rd
            .next_entry()
            .await
            .map_err(|e| format!("遍历目录失败: {e}: {path}"))?
        {
            let name = item.file_name().to_string_lossy().into_owned();
            if name == "." || name == ".." {
                continue;
            }
            // tokio 的 metadata 不跟随软链，正好用来识别需要跳过的链接项。
            let meta = item.metadata().await.ok();
            out.push(ListedEntry {
                is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                is_symlink: meta.as_ref().is_some_and(|m| m.file_type().is_symlink()),
                hidden: entry_is_hidden(&name, meta.as_ref()),
                name,
            });
        }
        return Ok(out);
    }
    let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
    let dir = sftp
        .read_dir(path)
        .await
        .map_err(|e| format!("读取远端目录失败: {e}: {path}"))?;
    Ok(dir
        .into_iter()
        .map(|entry| {
            let name = entry.file_name();
            let file_type = entry.file_type();
            ListedEntry {
                is_dir: file_type.is_dir(),
                is_symlink: file_type.is_symlink(),
                hidden: name.starts_with('.'),
                name,
            }
        })
        .collect())
}

/// 判定顶层选中路径是否为「真实目录」；软链目录整体跳过，避免成环与越界读取。
/// 用 LSTAT 而非 STAT：STAT 会跟随软链，把链接指向的目录误判为普通目录。
async fn is_real_dir(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
) -> Result<bool, String> {
    if endpoint.kind == "local" {
        checked_local_path(path)?;
        let meta = tokio::fs::symlink_metadata(path)
            .await
            .map_err(|e| format!("读取目录属性失败: {e}: {path}"))?;
        return Ok(meta.is_dir() && !meta.file_type().is_symlink());
    }
    let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
    let meta = sftp
        .symlink_metadata(path)
        .await
        .map_err(|e| format!("读取远端目录属性失败: {e}: {path}"))?;
    Ok(meta.file_type().is_dir() && !meta.file_type().is_symlink())
}

/// 递归展开选中的目录：栈式前序遍历，文件与子目录分别收集。
///
/// 软链项（含顶层目录）一律跳过，避免成环或跟随链接越界；`include_hidden=false` 时跳过
/// 隐藏项，与源侧「显示隐藏文件」关闭时的列表一致。每到一级目录检查一次取消信号，
/// 中途取消返回 `None`，已收集的路径不会落盘。
async fn expand_dirs(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    root: &str,
    dir_paths: &[String],
    include_hidden: bool,
    cancel_rx: &watch::Receiver<bool>,
) -> Result<Option<ExpandedPaths>, String> {
    let mut out = ExpandedPaths::new();
    for rel in dir_paths {
        if *cancel_rx.borrow() {
            return Ok(None);
        }
        let full = join_transfer_path(root, rel)?;
        if !is_real_dir(endpoint, sftp, &full).await? {
            continue;
        }
        out.push(rel.clone(), true)?;
        // 父目录先入集合、子目录随后，目标端建目录时天然有序。
        let mut stack = vec![(rel.clone(), full)];
        while let Some((dir_rel, dir_full)) = stack.pop() {
            if *cancel_rx.borrow() {
                return Ok(None);
            }
            for entry in list_dir_entries(endpoint, sftp, &dir_full).await? {
                if entry.is_symlink || (!include_hidden && entry.hidden) {
                    continue;
                }
                let child_rel = if dir_rel.is_empty() {
                    entry.name
                } else {
                    format!("{dir_rel}/{}", entry.name)
                };
                if entry.is_dir {
                    out.push(child_rel.clone(), true)?;
                    let child_full = join_transfer_path(root, &child_rel)?;
                    stack.push((child_rel, child_full));
                } else {
                    out.push(child_rel, false)?;
                }
            }
        }
    }
    Ok(Some(out))
}

/// 关闭两端 SFTP channel：正常完成与展开/建目录阶段的提前退出都走这里。
async fn close_sftp_pair(source: Option<&Arc<SftpSession>>, target: Option<&Arc<SftpSession>>) {
    if let Some(sftp) = source {
        let _ = sftp.close().await;
    }
    if let Some(sftp) = target {
        let _ = sftp.close().await;
    }
}

/// 展开/建目录阶段出错：关连接、上报 error、摘除任务登记。
async fn fail_setup(
    app: &AppHandle,
    jobs: &DirCompareRegistry,
    transfer_id: &str,
    message: &str,
    source: Option<&Arc<SftpSession>>,
    target: Option<&Arc<SftpSession>>,
) {
    close_sftp_pair(source, target).await;
    emit_error(app, transfer_id, message);
    drop_task(jobs, transfer_id);
}

/// 展开/建目录阶段被取消：关连接、按 0 文件发 done(cancelled)、摘除任务登记。
async fn cancel_setup(
    app: &AppHandle,
    jobs: &DirCompareRegistry,
    transfer_id: &str,
    source: Option<&Arc<SftpSession>>,
    target: Option<&Arc<SftpSession>>,
) {
    close_sftp_pair(source, target).await;
    emit_done(app, transfer_id, true, 0, 0, 0);
    drop_task(jobs, transfer_id);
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

/// 确保 `dir` 本身及其所有祖先存在。本机用 `create_dir_all`；远端 SFTP 无 mkdir -p，
/// 逐级 metadata + create_dir。递归复制用它创建空目录，文件传输用它创建父目录。
///
/// `known_dirs` 记录本次传输中已经确认存在的远端目录：同一目录下批量复制时，后续文件
/// 不再对每一级重复 metadata，省去每个文件 1~N 次往返。并行 worker 共享该集合，
/// 重复确认与创建都是幂等的（见下方 create_dir 失败后的复查）。
async fn ensure_dir(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    dir: &str,
    known_dirs: &StdMutex<HashSet<String>>,
) -> Result<(), String> {
    if endpoint.kind == "local" {
        checked_local_path(dir)?;
        return tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| format!("创建本地目录失败: {e}: {dir}"));
    }
    let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
    let mut current = String::new();
    for segment in dir.split('/').filter(|s| !s.is_empty()) {
        current.push('/');
        current.push_str(segment);
        // 缓存命中即跳过 metadata：锁只覆盖一次查询，不跨越 await。
        let known = known_dirs
            .lock()
            .map(|dirs| dirs.contains(&current))
            .unwrap_or(false);
        if known {
            continue;
        }
        if matches!(sftp.metadata(&current).await, Ok(m) if m.file_type().is_dir()) {
            // 冷路径：每个远端目录只入集合一次，clone 小字符串可接受。
            if let Ok(mut dirs) = known_dirs.lock() {
                dirs.insert(current.clone());
            }
            continue;
        }
        // 并行 worker 可能同时创建同一父目录：失败后复查，已被别的 worker 建好就继续。
        if let Err(err) = sftp.create_dir(&current).await {
            if !matches!(sftp.metadata(&current).await, Ok(m) if m.file_type().is_dir()) {
                return Err(format!("创建远端目录失败: {err}: {current}"));
            }
        }
        if let Ok(mut dirs) = known_dirs.lock() {
            dirs.insert(current.clone());
        }
    }
    Ok(())
}

/// 为文件确保目标父目录存在：算出父路径后委托 `ensure_dir`。
async fn ensure_parent(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
    known_dirs: &StdMutex<HashSet<String>>,
) -> Result<(), String> {
    let parent = path
        .rsplit_once('/')
        .map(|(p, _)| if p.is_empty() { "/" } else { p })
        .unwrap_or("/");
    ensure_dir(endpoint, sftp, parent, known_dirs).await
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

/// 冲突决策的共享状态：`sticky` 记住「全部覆盖/全部跳过」，避免每个冲突都打断用户；
/// `decision_rx` 只在持有 `TransferShared::decision` 锁时访问，保证同时只有一个文件在等决策。
struct DecisionState {
    sticky: Option<TransferDecisionKind>,
    decision_rx: watch::Receiver<TransferDecision>,
}

/// 并行传输的共享上下文。
///
/// - `next` 用原子下标动态分工：worker 取下一个索引即用即走，无需锁队列，天然负载均衡。
/// - `abort_tx` 由取消或任一文件的致命错误置位；其余 worker 在下一个块边界停下，
///   已写入的文件不回滚（与原串行实现的取消语义一致）。
/// - 计数器用原子累加，进度事件的 `files` 字段表示已完成文件数，语义与串行版一致。
struct TransferShared {
    app: AppHandle,
    transfer_id: String,
    source: DirCompareEndpoint,
    source_root: String,
    target: DirCompareEndpoint,
    target_root: String,
    source_sftp: Option<Arc<SftpSession>>,
    target_sftp: Option<Arc<SftpSession>>,
    rel_paths: Vec<String>,
    next: AtomicUsize,
    decision: TokioMutex<DecisionState>,
    /// 已确认存在的远端父目录集合，跨 worker 共享，避免同目录多文件重复 metadata。
    known_dirs: StdMutex<HashSet<String>>,
    abort_tx: watch::Sender<bool>,
    files: AtomicU64,
    bytes: AtomicU64,
    skipped: AtomicU64,
    /// 是否因用户取消 / 冲突决策取消而中止，用于 done 事件的 cancelled 字段。
    /// 与 `abort_tx` 区分：错误中止不发 done，不能计入 cancelled。
    cancelled: AtomicBool,
    /// 首个致命错误：并行 worker 可能同时失败，只上报第一个，避免多个 error 事件。
    first_error: StdMutex<Option<String>>,
}

impl TransferShared {
    /// 请求所有 worker 中止（幂等）：用户取消、冲突决策取消或任一文件出错时调用。
    fn request_abort(&self) {
        self.abort_tx.send_replace(true);
    }
}

/// 单文件处理结果。`Cancelled` 与致命错误分开，便于任务结束时决定发 done 还是 error。
enum FileOutcome {
    Done,
    Skipped,
    Cancelled,
}

/// 等待一次冲突决策；取消与全局中止都映射为 `Cancel`。
///
/// 调用方须持有 `DecisionState` 的 tokio 互斥锁：函数内部 emit 冲突事件后等待前端
/// `dir_compare_transfer_resolve`，持锁期间不阻塞其它工作线程（tokio 锁的 guard 可跨 await）。
#[allow(clippy::too_many_arguments)] // 决策所需上下文（路径、两端大小、三组共享状态）拆结构体只会增加调用噪音
async fn wait_decision(
    app: &AppHandle,
    transfer_id: &str,
    path: &str,
    src_size: u64,
    dst_size: u64,
    state: &mut DecisionState,
    cancel_rx: &mut watch::Receiver<bool>,
    abort_rx: &mut watch::Receiver<bool>,
) -> TransferDecisionKind {
    if let Some(kind) = state.sticky {
        return kind;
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
    // 三路都检查：conflict_id 不匹配的决策视为过期继续等；取消/中止立即退出等待。
    loop {
        tokio::select! {
            _ = state.decision_rx.changed() => {
                let decision = *state.decision_rx.borrow();
                if decision.conflict_id == conflict_id {
                    return decision.kind;
                }
            }
            _ = cancel_rx.changed(), if *cancel_rx.borrow() => {
                return TransferDecisionKind::Cancel;
            }
            _ = abort_rx.changed(), if *abort_rx.borrow() => {
                return TransferDecisionKind::Cancel;
            }
        }
    }
}

/// 复制单个文件：`stat → 冲突决策 → 建父目录 → 流式读写 → 关闭`。
///
/// 所有错误以 `Err` 返回，由 worker 记录首个错误并广播中止；取消与冲突取消统一返回
/// `FileOutcome::Cancelled`，不视为错误。进度事件沿用串行版的字段语义：`files` 是已完成数。
async fn transfer_one(
    shared: &Arc<TransferShared>,
    rel: &str,
    buf: &mut [u8],
    cancel_rx: &mut watch::Receiver<bool>,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<FileOutcome, String> {
    let app = &shared.app;
    let transfer_id = shared.transfer_id.as_str();

    if *cancel_rx.borrow() || *abort_rx.borrow() {
        return Ok(FileOutcome::Cancelled);
    }

    let src_path = join_transfer_path(&shared.source_root, rel)?;
    let dst_path = join_transfer_path(&shared.target_root, rel)?;

    // 源 stat、目标 stat、建目标父目录三者互不依赖：并发发起，每文件省 1~2 个 RTT。
    // 父目录可能被提前建好（即使随后跳过该文件），但建目录幂等、命中缓存后几乎零成本，
    // 空目录无可观察副作用；跳过分支会显式忽略其结果，维持原串行版「跳过即不报错」的语义。
    let (src_size, dst_size, parent_result) = tokio::join!(
        stat_file(&shared.source, shared.source_sftp.as_deref(), &src_path),
        stat_file(&shared.target, shared.target_sftp.as_deref(), &dst_path),
        ensure_parent(
            &shared.target,
            shared.target_sftp.as_deref(),
            &dst_path,
            &shared.known_dirs,
        ),
    );

    let Some(total) = src_size? else {
        let _ = parent_result;
        shared.skipped.fetch_add(1, Ordering::Relaxed);
        emit_progress(
            app,
            transfer_id,
            rel,
            0,
            0,
            "skip",
            shared.files.load(Ordering::Relaxed),
        );
        return Ok(FileOutcome::Skipped);
    };
    let dst_size = dst_size?;

    // 只有「目标已存在文件」才谈冲突；SkipAll 之后仍复制不冲突的文件。
    if dst_size.is_some() {
        // 持锁覆盖「读 sticky → emit 冲突 → 等决策 → 写 sticky」全过程，避免两个 worker
        // 同时弹窗，也保证 sticky 决策对所有后续文件立即生效。tokio 锁的 guard 可跨 await。
        let kind = {
            let mut state = shared.decision.lock().await;
            wait_decision(
                app,
                transfer_id,
                &dst_path,
                total,
                dst_size.unwrap_or(0),
                &mut state,
                cancel_rx,
                abort_rx,
            )
            .await
        };
        match kind {
            TransferDecisionKind::Skip | TransferDecisionKind::SkipAll => {
                if kind == TransferDecisionKind::SkipAll {
                    shared.decision.lock().await.sticky = Some(TransferDecisionKind::SkipAll);
                }
                shared.skipped.fetch_add(1, Ordering::Relaxed);
                emit_progress(
                    app,
                    transfer_id,
                    rel,
                    0,
                    0,
                    "skip",
                    shared.files.load(Ordering::Relaxed),
                );
                return Ok(FileOutcome::Skipped);
            }
            TransferDecisionKind::Cancel => return Ok(FileOutcome::Cancelled),
            TransferDecisionKind::OverwriteAll => {
                shared.decision.lock().await.sticky = Some(TransferDecisionKind::OverwriteAll);
            }
            TransferDecisionKind::Overwrite => {}
        }
    }

    // 走到这里说明确实要复制，此时才让并发建目录的结果生效。
    parent_result?;
    let mut reader = open_reader(&shared.source, shared.source_sftp.as_deref(), &src_path).await?;
    let mut writer =
        match open_writer(&shared.target, shared.target_sftp.as_deref(), &dst_path).await {
            Ok(writer) => writer,
            Err(message) => {
                reader.close().await;
                return Err(message);
            }
        };

    let mut sent = 0u64;
    let mut pending = 0u64;
    let mut last_emit = Instant::now();
    let mut file_cancelled = false;
    let mut outcome: Result<(), String> = Ok(());
    loop {
        tokio::select! {
            _ = cancel_rx.changed(), if *cancel_rx.borrow() => {
                file_cancelled = true;
                break;
            }
            _ = abort_rx.changed(), if *abort_rx.borrow() => {
                file_cancelled = true;
                break;
            }
            read = reader.read(&mut buf[..]) => {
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
                    emit_progress(
                        app,
                        transfer_id,
                        rel,
                        sent,
                        total,
                        "file",
                        shared.files.load(Ordering::Relaxed),
                    );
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
        return Ok(FileOutcome::Cancelled);
    }
    outcome?;

    let completed = shared.files.fetch_add(1, Ordering::Relaxed) + 1;
    shared.bytes.fetch_add(sent, Ordering::Relaxed);
    emit_progress(app, transfer_id, rel, sent, total, "done", completed);
    Ok(FileOutcome::Done)
}

/// 并行 worker：从共享下标领取文件，直到队列取尽或收到中止。
/// 每个 worker 持有独立的取消/中止 receiver，watch 是广播语义，所有副本都会被唤醒。
async fn transfer_worker(
    shared: Arc<TransferShared>,
    mut cancel_rx: watch::Receiver<bool>,
    mut abort_rx: watch::Receiver<bool>,
) {
    // 每 worker 分配一次缓冲，跨文件循环复用，避免每个文件重复分配 256KB。
    let mut buf = vec![0u8; COPY_CHUNK];
    loop {
        let idx = shared.next.fetch_add(1, Ordering::Relaxed);
        let Some(rel) = shared.rel_paths.get(idx) else {
            break;
        };
        match transfer_one(&shared, rel, &mut buf, &mut cancel_rx, &mut abort_rx).await {
            Ok(FileOutcome::Done) | Ok(FileOutcome::Skipped) => {}
            Ok(FileOutcome::Cancelled) => {
                shared.cancelled.store(true, Ordering::Relaxed);
                shared.request_abort();
            }
            Err(message) => {
                // 首个错误胜出：其它 worker 可能同时失败，避免多条 error 事件。
                if let Ok(mut first) = shared.first_error.lock() {
                    if first.is_none() {
                        *first = Some(message);
                    }
                }
                shared.request_abort();
            }
        }
        // 用户取消在 worker 取任务前就置位时不会经过 Cancelled 分支，这里补记 cancelled。
        if *cancel_rx.borrow() {
            shared.cancelled.store(true, Ordering::Relaxed);
        }
        if *cancel_rx.borrow() || *abort_rx.borrow() {
            break;
        }
    }
}

/// 任务主流程：开两端 SFTP（如需要）→ 后端递归展开目录 → 建目标目录树 → 有界并行逐文件流式复制。
///
/// 目录清单与文件字节全程留在后端，前端只收进度/冲突/完成事件。并行度固定为
/// `TRANSFER_WORKERS`，冲突弹窗由决策锁串行化；用户取消或任一文件失败都会通过
/// `abort` watch 广播，让其余 worker 在下一个块边界停下。
async fn run_transfer(
    app: AppHandle,
    jobs: DirCompareRegistry,
    params: DirCompareTransferParams,
    cancel_rx: watch::Receiver<bool>,
    decision_rx: watch::Receiver<TransferDecision>,
) {
    let transfer_id = params.transfer_id.clone();
    let registry = app.state::<SessionRegistry>();
    let source_sftp = match sftp_for(&registry, &params.source).await {
        Ok(sftp) => sftp.map(Arc::new),
        Err(message) => {
            emit_error(&app, &transfer_id, &message);
            drop_task(&jobs, &transfer_id);
            return;
        }
    };
    let target_sftp = match sftp_for(&registry, &params.target).await {
        Ok(sftp) => sftp.map(Arc::new),
        Err(message) => {
            emit_error(&app, &transfer_id, &message);
            drop_task(&jobs, &transfer_id);
            return;
        }
    };

    let known_dirs = StdMutex::new(HashSet::new());
    let mut expanded = match expand_dirs(
        &params.source,
        source_sftp.as_deref(),
        &params.source_root,
        &params.dir_paths,
        params.include_hidden,
        &cancel_rx,
    )
    .await
    {
        Ok(Some(expanded)) => expanded,
        Ok(None) => {
            cancel_setup(
                &app,
                &jobs,
                &transfer_id,
                source_sftp.as_ref(),
                target_sftp.as_ref(),
            )
            .await;
            return;
        }
        Err(message) => {
            fail_setup(
                &app,
                &jobs,
                &transfer_id,
                &message,
                source_sftp.as_ref(),
                target_sftp.as_ref(),
            )
            .await;
            return;
        }
    };
    // 顶层选中的普通文件不额外 stat（沿用 transfer_one 的源 stat），直接并入展开结果。
    for rel in &params.rel_paths {
        if let Err(message) = join_transfer_path(&params.source_root, rel) {
            fail_setup(
                &app,
                &jobs,
                &transfer_id,
                &message,
                source_sftp.as_ref(),
                target_sftp.as_ref(),
            )
            .await;
            return;
        }
        if let Err(message) = expanded.push(rel.clone(), false) {
            fail_setup(
                &app,
                &jobs,
                &transfer_id,
                &message,
                source_sftp.as_ref(),
                target_sftp.as_ref(),
            )
            .await;
            return;
        }
    }
    // 先建目标目录树（含空目录）：ensure_dir 会补齐所有祖先且幂等；后续文件传输
    // 用 ensure_parent 走同一份 known_dirs 缓存，几乎不增加远端往返。
    for dir in &expanded.dirs {
        if *cancel_rx.borrow() {
            cancel_setup(
                &app,
                &jobs,
                &transfer_id,
                source_sftp.as_ref(),
                target_sftp.as_ref(),
            )
            .await;
            return;
        }
        let dst_dir = match join_transfer_path(&params.target_root, dir) {
            Ok(path) => path,
            Err(message) => {
                fail_setup(
                    &app,
                    &jobs,
                    &transfer_id,
                    &message,
                    source_sftp.as_ref(),
                    target_sftp.as_ref(),
                )
                .await;
                return;
            }
        };
        if let Err(message) = ensure_dir(
            &params.target,
            target_sftp.as_deref(),
            &dst_dir,
            &known_dirs,
        )
        .await
        {
            fail_setup(
                &app,
                &jobs,
                &transfer_id,
                &message,
                source_sftp.as_ref(),
                target_sftp.as_ref(),
            )
            .await;
            return;
        }
    }

    let (abort_tx, abort_rx) = watch::channel(false);
    let shared = Arc::new(TransferShared {
        app: app.clone(),
        transfer_id,
        source: params.source,
        source_root: params.source_root,
        target: params.target,
        target_root: params.target_root,
        source_sftp,
        target_sftp,
        rel_paths: expanded.files,
        next: AtomicUsize::new(0),
        decision: TokioMutex::new(DecisionState {
            sticky: None,
            decision_rx,
        }),
        known_dirs,
        abort_tx,
        files: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        skipped: AtomicU64::new(0),
        cancelled: AtomicBool::new(false),
        first_error: StdMutex::new(None),
    });

    let worker_count = TRANSFER_WORKERS.min(shared.rel_paths.len());
    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        handles.push(tauri::async_runtime::spawn(transfer_worker(
            Arc::clone(&shared),
            cancel_rx.clone(),
            abort_rx.clone(),
        )));
    }
    for handle in handles {
        if handle.await.is_err() {
            if let Ok(mut first) = shared.first_error.lock() {
                if first.is_none() {
                    *first = Some("目录传输工作线程异常终止（内部错误）".to_string());
                }
            }
            shared.request_abort();
        }
    }

    close_sftp_pair(shared.source_sftp.as_ref(), shared.target_sftp.as_ref()).await;

    let transfer_id = shared.transfer_id.as_str();
    let first_error = shared
        .first_error
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some(message) = first_error {
        emit_error(&app, transfer_id, &message);
    } else {
        emit_done(
            &app,
            transfer_id,
            shared.cancelled.load(Ordering::Relaxed),
            shared.files.load(Ordering::Relaxed),
            shared.bytes.load(Ordering::Relaxed),
            shared.skipped.load(Ordering::Relaxed),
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

    #[test]
    fn entry_is_hidden_uses_dot_name() {
        assert!(entry_is_hidden(".gitignore", None));
        assert!(!entry_is_hidden("notes.txt", None));
    }

    #[test]
    fn expanded_paths_dedupes_by_relative_path() {
        let mut out = ExpandedPaths::new();
        out.push("a.txt".into(), false).unwrap();
        out.push("a.txt".into(), false).unwrap();
        assert_eq!(out.files.len(), 1);
        assert!(out.dirs.is_empty());
    }

    #[test]
    fn expanded_paths_rejects_overflow() {
        let mut out = ExpandedPaths::new();
        for i in 0..MAX_EXPANDED_ENTRIES {
            out.push(format!("dir/{i}.txt"), false).unwrap();
        }
        assert!(out.push("overflow.txt".into(), false).is_err());
    }
}
