//! quick_commands —— 快速命令持久化（SQLite）
//!
//! 与 `command_history` / `hosts` 共用 `myterm.db`（见 `config::DB_FILE`），按模块分表：
//! - `quick_command_groups`：分组，按 `sort_order` 保留用户排序；
//! - `quick_commands`：命令，`group_id` 为 null 表示未分组；
//! - `quick_command_meta`：`initialized` 标记，区分「首次启动」与「用户主动清空」（首次启动只置位，不预置命令）。
//!
//! 采用全量快照保存（前端任一变更后回写整个列表）：快速命令数量有限，
//! 相比逐条 upsert/delete 更容易保证分组与命令的一致性，且一次事务即可完成。

use std::fs;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

/// 建表语句：`IF NOT EXISTS` 保证重复启动幂等
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS quick_command_groups (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        collapsed INTEGER NOT NULL DEFAULT 0,
        sort_order INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS quick_commands (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        command TEXT NOT NULL,
        group_id TEXT,
        shortcut TEXT,
        sort_order INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS quick_command_meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
";

/// 快速命令分组（字段名与前端 QuickCommandGroup 一致）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandGroupRecord {
    pub id: String,
    pub name: String,
    pub collapsed: bool,
}

/// 快速命令条目（字段名与前端 QuickCommand 一致）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandRecord {
    pub id: String,
    pub name: String,
    pub command: String,
    pub group_id: Option<String>,
    pub shortcut: Option<String>,
}

/// 前后端交换的完整快照；`initialized=false` 表示库里还没有用户数据
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QuickCommandSnapshot {
    pub initialized: bool,
    pub groups: Vec<QuickCommandGroupRecord>,
    pub commands: Vec<QuickCommandRecord>,
}

/// 快速命令数据库状态：单连接 + Mutex（rusqlite Connection 非 Sync）
pub struct QuickCommandState {
    conn: Mutex<Connection>,
}

impl QuickCommandState {
    /// 打开（必要时创建目录与数据库文件）并建表
    pub fn load(app: &AppHandle) -> Result<Self, String> {
        let dir = crate::config::resolve_data_dir(app);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("创建数据目录 {} 失败: {e}", dir.display()))?;
        let path = dir.join(crate::config::DB_FILE);
        let conn = Connection::open(&path)
            .map_err(|e| format!("打开数据库 {} 失败: {e}", path.display()))?;
        // 与 history / hosts 共用同一个文件，写冲突时等待锁，避免 SQLITE_BUSY 直接失败
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| format!("设置数据库忙等待失败: {e}"))?;
        ensure_schema(&conn).map_err(|e| format!("初始化快速命令表失败: {e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 内存库降级：磁盘不可用时本次会话仍可正常使用快速命令
    pub fn in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        ensure_schema(&conn).map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }
}

fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)
}

/// 读取快照：按保存时的 `sort_order` 还原顺序，保证界面与用户调整一致
fn list(conn: &Connection) -> rusqlite::Result<QuickCommandSnapshot> {
    let initialized = conn
        .query_row(
            "SELECT value FROM quick_command_meta WHERE key = 'initialized'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .is_some();

    let mut stmt = conn
        .prepare("SELECT id, name, collapsed FROM quick_command_groups ORDER BY sort_order, id")?;
    let groups = stmt
        .query_map([], |row| {
            let collapsed: i32 = row.get(2)?;
            Ok(QuickCommandGroupRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                collapsed: collapsed != 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut stmt = conn.prepare(
        "SELECT id, name, command, group_id, shortcut FROM quick_commands ORDER BY sort_order, id",
    )?;
    let commands = stmt
        .query_map([], |row| {
            Ok(QuickCommandRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                command: row.get(2)?,
                group_id: row.get(3)?,
                shortcut: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(QuickCommandSnapshot {
        initialized,
        groups,
        commands,
    })
}

/// 全量替换：清空旧数据后按数组顺序写回，并标记已初始化。
/// 所有字段均通过 `params!` 绑定，避免拼接 SQL 造成注入。
fn replace(conn: &mut Connection, snapshot: &QuickCommandSnapshot) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM quick_commands", [])?;
    tx.execute("DELETE FROM quick_command_groups", [])?;

    for (i, group) in snapshot.groups.iter().enumerate() {
        tx.execute(
            "INSERT INTO quick_command_groups (id, name, collapsed, sort_order) \
             VALUES (?1, ?2, ?3, ?4)",
            params![group.id, group.name, group.collapsed as i32, i as i64],
        )?;
    }
    for (i, command) in snapshot.commands.iter().enumerate() {
        tx.execute(
            "INSERT INTO quick_commands (id, name, command, group_id, shortcut, sort_order) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                command.id,
                command.name,
                command.command,
                command.group_id,
                command.shortcut,
                i as i64
            ],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO quick_command_meta (key, value) VALUES ('initialized', '1')",
        [],
    )?;
    tx.commit()
}

/// 取数据库锁（中毒时返回可读错误，不让 panic 穿透到 UI）
fn lock(state: &QuickCommandState) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
    state
        .conn
        .lock()
        .map_err(|_| "快速命令数据库锁失败".to_string())
}

/// 读取全部快速命令（首次启动时 initialized=false，前端写入空快照置位）
#[tauri::command]
pub fn quick_command_list(
    state: State<'_, QuickCommandState>,
) -> Result<QuickCommandSnapshot, String> {
    let conn = lock(&state)?;
    list(&conn).map_err(|e| format!("读取快速命令失败: {e}"))
}

/// 全量保存快速命令（分组与命令同事务替换，避免半写入状态）
#[tauri::command]
pub fn quick_command_save(
    state: State<'_, QuickCommandState>,
    snapshot: QuickCommandSnapshot,
) -> Result<(), String> {
    let mut conn = lock(&state)?;
    replace(&mut conn, &snapshot).map_err(|e| format!("保存快速命令失败: {e}"))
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
    fn empty_database_is_not_initialized() {
        let conn = mem();
        let snapshot = list(&conn).expect("读取空库");
        assert!(!snapshot.initialized);
        assert!(snapshot.groups.is_empty());
        assert!(snapshot.commands.is_empty());
    }

    #[test]
    fn save_roundtrip_preserves_order_and_nullable_fields() {
        let mut conn = mem();
        let snapshot = QuickCommandSnapshot {
            initialized: false,
            groups: vec![QuickCommandGroupRecord {
                id: "g1".into(),
                name: "系统".into(),
                collapsed: true,
            }],
            commands: vec![
                QuickCommandRecord {
                    id: "c1".into(),
                    name: "运行时长".into(),
                    command: "uptime".into(),
                    group_id: Some("g1".into()),
                    shortcut: None,
                },
                QuickCommandRecord {
                    id: "c2".into(),
                    name: "顶层".into(),
                    command: "whoami".into(),
                    group_id: None,
                    shortcut: Some("Ctrl+Alt+W".into()),
                },
            ],
        };
        replace(&mut conn, &snapshot).expect("保存");
        let loaded = list(&conn).expect("回读");
        assert!(loaded.initialized);
        assert_eq!(loaded.groups.len(), 1);
        assert!(loaded.groups[0].collapsed);
        assert_eq!(loaded.commands.len(), 2);
        assert_eq!(loaded.commands[0].id, "c1");
        assert_eq!(loaded.commands[0].group_id.as_deref(), Some("g1"));
        assert_eq!(loaded.commands[0].shortcut, None);
        assert_eq!(loaded.commands[1].id, "c2");
        assert_eq!(loaded.commands[1].group_id, None);
        assert_eq!(loaded.commands[1].shortcut.as_deref(), Some("Ctrl+Alt+W"));
    }

    #[test]
    fn replacing_with_empty_keeps_initialized_flag() {
        let mut conn = mem();
        replace(
            &mut conn,
            &QuickCommandSnapshot {
                initialized: false,
                groups: vec![QuickCommandGroupRecord {
                    id: "g1".into(),
                    name: "临时".into(),
                    collapsed: false,
                }],
                commands: vec![],
            },
        )
        .expect("首次保存");
        replace(&mut conn, &QuickCommandSnapshot::default()).expect("清空");
        let loaded = list(&conn).expect("回读");
        assert!(loaded.initialized);
        assert!(loaded.groups.is_empty());
        assert!(loaded.commands.is_empty());
    }
}
