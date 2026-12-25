//! sftp_endpoint —— 按需建立无 PTY 的 SSH 连接，供文件穿梭等 SFTP 操作复用。
//!
//! 文件穿梭的某一端可能是已打开的 SSH 会话，也可能是连接管理里的主机。
//! 后者不需要终端，只需要一个能开 SFTP channel 的底层 Handle：`sftp_prepare`
//! 完成 TCP + 认证后把 Handle 登记进 `SessionRegistry`，返回 `ep_` 前缀的临时
//! session id；前端用完调用 `sftp_release` 摘除。
//!
//! 临时连接不进入 `SessionManager` 快照、不开 PTY、不推 session-ended，
//! 也不启用 X11 —— 只用于 SFTP 传输，显示转发没有意义。

use serde::Deserialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, State};

use crate::session::ssh::{self, SshConnectParams};
use crate::session::SessionRegistry;

/// 无 PTY 连接的最大等待时间，防止异常主机让 `sftp_prepare` 永久挂住。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// 临时 session id 前缀：`sftp_release` 只回收这一前缀的 handle，绝不误关用户打开的会话。
const SESSION_PREFIX: &str = "ep_";
/// 临时 session id 序号：同一毫秒内多个子标签连接同一主机时也要拿到不同 id，
/// 否则后登记的 handle 会覆盖先登记的，回收时误摘别人的连接。
static SESSION_SEQ: AtomicU64 = AtomicU64::new(0);

/// 临时 SFTP 端点的公钥引用：前端按 camelCase 收发，再转换成会话模块共享的 `PublicKeyRef`。
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SftpPublicKeyRef {
    #[serde(default)]
    key_id: Option<String>,
    #[serde(default)]
    key_data: Option<String>,
    #[serde(default)]
    passphrase: Option<String>,
}

impl From<SftpPublicKeyRef> for ssh::PublicKeyRef {
    fn from(value: SftpPublicKeyRef) -> Self {
        Self {
            key_id: value.key_id,
            key_data: value.key_data,
            passphrase: value.passphrase,
        }
    }
}

/// SFTP 端点：可能是已打开的会话（session_id 存在），也可能是待按需连接的主机。
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpEndpoint {
    /// 已连接会话 id；有值且 handle 存在时直接复用，不再建连。
    #[serde(default)]
    pub session_id: Option<String>,
    /// 主机 id（用于生成临时 session id）。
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
    /// 公钥认证引用（keyId / keyData 二选一）。
    #[serde(default)]
    pub public_key: Option<SftpPublicKeyRef>,
}

/// 准备 SFTP 端点：已有会话直接复用 handle，否则建立无 PTY 的 SSH 连接。
///
/// 这是 async command：必须等待 TCP + 认证完成才能返回 session id 给前端列目录/传输，
/// handler 本身不阻塞 worker（await 期间让出线程）。连接只登记 `ssh_handles`，
/// 不进 SessionManager 快照、不开 PTY、不产生终端 tab。
///
/// # 参数
/// - `endpoint`：已连接会话 id 或主机连接参数（见 [`SftpEndpoint`]）。
///
/// # 返回
/// 可用于 `sftp_list` / `dir_compare_transfer_start` 的临时 session id。
#[tauri::command]
pub async fn sftp_prepare(
    app: AppHandle,
    registry: State<'_, SessionRegistry>,
    endpoint: SftpEndpoint,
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
        default_path: None,
        x11: None,
    };
    let handle = match tokio::time::timeout(
        CONNECT_TIMEOUT,
        ssh::connect_sftp_endpoint(&app, &params),
    )
    .await
    {
        Ok(Ok(handle)) => handle,
        Ok(Err(err)) => return Err(err),
        Err(_) => return Err("SSH 连接超时".into()),
    };
    let session_id = format!(
        "{SESSION_PREFIX}{}_{}",
        now_millis(),
        SESSION_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    registry.attach_ssh_handle(&session_id, Arc::clone(&handle));
    Ok(session_id)
}

/// 回收临时 SFTP 连接。只接受 `ep_` 前缀，避免误关用户打开的 SSH 会话。
///
/// 这里不调用 `Handle::disconnect`：drop 掉最后一个 Arc 后 russh 的 msg sender 关闭，
/// 其 session.run 自然退出并释放 TCP；sync command 内无法 await。
#[tauri::command]
pub fn sftp_release(
    registry: State<'_, SessionRegistry>,
    session_id: String,
) -> Result<(), String> {
    if !session_id.starts_with(SESSION_PREFIX) || session_id.len() > 64 {
        return Err("invalid sftp session_id".into());
    }
    registry.detach_ssh_handle(&session_id);
    Ok(())
}

/// 单调时间戳（毫秒）：仅用于临时 session id 去重，不需要日历语义。
fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
