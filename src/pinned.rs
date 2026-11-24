//! pinned —— 钉住连接的持久化（pinned.json）
//!
//! 职责：
//! - 存储连接列表中被「钉住」的连接快照：所属主机、本地 shell 种类、最近所在目录、tab 名字；
//! - 提供 `get_pinned_connections` / `set_pinned_connections` 两个 command。
//!
//! 数据流（前端主导）：
//! - 钉住时前端写入一条快照；运行期前端周期（10s）刷新目录与名字（CMD/PowerShell 查进程
//!   真实 cwd，SSH 查 sftp_cwd，Git Bash/WSL 走前端 cd 跟踪），因此关闭应用时磁盘上
//!   永远是最近状态，无需专门的「退出保存」钩子；
//! - 下次启动前端读取本文件，按快照逐条重开 tab 并 cd 进保存的目录。
//!
//! 存储位置：与 config.yaml 同目录（`~/.myterm/pinned.json`，便携模式跟随 exe）。
//! 采用 JSON 而非并入 config.yaml：config.yaml 每次保存都由带注释模板整体重写，
//! 放进高频变动的数据会把模板搅乱；独立文件读写互不干扰。

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::AppHandle;

/// 单条钉住的连接快照（字段与前端 PinnedConnection 对齐，camelCase）
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PinnedConnection {
    /// 稳定 id（前端生成，解除钉住/恢复映射用）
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

impl Default for PinnedConnection {
    fn default() -> Self {
        Self {
            id: String::new(),
            host_id: String::new(),
            shell: String::new(),
            cwd: String::new(),
            title: String::new(),
        }
    }
}

/// 持久化文件名（与 config.yaml 同目录）
const PINNED_FILE: &str = "pinned.json";

/// 串行化写盘（前端防抖后仍可能并发调用，避免 tmp 文件互相踩踏）
static WRITE_LOCK: Mutex<()> = Mutex::new(());

fn resolve_path(app: &AppHandle) -> std::path::PathBuf {
    // config::resolve_data_dir 为 pub（便携模式 exe 同级 / 默认 ~/.myterm）
    crate::config::resolve_data_dir(app).join(PINNED_FILE)
}

/// 读取钉住的连接列表；文件缺失/损坏时返回空列表（首次启动或数据丢失不报错）
#[tauri::command]
pub fn get_pinned_connections(app: AppHandle) -> Result<Vec<PinnedConnection>, String> {
    let path = resolve_path(&app);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        // 文件不存在是首次启动的正常路径，不算错误
        Err(_) => return Ok(Vec::new()),
    };
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(&text)
        .map_err(|e| format!("解析 {} 失败: {e}", path.display()))
}

/// 全量覆盖写入钉住的连接列表（前端持久化时整体提交，原子写避免半截文件）
#[tauri::command]
pub fn set_pinned_connections(
    app: AppHandle,
    items: Vec<PinnedConnection>,
) -> Result<(), String> {
    let path = resolve_path(&app);
    let text = serde_json::to_string_pretty(&items).map_err(|e| format!("序列化失败: {e}"))?;
    let _guard = WRITE_LOCK.lock().map_err(|_| "pinned 写锁损坏".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("写入 {} 失败: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("替换 {} 失败: {e}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
