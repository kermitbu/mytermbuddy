//! history —— 命令历史持久化（SQLite）
//!
//! 数据库文件与 `config.yaml` 采用同一路径策略（见 `config::resolve_data_dir`）：
//! 1. 可执行程序同级存在 `config.yaml`（便携模式）→ 用可执行文件所在目录；
//! 2. 否则 → 用户目录下 `~/.myterm/history.db`。
//!
//! 表 `command_history`：
//! - `id` 自增主键（前端列表 key，不参与业务）；
//! - `command` 命令原文（去重语义由「先删后插」实现，同命令只保留最新一条）；
//! - `session_id` 来源会话（可能为空：群发或已关闭会话）；
//! - `time` 执行时间（Unix 毫秒，面板按时间展示）。

use std::fs;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::{AppHandle, State};

/// 数据库文件名（与 config.yaml 同目录）
const DB_FILE: &str = "history.db";
/// 保留条数上限（与前端展示上限保持一致）
pub const MAX_ENTRIES: i64 = 500;

/// 建表语句（IF NOT EXISTS 保证重复启动幂等）
/// `use_count` 记录同一命令被执行的累计次数（高频识别用）
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS command_history (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        command TEXT NOT NULL,
        session_id TEXT,
        time INTEGER NOT NULL,
        use_count INTEGER NOT NULL DEFAULT 1
    );
    CREATE INDEX IF NOT EXISTS idx_command_history_time ON command_history(time DESC);
";

/// 一条命令历史（camelCase 序列化给前端，字段名与 TS 接口一致）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub command: String,
    pub session_id: Option<String>,
    pub time: i64,
    /// 该命令累计执行次数（1=首次；高频命令据此标记）
    pub use_count: i64,
}

/// 历史数据库状态：单连接 + Mutex（rusqlite Connection 非 Sync，不能直接放 State）
pub struct HistoryState {
    conn: Mutex<Connection>,
}

impl HistoryState {
    /// 打开（必要时创建目录与数据库文件）并建表
    pub fn load(app: &AppHandle) -> Result<Self, String> {
        let dir = crate::config::resolve_data_dir(app);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("创建数据目录 {} 失败: {e}", dir.display()))?;
        let path = dir.join(DB_FILE);
        let conn = Connection::open(&path)
            .map_err(|e| format!("打开数据库 {} 失败: {e}", path.display()))?;
        ensure_schema(&conn).map_err(|e| format!("初始化命令历史表失败: {e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 内存库降级：磁盘不可用时历史仍能在本次会话内使用，不阻塞终端功能
    pub fn in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        ensure_schema(&conn).map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }
}

/// 建表 + 兼容旧库：早期版本的表没有 `use_count` 列，启动时按需补列（默认 1，不丢数据）
fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;
    let mut stmt = conn.prepare("PRAGMA table_info(command_history)")?;
    let mut rows = stmt.query([])?;
    let mut has_use_count = false;
    while let Some(row) = rows.next()? {
        // table_info 第 2 列（索引 1）是列名
        let name: String = row.get(1)?;
        if name == "use_count" {
            has_use_count = true;
            break;
        }
    }
    drop(rows);
    if !has_use_count {
        conn.execute(
            "ALTER TABLE command_history ADD COLUMN use_count INTEGER NOT NULL DEFAULT 1",
            [],
        )?;
    }
    Ok(())
}

/// 写入一条：同命令累加使用次数并刷新最近时间（保留原 id，列表 key 稳定），
/// 随后按最近使用时间倒序截断到上限。
fn insert(
    conn: &mut Connection,
    command: &str,
    session_id: Option<String>,
) -> rusqlite::Result<HistoryEntry> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let tx = conn.transaction()?;
    // 先查同命令是否已存在：存在 → 计数 +1；不存在 → 新插入计数 1
    let existing: Option<(i64, i64)> = tx
        .query_row(
            "SELECT id, use_count FROM command_history WHERE command = ?1",
            params![command],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let entry = match existing {
        Some((id, count)) => {
            let count = count + 1;
            tx.execute(
                "UPDATE command_history SET use_count = ?1, session_id = ?2, time = ?3 \
                 WHERE id = ?4",
                params![count, session_id, now, id],
            )?;
            HistoryEntry {
                id,
                command: command.to_string(),
                session_id,
                time: now,
                use_count: count,
            }
        }
        None => {
            tx.execute(
                "INSERT INTO command_history (command, session_id, time, use_count) \
                 VALUES (?1, ?2, ?3, 1)",
                params![command, session_id, now],
            )?;
            HistoryEntry {
                id: tx.last_insert_rowid(),
                command: command.to_string(),
                session_id,
                time: now,
                use_count: 1,
            }
        }
    };
    // 超出上限时丢弃最久未使用的记录（按最近使用时间倒序保留最新 500 条）
    tx.execute(
        "DELETE FROM command_history WHERE id NOT IN \
         (SELECT id FROM command_history ORDER BY time DESC, id DESC LIMIT ?1)",
        params![MAX_ENTRIES],
    )?;
    tx.commit()?;
    Ok(entry)
}

/// 读取最近使用的 MAX_ENTRIES 条（时间倒序，最新在前）
fn list(conn: &Connection) -> rusqlite::Result<Vec<HistoryEntry>> {
    let mut stmt = conn.prepare(
        "SELECT id, command, session_id, time, use_count FROM command_history \
         ORDER BY time DESC, id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![MAX_ENTRIES], |row| {
        Ok(HistoryEntry {
            id: row.get(0)?,
            command: row.get(1)?,
            session_id: row.get(2)?,
            time: row.get(3)?,
            use_count: row.get(4)?,
        })
    })?;
    rows.collect()
}

/// 取数据库锁（中毒时返回可读错误，不让 panic 穿透到 UI）
fn lock(state: &HistoryState) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
    state
        .conn
        .lock()
        .map_err(|_| "命令历史数据库锁失败".to_string())
}

/// 列出全部历史（最新在前，最多 500 条）
#[tauri::command]
pub fn history_list(state: State<'_, HistoryState>) -> Result<Vec<HistoryEntry>, String> {
    let conn = lock(&state)?;
    list(&conn).map_err(|e| format!("读取命令历史失败: {e}"))
}

/// 新增一条命令历史；返回落库后的完整条目（含真实 id），供前端替换乐观占位项
#[tauri::command]
pub fn history_add(
    state: State<'_, HistoryState>,
    command: String,
    session_id: Option<String>,
) -> Result<HistoryEntry, String> {
    let cmd = command.trim();
    if cmd.is_empty() {
        return Err("命令为空，忽略写入".to_string());
    }
    let mut conn = lock(&state)?;
    insert(&mut conn, cmd, session_id).map_err(|e| format!("写入命令历史失败: {e}"))
}

/// 清空历史
#[tauri::command]
pub fn history_clear(state: State<'_, HistoryState>) -> Result<(), String> {
    let conn = lock(&state)?;
    conn.execute("DELETE FROM command_history", [])
        .map_err(|e| format!("清空命令历史失败: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 内存数据库 + 同款建表语句
    fn mem() -> Connection {
        let conn = Connection::open_in_memory().expect("内存库");
        ensure_schema(&conn).expect("建表");
        conn
    }

    #[test]
    fn ensure_schema_migrates_legacy_table() {
        // 模拟早期版本表结构（无 use_count 列）并写入一条旧记录
        let conn = Connection::open_in_memory().expect("内存库");
        conn.execute_batch(
            "CREATE TABLE command_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                command TEXT NOT NULL,
                session_id TEXT,
                time INTEGER NOT NULL
            );
            INSERT INTO command_history (command, session_id, time) VALUES ('old', NULL, 1);",
        )
        .expect("旧表");
        ensure_schema(&conn).expect("迁移");
        let count: i64 = conn
            .query_row(
                "SELECT use_count FROM command_history WHERE command = 'old'",
                [],
                |row| row.get(0),
            )
            .expect("读取计数");
        assert_eq!(count, 1, "旧记录迁移后默认计数为 1");
    }

    #[test]
    fn insert_dedups_and_counts_usage() {
        let mut conn = mem();
        let first = insert(&mut conn, "ls", Some("s1".into())).expect("插入");
        let second = insert(&mut conn, "ls", Some("s2".into())).expect("插入");
        let all = list(&conn).expect("读取");
        assert_eq!(all.len(), 1, "同命令应只保留一条");
        assert_eq!(all[0].id, first.id, "重复执行应保留原 id（列表 key 稳定）");
        assert_eq!(second.id, first.id);
        assert_eq!(all[0].use_count, 2, "重复执行应累加使用次数");
        assert_eq!(all[0].session_id.as_deref(), Some("s2"), "来源应刷新为最近一次");
    }

    #[test]
    fn insert_truncates_to_limit() {
        let mut conn = mem();
        for i in 0..(MAX_ENTRIES + 5) {
            insert(&mut conn, &format!("cmd-{i}"), None).expect("插入");
        }
        let all = list(&conn).expect("读取");
        assert_eq!(all.len() as i64, MAX_ENTRIES, "应截断到上限");
        assert_eq!(all[0].command, format!("cmd-{}", MAX_ENTRIES + 4), "最新一条在最前");
        assert_eq!(
            all.last().map(|e| e.command.clone()).unwrap_or_default(),
            "cmd-5".to_string(),
            "最旧的 5 条应被淘汰"
        );
    }
}
