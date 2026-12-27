//! session::local —— 本地 PTY 会话：spawn shell + 读/写双 task 装配
//!
//! 每个会话恰好 2 个后台任务（CODING_STANDARD 9.6.5 任务数红线）：
//! - PTY read task（tokio spawn_blocking）：阻塞读 PTY 输出 → DropOldQueue（丢旧）
//! - Term task（tokio spawn）：持有 Term + writer，16ms tick 排空队列 →
//!   parser.advance 攒包 → grid 快照 → `session-output` event 推送；select 分支
//!   即时消费键盘输入（写 writer）与 resize 请求（term.resize）。
//!
//! 零 clone 约束：PTY 字节 Vec 全程 move 传递；快照字符串按 run 粒度分配。

use std::io::{Read, Write};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::sync::OnceLock;
#[cfg(windows)]
/// Windows：spawn console 进程时不创建可见控制台窗口（Tauri 本身是 GUI 应用）
const CREATE_NO_WINDOW: u32 = 0x08000000;

use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::Receiver;

use crate::channel::{DropOldQueue, CHANNEL_CAP};
use crate::session::{ScrollRequest, SessionRegistry};
use crate::terminal::TermState;

/// tick 间隔：终端输出批量攒包周期（16ms ≈ 一帧）
const FLUSH_INTERVAL_MS: u64 = 16;

/// PTY 输出队列容量（丢旧上限，来自 channel.rs 统一常量）
const PTY_QUEUE_CAP: usize = CHANNEL_CAP;

/// 本地 shell 种类（Windows 检测 powershell/cmd/gitbash/wsl；类 Unix 检测 bash/zsh/fish/sh）
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShellKind {
    Powershell,
    Pwsh,
    Cmd,
    GitBash,
    Wsl,
    /// 管理员 CMD：以 gsudo 提权运行（内嵌终端经 gsudo 桥接 UAC 后的提权 CMD 的 I/O）
    AdminCmd,
    /// 类 Unix 默认：走 $SHELL（或回退 /bin/bash）
    UnixShell,
}

impl ShellKind {
    /// 由 session id 后缀 / 显式字符串解析（"powershell"→Powershell 等）；未知 → None
    pub fn parse(s: &str) -> Option<ShellKind> {
        Some(match s {
            "powershell" => ShellKind::Powershell,
            "pwsh" => ShellKind::Pwsh,
            "cmd" => ShellKind::Cmd,
            "gitbash" => ShellKind::GitBash,
            "wsl" => ShellKind::Wsl,
            "admincmd" => ShellKind::AdminCmd,
            "unix" => ShellKind::UnixShell,
            _ => return None,
        })
    }

    /// 平台默认 shell：Windows → PowerShell，类 Unix → $SHELL
    pub fn default() -> ShellKind {
        if cfg!(windows) {
            ShellKind::Powershell
        } else {
            ShellKind::UnixShell
        }
    }

    /// 该 shell 会话**实际生效**的字节编码（供状态栏显示真实值，替代前端硬编码 UTF-8）。
    ///
    /// 中文 Windows 下 CMD 默认 OEM 代码页 CP936，输出中文为 GBK 字节，而
    /// `TermState::feed_bytes` 交给 vte 按 UTF-8 解析会乱码；故 CMD / 管理员 CMD
    /// 启动时执行 `chcp 65001` 把输出统一为 UTF-8。其余 shell（PowerShell 经 ConPTY、
    /// Git Bash / WSL / 类 Unix PTY）本来就输出 UTF-8。
    ///
    /// # 返回
    /// `(编码名, 代码页)`；非 Windows 控制台会话代码页记 0。
    pub fn encoding(self) -> (&'static str, u32) {
        match self {
            ShellKind::Cmd | ShellKind::AdminCmd => ("UTF-8", 65001),
            _ => ("UTF-8", 0),
        }
    }
}

/// 单个 shell 检测结果（Tauri event/command payload）
#[derive(serde::Serialize, Clone)]
pub struct LocalShell {
    pub id: String,
    pub name: String,
    pub available: bool,
    /// 解析出的可执行命令（gitbash 非固定位置 / wsl 发行版需要；其余为 None，启动命令由 `shell_command` 推导）
    pub exec_path: Option<String>,
}

/// 启动期快速检测：只做纯文件系统 stat，**不 spawn 任何进程**，可在 setup 主线程同步完成。
///
/// 旧实现里 Git Bash 走 `find_git_bash_path()`，最坏情况会同步 spawn `where.exe`、
/// `reg`（两次）、`powershell.exe Get-PSDrive` 并遍历所有盘符，冷启动 PowerShell 常达数百
/// 毫秒甚至秒级，且 setup 返回前窗口无法显示。现在快速版只查标准安装路径，命中时把绝对路径
/// 一并写入 exec_path；非标路径与 WSL 发行版由后台 `detect_local_shells_deep` 补齐并
/// 经 `session-list` 补推，首屏无需等待。
#[tauri::command]
pub fn detect_local_shells() -> Vec<LocalShell> {
    #[cfg(windows)]
    {
        // 只探测一次 Git Bash：available 判定与 exec_path 共用结果
        let git_bash = find_git_bash_path_fast();
        let candidates = [
            ("powershell", "PowerShell"),
            ("pwsh", "PowerShell 7"),
            ("cmd", "命令提示符 (CMD)"),
            ("gitbash", "Git Bash"),
        ];
        candidates
            .iter()
            .map(|(id, name)| {
                let (available, exec_path) = if *id == "gitbash" {
                    (
                        git_bash.is_some(),
                        git_bash.as_ref().map(|p| exec_path_for_command_line(p)),
                    )
                } else {
                    (shell_available(id), None)
                };
                LocalShell {
                    id: id.to_string(),
                    name: name.to_string(),
                    available,
                    exec_path,
                }
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        let candidates = [
            ("bash", "Bash"),
            ("zsh", "Zsh"),
            ("fish", "Fish"),
            ("sh", "Sh"),
        ];
        candidates
            .iter()
            .map(|(id, name)| LocalShell {
                id: id.to_string(),
                name: name.to_string(),
                available: shell_available(id),
                exec_path: None,
            })
            .collect()
    }
}

/// 旁路深度检测（在启动阶段后台线程执行，**不阻塞 UI**）。
///
/// - Git Bash：调用带缓存的 `find_git_bash_path()` 做全量探测（where/reg/盘符），补齐
///   非标安装的 exec_path；`SessionManager::seed_local_shells` 会覆盖已有条目的空 exec_path；
/// - WSL：存在 `wsl.exe` 时通过 `wsl -l -q` 枚举已安装发行版，每个发行版独立成行、
///   以发行版名展示（如 `Ubuntu` / `Debian`），不再笼统显示「WSL」；
///   Docker Desktop 的内部发行版（`docker-desktop` / `docker-desktop-data`）不作为可交互
///   shell 列出（见 `is_docker_internal_distro`）。
///
/// 返回条目 `available` 均为 true，由调用方（setup 后台线程）seed 进「本地环境」分组并推送 `session-list`。
#[tauri::command]
pub fn detect_local_shells_deep() -> Vec<LocalShell> {
    // Linux/macOS 无 WSL/Git Bash 深度探测分支：out 不会被修改
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut out: Vec<LocalShell> = Vec::new();
    // Git Bash：启动期快速 seed 只覆盖标准安装路径，这里补齐非标路径（结果进程内缓存）；
    // 提前存入可让 create_session 的 host_exec 直接命中，无需每次新建终端重新探测
    #[cfg(windows)]
    if let Some(p) = find_git_bash_path() {
        out.push(LocalShell {
            id: "gitbash".into(),
            name: "Git Bash".into(),
            available: true,
            exec_path: Some(exec_path_for_command_line(&p)),
        });
    }
    // WSL：存在 wsl.exe 才枚举发行版（每台机器可能装了多个，也可能一个都没装）
    #[cfg(windows)]
    if shell_available("wsl") {
        for distro in enumerate_wsl_distros() {
            out.push(LocalShell {
                id: format!("wsl-{}", distro),
                name: distro.clone(),
                available: true,
                exec_path: Some(format!("wsl.exe -d {}", distro)),
            });
        }
    }
    out
}

/// 启动期快速探测 Git Bash：只查标准安装路径（纯 stat，不 spawn 进程、不遍历盘符）。
///
/// setup 主线程同步调用它，必须瞬时返回；非标安装由后台 `detect_local_shells_deep`
/// 走全量探测补齐。命中时把绝对路径写进 seed 的 exec_path，新建终端无需再探测。
#[cfg(windows)]
fn find_git_bash_path_fast() -> Option<String> {
    for p in [
        r"C:\Program Files\Git\bin\bash.exe",
        r"C:\Program Files (x86)\Git\bin\bash.exe",
        r"C:\Git\bin\bash.exe",
        r"C:\tools\Git\bin\bash.exe",
        r"C:\ProgramData\Git\bin\bash.exe",
    ] {
        if path_exists(p) {
            return Some(p.to_string());
        }
    }
    None
}

/// 全量探测结果缓存：后台深度检测与 `shell_command` 都取该路径，进程内只探测一次，
/// 避免每次新建 Git Bash 终端都重复 spawn `where.exe` / `reg` 等外部进程。
#[cfg(windows)]
static GIT_BASH_PATH: OnceLock<Option<String>> = OnceLock::new();

/// 全量自动检测 Git Bash 可执行文件路径，返回首个命中的绝对路径。
///
/// 查找顺序见 `detect_git_bash_path_slow`；结果由 `OnceLock` 缓存（含 None，
/// 进程内安装 Git 后需重启才重新探测，属可接受的冷启动语义）。
/// 调用方：后台深度检测（补 exec_path）与启动命令解析（`shell_command` GitBash 分支）。
#[cfg(windows)]
pub(crate) fn find_git_bash_path() -> Option<String> {
    // 冷路径（新建终端时）clone 一次路径字符串，换取零重复进程探测
    GIT_BASH_PATH
        .get_or_init(detect_git_bash_path_slow)
        .as_ref()
        .cloned()
}

#[cfg(not(windows))]
pub(crate) fn find_git_bash_path() -> Option<String> {
    None
}

/// 查找优先级：1 标准安装路径 → 2 `where.exe git` 反推 → 3 注册表 InstallPath →
/// 4 `GIT_HOME` → 5 Scoop → 6 所有盘符。仅由 `find_git_bash_path` 经 OnceLock 调用一次。
#[cfg(windows)]
fn detect_git_bash_path_slow() -> Option<String> {
    // 1. 标准安装路径（与启动期快速探测共用，命中则完全无需 spawn）
    if let Some(p) = find_git_bash_path_fast() {
        return Some(p);
    }

    // 2. where.exe git → 反推 Git 根目录
    if let Some(root) = git_root_from_where_git() {
        let p = std::path::Path::new(&root).join("bin").join("bash.exe");
        if p.exists() {
            return Some(p.to_string_lossy().into_owned());
        }
    }

    // 3. 注册表 InstallPath
    for reg_path in [
        r"HKCU\SOFTWARE\GitForWindows",
        r"HKLM\SOFTWARE\GitForWindows",
    ] {
        if let Some(root) = query_reg_install_path(reg_path) {
            let p = std::path::Path::new(&root).join("bin").join("bash.exe");
            if p.exists() {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }

    // 4. GIT_HOME 环境变量
    if let Ok(home) = std::env::var("GIT_HOME") {
        let p = std::path::Path::new(&home).join("bin").join("bash.exe");
        if p.exists() {
            return Some(p.to_string_lossy().into_owned());
        }
    }

    // 5. Scoop
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = std::path::Path::new(&profile)
            .join("scoop")
            .join("apps")
            .join("git")
            .join("current")
            .join("bin")
            .join("bash.exe");
        if p.exists() {
            return Some(p.to_string_lossy().into_owned());
        }
    }

    // 6. 遍历所有驱动器根目录
    if let Ok(drives) = all_drive_roots() {
        for root in drives {
            for sub in [r"Git\bin\bash.exe", r"tools\Git\bin\bash.exe"] {
                let p = std::path::Path::new(&root).join(sub);
                if p.exists() {
                    return Some(p.to_string_lossy().into_owned());
                }
            }
        }
    }

    None
}

/// 通过 `where.exe git` 从 PATH 中定位 git.exe，推导出 Git 安装根目录。
///
/// `where.exe` 输出形如 `D:\Programs\Git\cmd\git.exe`；Git 的 `cmd\` 目录只含
/// 包装 shim（git.exe / bash.exe / ssh.exe 等），真正的 bash.exe 在相邻的 `bin\` 目录，
/// 故 Git 根目录 = `cmd\git.exe` 的父目录的父目录。
#[cfg(windows)]
fn git_root_from_where_git() -> Option<String> {
    let Ok(out) = std::process::Command::new("where.exe")
        .arg("git")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return None;
    };
    if !out.status.success() {
        return None;
    }
    // where.exe 可能输出多个路径（PATH 中有多个 git），取第一个
    let first_line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(|l| l.trim().to_string())?;
    let git_path = std::path::Path::new(&first_line);
    // git.exe 通常在 <root>\cmd\ 或 <root>\bin\，取其父目录的父目录即根
    let parent = git_path.parent()?;
    parent.parent().map(|p| p.to_string_lossy().into_owned())
}

/// 查询 Windows 注册表中 GitForWindows 的 InstallPath 值。
///
/// 使用 `reg query` 命令而非 winreg crate，避免新增依赖；spawn 一次进程开销可忽略
/// （仅在启动期检测 Git Bash 时调用）。
#[cfg(windows)]
fn query_reg_install_path(reg_key: &str) -> Option<String> {
    let Ok(out) = std::process::Command::new("reg")
        .args(["query", reg_key, "/v", "InstallPath"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return None;
    };
    if !out.status.success() {
        return None;
    }
    // reg query 输出的 InstallPath 行形如：
    // "    InstallPath    REG_SZ    D:\Programs\Git\"
    // 按空白分割后取最后一个 token（值），去掉末尾反斜杠
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.contains("InstallPath") {
            let val = line.split_whitespace().last()?;
            let trimmed = val.trim_end_matches('\\').trim_end_matches('/');
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// 枚举系统所有驱动器根目录（如 `C:\`、`D:\`）。
///
/// 早期用 `powershell.exe Get-PSDrive` 列出盘符，但 PowerShell 冷启动常达数百毫秒，
/// 且在后台深度检测里与窗口首帧抢 CPU/磁盘。改为直接对 A-Z 盘符做 `Path::exists()`：
/// 纯文件系统调用、零进程创建，网络映射盘与本地盘同样以盘符形式出现在结果里。
#[cfg(windows)]
fn all_drive_roots() -> Result<Vec<String>, String> {
    let mut roots = Vec::new();
    for letter in b'A'..=b'Z' {
        let root = format!("{}:\\", letter as char);
        if std::path::Path::new(&root).exists() {
            roots.push(root);
        }
    }
    Ok(roots)
}

/// Docker Desktop 的 WSL2 后端内部发行版名（大小写不敏感）。
///
/// 这两个发行版由 Docker Desktop 自行管理：没有可交互的登录 shell、不提供用户环境，
/// 且依赖 `ext4.vhdx` 数据盘；数据盘缺失/移动时 `wsl -d` 直接报
/// `MountVhd/HCS/ERROR_PATH_NOT_FOUND`，在终端里表现为一条点开就失败的死条目。
/// 故枚举 WSL 发行版时跳过，不生成「本地环境」主机。
#[cfg(any(windows, test))]
const DOCKER_INTERNAL_DISTROS: [&str; 2] = ["docker-desktop", "docker-desktop-data"];

/// 是否为 Docker Desktop 内部发行版（应从可交互 shell 列表中排除）。
#[cfg(any(windows, test))]
fn is_docker_internal_distro(name: &str) -> bool {
    DOCKER_INTERNAL_DISTROS
        .iter()
        .any(|d| name.eq_ignore_ascii_case(d))
}

/// 从 `wsl -l -q` 的解码文本提取可交互发行版名（纯函数，便于单测）。
///
/// 逐行去掉 BOM、默认发行版 `*` 标记与首尾空白，丢弃空行与 Docker Desktop 内部发行版。
#[cfg(any(windows, test))]
fn parse_wsl_distro_list(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| {
            l.trim()
                .trim_start_matches('\u{feff}')
                .trim_end_matches('*')
                .trim()
                .to_string()
        })
        .filter(|l| !l.is_empty())
        .filter(|l| !is_docker_internal_distro(l))
        .collect()
}

/// 通过 `wsl.exe -l -q` 枚举**可交互**的已安装发行版名。
///
/// 编码注意：`wsl.exe` 仅在设置了 `WSL_UTF8` 时以 UTF-8 输出，否则在 Windows 管道下输出
/// **UTF-16LE**——直接按 UTF-8 解码会得到 NUL 交错的字符串（渲染为「字与字之间多出空格」）
/// 并残留只剩 NUL 的空白行（列表里表现为一个无名条目，其 `wsl -d <乱码>` 无法启动会话）。
/// 因此这里**显式注入 `WSL_UTF8=1`** 强制 UTF-8；对不支持该变量的旧版 wsl 仍可能输出
/// UTF-16LE，交由 `decode_wsl_output` 兜底解码。最后逐行去掉默认发行版 `*` 标记、BOM 与空行，
/// 并过滤 Docker Desktop 内部发行版（见 `is_docker_internal_distro`）。
#[cfg(windows)]
fn enumerate_wsl_distros() -> Vec<String> {
    let Ok(out) = std::process::Command::new("wsl.exe")
        .env("WSL_UTF8", "1")
        .args(["-l", "-q"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_wsl_distro_list(&decode_wsl_output(&out.stdout))
}

/// 解码 `wsl.exe` 的输出：含 NUL 字节（UTF-16LE 特征，ASCII 文本每两个字节夹一个 0x00）时按
/// UTF-16LE 解码，否则按 UTF-8 处理。合法 UTF-8 文本不会出现 NUL 字节，故该启发式不会误判。
#[cfg(windows)]
fn decode_wsl_output(raw: &[u8]) -> String {
    let looks_utf16 = raw.len().is_multiple_of(2) && raw.iter().skip(1).step_by(2).any(|&b| b == 0);
    if looks_utf16 {
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    }
}

/// 环境中是否存在某 shell（按 id 探测可执行文件 / 已知安装路径）
fn shell_available(id: &str) -> bool {
    #[cfg(windows)]
    {
        match id {
            "powershell" => {
                exe_in_path("powershell.exe")
                    || path_exists("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe")
            }
            "pwsh" => {
                exe_in_path("pwsh.exe") || path_exists("C:\\Program Files\\PowerShell\\7\\pwsh.exe")
            }
            "cmd" => path_exists("C:\\Windows\\System32\\cmd.exe"),
            // 管理员 CMD 与 cmd 同源：可启动性跟随 cmd.exe；实际以 gsudo 提权，gsudo 是否存在运行时再校验
            "admincmd" => path_exists("C:\\Windows\\System32\\cmd.exe"),
            // 启动期只走快速版（零 spawn）；全量探测由后台深度检测完成
            "gitbash" => find_git_bash_path_fast().is_some(),
            "wsl" => exe_in_path("wsl.exe") || path_exists("C:\\Windows\\System32\\wsl.exe"),
            _ => false,
        }
    }
    #[cfg(not(windows))]
    {
        exe_in_path(id)
    }
}

/// PATH 中是否存在可执行（纯文件系统扫描，**不 spawn 进程**）。
///
/// 早期实现用 `cmd /c where`（类 Unix 用 `sh -c command -v`）探测，每次检测都会真的弹出一个
/// 可见 `cmd` 控制台窗口（一闪而逝），且进程启动 + 慢 PATH 扫描累积出 2~3 秒延迟。
/// 改为直接遍历 PATH 目录判定文件存在，杜绝闪窗并让检测瞬时完成。
fn exe_in_path(name: &str) -> bool {
    let path_env = std::env::var("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_env) {
        if dir.join(name).is_file() {
            return true;
        }
        // Windows 下 name 可能未带扩展名，补常见可执行扩展名兜底（调用方多已带 .exe，命中上面分支）
        #[cfg(windows)]
        if std::path::Path::new(name).extension().is_none() {
            for ext in ["exe", "cmd", "bat", "com"] {
                if dir.join(format!("{name}.{ext}")).is_file() {
                    return true;
                }
            }
        }
    }
    false
}

/// 文件/目录是否存在（探测已知安装路径，避免依赖 PATH）
#[cfg(windows)]
fn path_exists(p: &str) -> bool {
    std::path::Path::new(p).exists()
}

/// 定位 gsudo 可执行文件：优先应用内置资源目录（开发态为项目根、打包后为 resources 目录），
/// 回退到系统 PATH 中的 `gsudo`。找不到返回 None（调用方据此提示用户安装 / 以管理员运行）。
pub fn find_gsudo(app: &AppHandle) -> Option<String> {
    if let Ok(rd) = app.path().resource_dir() {
        let p = rd.join("gsudo.exe");
        if p.is_file() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    if exe_in_path("gsudo.exe") || exe_in_path("gsudo") {
        return Some("gsudo".to_string());
    }
    None
}

/// 解析最终启动命令：给定 `exec_override`（如 `wsl.exe -d Ubuntu` / 非标 gitbash 路径 /
/// 含空格的 gsudo 绝对路径）时拆分使用；否则按 ShellKind 推导默认命令。
fn resolve_command(shell: ShellKind, exec_override: &Option<String>) -> CommandBuilder {
    match exec_override {
        Some(exec) => {
            let mut it = split_cmd(exec).into_iter();
            let mut cmd = CommandBuilder::new(it.next().unwrap_or_else(|| "wsl.exe".to_string()));
            for a in it {
                cmd.arg(a);
            }
            cmd
        }
        None => shell_command(shell),
    }
}

/// 按空白切分命令行，但双引号内的空白保留（允许可执行路径含空格，如
/// `"C:\Program Files\MyTermBuddy\resources\gsudo.exe" cmd.exe`）。
fn split_cmd(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for c in s.chars() {
        if c == '"' {
            in_q = !in_q;
        } else if c.is_whitespace() && !in_q {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 把检测到的可执行文件路径转成可安全拆分的命令行片段。
///
/// Git 可能装在 `C:\Program Files\Git`（路径含空格），而检测函数返回的是原始绝对路径；
/// `split_cmd` 只认双引号，未加引号的路径会被拆成两个参数，导致 `spawn_command` 失败。
/// 因此凡是写入 exec_path 的 Git Bash 路径统一加引号；`find_git_bash_path()` 返回的
/// 原始路径仍供 `CommandBuilder::new` 直接使用，默认启动命令语义不变。
#[cfg(any(windows, test))]
fn exec_path_for_command_line(path: &str) -> String {
    if path.contains('"') || !path.chars().any(char::is_whitespace) {
        path.to_string()
    } else {
        format!("\"{path}\"")
    }
}

/// 构造 shell 启动命令（按种类选择可执行与启动参数）
fn shell_command(shell: ShellKind) -> CommandBuilder {
    match shell {
        ShellKind::Powershell => {
            let mut cmd = CommandBuilder::new("powershell.exe");
            cmd.arg("-NoLogo");
            cmd
        }
        ShellKind::Pwsh => {
            let mut cmd = CommandBuilder::new("pwsh.exe");
            cmd.arg("-NoLogo");
            cmd
        }
        ShellKind::Cmd => {
            // 中文 Windows 的 cmd.exe 默认 OEM 代码页 CP936：中文输出为 GBK 字节，
            // 而 TermState::feed_bytes 交给 vte 按 UTF-8 解析 → 中文乱码。
            // 启动即切到 CP65001（UTF-8），令输出与输入字节统一为 UTF-8，vte 零改动即正常。
            // /D 跳过 AutoRun 注册表脚本（避免额外输出/干扰）；/K 执行后保持交互会话；
            // >nul 抑制 "Active code page: 65001." 提示行，不污染首屏。
            //
            // `prompt $P$G$S` 给提示符补一个尾随空格（$S）：cmd 原生 PROMPT 是 $P$G，
            // 提示符与输入紧贴；Git Bash 的 `$ ` / PowerShell 的 `> ` 都带这一格。
            // 真实 ConPTY 探针实测：设 $S 后光标定位由 `\e[2;17H` 变为 `\e[2;18H`，
            // 输入回显仍是纯字符、由 ConPTY 自行算列号，故退格/Tab 补全不受影响，
            // 且 `\e[3J` + 逐行刷屏的 cls 重绘特征不变（上一轮清屏修复仍生效）。
            // 用 /K 命令串而非环境变量：gsudo 提权时环境变量未必透传给子 cmd.exe。
            let mut cmd = CommandBuilder::new("cmd.exe");
            cmd.args(["/D", "/K", "chcp 65001 >nul & prompt $P$G$S"]);
            cmd
        }
        ShellKind::GitBash => {
            // 优先用统一检测定位的绝对路径，回退 PATH 中的 bash.exe
            let git = find_git_bash_path().unwrap_or_else(|| "bash.exe".to_string());
            let mut cmd = CommandBuilder::new(&git);
            // 注意：bash 要求长选项排在短选项之前，否则报 "--: invalid option"
            cmd.args(["--login", "-i"]);
            cmd
        }
        ShellKind::Wsl => CommandBuilder::new("wsl.exe"),
        ShellKind::AdminCmd => {
            // gsudo 实际路径由 create_session 解析后以 exec_override 注入（绝对路径或 PATH），
            // 此处仅占位；正常情况下不会走到（exec_override 优先），作为兜底用 PATH 中的 gsudo。
            let mut cmd = CommandBuilder::new("gsudo");
            cmd.arg("cmd.exe");
            cmd
        }
        ShellKind::UnixShell => {
            let sh = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
            let mut cmd = CommandBuilder::new(sh);
            cmd.env("TERM", "xterm-256color");
            cmd
        }
    }
}

/// 解析 ble.sh 入口脚本路径：优先内置资源，回退到常见用户路径。
///
/// Tauri 打包后 `bundle.resources = ["resources/blesh"]` 可能落在
/// `<resource_dir>/blesh/` 或 `<resource_dir>/resources/blesh/`，两种都探测；
/// 开发态（`tauri dev` 不复制资源）直接用编译期工程目录兜底。
fn resolve_blesh_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(dir) = app.path().resource_dir() {
        candidates.push(dir.join("resources/blesh/ble.sh"));
        candidates.push(dir.join("blesh/ble.sh"));
    }
    if let Ok(home) = app.path().home_dir() {
        candidates.push(home.join(".local/share/blesh/ble.sh"));
        candidates.push(home.join("blesh/ble.sh"));
    }
    // 开发态兜底：源码工程内的 resources/blesh（打包后此路径不存在，会自动跳过）
    candidates
        .push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/blesh/ble.sh"));
    candidates.push(std::path::PathBuf::from("/usr/local/share/blesh/ble.sh"));
    candidates.into_iter().find(|p| p.is_file())
}

/// 生成 `source <ble.sh>` 的 PTY 输入字节（gitbash 走 POSIX 路径：反斜杠换成斜杠）。
/// ble.sh 官方支持在运行中的交互 shell 里 source 后 attach，因此无需改启动参数或污染 ~/.bashrc。
fn ble_source_command(ble: &std::path::Path) -> Vec<u8> {
    let ble_posix = ble.display().to_string().replace('\\', "/");
    format!("source \"{}\"\n", ble_posix).into_bytes()
}

/// Shell 增强（ble.sh）是否适用于该会话：ble.sh 只支持 bash。
///
/// - Windows：Git Bash；
/// - Linux/macOS：最终启动的 shell 必须是 bash（zsh / fish / sh 等不支持），
///   判定优先级与 `resolve_command` 一致（exec 覆盖 > `$SHELL` > `/bin/bash`）。
fn enhancement_applicable(shell: ShellKind, exec_override: Option<&str>) -> bool {
    match shell {
        ShellKind::GitBash => true,
        ShellKind::UnixShell => is_bash_program(&unix_shell_program(exec_override)),
        _ => false,
    }
}

/// UnixShell 实际启动的 shell 程序（与 `shell_command` 的 UnixShell 分支同一优先级）
fn unix_shell_program(exec_override: Option<&str>) -> String {
    exec_override
        .map(str::to_string)
        .or_else(|| std::env::var("SHELL").ok())
        .unwrap_or_else(|| "/bin/bash".to_string())
}

/// 命令行首段的程序名是否为 bash（兼容 `/bin/bash`、`bash.exe`、带引号路径）
fn is_bash_program(cmd: &str) -> bool {
    let prog = split_cmd(cmd).into_iter().next().unwrap_or_default();
    let name = prog.rsplit(['/', '\\']).next().unwrap_or("");
    name.eq_ignore_ascii_case("bash") || name.eq_ignore_ascii_case("bash.exe")
}

/// 已开启的 Shell 增强会话即时启用：向后端输入通道发送 `source ble.sh`，
/// 让正在运行的 shell 立即挂载 ble.sh（无需重开终端）。前端仅在当前会话为
/// Git Bash（Windows）或 bash（Linux/macOS）时调用；非 bash 的默认 shell 在此拒绝，
/// 避免把 ble.sh 灌进 zsh / fish 造成报错。
#[tauri::command]
pub fn enable_shell_enhancement(
    registry: State<'_, SessionRegistry>,
    app: AppHandle,
    session_id: String,
) -> Result<(), String> {
    #[cfg(not(windows))]
    if !is_bash_program(&unix_shell_program(None)) {
        return Err("当前 shell 不是 bash，ble.sh 仅支持 bash".to_string());
    }
    let ble = resolve_blesh_path(&app).ok_or_else(|| {
        "未找到 ble.sh：请将其放到 resources/blesh 或 ~/.local/share/blesh".to_string()
    })?;
    registry
        .send_input(&session_id, ble_source_command(&ble))
        .then_some(())
        .ok_or_else(|| format!("会话不存在或输入队列已满: {session_id}"))
}

/// 本地会话启动参数（参数对象，避免 spawn 函数参数列表过长）
pub struct LocalSessionSpec {
    pub session_id: String,
    pub shell: ShellKind,
    pub exec_override: Option<String>,
    pub cols: u16,
    pub rows: u16,
    /// shell 起始工作目录（资源管理器右键「用 MyTermBuddy 打开」传入）；
    /// 仅当路径确实存在且为目录时生效，无效路径回退 shell 默认目录，避免启动失败
    pub cwd: Option<String>,
    /// 回滚历史行数上限（来自 config.scrollbackLines）
    pub scrollback: usize,
    /// Shell 增强（ble.sh）：新建 bash 会话（Windows 的 Git Bash / Linux-macOS 的 bash）时自动 source ble.sh
    pub shell_enhancement: bool,
}

/// 创建本地 PTY 会话：spawn shell + 启动读/Term 双任务，返回 command 侧句柄
pub fn spawn_local_session(
    runtime: &Runtime,
    app: AppHandle,
    spec: LocalSessionSpec,
) -> Result<super::SessionHandle, String> {
    let LocalSessionSpec {
        session_id,
        shell,
        exec_override,
        cols,
        rows,
        cwd,
        scrollback,
        shell_enhancement,
    } = spec;
    let pty_system = NativePtySystem::default();
    let pair = pty_system
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("openpty failed: {e}"))?;

    // 启动命令：shell 种类 / exec 覆盖 + 起始目录。
    // 与文件管理面板共用 local_fs::default_shell_cwd()：显式传入且有效时用它，
    // 否则用统一默认目录（用户目录），避免便携模式下「终端在 user 目录、面板却在 exe 目录」。
    // Shell 增强（ble.sh）：bash 会话按配置开关自动 source ble.sh（语法高亮 / 补全增强）；
    // bash 判定见 enhancement_applicable（Windows 为 Git Bash，Linux/macOS 为 bash 本身）。
    // 保持 Git Bash 原有 `--login -i` 启动参数不变
    // （实测 `--login --rcfile` 下登录 shell 只读 profile、会忽略 rcfile），
    // 改为在 PTY 首帧输出后由 term_task 写入一次 `source ble.sh`（官方支持的运行中 attach），
    // 既不改启动语义、也不污染用户 ~/.bashrc。zsh / fish 等非 bash shell 完全不受影响。
    let mut command = resolve_command(shell, &exec_override);
    let startup_inject: Option<Vec<u8>> = if shell_enhancement
        && enhancement_applicable(shell, exec_override.as_deref())
    {
        match resolve_blesh_path(&app) {
            Some(ble) => {
                // ble.sh 需要 256 色以上终端能力声明
                command.env("TERM", "xterm-256color");
                Some(ble_source_command(&ble))
            }
            None => {
                log::warn!(
                        "Shell 增强已开启但未找到 ble.sh：请将其放到 resources/blesh 或 ~/.local/share/blesh"
                    );
                None
            }
        }
    } else {
        if shell_enhancement {
            // ble.sh 只支持 bash：zsh / fish / cmd / powershell 等保持原生行为，不注入
            log::debug!("Shell 增强仅支持 bash，当前 shell={shell:?} 跳过注入");
        }
        None
    };
    // 中文 Windows（尤其 Win10 1809）的 Git Bash/MSYS2 若落在 C/GBK locale，bash readline
    // 会按字节处理 UTF-8 中文：退格一次只删 1/3 字节并只回退 1 列（中文宽 2 列），
    // 表现为「删掉半个字、后续整体错乱」——而输入本身经 write_session 写完整 UTF-8 字节、
    // 终端按 UTF-8 解码，所以显示正常，问题只在 readline 的删除/回退列数。
    // 显式注入 UTF-8 locale，让 readline 按完整字符删除并按宽字符回退列数。
    // 放在 spawn 处（而非 shell_command）：自定义 exec_path（非标 Git Bash 路径）走
    // resolve_command 的 override 分支不经过 shell_command，这里按 shell 种类判断可一并覆盖。
    if shell == ShellKind::GitBash {
        command.env("LANG", "C.UTF-8");
        command.env("LC_ALL", "C.UTF-8");
    }
    let start_dir = cwd
        .as_deref()
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(crate::local_fs::default_shell_cwd);
    command.cwd(start_dir.as_os_str());
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(|e| format!("spawn shell failed: {e}"))?;
    // 父进程侧不再需要 slave（shell 已持有），立即释放句柄
    drop(pair.slave);

    // NOTE: 暂停 resize 抖动调试 Git Bash 光标下一行问题
    // resize 抖动会向 shell 发送两次 SIGWINCH，可能导致 bash 在初始化期间
    // 重新排版并产生一个额外换行/光标偏移。
    // let shrink = PtySize {
    //     rows: rows.saturating_sub(1).max(2),
    //     cols,
    //     pixel_width: 0,
    //     pixel_height: 0,
    // };
    // let _ = pair.master.resize(shrink);
    // let _ = pair.master.resize(PtySize {
    //     rows,
    //     cols,
    //     pixel_width: 0,
    //     pixel_height: 0,
    // });

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("clone reader failed: {e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("take writer failed: {e}"))?;

    // channel 对：输出（丢旧队列）+ 输入（tokio mpsc，丢新）+ 中断优先通道 + resize 控制通道
    let (input_tx, input_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(PTY_QUEUE_CAP);
    let (interrupt_tx, interrupt_rx) = tokio::sync::mpsc::channel::<()>(1);
    let (resize_tx, resize_rx) = tokio::sync::mpsc::channel::<(u16, u16)>(16);
    // 滚动请求有序通道：滚轮 / 滚动条 / 打字回底按提交序执行（DEF-05）
    let (scroll_tx, scroll_rx) = tokio::sync::mpsc::channel::<ScrollRequest>(64);
    let pty_out = std::sync::Arc::new(DropOldQueue::new(PTY_QUEUE_CAP));

    // Term 状态共享句柄：term_task 独占锁做攒包/快照；滚动 command 短锁改 display_offset。
    let mut term_state_inner = TermState::new_with_history(cols, rows, scrollback);
    // Windows 本机会话经 ConPTY 转发：ConPTY 会自行折行并输出显式 CRLF，alacritty
    // grid 行末没有 WRAPLINE；开启满行推断，让内容配色把续行拼回同一逻辑行。
    if cfg!(windows) {
        term_state_inner.set_conpty_wrap_inference(true);
    }
    term_state_inner.set_trace_id(&session_id);
    // 群发专属会话（bc_ 前缀）关闭 resize 残影自愈：其输出是一次性命令结果（ls 等），
    // 无 readline 重画残影；宽泛前缀匹配会误删相似的正常输出行、留下随机空行。
    if session_id.starts_with("bc_") {
        term_state_inner.disable_resize_heal();
    }
    let term_state = std::sync::Arc::new(std::sync::Mutex::new(term_state_inner));

    // PTY 死亡通知（read task → term task，容量 1 一次性信号）：shell 退出/读错误时
    // term_task 立即收尾，避免 16ms tick 空转 + 注册表残留僵尸会话
    // （僵尸会话表现为：输入写入即失败、滚动置脏但无快照重推、面板仍显示已连接）
    let (dead_tx, dead_rx) = tokio::sync::mpsc::channel::<()>(1);

    // PTY read task：阻塞读放 spawn_blocking，不占 async worker 线程
    let out_for_reader = std::sync::Arc::clone(&pty_out);
    runtime.spawn_blocking(move || pty_read_loop(reader, &out_for_reader, dead_tx));

    // Term task：Term + writer + PTY master 独占，tick 攒包推送。
    // master 交给 term_task 而不是留在 SessionHandle：resize 必须在「解析字节」的同一线程、
    // 同一 tick 内完成，才能保证 ConPTY 为新尺寸生成的重绘帧一定按新尺寸解析
    // （见 term_task 内 resize 顺序说明）。
    runtime.spawn(term_task(
        session_id.clone(),
        app,
        std::sync::Arc::clone(&term_state),
        writer,
        pair.master,
        pty_out,
        input_rx,
        interrupt_rx,
        resize_rx,
        scroll_rx,
        dead_rx,
        startup_inject,
    ));

    Ok(super::SessionHandle {
        input_tx,
        interrupt_tx,
        resize_tx,
        scroll_tx,
        term: term_state,
        child: Some(std::sync::Mutex::new(child)),
        ssh_close_tx: None,
    })
}

/// PTY 读循环：read → move 进丢旧队列；读到 EOF/错误即结束并通知 term task（PTY 已断）
fn pty_read_loop(
    mut reader: Box<dyn Read + Send>,
    out: &DropOldQueue,
    dead_tx: tokio::sync::mpsc::Sender<()>,
) {
    // 栈上固定缓冲（9.6.2/9.6.4：热路径禁 Box、缓冲预分配）
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                log::info!("pty_read_loop: EOF");
                break;
            }
            Ok(n) => {
                out.push(Vec::from(&buf[..n]));
            }
            Err(e) => {
                log::warn!("pty_read_loop: read error: {e}");
                break;
            }
        }
    }
    // PTY 已断（shell 退出或读错误）：通知 term task 收尾（容量 1，满则丢弃无妨）
    let _ = dead_tx.try_send(());
}

/// Term 主循环：16ms tick 攒包推快照 + select 即时处理输入/PTY 死亡。
/// state 由滚动 command 共享（Arc<Mutex>）：锁段内纯同步操作，不跨 await。
/// resize 请求只在 tick 内应用（合并为最终尺寸），与字节解析同序，见 tick 内注释。
// 参数较多但拆 builder 反而更糟（CODING_STANDARD §17 明确允许 too_many_arguments）
#[allow(clippy::too_many_arguments)]
async fn term_task(
    session_id: String,
    app: AppHandle,
    state: std::sync::Arc<std::sync::Mutex<TermState>>,
    mut writer: Box<dyn Write + Send>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    pty_out: std::sync::Arc<DropOldQueue>,
    mut input_rx: Receiver<Vec<u8>>,
    mut interrupt_rx: Receiver<()>,
    mut resize_rx: Receiver<(u16, u16)>,
    mut scroll_rx: Receiver<ScrollRequest>,
    mut dead_rx: Receiver<()>,
    mut startup_inject: Option<Vec<u8>>,
) {
    let mut ticker = tokio::time::interval(Duration::from_millis(FLUSH_INTERVAL_MS));
    // 密码提示识别：规则只在会话启动时读一次（设置页修改后对新开终端生效）；
    // 群发专用会话（bc_ 前缀）是分块执行容器，不参与密码提示交互。
    let prompt_matcher = crate::password_prompt::PromptMatcher::new(
        &app.state::<crate::config::ConfigState>()
            .password_prompt_rules(),
    );
    let detect_prompt = !session_id.starts_with("bc_");
    // 跨 tick 复用的光标行缓冲与「上次命中的提示」，仅状态翻转时推 IPC
    let mut prompt_line = String::new();
    let mut last_prompt: Option<String> = None;
    // 临时诊断：resize 后的屏幕内容是否在 ConPTY 重绘后仍残留脏字符
    let mut digest_pending = false;
    loop {
        tokio::select! {
            biased;
            // 中断信号优先于普通输入与 tick（DEF-63）：即便 input_rx 塞满，Ctrl+C 也能立刻写出
            Some(()) = interrupt_rx.recv() => {
                if writer.write_all(&[0x03]).and_then(|_| writer.flush()).is_err() {
                    break;
                }
            }
            _ = ticker.tick() => {
                // 锁段：排空 PTY 字节 + resize + 快照生成（dirty 由 TermState 内部标记）
                let (snapshot, had_output, replies, scan_prompt) = {
                    let mut st = state.lock().expect("term state poisoned");
                    // 顺序铁律：先解析【已缓冲】字节，再应用 resize。
                    // ConPTY 的重绘帧只由我们调 master.resize 触发，因此此刻队列里的字节
                    // 一定是在旧尺寸下产生的，必须按旧尺寸解析；应用新尺寸后再到达的字节
                    // 才会按新尺寸解析。反过来（先 resize 再 feed）会把旧尺寸的重绘帧按新
                    // 尺寸解析，光标被错放到别的行列，readline 随后在那里补画提示符——
                    // 这正是「最大化/恢复几次后多出 `$` 行」的成因。
                    let mut had_output = false;
                    for bytes in pty_out.drain() {
                        had_output = true;
                        st.feed_bytes(&bytes);
                    }
                    // 合并本轮所有 resize 请求，只应用最后一个：中间尺寸不再下发给 ConPTY，
                    // 避免一次窗口动画引发多次 SIGWINCH 整屏重绘。
                    let mut target = None;
                    while let Ok(size) = resize_rx.try_recv() {
                        target = Some(size);
                    }
                    if let Some((cols, rows)) = target {
                        // 关键：真正 resize 前再排空一次队列。PTY 读线程与本任务并行，
                        // 首次 drain 之后仍可能塞入「旧尺寸下产生」的输出（高频输出时必然出现）；
                        // 若不先解析，这批字节会等到下一 tick 才被按【新尺寸】解析，折行与光标
                        // 随即错位。错位后 Git Bash 的 readline 会拿错误的 DSR 回执重画提示符，
                        // 且静置不再有输出纠正，表现为「切 tab + 频繁输出后光标停在错误行」。
                        for bytes in pty_out.drain() {
                            had_output = true;
                            st.feed_bytes(&bytes);
                        }
                        if let Err(e) = master.resize(portable_pty::PtySize {
                            rows,
                            cols,
                            pixel_width: 0,
                            pixel_height: 0,
                        }) {
                            log::warn!("term_task: PTY resize 失败: {e}");
                        }
                        st.resize(cols, rows);
                        // 临时诊断：resize 后（ConPTY 重绘前）grid 里已有的内容，并标记
                        // 下一批输出处理后再 dump 一次，用于定位残留脏字符。
                        crate::cursor_trace::log(
                            "rust",
                            format!(
                                "[{session_id}] SCREEN_AFTER_RESIZE {cols}x{rows} {}",
                                st.screen_digest()
                            ),
                        );
                        digest_pending = true;
                    } else if digest_pending && had_output {
                        crate::cursor_trace::log(
                            "rust",
                            format!("[{session_id}] SCREEN_AFTER_REPAINT {}", st.screen_digest()),
                        );
                        digest_pending = false;
                    }
                    // alacritty 在解析 `ESC[6n` 等查询时产生的应答（DSR 光标位置报告等），
                    // 必须写回 PTY 才能让 shell/readline 获知真实光标位置。
                    let replies = st.take_pty_replies();
                    // 密码提示识别：只在本 tick 有新输出时取一次光标行；全屏程序（alt-screen）
                    // 的光标行是随机内容，参与匹配会频繁误弹，直接跳过。文本比对放到锁外。
                    let scan_prompt = had_output && detect_prompt && !st.is_alt_screen();
                    if scan_prompt {
                        st.cursor_line_text_into(&mut prompt_line);
                    }
                    let snapshot = st
                        .take_dirty()
                        .then(|| st.snapshot(&session_id));
                    (snapshot, had_output, replies, scan_prompt)
                };
                // 仅在「命中状态或提示文本变化」时推 IPC，普通命令输出不会产生额外事件
                if scan_prompt {
                    let next = prompt_matcher.is_prompt(&prompt_line).then(|| prompt_line.clone());
                    if next != last_prompt {
                        let _ = app.emit(
                            "password-prompt",
                            crate::password_prompt::PasswordPrompt {
                                session_id: session_id.clone(),
                                prompt: next.clone().unwrap_or_default(),
                            },
                        );
                        last_prompt = next;
                    }
                }
                if !replies.is_empty() {
                    log::debug!("term_task: 写回终端应答 {} 字节", replies.len());
                    crate::cursor_trace::log(
                        "rust",
                        format!(
                            "[{}] REPLY_WRITE data={}",
                            session_id,
                            crate::cursor_trace::escape(&replies, 64),
                        ),
                    );
                    if writer.write_all(&replies).and_then(|_| writer.flush()).is_err() {
                        break;
                    }
                }
                // Shell 增强：等 PTY 首帧输出（shell 已完成初始化、进入交互态）后写入一次
                // `source ble.sh`，避免命令在 shell 尚未就绪时被启动帧吞掉。
                // 与键盘输入共用同一 writer（term_task 独占），写失败视为 PTY 已死。
                if had_output {
                    if let Some(inject) = startup_inject.take() {
                        if writer.write_all(&inject).and_then(|_| writer.flush()).is_err() {
                            break;
                        }
                    }
                }
                if let Some(snapshot) = snapshot {
                    // 无订阅者/窗口关闭时 emit 失败，静默即可
                    // 事件名不能含 `.`（Tauri v2 仅允许字母数字与 - / : _）
                    let _ = app.emit("session-output", snapshot);
                }
            }
            Some(bytes) = input_rx.recv() => {
                // 键盘输入即时写入（不等 tick，保证回显延迟最低）；写失败 = PTY 已死
                if writer.write_all(&bytes).and_then(|_| writer.flush()).is_err() {
                    break;
                }
            }
            Some(req) = scroll_rx.recv() => {
                // 滚动请求按提交序逐个执行（同一 FIFO 通道），避免打字回底的 scroll_to(0)
                // 被在途滚轮 delta 覆盖（DEF-05）。scroll/scroll_to 内部置 dirty，下一 tick
                // 统一推快照，不在此直接发事件。
                let mut st = state.lock().expect("term state poisoned");
                match req {
                    ScrollRequest::Delta(d) => st.scroll(d),
                    ScrollRequest::To(off) => st.scroll_to(off),
                }
            }
            // PTY 死亡（shell 退出 / 读错误）：会话已终结，跳出主循环收尾
            _ = dead_rx.recv() => break,
        }
    }

    // 收尾：PTY 已断或写失败 → 会话终结。移出注册表 + 注销会话，并通知前端关闭对应 tab。
    // 若不做清理：注册表残留僵尸会话（滚动置脏但无 tick 推快照、输入写入即失败），
    // session-list 仍显示该主机「已连接」，前端 tab 成为无法输入/无法滚动的死视图。
    // unregister 幂等（用户已手动关过 tab 时为 no-op），session-ended 前端亦按 id 幂等关闭。
    let registry = app.state::<crate::session::SessionRegistry>();
    let mgr = app.state::<crate::session::SessionManager>();
    registry.kill_then_remove(&session_id);
    mgr.unregister_session(&session_id);
    let _ = app.emit("session-ended", session_id.clone());
    log::info!("local session ended: {session_id}");
}

/// 读取指定进程的当前工作目录（文件管理面板打开时现查 shell 真实目录，
/// 不依赖「面板常驻监听 cd 事件」，面板关闭期间的 cd 也能跟上）。
///
/// Windows 没有公开 API 可取别的进程 cwd，故按 PEB 读取（仅 x64）：
/// OpenProcess → NtQueryInformationProcess(ProcessBasicInformation) 取 PEB
/// → PEB.ProcessParameters → RTL_USER_PROCESS_PARAMETERS.CurrentDirectory.DosPath
/// （UNICODE_STRING）。任一步失败返回 None，调用方回退到会话起始目录。
/// 提权会话（管理员 CMD 经 gsudo 起的是另一个进程）拿不到句柄，同样回退。
#[cfg(all(windows, target_pointer_width = "64"))]
pub fn process_cwd(pid: u32) -> Option<String> {
    win_cwd::process_cwd(pid)
}

/// Windows x64 PEB 读取实现（私有模块：常量/结构体/FFI 不外泄）
#[cfg(all(windows, target_pointer_width = "64"))]
mod win_cwd {
    use std::ffi::c_void;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_VM_READ: u32 = 0x0010;
    /// PEB.ProcessParameters 偏移（x64）
    const PEB_PROCESS_PARAMETERS: usize = 0x20;
    /// RTL_USER_PROCESS_PARAMETERS.CurrentDirectory（CURDIR）偏移（x64）
    const PROCESS_PARAMS_CURDIR: usize = 0x38;

    #[repr(C)]
    struct ProcessBasicInformation {
        reserved1: *mut c_void,
        peb_base_address: *mut c_void,
        reserved2: [*mut c_void; 2],
        unique_process_id: usize,
        reserved3: *mut c_void,
    }

    /// CURDIR 开头的 UNICODE_STRING（Length/MaximumLength/Buffer），x64 下按 8 字节对齐
    #[repr(C)]
    struct UnicodeStringHeader {
        length: u16,
        maximum_length: u16,
        _pad: u32,
        buffer: *mut u16,
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(
            handle: *mut c_void,
            class: u32,
            info: *mut c_void,
            len: u32,
            ret_len: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn ReadProcessMemory(
            handle: *mut c_void,
            base: *const c_void,
            buf: *mut c_void,
            size: usize,
            read: *mut usize,
        ) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    /// 读目标进程内存；读满 `size` 字节才算成功
    unsafe fn read_mem(
        handle: *mut c_void,
        addr: *const c_void,
        buf: *mut c_void,
        size: usize,
    ) -> Option<()> {
        let mut read = 0usize;
        if ReadProcessMemory(handle, addr, buf, size, &mut read) == 0 || read != size {
            return None;
        }
        Some(())
    }

    /// 句柄有效后的 PEB → 参数块 → DosPath 读取链
    unsafe fn read_cwd(handle: *mut c_void) -> Option<String> {
        let mut pbi: ProcessBasicInformation = std::mem::zeroed();
        let mut ret_len = 0u32;
        let status = NtQueryInformationProcess(
            handle,
            0, // ProcessBasicInformation
            &mut pbi as *mut ProcessBasicInformation as *mut c_void,
            std::mem::size_of::<ProcessBasicInformation>() as u32,
            &mut ret_len,
        );
        if status < 0 || pbi.peb_base_address.is_null() {
            return None;
        }
        let mut params: *mut c_void = std::ptr::null_mut();
        read_mem(
            handle,
            (pbi.peb_base_address as usize + PEB_PROCESS_PARAMETERS) as *const c_void,
            &mut params as *mut *mut c_void as *mut c_void,
            std::mem::size_of::<*mut c_void>(),
        )?;
        if params.is_null() {
            return None;
        }
        let mut us: UnicodeStringHeader = std::mem::zeroed();
        read_mem(
            handle,
            (params as usize + PROCESS_PARAMS_CURDIR) as *const c_void,
            &mut us as *mut UnicodeStringHeader as *mut c_void,
            std::mem::size_of::<UnicodeStringHeader>(),
        )?;
        if us.length == 0 || us.buffer.is_null() {
            return None;
        }
        let mut buf = vec![0u16; (us.length as usize).div_ceil(2)];
        read_mem(
            handle,
            us.buffer as *const c_void,
            buf.as_mut_ptr() as *mut c_void,
            us.length as usize,
        )?;
        Some(String::from_utf16_lossy(&buf))
    }

    pub fn process_cwd(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
            if handle.is_null() {
                return None;
            }
            let cwd = read_cwd(handle);
            CloseHandle(handle);
            cwd
        }
    }
}

#[cfg(all(windows, not(target_pointer_width = "64")))]
pub fn process_cwd(_pid: u32) -> Option<String> {
    None
}

#[cfg(unix)]
pub fn process_cwd(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/cwd"))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::{
        enhancement_applicable, exec_path_for_command_line, is_bash_program,
        is_docker_internal_distro, parse_wsl_distro_list, split_cmd, ShellKind,
    };

    #[test]
    fn docker_internal_distros_are_ignored_case_insensitively() {
        for name in [
            "docker-desktop",
            "docker-desktop-data",
            "Docker-Desktop",
            "DOCKER-DESKTOP-DATA",
        ] {
            assert!(is_docker_internal_distro(name), "应排除 {name}");
        }
        for name in ["Ubuntu-22.04", "Debian", "docker", "docker-desktop-user"] {
            assert!(
                !is_docker_internal_distro(name),
                "普通发行版不应被误排除: {name}"
            );
        }
    }

    #[test]
    fn wsl_list_keeps_interactive_distros_only() {
        // 模拟 `wsl -l -q`：含 BOM、默认发行版 `*` 标记、空行、CRLF 与两个 Docker 内部发行版
        let text =
            "\u{feff}Ubuntu-22.04*\r\ndocker-desktop\r\ndocker-desktop-data\r\n\r\nDebian\r\n";
        assert_eq!(
            parse_wsl_distro_list(text),
            vec!["Ubuntu-22.04".to_string(), "Debian".to_string()]
        );
    }

    #[test]
    fn wsl_list_without_docker_is_unchanged() {
        let text = "Ubuntu\r\nDebian\r\n";
        assert_eq!(
            parse_wsl_distro_list(text),
            vec!["Ubuntu".to_string(), "Debian".to_string()]
        );
        assert!(parse_wsl_distro_list("docker-desktop").is_empty());
    }

    #[test]
    fn gitbash_exec_path_with_spaces_is_single_command_token() {
        // Git 装在 `C:\Program Files` 时，未加引号的原始路径会被 split_cmd 拆成两段，
        // spawn_command 随之失败；写入 exec_path 前必须补引号。
        let raw = r"C:\Program Files\Git\bin\bash.exe";
        let quoted = exec_path_for_command_line(raw);
        assert_eq!(quoted, r#""C:\Program Files\Git\bin\bash.exe""#);
        assert_eq!(split_cmd(&quoted), vec![raw.to_string()]);

        // 无空格路径（如 D:\Programs\Git）保持原样，避免无谓改变既有启动命令。
        let plain = r"D:\Programs\Git\bin\bash.exe";
        assert_eq!(exec_path_for_command_line(plain), plain);
        assert_eq!(split_cmd(plain), vec![plain.to_string()]);
    }

    /// Shell 增强只对 bash 生效：Linux/macOS 下按最终启动的 shell 程序名判定
    #[test]
    fn bash_program_detection_covers_common_forms() {
        for cmd in [
            "/bin/bash",
            "/usr/local/bin/bash",
            "bash",
            "/bin/bash.exe",
            "\"/opt/my bash/bin/bash\"",
        ] {
            assert!(is_bash_program(cmd), "应识别为 bash: {cmd}");
        }
        for cmd in ["/usr/bin/zsh", "/usr/bin/fish", "/bin/sh", "", "bashful"] {
            assert!(!is_bash_program(cmd), "不应识别为 bash: {cmd}");
        }
    }

    /// Shell 增强适用范围：Git Bash 恒可；UnixShell 取决于实际 shell 是否为 bash；其它 shell 一律不可
    #[test]
    fn enhancement_applicable_only_for_bash() {
        assert!(enhancement_applicable(ShellKind::GitBash, None));
        // Git Bash 走 exec 覆盖（非标安装路径）时依然可用
        assert!(enhancement_applicable(
            ShellKind::GitBash,
            Some(r#""D:\Programs\Git\bin\bash.exe""#)
        ));
        assert!(enhancement_applicable(
            ShellKind::UnixShell,
            Some("/bin/bash -l")
        ));
        assert!(!enhancement_applicable(
            ShellKind::UnixShell,
            Some("/usr/bin/zsh")
        ));
        assert!(!enhancement_applicable(ShellKind::Cmd, None));
        assert!(!enhancement_applicable(ShellKind::Powershell, None));
    }

    /// 验证 PEB 读取链（OpenProcess → ProcessParameters → CURDIR.DosPath）的偏移正确
    #[test]
    #[cfg(all(windows, target_pointer_width = "64"))]
    fn process_cwd_reads_child_working_directory() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 10 127.0.0.1 > NUL"])
            .current_dir("C:\\Windows")
            .spawn()
            .expect("spawn cmd.exe");
        let cwd = crate::session::local::process_cwd(child.id());
        let _ = child.kill();
        let _ = child.wait();
        let cwd = cwd.expect("应能读到子进程 cwd");
        assert!(
            cwd.eq_ignore_ascii_case("C:\\Windows") || cwd.eq_ignore_ascii_case("C:\\Windows\\"),
            "读到的 cwd 应为 C:\\Windows，实际 {cwd}"
        );
    }
}
