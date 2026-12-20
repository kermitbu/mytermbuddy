//! session::sftp —— SFTP 远程文件管理器。
//!
//! 复用 M1b 暴露的 russh Handle 在同一 SSH 连接上开独立的 SFTP subsystem channel，
//! 与 PTY 交互式会话 / exec 推送公钥互不干扰。每次操作新建一个 SFTP channel（开销小，操作完即回收）。
//! 命令均为 `async fn`（Tauri 2 原生支持），直接 `.await` russh 的异步 API（无需 block_on）。

use russh::client::Handle;
use russh_sftp::client::{Config, SftpSession};
use serde::Serialize;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tauri::{Emitter, Manager, State};
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;

use crate::session::ssh::SshHandler;
use crate::session::SessionRegistry;

/// 远程文件条目（回传前端，snake_case 与 serde 对齐）。
#[derive(Serialize)]
pub struct SftpEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: Option<u64>,
    pub mtime: Option<u32>,
    pub permissions: Option<u32>,
    /// 是否隐藏条目：`.` 开头按 Unix 惯例判定（SFTP 协议不透出 Windows DOS 隐藏属性）；
    /// 前端「显示隐藏文件」开关据此过滤，与 `local_fs::LocalEntry::hidden` 对齐
    pub hidden: bool,
}

/// 单文件传输大小硬上限（字节）：超过则要求走 scp / 后续本地路径流式方案，
/// 避免大字节经 IPC（JSON 数组）撑爆内存（安全第 11 条：异常输入护栏）。
const TRANSFER_LIMIT: u64 = 25 * 1024 * 1024;

/// 取会话底层 russh Handle（Arc 共享，不影响原 PTY 会话）。
fn ssh_handle(
    registry: &SessionRegistry,
    session_id: &str,
) -> Result<Arc<Handle<SshHandler>>, String> {
    registry
        .get_ssh_handle(session_id)
        .ok_or_else(|| "目标会话未连接或已结束（无法使用 SFTP）".to_string())
}

/// 开一个独立 SFTP channel 并初始化（与 PTY / exec 互不干扰），返回高层 SftpSession。
/// 供文件穿梭等模块复用：远端两端各开一个 SFTP channel，不经过本地磁盘。
pub(crate) async fn open_sftp(handle: &Handle<SshHandler>) -> Result<SftpSession, String> {
    let chan = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("开 SFTP 通道失败: {e}"))?;
    chan.request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("请求 SFTP subsystem 失败: {e}"))?;
    SftpSession::new(chan.into_stream())
        .await
        .map_err(|e| format!("初始化 SFTP 会话失败: {e}"))
}

/// 批量穿梭专用 SFTP 会话：把单个 WRITE 包的首选长度从库默认 32KB 提到 256KB。
///
/// russh-sftp 默认 `max_write_packet_len = 32KB`，一个 64KB 块会被拆成两个 WRITE，
/// 高延迟链路下每个包都要等服务端确认，吞吐受往返次数限制。这里只放大「首选写包长度」，
/// 不改 `max_packet_len`（库默认已是 256KB），避免同时抬高读包上限。服务端若通过
/// `limits@openssh.com` 声明更小的 `write_len`，库会按服务端上限收敛，不会越界发包。
/// 仅用于流式传输；文件管理器等低频操作继续走 `open_sftp`，不受影响。
pub(crate) async fn open_sftp_for_transfer(
    handle: &Handle<SshHandler>,
) -> Result<SftpSession, String> {
    let chan = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("开 SFTP 通道失败: {e}"))?;
    chan.request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("请求 SFTP subsystem 失败: {e}"))?;
    let config = Config {
        max_write_packet_len: 256 * 1024,
        ..Config::default()
    };
    SftpSession::new_with_config(chan.into_stream(), config)
        .await
        .map_err(|e| format!("初始化 SFTP 会话失败: {e}"))
}

/// 列出远程目录条目（底层 ReadDir 已自动跳过 `.` / `..`）。
#[tauri::command]
pub async fn sftp_list(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
) -> Result<Vec<SftpEntry>, String> {
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    let dir = sftp
        .read_dir(&path)
        .await
        .map_err(|e| format!("读取目录失败: {e}"))?;
    let mut out = Vec::new();
    for entry in dir {
        let meta = entry.metadata();
        let name = entry.file_name();
        out.push(SftpEntry {
            hidden: name.starts_with('.'),
            name,
            is_dir: entry.file_type().is_dir(),
            is_symlink: entry.file_type().is_symlink(),
            size: meta.size,
            mtime: meta.mtime,
            permissions: meta.permissions,
        });
    }
    let _ = sftp.close().await;
    Ok(out)
}

/// 读取远程小文件内容（预览 / 下载）。超过 `TRANSFER_LIMIT` 返回错误，提示改用 scp。
#[tauri::command]
pub async fn sftp_read(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
) -> Result<Vec<u8>, String> {
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    let size = sftp
        .metadata(&path)
        .await
        .map(|m| m.size.unwrap_or(0))
        .unwrap_or(0);
    if size > TRANSFER_LIMIT {
        let _ = sftp.close().await;
        return Err(format!(
            "文件过大（约 {}MB），请用 scp 或后续本地路径流式下载",
            size / 1024 / 1024
        ));
    }
    let data = sftp
        .read(&path)
        .await
        .map_err(|e| format!("读取文件失败: {e}"))?;
    let _ = sftp.close().await;
    Ok(data)
}

/// 上传字节到远程文件（创建或覆盖写）。大文件走本地路径方案（后续），此处限 `TRANSFER_LIMIT`。
#[tauri::command]
pub async fn sftp_write(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
    data: Vec<u8>,
) -> Result<u64, String> {
    if data.len() as u64 > TRANSFER_LIMIT {
        return Err("上传内容过大，请用 scp 或后续本地路径方案".into());
    }
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    let mut file = sftp
        .create(&path)
        .await
        .map_err(|e| format!("创建远程文件失败: {e}"))?;
    file.write_all(&data)
        .await
        .map_err(|e| format!("写入远程文件失败: {e}"))?;
    file.close()
        .await
        .map_err(|e| format!("关闭远程文件失败: {e}"))?;
    let _ = sftp.close().await;
    Ok(data.len() as u64)
}

/// 新建远程目录。
#[tauri::command]
pub async fn sftp_mkdir(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
) -> Result<(), String> {
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    sftp.create_dir(&path)
        .await
        .map_err(|e| format!("新建目录失败: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

/// 递归删除远端目录：先删子项再删目录自身。软链按「非目录」处理，只删链接本身、
/// 不跟随目标，因此不会出现环路；目录层级由用户选择决定，不额外限制深度。
async fn remove_remote_tree(sftp: &SftpSession, path: &str) -> Result<(), String> {
    let entries = sftp
        .read_dir(path)
        .await
        .map_err(|e| format!("读取目录失败: {e}: {path}"))?;
    for entry in entries {
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let child = format!("{}/{}", path.trim_end_matches('/'), name);
        if entry.file_type().is_dir() {
            // async fn 递归需要装箱，否则返回类型尺寸无法收敛
            Box::pin(remove_remote_tree(sftp, &child)).await?;
        } else {
            sftp.remove_file(&child)
                .await
                .map_err(|e| format!("删除文件失败: {e}: {child}"))?;
        }
    }
    sftp.remove_dir(path)
        .await
        .map_err(|e| format!("删除目录失败: {e}: {path}"))
}

/// 删除远程文件或目录。`recursive` 为 true 时目录连同内容一起删除（文件穿梭面板用）；
/// 为 false / 缺省时保持「空目录才可删」语义（文件管理面板沿用原行为）。
#[tauri::command]
pub async fn sftp_remove(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
    recursive: Option<bool>,
) -> Result<(), String> {
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    let is_dir = matches!(sftp.metadata(&path).await, Ok(m) if m.file_type().is_dir());
    let result = if is_dir && recursive.unwrap_or(false) {
        remove_remote_tree(&sftp, &path).await
    } else {
        let raw = if is_dir {
            sftp.remove_dir(&path).await
        } else {
            sftp.remove_file(&path).await
        };
        raw.map_err(|e| format!("删除失败: {e}"))
    };
    let _ = sftp.close().await;
    result
}

/// 重命名 / 移动远程文件或目录。
#[tauri::command]
pub async fn sftp_rename(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    old_path: String,
    new_path: String,
) -> Result<(), String> {
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    sftp.rename(&old_path, &new_path)
        .await
        .map_err(|e| format!("重命名失败: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
}

/// 检查远端路径是否为存在的目录（cd 候选过滤用，轻量 metadata 不遍历）。
#[tauri::command]
pub async fn sftp_path_exists(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
) -> Result<bool, String> {
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    let result = sftp
        .metadata(&path)
        .await
        .map(|m| m.file_type().is_dir())
        .unwrap_or(false);
    let _ = sftp.close().await;
    Ok(result)
}

/// 取远端会话的初始工作目录（SFTP channel 的当前目录，通常是用户 home）。
///
/// 文件管理面板跟随 SSH 终端时用它作为起始路径；交互 shell 内 `cd` 后的目录
/// 需要 shell 集成（OSC 7）才能同步，当前版本以会话起始目录为准、可在面板内继续导航。
#[tauri::command]
pub async fn sftp_cwd(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<String, String> {
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    let path = sftp
        .canonicalize(".")
        .await
        .map_err(|e| format!("读取远端当前目录失败: {e}"));
    let _ = sftp.close().await;
    path
}

// ===== 远程文件本地编辑（打开 → 外部编辑器修改 → 保存自动同步回远端） =====
//
// 流程：sftp_edit_open 把远端文件拉成本地工作副本（appData/remote-edit/<hash>/<文件名>），
// 用系统默认程序打开；后台任务轮询副本 mtime，稳定后先 stat 远端 mtime 与基线比对
// （检测编辑期间是否有外部修改），一致才上传回远端并刷新基线；不一致发 conflict 事件
// 交前端确认，绝不静默覆盖。变更检测用轮询而非 notify crate：避免新增依赖，
// 且编辑器保存动作本身离散，2s 粒度足够（性能红线：无 IPC 攒包压力，冷路径）。

/// 编辑同步巡检间隔（本地工作副本 mtime 轮询粒度）
const EDIT_POLL_INTERVAL: Duration = Duration::from_secs(2);
/// 远端外部修改巡检频率：每 3 个本地 tick 查一次（约 6s），减少 SFTP channel 开销
const EDIT_REMOTE_CHECK_EVERY: u32 = 3;

/// 编辑同步事件（`sftp-edit`，推给主窗口前端）：
/// - `synced`：本地保存已成功同步到远端；
/// - `conflict`：上传前发现远端 mtime 与基线不一致（外部修改过），前端须弹确认框；
/// - `remote_changed`：编辑期间远端被外部修改（仅提醒，不阻断本地编辑）；
/// - `error`：单次同步失败（任务继续，下次保存重试）；
/// - `stopped`：同步任务结束（副本被删 / 远端被删 / SSH 断连）。
#[derive(Serialize, Clone)]
pub struct EditEvent {
    pub kind: String,
    pub watch_id: u32,
    pub session_id: String,
    pub remote_path: String,
    pub file_name: String,
    pub message: Option<String>,
}

/// 「编辑中」文件信息（回传前端，snake_case 与 serde 对齐）
#[derive(Serialize)]
pub struct EditInfo {
    pub watch_id: u32,
    pub session_id: String,
    pub remote_path: String,
    /// 本地工作副本绝对路径（`/` 风格展示）
    pub local_path: String,
    pub file_name: String,
}

/// 编辑同步任务的共享基线：巡检任务与 sftp_edit_resolve 命令跨线程读写。
/// baseline = 上次成功同步（含初次拉取）时的远端 mtime；last_seen_remote = 最近一次
/// 巡检看到的远端 mtime（用于「只在真正变化时提醒一次」，避免每 6s 重复刷提示）。
struct EditShared {
    baseline: StdMutex<u32>,
    last_seen_remote: StdMutex<u32>,
}

/// 单个「编辑中」文件的同步任务登记（watch_id → 条目）。
/// struct 本身 Clone：State 与后台收尾任务各持一份内部 Arc，任务结束时自行摘除。
#[derive(Default, Clone)]
pub struct EditWatchRegistry {
    watches: Arc<StdMutex<HashMap<u32, EditWatch>>>,
}

impl EditWatchRegistry {
    pub fn new() -> Self {
        Self::default()
    }
}

/// 注册表条目：任务句柄与共享状态（收尾任务与 resolve/close 命令访问）
struct EditWatch {
    watch_id: u32,
    session_id: String,
    remote_path: String,
    file_name: String,
    local_path: PathBuf,
    shared: Arc<EditShared>,
    /// 停止信号：发送 true 后任务在下一拍退出（保留本地副本，不打断用户编辑器）
    shutdown_tx: watch::Sender<bool>,
}

/// 编辑同步后台任务的上下文（move 进任务，任务内独占使用）
struct EditTaskCtx {
    watch_id: u32,
    session_id: String,
    remote_path: String,
    file_name: String,
    local_path: PathBuf,
    ssh: Arc<Handle<SshHandler>>,
    shared: Arc<EditShared>,
    registry: EditWatchRegistry,
    shutdown_rx: watch::Receiver<bool>,
    app: tauri::AppHandle,
}

impl EditTaskCtx {
    /// 推送同步事件（冷路径，clone 开销可忽略；emit 失败仅表示窗口已关，忽略）。
    /// 事件名用连字符：Tauri v2 校验事件名只允许字母数字与 `-` / `/` / `:` / `_`，
    /// 点号名会被 emit 拒绝（返回 Err）且前端 listen 反序列化失败，事件永远送不到前端。
    fn emit(&self, kind: &str, message: Option<String>) {
        let _ = self.app.emit(
            "sftp-edit",
            EditEvent {
                kind: kind.to_string(),
                watch_id: self.watch_id,
                session_id: self.session_id.clone(),
                remote_path: self.remote_path.clone(),
                file_name: self.file_name.clone(),
                message,
            },
        );
    }
}

/// watch_id：会话 id + 远端路径的哈希截断为 u32。
/// 截断是为前端 JS Number 精确表示（u64 哈希可能超 2^53 导致 IPC 反序列化错位）；
/// 冲突概率在同时编辑几个文件的场景下可忽略，且冲突最坏也只是复用已有同步任务。
fn edit_watch_id(session_id: &str, remote_path: &str) -> u32 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    session_id.hash(&mut h);
    remote_path.hash(&mut h);
    h.finish() as u32
}

/// 用系统默认程序打开文件 / 目录（复用 tauri-plugin-opener，无新依赖）
fn open_with_default_app(path: &Path) -> Result<(), String> {
    tauri_plugin_opener::open_path(path, None::<&str>)
        .map_err(|e| format!("调用系统默认程序失败: {e}"))
}

/// 本地文件 mtime（Unix 秒）；文件不存在 / 时间异常返回 None
fn fs_mtime_secs(path: &Path) -> Option<u32> {
    let m = std::fs::metadata(path).ok()?;
    let secs = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    u32::try_from(secs).ok()
}

/// stat 远端文件 mtime。Ok(None) = 文件已删除 / 变成目录 / 不可访问；
/// Err = SSH 连接或 SFTP 通道异常（任务据此判定「断连」并结束）。
async fn edit_remote_mtime(
    ssh: &Arc<Handle<SshHandler>>,
    path: &str,
) -> Result<Option<u32>, String> {
    let sftp = open_sftp(ssh).await?;
    let result = match sftp.metadata(path).await {
        Ok(m) if !m.file_type().is_dir() => Ok(m.mtime),
        _ => Ok(None),
    };
    let _ = sftp.close().await;
    result
}

/// 把本地工作副本上传回远端（冲突比对由调用方完成）；成功后刷新远端 mtime 基线。
/// 本地读取走 spawn_blocking（25MB 内的一次性 IO，不阻塞异步 worker）。
async fn edit_upload(
    ssh: &Arc<Handle<SshHandler>>,
    remote_path: &str,
    local_path: &Path,
    shared: &EditShared,
) -> Result<(), String> {
    let p = local_path.to_path_buf();
    let data = tokio::task::spawn_blocking(move || std::fs::read(&p))
        .await
        .map_err(|e| format!("读取本地副本失败: {e}"))?
        .map_err(|e| format!("读取本地副本失败: {e}"))?;
    if data.len() as u64 > TRANSFER_LIMIT {
        return Err("本地副本超出传输上限".into());
    }
    let sftp = open_sftp(ssh).await?;
    let write = async {
        let mut file = sftp
            .create(remote_path)
            .await
            .map_err(|e| format!("打开远端文件失败: {e}"))?;
        file.write_all(&data)
            .await
            .map_err(|e| format!("写入远端文件失败: {e}"))?;
        file.close()
            .await
            .map_err(|e| format!("提交远端文件失败: {e}"))?;
        Ok(())
    }
    .await;
    if write.is_ok() {
        // 上传成功后重新 stat：以服务端落盘后的真实 mtime 作为新基线
        if let Ok(Some(m)) = edit_remote_mtime(ssh, remote_path).await {
            *shared.baseline.lock().expect("edit shared poisoned") = m;
            *shared
                .last_seen_remote
                .lock()
                .expect("edit shared poisoned") = m;
        }
    }
    let _ = sftp.close().await;
    write
}

/// 编辑同步后台任务（每个「编辑中」文件一个，退出时自行从注册表摘除）：
/// 1. 本地 mtime 每 2s 轮询：变化后必须再等一拍确认稳定（编辑器常分段写入，
///    改动后立即读可能拿到半截内容），稳定才触发同步；
/// 2. 同步前 stat 远端 mtime 与基线比对：不一致 → conflict 事件（前端确认后经
///    sftp_edit_resolve 强制上传），一致才直接上传并刷新基线；
/// 3. 无待同步内容时每 3 拍（约 6s）巡检远端：外部修改 → remote_changed 提醒一次；
/// 4. 本地副本被删 / 远端文件消失 / SSH 断连 → stopped 事件并退出。
async fn edit_watch_task(mut ctx: EditTaskCtx) {
    // 初值取副本刚写完的 mtime（open 刚写入必然存在；取不到按 0 处理，首拍即视为新改动）
    let mut last_local = fs_mtime_secs(&ctx.local_path).unwrap_or(0);
    let mut pending_save = false;
    let mut tick: u32 = 0;
    let mut stopped: Option<(&str, String)> = None;

    loop {
        // 等下一拍，同时监听停止信号；select 保证 close 后至多 2s 内退出
        tokio::select! {
            _ = tokio::time::sleep(EDIT_POLL_INTERVAL) => {}
            _ = ctx.shutdown_rx.changed() => break,
        }
        tick = tick.wrapping_add(1);

        // 1) 本地工作副本：副本被用户手动删除则直接结束（远端内容不动）
        let local_mtime = match fs_mtime_secs(&ctx.local_path) {
            Some(m) => m,
            None => {
                stopped = Some(("local_deleted", "本地工作副本已被删除".into()));
                break;
            }
        };
        if local_mtime != last_local {
            // 刚检测到改动：记下 mtime，下一拍确认写完（稳定）再同步
            last_local = local_mtime;
            pending_save = true;
            continue;
        }
        if !pending_save {
            // 2) 无待同步：低频巡检远端是否被外部修改（只提醒，不改基线）
            if tick.is_multiple_of(EDIT_REMOTE_CHECK_EVERY) {
                match edit_remote_mtime(&ctx.ssh, &ctx.remote_path).await {
                    Ok(Some(m)) => {
                        let mut last_seen = ctx
                            .shared
                            .last_seen_remote
                            .lock()
                            .expect("edit shared poisoned");
                        if m != *last_seen {
                            let baseline =
                                *ctx.shared.baseline.lock().expect("edit shared poisoned");
                            if m != baseline {
                                ctx.emit(
                                    "remote_changed",
                                    Some("远端文件已被外部修改，保存时将要求确认覆盖".into()),
                                );
                            }
                            *last_seen = m;
                        }
                    }
                    Ok(None) => {
                        stopped = Some(("remote_deleted", "远端文件已被删除，同步停止".into()));
                        break;
                    }
                    Err(e) => {
                        stopped = Some(("conn_lost", e));
                        break;
                    }
                }
            }
            continue;
        }

        // 3) 本地改动已稳定：冲突检查 + 上传
        pending_save = false;
        match edit_remote_mtime(&ctx.ssh, &ctx.remote_path).await {
            Ok(Some(remote_mtime)) => {
                let baseline = *ctx.shared.baseline.lock().expect("edit shared poisoned");
                if remote_mtime != baseline {
                    // 编辑期间远端被外部修改：绝不静默覆盖，交前端确认
                    ctx.emit("conflict", Some("远端文件在编辑期间已被外部修改".into()));
                    *ctx.shared
                        .last_seen_remote
                        .lock()
                        .expect("edit shared poisoned") = remote_mtime;
                } else if let Err(e) =
                    edit_upload(&ctx.ssh, &ctx.remote_path, &ctx.local_path, &ctx.shared).await
                {
                    ctx.emit("error", Some(format!("同步到远端失败: {e}")));
                } else {
                    ctx.emit("synced", None);
                }
            }
            Ok(None) => {
                stopped = Some(("remote_deleted", "远端文件已被删除，同步停止".into()));
                break;
            }
            Err(e) => {
                stopped = Some(("conn_lost", e));
                break;
            }
        }
    }

    // 收尾：从注册表摘除（close 命令也可能已摘除，remove 幂等）+ 通知前端
    ctx.registry
        .watches
        .lock()
        .expect("edit watch registry poisoned")
        .remove(&ctx.watch_id);
    let (kind, message) = match stopped {
        Some((k, m)) => (k, Some(m)),
        None => ("stopped", Some("同步已停止".into())),
    };
    ctx.emit(kind, message);
}

/// 打开远程文件进行本地编辑（文件管理右键「编辑此文件」入口）：
/// 1. 拉取远端文件到工作副本 `appData/remote-edit/<watch_id:x>/<文件名>`；
/// 2. 用系统默认程序打开工作副本；
/// 3. 启动后台巡检任务，本地保存自动同步回远端（见 `edit_watch_task`）。
///
/// 幂等：同一会话同一远端路径重复打开复用同一同步任务，只再次唤起编辑器。
#[tauri::command]
pub async fn sftp_edit_open(
    app: tauri::AppHandle,
    registry: State<'_, SessionRegistry>,
    watches: State<'_, EditWatchRegistry>,
    session_id: String,
    remote_path: String,
) -> Result<EditInfo, String> {
    let watch_id = edit_watch_id(&session_id, &remote_path);

    // 幂等复用：已在同步中则不再重复拉取/巡检，只再次唤起编辑器定位到该文件
    if let Some(w) = watches
        .watches
        .lock()
        .expect("edit watch registry poisoned")
        .get(&watch_id)
    {
        open_with_default_app(&w.local_path)?;
        return Ok(EditInfo {
            watch_id,
            session_id: w.session_id.clone(),
            remote_path: w.remote_path.clone(),
            local_path: w.local_path.to_string_lossy().into_owned(),
            file_name: w.file_name.clone(),
        });
    }

    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    let meta = sftp
        .metadata(&remote_path)
        .await
        .map_err(|e| format!("读取远端文件信息失败: {e}"))?;
    if meta.file_type().is_dir() {
        let _ = sftp.close().await;
        return Err("目标路径是目录，无法编辑".into());
    }
    let size = meta.size.unwrap_or(0);
    if size > TRANSFER_LIMIT {
        let _ = sftp.close().await;
        return Err(format!(
            "文件过大（约 {}MB），暂不支持在线编辑",
            size / 1024 / 1024
        ));
    }
    let data = sftp
        .read(&remote_path)
        .await
        .map_err(|e| format!("读取远端文件失败: {e}"))?;
    let _ = sftp.close().await;

    let file_name = Path::new(&remote_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| "远端路径缺少文件名".to_string())?;

    // 工作副本目录按 watch_id（会话+路径哈希）隔离，避免不同会话 / 路径互相覆盖
    let copy_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("解析应用数据目录失败: {e}"))?
        .join("remote-edit")
        .join(format!("{watch_id:x}"));
    std::fs::create_dir_all(&copy_dir).map_err(|e| format!("创建编辑工作目录失败: {e}"))?;
    let local_path = copy_dir.join(&file_name);
    std::fs::write(&local_path, &data).map_err(|e| format!("写入本地工作副本失败: {e}"))?;

    let base_mtime = meta.mtime.unwrap_or(0);
    let shared = Arc::new(EditShared {
        baseline: StdMutex::new(base_mtime),
        last_seen_remote: StdMutex::new(base_mtime),
    });
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let task_ctx = EditTaskCtx {
        watch_id,
        session_id: session_id.clone(),
        remote_path: remote_path.clone(),
        file_name: file_name.clone(),
        local_path: local_path.clone(),
        ssh: Arc::clone(&handle),
        shared: Arc::clone(&shared),
        registry: watches.inner().clone(),
        shutdown_rx,
        app: app.clone(),
    };
    // 用 tauri::async_runtime（与 async command 同一 runtime），任务内可安全 await russh
    tauri::async_runtime::spawn(edit_watch_task(task_ctx));

    watches
        .watches
        .lock()
        .expect("edit watch registry poisoned")
        .insert(
            watch_id,
            EditWatch {
                watch_id,
                session_id: session_id.clone(),
                remote_path: remote_path.clone(),
                file_name: file_name.clone(),
                local_path: local_path.clone(),
                shared,
                shutdown_tx,
            },
        );

    open_with_default_app(&local_path)?;
    Ok(EditInfo {
        watch_id,
        session_id,
        remote_path,
        local_path: local_path.to_string_lossy().into_owned(),
        file_name,
    })
}

/// 用户在 conflict 确认框里选择「覆盖上传」后的强制同步：绕过冲突检查直接上传当前
/// 本地副本，成功后刷新远端 mtime 基线。用户点「取消」则前端不调用本命令，
/// 本地副本保持不动，下次保存会再次进入冲突确认。
#[tauri::command]
pub async fn sftp_edit_resolve(
    registry: State<'_, SessionRegistry>,
    watches: State<'_, EditWatchRegistry>,
    watch_id: u32,
) -> Result<(), String> {
    let (session_id, remote_path, local_path, shared) = {
        let map = watches
            .watches
            .lock()
            .expect("edit watch registry poisoned");
        let w = map
            .get(&watch_id)
            .ok_or_else(|| "该文件的同步任务已结束".to_string())?;
        (
            w.session_id.clone(),
            w.remote_path.clone(),
            w.local_path.clone(),
            Arc::clone(&w.shared),
        )
    };
    let handle = ssh_handle(&registry, &session_id)?;
    edit_upload(&handle, &remote_path, &local_path, &shared).await
}

/// 停止某文件的自动同步（保留本地工作副本，不干预用户已打开的编辑器）
#[tauri::command]
pub fn sftp_edit_close(watches: State<'_, EditWatchRegistry>, watch_id: u32) -> Result<(), String> {
    let w = watches
        .watches
        .lock()
        .expect("edit watch registry poisoned")
        .remove(&watch_id)
        .ok_or_else(|| "该文件的同步任务已结束".to_string())?;
    let _ = w.shutdown_tx.send(true);
    Ok(())
}

/// 列出当前所有「编辑中」文件（面板重开时恢复状态展示，编辑器与同步不受面板关闭影响）
#[tauri::command]
pub fn sftp_edit_list(watches: State<'_, EditWatchRegistry>) -> Vec<EditInfo> {
    let map = watches
        .watches
        .lock()
        .expect("edit watch registry poisoned");
    let mut out: Vec<EditInfo> = map
        .values()
        .map(|w| EditInfo {
            watch_id: w.watch_id,
            session_id: w.session_id.clone(),
            remote_path: w.remote_path.clone(),
            local_path: w.local_path.to_string_lossy().into_owned(),
            file_name: w.file_name.clone(),
        })
        .collect();
    out.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    out
}

/// 应用启动时清空上次运行遗留的编辑工作副本（启动时不可能有活动同步任务，整体删除安全；
/// 本次运行期间创建的副本随任务停止保留，供用户在编辑器中继续操作）。
pub fn cleanup_edit_copies(app: &tauri::AppHandle) {
    if let Ok(data_dir) = app.path().app_data_dir() {
        let _ = std::fs::remove_dir_all(data_dir.join("remote-edit"));
    }
}
