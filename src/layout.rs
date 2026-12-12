//! layout —— 界面布局持久化（SQLite）
//!
//! 与 `command_history` / `hosts` / `quick_commands` 共用 `myterm.db`（见 `config::DB_FILE`），
//! 单独一张表 `ui_layout`：固定单行（`id = 1`），`data` 存整个布局快照的 JSON。
//!
//! 保存内容 = 「dock（活动栏）停靠左/右 + 三栏显隐 + 左右栏宽度 + 各侧栏面板归属与激活态」。
//! 这些是纯界面状态（不属于业务数据），用单行 JSON 快照而不是逐字段建表：
//! 后续新增布局字段只改结构体，不需要写 ALTER TABLE 迁移。
//!
//! 前端 `panelStore` 启动时读回（缺失/解析失败一律回落默认布局），
//! 之后任一布局变化防抖回写；写失败只记日志，不影响界面。

use std::fs;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

/// 建表语句（IF NOT EXISTS 保证重复启动幂等）
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS ui_layout (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        data TEXT NOT NULL
    );
";

/// 单个侧栏面板的布局：归属哪一侧、是否在该侧独占激活
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelLayoutRecord {
    /// 面板 id（与前端 PanelId 一致，未知 id 由前端忽略）
    pub id: String,
    /// 归属侧：left / right（非法值由前端回落默认）
    pub dock_side: String,
    /// 是否在该侧激活显示
    pub active: bool,
}

/// 一份完整的界面布局快照（字段名与前端 LayoutSnapshot 一致）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutSnapshot {
    /// 活动栏停靠侧：left / right
    pub activity_bar_side: String,
    /// 活动栏是否显示
    pub show_activity_bar: bool,
    /// 左侧栏是否展开
    pub show_left_sidebar: bool,
    /// 右侧栏是否展开
    pub show_right_sidebar: bool,
    /// 左栏宽度（px，前端已按 180~480 收敛）
    pub left_width: u32,
    /// 右栏宽度（px，前端已按 200~560 收敛）
    pub right_width: u32,
    /// 各侧栏面板的归属与激活态（主区标签页型面板如设置不在此列）
    pub panels: Vec<PanelLayoutRecord>,
}

/// 布局数据库状态：单连接 + Mutex（rusqlite Connection 非 Sync，不能直接放 State）
pub struct LayoutState {
    conn: Mutex<Connection>,
}

impl LayoutState {
    /// 打开（必要时创建目录与数据库文件）并建表
    pub fn load(app: &AppHandle) -> Result<Self, String> {
        let dir = crate::config::resolve_data_dir(app);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("创建数据目录 {} 失败: {e}", dir.display()))?;
        let path = dir.join(crate::config::DB_FILE);
        let conn = Connection::open(&path)
            .map_err(|e| format!("打开数据库 {} 失败: {e}", path.display()))?;
        // 与 history / hosts / quick_commands 共用同一个文件，写冲突时等待锁
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| format!("设置数据库忙等待失败: {e}"))?;
        ensure_schema(&conn).map_err(|e| format!("初始化界面布局表失败: {e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 内存库降级：磁盘不可用时布局仍能在本次会话内保存，不阻塞启动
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

/// 读取布局：库里还没有记录（首次启动）或 JSON 解析失败时返回 None，由前端用默认布局
fn read(conn: &Connection) -> Option<LayoutSnapshot> {
    let data = conn
        .query_row("SELECT data FROM ui_layout WHERE id = 1", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .ok()
        .flatten()?;
    match serde_json::from_str::<LayoutSnapshot>(&data) {
        Ok(snapshot) => Some(snapshot),
        Err(e) => {
            log::warn!("ui_layout 解析失败，回落默认布局: {e}");
            None
        }
    }
}

/// 写入布局：固定单行 upsert（始终只保留一份最新快照）
fn write(conn: &Connection, snapshot: &LayoutSnapshot) -> rusqlite::Result<()> {
    let data = serde_json::to_string(snapshot).unwrap_or_else(|_| "{}".to_string());
    conn.execute(
        "INSERT INTO ui_layout (id, data) VALUES (1, ?1) \
         ON CONFLICT(id) DO UPDATE SET data = excluded.data",
        params![data],
    )?;
    Ok(())
}

fn lock(state: &LayoutState) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
    state
        .conn
        .lock()
        .map_err(|_| "界面布局数据库锁失败".to_string())
}

/// 读取上次保存的界面布局（无记录返回 null）
#[tauri::command]
pub fn get_ui_layout(state: State<'_, LayoutState>) -> Result<Option<LayoutSnapshot>, String> {
    let conn = lock(&state)?;
    // read() 内部已把「无记录 / 解析失败」归一为 None，这里只剩锁错误会返回 Err
    Ok(read(&conn))
}

/// 保存界面布局（前端布局变化后防抖调用）
#[tauri::command]
pub fn set_ui_layout(
    state: State<'_, LayoutState>,
    layout: LayoutSnapshot,
) -> Result<(), String> {
    let conn = lock(&state)?;
    write(&conn, &layout).map_err(|e| format!("保存界面布局失败: {e}"))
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
    fn empty_database_returns_none() {
        let conn = mem();
        assert!(read(&conn).is_none(), "首次启动应回落默认布局");
    }

    #[test]
    fn save_roundtrip_keeps_all_fields() {
        let conn = mem();
        let snapshot = LayoutSnapshot {
            activity_bar_side: "right".into(),
            show_activity_bar: false,
            show_left_sidebar: false,
            show_right_sidebar: true,
            left_width: 300,
            right_width: 420,
            panels: vec![
                PanelLayoutRecord {
                    id: "sessions".into(),
                    dock_side: "right".into(),
                    active: false,
                },
                PanelLayoutRecord {
                    id: "resource-monitor".into(),
                    dock_side: "right".into(),
                    active: true,
                },
            ],
        };
        write(&conn, &snapshot).expect("保存");
        let loaded = read(&conn).expect("回读");
        assert_eq!(loaded.activity_bar_side, "right");
        assert!(!loaded.show_activity_bar);
        assert!(!loaded.show_left_sidebar);
        assert!(loaded.show_right_sidebar);
        assert_eq!(loaded.left_width, 300);
        assert_eq!(loaded.right_width, 420);
        assert_eq!(loaded.panels.len(), 2);
        assert_eq!(loaded.panels[0].id, "sessions");
        assert_eq!(loaded.panels[1].id, "resource-monitor");
        assert!(loaded.panels[1].active);
        // 再次保存只覆盖同一行，不会累积多份快照
        write(&conn, &snapshot).expect("覆盖保存");
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM ui_layout", [], |row| row.get(0))
            .expect("统计行数");
        assert_eq!(count, 1);
    }

    #[test]
    fn broken_json_falls_back_to_none() {
        let conn = mem();
        conn.execute("INSERT INTO ui_layout (id, data) VALUES (1, 'not-json')", [])
            .expect("写入脏数据");
        assert!(read(&conn).is_none(), "解析失败应按无记录处理");
    }
}
