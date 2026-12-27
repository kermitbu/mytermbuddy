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

/// 纯函数：枚举目录条目（与 Tauri 解耦，便于单测）。
/// 供补全引擎（`completion::local`）复用同一套隐藏属性 / 排序口径。
pub(crate) fn list_dir(dir: &Path) -> Result<Vec<LocalEntry>, String> {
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

/// 列出本地目录条目。
///
/// # 参数
/// - `path`：目录绝对路径；空串按 `checked_path` 规则回落到当前用户目录。
///
/// # 返回
/// 目录直接子项，目录在前、同类按名称排序。
///
/// # 性能
/// 文件系统调用放进 `spawn_blocking`：文件穿梭的递归对比会对同一棵树连续调用
/// 上千次，同步 command 在主线程执行会持续占用主线程，表现为点「开始对比」后
/// 整个窗口无响应。改到阻塞线程池后主线程只负责派发 IPC。
#[tauri::command]
pub async fn local_list(path: String) -> Result<Vec<LocalEntry>, String> {
    tokio::task::spawn_blocking(move || {
        let dir = checked_path(&path)?;
        list_dir(&dir)
    })
    .await
    .map_err(|e| format!("列目录任务失败: {e}"))?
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

/// 删除本地路径的同步实现：`recursive` 决定目录是否连同内容一起删。
/// 用 symlink_metadata 判定类型：指向目录的软链只删链接本身，不会递归进入链接目标。
fn remove_path(p: &Path, recursive: bool) -> Result<(), String> {
    let meta = fs::symlink_metadata(p).map_err(|e| format!("读取文件信息失败: {e}"))?;
    if !meta.is_dir() {
        return fs::remove_file(p).map_err(|e| format!("删除文件失败: {e}"));
    }
    if recursive {
        fs::remove_dir_all(p).map_err(|e| format!("递归删除目录失败: {e}"))
    } else {
        fs::remove_dir(p).map_err(|e| format!("删除目录失败（目录需为空）: {e}"))
    }
}

/// 删除本地文件或目录。`recursive` 为 true 时目录连同内容一起删除（文件穿梭面板用）；
/// 为 false / 缺省时保持「目录需为空」语义（文件管理面板沿用原行为）。
/// 递归删除可能涉及大量文件，放阻塞线程池执行，避免卡住 async runtime。
#[tauri::command]
pub async fn local_remove(path: String, recursive: Option<bool>) -> Result<(), String> {
    let p = checked_path(&path)?;
    let recursive = recursive.unwrap_or(false);
    tokio::task::spawn_blocking(move || remove_path(&p, recursive))
        .await
        .map_err(|e| format!("删除任务异常终止: {e}"))?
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

/// 解析「用系统默认程序打开」的目标路径：支持 `~` / `~/...` 家目录前缀（终端链接识别只产出
/// 这两种形式），其余路径继续走 `checked_path` 护栏；展开后仍校验 NUL 与 `..` 组件。
/// 只在 local_open 使用，避免改变其它文件操作要求传入真实绝对路径的既有契约。
fn resolve_local_open_path(raw: &str) -> Result<PathBuf, String> {
    if raw.contains('\0') {
        return Err("路径含非法字符".into());
    }
    if raw == "~" || raw.starts_with("~/") {
        let rest = raw.strip_prefix('~').unwrap_or("");
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        // 剩余部分必须是 home 下的相对路径：拒绝 `~//...`、`~/C:/...` 等绝对/带根路径，
        // 否则 Path::join 会整体替换 home，借 `~` 前缀绕过家目录范围
        let rest_path = Path::new(rest);
        if rest_path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Err("路径不允许包含上级目录或根路径".into());
        }
        let joined = if rest.is_empty() {
            default_shell_cwd()
        } else {
            default_shell_cwd().join(rest_path)
        };
        return Ok(joined);
    }
    checked_path(raw)
}

/// 用系统默认程序打开本地文件 / 目录（文件管理右键「打开」入口；目录走资源管理器）。
/// 经 checked_path 护栏后仍要求路径真实存在，避免把不存在的路径抛给系统关联程序。
/// 复用 tauri-plugin-opener，无新依赖。
#[tauri::command]
pub fn local_open(path: String) -> Result<(), String> {
    let p = resolve_local_open_path(&path)?;
    if !p.exists() {
        return Err(format!("路径不存在: {}", p.display()));
    }
    tauri_plugin_opener::open_path(&p, None::<&str>).map_err(|e| format!("打开失败: {e}"))
}

// ===== cd 模糊跳转的目录名匹配 =====
//
// 匹配规则分四级逐级放宽：精确前缀 → 子串 → 首字符相同的子序列 → 任意子序列，
// 某一级有候选就不再放宽。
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

/// 指定匹配级别的打分；不匹配返回 None。
/// stage: 0=前缀、1=子串、2=首字符相同的子序列、3=任意子序列。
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

/// 单次最多返回的并列候选数：与前端候选浮层的 Alt+1..9 直选键位一致。
pub const FUZZY_CD_MAX_CANDIDATES: usize = 9;

/// 按四级规则给候选目录名排名，只返回「最高分并列组」：
/// - 唯一最佳 → 长度为 1，调用方可直接静默改写命令；
/// - 并列 → 返回全部并列项（按名字排序，最多 [`FUZZY_CD_MAX_CANDIDATES`] 条），交给用户选择；
/// - 无匹配 / 同名目录已存在 → 空，调用方按用户原命令执行。
///
/// 大小写不敏感，与 Windows 文件系统语义一致；返回的是原始名字，保留真实大小写。
fn rank_fuzzy_dirs(query: &str, names: &[String]) -> Vec<String> {
    let lowered_query = query.to_lowercase();
    let q: Vec<char> = lowered_query.chars().collect();
    if q.is_empty()
        || !q
            .iter()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Vec::new();
    }
    // 同名子目录真实存在时 shell 自己就能进入，再改写会破坏用户明确的意图。
    // 这里按原样比较而非忽略大小写：远端 Linux 区分大小写，`cd action` 遇到 `Action`
    // 仍应能靠模糊匹配纠正大小写；Windows 上真有 `action` 时同样会被这条挡住。
    if names.iter().any(|n| n == query) {
        return Vec::new();
    }
    let candidates: Vec<(&str, Vec<char>)> = names
        .iter()
        .filter(|n| safe_fuzzy_name(n))
        .map(|n| (n.as_str(), n.to_lowercase().chars().collect()))
        .collect();

    for stage in 0..4u8 {
        let mut hits: Vec<(&str, FuzzyScore)> = Vec::new();
        for (original, lowered) in &candidates {
            if let Some(score) = fuzzy_stage_score(&q, lowered, stage) {
                hits.push((*original, score));
            }
        }
        if hits.is_empty() {
            continue;
        }
        // sort_by_key 稳定：同分项保持目录列举顺序，take_while 才能安全地取到整组并列项
        hits.sort_by_key(|hit| hit.1);
        let best = hits[0].1;
        let mut top: Vec<&str> = hits
            .iter()
            .take_while(|hit| hit.1 == best)
            .map(|hit| hit.0)
            .collect();
        // 并列项按名字排序：同一目录内容每次列举顺序可能不同，固定顺序才能让
        // 「Alt+2 选第二条」在两次回车之间保持一致
        top.sort_unstable();
        top.truncate(FUZZY_CD_MAX_CANDIDATES);
        return top.into_iter().map(str::to_string).collect();
    }
    Vec::new()
}

/// 唯一最佳匹配：排名结果只有一条时返回它。
/// 前端已改为调用 `fuzzy_cd_candidates` 自行判断长度（需要区分「唯一」与「并列」两种语义），
/// 保留此函数只为让单测能直接断言四级匹配规则本身。
#[cfg(test)]
fn pick_fuzzy_dir(query: &str, names: &[String]) -> Option<String> {
    let hits = rank_fuzzy_dirs(query, names);
    if hits.len() == 1 {
        hits.into_iter().next()
    } else {
        None
    }
}

/// IPC：cd 模糊匹配的候选目录。
/// 返回唯一最佳（长度 1：前端静默改写）或并列最高分的全部候选（长度 ≥2：前端弹层让用户选），
/// 空数组表示无需改写 / 无匹配。与前端「按原文回车」的分支共用同一套四级规则，判定不会分叉。
/// 纯字符串逻辑，不触碰文件系统，本地与 SSH 会话共用。
#[tauri::command]
pub fn fuzzy_cd_candidates(query: String, names: Vec<String>) -> Vec<String> {
    rank_fuzzy_dirs(&query, &names)
}

// ===== cd 目录候选：按 shell 视角翻译路径并列举子目录 =====
//
// 终端里 `cd <路径>` 的实时候选来自「路径指向的目录的真实子目录名」。不同 shell 对路径
// 的写法不同，Rust 的 fs 只认本地路径，因此列举前先把 shell 视角的绝对路径翻译成本地路径。
// 翻译收敛在后端做纯函数：既方便单测，也避免前端再维护一份与路径改写逻辑不一致的规则。

/// Win32 盘符绝对路径识别（`C:` + 分隔符），用于判断路径是否已是本地形式、无需翻译。
fn drive_path(path: &str) -> Option<char> {
    let bytes = path.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
    {
        Some((bytes[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

/// 盘符 + MSYS/WSL 盘内尾段 → 本地路径字符串。尾段带前导 `/` 时不重复补分隔符。
fn drive_with_tail(drive: char, tail: &str) -> String {
    if tail.is_empty() {
        format!("{drive}:/")
    } else if tail.starts_with('/') {
        format!("{drive}:{tail}")
    } else {
        format!("{drive}:/{tail}")
    }
}

/// Git Bash 的 `/c/x`、`/cygdrive/c/x` → `(C, /x)`；非盘符路径返回 None。
/// 只认单字母盘符且其后必须是 `/` 或结尾，避免把 `/home` 误判成 `H:` 盘。
fn msys_drive_path(path: &str) -> Option<(char, &str)> {
    let normalized = path.strip_prefix("/cygdrive").unwrap_or(path);
    let rest = normalized.strip_prefix('/')?;
    let mut chars = rest.chars();
    let drive = chars.next()?;
    if !drive.is_ascii_alphabetic() {
        return None;
    }
    let tail = chars.as_str();
    if !tail.is_empty() && !tail.starts_with('/') {
        return None;
    }
    Some((drive.to_ascii_uppercase(), tail))
}

/// WSL 的 `/mnt/c/x` → `(C, /x)`；非挂载盘符路径返回 None。
fn wsl_mnt_path(path: &str) -> Option<(char, &str)> {
    let rest = path.strip_prefix("/mnt/")?;
    let mut chars = rest.chars();
    let drive = chars.next()?;
    if !drive.is_ascii_alphabetic() {
        return None;
    }
    let tail = chars.as_str();
    if !tail.is_empty() && !tail.starts_with('/') {
        return None;
    }
    Some((drive.to_ascii_uppercase(), tail))
}

/// Git for Windows / MSYS2 的 POSIX 根：`<root>/bin/bash.exe` → `<root>`；
/// MSYS2 的 `<root>/usr/bin/bash.exe` 再往上退一层。取不到返回 None（前端据此不提示）。
fn msys_root(bash: &Path) -> Option<&Path> {
    let bin = bash.parent()?;
    let upper = bin.parent()?;
    if upper
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("usr"))
    {
        upper.parent()
    } else {
        Some(upper)
    }
}

/// 把 shell 视角的绝对路径翻译成 Rust fs 可直接列举的本地路径。
///
/// # 参数
/// - `shell`：会话原始 shell 标识（`wsl-Ubuntu-22.04` / `gitbash` / `cmd` / `powershell` 等）。
/// - `path`：前端按当前目录解析出的绝对路径，统一 `/` 分隔。
///
/// # 返回
/// `Ok(本地路径)`；`Err` 表示无法可靠翻译（未装 Git、WSL 发行版名缺失等），前端应静默不提示。
///
/// # 边界
/// 只做路径写法翻译，不解析 `..`（前端已折叠）；本地路径护栏由调用方的 `checked_path` 负责。
pub(crate) fn cd_list_path(shell: &str, path: &str) -> Result<PathBuf, String> {
    let raw = path.trim();
    if raw.contains('\0') {
        return Err("cd 路径含非法字符".into());
    }
    // UNC 路径直通：前端可能已拼好 `\\wsl$\<发行版>\...`，后端不再二次补前缀。
    if raw.starts_with("\\\\") || raw.starts_with("//") {
        return Ok(PathBuf::from(raw.replace('/', "\\")));
    }
    // Win32 盘符路径已是本地形式（CMD/PowerShell 原生，或前端完成映射后的结果）。
    if drive_path(raw).is_some() {
        return Ok(PathBuf::from(raw));
    }

    let shell_trimmed = shell.trim();
    let lower = shell_trimmed.to_ascii_lowercase();
    if lower.starts_with("wsl") {
        // 发行版名取自原始标识（如 `wsl-Ubuntu-22.04`），小写化只用于分类，不能用于 UNC。
        let distro = if lower.starts_with("wsl-") {
            shell_trimmed[4..].trim()
        } else {
            ""
        };
        if distro.is_empty() {
            return Err("未识别 WSL 发行版".into());
        }
        // `cd ` 无参时给出发行版的 home 根（含各用户名），比 Windows 侧默认目录更贴近 WSL。
        if raw.is_empty() || raw == "~" {
            return Ok(PathBuf::from(format!(r"\\wsl$\{distro}\home")));
        }
        if let Some((drive, tail)) = wsl_mnt_path(raw) {
            return Ok(PathBuf::from(drive_with_tail(drive, tail)));
        }
        // WSL2 把 Linux 文件系统暴露成 `\\wsl$\<发行版>\...` UNC 入口；前端只传 Linux
        // 视角路径，这里补出发行版前缀。WSL1 无此入口，读取失败时前端静默无候选。
        let relative = raw.trim_start_matches('/').replace('/', "\\");
        return Ok(PathBuf::from(format!(r"\\wsl$\{distro}\{relative}")));
    }

    // Windows 上的 "bash" 通常指 Git Bash（会话标识也可能直接写 bash），需要做 MSYS 路径映射；
    // Linux / macOS 的 bash / zsh 是原生 shell，POSIX 路径可直接列举，不能走 Git Bash 分支
    // （否则会因找不到 git-bash.exe 而报错，前端表现为 cd 后没有目录补全）。
    if lower.contains("gitbash") || (cfg!(windows) && lower == "bash") {
        // Git Bash 的 home 通常就是 `%USERPROFILE%`，与默认 shell 起始目录一致。
        if raw.is_empty() || raw == "~" {
            return Ok(default_shell_cwd());
        }
        if let Some((drive, tail)) = msys_drive_path(raw) {
            return Ok(PathBuf::from(drive_with_tail(drive, tail)));
        }
        // `/home`、`/usr` 等 POSIX 根映射到 Git 安装根，与 shell 自身的 MSYS 挂载一致。
        // find_git_bash_path 内部有 OnceLock 缓存（含 None），冷路径之外零探测开销。
        let quoted =
            crate::session::local::find_git_bash_path().ok_or("未找到 Git Bash 安装路径")?;
        let bash = Path::new(quoted.trim_matches('"'));
        let root = msys_root(bash).ok_or("无法解析 Git 安装根")?;
        return Ok(root.join(raw.trim_start_matches('/')));
    }

    // 空路径与 CMD / PowerShell / 未知本地 shell：交给 checked_path 回退到默认目录并做护栏。
    Ok(PathBuf::from(raw))
}

/// IPC：列出 cd 参数所指目录下的子目录名（仅目录，按名称排序）。
///
/// # 参数
/// - `shell`：前端传会话原始 shell 标识，决定路径翻译规则。
/// - `path`：前端已解析出的目标目录绝对路径。
///
/// # 返回
/// 目录名数组；路径无法翻译、目录不存在或无权限时返回 Err，前端据此静默不提示。
/// 调用方（TerminalCanvas 的 cd 候选）按 80ms 防抖 + 5s 缓存调用，不进终端绘制热路径。
#[tauri::command]
pub fn cd_dir_names(shell: String, path: String) -> Result<Vec<String>, String> {
    let native = cd_list_path(&shell, &path)?;
    let checked = checked_path(&native.to_string_lossy())?;
    let entries = list_dir(&checked)?;
    Ok(entries
        .into_iter()
        .filter(|entry| entry.is_dir)
        .map(|entry| entry.name)
        .collect())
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
        let dir = std::env::temp_dir().join(format!("mytermbuddy-local-fs-{}", std::process::id()));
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
    fn local_remove_recursive_deletes_non_empty_directory() {
        let dir = std::env::temp_dir().join(format!("mytermbuddy-local-remove-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/sub")).unwrap();
        fs::write(dir.join("tree/a.txt"), b"a").unwrap();
        fs::write(dir.join("tree/sub/b.txt"), b"b").unwrap();
        let target = dir.join("tree").to_string_lossy().into_owned();

        // 非递归调用（文件管理面板路径）：非空目录删除失败，保持原语义
        assert!(remove_path(Path::new(&target), false).is_err());
        // 递归调用（文件穿梭面板）：整棵目录树被删除
        remove_path(Path::new(&target), true).unwrap();
        assert!(!dir.join("tree").exists());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn local_open_resolves_home_prefix_and_keeps_guard() {
        let home = default_shell_cwd();
        // `~` 与 `~/...` 展开到默认 shell 目录；空余部分保持家目录本身
        assert_eq!(resolve_local_open_path("~").unwrap(), home);
        assert_eq!(resolve_local_open_path("~/").unwrap(), home);
        assert_eq!(
            resolve_local_open_path("~/docs/readme.md").unwrap(),
            home.join("docs").join("readme.md")
        );
        // 展开后仍拒绝 `..`、NUL 与借 `~` 拼出的绝对路径，不能绕过路径护栏
        assert!(resolve_local_open_path("~/../secret").is_err());
        assert!(resolve_local_open_path("~/\0bad").is_err());
        assert!(resolve_local_open_path("~//secret").is_err());
        #[cfg(windows)]
        assert!(resolve_local_open_path("~/C:/Windows").is_err());
        assert_eq!(resolve_local_open_path("").unwrap(), home);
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
    fn fuzzy_cd_matches_substring_level() {
        let names = vec!["src".into(), "README.md".into(), "dev_action".into()];
        // `action` 是 dev_action 的子串（第二级：子串匹配）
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

    #[test]
    fn fuzzy_cd_candidates_separates_unique_and_tied() {
        let names = vec!["x_act".into(), "y_act".into(), "act_new".into()];
        // 前缀级比子串级严格：唯一最佳时只返回一条，前端静默改写
        assert_eq!(fuzzy_cd_candidates("act".into(), names).len(), 1);
        assert_eq!(
            fuzzy_cd_candidates("act".into(), vec!["x_act".into(), "y_act".into()]).as_slice(),
            ["x_act", "y_act"]
        );
        // 同名目录真实存在 / 不安全名字 / 无匹配：交给 shell 原命令
        assert!(fuzzy_cd_candidates("action".into(), vec!["action".into()]).is_empty());
        assert!(fuzzy_cd_candidates("action".into(), vec!["a;rm".into()]).is_empty());
        assert!(fuzzy_cd_candidates("zzz".into(), vec!["src".into()]).is_empty());
    }

    #[test]
    fn fuzzy_cd_candidates_caps_tied_group() {
        // 12 个同分候选：只取前 9 条，与候选浮层的 Alt+1..9 直选键位对齐
        let names: Vec<String> = (0..12).map(|i| format!("act_{i:02}")).collect();
        let hits = fuzzy_cd_candidates("act".into(), names);
        assert_eq!(hits.len(), FUZZY_CD_MAX_CANDIDATES);
        assert_eq!(hits.first().map(String::as_str), Some("act_00"));
        assert_eq!(hits.last().map(String::as_str), Some("act_08"));
    }

    #[test]
    fn cd_list_path_maps_git_bash_drives() {
        assert_eq!(
            cd_list_path("gitbash", "/c/Users/demo")
                .unwrap()
                .to_string_lossy(),
            "C:/Users/demo"
        );
        assert_eq!(
            cd_list_path("gitbash", "/d").unwrap().to_string_lossy(),
            "D:/"
        );
        assert_eq!(
            cd_list_path("gitbash", "/cygdrive/d/work")
                .unwrap()
                .to_string_lossy(),
            "D:/work"
        );
        // 只在盘符为正经单字母时才映射，`/home` 不应被误判成 H: 盘
        assert!(!msys_drive_path("/home/user").is_some_and(|(d, _)| d == 'H'));
    }

    #[cfg(not(windows))]
    #[test]
    fn cd_list_path_keeps_posix_paths_for_native_bash() {
        // Linux / macOS 原生 bash / zsh：按本地 POSIX 路径直接列举，不能当 Git Bash 翻译
        for shell in ["bash", "zsh", "sh"] {
            assert_eq!(cd_list_path(shell, "/tmp").unwrap(), PathBuf::from("/tmp"));
        }
    }

    #[test]
    fn cd_list_path_maps_wsl_mount_and_unc() {
        assert_eq!(
            cd_list_path("wsl-Ubuntu-22.04", "/mnt/c/Users")
                .unwrap()
                .to_string_lossy(),
            "C:/Users"
        );
        assert_eq!(
            cd_list_path("wsl-Ubuntu-22.04", "/home/demo")
                .unwrap()
                .to_string_lossy(),
            r"\\wsl$\Ubuntu-22.04\home\demo"
        );
        // 裸 `wsl` 标识没有发行版名，无法构造 UNC，返回 Err 让前端静默不提示
        assert!(cd_list_path("wsl", "/home").is_err());
    }

    #[test]
    fn cd_list_path_passes_through_local_paths_and_rejects_empty() {
        assert_eq!(
            cd_list_path("cmd", "C:/Users/demo")
                .unwrap()
                .to_string_lossy(),
            "C:/Users/demo"
        );
        assert_eq!(
            cd_list_path("powershell", r"D:\work")
                .unwrap()
                .to_string_lossy(),
            r"D:\work"
        );
        // 空路径由 checked_path 回退到默认 shell 起始目录，不报错
        assert!(cd_list_path("gitbash", "").is_ok());
        assert!(cd_list_path("gitbash", "bad\0path").is_err());
        // 前端已拼好的 UNC 路径直通，不再叠加发行版前缀
        assert_eq!(
            cd_list_path("wsl-Ubuntu", r"\\wsl$\Ubuntu\home")
                .unwrap()
                .to_string_lossy(),
            r"\\wsl$\Ubuntu\home"
        );
    }

    #[cfg(windows)]
    #[test]
    fn msys_root_detects_git_for_windows_and_msys2_layouts() {
        assert_eq!(
            msys_root(Path::new(r"C:\Git\bin\bash.exe")),
            Some(Path::new(r"C:\Git"))
        );
        assert_eq!(
            msys_root(Path::new(r"C:\msys64\usr\bin\bash.exe")),
            Some(Path::new(r"C:\msys64"))
        );
    }
}
