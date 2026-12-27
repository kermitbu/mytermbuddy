//! completion::frecency —— 补全候选的 frecency（频率 + 最近使用）持久化。
//!
//! 与其它模块共用 `mytermbuddy.db` 的 SQLite 连接（`crate::db::Db`），新增独立表
//! `completion_frecency`，以 `(scope, kind, path)` 为主键累计访问次数与最近使用时间。
//! scope 区分本地与远端主机（`local` / `remote:<host_id>`），避免不同机器的同名目录
//! 互相污染排序；kind 区分目录与文件。分值在读取时按「次数 × 时间衰减」实时计算，
//! 不把时间相关的分值写死到库里，重启或长时间空闲后排序仍准确。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};

use crate::db::Db;

/// 建表语句：重复启动幂等。
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS completion_frecency (
        scope TEXT NOT NULL,
        kind TEXT NOT NULL,
        path TEXT NOT NULL,
        use_count INTEGER NOT NULL DEFAULT 1,
        last_used INTEGER NOT NULL,
        PRIMARY KEY (scope, kind, path)
    );
    CREATE INDEX IF NOT EXISTS idx_completion_frecency_scope
        ON completion_frecency(scope, last_used DESC);
";

/// 单次记录前做的路径长度护栏，避免异常输入撑大数据库
const MAX_PATH_LEN: usize = 4096;

/// frecency 存储：持有共享数据库连接，按需读写小表。
pub struct FrecencyStore {
    db: Arc<Db>,
}

impl FrecencyStore {
    /// 初始化表结构并持有共享连接；建表失败返回错误由调用方决定是否降级。
    pub fn new(db: Arc<Db>) -> Result<Self, String> {
        {
            let conn = db
                .conn
                .lock()
                .map_err(|_| "补全 frecency 数据库锁失败".to_string())?;
            ensure_schema(&conn).map_err(|e| format!("初始化补全 frecency 表失败: {e}"))?;
        }
        Ok(Self { db })
    }

    /// 记录一次候选采用：同 (scope, kind, path) 累加次数并刷新最近使用时间。
    pub fn record(&self, scope: &str, kind: &str, path: &str) -> Result<(), String> {
        if scope.is_empty() || path.is_empty() || path.chars().count() > MAX_PATH_LEN {
            return Err("补全使用记录参数非法".into());
        }
        let kind = normalize_kind(kind);
        let now = now_millis();
        let conn = self
            .db
            .conn
            .lock()
            .map_err(|_| "补全 frecency 数据库锁失败".to_string())?;
        conn.execute(
            "INSERT INTO completion_frecency (scope, kind, path, use_count, last_used) \
             VALUES (?1, ?2, ?3, 1, ?4) \
             ON CONFLICT(scope, kind, path) DO UPDATE SET \
                use_count = use_count + 1, last_used = excluded.last_used",
            params![scope, kind, path, now],
        )
        .map_err(|e| format!("写入补全 frecency 失败: {e}"))?;
        Ok(())
    }

    /// 读取某 scope + kind 下全部条目的 frecency 分值（绝对路径 → 分值）。
    pub fn scores(&self, scope: &str, kind: &str) -> Result<HashMap<String, f64>, String> {
        let kind = normalize_kind(kind);
        let now = now_millis();
        let conn = self
            .db
            .conn
            .lock()
            .map_err(|_| "补全 frecency 数据库锁失败".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT path, use_count, last_used FROM completion_frecency \
                 WHERE scope = ?1 AND kind = ?2",
            )
            .map_err(|e| format!("查询补全 frecency 失败: {e}"))?;
        let rows = stmt
            .query_map(params![scope, kind], |row| {
                let path: String = row.get(0)?;
                let count: i64 = row.get(1)?;
                let last_used: i64 = row.get(2)?;
                Ok((path, count, last_used))
            })
            .map_err(|e| format!("读取补全 frecency 失败: {e}"))?;
        let mut map = HashMap::new();
        for row in rows {
            let (path, count, last_used) =
                row.map_err(|e| format!("解析补全 frecency 失败: {e}"))?;
            map.insert(path, frecency_score(count, last_used, now));
        }
        Ok(map)
    }
}

/// 建表（幂等）。
fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)
}

/// kind 归一化：除显式 `file` 外一律按目录处理，防止手改库产生不可预期分组。
fn normalize_kind(kind: &str) -> &'static str {
    if kind == "file" {
        "file"
    } else {
        "dir"
    }
}

/// frecency 分值：使用次数 × 时间衰减系数。
///
/// 衰减分档（与经典 frecency 思路一致）：1 小时内 ×4、1 天内 ×2、1 周内 ×1、
/// 1 月内 ×0.5、更早 ×0.25。时间只影响读取时的分值，不写回数据库。
pub fn frecency_score(use_count: i64, last_used_ms: i64, now_ms: i64) -> f64 {
    let count = use_count.max(1) as f64;
    let age_ms = now_ms.saturating_sub(last_used_ms).max(0);
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 86_400_000;
    const WEEK: i64 = 7 * DAY;
    const MONTH: i64 = 30 * DAY;
    let weight = if age_ms <= HOUR {
        4.0
    } else if age_ms <= DAY {
        2.0
    } else if age_ms <= WEEK {
        1.0
    } else if age_ms <= MONTH {
        0.5
    } else {
        0.25
    };
    count * weight
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_store() -> FrecencyStore {
        let db = Arc::new(Db::in_memory().expect("内存数据库初始化失败"));
        FrecencyStore::new(db).expect("建表失败")
    }

    #[test]
    fn record_accumulates_and_scores_decay_by_age() {
        let store = test_store();
        store.record("local", "dir", "/usr").unwrap();
        store.record("local", "dir", "/usr").unwrap();
        store.record("local", "dir", "/var").unwrap();
        let scores = store.scores("local", "dir").unwrap();
        // 刚记录的两条：/usr 次数 2 分值更高
        assert!(scores["/usr"] > scores["/var"]);
        // 不同 scope / kind 互不影响
        assert!(store.scores("remote:host1", "dir").unwrap().is_empty());
        assert!(store.scores("local", "file").unwrap().is_empty());
    }

    #[test]
    fn frecency_decays_with_time_buckets() {
        let now = 1_000_000_000i64;
        let hour = 3_600_000i64;
        assert_eq!(frecency_score(2, now - 10, now), 8.0);
        assert_eq!(frecency_score(2, now - 2 * hour, now), 4.0);
        assert_eq!(frecency_score(2, now - 2 * 24 * hour, now), 2.0);
        assert_eq!(frecency_score(2, now - 10 * 24 * hour, now), 1.0);
        assert_eq!(frecency_score(2, now - 60 * 24 * hour, now), 0.5);
    }
}
