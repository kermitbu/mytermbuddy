//! local_fs —— 本地文件系统（文件管理面板的本地分支）
//!
//! 与 `sftp.rs` 的远程分支对称：文件管理面板跟随主区活动终端，
//! 本地终端用本模块读写本机目录，SSH 终端仍走 SFTP。
//! 本地 shell 的默认起始目录也由本模块统一提供（spawn 与文件面板共用），保证两者一致。
//!
//! 安全约束（CODING_STANDARD）：所有路径经 `checked_path` 校验，拒绝 NUL 与 `..` 组件，
//! 避免 IPC 传入越界路径；单文件读写沿用 SFTP 的 25MB 上限，防止大字节经 IPC 撑爆内存。

use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 单文件传输硬上限（字节，与 sftp.rs 的 TRANSFER_LIMIT 一致）
const TRANSFER_LIMIT: u64 = 25 * 1024 * 1024;

/// 本地文件条目（字段名与 `sftp::SftpEntry` / 前端 FileEntry 对齐，前端无需按来源分支）
#[derive(Serialize)]
pub struct LocalEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: Option<u64>,
    pub mtime: Option<u32>,
    pub permissions: Option<u32>,
}

/// 本地 shell 的默认起始工作目录：Windows 取 `%USERPROFILE%`，其它平台取 `$HOME`，
/// 都取不到（或不是有效目录）时才回退应用进程当前目录。
///
/// `session::local::spawn_local_session` 与 `local_cwd` 共用它：终端实际启动目录与
/// 文件管理面板的默认目录必须一致。便携模式下进程目录可能是 exe 所在目录，
/// 若面板取进程目录、shell 取用户目录，就会出现「终端在 user 目录、面板却列别的盘」。
pub fn default_shell_cwd() -> PathBuf {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.filter(|p| p.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 路径护栏：空路径回落到默认 shell 起始目录；拒绝 NUL 与 `..` 组件（防路径越权）。
/// Windows 路径里的 `\` 由 `Path` 自行处理，两端的分隔符由前端统一成 `/`。
fn checked_path(raw: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() {
        return Ok(default_shell_cwd());
    }
    if raw.contains('\0') {
        return Err("路径含非法字符".into());
    }
    let p = Path::new(raw);
    if p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("路径不允许包含上级目录（..）".into());
    }
    Ok(p.to_path_buf())
}

/// 路径统一成前端易拼接的 `/` 风格（Windows 下 Rust 的 Path 同样接受 `/`）
fn display_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// 纯函数：枚举目录条目（与 Tauri 解耦，便于单测）
fn list_dir(dir: &Path) -> Result<Vec<LocalEntry>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("读取目录 {} 失败: {e}", dir.display()))?;
    let mut out = Vec::new();
    for item in rd {
        let entry = item.map_err(|e| format!("遍历目录失败: {e}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // read_dir 本身不返回 . / ..，这里再挡一次异常文件系统条目
        if name == "." || name == ".." {
            continue;
        }
        let ft = entry
            .file_type()
            .map_err(|e| format!("读取文件类型失败: {e}"))?;
        // 断链 / 无权限条目仍显示，只是缺少大小与时间
        let meta = entry.metadata().ok();
        let (size, mtime, permissions) = match &meta {
            Some(m) => {
                let modified = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .and_then(|d| u32::try_from(d.as_secs()).ok());
                // Windows 无 POSIX mode：用只读位近似，保持前端权限列可显示
                let perm = if m.permissions().readonly() {
                    0o444
                } else {
                    0o644
                };
                (Some(m.len()), modified, Some(perm))
            }
            None => (None, None, None),
        };
        out.push(LocalEntry {
            name,
            is_dir: ft.is_dir(),
            is_symlink: ft.is_symlink(),
            size,
            mtime,
            permissions,
        });
    }
    // 目录在前、同类按名称排序，贴合文件管理器习惯
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

/// 本地终端默认起始目录：与 `spawn_local_session` 实际设置给 shell 的目录严格一致。
#[tauri::command]
pub fn local_cwd() -> Result<String, String> {
    Ok(display_path(&checked_path("")?))
}

/// 列出本地目录
#[tauri::command]
pub fn local_list(path: String) -> Result<Vec<LocalEntry>, String> {
    list_dir(&checked_path(&path)?)
}

/// 读取本地小文件（下载）
#[tauri::command]
pub fn local_read(path: String) -> Result<Vec<u8>, String> {
    let p = checked_path(&path)?;
    let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    if size > TRANSFER_LIMIT {
        return Err(format!(
            "文件过大（约 {}MB），暂不支持下载",
            size / 1024 / 1024
        ));
    }
    fs::read(&p).map_err(|e| format!("读取文件失败: {e}"))
}

/// 写入本地文件（上传 / 覆盖写）
#[tauri::command]
pub fn local_write(path: String, data: Vec<u8>) -> Result<u64, String> {
    if data.len() as u64 > TRANSFER_LIMIT {
        return Err("上传内容过大".into());
    }
    let p = checked_path(&path)?;
    fs::write(&p, &data).map_err(|e| format!("写入文件失败: {e}"))?;
    Ok(data.len() as u64)
}

/// 新建本地目录（不递归创建父目录，避免越界写入）
#[tauri::command]
pub fn local_mkdir(path: String) -> Result<(), String> {
    fs::create_dir(checked_path(&path)?).map_err(|e| format!("新建目录失败: {e}"))
}

/// 删除本地文件或空目录（与 SFTP 分支一致，目录需为空）
#[tauri::command]
pub fn local_remove(path: String) -> Result<(), String> {
    let p = checked_path(&path)?;
    let meta = fs::symlink_metadata(&p).map_err(|e| format!("读取文件信息失败: {e}"))?;
    if meta.is_dir() {
        fs::remove_dir(&p).map_err(|e| format!("删除目录失败（目录需为空）: {e}"))
    } else {
        fs::remove_file(&p).map_err(|e| format!("删除文件失败: {e}"))
    }
}

/// 重命名 / 移动本地条目
#[tauri::command]
pub fn local_rename(old_path: String, new_path: String) -> Result<(), String> {
    fs::rename(checked_path(&old_path)?, checked_path(&new_path)?)
        .map_err(|e| format!("重命名失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_path_rejects_parent_dir_and_nul() {
        assert!(checked_path("../secret").is_err());
        assert!(checked_path("a/../b").is_err());
        assert!(checked_path("bad\0path").is_err());
        assert!(checked_path("").is_ok());
    }

    #[test]
    fn display_path_normalizes_separators() {
        assert_eq!(
            display_path(Path::new(r"C:\Users\kermit")),
            "C:/Users/kermit"
        );
    }

    #[test]
    fn list_dir_lists_entries_directories_first() {
        let dir = std::env::temp_dir().join(format!("myterm-local-fs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"hello").unwrap();
        fs::create_dir(dir.join("sub")).unwrap();

        let entries = list_dir(&dir).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"a.txt"));
        assert!(names.contains(&"sub"));
        assert!(!names.contains(&"."));
        assert_eq!(entries[0].name, "sub");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn default_shell_cwd_is_shared_by_empty_path() {
        let dir = default_shell_cwd();
        assert!(dir.is_dir());
        #[cfg(windows)]
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            assert_eq!(dir, PathBuf::from(profile));
        }
        // 文件面板传空路径、local_cwd 的空路径回退都落到同一个默认目录
        assert_eq!(checked_path("").unwrap(), dir);
    }
}
