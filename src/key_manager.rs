//! key_manager —— SSH 密钥管理
//!
//! 密钥元数据 + 私钥存于加密存储 `keys` 命名空间（整体 secrets.bin 已 AES-256-GCM 加密，
//! 私钥本体无需再设 passphrase，避免双重加密复杂度）。提供生成 / 导入 / 列表 / 详情 / 删除 / 推送公钥。

use std::time::{SystemTime, UNIX_EPOCH};

use ring::rand::SecureRandom;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::{Algorithm, HashAlg, LineEnding};
use russh::keys::PrivateKey;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::secrets;
use crate::session::SessionRegistry;

/// 密钥元数据（脱敏，不回传私钥）
#[derive(serde::Serialize)]
pub struct KeyMeta {
    pub id: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub comment: String,
    pub bindings: Vec<String>,
    pub created_at: u64,
}

/// 密钥详情（含私钥，仅连接/登录/推送时取用）
#[derive(serde::Serialize)]
pub struct KeyDetail {
    pub id: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub comment: String,
    pub public_key: String,
    pub private_key: String,
    pub bindings: Vec<String>,
    pub created_at: u64,
}

/// 算法枚举 → 简短字符串（用于前端徽标）
fn alg_name(alg: &Algorithm) -> String {
    match alg {
        Algorithm::Ed25519 => "ed25519".to_string(),
        Algorithm::Rsa { .. } => "rsa".to_string(),
        Algorithm::Ecdsa { curve } => format!("ecdsa-{curve:?}"),
        Algorithm::Dsa => "dsa".to_string(),
        Algorithm::SkEd25519 => "sk-ed25519".to_string(),
        Algorithm::SkEcdsaSha2NistP256 => "sk-ecdsa".to_string(),
        _ => format!("{alg:?}"),
    }
}

/// 从私钥解析元数据（algorithm / fingerprint / public_key）
fn extract_meta(private: &PrivateKey) -> Result<(String, String, String), String> {
    let algorithm = alg_name(
        &private
            .key_data()
            .algorithm()
            .map_err(|e| format!("读取算法失败: {e}"))?,
    );
    let public = private
        .public_key()
        .to_openssh()
        .map_err(|e| format!("导出公钥失败: {e}"))?;
    let fingerprint = private.fingerprint(HashAlg::Sha256).to_string();
    Ok((algorithm, fingerprint, public))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn bindings_of(v: &Value) -> Vec<String> {
    v.get("bindings")
        .and_then(|x| serde_json::from_value(x.clone()).ok())
        .unwrap_or_default()
}

fn meta_of(v: &Value, fallback_id: &str) -> KeyMeta {
    KeyMeta {
        id: v
            .get("id")
            .and_then(|x| x.as_str())
            .unwrap_or(fallback_id)
            .to_string(),
        algorithm: v
            .get("algorithm")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        fingerprint: v
            .get("fingerprint")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        comment: v
            .get("comment")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        bindings: bindings_of(v),
        created_at: v.get("created_at").and_then(|x| x.as_u64()).unwrap_or(0),
    }
}

/// 生成一个密钥对（ed25519 / rsa；其它类型请用导入）。
#[tauri::command]
pub fn key_generate(
    app: AppHandle,
    id: String,
    key_type: String,
    comment: String,
) -> Result<KeyMeta, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("invalid key id".into());
    }
    let private = match key_type.as_str() {
        // Ed25519：ring 生成 32 字节种子（ring 不支持 RSA 密钥生成）
        "ed25519" => {
            let rng = ring::rand::SystemRandom::new();
            let mut seed = [0u8; 32];
            rng.fill(&mut seed).map_err(|_| "rng failed".to_string())?;
            PrivateKey::from(Ed25519Keypair::from_seed(&seed))
        }
        // RSA：复用 russh 已开启的 ssh-key rsa 特性，固定 4096 位（生成较慢，前端有 busy 态）
        "rsa" => PrivateKey::random(
            &mut rand::rng(),
            Algorithm::Rsa {
                hash: Some(HashAlg::Sha256),
            },
        )
        .map_err(|e| format!("生成 RSA 私钥失败: {e}"))?,
        other => return Err(format!("不支持的密钥类型: {other}")),
    };

    let (algorithm, fingerprint, public_key) = extract_meta(&private)?;
    let private_key = private
        .to_openssh(LineEnding::LF)
        .map_err(|e| format!("序列化私钥失败: {e}"))?
        .to_string();

    let created_at = now_ms();
    let val = json!({
        "id": id,
        "algorithm": algorithm,
        "fingerprint": fingerprint,
        "comment": comment,
        "public_key": public_key,
        "private_key": private_key,
        "bindings": [],
        "created_at": created_at,
    });
    let meta = meta_of(&val, &id);
    secrets::open(&app)?.set("keys", &id, val)?;
    Ok(meta)
}

/// 导入私钥（支持 OpenSSH/PEM；加密私钥需提供 passphrase）。解析后归一为未加密 OpenSSH
/// 格式存储（secrets.bin 已整体加密）。
#[tauri::command]
pub fn key_import(
    app: AppHandle,
    id: String,
    private_key_data: String,
    passphrase: Option<String>,
    comment: String,
) -> Result<KeyMeta, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("invalid key id".into());
    }
    let private = russh::keys::load_secret_key(&private_key_data, passphrase.as_deref())
        .map_err(|e| format!("解析私钥失败: {e}"))?;
    let (algorithm, fingerprint, public_key) = extract_meta(&private)?;
    let private_key = private
        .to_openssh(LineEnding::LF)
        .map_err(|e| format!("序列化私钥失败: {e}"))?
        .to_string();

    let created_at = now_ms();
    let val = json!({
        "id": id,
        "algorithm": algorithm,
        "fingerprint": fingerprint,
        "comment": comment,
        "public_key": public_key,
        "private_key": private_key,
        "bindings": [],
        "created_at": created_at,
    });
    let meta = meta_of(&val, &id);
    secrets::open(&app)?.set("keys", &id, val)?;
    Ok(meta)
}

/// 列出所有密钥（脱敏）。
#[tauri::command]
pub fn key_list(app: AppHandle) -> Result<Vec<KeyMeta>, String> {
    let store = secrets::open(&app)?;
    let mut out = Vec::new();
    // 一次读盘解密整个命名空间：循环里逐条 get 会重复 N 次文件读取 + AES 解密
    for (id, v) in store.namespace("keys") {
        out.push(meta_of(&v, &id));
    }
    Ok(out)
}

/// 取密钥详情（含私钥，仅连接/登录/推送时取用）。
#[tauri::command]
pub fn key_get(app: AppHandle, id: String) -> Result<KeyDetail, String> {
    let v = secrets::open(&app)?
        .get("keys", &id)
        .ok_or_else(|| format!("密钥 {id} 不存在"))?;
    Ok(KeyDetail {
        id: v
            .get("id")
            .and_then(|x| x.as_str())
            .unwrap_or(&id)
            .to_string(),
        algorithm: v
            .get("algorithm")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        fingerprint: v
            .get("fingerprint")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        comment: v
            .get("comment")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        public_key: v
            .get("public_key")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        private_key: v
            .get("private_key")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        bindings: bindings_of(&v),
        created_at: v.get("created_at").and_then(|x| x.as_u64()).unwrap_or(0),
    })
}

/// 删除密钥。
#[tauri::command]
pub fn key_delete(app: AppHandle, id: String) -> Result<(), String> {
    secrets::open(&app)?.remove("keys", &id)
}

/// 推送公钥到远端 `authorized_keys`（复用 M1b 暴露的 SSH Handle 开 exec channel，不影响 PTY 会话）。
#[tauri::command]
pub async fn key_push(
    app: AppHandle,
    session_id: String,
    key_id: String,
) -> Result<String, String> {
    let v = secrets::open(&app)?
        .get("keys", &key_id)
        .ok_or_else(|| format!("密钥 {key_id} 不存在"))?;
    let public_key = v
        .get("public_key")
        .and_then(|x| x.as_str())
        .ok_or_else(|| format!("密钥 {key_id} 缺少公钥"))?
        .to_string();

    let registry = app.state::<SessionRegistry>();
    let handle = registry
        .get_ssh_handle(&session_id)
        .ok_or_else(|| "目标会话未连接或已结束（无法推送公钥）".to_string())?;

    let mut chan = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("开通道失败: {e}"))?;

    // 单引号转义，避免公钥注释中的单引号破坏命令；幂等追加（已存在则跳过）
    let safe = public_key.replace('\'', "'\\''");
    let cmd = format!(
        "mkdir -p ~/.ssh && chmod 700 ~/.ssh && grep -qxF '{safe}' ~/.ssh/authorized_keys 2>/dev/null || printf '%s\\n' '{safe}' >> ~/.ssh/authorized_keys; chmod 600 ~/.ssh/authorized_keys"
    );
    chan.exec(true, cmd)
        .await
        .map_err(|e| format!("执行失败: {e}"))?;

    let mut out = String::new();
    loop {
        match chan.wait().await {
            Some(russh::ChannelMsg::Data { data }) => {
                if let Ok(s) = std::str::from_utf8(&data) {
                    out.push_str(s);
                }
            }
            Some(russh::ChannelMsg::Close | russh::ChannelMsg::Eof) | None => break,
            _ => {}
        }
    }
    Ok(out)
}

/// 把主机 id 追加到某密钥的 `bindings`（去重），用于面板展示「该密钥绑定了几个主机」。
/// 非命令内部函数：由 `create_ssh_session` 在建立连接时调用。失败静默（不影响主连接）。
pub fn add_key_binding(app: &AppHandle, key_id: &str, host_id: &str) {
    let store = match secrets::open(app) {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut v = match store.get("keys", key_id) {
        Some(v) => v,
        None => return,
    };
    let arr = match v.get_mut("bindings").and_then(|x| x.as_array_mut()) {
        Some(a) => a,
        None => return,
    };
    if !arr.iter().any(|e| e.as_str() == Some(host_id)) {
        arr.push(serde_json::Value::String(host_id.to_string()));
    }
    let _ = store.set("keys", key_id, v);
}
