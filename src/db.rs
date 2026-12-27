//! 全应用共享的 SQLite 连接。
//!
//! 命令历史、主机、快速命令与界面布局四张表都落在同一个 `mytermbuddy.db`。
//! 以前每个模块启动时各自 `Connection::open` 并各建一遍表，冷启动要打开同一文件四次；
//! 现在由本模块统一打开一次、各模块共享同一个连接，写入天然串行，也避免跨连接锁竞争。
//!
//! `rusqlite::Connection` 非 Sync，继续用 `Mutex` 包一层；各模块的访问都很轻量
//! （单条查询 / 小事务），串行化开销可以忽略。

use std::sync::Mutex;
use std::time::Duration;

use rusqlite::Connection;
use tauri::AppHandle;

pub struct Db {
    pub conn: Mutex<Connection>,
}

impl Db {
    /// 打开（必要时创建目录与数据库文件）。失败由调用方决定是否降级为内存库。
    pub fn open(app: &AppHandle) -> Result<Self, String> {
        let dir = crate::config::resolve_data_dir(app);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("创建数据目录 {} 失败: {e}", dir.display()))?;
        let path = dir.join(crate::config::DB_FILE);
        let conn = Connection::open(&path)
            .map_err(|e| format!("打开数据库 {} 失败: {e}", path.display()))?;
        // 磁盘抖动时等待锁，而不是直接返回 SQLITE_BUSY
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| format!("设置数据库忙等待失败: {e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// 内存库降级：磁盘不可用时本次会话内的功能仍可用，不阻塞启动
    pub fn in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }
}
