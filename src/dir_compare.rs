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
use std::path::{Component, Path};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch, Mutex as TokioMutex};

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
/// 传输任务队列容量：展开器与 worker 之间用有界 channel 背压——目录再大也只有
/// 这么多条目驻留内存，不再依赖「条目总数上限」兜底。
const TRANSFER_QUEUE_CAPACITY: usize = 4096;
/// 软链跟随深度上限：目标端不能建链时按实体内容复制，指向目录的链接会递归进入目标目录，
/// 深度上限用于打断「链接成环」（如 `a -> .`），超过即计入跳过而不是无限展开。
const MAX_LINK_DEPTH: usize = 16;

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

/// 建链探测的临时名后缀：多个子标签可能同时对同一目录发起穿梭，
/// 用单调计数 + 进程 id 保证探测链接名不撞车。
static NEXT_PROBE_ID: AtomicU32 = AtomicU32::new(1);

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
///
/// 隐藏项没有开关：源侧「显示隐藏文件」只影响列表展示，穿梭一律原样带走。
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
}

/// 进度事件。total=0 表示当前文件大小未知；files 为已完成文件数。
///
/// `files` / `links` / `active` / `total_files` 描述整批任务的实时状态，前端据此显示
/// 「已完成 x/y · 进行中 n」；`moved` 是本次任务累计已写字节，用于按耗时折算速度
/// （`bytes` 只是当前这个文件的进度，4 路并行时不能用来算总速度）。
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareTransferProgress {
    pub transfer_id: String,
    pub path: String,
    pub bytes: u64,
    pub total: u64,
    /// `file`=传输中，`skip`=跳过，`copied`=单条目完成。
    /// 注意不要用 `done` 表示单条目完成——前端用它标记「整批任务结束」。
    pub phase: String,
    /// 按内容复制完成的文件数（不含软链）
    pub files: u64,
    /// 已重建的软链数
    pub links: u64,
    /// 当前处于传输中的条目数（并行 worker 的活跃数）
    pub active: u64,
    /// 本批任务的条目总数（展开后确定），0 表示尚未确定
    pub total_files: u64,
    /// 本批任务累计已写字节
    pub moved: u64,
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
    /// 按实体内容复制的文件数（不含软链）。
    pub files: u64,
    pub bytes: u64,
    /// 原样重建的软链数：前端把它与 `files` 分开提示，避免「复制 N 个文件」掩盖链接条目。
    pub links: u64,
    /// 跳过条目数：含悬空/成环/超深链接、同名冲突跳过与无法读取的条目。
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
    links: u64,
    skipped: u64,
) {
    let _ = app.emit(
        "dir-compare-transfer-done",
        DirCompareTransferDone {
            transfer_id: transfer_id.to_string(),
            cancelled,
            files,
            bytes,
            links,
            skipped,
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

/// 待传输条目：普通文件按内容复制，软链按 `LinkSpec` 在目标端重建。
#[derive(Clone, Debug)]
struct TransferEntry {
    /// 相对源根的路径，同时决定目标端落点。
    rel: String,
    /// `Some` 表示该条目是软链，需要建链；`None` 表示按字节复制。
    link: Option<LinkSpec>,
}

impl TransferEntry {
    fn file(rel: String) -> Self {
        Self { rel, link: None }
    }

    fn link(rel: String, spec: LinkSpec) -> Self {
        Self {
            rel,
            link: Some(spec),
        }
    }
}

/// 传输队列里的一条任务：目录只建目录（含空目录），文件/软链走复制或建链。
///
/// 目录也走队列而不是在展开阶段同步创建：生产者不必为建目录阻塞，
/// 空目录也不会因为「没有文件顺带建父目录」而丢失。
enum TransferItem {
    Dir(String),
    File(TransferEntry),
}

/// 展开阶段的去重集合：同一相对路径只入队一次（顶层选中与父目录递归可能重叠）。
///
/// 不再限制条目总数：内存由「队列容量 + 去重集合」共同约束，队列有界即天然背压，
/// 大目录只会在传输过程中逐步流过，不会一次性堆在内存里。
struct Expansion {
    seen: HashSet<String>,
}

impl Expansion {
    fn new() -> Self {
        Self {
            seen: HashSet::new(),
        }
    }

    /// 记录一条相对路径；已存在返回 false，调用方跳过该条。
    fn mark_seen(&mut self, rel: &str) -> bool {
        self.seen.insert(rel.to_string())
    }
}

/// 单条目录条目的最小信息，本地与远端列目录统一成这个形状供递归使用。
///
/// 不再携带隐藏标记：隐藏项在穿梭里始终复制，「显示隐藏文件」只影响列表展示。
struct ListedEntry {
    name: String,
    is_dir: bool,
    is_symlink: bool,
}

/// 列出某一级目录的直接子项。本机走 tokio 异步 IO，远端复用已开的 SFTP channel。
/// 远端 `read_dir` 已自动跳过 `.` / `..`，本机再显式挡一次异常文件系统条目。
/// 列出一级目录条目；`Ok(None)` 表示等待期间被取消。
///
/// 远端 `read_dir` 在超大目录上需要多次 READDIR 往返，期间无法感知取消信号，
/// 因此这里用 `select!` 与取消竞争：取消时立刻放弃等待（在途请求随连接关闭结束），
/// 而不是等整棵目录列完才响应。
async fn list_dir_entries(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
    cancel_rx: &mut watch::Receiver<bool>,
) -> Result<Option<Vec<ListedEntry>>, String> {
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
            if *cancel_rx.borrow() {
                return Ok(None);
            }
            let name = item.file_name().to_string_lossy().into_owned();
            if name == "." || name == ".." {
                continue;
            }
            // tokio 的 metadata 不跟随软链，正好用来识别需要单独处理的链接项。
            let meta = item.metadata().await.ok();
            out.push(ListedEntry {
                is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                is_symlink: meta.as_ref().is_some_and(|m| m.file_type().is_symlink()),
                name,
            });
        }
        return Ok(Some(out));
    }
    let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
    let dir = tokio::select! {
        result = sftp.read_dir(path) => {
            result.map_err(|e| format!("读取远端目录失败: {e}: {path}"))?
        }
        _ = cancel_rx.changed() => return Ok(None),
    };
    Ok(Some(
        dir.into_iter()
            .map(|entry| {
                let name = entry.file_name();
                let file_type = entry.file_type();
                ListedEntry {
                    is_dir: file_type.is_dir(),
                    is_symlink: file_type.is_symlink(),
                    name,
                }
            })
            .collect(),
    ))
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

// ===== 软链处理 =====

/// 软链复制模式：由「两端端点类型 + 目标端探测结果」一次性决定，整批任务共用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkMode {
    /// 目标端能建链：软链按「同名同目标字符串」原样重建，不展开实体。
    Preserve,
    /// 目标端不能建链（跨平台或探测失败）：软链退化为复制其指向的实体内容。
    Follow,
}

/// 一条软链的静态描述。
#[derive(Clone, Debug, PartialEq, Eq)]
struct LinkSpec {
    /// 链接目标字符串，按原样写回目标端（相对路径仍相对链接所在目录）。
    target: String,
    /// 目标是否为目录：本机 Windows 建链要区分文件链与目录链。
    is_dir: bool,
}

/// 决定整批软链的处理方式。
///
/// 只有「两端同类（都本机或都远端）且目标端实测能建链」才保留链接。本机↔远端一律实体化：
/// 链接里的目标字符串在另一端很可能根本不存在（如 Windows 盘符路径、`/usr/...`），
/// 建链只会得到一个悬空链接，不如把内容带过去。
fn link_mode_for(
    source: &DirCompareEndpoint,
    target: &DirCompareEndpoint,
    target_supports_link: bool,
) -> LinkMode {
    if target_supports_link && source.kind == target.kind {
        LinkMode::Preserve
    } else {
        LinkMode::Follow
    }
}

/// 拼接目录全路径与子项名：内部展开统一用 `/` 分隔，Windows 的 Path 同样接受。
fn join_child(dir: &str, name: &str) -> String {
    format!("{}/{}", dir.trim_end_matches('/'), name)
}

/// 消解 `.` / `..`：纯字符串归一化（远端路径无法 canonicalize），保留前导 `/` 与 Windows 盘符。
fn normalize_path_components(path: &str) -> String {
    let mut prefix = String::new();
    let mut rest = path;
    if let Some(stripped) = rest.strip_prefix('/') {
        prefix.push('/');
        rest = stripped;
    } else if rest.len() >= 2 && rest.as_bytes()[1] == b':' {
        // `C:/...`：盘符保留原样，后面的分隔符归一成 `/`
        prefix.push_str(&rest[..2]);
        rest = &rest[2..];
        if let Some(stripped) = rest.strip_prefix('/') {
            prefix.push('/');
            rest = stripped;
        }
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            // 越出根的 `..` 直接丢弃：链接目标越界时按「指向根」处理，不 panic 也不报错
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("{prefix}{}", parts.join("/"))
}

/// 把软链的目标字符串解析成可直接访问的全路径：绝对路径直接归一化，相对路径相对链接
/// 所在目录拼接。远端路径没有 canonicalize，只能做字符串级归一化。
fn resolve_link_path(link_path: &str, target: &str) -> String {
    // Windows 的 read_link 可能给出反斜杠路径，统一成 `/` 后才好按层级归一
    let target = target.replace('\\', "/");
    let absolute = target.starts_with('/') || (target.len() >= 2 && target.as_bytes()[1] == b':');
    if absolute {
        return normalize_path_components(&target);
    }
    let parent = link_path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    if parent.is_empty() {
        return normalize_path_components(&target);
    }
    normalize_path_components(&format!("{parent}/{target}"))
}

/// 读一条软链：返回目标字符串与「指向目录」标记。
///
/// 非软链与悬空链接都返回 `None`（用 metadata 跟随链接来判定存活）：调用方会把它们按
/// 普通文件收集，悬空的那条在传输阶段自然计入跳过，不中断整批复制。
async fn read_link_spec(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
) -> Option<LinkSpec> {
    if endpoint.kind == "local" {
        checked_local_path(path).ok()?;
        let target = tokio::fs::read_link(path).await.ok()?;
        let is_dir = tokio::fs::metadata(path).await.ok()?.is_dir();
        return Some(LinkSpec {
            target: target.to_string_lossy().into_owned(),
            is_dir,
        });
    }
    let sftp = sftp?;
    let target = sftp.read_link(path).await.ok()?;
    let is_dir = sftp.metadata(path).await.ok()?.file_type().is_dir();
    Some(LinkSpec { target, is_dir })
}

/// 处理一条「不是真实目录」的条目时得出的动作。
struct LinkPlan {
    /// 要入队的任务：普通文件、软链，或「链接指向的实体目录」（此时同时带 descend）
    item: Option<TransferItem>,
    /// 需要继续遍历的实体目录：(相对路径, 全路径, 软链跟随深度)
    descend: Option<(String, String, usize)>,
    /// 是否计一次「跳过」（悬空链接、成环/超深链接、目标目录不可读）
    skipped: bool,
}

/// 规划一条「不是真实目录」的条目：可建链时保留链接；实体化时文件链按普通文件、
/// 目录链先建目录再展开链接目标。纯读取，入队与计数交给调用方。
async fn plan_link_entry(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    rel: &str,
    full: &str,
    mode: LinkMode,
    depth: usize,
) -> LinkPlan {
    let none = LinkPlan {
        item: None,
        descend: None,
        skipped: false,
    };
    let Some(spec) = read_link_spec(endpoint, sftp, full).await else {
        // 普通文件，或目标已不存在的悬空链接：按普通文件入队，后者在 stat 阶段计跳过
        return LinkPlan {
            item: Some(TransferItem::File(TransferEntry::file(rel.to_string()))),
            ..none
        };
    };
    if mode == LinkMode::Preserve {
        return LinkPlan {
            item: Some(TransferItem::File(TransferEntry::link(
                rel.to_string(),
                spec,
            ))),
            ..none
        };
    }
    if !spec.is_dir {
        // 文件链实体化：stat 与 open 都会跟随链接，直接按普通文件复制即可
        return LinkPlan {
            item: Some(TransferItem::File(TransferEntry::file(rel.to_string()))),
            ..none
        };
    }
    if depth >= MAX_LINK_DEPTH {
        // 链接链过深或成环（如 `loop -> .`）：到此为止，计入跳过
        return LinkPlan {
            skipped: true,
            ..none
        };
    }
    let target_full = resolve_link_path(full, &spec.target);
    if !is_real_dir(endpoint, sftp, &target_full)
        .await
        .unwrap_or(false)
    {
        // 目标目录不可访问（越权、中途被删）：计跳过而不是让整批失败
        return LinkPlan {
            skipped: true,
            ..none
        };
    }
    LinkPlan {
        item: Some(TransferItem::Dir(rel.to_string())),
        descend: Some((rel.to_string(), target_full, depth + 1)),
        skipped: false,
    }
}

/// 等待取消或中止信号（任一置位即返回），供队列满时的背压等待复用。
async fn wait_stop(cancel_rx: &mut watch::Receiver<bool>, abort_rx: &mut watch::Receiver<bool>) {
    if *cancel_rx.borrow() || *abort_rx.borrow() {
        return;
    }
    tokio::select! {
        _ = cancel_rx.changed() => {}
        _ = abort_rx.changed() => {}
    }
}

/// 向传输队列投递一条任务。队列满时等待（背压），取消或中止则放弃并返回 false。
async fn send_item(
    tx: &mpsc::Sender<TransferItem>,
    item: TransferItem,
    cancel_rx: &mut watch::Receiver<bool>,
    abort_rx: &mut watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        sent = tx.send(item) => sent.is_ok(),
        _ = wait_stop(cancel_rx, abort_rx) => false,
    }
}

/// 展开并投递条目：栈式前序遍历选中项，边遍历边把任务交给传输队列，不再先攒整份清单。
///
/// 隐藏项**始终**复制——源侧「显示隐藏文件」只影响列表展示。软链按 `mode` 处理：
/// `Preserve` 原样建链；`Follow` 退化为实体内容，指向目录的链接把目标当子树继续展开
/// （深度上限 `MAX_LINK_DEPTH` 打断成环）。返回 `Ok(false)` 表示被取消/中止。
/// 展开器上下文：只带上遍历源目录所需的信息与共享计数，
/// 与 `TransferShared` 解耦，便于单测直接构造（不需要 AppHandle）。
struct ProduceCtx<'a> {
    endpoint: &'a DirCompareEndpoint,
    sftp: Option<&'a SftpSession>,
    root: &'a str,
    /// 展开阶段判定为不可复制的条目数
    skipped: &'a AtomicU64,
    /// 已发现的文件/软链条目数（进度分母）
    discovered: &'a AtomicU64,
}

/// 展开并投递条目：栈式前序遍历选中项，边遍历边把任务交给传输队列，不再先攒整份清单。
///
/// 隐藏项**始终**复制——源侧「显示隐藏文件」只影响列表展示。软链按 `mode` 处理：
/// `Preserve` 原样建链；`Follow` 退化为实体内容，指向目录的链接把目标当子树继续展开
/// （深度上限 `MAX_LINK_DEPTH` 打断成环）。返回 `Ok(false)` 表示被取消/中止。
async fn produce_items(
    ctx: ProduceCtx<'_>,
    rel_paths: &[String],
    dir_paths: &[String],
    mode: LinkMode,
    tx: &mpsc::Sender<TransferItem>,
    cancel_rx: &mut watch::Receiver<bool>,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<bool, String> {
    let ProduceCtx {
        endpoint,
        sftp,
        root,
        skipped,
        discovered,
    } = ctx;
    let mut expansion = Expansion::new();
    // 待遍历目录栈：(相对路径前缀, 该目录的真实全路径, 软链跟随深度)
    let mut stack: Vec<(String, String, usize)> = Vec::new();

    // 顶层选中项统一分类：前端按 is_dir 分成两组，但软链目录会落在 rel_paths 里，
    // 这里按 LSTAT 重新判定，避免把链接目录当文件打开。
    for rel in dir_paths.iter().chain(rel_paths.iter()) {
        if *cancel_rx.borrow() || *abort_rx.borrow() {
            return Ok(false);
        }
        let full = join_transfer_path(root, rel)?;
        if is_real_dir(endpoint, sftp, &full).await.unwrap_or(false) {
            if expansion.mark_seen(rel)
                && !send_item(tx, TransferItem::Dir(rel.clone()), cancel_rx, abort_rx).await
            {
                return Ok(false);
            }
            stack.push((rel.clone(), full, 0));
            continue;
        }
        let plan = plan_link_entry(endpoint, sftp, rel, &full, mode, 0).await;
        if plan.skipped {
            skipped.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(item) = plan.item {
            if !expansion.mark_seen(rel) {
                continue;
            }
            discovered.fetch_add(1, Ordering::Relaxed);
            if !send_item(tx, item, cancel_rx, abort_rx).await {
                return Ok(false);
            }
        }
        if let Some(job) = plan.descend {
            stack.push(job);
        }
    }

    while let Some((dir_rel, dir_full, depth)) = stack.pop() {
        if *cancel_rx.borrow() || *abort_rx.borrow() {
            return Ok(false);
        }
        let Some(entries) = list_dir_entries(endpoint, sftp, &dir_full, cancel_rx).await? else {
            // 列目录期间被取消：直接结束生产，已投递的条目由 worker 处理完当前块后退出
            return Ok(false);
        };
        for entry in entries {
            let child_rel = format!("{dir_rel}/{}", entry.name);
            let child_full = join_child(&dir_full, &entry.name);
            if entry.is_symlink {
                let plan =
                    plan_link_entry(endpoint, sftp, &child_rel, &child_full, mode, depth).await;
                if plan.skipped {
                    skipped.fetch_add(1, Ordering::Relaxed);
                }
                if let Some(item) = plan.item {
                    if expansion.mark_seen(&child_rel) {
                        discovered.fetch_add(1, Ordering::Relaxed);
                        if !send_item(tx, item, cancel_rx, abort_rx).await {
                            return Ok(false);
                        }
                    }
                }
                if let Some(job) = plan.descend {
                    stack.push(job);
                }
                continue;
            }
            if entry.is_dir {
                // 目录先入队（含空目录），子项随后：目标端建目录与传文件可并行推进
                if expansion.mark_seen(&child_rel) {
                    let item = TransferItem::Dir(child_rel.clone());
                    if !send_item(tx, item, cancel_rx, abort_rx).await {
                        return Ok(false);
                    }
                }
                stack.push((child_rel, child_full, depth));
            } else {
                discovered.fetch_add(1, Ordering::Relaxed);
                let item = TransferItem::File(TransferEntry::file(child_rel));
                if !send_item(tx, item, cancel_rx, abort_rx).await {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// 关闭两端 SFTP channel：正常完成与提前退出的收尾都走这里。
async fn close_sftp_pair(source: Option<&Arc<SftpSession>>, target: Option<&Arc<SftpSession>>) {
    if let Some(sftp) = source {
        let _ = sftp.close().await;
    }
    if let Some(sftp) = target {
        let _ = sftp.close().await;
    }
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

/// 判断目标端路径是否已存在（LSTAT，不跟随软链）：悬空的同名链接也要算作冲突，
/// 否则建链会因为目录项已存在而失败。
async fn path_exists(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    path: &str,
) -> Result<bool, String> {
    if endpoint.kind == "local" {
        checked_local_path(path)?;
        return Ok(tokio::fs::symlink_metadata(path).await.is_ok());
    }
    let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
    Ok(sftp.symlink_metadata(path).await.is_ok())
}

/// 探测用的临时链接名：`进程 id + 单调序号`，避免并发探测互相踩到同一个名字。
fn link_probe_name() -> String {
    let seq = NEXT_PROBE_ID.fetch_add(1, Ordering::Relaxed);
    format!(".mytermbuddy-link-probe-{}-{seq}", std::process::id())
}

/// 探测目标端能否建链：远端在目标根下建一个临时链接后立刻删除；本机 Unix 恒支持，
/// Windows 实测 `symlink_file`（未开开发者模式且非管理员时会失败）。
///
/// 探测失败一律按「不支持」处理：整批软链退化为实体复制，避免逐条建链失败再回退。
async fn probe_link_support(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    target_root: &str,
) -> bool {
    if endpoint.kind == "local" {
        #[cfg(windows)]
        {
            let root = target_root.to_string();
            return tokio::task::spawn_blocking(move || probe_local_link(&root))
                .await
                .unwrap_or(false);
        }
        #[cfg(not(windows))]
        {
            let _ = target_root;
            return true;
        }
    }
    let Some(sftp) = sftp else {
        return false;
    };
    let probe = join_child(target_root, &link_probe_name());
    // SFTP 建链的参数顺序是 (目标字符串, 链接路径)
    if sftp
        .symlink("mytermbuddy-link-probe", probe.as_str())
        .await
        .is_err()
    {
        return false;
    }
    let _ = sftp.remove_file(&probe).await;
    true
}

/// Windows 本机建链探测：临时文件链建好后立即删除，权限不足或策略禁止时返回 false。
#[cfg(windows)]
fn probe_local_link(root: &str) -> bool {
    let probe = Path::new(root).join(link_probe_name());
    if std::os::windows::fs::symlink_file("mytermbuddy-link-probe", &probe).is_err() {
        return false;
    }
    let _ = std::fs::remove_file(&probe);
    true
}

/// 在目标端创建软链：`spec.target` 原样写入（同名同目标字符串）。
///
/// 注意 SFTP 的参数顺序：russh-sftp 的 `symlink(目标, 链接路径)` 与其示例、以及 OpenSSH
/// 服务端实际解析顺序一致，与 Rust 本机 `symlink(target, link)` 的方向相同。
async fn create_link(
    endpoint: &DirCompareEndpoint,
    sftp: Option<&SftpSession>,
    link_path: &str,
    spec: &LinkSpec,
) -> Result<(), String> {
    if endpoint.kind == "local" {
        checked_local_path(link_path)?;
        let link_path = link_path.to_string();
        let spec = spec.clone();
        // 本机建链是阻塞系统调用，放 spawn_blocking，避免占用 tokio worker
        return tokio::task::spawn_blocking(move || create_local_link(&link_path, &spec))
            .await
            .map_err(|e| format!("创建本机软链任务失败: {e}"))?;
    }
    let sftp = sftp.ok_or_else(|| "远端 SFTP 未就绪".to_string())?;
    sftp.symlink(spec.target.as_str(), link_path)
        .await
        .map_err(|e| format!("创建远端软链失败: {e}: {link_path}"))
}

/// 本机建链：Windows 要区分文件链与目录链，Unix 的 `symlink` 不区分目标类型。
fn create_local_link(link_path: &str, spec: &LinkSpec) -> Result<(), String> {
    #[cfg(windows)]
    let result = if spec.is_dir {
        std::os::windows::fs::symlink_dir(&spec.target, link_path)
    } else {
        std::os::windows::fs::symlink_file(&spec.target, link_path)
    };
    #[cfg(not(windows))]
    let result = {
        let _ = spec.is_dir;
        std::os::unix::fs::symlink(&spec.target, link_path)
    };
    result.map_err(|e| format!("创建本机软链失败: {e}: {link_path}"))
}

/// 建链前清掉同名残留（文件 / 空目录 / 旧链接）。失败不单独上报：
/// 真正的错误会由随后的建链调用给出，这里只是尽力让目录项空出来。
async fn remove_existing(endpoint: &DirCompareEndpoint, sftp: Option<&SftpSession>, path: &str) {
    if endpoint.kind == "local" {
        if checked_local_path(path).is_err() {
            return;
        }
        let _ = tokio::fs::remove_file(path).await;
        let _ = tokio::fs::remove_dir(path).await;
        return;
    }
    if let Some(sftp) = sftp {
        let _ = sftp.remove_file(path).await;
        let _ = sftp.remove_dir(path).await;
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
    /// 待传输任务队列：生产者边展开边投递，worker 并发消费。有界容量即背压，
    /// 内存占用与目录规模无关（不再先攒整份路径清单）。
    queue: Arc<TokioMutex<mpsc::Receiver<TransferItem>>>,
    decision: TokioMutex<DecisionState>,
    /// 已确认存在的远端父目录集合，跨 worker 共享，避免同目录多文件重复 metadata。
    known_dirs: StdMutex<HashSet<String>>,
    abort_tx: watch::Sender<bool>,
    files: AtomicU64,
    bytes: AtomicU64,
    /// 原样重建的软链数，与 `files` 分开统计（完成提示里单独说「其中软链 N 个」）。
    links: AtomicU64,
    /// 累计已写字节：`bytes` 只在文件完成时累加，这里每写一块就累加，用于实时折算速度。
    moved: AtomicU64,
    /// 当前处于传输中的条目数：worker 领取任务时 +1、处理完 -1，前端显示「进行中 n」。
    active: AtomicU64,
    /// 已发现的文件/软链条目数：生产过程中持续增长，前端用它做「已完成 x/总数」的分母。
    /// 不再固定——边展开边传时总数直到生产者结束才等于最终值。
    total_files: AtomicU64,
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

    /// 推送一条进度：计数类字段统一从这里读，避免每个调用点各自拼一份而口径不一。
    /// `bytes`/`total` 描述当前这个文件，`files`/`links`/`active`/`total_files`/`moved`
    /// 描述整批任务——前端据此显示「已完成 x/y · 进行中 n · 速度」。
    fn progress(&self, path: &str, bytes: u64, total: u64, phase: &str) {
        let _ = self.app.emit(
            "dir-compare-transfer-progress",
            DirCompareTransferProgress {
                transfer_id: self.transfer_id.clone(),
                path: path.to_string(),
                bytes,
                total,
                phase: phase.to_string(),
                files: self.files.load(Ordering::Relaxed),
                links: self.links.load(Ordering::Relaxed),
                active: self.active.load(Ordering::Relaxed),
                total_files: self.total_files.load(Ordering::Relaxed),
                moved: self.moved.load(Ordering::Relaxed),
            },
        );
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
    // 取消/中止分支不加 guard，否则信号到达前分支被禁用，取消会一直卡在冲突弹窗上。
    loop {
        tokio::select! {
            _ = state.decision_rx.changed() => {
                let decision = *state.decision_rx.borrow();
                if decision.conflict_id == conflict_id {
                    return decision.kind;
                }
            }
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    return TransferDecisionKind::Cancel;
                }
            }
            _ = abort_rx.changed() => {
                if *abort_rx.borrow() {
                    return TransferDecisionKind::Cancel;
                }
            }
        }
    }
}

/// 单条目分发：软链走建链，普通文件走内容复制。
async fn transfer_one(
    shared: &Arc<TransferShared>,
    entry: &TransferEntry,
    buf: &mut [u8],
    cancel_rx: &mut watch::Receiver<bool>,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<FileOutcome, String> {
    match &entry.link {
        Some(spec) => transfer_link(shared, &entry.rel, spec, buf, cancel_rx, abort_rx).await,
        None => copy_content(shared, &entry.rel, buf, cancel_rx, abort_rx).await,
    }
}

/// 目标已存在时的冲突决策：`None` 表示继续复制，`Some(outcome)` 表示已跳过或已取消。
///
/// 持锁覆盖「读 sticky → emit 冲突 → 等决策 → 写 sticky」全过程，避免两个 worker 同时弹窗，
/// 也保证「应用到全部」对后续条目立即生效；tokio 锁的 guard 可以跨 await。
async fn confirm_overwrite(
    shared: &Arc<TransferShared>,
    rel: &str,
    dst_path: &str,
    src_size: u64,
    dst_size: u64,
    cancel_rx: &mut watch::Receiver<bool>,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<Option<FileOutcome>, String> {
    let kind = {
        let mut state = shared.decision.lock().await;
        wait_decision(
            &shared.app,
            &shared.transfer_id,
            dst_path,
            src_size,
            dst_size,
            &mut state,
            cancel_rx,
            abort_rx,
        )
        .await
    };
    match kind {
        TransferDecisionKind::Overwrite => Ok(None),
        TransferDecisionKind::OverwriteAll => {
            shared.decision.lock().await.sticky = Some(TransferDecisionKind::OverwriteAll);
            Ok(None)
        }
        TransferDecisionKind::Skip | TransferDecisionKind::SkipAll => {
            if kind == TransferDecisionKind::SkipAll {
                shared.decision.lock().await.sticky = Some(TransferDecisionKind::SkipAll);
            }
            shared.skipped.fetch_add(1, Ordering::Relaxed);
            shared.progress(rel, 0, 0, "skip");
            Ok(Some(FileOutcome::Skipped))
        }
        TransferDecisionKind::Cancel => Ok(Some(FileOutcome::Cancelled)),
    }
}

/// 把一条软链原样重建到目标端（同名同目标字符串）。
///
/// 冲突语义与普通文件一致：目标已有同名条目时先问用户。建链失败按类型分流：目录链计入
/// 跳过（不再递归实体化，避免与已展开的目录树冲突）；文件链回退为复制实体内容，
/// 这是「目标端建不了链也要把内容带过去」的最后一道保险。
async fn transfer_link(
    shared: &Arc<TransferShared>,
    rel: &str,
    spec: &LinkSpec,
    buf: &mut [u8],
    cancel_rx: &mut watch::Receiver<bool>,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<FileOutcome, String> {
    if *cancel_rx.borrow() || *abort_rx.borrow() {
        return Ok(FileOutcome::Cancelled);
    }
    let dst_path = join_transfer_path(&shared.target_root, rel)?;
    if path_exists(&shared.target, shared.target_sftp.as_deref(), &dst_path).await? {
        // 链接「大小」按目标字符串长度展示，足够让用户认出是哪一条
        let dst_size = stat_file(&shared.target, shared.target_sftp.as_deref(), &dst_path)
            .await?
            .unwrap_or(0);
        if let Some(outcome) = confirm_overwrite(
            shared,
            rel,
            &dst_path,
            spec.target.len() as u64,
            dst_size,
            cancel_rx,
            abort_rx,
        )
        .await?
        {
            return Ok(outcome);
        }
    }
    ensure_parent(
        &shared.target,
        shared.target_sftp.as_deref(),
        &dst_path,
        &shared.known_dirs,
    )
    .await?;
    // symlink 本身没有覆盖语义：同名残留先清掉，否则建链会因目录项已存在而失败
    remove_existing(&shared.target, shared.target_sftp.as_deref(), &dst_path).await;
    match create_link(
        &shared.target,
        shared.target_sftp.as_deref(),
        &dst_path,
        spec,
    )
    .await
    {
        Ok(()) => {
            shared.links.fetch_add(1, Ordering::Relaxed);
            shared.progress(rel, 0, 0, "copied");
            Ok(FileOutcome::Done)
        }
        Err(_) if spec.is_dir => {
            shared.skipped.fetch_add(1, Ordering::Relaxed);
            shared.progress(rel, 0, 0, "skip");
            Ok(FileOutcome::Skipped)
        }
        // 文件链建链失败：退化为复制链接指向的实体内容
        Err(_) => copy_content(shared, rel, buf, cancel_rx, abort_rx).await,
    }
}

/// 复制单个文件的内容：`stat → 冲突决策 → 建父目录 → 流式读写 → 关闭`。
///
/// 所有错误以 `Err` 返回，由 worker 记录首个错误并广播中止；取消与冲突取消统一返回
/// `FileOutcome::Cancelled`，不视为错误。进度事件沿用串行版的字段语义：`files` 是已完成数。
async fn copy_content(
    shared: &Arc<TransferShared>,
    rel: &str,
    buf: &mut [u8],
    cancel_rx: &mut watch::Receiver<bool>,
    abort_rx: &mut watch::Receiver<bool>,
) -> Result<FileOutcome, String> {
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
        shared.progress(rel, 0, 0, "skip");
        return Ok(FileOutcome::Skipped);
    };
    let dst_size = dst_size?;

    // 只有「目标已存在文件」才谈冲突；SkipAll 之后仍复制不冲突的文件。
    if let Some(dst_size) = dst_size {
        if let Some(outcome) =
            confirm_overwrite(shared, rel, &dst_path, total, dst_size, cancel_rx, abort_rx).await?
        {
            return Ok(outcome);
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
            // 两个监听分支不加 guard：让 changed() 始终参与竞争，取消才能立刻打断
            // 正在等待的一块读写（加 guard 时分支在取消前被禁用，只能等这一块传完）。
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    file_cancelled = true;
                    break;
                }
            }
            _ = abort_rx.changed() => {
                if *abort_rx.borrow() {
                    file_cancelled = true;
                    break;
                }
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
                // 累计已写字节每块加一次（256KB 粒度），供前端按耗时折算实时速度
                shared.moved.fetch_add(read as u64, Ordering::Relaxed);
                if pending >= PROGRESS_BYTES || last_emit.elapsed() >= PROGRESS_INTERVAL {
                    shared.progress(rel, sent, total, "file");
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

    shared.files.fetch_add(1, Ordering::Relaxed);
    shared.bytes.fetch_add(sent, Ordering::Relaxed);
    shared.progress(rel, sent, total, "copied");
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
        // 取任务时同时监听取消/中止：队列为空但不该再等时立即退出。
        // 锁只在取任务期间持有（不跨 IO），4 个 worker 的竞争可以忽略。
        let item = {
            let mut queue = shared.queue.lock().await;
            tokio::select! {
                item = queue.recv() => item,
                _ = wait_stop(&mut cancel_rx, &mut abort_rx) => None,
            }
        };
        let Some(item) = item else {
            // 队列已关闭或等待期间收到取消/中止：取消要记进 done 事件，
            // 否则「用户取消」会被当成正常结束。
            if *cancel_rx.borrow() {
                shared.cancelled.store(true, Ordering::Relaxed);
            }
            break;
        };
        match item {
            TransferItem::Dir(rel) => {
                if let Err(message) = ensure_target_dir(&shared, &rel).await {
                    record_error(&shared, message);
                    break;
                }
            }
            TransferItem::File(entry) => {
                // 「进行中」计数覆盖整个条目处理过程（stat/冲突/复制/建链），
                // 与「已完成」互补，前端据此显示并行 worker 的活跃数。
                shared.active.fetch_add(1, Ordering::Relaxed);
                let outcome =
                    transfer_one(&shared, &entry, &mut buf, &mut cancel_rx, &mut abort_rx).await;
                shared.active.fetch_sub(1, Ordering::Relaxed);
                match outcome {
                    Ok(FileOutcome::Done) | Ok(FileOutcome::Skipped) => {}
                    Ok(FileOutcome::Cancelled) => {
                        shared.cancelled.store(true, Ordering::Relaxed);
                        shared.request_abort();
                    }
                    Err(message) => record_error(&shared, message),
                }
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

/// 记录首个致命错误并广播中止：并行 worker 可能同时失败，只保留第一条。
fn record_error(shared: &Arc<TransferShared>, message: String) {
    if let Ok(mut first) = shared.first_error.lock() {
        if first.is_none() {
            *first = Some(message);
        }
    }
    shared.request_abort();
}

/// 在目标端创建一条相对路径对应的目录（含空目录），复用 `known_dirs` 缓存。
async fn ensure_target_dir(shared: &Arc<TransferShared>, rel: &str) -> Result<(), String> {
    let dst = join_transfer_path(&shared.target_root, rel)?;
    ensure_dir(
        &shared.target,
        shared.target_sftp.as_deref(),
        &dst,
        &shared.known_dirs,
    )
    .await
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
    // 目标端建链能力一次性探测：探测失败整批实体化，避免每条链接各失败一次再回退。
    let link_mode = link_mode_for(
        &params.source,
        &params.target,
        probe_link_support(&params.target, target_sftp.as_deref(), &params.target_root).await,
    );

    let (abort_tx, abort_rx) = watch::channel(false);
    // 有界队列：生产者（展开器）与消费者（worker）之间只保留固定数量的待办条目，
    // 目录再大也不会把路径清单整体堆进内存。
    let (item_tx, item_rx) = mpsc::channel::<TransferItem>(TRANSFER_QUEUE_CAPACITY);
    let shared = Arc::new(TransferShared {
        app: app.clone(),
        transfer_id,
        source: params.source.clone(),
        source_root: params.source_root.clone(),
        target: params.target,
        target_root: params.target_root,
        source_sftp,
        target_sftp,
        queue: Arc::new(TokioMutex::new(item_rx)),
        decision: TokioMutex::new(DecisionState {
            sticky: None,
            decision_rx,
        }),
        known_dirs,
        abort_tx,
        files: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        links: AtomicU64::new(0),
        moved: AtomicU64::new(0),
        active: AtomicU64::new(0),
        // 由生产者在展开过程中持续递增
        total_files: AtomicU64::new(0),
        // 展开阶段的跳过项也由生产者直接累加到这个共享计数
        skipped: AtomicU64::new(0),
        cancelled: AtomicBool::new(false),
        first_error: StdMutex::new(None),
    });

    // 生产者：边展开边投递。展开出错时同样走 record_error，让 worker 停手并统一收尾。
    let producer = tauri::async_runtime::spawn({
        let shared = Arc::clone(&shared);
        let mut cancel_rx = cancel_rx.clone();
        let mut abort_rx = abort_rx.clone();
        async move {
            let result = produce_items(
                ProduceCtx {
                    endpoint: &shared.source,
                    sftp: shared.source_sftp.as_deref(),
                    root: &shared.source_root,
                    skipped: &shared.skipped,
                    discovered: &shared.total_files,
                },
                &params.rel_paths,
                &params.dir_paths,
                link_mode,
                &item_tx,
                &mut cancel_rx,
                &mut abort_rx,
            )
            .await;
            if let Err(message) = result {
                record_error(&shared, message);
            }
        }
    });

    let mut handles = Vec::with_capacity(TRANSFER_WORKERS);
    for _ in 0..TRANSFER_WORKERS {
        handles.push(tauri::async_runtime::spawn(transfer_worker(
            Arc::clone(&shared),
            cancel_rx.clone(),
            abort_rx.clone(),
        )));
    }
    // 生产者结束时 item_tx 被释放，worker 收到通道关闭后自然退出。
    let _ = producer.await;
    for handle in handles {
        if handle.await.is_err() {
            record_error(&shared, "目录传输工作线程异常终止（内部错误）".to_string());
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
            shared.links.load(Ordering::Relaxed),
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
    fn expansion_dedupes_by_relative_path() {
        let mut expansion = Expansion::new();
        assert!(expansion.mark_seen("a.txt"));
        assert!(!expansion.mark_seen("a.txt"), "重复路径只应入队一次");
    }

    /// 收集一次展开的全部产物（不启动传输），返回 (任务, 跳过数, 已发现数)。
    async fn collect_items(
        root: &str,
        files: &[String],
        dirs: &[String],
        mode: LinkMode,
    ) -> (Vec<TransferItem>, u64, u64) {
        let endpoint = DirCompareEndpoint {
            kind: "local".into(),
            session_id: None,
            display_name: "本机".into(),
        };
        let skipped = AtomicU64::new(0);
        let discovered = AtomicU64::new(0);
        let (tx, mut rx) = mpsc::channel(4096);
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);
        let (_abort_tx, mut abort_rx) = watch::channel(false);
        produce_items(
            ProduceCtx {
                endpoint: &endpoint,
                sftp: None,
                root,
                skipped: &skipped,
                discovered: &discovered,
            },
            files,
            dirs,
            mode,
            &tx,
            &mut cancel_rx,
            &mut abort_rx,
        )
        .await
        .unwrap();
        drop(tx);
        let mut items = Vec::new();
        while let Some(item) = rx.recv().await {
            items.push(item);
        }
        (
            items,
            skipped.load(Ordering::Relaxed),
            discovered.load(Ordering::Relaxed),
        )
    }

    fn files_of(items: &[TransferItem]) -> Vec<&TransferEntry> {
        items
            .iter()
            .filter_map(|item| match item {
                TransferItem::File(entry) => Some(entry),
                TransferItem::Dir(_) => None,
            })
            .collect()
    }

    fn dirs_of(items: &[TransferItem]) -> Vec<&String> {
        items
            .iter()
            .filter_map(|item| match item {
                TransferItem::Dir(dir) => Some(dir),
                TransferItem::File(_) => None,
            })
            .collect()
    }

    #[test]
    fn link_mode_needs_same_endpoint_kind_and_probe_success() {
        let local = DirCompareEndpoint {
            kind: "local".into(),
            session_id: None,
            display_name: "本机".into(),
        };
        let remote = DirCompareEndpoint {
            kind: "remote".into(),
            session_id: Some("s1".into()),
            display_name: "主机".into(),
        };
        // 同端同类且能建链：保留链接
        assert_eq!(link_mode_for(&local, &local, true), LinkMode::Preserve);
        assert_eq!(link_mode_for(&remote, &remote, true), LinkMode::Preserve);
        // 目标端探测失败：实体化
        assert_eq!(link_mode_for(&local, &local, false), LinkMode::Follow);
        // 跨平台：链接目标字符串在另一端没有意义，即使能建链也实体化
        assert_eq!(link_mode_for(&local, &remote, true), LinkMode::Follow);
        assert_eq!(link_mode_for(&remote, &local, true), LinkMode::Follow);
    }

    #[test]
    fn resolve_link_path_handles_relative_and_absolute_targets() {
        // 相对目标按链接所在目录拼接，`..` 在字符串层面消解
        assert_eq!(resolve_link_path("/a/b/link", "../c/d"), "/a/c/d");
        assert_eq!(resolve_link_path("/a/b/link", "./d"), "/a/b/d");
        // 绝对目标直接归一化
        assert_eq!(resolve_link_path("/a/b/link", "/x/y"), "/x/y");
        // Windows 风格目标：反斜杠归一，盘符保留
        assert_eq!(resolve_link_path("C:/base/link", "..\\d\\e"), "C:/d/e");
        // 越出根的 `..` 丢弃，不 panic
        assert_eq!(resolve_link_path("/a/link", "../../../etc"), "/etc");
    }

    /// 递归展开必须收集目录下的全部层级，且隐藏项**始终**复制（隐藏开关只影响列表展示）。
    #[tokio::test]
    async fn expand_dirs_collects_nested_local_files() {
        let root = std::env::temp_dir().join(format!("mytermbuddy-dc-expand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("folder/sub")).unwrap();
        std::fs::create_dir_all(root.join("folder/.hidden")).unwrap();
        std::fs::write(root.join("folder/a.txt"), b"a").unwrap();
        std::fs::write(root.join("folder/.dot.txt"), b"d").unwrap();
        std::fs::write(root.join("folder/sub/b.txt"), b"b").unwrap();
        std::fs::write(root.join("folder/.hidden/c.txt"), b"c").unwrap();
        let root_str = root.to_string_lossy().replace('\\', "/");
        let dirs = ["folder".to_string()];

        // 隐藏项（含隐藏目录及其内容）一并收集，没有任何跳过
        let (items, skipped, discovered) =
            collect_items(&root_str, &[], &dirs, LinkMode::Follow).await;
        let _ = std::fs::remove_dir_all(&root);
        let files = files_of(&items);
        let dirs = dirs_of(&items);
        assert_eq!(files.len(), 4, "files={files:?}");
        assert_eq!(dirs.len(), 3, "dirs={dirs:?}");
        assert_eq!(skipped, 0);
        assert_eq!(discovered, 4);
        assert!(files.iter().all(|entry| entry.link.is_none()));
    }

    /// 软链：保留模式收集为建链条目（含指向目录的链接），悬空链接按普通文件收集
    /// 以便传输阶段计入跳过；实体化模式把目录链展开成整棵实体目录。
    #[cfg(unix)]
    #[tokio::test]
    async fn expand_dirs_handles_symlinks_per_mode() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("mytermbuddy-dc-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/real")).unwrap();
        std::fs::write(root.join("src/a.txt"), b"a").unwrap();
        std::fs::write(root.join("src/real/b.txt"), b"b").unwrap();
        symlink("a.txt", root.join("src/link.txt")).unwrap();
        symlink("real", root.join("src/linkdir")).unwrap();
        symlink("missing", root.join("src/dangling")).unwrap();
        let root_str = root.to_string_lossy().replace('\\', "/");
        let dirs = ["src".to_string()];

        // 保留模式：文件链与目录链各一条，悬空链接仍按文件收集（传输阶段计跳过）
        let (items, skipped, _) = collect_items(&root_str, &[], &dirs, LinkMode::Preserve).await;
        let files = files_of(&items);
        let links: Vec<&&TransferEntry> = files.iter().filter(|e| e.link.is_some()).collect();
        assert_eq!(links.len(), 2, "files={files:?}");
        assert!(links
            .iter()
            .all(|entry| entry.link.as_ref().unwrap().target != "missing"));
        assert_eq!(dirs_of(&items).len(), 2, "dirs={:?}", dirs_of(&items));
        assert_eq!(skipped, 0);

        // 实体化模式：目录链展开成实体目录，文件链按普通文件复制
        let (items, skipped, _) = collect_items(&root_str, &[], &dirs, LinkMode::Follow).await;
        let _ = std::fs::remove_dir_all(&root);
        let files = files_of(&items);
        assert!(files.iter().all(|entry| entry.link.is_none()));
        assert!(
            dirs_of(&items)
                .iter()
                .any(|dir| dir.as_str() == "src/linkdir"),
            "dirs={:?}",
            dirs_of(&items)
        );
        assert!(
            files.iter().any(|entry| entry.rel == "src/linkdir/b.txt"),
            "files={files:?}"
        );
        assert_eq!(skipped, 0);
    }
}
