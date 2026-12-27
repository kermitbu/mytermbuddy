//! hosts —— 用户管理的主机连接配置持久化（SQLite）
//!
//! 定位：会话面板的主机清单（新建 / 编辑 / 删除 / 分组）以数据库中的 `hosts` 表为准。
//! 与命令历史共用同一个 `mytermbuddy.db` 文件（见 `config::DB_FILE`），按模块分表；
//! Rust `SessionManager` 只维护运行期的会话与连接状态，不持有主机配置。
//!
//! 表结构：`hosts` 存主机 id、展示名、备注、分组路径、类型、地址 / 端口 / 用户名、认证方式、
//! 图标、SSH 默认进入路径等非敏感字段；表初始为空，主机由用户在连接管理里手动添加。
//!
//! 安全约束：密码 / 内联私钥 / 私钥口令不写入 SQLite，改由 `secrets` 模块的
//! AES-256-GCM 加密 KV（命名空间 `host_credentials`，按 host_id 索引）保存；
//! `host_list` 时才在 Rust 内存里解密并合并进返回值，供前端打开连接使用。
//! 所有 SQL 均参数化，写入前做长度 / 枚举校验，避免异常载荷与注入风险。

use std::sync::MutexGuard;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tauri::{AppHandle, State};

/// 加密 KV 中存放主机凭据的命名空间（`host_list` 与密码库导出共用）
pub(crate) const HOST_SECRET_NS: &str = "host_credentials";

/// 建表语句（IF NOT EXISTS 保证重复启动幂等；与 command_history 同库不同表）
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS hosts (
        host_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        remark TEXT NOT NULL DEFAULT '',
        group_path TEXT NOT NULL DEFAULT '',
        host_type TEXT NOT NULL DEFAULT 'ssh',
        address TEXT NOT NULL DEFAULT '',
        port INTEGER NOT NULL DEFAULT 22,
        username TEXT NOT NULL DEFAULT '',
        auth_method TEXT NOT NULL DEFAULT 'password',
        key_id TEXT NOT NULL DEFAULT '',
        credential_id TEXT NOT NULL DEFAULT '',
        icon INTEGER,
        icon_color TEXT NOT NULL DEFAULT '',
        x11_forwarding INTEGER NOT NULL DEFAULT 0,
        x11_display TEXT NOT NULL DEFAULT '',
        default_path TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX IF NOT EXISTS idx_hosts_group ON hosts(group_path);
";

/// 一条持久化的主机配置。
///
/// 字段用 camelCase 与前端 TS 接口对齐（Tauri 会做序列化校验）。
/// `password` / `keyData` / `keyPassphrase` 仅出现在 IPC 载荷与前端内存，
/// 由 `host_save` 拆出写入加密 KV，`host_list` 时再合并回来，不进入 `hosts` 表。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostRecord {
    pub host_id: String,
    pub name: String,
    /// 主机备注（≤255 字符）：仅用户可见的说明文字，悬停主机项时展示，不参与连接
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub group_path: String,
    #[serde(default)]
    pub host_type: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub auth_method: String,
    #[serde(default)]
    pub key_id: String,
    /// 凭据对 id（auth_method=credential 时指向秘钥库 `credentials` 命名空间的记录；
    /// 密码明文仅存加密 KV，连接时由后端取回，前端不持有）
    #[serde(default)]
    pub credential_id: String,
    #[serde(default)]
    pub icon: Option<i64>,
    #[serde(default)]
    pub icon_color: String,
    /// 是否对该主机启用 SSH X11 转发（仅 SSH 主机有效）
    #[serde(default)]
    pub x11_forwarding: bool,
    /// 本地 X Server DISPLAY（如 `127.0.0.1:0.0` / `127.0.0.1:6000`）；仅回环地址允许
    #[serde(default)]
    pub x11_display: String,
    /// SSH 连接成功后自动进入的远端路径（绝对路径或 `~` 开头；留空用登录默认目录）
    #[serde(default)]
    pub default_path: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub key_data: String,
    #[serde(default)]
    pub key_passphrase: String,
    /// X11 认证 cookie（敏感，存加密 KV，可空以适配禁用访问控制的 X Server）
    #[serde(default)]
    pub x11_cookie: String,
}

/// 主机数据库状态：单连接 + Mutex（rusqlite `Connection` 非 Sync，不能直接放 State）
pub struct HostState {
    db: std::sync::Arc<crate::db::Db>,
}

impl HostState {
    /// 在共用数据库里建 `hosts` 表，并持有共享连接。
    ///
    /// # 参数
    /// - `db`：由 main 统一打开的共享连接（与命令历史 / 快速命令 / 布局同库）。
    ///
    /// # 返回
    /// 成功返回可注入 State 的句柄；建表失败时返回错误，由调用方降级内存库。
    pub fn load(db: std::sync::Arc<crate::db::Db>) -> Result<Self, String> {
        {
            let conn = db.conn.lock().map_err(|_| "主机数据库锁失败".to_string())?;
            ensure_schema(&conn).map_err(|e| format!("初始化主机表失败: {e}"))?;
        }
        Ok(Self { db })
    }

    /// 内存库降级（磁盘不可用 / 单测）：只建表，保证本次会话内主机功能可用
    pub fn in_memory() -> Result<Self, String> {
        let db = std::sync::Arc::new(crate::db::Db::in_memory()?);
        let conn = db.conn.lock().map_err(|_| "主机数据库锁失败".to_string())?;
        ensure_schema(&conn).map_err(|e| e.to_string())?;
        drop(conn);
        Ok(Self { db })
    }
}

/// 建表（含索引），重复调用幂等
fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;
    // 增量迁移：旧库 hosts 表缺少后加的列（CREATE TABLE IF NOT EXISTS 不会补列），逐列补齐。
    migrate_columns(conn)
}

/// 为旧版 hosts 表补齐后加的列（幂等：列已存在则跳过）。
fn migrate_columns(conn: &Connection) -> rusqlite::Result<()> {
    for (column, decl) in [
        ("x11_forwarding", "INTEGER NOT NULL DEFAULT 0"),
        ("x11_display", "TEXT NOT NULL DEFAULT ''"),
        // 旧库补列：凭据对引用（auth_method=credential 的主机指向秘钥库凭据 id）
        ("credential_id", "TEXT NOT NULL DEFAULT ''"),
        // 旧库补列：主机备注（悬停主机项展示）
        ("remark", "TEXT NOT NULL DEFAULT ''"),
        // 旧库补列：SSH 默认进入路径
        ("default_path", "TEXT NOT NULL DEFAULT ''"),
    ] {
        let exists = conn
            .prepare("PRAGMA table_info(hosts)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(Result::ok)
            .any(|name| name == column);
        if !exists {
            conn.execute(&format!("ALTER TABLE hosts ADD COLUMN {column} {decl}"), [])?;
        }
    }
    Ok(())
}

/// 取数据库锁（中毒时返回可读错误，不让 panic 穿透到 UI）
fn lock(state: &HostState) -> Result<MutexGuard<'_, Connection>, String> {
    state
        .db
        .conn
        .lock()
        .map_err(|_| "主机数据库锁失败".to_string())
}

/// 当前 Unix 毫秒时间戳（仅写入时调用，冷路径）
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

/// 写入前校验：限制字段长度与枚举值，避免异常载荷撑大数据库 / 加密文件；
/// SQL 一律使用参数绑定，字段内容不参与语句拼接。
fn validate(h: &HostRecord) -> Result<(), String> {
    if h.host_id.trim().is_empty() || h.host_id.len() > 128 {
        return Err("主机 id 非法".into());
    }
    if h.name.is_empty() || h.name.len() > 256 {
        return Err("主机名称为空或过长".into());
    }
    // 备注按字符数校验（中文 3 字节，不能用 len 判 255）；同时限制字节数防异常载荷
    if h.remark.chars().count() > 255 || h.remark.len() > 1024 {
        return Err("主机备注过长".into());
    }
    if h.group_path.len() > 512
        || h.address.len() > 256
        || h.username.len() > 256
        || h.key_id.len() > 256
        || h.credential_id.len() > 256
        || h.icon_color.len() > 64
    {
        return Err("主机字段过长".into());
    }
    if h.password.len() > 1024 || h.key_data.len() > 16_384 || h.key_passphrase.len() > 1024 {
        return Err("凭据字段过长".into());
    }
    // X11 护栏：DISPLAY 长度上限、cookie 长度上限（cookie 敏感走加密 KV，仍限制尺寸防异常载荷）
    if h.x11_display.len() > 256 || h.x11_cookie.len() > 1024 {
        return Err("X11 字段过长".into());
    }
    // 默认进入路径护栏：控制字符会破坏远端 shell 注入串（换行可拼接任意命令），直接拒绝
    if h.default_path.len() > 1024
        || h.default_path
            .chars()
            .any(|c| c.is_control() || c == '\u{7f}')
    {
        return Err("默认进入路径非法或过长".into());
    }
    if !matches!(h.host_type.as_str(), "local" | "ssh" | "preset") {
        return Err("未知主机类型".into());
    }
    if !matches!(
        h.auth_method.as_str(),
        "password" | "key" | "key_inline" | "credential"
    ) {
        return Err("未知认证方式".into());
    }
    Ok(())
}

/// 读取全部主机（不含敏感字段），供模块内导出凭据时匹配绑定主机。
pub(crate) fn list_host_records(state: &HostState) -> Result<Vec<HostRecord>, String> {
    let conn = lock(state)?;
    list_records(&conn).map_err(|e| format!("读取主机列表失败: {e}"))
}

/// 按 host_id 读取 SSH 默认进入路径（空串视为未配置），纯函数便于单测。
pub(crate) fn default_path_for_conn(
    conn: &Connection,
    host_id: &str,
) -> rusqlite::Result<Option<String>> {
    let path: Option<String> = conn
        .query_row(
            "SELECT default_path FROM hosts WHERE host_id = ?1",
            params![host_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(path.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
}

/// 按 host_id 读取 SSH 默认进入路径（仅连接建立时查一次）。
pub(crate) fn default_path_for_host(
    state: &HostState,
    host_id: &str,
) -> Result<Option<String>, String> {
    let conn = lock(state)?;
    default_path_for_conn(&conn, host_id).map_err(|e| format!("读取主机默认路径失败: {e}"))
}

/// 读取全部主机（不含敏感字段），按分组路径与名称排序，前端据此构建分组树；
/// 密码导出也需要据此把凭据匹配到绑定的主机地址。
pub(crate) fn list_records(conn: &Connection) -> rusqlite::Result<Vec<HostRecord>> {
    let mut stmt = conn.prepare(
        "SELECT host_id, name, group_path, host_type, address, port, username,
                auth_method, key_id, credential_id, icon, icon_color, remark,
                x11_forwarding, x11_display, default_path
         FROM hosts ORDER BY group_path, name",
    )?;
    let rows = stmt.query_map([], |row| {
        let port: i64 = row.get(5)?;
        // 旧库迁移后列默认为 0 / 空串；此处按 i64 读取再转 bool，容忍异常值
        let x11_forwarding: i64 = row.get(13)?;
        Ok(HostRecord {
            host_id: row.get(0)?,
            name: row.get(1)?,
            group_path: row.get(2)?,
            host_type: row.get(3)?,
            address: row.get(4)?,
            // 端口写入时已由 u16 约束；旧数据异常时回落到 22
            port: u16::try_from(port).unwrap_or(22),
            username: row.get(6)?,
            auth_method: row.get(7)?,
            key_id: row.get(8)?,
            credential_id: row.get(9)?,
            icon: row.get(10)?,
            icon_color: row.get(11)?,
            remark: row.get(12)?,
            x11_forwarding: x11_forwarding != 0,
            x11_display: row.get(14)?,
            default_path: row.get(15)?,
            password: String::new(),
            key_data: String::new(),
            key_passphrase: String::new(),
            x11_cookie: String::new(),
        })
    })?;
    rows.collect()
}

/// 新增或更新一条主机（按 host_id 冲突更新，保留 created_at）
fn upsert_record(conn: &Connection, r: &HostRecord) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO hosts
            (host_id, name, remark, group_path, host_type, address, port, username,
             auth_method, key_id, credential_id, icon, icon_color, x11_forwarding, x11_display,
             default_path, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         ON CONFLICT(host_id) DO UPDATE SET
             name = excluded.name,
             remark = excluded.remark,
             group_path = excluded.group_path,
             host_type = excluded.host_type,
             address = excluded.address,
             port = excluded.port,
             username = excluded.username,
             auth_method = excluded.auth_method,
             key_id = excluded.key_id,
             credential_id = excluded.credential_id,
             icon = excluded.icon,
             icon_color = excluded.icon_color,
             x11_forwarding = excluded.x11_forwarding,
             x11_display = excluded.x11_display,
             default_path = excluded.default_path",
        params![
            r.host_id,
            r.name,
            r.remark,
            r.group_path,
            r.host_type,
            r.address,
            i64::from(r.port),
            r.username,
            r.auth_method,
            r.key_id,
            r.credential_id,
            r.icon,
            r.icon_color,
            i64::from(r.x11_forwarding),
            r.x11_display,
            r.default_path,
            now_ms()
        ],
    )?;
    Ok(())
}

/// 把加密 KV 中按 host_id 保存的敏感字段合并回主机记录（缺失记录保持空串）。
///
/// `host_list` 与密码库 JSON 导出共用同一份读法，保证连接下拉与导出内容口径一致；
/// 敏感字段只在本进程内存里存在，不写回 SQLite。
pub(crate) fn merge_secret_fields(records: &mut [HostRecord], secrets: &Map<String, Value>) {
    for r in records {
        let Some(v) = secrets.get(&r.host_id) else {
            continue;
        };
        let field = |key: &str| {
            v.get(key)
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string()
        };
        r.password = field("password");
        r.key_data = field("keyData");
        r.key_passphrase = field("keyPassphrase");
        r.x11_cookie = field("x11Cookie");
    }
}

/// 列出全部主机配置（含解密后的凭据）。
///
/// 凭据一次性从加密 KV 取出（一次读盘 + 解密），再在内存里按 host_id 查表合并；
/// 旧实现每台主机都重新读盘解密整个 `secrets.bin`，主机多时启动拉取会明显变慢。
/// SQLite 与前端源码都不保存明文密码 / 私钥的约束不变。
#[tauri::command]
pub fn host_list(app: AppHandle, state: State<'_, HostState>) -> Result<Vec<HostRecord>, String> {
    let conn = lock(&state)?;
    let mut records = list_records(&conn).map_err(|e| format!("读取主机列表失败: {e}"))?;
    drop(conn);
    if records.is_empty() {
        return Ok(records);
    }
    if let Ok(store) = crate::secrets::open(&app) {
        let secrets = store.namespace(HOST_SECRET_NS);
        merge_secret_fields(&mut records, &secrets);
    }
    Ok(records)
}

/// 导出 JSON 中的主机对象：覆盖添加 / 编辑主机弹窗全部可填选字段
/// （不含 `hostId` / `createdAt` 等非表单字段）；敏感字段由加密 KV 解密后填入。
///
/// 主机列表导出与密码库导出（`secrets::format_json_export`）共用这一形态，
/// 避免两处导出字段各自演化后对不上。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HostExport {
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

/// 把主机记录拼成格式化 JSON 导出文本（2 空格缩进）。
///
/// `records` 需已是 `list_records` 的顺序（分组 + 名称）且已合并解密后的凭据，
/// 导出顺序即用户看到的列表顺序。主机列表为空时返回空串，前端据此提示空状态、不弹预览。
pub(crate) fn format_host_export(records: &[HostRecord]) -> Result<String, String> {
    if records.is_empty() {
        return Ok(String::new());
    }
    let list: Vec<HostExport> = records.iter().map(HostExport::from).collect();
    serde_json::to_string_pretty(&list).map_err(|e| format!("序列化导出内容失败: {e}"))
}

/// 读取全部主机并合并加密 KV 中的凭据，拼出导出文本。
///
/// 与 `host_list` 走同一份读法（`list_records` + `merge_secret_fields`），
/// 保证导出内容与前端持有的连接配置口径一致；明文只在本进程内存里短暂存在。
fn build_host_export(app: &AppHandle, state: &HostState) -> Result<String, String> {
    let mut records = list_host_records(state)?;
    if records.is_empty() {
        return Ok(String::new());
    }
    // 导出必须拿到凭据：加密存储打不开时直接报错，而不是静默导出成一份没有密码的备份
    let store = crate::secrets::open(app)?;
    merge_secret_fields(&mut records, &store.namespace(HOST_SECRET_NS));
    format_host_export(&records)
}

/// 生成主机列表 JSON 导出文本（含凭据明文，供前端预览 / 复制）；无主机返回空串。
#[tauri::command]
pub fn host_export_json(app: AppHandle, state: State<'_, HostState>) -> Result<String, String> {
    build_host_export(&app, &state)
}

/// 把主机列表 JSON 导出内容写入用户选定的文件（路径来自前端原生保存对话框）。
#[tauri::command]
pub fn host_export_save(
    app: AppHandle,
    state: State<'_, HostState>,
    path: String,
) -> Result<(), String> {
    let text = build_host_export(&app, &state)?;
    std::fs::write(&path, text.as_bytes()).map_err(|e| format!("写入导出文件失败: {e}"))
}

/// 新增或更新一条主机：非敏感字段写 SQLite，敏感字段写加密 KV。
///
/// 前端在「新建 / 编辑连接」确认后调用；写入失败会返回错误，由前端告警但不撤销内存态。
#[tauri::command]
pub fn host_save(
    app: AppHandle,
    state: State<'_, HostState>,
    host: HostRecord,
) -> Result<(), String> {
    validate(&host)?;
    {
        let conn = lock(&state)?;
        upsert_record(&conn, &host).map_err(|e| format!("保存主机失败: {e}"))?;
    }
    let id = host.host_id.clone();
    let val = json!({
        "password": host.password,
        "keyData": host.key_data,
        "keyPassphrase": host.key_passphrase,
        "x11Cookie": host.x11_cookie,
    });
    crate::secrets::open(&app)?
        .set(HOST_SECRET_NS, &id, val)
        .map_err(|e| format!("保存主机凭据失败: {e}"))
}

/// 删除一条主机：同时清 SQLite 行与加密 KV 记录，避免残留孤立凭据。
#[tauri::command]
pub fn host_remove(
    app: AppHandle,
    state: State<'_, HostState>,
    host_id: String,
) -> Result<(), String> {
    {
        let conn = lock(&state)?;
        conn.execute("DELETE FROM hosts WHERE host_id = ?1", params![host_id])
            .map_err(|e| format!("删除主机失败: {e}"))?;
    }
    if let Ok(store) = crate::secrets::open(&app) {
        if let Err(e) = store.remove(HOST_SECRET_NS, &host_id) {
            log::warn!("hosts: 清理主机凭据失败: {e}");
        }
    }
    Ok(())
}

/// 只更新分组路径（抽成纯函数，便于单测直接验证，无需构造 Tauri State）
fn set_group(conn: &Connection, host_id: &str, group: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE hosts SET group_path = ?2 WHERE host_id = ?1",
        params![host_id, group],
    )?;
    Ok(())
}

/// 只更新分组路径（拖拽归类 / 编辑弹窗改分组时调用），不触碰其它字段。
#[tauri::command]
pub fn host_set_group(
    state: State<'_, HostState>,
    host_id: String,
    group: String,
) -> Result<(), String> {
    if group.len() > 512 {
        return Err("分组路径过长".into());
    }
    let conn = lock(&state)?;
    set_group(&conn, &host_id, &group).map_err(|e| format!("更新主机分组失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 内存库 + 建表（与 history.rs 单测一致，避免产生临时数据库文件）
    fn mem() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        ensure_schema(&conn).unwrap();
        conn
    }

    fn sample() -> HostRecord {
        HostRecord {
            host_id: "h_1".into(),
            name: "测试机".into(),
            remark: "华东区测试环境".into(),
            group_path: "测试/华东".into(),
            host_type: "ssh".into(),
            address: "10.0.0.1".into(),
            port: 2222,
            username: "tester".into(),
            auth_method: "password".into(),
            key_id: String::new(),
            credential_id: String::new(),
            icon: Some(0xf17c),
            icon_color: "#89b4fa".into(),
            x11_forwarding: false,
            x11_display: String::new(),
            default_path: "~/projects/mytermbuddy".into(),
            password: "secret".into(),
            key_data: String::new(),
            key_passphrase: String::new(),
            x11_cookie: String::new(),
        }
    }

    #[test]
    fn empty_db_has_no_hosts_and_schema_is_idempotent() {
        let conn = mem();
        // 主机由用户手动添加，空库不应自带任何条目
        assert!(list_records(&conn).unwrap().is_empty());
        // 与命令历史模块共用同一文件、各自建表：重复执行不应报错或产生初始数据
        ensure_schema(&conn).unwrap();
        assert!(list_records(&conn).unwrap().is_empty());
    }

    #[test]
    fn save_list_remove_roundtrip_keeps_columns() {
        let conn = mem();
        let rec = sample();
        upsert_record(&conn, &rec).unwrap();
        let rows = list_records(&conn).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "测试机");
        assert_eq!(rows[0].remark, "华东区测试环境");
        assert_eq!(rows[0].default_path, "~/projects/mytermbuddy");
        assert_eq!(rows[0].group_path, "测试/华东");
        assert_eq!(rows[0].port, 2222);
        assert_eq!(rows[0].icon, Some(0xf17c));
        // 敏感字段不进 SQLite，列表读出来为空
        assert_eq!(rows[0].password, "");
        // 同 id 再写 = 更新而非新增
        let mut changed = rec.clone();
        changed.name = "改名后".into();
        changed.port = 22;
        // X11 字段应随主机一同持久化（cookie 为敏感字段，由加密 KV 管理，不在 SQLite）
        changed.x11_forwarding = true;
        changed.x11_display = "127.0.0.1:0.0".into();
        changed.default_path = "/data/app".into();
        upsert_record(&conn, &changed).unwrap();
        let rows = list_records(&conn).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "改名后");
        assert_eq!(rows[0].port, 22);
        assert!(rows[0].x11_forwarding);
        assert_eq!(rows[0].x11_display, "127.0.0.1:0.0");
        assert_eq!(rows[0].default_path, "/data/app");
        assert_eq!(rows[0].x11_cookie, "");
        conn.execute("DELETE FROM hosts WHERE host_id = ?1", params!["h_1"])
            .unwrap();
        assert!(list_records(&conn).unwrap().is_empty());
    }

    #[test]
    fn default_path_query_and_legacy_column_migration() {
        // 模拟旧库：没有 default_path 列，迁入后应默认为空串且可正常读写
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE hosts (
                host_id TEXT PRIMARY KEY, name TEXT NOT NULL, remark TEXT NOT NULL DEFAULT '',
                group_path TEXT NOT NULL DEFAULT '', host_type TEXT NOT NULL DEFAULT 'ssh',
                address TEXT NOT NULL DEFAULT '', port INTEGER NOT NULL DEFAULT 22,
                username TEXT NOT NULL DEFAULT '', auth_method TEXT NOT NULL DEFAULT 'password',
                key_id TEXT NOT NULL DEFAULT '', credential_id TEXT NOT NULL DEFAULT '',
                icon INTEGER, icon_color TEXT NOT NULL DEFAULT '',
                x11_forwarding INTEGER NOT NULL DEFAULT 0, x11_display TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0
            );",
        )
        .unwrap();
        ensure_schema(&conn).unwrap();
        let mut rec = sample();
        rec.default_path.clear();
        upsert_record(&conn, &rec).unwrap();
        assert_eq!(list_records(&conn).unwrap()[0].default_path, "");
        rec.default_path = "  /srv/web  ".into();
        upsert_record(&conn, &rec).unwrap();
        assert_eq!(
            default_path_for_conn(&conn, "h_1").unwrap().as_deref(),
            Some("/srv/web")
        );
        assert_eq!(default_path_for_conn(&conn, "missing").unwrap(), None);
        rec.default_path.clear();
        upsert_record(&conn, &rec).unwrap();
        assert_eq!(default_path_for_conn(&conn, "h_1").unwrap(), None);
    }

    #[test]
    fn set_group_updates_only_path() {
        let conn = mem();
        let rec = sample();
        upsert_record(&conn, &rec).unwrap();
        set_group(&conn, "h_1", "生产/华北").unwrap();
        let rows = list_records(&conn).unwrap();
        assert_eq!(rows[0].group_path, "生产/华北");
        assert_eq!(rows[0].name, "测试机");
    }

    #[test]
    fn validation_rejects_invalid_payloads() {
        let mut rec = sample();
        rec.host_id.clear();
        assert!(validate(&rec).is_err());
        let mut rec = sample();
        rec.host_type = "unknown".into();
        assert!(validate(&rec).is_err());
        let mut rec = sample();
        rec.password = "x".repeat(1025);
        assert!(validate(&rec).is_err());
        let mut rec = sample();
        rec.remark = "备".repeat(256);
        assert!(validate(&rec).is_err());
        let mut rec = sample();
        rec.default_path = "/data\nrm -rf /".into();
        assert!(validate(&rec).is_err());
        let mut rec = sample();
        rec.default_path = "x".repeat(1025);
        assert!(validate(&rec).is_err());
        let rec = sample();
        assert!(validate(&rec).is_ok());
    }

    #[test]
    fn format_host_export_covers_all_fields_and_keeps_order() {
        // 导出内容必须覆盖添加 / 编辑弹窗的全部字段，且顺序沿用 list_records 的分组 + 名称排序
        let mut second = sample();
        second.host_id = "h_2".into();
        second.name = "生产机".into();
        second.group_path = "生产".into();
        second.host_type = "local".into();
        second.auth_method = "key_inline".into();
        second.key_data = "-----BEGIN KEY-----".into();
        second.x11_cookie = "cookie".into();
        let text = format_host_export(&[sample(), second]).unwrap();
        // 与密码库导出一致：格式化 JSON（2 空格缩进）
        assert!(text.contains("\n  {\n"));
        let parsed: Value = serde_json::from_str(&text).unwrap();
        let arr = parsed.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        let obj = arr[0].as_object().unwrap();
        assert_eq!(obj.len(), 19);
        assert_eq!(arr[0]["name"], "测试机");
        assert_eq!(arr[0]["remark"], "华东区测试环境");
        // 分组字段在导出中叫 group（数据库列是 group_path）
        assert_eq!(arr[0]["group"], "测试/华东");
        assert_eq!(arr[0]["port"], 2222);
        assert_eq!(arr[0]["username"], "tester");
        assert_eq!(arr[0]["hostType"], "ssh");
        assert_eq!(arr[0]["authMethod"], "password");
        assert_eq!(arr[0]["password"], "secret");
        assert_eq!(arr[0]["defaultPath"], "~/projects/mytermbuddy");
        assert_eq!(arr[0]["icon"], 0xf17c);
        assert_eq!(arr[0]["iconColor"], "#89b4fa");
        assert_eq!(arr[1]["keyData"], "-----BEGIN KEY-----");
        assert_eq!(arr[1]["x11Cookie"], "cookie");
    }

    #[test]
    fn format_host_export_returns_empty_string_without_hosts() {
        // 空列表返回空串：前端据此提示空状态，不弹预览弹窗
        assert_eq!(format_host_export(&[]).unwrap(), "");
    }
}
