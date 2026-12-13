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
use tauri::{AppHandle, Manager};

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

/// 解析存储目录：优先 app_config_dir，失败回退临时目录。
fn secrets_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("secrets")
}

/// 旧应用标识的配置目录名。
///
/// 0.9.0 起标识由 `com.myterm.app` 改为 `com.myterm.terminal`，`app_config_dir` 随之变化，
/// 旧目录里的 `secrets.bin`（凭据对 / 私钥 / known_hosts）不会自动跟随。若不迁移，
/// 用户保存过密码的主机点开会因「凭据不存在」直接连接失败。
const LEGACY_IDENTIFIER: &str = "com.myterm.app";

/// 首次打开加密存储时，把旧标识目录下的 `master.key` + `secrets.bin` 搬到新目录。
///
/// 只在「新目录还没有 secrets.bin」时执行：新版一旦写过密文就不允许被旧文件覆盖。
/// 主密钥与密文必须成对复制，否则密文解不开。
fn migrate_legacy_secrets(app: &AppHandle, dir: &Path) {
    // 新版已有密文：说明已经在用新目录写数据，保持现状
    if dir.join(SECRETS_FILE).exists() {
        return;
    }
    let Ok(config_dir) = app.path().app_config_dir() else {
        return;
    };
    let Some(parent) = config_dir.parent() else {
        return;
    };
    let legacy = parent.join(LEGACY_IDENTIFIER).join("secrets");
    if !legacy.join(SECRETS_FILE).is_file() || !legacy.join(MASTER_FILE).is_file() {
        return;
    }
    let copied = std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::copy(legacy.join(MASTER_FILE), dir.join(MASTER_FILE)))
        .and_then(|_| std::fs::copy(legacy.join(SECRETS_FILE), dir.join(SECRETS_FILE)));
    match copied {
        Ok(_) => {
            log::info!("secrets: 已从旧标识目录迁移 {}", legacy.display());
            cleanup_legacy(parent.join(LEGACY_IDENTIFIER));
        }
        // 迁移失败不影响后续使用：只是仍读不到旧凭据，用户可重新填写
        Err(e) => log::warn!("secrets: 从旧标识目录迁移失败: {e}"),
    }
}

/// 迁移成功后清理旧标识配置目录。
///
/// 旧版本已停止发布，凭据留在旧目录只会造成敏感数据双份留存；这里删掉旧 `secrets/`，
/// 再把旧版遗留的 0 字节 `config.json` 去掉，目录为空时连同目录一起删除。
/// 旧版本仍在运行导致文件占用时删除会失败，只记日志，不影响新版本使用。
fn cleanup_legacy(legacy_dir: PathBuf) {
    let legacy_secrets = legacy_dir.join("secrets");
    if let Err(e) = std::fs::remove_dir_all(&legacy_secrets) {
        log::warn!("secrets: 清理旧目录 {} 失败: {e}", legacy_secrets.display());
        return;
    }
    // 只删确定为空的旧配置文件，避免误删用户手动放入的内容
    let legacy_json = legacy_dir.join("config.json");
    if legacy_json.metadata().map(|m| m.len() == 0).unwrap_or(false) {
        let _ = std::fs::remove_file(&legacy_json);
    }
    // remove_dir 仅在目录为空时成功，非空则保留
    if std::fs::remove_dir(&legacy_dir).is_ok() {
        log::info!("secrets: 已清理旧标识目录 {}", legacy_dir.display());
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
    let created_at = now_ms();
    let val = serde_json::json!({
        "id": id,
        "username": username,
        "password": password,
        "bindings": [],
        "created_at": created_at,
    });
    open(&app)?.set("credentials", &id, val)?;
    Ok(CredentialMeta {
        id,
        username,
        has_password: !password.is_empty(),
        bindings: vec![],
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
