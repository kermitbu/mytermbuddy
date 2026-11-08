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

use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};
use tauri::{AppHandle, Emitter, Manager};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::Receiver;

use crate::channel::{DropOldQueue, CHANNEL_CAP};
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

/// 启动期「固定位置」快速检测：仅判定 PATH / 已知安装目录是否命中，**不 spawn 进程**，
/// 因此瞬时完成、可同步 seed（PowerShell / CMD / pwsh 必在，Git Bash 命中标准路径即在）。
/// 注意 WSL 不在此列——其发行版需经 `wsl -l -q` 枚举（见 `detect_local_shells_deep`），
/// 故启动时先不显示笼统的「WSL」，待后台枚举出具体发行版（Ubuntu/Debian…）再单独成行。
#[tauri::command]
pub fn detect_local_shells() -> Vec<LocalShell> {
    #[cfg(windows)]
    {
        let candidates = [
            ("powershell", "PowerShell"),
            ("pwsh", "PowerShell 7"),
            ("cmd", "命令提示符 (CMD)"),
            ("admincmd", "命令提示符（管理员CMD）"),
            ("gitbash", "Git Bash"),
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

/// 旁路深度检测（在启动阶段后台线程执行，会 spawn `wsl.exe` 并遍历额外目录，**不阻塞 UI**）。
///
/// - Git Bash：固定位置未命中时，再扫描常见非标安装路径（GIT_HOME、scoop、`C:\tools\Git` 等）；
/// - WSL：存在 `wsl.exe` 时通过 `wsl -l -q` 枚举已安装发行版，每个发行版独立成行、
///   以发行版名展示（如 `Ubuntu` / `Debian`），不再笼统显示「WSL」；
///   Docker Desktop 的内部发行版（`docker-desktop` / `docker-desktop-data`）不作为可交互
///   shell 列出（见 `is_docker_internal_distro`）。
///
/// 返回条目 `available` 均为 true，由调用方（setup 后台线程）seed 进「本地环境」分组并推送 `session-list`。
#[tauri::command]
pub fn detect_local_shells_deep() -> Vec<LocalShell> {
    let mut out: Vec<LocalShell> = Vec::new();
    // Git Bash：固定位置已命中则不重复；否则搜非标路径
    if !shell_available("gitbash") {
        if let Some(p) = find_gitbash_extra() {
            out.push(LocalShell {
                id: "gitbash".into(),
                name: "Git Bash".into(),
                available: true,
                exec_path: Some(p),
            });
        }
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

/// 在固定位置之外的常见路径搜索 Git Bash 可执行文件，返回首个命中路径。
fn find_gitbash_extra() -> Option<String> {
    let extra = [
        "C:\\Git\\bin\\bash.exe",
        "C:\\tools\\Git\\bin\\bash.exe",
        "C:\\ProgramData\\Git\\bin\\bash.exe",
    ];
    for p in extra {
        if path_exists(p) {
            return Some(p.to_string());
        }
    }
    // 环境变量 GIT_HOME/bin/bash.exe
    if let Ok(home) = std::env::var("GIT_HOME") {
        let p = std::path::Path::new(&home).join("bin").join("bash.exe");
        if p.exists() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    // scoop：%USERPROFILE%\scoop\apps\git\current\bin\bash.exe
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
    None
}

/// Docker Desktop 的 WSL2 后端内部发行版名（大小写不敏感）。
///
/// 这两个发行版由 Docker Desktop 自行管理：没有可交互的登录 shell、不提供用户环境，
/// 且依赖 `ext4.vhdx` 数据盘；数据盘缺失/移动时 `wsl -d` 直接报
/// `MountVhd/HCS/ERROR_PATH_NOT_FOUND`，在终端里表现为一条点开就失败的死条目。
/// 故枚举 WSL 发行版时跳过，不生成「本地环境」主机。
const DOCKER_INTERNAL_DISTROS: [&str; 2] = ["docker-desktop", "docker-desktop-data"];

/// 是否为 Docker Desktop 内部发行版（应从可交互 shell 列表中排除）。
fn is_docker_internal_distro(name: &str) -> bool {
    DOCKER_INTERNAL_DISTROS
        .iter()
        .any(|d| name.eq_ignore_ascii_case(d))
}

/// 从 `wsl -l -q` 的解码文本提取可交互发行版名（纯函数，便于单测）。
///
/// 逐行去掉 BOM、默认发行版 `*` 标记与首尾空白，丢弃空行与 Docker Desktop 内部发行版。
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
fn enumerate_wsl_distros() -> Vec<String> {
    let Ok(out) = std::process::Command::new("wsl.exe")
        .env("WSL_UTF8", "1")
        .args(["-l", "-q"])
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
fn decode_wsl_output(raw: &[u8]) -> String {
    let looks_utf16 = raw.len().is_multiple_of(2) && raw.iter().skip(1).step_by(2).any(|&b| b == 0);
    if looks_utf16 {
        let units: Vec<u16> = raw
            .chunks_exact(2)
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
            "gitbash" => {
                path_exists("C:\\Program Files\\Git\\bin\\bash.exe")
                    || path_exists("C:\\Program Files (x86)\\Git\\bin\\bash.exe")
                    || exe_in_path("bash.exe")
            }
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
/// `"C:\Program Files\MyTerm\resources\gsudo.exe" cmd.exe`）。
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
            // Git 安装路径（优先 64 位），以 login shell 启动，避免缺少 HOME/环境变量
            let git = if path_exists("C:\\Program Files\\Git\\bin\\bash.exe") {
                "C:\\Program Files\\Git\\bin\\bash.exe"
            } else if path_exists("C:\\Program Files (x86)\\Git\\bin\\bash.exe") {
                "C:\\Program Files (x86)\\Git\\bin\\bash.exe"
            } else {
                "bash.exe"
            };
            let mut cmd = CommandBuilder::new(git);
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

/// 本地会话启动参数（参数对象，避免 spawn 函数参数列表过长）
pub struct LocalSessionSpec {
    pub session_id: String,
    pub shell: ShellKind,
    pub exec_override: Option<String>,
    pub cols: u16,
    pub rows: u16,
    /// shell 起始工作目录（资源管理器右键「用 MyTerm 打开」传入）；
    /// 仅当路径确实存在且为目录时生效，无效路径回退 shell 默认目录，避免启动失败
    pub cwd: Option<String>,
    /// 回滚历史行数上限（来自 config.scrollbackLines）
    pub scrollback: usize,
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
    let mut command = resolve_command(shell, &exec_override);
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

    // 防御：ConPTY 偶发输出泵冻结（子进程存活但输出停在初始序列，resize 后才恢复）。
    // 创建后立即做一次真实尺寸变化再复原，强制 conhost 刷新输出泵，消除首屏黑屏。
    let shrink = PtySize {
        rows: rows.saturating_sub(1).max(2),
        cols,
        pixel_width: 0,
        pixel_height: 0,
    };
    let _ = pair.master.resize(shrink);
    let _ = pair.master.resize(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    });

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("clone reader failed: {e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("take writer failed: {e}"))?;

    // channel 对：输出（丢旧队列）+ 输入（tokio mpsc，丢新）+ resize 控制通道
    let (input_tx, input_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(PTY_QUEUE_CAP);
    let (resize_tx, resize_rx) = tokio::sync::mpsc::channel::<(u16, u16)>(16);
    let pty_out = std::sync::Arc::new(DropOldQueue::new(PTY_QUEUE_CAP));

    // Term 状态共享句柄：term_task 独占锁做攒包/快照；滚动 command 短锁改 display_offset。
    // 仅本地 PTY 启用启动期前导换行归一化：ConPTY / login profile 会注入前导 CRLF，
    // 使 CMD / Git Bash 可见区顶部凭空多一空白行（PowerShell 无此现象）。
    // SSH 远端字节流不启用（远端 MOTD / rc 首行属于真实内容，本迭代不碰远程 SSH 处理）。
    let mut term_state_inner = TermState::new_with_history(cols, rows, scrollback);
    term_state_inner.enable_startup_crlf_strip();
    let term_state = std::sync::Arc::new(std::sync::Mutex::new(term_state_inner));

    // PTY 死亡通知（read task → term task，容量 1 一次性信号）：shell 退出/读错误时
    // term_task 立即收尾，避免 16ms tick 空转 + 注册表残留僵尸会话
    // （僵尸会话表现为：输入写入即失败、滚动置脏但无快照重推、面板仍显示已连接）
    let (dead_tx, dead_rx) = tokio::sync::mpsc::channel::<()>(1);

    // PTY read task：阻塞读放 spawn_blocking，不占 async worker 线程
    let out_for_reader = std::sync::Arc::clone(&pty_out);
    runtime.spawn_blocking(move || pty_read_loop(reader, &out_for_reader, dead_tx));

    // Term task：Term + writer 独占，tick 攒包推送
    runtime.spawn(term_task(
        session_id.clone(),
        app,
        std::sync::Arc::clone(&term_state),
        writer,
        pty_out,
        input_rx,
        resize_rx,
        dead_rx,
    ));

    Ok(super::SessionHandle {
        input_tx,
        resize_tx,
        term: term_state,
        master: Some(pair.master),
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
    let mut first = true;
    let mut early_count = 0u32; // 诊断：前 3 个数据包打点（正常时 PowerShell 提示符在首包后 0.2s 内到达）
    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                log::info!("pty_read_loop: EOF");
                break;
            }
            Ok(n) => {
                // 诊断日志：首个数据包证明 ConPTY 输出管道已通
                if first {
                    first = false;
                    log::info!("pty_read_loop: first {} bytes received", n);
                } else if early_count < 2 {
                    early_count += 1;
                    log::info!(
                        "pty_read_loop: packet +{} bytes (early {})",
                        n,
                        early_count + 1
                    );
                }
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

/// Term 主循环：16ms tick 攒包推快照 + select 即时处理输入/resize/PTY 死亡。
/// state 由滚动 command 共享（Arc<Mutex>）：锁段内纯同步操作，不跨 await。
// 参数较多但拆 builder 反而更糟（CODING_STANDARD §17 明确允许 too_many_arguments）
#[allow(clippy::too_many_arguments)]
async fn term_task(
    session_id: String,
    app: AppHandle,
    state: std::sync::Arc<std::sync::Mutex<TermState>>,
    mut writer: Box<dyn Write + Send>,
    pty_out: std::sync::Arc<DropOldQueue>,
    mut input_rx: Receiver<Vec<u8>>,
    mut resize_rx: Receiver<(u16, u16)>,
    mut dead_rx: Receiver<()>,
) {
    let mut ticker = tokio::time::interval(Duration::from_millis(FLUSH_INTERVAL_MS));
    let mut first_emit = true; // 诊断：证明快照推送链路已通
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                // 锁段：排空 PTY 字节 + resize + 快照生成（dirty 由 TermState 内部标记）
                let snapshot = {
                    let mut st = state.lock().expect("term state poisoned");
                    // 排空 PTY 字节（move 语义零 clone）；只要有新输出 feed_bytes 内部就置脏，
                    // 否则快照永不重推、前端停在首帧，终端表现为「卡死不响应」
                    for bytes in pty_out.drain() {
                        st.feed_bytes(&bytes);
                    }
                    // resize 请求在 tick 内排空（Term grid 重排后需重推快照）
                    while let Ok((cols, rows)) = resize_rx.try_recv() {
                        st.resize(cols, rows);
                    }
                    if st.take_dirty() {
                        Some(st.snapshot(&session_id))
                    } else {
                        None
                    }
                };
                if let Some(snapshot) = snapshot {
                    // 诊断日志：仅首帧打点，避免 60fps 刷屏
                    if first_emit {
                        first_emit = false;
                        log::info!("term_task: first snapshot emitted for {session_id}");
                    }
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
            Some((cols, rows)) = resize_rx.recv() => {
                // 立即路径的 resize：置脏即可，快照由下一 tick 统一推送
                state.lock().expect("term state poisoned").resize(cols, rows);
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

#[cfg(test)]
mod tests {
    use super::{is_docker_internal_distro, parse_wsl_distro_list};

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
}
