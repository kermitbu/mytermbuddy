//! session::sftp —— Phase 6 M5：SFTP 远程文件管理器。
//!
//! 复用 M1b（Phase 6）暴露的 russh Handle 在同一 SSH 连接上开独立的 SFTP subsystem channel，
//! 与 PTY 交互式会话 / exec 推送公钥互不干扰。每次操作新建一个 SFTP channel（开销小，操作完即回收）。
//! 命令均为 `async fn`（Tauri 2 原生支持），直接 `.await` russh 的异步 API（无需 block_on）。

use russh::client::Handle;
use russh_sftp::client::SftpSession;
use serde::Serialize;
use std::sync::Arc;
use tauri::State;
use tokio::io::AsyncWriteExt;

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
async fn open_sftp(handle: &Handle<SshHandler>) -> Result<SftpSession, String> {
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
        out.push(SftpEntry {
            name: entry.file_name(),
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

/// 删除远程文件或目录（按元数据类型自动选择 remove_file / remove_dir；空目录才可被删）。
#[tauri::command]
pub async fn sftp_remove(
    registry: State<'_, SessionRegistry>,
    session_id: String,
    path: String,
) -> Result<(), String> {
    let handle = ssh_handle(&registry, &session_id)?;
    let sftp = open_sftp(&handle).await?;
    let meta = sftp.metadata(&path).await;
    let result = match meta {
        Ok(m) if m.file_type().is_dir() => sftp.remove_dir(&path).await,
        _ => sftp.remove_file(&path).await,
    };
    result.map_err(|e| format!("删除失败: {e}"))?;
    let _ = sftp.close().await;
    Ok(())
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
