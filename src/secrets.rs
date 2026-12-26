//! secrets —— 机密数据加密落盘
//!
//! 为凭据对（用户名+密码）、SSH 密钥私钥/元数据、known_hosts 等提供**加密存储**。
//! 设计（首版，可演进）：
//! - 单一密文文件 `secrets.bin`（位于 app_config_dir），整体为一个 JSON 对象：
//!   `{ "<namespace>": { "<key>": <Value> } }`，序列化后用主密钥 AES-256-GCM 加密。
//! - 主密钥 `master.key`（32 字节随机）与密文同目录；首版同机存放（标注：后续可升级到
//!   OS keyring 保存主密钥，进一步降低同机泄露面）。
//! - 每条记录加密用随机 12 字节 nonce，密文前端为 `nonce || ciphertext+tag`。
//! - 命名空间隔离：`credentials` / `keys` / `known_hosts` 等，前端与内部复用同一套 KV 接口。
//!
//! 安全约束（CODING_STANDARD）：日志禁止打印明文密码/私钥；IPC 仅本地回环，仍建议上层
//! 尽量做到「密码只在 Rust 内存、按 id 引用」，前端只拿脱敏元数据（见 M2/M3）。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager, State};

use crate::hosts::{list_host_records, HostRecord, HostState};

/// 密文文件名（整体加密的 KV JSON）
const SECRETS_FILE: &str = "secrets.bin";
/// 主密钥文件名（32 字节；首版与密文同目录）
const MASTER_FILE: &str = "master.key";
/// AES-256-GCM nonce 长度
const NONCE_LEN: usize = 12;

/// 加密存储引擎：持有主密钥与目录，提供命名空间 KV 操作。
pub struct SecretsStore {
    dir: PathBuf,
    master: [u8; 32],
}

impl SecretsStore {
    /// 初始化：确保目录存在并加载/创建主密钥。
    pub fn init(dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("create secrets dir failed: {e}"))?;
        let master = load_or_create_master(&dir)?;
        Ok(Self { dir, master })
    }

    fn file_path(&self) -> PathBuf {
        self.dir.join(SECRETS_FILE)
    }

    /// 读取并解密整个 KV Map；文件不存在/解密失败均返回空 Map（首次使用或损坏）。
    fn load_map(&self) -> Map<String, Value> {
        match std::fs::read(self.file_path()) {
            Ok(blob) => match decrypt(&blob, &self.master) {
                Ok(pt) => serde_json::from_slice::<Value>(&pt)
                    .ok()
                    .and_then(|v| v.as_object().cloned())
                    .unwrap_or_default(),
                Err(e) => {
                    log::warn!("secrets: decrypt failed ({e}); treating as empty");
                    Map::new()
                }
            },
            Err(_) => Map::new(),
        }
    }

    /// 序列化并加密写回整个 KV Map。
    fn save_map(&self, map: &Map<String, Value>) -> Result<(), String> {
        let pt = serde_json::to_vec(&Value::Object(map.clone()))
            .map_err(|e| format!("serialize secrets failed: {e}"))?;
        let blob = encrypt(&pt, &self.master)?;
        std::fs::write(self.file_path(), blob).map_err(|e| format!("write secrets failed: {e}"))
    }

    /// 取某命名空间下某键的值。
    pub fn get(&self, ns: &str, key: &str) -> Option<Value> {
        self.load_map().get(ns)?.as_object()?.get(key).cloned()
    }

    /// 写入/更新某命名空间下某键。
    pub fn set(&self, ns: &str, key: &str, val: Value) -> Result<(), String> {
        let mut map = self.load_map();
        let entry = map
            .entry(ns.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        entry
            .as_object_mut()
            .ok_or_else(|| format!("namespace {ns} is not an object"))?
            .insert(key.to_string(), val);
        self.save_map(&map)
    }

    /// 删除某命名空间下某键。
    pub fn remove(&self, ns: &str, key: &str) -> Result<(), String> {
        let mut map = self.load_map();
        if let Some(obj) = map.get_mut(ns).and_then(|v| v.as_object_mut()) {
            obj.remove(key);
        }
        self.save_map(&map)
    }

    /// 列出某命名空间下所有键。
    pub fn list(&self, ns: &str) -> Vec<String> {
        self.load_map()
            .get(ns)
            .and_then(|v| v.as_object())
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// 一次读盘 + 解密，取出整个命名空间的键值快照。
    ///
    /// 批量列举（`host_list` / `key_list` / `credential_list`）必须走这里：旧实现在循环里
    /// 逐条调用 `get`，每条都重新 `read(secrets.bin)` + AES 解密 + JSON 解析，
    /// N 条记录即 N 倍磁盘/CPU 开销，启动期拉取主机列表时尤为明显。
    pub fn namespace(&self, ns: &str) -> Map<String, Value> {
        self.load_map()
            .get(ns)
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default()
    }
}

/// 解析存储目录：跟随数据目录（`<data_dir>/secrets`）。
/// 这样便携（绿色）与自定义目录下，配置、数据库与机密始终在一起，整包可搬移。
fn secrets_dir(app: &AppHandle) -> PathBuf {
    crate::config::resolve_data_dir(app).join("secrets")
}

/// 旧应用标识的配置目录名。
///
/// 0.9.0 起标识由 `com.myterm.app` 改为 `com.myterm.terminal`，`app_config_dir` 随之变化，
/// 旧目录里的 `secrets.bin`（凭据对 / 私钥 / known_hosts）不会自动跟随。若不迁移，
/// 用户保存过密码的主机点开会因「凭据不存在」直接连接失败。
const LEGACY_IDENTIFIER: &str = "com.myterm.app";

/// 首次打开加密存储时，把历史位置的 `master.key` + `secrets.bin` 搬到当前数据目录。
///
/// 候选来源按新到旧：
/// 1. 当前应用标识的配置目录（0.9.0–0.9.3 的存储位置）；
/// 2. 旧标识 `com.myterm.app` 的配置目录（0.9.0 之前）。
///
/// 只在目标目录还没有 `secrets.bin` 时执行，避免覆盖新版已写入的数据；
/// 主密钥与密文必须成对复制，否则密文解不开。
fn migrate_legacy_secrets(app: &AppHandle, dir: &Path) {
    if dir.join(SECRETS_FILE).exists() {
        return;
    }
    let Ok(config_dir) = app.path().app_config_dir() else {
        return;
    };
    let mut sources = vec![config_dir.join("secrets")];
    if let Some(parent) = config_dir.parent() {
        sources.push(parent.join(LEGACY_IDENTIFIER).join("secrets"));
    }
    for source in sources {
        // 数据目录本身可能就是候选路径（自定义目录指到同处时），无需自搬
        if source == dir {
            continue;
        }
        if !source.join(SECRETS_FILE).is_file() || !source.join(MASTER_FILE).is_file() {
            continue;
        }
        let copied = std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::copy(source.join(MASTER_FILE), dir.join(MASTER_FILE)))
            .and_then(|_| std::fs::copy(source.join(SECRETS_FILE), dir.join(SECRETS_FILE)));
        match copied {
            Ok(_) => {
                log::info!("secrets: 已迁移 {}", source.display());
                cleanup_source(&source);
            }
            // 迁移失败不影响后续使用：只是仍读不到旧凭据，用户可重新填写
            Err(e) => log::warn!("secrets: 从 {} 迁移失败: {e}", source.display()),
        }
        return;
    }
}

/// 清理迁移后的来源目录。
///
/// - 来源是 `com.myterm.app/secrets`：旧版本已停止发布，连同空 `config.json` 与空目录一起清理；
/// - 来源是当前标识的 `secrets`：只删该子目录，保留上层配置目录（WebView 缓存等仍在用）。
///   旧进程占用文件导致删除失败时只记日志，不影响新版本使用。
fn cleanup_source(source: &Path) {
    let legacy_identifier = std::ffi::OsStr::new(LEGACY_IDENTIFIER);
    let is_old_identifier = source
        .parent()
        .and_then(|p| p.file_name())
        .is_some_and(|name| name == legacy_identifier);
    if let Err(e) = std::fs::remove_dir_all(source) {
        log::warn!("secrets: 清理 {} 失败: {e}", source.display());
        return;
    }
    if !is_old_identifier {
        return;
    }
    let Some(parent) = source.parent() else {
        return;
    };
    // 只删确定为空的旧配置文件，避免误删用户手动放入的内容
    let legacy_json = parent.join("config.json");
    if legacy_json
        .metadata()
        .map(|m| m.len() == 0)
        .unwrap_or(false)
    {
        let _ = std::fs::remove_file(&legacy_json);
    }
    // remove_dir 仅在目录为空时成功，非空则保留
    if std::fs::remove_dir(parent).is_ok() {
        log::info!("secrets: 已清理旧标识目录 {}", parent.display());
    }
}

/// 便捷：按 AppHandle 打开存储（命令入口与内部模块共用；文件小，每次操作读写在可接受范围）。
pub fn open(app: &AppHandle) -> Result<SecretsStore, String> {
    let dir = secrets_dir(app);
    migrate_legacy_secrets(app, &dir);
    SecretsStore::init(dir)
}

/// 当前毫秒时间戳（元数据 `created_at` 用）。
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 加载或创建 32 字节主密钥。
fn load_or_create_master(dir: &Path) -> Result<[u8; 32], String> {
    let p = dir.join(MASTER_FILE);
    if let Ok(bytes) = std::fs::read(&p) {
        if bytes.len() == 32 {
            let mut m = [0u8; 32];
            m.copy_from_slice(&bytes);
            return Ok(m);
        }
        return Err("master.key corrupt (len != 32)".into());
    }
    let rng = SystemRandom::new();
    let mut m = [0u8; 32];
    rng.fill(&mut m).map_err(|_| "rng failed".to_string())?;
    std::fs::write(&p, m).map_err(|e| format!("write master.key failed: {e}"))?;
    Ok(m)
}

/// AES-256-GCM 加密：返回 `nonce(12) || ciphertext+tag`。
fn encrypt(plaintext: &[u8], master: &[u8; 32]) -> Result<Vec<u8>, String> {
    let ubk =
        UnboundKey::new(&AES_256_GCM, master).map_err(|_| "aead key init failed".to_string())?;
    let key = LessSafeKey::new(ubk);
    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| "rng failed".to_string())?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| "encrypt failed".to_string())?;
    let mut blob = Vec::with_capacity(NONCE_LEN + in_out.len());
    blob.extend_from_slice(&nonce_bytes);
    blob.extend_from_slice(&in_out);
    Ok(blob)
}

/// AES-256-GCM 解密：输入 `nonce(12) || ciphertext+tag`。
fn decrypt(blob: &[u8], master: &[u8; 32]) -> Result<Vec<u8>, String> {
    if blob.len() < NONCE_LEN {
        return Err("ciphertext too short".into());
    }
    let (n, ct) = blob.split_at(NONCE_LEN);
    let ubk =
        UnboundKey::new(&AES_256_GCM, master).map_err(|_| "aead key init failed".to_string())?;
    let key = LessSafeKey::new(ubk);
    let nonce = Nonce::try_assume_unique_for_key(n).map_err(|_| "bad nonce".to_string())?;
    let mut buf = ct.to_vec();
    let pt = key
        .open_in_place(nonce, Aad::empty(), &mut buf)
        .map_err(|_| "decrypt failed".to_string())?;
    Ok(pt.to_vec())
}

// --- Tauri commands（前端与内部共用 KV 接口） ---

/// 读取某命名空间下某键的值（无则 null）。
#[tauri::command]
pub fn secret_kv_get(app: AppHandle, ns: String, k: String) -> Option<Value> {
    open(&app).ok()?.get(&ns, &k)
}

/// 写入/更新某命名空间下某键。
#[tauri::command]
pub fn secret_kv_set(app: AppHandle, ns: String, k: String, v: Value) -> Result<(), String> {
    open(&app)?.set(&ns, &k, v)
}

/// 删除某命名空间下某键。
#[tauri::command]
pub fn secret_kv_remove(app: AppHandle, ns: String, k: String) -> Result<(), String> {
    open(&app)?.remove(&ns, &k)
}

/// 列出某命名空间下所有键。
#[tauri::command]
pub fn secret_kv_list(app: AppHandle, ns: String) -> Vec<String> {
    open(&app).map(|s| s.list(&ns)).unwrap_or_default()
}

// --- 凭据对库：`credentials` 命名空间，列表脱敏（不回传明文密码） ---

/// 凭据对元数据（脱敏：仅暴露是否含密码，不回传明文）。
#[derive(serde::Serialize)]
pub struct CredentialMeta {
    pub id: String,
    pub username: String,
    pub has_password: bool,
    pub bindings: Vec<String>,
    pub created_at: u64,
}

fn bindings_of(v: &Value) -> Vec<String> {
    v.get("bindings")
        .and_then(|x| serde_json::from_value(x.clone()).ok())
        .unwrap_or_default()
}

/// 列出所有凭据对（脱敏）。
#[tauri::command]
pub fn credential_list(app: AppHandle) -> Result<Vec<CredentialMeta>, String> {
    let store = open(&app)?;
    let mut out = Vec::new();
    // 一次读盘解密整个命名空间：循环里逐条 get 会重复 N 次文件读取 + AES 解密
    for (id, v) in store.namespace("credentials") {
        out.push(CredentialMeta {
            id: v
                .get("id")
                .and_then(|x| x.as_str())
                .unwrap_or(&id)
                .to_string(),
            username: v
                .get("username")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            has_password: v
                .get("password")
                .and_then(|x| x.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false),
            bindings: bindings_of(&v),
            created_at: v.get("created_at").and_then(|x| x.as_u64()).unwrap_or(0),
        });
    }
    Ok(out)
}

/// 新建 / 更新凭据对（用户名 + 密码，加密落盘）。
/// 覆盖已存在 id 时保留既有 `bindings` 与 `created_at`，避免二次编辑密码导致主机绑定或创建时间丢失。
#[tauri::command]
pub fn credential_create(
    app: AppHandle,
    id: String,
    username: String,
    password: String,
) -> Result<CredentialMeta, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("invalid credential id".into());
    }
    if username.len() > 256 || password.len() > 1024 {
        return Err("credential field too long".into());
    }
    let store = open(&app)?;
    let existing = store.get("credentials", &id);
    let bindings = existing.as_ref().map(bindings_of).unwrap_or_default();
    let created_at = existing
        .as_ref()
        .and_then(|v| v.get("created_at").and_then(|x| x.as_u64()))
        .unwrap_or_else(now_ms);
    let val = serde_json::json!({
        "id": id,
        "username": username,
        "password": password,
        "bindings": bindings,
        "created_at": created_at,
    });
    store.set("credentials", &id, val)?;
    Ok(CredentialMeta {
        id,
        username,
        has_password: !password.is_empty(),
        bindings,
        created_at,
    })
}

/// 删除凭据对。
#[tauri::command]
pub fn credential_delete(app: AppHandle, id: String) -> Result<(), String> {
    open(&app)?.remove("credentials", &id)
}

/// 取凭据对详情（含明文密码）。用途：连接时由 Rust 内存取用；主机弹窗回显 /
/// 二次编辑已存密码时前端按需临时取用（不落盘、不常驻）。
#[tauri::command]
pub fn credential_get(app: AppHandle, id: String) -> Result<Value, String> {
    open(&app)?
        .get("credentials", &id)
        .ok_or_else(|| format!("凭据 {id} 不存在"))
}

// --- 密码库导出（JSON 格式） ---

/// 导出 JSON 中的主机对象：覆盖添加/编辑主机弹窗全部可填选字段
/// （不含 `hostId` / `createdAt` 等非表单字段）；敏感字段由加密 KV 解密后填入。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct HostExport {
    name: String,
    remark: String,
    group: String,
    address: String,
    port: u16,
    username: String,
    host_type: String,
    auth_method: String,
    key_id: String,
    credential_id: String,
    password: String,
    key_data: String,
    key_passphrase: String,
    default_path: String,
    x11_forwarding: bool,
    x11_display: String,
    x11_cookie: String,
    icon: Option<i64>,
    icon_color: String,
}

/// 导出 JSON 中的凭据项：绑定主机收在 `hosts` 数组里，明文密码每条凭据只出现一次。
#[derive(serde::Serialize)]
struct CredentialExport {
    name: String,
    username: String,
    password: String,
    hosts: Vec<HostExport>,
}

impl From<&HostRecord> for HostExport {
    fn from(h: &HostRecord) -> Self {
        Self {
            name: h.name.clone(),
            remark: h.remark.clone(),
            group: h.group_path.clone(),
            address: h.address.clone(),
            port: h.port,
            username: h.username.clone(),
            host_type: h.host_type.clone(),
            auth_method: h.auth_method.clone(),
            key_id: h.key_id.clone(),
            credential_id: h.credential_id.clone(),
            password: h.password.clone(),
            key_data: h.key_data.clone(),
            key_passphrase: h.key_passphrase.clone(),
            default_path: h.default_path.clone(),
            x11_forwarding: h.x11_forwarding,
            x11_display: h.x11_display.clone(),
            x11_cookie: h.x11_cookie.clone(),
            icon: h.icon,
            icon_color: h.icon_color.clone(),
        }
    }
}

/// 把密码库凭据与绑定主机拼成格式化 JSON（2 空格缩进）：按凭据名称（id）排序，
/// 每条凭据一项，绑定的 SSH 主机按主机列表顺序归入 `hosts`，未绑定主机则为空数组。
/// 密码库为空时返回空串，前端据此提示空状态并跳过预览弹窗。
fn format_json_export(creds: &Map<String, Value>, hosts: &[HostRecord]) -> Result<String, String> {
    if creds.is_empty() {
        return Ok(String::new());
    }
    let mut ids: Vec<&String> = creds.keys().collect();
    ids.sort();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let v = &creds[id];
        let username = v.get("username").and_then(|x| x.as_str()).unwrap_or("");
        let password = v.get("password").and_then(|x| x.as_str()).unwrap_or("");
        let bound: Vec<HostExport> = hosts
            .iter()
            .filter(|h| h.host_type == "ssh" && h.credential_id == *id)
            .map(HostExport::from)
            .collect();
        out.push(CredentialExport {
            name: id.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            hosts: bound,
        });
    }
    serde_json::to_string_pretty(&out).map_err(|e| format!("序列化导出内容失败: {e}"))
}

/// 一次读盘解密取凭据与主机敏感凭据，合并绑定主机后拼装 JSON 导出文本；
/// 明文只在调用方内存里短暂存在，不写日志。
fn build_json_export(app: &AppHandle, state: &HostState) -> Result<String, String> {
    let store = open(app)?;
    // 两个命名空间共用同一次读盘 + 解密结果，避免重复读取 secrets.bin
    let map = store.load_map();
    let empty = Map::new();
    let creds = map
        .get("credentials")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty);
    let host_secrets = map
        .get(crate::hosts::HOST_SECRET_NS)
        .and_then(|v| v.as_object())
        .unwrap_or(&empty);
    let mut hosts = list_host_records(state)?;
    crate::hosts::merge_secret_fields(&mut hosts, host_secrets);
    format_json_export(creds, &hosts)
}

/// 生成 JSON 格式的密码库导出文本（含凭据与主机明文，供前端预览 / 复制）；
/// 密码库为空返回空串。
#[tauri::command]
pub fn credential_export_json(
    app: AppHandle,
    state: State<'_, HostState>,
) -> Result<String, String> {
    build_json_export(&app, &state)
}

/// 把 JSON 格式的导出内容写入用户选定的文件（路径来自前端原生保存对话框）。
#[tauri::command]
pub fn credential_export_save(
    app: AppHandle,
    state: State<'_, HostState>,
    path: String,
) -> Result<(), String> {
    let text = build_json_export(&app, &state)?;
    std::fs::write(&path, text.as_bytes()).map_err(|e| format!("写入导出文件失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造一条字段齐全的绑定主机，敏感字段按 `host_list` 合并后的形态直接赋值。
    fn bound_host(host_id: &str, name: &str, address: &str) -> HostRecord {
        HostRecord {
            host_id: host_id.into(),
            name: name.into(),
            remark: "开发环境".into(),
            group_path: "prod".into(),
            host_type: "ssh".into(),
            address: address.into(),
            port: 2222,
            username: "deploy".into(),
            auth_method: "credential".into(),
            key_id: "key-1".into(),
            credential_id: "ops".into(),
            icon: Some(0xf31a),
            icon_color: "#89b4fa".into(),
            x11_forwarding: true,
            x11_display: "127.0.0.1:0.0".into(),
            default_path: "~/projects".into(),
            password: "host-pw".into(),
            key_data: "-----BEGIN KEY-----".into(),
            key_passphrase: "passphrase".into(),
            x11_cookie: "cookie".into(),
        }
    }

    #[test]
    fn format_json_export_groups_all_host_fields_and_keeps_unbound() {
        let mut creds = Map::new();
        creds.insert(
            "ops".into(),
            serde_json::json!({"username": "root", "password": "ops-secret"}),
        );
        creds.insert(
            "solo".into(),
            serde_json::json!({"username": "admin", "password": "secret"}),
        );
        let mut hosts = vec![bound_host("h1", "Web Server", "10.0.0.1")];
        let mut second = bound_host("h2", "DB", "db.local");
        second.port = 2200;
        hosts.push(second);
        // 非 SSH 主机即使带 credentialId 也不计入绑定主机
        let mut other = bound_host("h3", "Other", "other.local");
        other.host_type = "local".into();
        hosts.push(other);

        let text = format_json_export(&creds, &hosts).unwrap();
        // 预览与落盘文本为格式化 JSON（2 空格缩进）
        assert!(text.contains("\n  {\n"));
        let parsed: Value = serde_json::from_str(&text).unwrap();
        let arr = parsed.as_array().unwrap();
        // 按凭据名称排序：ops 在 solo 前
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["name"], "ops");
        assert_eq!(arr[0]["username"], "root");
        assert_eq!(arr[0]["password"], "ops-secret");
        let ops_hosts = arr[0]["hosts"].as_array().unwrap();
        assert_eq!(ops_hosts.len(), 2);
        assert_eq!(ops_hosts[0]["address"], "10.0.0.1");
        assert_eq!(ops_hosts[1]["address"], "db.local");
        assert_eq!(ops_hosts[1]["port"], 2200);
        // 导出主机对象的全部 19 个字段与值
        let h = &ops_hosts[0];
        let obj = h.as_object().unwrap();
        assert_eq!(obj.len(), 19);
        assert_eq!(h["name"], "Web Server");
        assert_eq!(h["remark"], "开发环境");
        assert_eq!(h["group"], "prod");
        assert_eq!(h["address"], "10.0.0.1");
        assert_eq!(h["port"], 2222);
        assert_eq!(h["username"], "deploy");
        assert_eq!(h["hostType"], "ssh");
        assert_eq!(h["authMethod"], "credential");
        assert_eq!(h["keyId"], "key-1");
        assert_eq!(h["credentialId"], "ops");
        assert_eq!(h["password"], "host-pw");
        assert_eq!(h["keyData"], "-----BEGIN KEY-----");
        assert_eq!(h["keyPassphrase"], "passphrase");
        assert_eq!(h["defaultPath"], "~/projects");
        assert_eq!(h["x11Forwarding"], true);
        assert_eq!(h["x11Display"], "127.0.0.1:0.0");
        assert_eq!(h["x11Cookie"], "cookie");
        assert_eq!(h["icon"], 0xf31a);
        assert_eq!(h["iconColor"], "#89b4fa");
        // 未绑定主机的凭据 hosts 为空数组
        assert_eq!(arr[1]["name"], "solo");
        assert_eq!(arr[1]["username"], "admin");
        assert_eq!(arr[1]["password"], "secret");
        assert_eq!(arr[1]["hosts"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn format_json_export_escapes_special_chars_and_unbound_is_empty_array() {
        let mut creds = Map::new();
        creds.insert(
            "solo".into(),
            serde_json::json!({
                "username": "ad\"min\\中文<tag>",
                "password": "line1\nline2\t\"quoted\"\\",
            }),
        );
        let text = format_json_export(&creds, &[]).unwrap();
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed[0]["username"], "ad\"min\\中文<tag>");
        assert_eq!(parsed[0]["password"], "line1\nline2\t\"quoted\"\\");
        assert_eq!(parsed[0]["hosts"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn format_json_export_returns_empty_string_for_empty_vault() {
        assert_eq!(format_json_export(&Map::new(), &[]).unwrap(), "");
    }
}
