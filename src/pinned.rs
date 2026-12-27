//! pinned —— 固定连接的持久化（mytermbuddy.db 的 `pinned_connections` 表）
//!
//! 职责：
//! - 存储连接列表中被「固定」的连接快照：所属主机、本地 shell 种类、最近所在目录、tab 名字；
//! - 提供 `get_pinned_connections` / `set_pinned_connections` 两个 command。
//!
//! 数据流（前端主导）：
//! - 固定时前端写入一条快照；运行期前端周期（10s）刷新目录与名字（CMD/PowerShell 查进程
//!   真实 cwd，SSH 查 sftp_cwd，Git Bash/WSL 走前端 cd 跟踪），因此关闭应用时磁盘上
//!   永远是最近状态，无需专门的「退出保存」钩子；
//! - 下次启动前端读取本表，按快照逐条重开 tab 并 cd 进保存的目录。
//!
//! 存储位置：与 `ui_layout` 同为 `mytermbuddy.db` 的单行 JSON 快照表（见 `config::DB_FILE`）。
//! 固定列表整体覆盖写入，用单行 JSON 而非逐条建表：字段演进只改结构体，无需 ALTER TABLE；
//! 与全应用共享连接，写入天然串行，不再需要独立文件与写锁。

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::sync::MutexGuard;
use tauri::State;

/// 单条固定的连接快照（字段与前端 PinnedConnection 对齐，camelCase）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PinnedConnection {
    /// 稳定 id（前端生成，解除固定/恢复映射用）
    pub id: String,
    /// 所属主机 id（本地 shell 主机或 SSH 主机）
    pub host_id: String,
    /// 本地 shell 种类（cmd/gitbash/wsl-<发行版>…）；SSH 会话为空串
    pub shell: String,
    /// 最近一次记录的所在目录（本地为本地路径、SSH 为远端路径）；空串表示未记录
    pub cwd: String,
    /// 保存时的 tab 名字（恢复时原样还原，如 "2. Git Bash"）
    pub title: String,
}

/// 建表语句（IF NOT EXISTS 保证重复启动幂等）
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS pinned_connections (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        data TEXT NOT NULL
    );
";

/// 固定连接数据库状态：复用全应用共享连接（见 `db` 模块）
pub struct PinnedState {
    db: std::sync::Arc<crate::db::Db>,
}

impl PinnedState {
    /// 建表并持有共享连接；连接由 main 统一打开
    pub fn load(db: std::sync::Arc<crate::db::Db>) -> Result<Self, String> {
        {
            let conn = db
                .conn
                .lock()
                .map_err(|_| "固定连接数据库锁失败".to_string())?;
            ensure_schema(&conn).map_err(|e| format!("初始化固定连接表失败: {e}"))?;
        }
        Ok(Self { db })
    }

    /// 内存库降级：磁盘不可用时固定列表仍能在本次会话内保存，不阻塞启动
    pub fn in_memory() -> Result<Self, String> {
        let db = std::sync::Arc::new(crate::db::Db::in_memory()?);
        let conn = db
            .conn
            .lock()
            .map_err(|_| "固定连接数据库锁失败".to_string())?;
        ensure_schema(&conn).map_err(|e| e.to_string())?;
        drop(conn);
        Ok(Self { db })
    }
}

fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)
}

/// 读取固定列表：库里还没有记录或 JSON 解析失败时返回空列表（首次启动或数据丢失不报错）
fn read(conn: &Connection) -> Vec<PinnedConnection> {
    let data = conn
        .query_row(
            "SELECT data FROM pinned_connections WHERE id = 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten();
    let Some(data) = data else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<PinnedConnection>>(&data) {
        Ok(items) => items,
        Err(e) => {
            log::warn!("pinned_connections 解析失败，回落空列表: {e}");
            Vec::new()
        }
    }
}

/// 全量覆盖写入固定列表：固定单行 upsert，始终只保留一份最新快照
fn write(conn: &Connection, items: &[PinnedConnection]) -> rusqlite::Result<()> {
    let data = serde_json::to_string(items).unwrap_or_else(|_| "[]".to_string());
    conn.execute(
        "INSERT INTO pinned_connections (id, data) VALUES (1, ?1) \
         ON CONFLICT(id) DO UPDATE SET data = excluded.data",
        params![data],
    )?;
    Ok(())
}

fn lock(state: &PinnedState) -> Result<MutexGuard<'_, Connection>, String> {
    state
        .db
        .conn
        .lock()
        .map_err(|_| "固定连接数据库锁失败".to_string())
}

/// 读取固定的连接列表；无记录或数据损坏时返回空列表（首次启动或数据丢失不报错）
#[tauri::command]
pub fn get_pinned_connections(
    state: State<'_, PinnedState>,
) -> Result<Vec<PinnedConnection>, String> {
    let conn = lock(&state)?;
    Ok(read(&conn))
}

/// 全量覆盖写入固定的连接列表（前端持久化时整体提交）
#[tauri::command]
pub fn set_pinned_connections(
    state: State<'_, PinnedState>,
    items: Vec<PinnedConnection>,
) -> Result<(), String> {
    let conn = lock(&state)?;
    write(&conn, &items).map_err(|e| format!("保存固定连接失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let conn = Connection::open_in_memory().expect("内存库");
        ensure_schema(&conn).expect("建表");
        conn
    }

    #[test]
    fn pinned_json_roundtrip() {
        let items = vec![PinnedConnection {
            id: "p_1".into(),
            host_id: "local-gitbash".into(),
            shell: "gitbash".into(),
            cwd: "E:/Workspace/RustWork".into(),
            title: "2. Git Bash".into(),
        }];
        let text = serde_json::to_string_pretty(&items).unwrap();
        let back: Vec<PinnedConnection> = serde_json::from_str(&text).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].host_id, "local-gitbash");
        assert_eq!(back[0].title, "2. Git Bash");
    }

    #[test]
    fn missing_fields_fill_defaults() {
        // 旧数据缺 cwd 字段时不报错，serde default 兜底
        let back: PinnedConnection =
            serde_json::from_str(r#"{"id":"p_1","hostId":"h1","title":"t"}"#).unwrap();
        assert_eq!(back.cwd, "");
        assert_eq!(back.shell, "");
    }

    #[test]
    fn empty_database_returns_empty_vec() {
        assert!(read(&mem()).is_empty());
    }

    #[test]
    fn save_roundtrip_overwrites_single_row() {
        let conn = mem();
        let items = vec![
            PinnedConnection {
                id: "p_1".into(),
                host_id: "h1".into(),
                shell: "gitbash".into(),
                cwd: "/work".into(),
                title: "Git Bash".into(),
            },
            PinnedConnection {
                id: "p_2".into(),
                host_id: "h2".into(),
                shell: String::new(),
                cwd: "/remote".into(),
                title: "Server".into(),
            },
        ];
        write(&conn, &items).expect("写入");
        let loaded = read(&conn);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].cwd, "/work");
        assert_eq!(loaded[1].host_id, "h2");
        // 再次覆盖只保留一行
        write(&conn, &items[..1]).expect("覆盖");
        assert_eq!(read(&conn).len(), 1);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM pinned_connections", [], |row| {
                row.get(0)
            })
            .expect("统计行数");
        assert_eq!(count, 1);
    }

    #[test]
    fn broken_json_falls_back_to_empty() {
        let conn = mem();
        conn.execute(
            "INSERT INTO pinned_connections (id, data) VALUES (1, 'not-json')",
            [],
        )
        .expect("写入脏数据");
        assert!(read(&conn).is_empty());
    }
}
