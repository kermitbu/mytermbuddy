//! history —— 命令历史持久化（SQLite）
//!
//! 全应用共用同一个数据库文件 `myterm.db`（见 `config::DB_FILE`），按模块分表保存
//! （本模块 `command_history`、`hosts` 模块的 `hosts` 等）；文件与 `config.yaml` 同目录
//! （见 `config::resolve_data_dir`）：
//! 1. 可执行程序同级存在 `config.yaml`（便携模式）→ 用可执行文件所在目录；
//! 2. 否则 → 用户目录下 `~/.myterm/myterm.db`。
//!
//! 表 `command_history`：
//! - `id` 自增主键（前端列表 key，不参与业务）；
//! - `command` 命令原文（每次执行 INSERT 新记录，完整时间线用于面板「连续重复合并显示」）；
//! - `session_id` 来源会话（可能为空：群发或已关闭会话）；
//! - `shell` 来源 shell 类型（cmd / gitbash / powershell / ssh …，空串=旧数据未知）；
//! - `time` 执行时间（Unix 毫秒，面板按时间展示）；
//! - `use_count` 单条记录固定为 1；累计次数由 `frequency` 查询按 (command, shell) 聚合 COUNT 得出。
//!
//! shell 维度：同一条命令在 cmd 和 Git Bash 里各算各的次数，避免跨 shell 混用；
//! 补全时优先当前 shell 的候选，其余 shell 的候选降权展示（前端做排序与标记）。

use std::fs;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use serde::Serialize;
use tauri::{AppHandle, State};

/// 数据库保留条数上限（同时是「高频补全集」的来源容量）
pub const MAX_ENTRIES: i64 = 5000;
/// 历史面板单次返回条数（最近 N 条足够翻查，避免前端一次渲染过多节点）
const LIST_LIMIT: i64 = 500;
/// 命令补全集上限：启动时按使用次数取前 N 条载入前端内存前缀树
const FREQUENT_LIMIT: i64 = 5000;

/// 建表语句（IF NOT EXISTS 保证重复启动幂等）
/// `use_count` 记录同一命令被执行的累计次数（高频识别用）；
/// `shell` 记录来源 shell 类型，`(command, shell)` 组合唯一决定一次计数；
/// `ai` 标记 AI 模式里输入的提示词（1=AI 提示词，不参与 shell 补全）
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS command_history (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        command TEXT NOT NULL,
        session_id TEXT,
        shell TEXT NOT NULL DEFAULT '',
        time INTEGER NOT NULL,
        use_count INTEGER NOT NULL DEFAULT 1,
        ai INTEGER NOT NULL DEFAULT 0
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
    /// 来源 shell 类型（cmd / gitbash / powershell / ssh …；空串=旧数据未知）
    pub shell: String,
    pub time: i64,
    /// 该命令累计执行次数（1=首次；高频命令据此标记）
    pub use_count: i64,
    /// 是否为 AI 模式输入的提示词（面板显示机器人图标，且不进入 shell 补全）
    pub ai: bool,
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
        let path = dir.join(crate::config::DB_FILE);
        let conn = Connection::open(&path)
            .map_err(|e| format!("打开数据库 {} 失败: {e}", path.display()))?;
        // 主机模块持有同一文件的另一条连接：并发写时等待锁，避免 SQLITE_BUSY 直接失败
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| format!("设置数据库忙等待失败: {e}"))?;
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

/// shell 标识 → 5 类之一（cmd / powershell / gitbash / wsl / ssh）；
/// 无法识别返回空串（旧数据 / 未知来源）。
/// 归类在写入与读取两端都做：WSL 各发行版（wsl-ubuntu-24.04…）统一算作 wsl，
/// 同名命令只在「同一类」内累加次数与参与提示，避免跨 shell 串提示。
fn shell_class(raw: &str) -> &'static str {
    let s = raw.trim().to_lowercase();
    if s.starts_with("wsl") {
        return "wsl";
    }
    if s.starts_with("ssh") {
        return "ssh";
    }
    if s == "cmd" {
        return "cmd";
    }
    if s.contains("powershell") || s == "pwsh" {
        return "powershell";
    }
    // Windows 下的本地 bash 即 Git Bash；兼容 git_bash 等历史写法
    if s.contains("gitbash") || s.contains("git_bash") || s == "bash" {
        return "gitbash";
    }
    ""
}

/// 建表 + 兼容旧库：早期版本的表缺少 `use_count` / `shell` / `ai` 列，
/// 启动时按需补列（use_count 默认 1、shell 默认空串、ai 默认 0，已有历史不丢）
fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;
    let mut stmt = conn.prepare("PRAGMA table_info(command_history)")?;
    let mut rows = stmt.query([])?;
    let mut has_use_count = false;
    let mut has_shell = false;
    let mut has_ai = false;
    while let Some(row) = rows.next()? {
        // table_info 第 2 列（索引 1）是列名
        let name: String = row.get(1)?;
        match name.as_str() {
            "use_count" => has_use_count = true,
            "shell" => has_shell = true,
            "ai" => has_ai = true,
            _ => {}
        }
    }
    drop(rows);
    if !has_use_count {
        conn.execute(
            "ALTER TABLE command_history ADD COLUMN use_count INTEGER NOT NULL DEFAULT 1",
            [],
        )?;
    }
    if !has_shell {
        conn.execute(
            "ALTER TABLE command_history ADD COLUMN shell TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }
    if !has_ai {
        conn.execute(
            "ALTER TABLE command_history ADD COLUMN ai INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

/// 写入一条：每次 INSERT 新记录（保持完整执行时间线，供前端面板做「连续重复合并显示」），
/// 随后按最近使用时间倒序截断到上限。use_count 固定为 1；累计次数由 frequency 查询聚合得出。
fn insert(
    conn: &mut Connection,
    command: &str,
    session_id: Option<String>,
    shell: &str,
    ai: bool,
) -> rusqlite::Result<HistoryEntry> {
    insert_limited(conn, command, session_id, shell, ai, MAX_ENTRIES)
}

/// 带截断上限的写入实现：`limit` 抽成参数，测试可用小规模数据验证淘汰逻辑
fn insert_limited(
    conn: &mut Connection,
    command: &str,
    session_id: Option<String>,
    shell: &str,
    ai: bool,
    limit: i64,
) -> rusqlite::Result<HistoryEntry> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let tx = conn.transaction()?;
    // 每次执行 INSERT 新记录 —— 保留完整时间线，前端面板据此做「连续重复合并显示」。
    // 之前的 UPDATE 去重模型只保留一条记录，导致连续执行在面板上也只显示一次，
    // 与用户预期的 Chrome 历史风格冲突。
    tx.execute(
        "INSERT INTO command_history (command, session_id, shell, time, use_count, ai) \
         VALUES (?1, ?2, ?3, ?4, 1, ?5)",
        params![command, session_id, shell, now, ai as i64],
    )?;
    let entry = HistoryEntry {
        id: tx.last_insert_rowid(),
        command: command.to_string(),
        session_id,
        shell: shell.to_string(),
        time: now,
        use_count: 1,
        ai,
    };
    // 超出上限时丢弃最久未使用的记录（按最近使用时间倒序保留最近 limit 条）
    tx.execute(
        "DELETE FROM command_history WHERE id NOT IN \
         (SELECT id FROM command_history ORDER BY time DESC, id DESC LIMIT ?1)",
        params![limit],
    )?;
    tx.commit()?;
    Ok(entry)
}

/// 读取最近 `limit` 条（时间倒序，最新在前）
fn list(conn: &Connection, limit: i64) -> rusqlite::Result<Vec<HistoryEntry>> {
    query_entries(
        conn,
        "SELECT id, command, session_id, shell, time, use_count, ai FROM command_history \
         ORDER BY time DESC, id DESC LIMIT ?1",
        limit,
    )
}

/// 按使用次数倒序取前 `limit` 条（高频命令集合，供前端启动时建前缀树）。
/// 每次执行 INSERT 新记录后，use_count 固定为 1，累计次数改用 GROUP BY + COUNT(*) 聚合得出。
fn frequency(conn: &Connection, limit: i64) -> rusqlite::Result<Vec<HistoryEntry>> {
    let mut stmt = conn.prepare(
        "SELECT command, session_id, shell, MAX(time) AS time, COUNT(*) AS use_count, 0 AS ai \
         FROM command_history \
         WHERE ai = 0 \
         GROUP BY command, shell \
         ORDER BY COUNT(*) DESC, MAX(time) DESC \
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |row| {
        let command: String = row.get(0)?;
        let session_id: Option<String> = row.get(1)?;
        let raw_shell: String = row.get(2)?;
        let time: i64 = row.get(3)?;
        let count: i64 = row.get(4)?;
        Ok(HistoryEntry {
            // 聚合查询无真实 id，给 0（前端只用 command + shell + use_count + time 来排序补全候选）
            id: 0,
            command,
            session_id,
            shell: shell_class(&raw_shell).to_string(),
            time,
            use_count: count,
            ai: false,
        })
    })?;
    rows.collect()
}

/// 共用查询与行映射（列表与高频集查询字段一致，只差排序）
fn query_entries(conn: &Connection, sql: &str, limit: i64) -> rusqlite::Result<Vec<HistoryEntry>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![limit], |row| {
        // 读取时也做归类：上一版曾按原始标识（如 wsl-ubuntu-24.04）落库，统一收敛到 5 类
        let raw_shell: String = row.get(3)?;
        Ok(HistoryEntry {
            id: row.get(0)?,
            command: row.get(1)?,
            session_id: row.get(2)?,
            shell: shell_class(&raw_shell).to_string(),
            time: row.get(4)?,
            use_count: row.get(5)?,
            ai: row.get(6)?,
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

/// 列出最近历史（最新在前，最多 LIST_LIMIT 条）
#[tauri::command]
pub fn history_list(state: State<'_, HistoryState>) -> Result<Vec<HistoryEntry>, String> {
    let conn = lock(&state)?;
    list(&conn, LIST_LIMIT).map_err(|e| format!("读取命令历史失败: {e}"))
}

/// 列出高频历史（按使用次数倒序，默认取 FREQUENT_LIMIT 条）：
/// 前端启动时把它载入内存并构建前缀树，用于输入时的命令补全。
#[tauri::command]
pub fn history_frequent(
    state: State<'_, HistoryState>,
    limit: Option<i64>,
) -> Result<Vec<HistoryEntry>, String> {
    // 收敛上限，避免误传超大值把整库拉进内存
    let limit = limit.unwrap_or(FREQUENT_LIMIT).clamp(1, MAX_ENTRIES);
    let conn = lock(&state)?;
    frequency(&conn, limit).map_err(|e| format!("读取高频命令失败: {e}"))
}

/// 新增一条命令历史；返回落库后的完整条目（含真实 id），供前端替换乐观占位项。
/// `shell` 为来源 shell 类型（前端按会话推导，缺省/空串记为「未知」）。
#[tauri::command]
pub fn history_add(
    state: State<'_, HistoryState>,
    command: String,
    session_id: Option<String>,
    shell: Option<String>,
    ai: Option<bool>,
) -> Result<HistoryEntry, String> {
    let cmd = command.trim();
    if cmd.is_empty() {
        return Err("命令为空，忽略写入".to_string());
    }
    // 归一到 5 类（cmd/powershell/gitbash/wsl/ssh）：同一条命令只在同一类内计数
    let shell = shell_class(&shell.unwrap_or_default());
    let mut conn = lock(&state)?;
    insert(&mut conn, cmd, session_id, shell, ai.unwrap_or(false))
        .map_err(|e| format!("写入命令历史失败: {e}"))
}

/// 清空历史
#[tauri::command]
pub fn history_clear(state: State<'_, HistoryState>) -> Result<(), String> {
    let conn = lock(&state)?;
    conn.execute("DELETE FROM command_history", [])
        .map_err(|e| format!("清空命令历史失败: {e}"))?;
    Ok(())
}

/// 删除单条历史（按 id）：用于清理误入某一 shell 类的错误记录（如旧版跨壳提示带入的命令）
#[tauri::command]
pub fn history_remove(state: State<'_, HistoryState>, id: i64) -> Result<(), String> {
    let conn = lock(&state)?;
    conn.execute("DELETE FROM command_history WHERE id = ?1", params![id])
        .map_err(|e| format!("删除命令历史失败: {e}"))?;
    Ok(())
}

/// 批量删除历史（按 id 列表）：历史面板多选删除入口
#[tauri::command]
pub fn history_remove_many(state: State<'_, HistoryState>, ids: Vec<i64>) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let conn = lock(&state)?;
    // 一次性 DELETE：先把 id 列表建成临时表，再 JOIN 删除。
    // 避免拼 SQL IN (?, ?, ?) 占位符数量随 ids 变化；Rusqlite 单个 prepared 语句
    // 的参数上限约 1000，临时表方案一次搞定任意数量。
    conn.execute("CREATE TEMP TABLE _rm_ids (id INTEGER PRIMARY KEY)", [])
        .map_err(|e| format!("创建临时表失败: {e}"))?;
    let mut ins = conn
        .prepare("INSERT INTO _rm_ids (id) VALUES (?1)")
        .map_err(|e| format!("准备插入语句失败: {e}"))?;
    for id in &ids {
        ins.execute(params![id])
            .map_err(|e| format!("写入待删 id 失败: {e}"))?;
    }
    conn.execute(
        "DELETE FROM command_history WHERE id IN (SELECT id FROM _rm_ids)",
        [],
    )
    .map_err(|e| format!("批量删除命令历史失败: {e}"))?;
    conn.execute("DROP TABLE _rm_ids", [])
        .map_err(|e| format!("清理临时表失败: {e}"))?;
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
        // 模拟早期版本表结构（无 use_count / shell 列）并写入一条旧记录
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
        let (count, shell): (i64, String) = conn
            .query_row(
                "SELECT use_count, shell FROM command_history WHERE command = 'old'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取迁移结果");
        assert_eq!(count, 1, "旧记录迁移后默认计数为 1");
        assert_eq!(shell, "", "旧记录迁移后来源 shell 为空串（未知）");
    }

    #[test]
    fn ai_entries_roundtrip_and_skip_frequency() {
        // AI 提示词落库带 ai 标记，且不进入 shell 补全用的高频集合
        let mut conn = mem();
        let entry = insert(
            &mut conn,
            "查看磁盘占用",
            Some("s1".into()),
            "gitbash",
            true,
        )
        .expect("写入 AI 提示词");
        assert!(entry.ai);
        let all = list(&conn, LIST_LIMIT).expect("读取");
        assert!(all[0].ai, "列表查询应带回 ai 标记");
        // 普通命令重复执行才进高频；AI 提示词即使出现多次也不应出现在高频集
        insert(&mut conn, "ls", None, "gitbash", false).expect("插入");
        insert(&mut conn, "查看磁盘占用", None, "gitbash", true).expect("再插 AI");
        let top = frequency(&conn, 10).expect("读取高频");
        assert!(top.iter().all(|e| !e.ai && e.command != "查看磁盘占用"));
    }

    #[test]
    fn shell_class_groups_into_five_kinds() {
        // 5 类：cmd / powershell / gitbash / wsl / ssh；WSL 各发行版与 pwsh 均收敛到对应类
        assert_eq!(shell_class("cmd"), "cmd");
        assert_eq!(shell_class("PowerShell"), "powershell");
        assert_eq!(shell_class("pwsh"), "powershell");
        assert_eq!(shell_class("gitbash"), "gitbash");
        assert_eq!(shell_class("bash"), "gitbash");
        assert_eq!(shell_class("wsl-ubuntu-24.04"), "wsl");
        assert_eq!(shell_class("wsl"), "wsl");
        assert_eq!(shell_class("ssh"), "ssh");
        assert_eq!(shell_class(""), "", "未知来源保持为空串");
    }

    #[test]
    fn query_normalizes_legacy_raw_shell() {
        // 上一版可能按原始标识落库（如 wsl-ubuntu-24.04），读取时应归一到 5 类
        let conn = mem();
        conn.execute(
            "INSERT INTO command_history (command, session_id, shell, time, use_count) \
             VALUES ('ls', NULL, 'wsl-ubuntu-24.04', 1, 1)",
            [],
        )
        .expect("插入原始标识");
        let all = list(&conn, LIST_LIMIT).expect("读取");
        assert_eq!(all[0].shell, "wsl", "原始 WSL 发行版标识应归一为 wsl");
    }

    #[test]
    fn insert_keeps_full_timeline() {
        // 后端改为每次 INSERT 新记录，保留完整时间线供前端面板做「连续重复合并显示」
        let mut conn = mem();
        let first = insert(&mut conn, "ls", Some("s1".into()), "powershell", false).expect("插入");
        let second =
            insert(&mut conn, "ls", Some("s2".into()), "powershell", false).expect("再插入");
        let all = list(&conn, LIST_LIMIT).expect("读取");
        assert_eq!(all.len(), 2, "两次执行应各保留一条（完整时间线）");
        assert_ne!(first.id, second.id, "两次 INSERT 应各得独立 id");
        assert_eq!(all[0].id, second.id, "最新一条在最前");
        assert_eq!(all[0].command, "ls");
        assert_eq!(all[0].use_count, 1, "单条记录的 use_count 固定为 1");
        assert_eq!(all[1].id, first.id);
    }

    #[test]
    fn frequency_aggregates_by_command_and_shell() {
        // frequency 改用 GROUP BY + COUNT 聚合，同 command+shell 的多次执行应合并计数
        let mut conn = mem();
        for _ in 0..3 {
            insert(&mut conn, "ls", None, "powershell", false).expect("插入");
        }
        for _ in 0..2 {
            insert(&mut conn, "ls", None, "gitbash", false).expect("gitbash 插入");
        }
        insert(&mut conn, "pwd", None, "powershell", false).expect("插入");
        let top = frequency(&conn, 10).expect("读取高频");
        assert_eq!(top.len(), 3, "GROUP BY command+shell 应有 3 组");
        // powershell 的 ls 出现 3 次应排最前
        assert_eq!(top[0].command, "ls");
        assert_eq!(top[0].shell, "powershell");
        assert_eq!(top[0].use_count, 3);
        // gitbash 的 ls 出现 2 次排第二
        assert_eq!(top[1].command, "ls");
        assert_eq!(top[1].shell, "gitbash");
        assert_eq!(top[1].use_count, 2);
    }

    #[test]
    fn frequency_orders_by_use_count() {
        let mut conn = mem();
        // ls 用 3 次、git status 用 2 次、pwd 用 1 次：高频集合应按次数倒序
        for _ in 0..3 {
            insert(&mut conn, "ls", None, "powershell", false).expect("插入");
        }
        for _ in 0..2 {
            insert(&mut conn, "git status", None, "gitbash", false).expect("插入");
        }
        insert(&mut conn, "pwd", None, "powershell", false).expect("插入");
        let top = frequency(&conn, 10).expect("读取高频");
        let cmds: Vec<&str> = top.iter().map(|e| e.command.as_str()).collect();
        assert_eq!(cmds, vec!["ls", "git status", "pwd"]);
        assert_eq!(top[0].use_count, 3);
    }

    #[test]
    fn insert_truncates_to_limit() {
        let mut conn = mem();
        // 用小上限（50）验证淘汰逻辑，避免测试里插入数千条拖慢用例
        let limit = 50;
        for i in 0..(limit + 5) {
            insert_limited(&mut conn, &format!("cmd-{i}"), None, "cmd", false, limit)
                .expect("插入");
        }
        let all = list(&conn, limit).expect("读取");
        assert_eq!(all.len() as i64, limit, "应截断到上限");
        assert_eq!(
            all[0].command,
            format!("cmd-{}", limit + 4),
            "最新一条在最前"
        );
        assert_eq!(
            all.last().map(|e| e.command.clone()).unwrap_or_default(),
            "cmd-5".to_string(),
            "最旧的 5 条应被淘汰"
        );
    }
}
