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
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 单文件传输硬上限（字节，与 sftp.rs 的 TRANSFER_LIMIT 一致）
const TRANSFER_LIMIT: u64 = 25 * 1024 * 1024;

/// Windows DOS 隐藏属性位（FILE_ATTRIBUTE_HIDDEN），file_attributes 位掩码用
#[cfg(windows)]
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

/// 本地文件条目（字段名与 `sftp::SftpEntry` / 前端 FileEntry 对齐，前端无需按来源分支）
#[derive(Serialize)]
pub struct LocalEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: Option<u64>,
    pub mtime: Option<u32>,
    pub permissions: Option<u32>,
    /// 是否隐藏条目：Windows 取 DOS 隐藏属性位，`.` 开头按 Linux 惯例统一视为隐藏；
    /// 前端「显示隐藏文件」开关关闭时不渲染该条目（判定收在后端，前端零重复逻辑）
    pub hidden: bool,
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
        // 隐藏判定：Windows 取 DOS 隐藏属性位；`.` 开头按 Linux 惯例统一视为隐藏
        // （规则收敛在后端，前端「显示隐藏文件」开关只做过滤不做判定）。meta 缺失
        // （断链 / 无权限）时按名字规则兜底。
        let hidden = {
            #[cfg(windows)]
            let dos_hidden = meta
                .as_ref()
                .is_some_and(|m| m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0);
            #[cfg(not(windows))]
            let dos_hidden = false;
            dos_hidden || name.starts_with('.')
        };
        out.push(LocalEntry {
            hidden,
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

/// 本机驱动器/根路径条目（文件穿梭在「我的电脑」虚拟根下列出盘符用）。
#[derive(Serialize)]
pub struct LocalDrive {
    /// 展示名：Windows 为盘符（如 `C:`），其它平台为 `/`
    pub name: String,
    /// 可直接传给 `local_list` 的根路径（统一 `/` 风格，如 `C:/`）
    pub path: String,
}

/// 列出本机根路径：Windows 返回所有存在的盘符（A-Z 探测，与 `session::local`
/// 的盘符探测同策略：纯文件系统调用、零进程创建），其它平台返回单一根 `/`。
#[tauri::command]
pub fn local_drives() -> Result<Vec<LocalDrive>, String> {
    #[cfg(windows)]
    {
        let mut drives = Vec::new();
        for letter in b'A'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            if Path::new(&root).exists() {
                drives.push(LocalDrive {
                    name: format!("{}:", letter as char),
                    path: format!("{}:/", letter as char),
                });
            }
        }
        Ok(drives)
    }
    #[cfg(not(windows))]
    {
        Ok(vec![LocalDrive {
            name: "/".into(),
            path: "/".into(),
        }])
    }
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

/// 检查本地路径是否为存在的目录（cd 候选过滤用，轻量 stat 不遍历）
#[tauri::command]
pub fn local_path_exists(path: String) -> bool {
    let p = Path::new(&path);
    // 绝对路径直接检查；相对路径不做解析（调用方已在前端解析成绝对路径）
    p.is_dir()
}

/// 用系统默认程序打开本地文件 / 目录（文件管理右键「打开」入口；目录走资源管理器）。
/// 经 checked_path 护栏后仍要求路径真实存在，避免把不存在的路径抛给系统关联程序。
/// 复用 tauri-plugin-opener，无新依赖。
#[tauri::command]
pub fn local_open(path: String) -> Result<(), String> {
    let p = checked_path(&path)?;
    if !p.exists() {
        return Err(format!("路径不存在: {}", p.display()));
    }
    tauri_plugin_opener::open_path(&p, None::<&str>).map_err(|e| format!("打开失败: {e}"))
}

// ===== cd 模糊跳转的目录名匹配 =====
//
// 规则对齐项目内置 ble.sh 的 ambiguous 补全（lib/core-complete.sh L4399-4411 的逐级 fallback）：
// 精确前缀 → 子串(:m:) → 首字符锚定子序列(:a:) → 纯子序列(:A:)，某一级有候选就不再放宽。
// 匹配只针对「目录名数组」，不关心目录来自本机 local_list 还是远端 sftp_list；
// 结果会被前端写回 PTY 当作 cd 参数，故这里同时负责把不安全名字挡在候选之外。

/// 打分元组各分量都越小越好；不同级别主指标含义不同，因此只在同级内比较。
type FuzzyScore = (usize, usize, usize, usize);

/// 允许参与匹配的目录名：字母数字（含中文）、`_`、`-`、`.`，且不是隐藏目录。
/// 匹配结果会原样拼进 `cd <name>` 写回 shell：含空格、引号、`$`、`;`、`&` 等字符
/// 需要按 shell 分别转义，直接写回存在命令注入风险，索性一律跳过。
/// 隐藏目录（`.` 开头）跳过，与 shell 默认补全不主动列出隐藏项的行为一致。
fn safe_fuzzy_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// 子序列贪心匹配：从左到右依次落在 name 上，返回匹配位置；
/// 打分优先「首尾跨度小」（字符更集中），其次「连续段少」「起点靠前」「名字短」。
fn fuzzy_subseq(query: &[char], name: &[char], head_fixed: bool) -> Option<FuzzyScore> {
    if head_fixed && (name.is_empty() || name[0] != query[0]) {
        return None;
    }
    let mut positions = Vec::with_capacity(query.len());
    let mut ni = 0;
    for &qc in query {
        let mut found = None;
        while ni < name.len() {
            let i = ni;
            ni += 1;
            if name[i] == qc {
                found = Some(i);
                break;
            }
        }
        positions.push(found?);
    }
    let first = positions[0];
    let last = positions[positions.len() - 1];
    let span = last - first + 1;
    let mut segments = 1;
    for w in positions.windows(2) {
        if w[1] != w[0] + 1 {
            segments += 1;
        }
    }
    Some((span, segments, first, name.len()))
}

/// ble.sh 某一级规则下的打分；不匹配返回 None。
/// stage: 0=前缀、1=子串、2=首字符锚定子序列、3=纯子序列。
fn fuzzy_stage_score(query: &[char], name: &[char], stage: u8) -> Option<FuzzyScore> {
    if query.is_empty() || name.len() < query.len() {
        return None;
    }
    let len = name.len();
    match stage {
        0 if name.starts_with(query) => Some((len - query.len(), 0, 0, len)),
        1 => name
            .windows(query.len())
            .position(|w| w == query)
            .map(|start| (start, len - query.len(), 0, len)),
        2 => fuzzy_subseq(query, name, true),
        3 => fuzzy_subseq(query, name, false),
        _ => None,
    }
}

/// 从候选目录名里挑出唯一最佳匹配；无需改写（同名目录已存在 / 无匹配 / 并列）时返回 None。
/// 大小写不敏感，与 Windows 文件系统语义一致；返回的是原始名字，保留真实大小写。
pub fn pick_fuzzy_dir(query: &str, names: &[String]) -> Option<String> {
    let lowered_query = query.to_lowercase();
    let q: Vec<char> = lowered_query.chars().collect();
    if q.is_empty()
        || !q
            .iter()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return None;
    }
    // 同名子目录真实存在时 shell 自己就能进入，再改写会破坏用户明确的意图。
    // 这里按原样比较而非忽略大小写：远端 Linux 区分大小写，`cd action` 遇到 `Action`
    // 仍应能靠模糊匹配纠正大小写；Windows 上真有 `action` 时同样会被这条挡住。
    if names.iter().any(|n| n == query) {
        return None;
    }
    let candidates: Vec<(String, Vec<char>)> = names
        .iter()
        .filter(|n| safe_fuzzy_name(n))
        .map(|n| (n.clone(), n.to_lowercase().chars().collect()))
        .collect();

    for stage in 0..4u8 {
        let mut hits: Vec<(&str, FuzzyScore)> = Vec::new();
        for (original, lowered) in &candidates {
            if let Some(score) = fuzzy_stage_score(&q, lowered, stage) {
                hits.push((original.as_str(), score));
            }
        }
        if hits.is_empty() {
            continue;
        }
        hits.sort_by_key(|hit| hit.1);
        // 两个同等匹配的候选无法分辨用户意图时不猜，让原命令按 shell 语义执行
        if hits.len() > 1 && hits[0].1 == hits[1].1 {
            return None;
        }
        return Some(hits[0].0.to_string());
    }
    None
}

/// IPC：终端 Enter 提交 cd 命令时，前端把当前目录的子目录名交给本命令做 ble 风格匹配。
/// 纯字符串逻辑，不触碰文件系统，本地与 SSH 会话共用同一套规则。
#[tauri::command]
pub fn fuzzy_cd_pick(query: String, names: Vec<String>) -> Option<String> {
    pick_fuzzy_dir(&query, &names)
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
        fs::write(dir.join(".dotfile"), b"hidden").unwrap();

        let entries = list_dir(&dir).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"a.txt"));
        assert!(names.contains(&"sub"));
        assert!(!names.contains(&"."));
        assert_eq!(entries[0].name, "sub");
        // `.` 开头的条目标记为隐藏（Windows DOS 属性位无法在单测里可靠构造，只验证名字规则）
        let dot = entries.iter().find(|e| e.name == ".dotfile").unwrap();
        assert!(dot.hidden);
        let normal = entries.iter().find(|e| e.name == "a.txt").unwrap();
        assert!(!normal.hidden);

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

    #[test]
    fn fuzzy_cd_matches_substring_like_blesh_ambiguous() {
        let names = vec!["src".into(), "README.md".into(), "dev_action".into()];
        // `action` 是 dev_action 的子串（ble.sh 的 :m: 级）
        assert_eq!(
            pick_fuzzy_dir("action", &names).as_deref(),
            Some("dev_action")
        );
        // 大小写不敏感，但返回的名字保留真实大小写
        assert_eq!(
            pick_fuzzy_dir("ACTION", &names).as_deref(),
            Some("dev_action")
        );
        assert_eq!(pick_fuzzy_dir("zzz", &names), None);
    }

    #[test]
    fn fuzzy_cd_falls_back_to_subsequence_stages() {
        let names = vec!["dev_action".into(), "other".into()];
        assert_eq!(pick_fuzzy_dir("dev", &names).as_deref(), Some("dev_action")); // 前缀级
        assert_eq!(pick_fuzzy_dir("da", &names).as_deref(), Some("dev_action")); // 首字符锚定子序列
        assert_eq!(pick_fuzzy_dir("ea", &names).as_deref(), Some("dev_action"));
        // 纯子序列
    }

    #[test]
    fn fuzzy_cd_prefers_stricter_stage_and_earlier_position() {
        let names = vec!["dev_action".into(), "action_old".into(), "src".into()];
        // `act` 在 action_old 里是前缀，级别更严格，优先于 dev_action 里的子串
        assert_eq!(pick_fuzzy_dir("act", &names).as_deref(), Some("action_old"));
        let names = vec!["dev_action".into(), "ci_action".into()];
        // 同为子串级时取命中位置更靠前的
        assert_eq!(
            pick_fuzzy_dir("action", &names).as_deref(),
            Some("ci_action")
        );
    }

    #[test]
    fn fuzzy_cd_skips_exact_ties_and_unsafe_names() {
        // 同名目录真实存在：交给 shell 处理，不改写命令
        let names = vec!["action".into(), "dev_action".into()];
        assert_eq!(pick_fuzzy_dir("action", &names), None);
        // 两个同等匹配无法分辨意图：不猜
        let names = vec!["x_act".into(), "y_act".into()];
        assert_eq!(pick_fuzzy_dir("act", &names), None);
        // shell 元字符、隐藏目录、含路径分隔符的查询一律不参与匹配
        let names = vec![
            "dev_action;rm".into(),
            ".secret_action".into(),
            "ok_dir".into(),
        ];
        assert_eq!(pick_fuzzy_dir("action", &names), None);
        assert_eq!(pick_fuzzy_dir("", &names), None);
        assert_eq!(pick_fuzzy_dir("../etc", &names), None);
    }
}
