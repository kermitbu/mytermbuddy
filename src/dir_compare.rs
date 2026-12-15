//! dir_compare —— 目录对比面板的后端支撑：为本机/远端文件计算流式 SHA-256 摘要。
//!
//! 该模块只负责「内容一致性判定」所需的文件摘要，不参与目录列举、穿梭传输与删除——
//! 这些能力分别复用 `local_fs` / `sftp` / `ferry` 的既有 command，保持后端模块边界清晰。
//!
//! 核心约束：摘要计算按 64KB 有界分块喂给哈希器，内存占用与文件大小无关；
//! 只有当两侧文件大小相同时前端才会调用本 command，最大限度减少哈希次数。

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Component, Path};
use tauri::State;
use tokio::io::AsyncReadExt;

use crate::session::SessionRegistry;
use crate::sftp::open_sftp;

/// 单次读取块大小：64KB 是流式的有界缓冲，与 ferry 的 COPY_CHUNK 同口径。
const HASH_CHUNK: usize = 64 * 1024;
/// 远端 SFTP 单请求超时（秒）：与 ferry 一致，避免慢链路被默认 10 秒超时误杀。
const SFTP_REQUEST_TIMEOUT_SECS: u64 = 60;
/// 路径长度上限（IPC 护栏）。
const MAX_PATH_LEN: usize = 4096;
/// 会话 id 长度上限（IPC 护栏）。
const MAX_SESSION_ID_LEN: usize = 64;

/// 对比端点描述：由前端传入，`local` 走本机文件系统，`remote` 走已登记的 SSH 会话。
///
/// 字段与前端 `DirCompareEndpointPayload` 严格对应（camelCase）。
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirCompareEndpoint {
    /// 端点类型：仅接受 `local` / `remote`，其它值一律拒绝。
    pub kind: String,
    /// 远端端点已就绪的会话 id（`ferry_prepare` 返回的会话 id 或已打开的 SSH 会话 id）。
    #[serde(default)]
    pub session_id: Option<String>,
    /// 展示名，仅用于错误信息上下文，不参与逻辑。
    #[serde(default)]
    pub display_name: String,
}

/// 计算单个文件内容的 SHA-256 十六进制摘要。
///
/// # 参数
/// - `endpoint`：文件路径所属的端点（本机或远端 SSH 会话）。
/// - `path`：文件绝对路径；本机侧会拒绝 NUL 与 `..` 组件，远端侧仅做长度护栏。
///   （`sftp` 端点的路径安全由 SFTP 服务端与既有 `sftp_*` command 同口径处理。）
///
/// # 返回
/// 64 位小写十六进制摘要字符串；文件打不开、读取失败或端点非法时返回 `Err`。
///
/// # 性能
/// async command：本地用 `tokio::fs::File`、远端用 SFTP channel，均按 64KB 分块读取，
/// 缓冲区一次性分配后循环复用，内存恒定；不把文件字节经 IPC 传给前端。
#[tauri::command]
pub async fn dir_compare_hash(
    registry: State<'_, SessionRegistry>,
    endpoint: DirCompareEndpoint,
    path: String,
) -> Result<String, String> {
    if path.is_empty() || path.len() > MAX_PATH_LEN {
        return Err("invalid path".into());
    }
    match endpoint.kind.as_str() {
        "local" => hash_local(&path).await,
        "remote" => hash_remote(&registry, &endpoint, &path).await,
        other => Err(format!("unknown endpoint kind: {other}")),
    }
}

/// 本机文件摘要：使用 tokio 异步文件 IO，避免阻塞 tokio worker 线程。
async fn hash_local(path: &str) -> Result<String, String> {
    // 路径护栏：与 local_fs::checked_path 同规则——拒绝 NUL 与上级目录组件，
    // 防止前端传入越界路径读到应用目录之外的文件。
    if path.contains('\0')
        || Path::new(path)
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("路径含非法组件".into());
    }
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("打开本地文件失败: {e}: {path}"))?;
    // 预分配 64KB 缓冲，循环里零堆分配。
    let mut buf = vec![0u8; HASH_CHUNK];
    let mut hasher = Sha256::new();
    loop {
        let read = file
            .read(&mut buf)
            .await
            .map_err(|e| format!("读取本地文件失败: {e}: {path}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex_digest(hasher.finalize()))
}

/// 远端文件摘要：复用会话底层 handle 新开一条 SFTP channel，读完即关闭，
/// 与 PTY / exec 互不干扰；不修改原 SSH 会话状态。
async fn hash_remote(
    registry: &SessionRegistry,
    endpoint: &DirCompareEndpoint,
    path: &str,
) -> Result<String, String> {
    let session_id = endpoint
        .session_id
        .as_deref()
        .ok_or_else(|| "远端端点缺少 sessionId".to_string())?;
    if session_id.is_empty() || session_id.len() > MAX_SESSION_ID_LEN {
        return Err("invalid session_id".into());
    }
    let handle = registry
        .get_ssh_handle(session_id)
        .ok_or_else(|| format!("远端会话未连接或已结束: {}", endpoint.display_name))?;
    let sftp = open_sftp(&handle).await?;
    // 与 ferry 同口径：慢链路/大文件不应因默认 10 秒请求超时被误杀。
    sftp.set_timeout(SFTP_REQUEST_TIMEOUT_SECS);
    let result = hash_via_sftp(&sftp, path).await;
    let _ = sftp.close().await;
    result
}

/// 在给定 SFTP 会话上分块读取并计算摘要。
async fn hash_via_sftp(
    sftp: &russh_sftp::client::SftpSession,
    path: &str,
) -> Result<String, String> {
    let mut file = sftp
        .open(path)
        .await
        .map_err(|e| format!("打开远端文件失败: {e}: {path}"))?;
    let mut buf = vec![0u8; HASH_CHUNK];
    let mut hasher = Sha256::new();
    loop {
        let read = file
            .read(&mut buf)
            .await
            .map_err(|e| format!("读取远端文件失败: {e}: {path}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex_digest(hasher.finalize()))
}

/// 把 32 字节摘要转成 64 位小写 hex 字符串，少量分配发生在冷路径，可接受。
fn hex_digest(digest: sha2::digest::Output<Sha256>) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in digest.iter() {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hash_local_matches_sha256_of_known_bytes() {
        let path = std::env::temp_dir().join(format!("myterm-dir-compare-{}", std::process::id()));
        std::fs::write(&path, b"hello world").unwrap();
        let got = hash_local(path.to_str().unwrap()).await.unwrap();
        // "hello world" 的标准 SHA-256
        assert_eq!(
            got,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn hex_digest_is_lower_case_64_chars() {
        let text = hex_digest(Sha256::digest(b"abc"));
        assert_eq!(text.len(), 64);
        assert!(text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[tokio::test]
    async fn hash_local_rejects_parent_dir() {
        assert!(hash_local("../secret").await.is_err());
    }
}
