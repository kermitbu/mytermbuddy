//! session::ssh —— SSH 会话（russh + 密码登录）
//!
//! 复用与本地会话一致的「统一 SessionHandle」抽象：Tauri command handler 只通过 channel 发请求，
//! 真实字节流在 tokio 后台 task 里处理。SSH 与本地 PTY 的差异仅在「字节源/汇」：
//! - 输出：russh Channel 的 `wait()` 数据 → 移入丢旧队列（DropOldQueue）
//! - 输入：ui_to_backend 的 input_rx → `channel.data(bytes)` 写远端
//! - 尺寸：resize_rx → `channel.window_change`
//! 攒包 / 快照 / 16ms flush 复用与本地一致的 TermState + build_snapshot，前端 TerminalCanvas 无需感知来源。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ring::rand::SecureRandom;
use russh::client::{self, ChannelOpenHandle, Config, Handler, Msg, Session};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg};
use russh::{Channel, ChannelMsg};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::Receiver;

use crate::channel::{DropOldQueue, CHANNEL_CAP};
use crate::session::{ScrollRequest, SessionHandle};
use crate::terminal::TermState;

/// tick 间隔：终端输出批量攒包周期（16ms ≈ 一帧），与本地会话一致
const FLUSH_INTERVAL_MS: u64 = 16;

/// 连接阶段超时：服务器不响应任一 SSH 请求时，russh 的 await 不会自行返回，
/// 前端就会永远停在「正在连接」。这里给每个环节设上限，超时按失败处理并给出原因。
const TCP_TIMEOUT: Duration = Duration::from_secs(20);
const AUTH_TIMEOUT: Duration = Duration::from_secs(20);
/// 开通道 / 申请 PTY / 启动 shell 的单步上限
const CHANNEL_TIMEOUT: Duration = Duration::from_secs(10);
/// 登录身份探测（exec `id -u`）上限：非关键路径，宁可放弃也不拖慢连接
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// root 预警 shell 钩子注入串：每个提示符前打印 `ESC ] 777 ; R|U BEL`。
/// bash 用 PROMPT_COMMAND（带重复注册护栏），zsh 用 precmd_functions；结尾 \r 让 shell 立即执行。
/// 提到模块级是为了让回显过滤器共用同一份定义，避免注入串与过滤串不同步。
const ROOT_HOOK_CMD: &str = concat!(
    " __mt_uid(){ [ \"${UID:-0}\" -eq 0 ] && printf '\\033]777;R\\007' || printf '\\033]777;U\\007'; }; ",
    "if [ -n \"$BASH_VERSION\" ]; then ",
    "case \";${PROMPT_COMMAND};\" in *\";__mt_uid;\"*) ;; *) PROMPT_COMMAND=\"__mt_uid${PROMPT_COMMAND:+;$PROMPT_COMMAND}\";; esac; ",
    "elif [ -n \"$ZSH_VERSION\" ]; then precmd_functions+=(__mt_uid); fi\r"
);

/// SSH 连接参数（spawn 时按值 move，零 clone）
pub struct SshConnectParams {
    /// 归属主机 id（前端主机条目，用于状态联动）
    pub host_id: String,
    /// 会话展示名（如 `user@host`），透传给 SessionManager 登记
    pub display_name: String,
    /// 主机地址（IP 或域名）
    pub host: String,
    /// SSH 端口（默认 22）
    pub port: u16,
    /// 登录用户名
    pub user: String,
    /// 登录密码（仅本次连接使用，不落盘；日志禁止打印）
    pub password: String,
    /// 初始列数（PTY 尺寸）
    pub cols: u16,
    /// 初始行数（PTY 尺寸）
    pub rows: u16,
    /// 回滚历史行数上限（来自 config.scrollbackLines）
    pub scrollback: usize,
    /// SSH 公钥认证引用；为 None 时退回密码登录
    pub public_key: Option<PublicKeyRef>,
    /// 远端起始目录（文件面板「在新标签打开」传入）：shell 就绪后发一条 cd 进入；
    /// 优先于 `default_path`。单引号包裹发送，含控制字符的路径直接放弃 cd（防命令注入）。
    pub cwd: Option<String>,
    /// 主机配置的 SSH 默认进入路径（仅 `cwd` 为空时生效，失败时在终端给出提示）
    pub default_path: Option<String>,
    /// X11 转发配置；None 表示不启用（绝大多数会话）。来自主机配置的 DISPLAY / cookie。
    pub x11: Option<X11Config>,
}

/// 公钥认证引用：私钥可来自加密存储（key_id）或直接内联（key_data）。
/// 作为 Tauri 命令参数反序列化；字段均 `Option` 且 `#[serde(default)]` 宽容解析（前端可只传部分字段）。
#[derive(Clone, serde::Deserialize)]
pub struct PublicKeyRef {
    /// 加密存储 `keys` 命名空间下的密钥 id（优先，私钥不跨境 IPC）
    #[serde(default)]
    pub key_id: Option<String>,
    /// 直接内联私钥内容（OpenSSH/PEM 格式）；与 key_id 二选一
    #[serde(default)]
    pub key_data: Option<String>,
    /// 加密私钥的口令（可选）
    #[serde(default)]
    pub passphrase: Option<String>,
}

/// 构造 SSH shell 就绪后的启动 `cd` 命令（返回 None = 路径非法，跳过注入）。
///
/// - `warn=true`（主机默认进入路径）：`cd` 失败时打印一行 `[MyTermBuddy]` 提示，连接保持可用；
/// - 绝对路径按 POSIX 单引号规则转义（含 `'` 用 `'\''`），`~` / `~/...` 交给远端 shell 展开 `$HOME`；
/// - 含控制字符（换行/回车/NUL 等）直接拒绝，防止拼接任意远端命令；前导空格在常见 shell 下避免污染历史。
fn build_startup_cd_command(dir: &str, warn: bool) -> Option<Vec<u8>> {
    let trimmed = dir.trim();
    if trimmed.is_empty()
        || trimmed.len() > 4096
        || trimmed.chars().any(|c| c.is_control() || c == '\u{7f}')
    {
        return None;
    }
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let target = if trimmed == "~" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        format!("\"$HOME\"/{}", quote(rest))
    } else {
        quote(trimmed)
    };
    let cmd = if warn {
        let msg = format!("[MyTermBuddy] cannot enter default path: {trimmed}");
        format!(
            " cd -- {target} 2>/dev/null || printf '%s\\r\\n' {} >&2\r",
            quote(&msg)
        )
    } else {
        format!("cd -- {target}\r")
    };
    Some(cmd.into_bytes())
}

/// X11 转发配置（仅 SSH 会话，来自主机配置）。
///
/// 安全约束：本地 X Server 一旦被远端连上，远端即可完全控制它（截屏 / 键盘记录 / 注入）。
/// 因此 DISPLAY 的主机部分强制仅允许回环地址（127.0.0.1 / ::1 / localhost），拒绝远程地址；
/// cookie 可空（适配 VcXsrv「Disable access control」），但绝不写日志。
///
/// 平台边界（当前仅 Windows/TCP）：`server_addr` 是 TCP 地址，本地 X Server 由用户安装的
/// VcXsrv 提供。未来支持 Linux 时需扩展为 Unix socket（`/tmp/.X11-unix/XN`）并读取
/// XAUTHORITY（`~/.Xauthority`）做本地认证；详见仓库根目录 `AICHANGELOG.md` 的 Linux 待办。
#[derive(Clone)]
pub struct X11Config {
    /// 本地 X Server 的 TCP 地址（已完成 DISPLAY 解析 + 回环校验，形如 `127.0.0.1:6000`）。
    /// Linux 待办：此处需能表示 Unix socket 路径，或新增独立的 socket 字段。
    pub server_addr: String,
    /// X11 认证协议（固定 MIT-MAGIC-COOKIE-1）
    pub auth_protocol: String,
    /// 认证 cookie（可空）
    pub cookie: String,
    /// screen 号（DISPLAY 的 screen 段，缺省 0）
    pub screen: u32,
}

/// 解析本地 DISPLAY 为 X Server TCP 地址（`host:port`）。
///
/// 支持两种写法：`127.0.0.1:0.0`（DISPLAY 语义，端口 = 6000 + display）与
/// `127.0.0.1:6000`（直写端口）。空主机 `:0.0` 也接受（按 127.0.0.1 处理）。
/// 主机部分仅允许回环地址，其余一律拒绝。
///
/// Linux 待办：Linux 本地 X Server（Xorg/XWayland）默认走 Unix socket，DISPLAY 形如 `:0`，
/// 对应 `/tmp/.X11-unix/X0`。当前把 `:0.0` 解析成 TCP `127.0.0.1:6000`，在 Linux 上会连错目标；
/// 需按平台分支：Windows 保持 TCP，Linux 解析为 Unix socket 路径并放行无主机写法。
///
/// # 返回
/// `Ok((addr, screen))`；非法参数（空串 / 非回环 / 端口越界 / 格式错）返回 `Err`。
fn parse_x11_display(display: &str) -> Result<(String, u32), String> {
    let display = display.trim();
    if display.is_empty() {
        return Err("X11 DISPLAY 为空".into());
    }
    // 取最后一个 ':' 之前为主机，之后为 display[.screen]；兼容 ":0.0" 空主机（视为 localhost）
    let colon = display
        .rfind(':')
        .ok_or_else(|| "X11 DISPLAY 格式非法".to_string())?;
    let host = &display[..colon];
    let tail = &display[colon + 1..];
    let host = if host.is_empty() { "127.0.0.1" } else { host };
    // 回环白名单（安全：禁止远端 X Server，避免把本地 X 暴露到网络）
    if !matches!(host, "127.0.0.1" | "::1" | "localhost") {
        return Err("X11 DISPLAY 主机必须为回环地址".into());
    }
    let mut parts = tail.split('.');
    let num: u32 = parts
        .next()
        .unwrap_or("")
        .parse()
        .map_err(|_| "X11 DISPLAY 编号非法".to_string())?;
    let screen: u32 = match parts.next() {
        Some(s) => s.parse().map_err(|_| "X11 screen 非法".to_string())?,
        None => 0,
    };
    if parts.next().is_some() || screen > u16::MAX as u32 {
        return Err("X11 DISPLAY 格式非法".into());
    }
    // 小编号按 DISPLAY 语义换算端口 6000 + n；大编号（>= 6000）视为直写端口
    let port = if num < 6000 { 6000u32 + num } else { num };
    if port == 0 || port > u16::MAX as u32 {
        return Err("X11 端口越界".into());
    }
    Ok((format!("{host}:{port}"), screen))
}

/// 远端 sshd 在 x11-req 后会执行 `xauth add <display> MIT-MAGIC-COOKIE-1 <cookie>`，
/// cookie 为空会让该命令缺参数、报 `bad "add" command line`，导致远端 DISPLAY 认证项写入失败。
/// 因此配置的 cookie 为空时（适配 VcXsrv「Disable access control」），生成一次性随机占位值
/// 满足 xauth 的参数要求；该值不解密任何认证，仅占位，绝不写日志、不落盘。
fn placeholder_cookie() -> String {
    let rng = ring::rand::SystemRandom::new();
    let mut bytes = [0u8; 16];
    if rng.fill(&mut bytes).is_err() {
        // 熵源异常时退化为固定占位串，仍保证 xauth add 参数非空（不参与真实认证）
        return "00000000000000000000000000000000".to_string();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 由主机配置构造 X11Config（未启用或 DISPLAY 非法时返回 None，只记日志不中断连接）。
pub(crate) fn build_x11_config(display: &str, cookie: &str) -> Option<X11Config> {
    match parse_x11_display(display) {
        Ok((server_addr, screen)) => Some(X11Config {
            server_addr,
            auth_protocol: "MIT-MAGIC-COOKIE-1".to_string(),
            cookie: if cookie.trim().is_empty() {
                placeholder_cookie()
            } else {
                cookie.to_string()
            },
            screen,
        }),
        Err(e) => {
            log::warn!("ssh X11 转发配置无效，已禁用: {e}");
            None
        }
    }
}

/// 本机 X Server 生命周期管理器（Tauri State 注入，全局唯一）。
///
/// 职责：X11 转发需要本地 X Server 时，先探测回环 6000 端口是否已有实例在监听；
/// 有则复用（不重复拉起），无则从用户本机已安装的 VcXsrv 拉起，并在本对象销毁时回收本进程拉起的实例。
/// MyTermBuddy 不分发第三方 GPL 二进制：VcXsrv 由用户自行下载安装（见新建连接对话框的 X11 指引）。
///
/// Linux 待办：Linux 桌面（X11 会话的 Xorg / Wayland 会话的 XWayland）自带 X Server，
/// 无需本管理器拉起；到时按平台跳过探测/拉起，改为读取 DISPLAY + XAUTHORITY 直连既有实例。
pub struct XServerManager {
    /// 由本进程拉起的 X Server 子进程；复用系统已有实例时为 None
    child: std::sync::Mutex<Option<std::process::Child>>,
}

impl XServerManager {
    /// 创建空管理器（不启动任何进程，实际拉起在首次 X11 连接需要时）。
    pub fn new() -> Self {
        Self {
            child: std::sync::Mutex::new(None),
        }
    }

    /// 探测本地 X Server 是否就绪（回环 6000 端口可连即认为就绪）。
    ///
    /// 这是「是否已有 X Server」的可靠信号：无论系统预装还是本进程拉起，
    /// 只要端口在监听，X11 channel 就能桥接成功。短超时避免阻塞连接流程。
    fn probe(addr: &str) -> bool {
        addr.parse::<std::net::SocketAddr>()
            .map(|sa| std::net::TcpStream::connect_timeout(&sa, Duration::from_millis(200)).is_ok())
            .unwrap_or(false)
    }

    /// 自动探测用户本机已安装的 vcxsrv.exe（不读配置，供启动后台填入配置项用）。
    ///
    /// 探测顺序：`MYTERMBUDDY_XSERVER` 环境变量（用户临时指定任意位置）→
    /// 用户数据目录 `~/.mytermbuddy/xserver/vcxsrv.exe` → 常见系统安装目录。
    /// MyTermBuddy 不随包分发该 GPL 二进制，找不到返回 None。
    pub fn detect_vcxsrv_path(app: &AppHandle) -> Option<std::path::PathBuf> {
        let mut candidates: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(p) = std::env::var("MYTERMBUDDY_XSERVER") {
            let p = p.trim();
            if !p.is_empty() {
                candidates.push(std::path::PathBuf::from(p));
            }
        }
        // 用户数据目录：把安装/解压后的 vcxsrv.exe 放在此处即可被自动发现
        candidates.push(crate::config::resolve_data_dir(app).join("xserver/vcxsrv.exe"));
        // VcXsrv 常见安装目录（Program Files / 免管理员权限的 LOCALAPPDATA）
        for root in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(dir) = std::env::var(root) {
                candidates.push(std::path::Path::new(&dir).join("VcXsrv/vcxsrv.exe"));
            }
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    /// 解析运行时使用的 vcxsrv.exe 路径。
    ///
    /// 优先级：设置页配置的完整路径（`x11XserverPath`）→ 启动自动探测结果
    /// （`detect_vcxsrv_path`，其本身含环境变量/数据目录/系统目录）。
    /// 配置项若存在但文件已不存在，则回退到自动探测，避免用户搬移安装目录后 X11 永久失效。
    fn find_vcxsrv_exe(app: &AppHandle) -> Option<std::path::PathBuf> {
        let configured = app.state::<crate::config::ConfigState>().x11_xserver_path();
        let configured = std::path::PathBuf::from(configured.trim());
        if configured.is_file() {
            return Some(configured);
        }
        Self::detect_vcxsrv_path(app)
    }

    /// 确保本地 X Server 就绪：已有实例直接返回 Ok；否则尝试拉起用户本机已安装的二进制。
    ///
    /// 由 SSH 连接在启用 X11 转发时调用（连接成功后、发 x11-req 前）。同步执行，
    /// 位于后台 tokio task 内，不占用 command handler。拉起失败返回错误由调用方记日志，
    /// 不阻断 SSH 连接本身（X11 是附加能力）。
    ///
    /// # 参数
    /// - `app`：Tauri 句柄，用于解析用户数据目录。
    ///
    /// # 返回
    /// `Ok(())` 表示目标端口已就绪；`Err` 表示既无现成实例、本机也没找到 VcXsrv。
    pub async fn ensure_ready(&self, app: &AppHandle, server_addr: &str) -> Result<(), String> {
        if Self::probe(server_addr) {
            return Ok(());
        }
        let exe = match Self::find_vcxsrv_exe(app) {
            Some(path) => path,
            None => {
                // 真正需要 X11 却发现本机没装：通知前端弹安装指引（仅记日志用户看不到），
                // 事件名只用字母/横线，符合 Tauri v2 约束；无订阅者时 emit 失败静默。
                let _ = app.emit("x11-server-missing", server_addr.to_string());
                return Err(format!(
                    "未找到本机 VcXsrv，且 {server_addr} 无监听；请在设置 → X11 配置完整路径或安装 VcXsrv"
                ));
            }
        };
        // 从配置端口反推 display 号（6000+n → n），让 X Server 监听端口与目标一致
        let display = server_addr
            .rsplit(':')
            .next()
            .and_then(|p| p.parse::<u32>().ok())
            .map(|port| port.saturating_sub(6000))
            .unwrap_or(0);
        // 安全：仅回环提供转发；-ac 关闭访问控制（对应 cookie 可空的配置方案）
        let display_arg = format!(":{display}");
        let child = std::process::Command::new(&exe)
            .args([display_arg.as_str(), "-multiwindow", "-ac", "-nowgl"])
            .spawn()
            .map_err(|e| format!("拉起 VcXsrv 失败: {e}"))?;
        log::info!("ssh X11: 已拉起本机 VcXsrv（pid {}）", child.id());
        *self
            .child
            .lock()
            .map_err(|_| "X Server 锁中毒".to_string())? = Some(child);
        // 等端口就绪再返回：X Server 冷启动需数百毫秒，间隔 50ms 轮询最多 2s，
        // 用 tokio sleep 不阻塞 worker（本函数运行在 ssh 后台 task）。
        for _ in 0..40 {
            if Self::probe(server_addr) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(format!("VcXsrv 已启动但 {server_addr} 未就绪"))
    }
}

impl Drop for XServerManager {
    /// 进程退出时回收由本管理器拉起的 X Server；复用系统实例时 child 为 None，不误关。
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// russh client handler：known_hosts 主机密钥钉固（TOFU）+ X11 入站 channel 转发。
///
/// - 首次见到某 `host:port`：接受并记录其公钥（trust on first use）。
/// - 已记录且公钥一致：接受。
/// - 已记录但公钥**变更**：拒绝（防范中间人；比旧版“总是接受”更安全）。
///
/// known_hosts 经 `secrets` 加密存储（namespace `known_hosts` / key `hosts`）。
pub struct SshHandler {
    host: String,
    port: u16,
    app: AppHandle,
    /// `host:port` → OpenSSH 公钥串；连接前预加载，TOFU 时插入并持久化
    known: Arc<std::sync::Mutex<HashMap<String, String>>>,
    /// X11 转发配置；None 表示未启用，远端若开 x11 channel 直接拒绝
    x11: Option<X11Config>,
}

impl Handler for SshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::ssh_key::PublicKey,
    ) -> Result<bool, Self::Error> {
        // 序列化失败按拒绝处理（保守，不裸放行）
        let openssh = match server_public_key.to_openssh() {
            Ok(s) => s,
            Err(_) => return Ok(false),
        };
        let key = format!("{}:{}", self.host, self.port);
        let mut known = self.known.lock().expect("known_hosts lock poisoned");
        match known.get(&key) {
            Some(saved) if *saved == openssh => Ok(true),
            Some(_) => {
                log::warn!("ssh host key CHANGED for {key}; refusing (possible MITM)");
                Ok(false)
            }
            None => {
                known.insert(key.clone(), openssh);
                persist_known_hosts(&self.app, &known);
                log::info!("ssh host key recorded (TOFU) for {key}");
                Ok(true)
            }
        }
    }

    /// 远端请求打开 X11 channel（X11 forwarding 的入站连接）。
    ///
    /// 未启用转发时直接拒绝（丢弃 reply 即自动 reject）；启用时接受 channel 并在后台
    /// task 把它与本地 X Server 的 TCP 连接双向桥接。桥接在独立 task 中进行，不阻塞
    /// russh 的事件循环。连接失败仅记日志并关闭 channel。
    ///
    /// Linux 待办：下方 `TcpStream::connect(&cfg.server_addr)` 写死 TCP；Linux 本地 X Server
    /// 用 Unix socket（`/tmp/.X11-unix/XN`），需改用 `tokio::net::UnixStream`，并注入
    /// XAUTHORITY cookie 完成本地认证（当前 `-ac`/空 cookie 方案不适用）。
    fn server_channel_open_x11(
        &mut self,
        channel: Channel<Msg>,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send {
        let x11 = self.x11.clone();
        let app = self.app.clone();
        async move {
            let Some(cfg) = x11 else {
                // 未配置 X11 转发：拒绝（reply 落下即 reject）
                return Ok(());
            };
            // 安全校验在 build_x11_config 已完成（仅回环），这里只做连接。
            // 连接失败时补拉一次本机 VcXsrv：覆盖「连接时复用的实例中途退出」或
            // 「X11 channel 才首次真正需要 X Server」的场景，让已建立的 SSH 会话自愈。
            let stream = match TcpStream::connect(&cfg.server_addr).await {
                Ok(s) => s,
                Err(_) => {
                    let mgr = app.state::<XServerManager>();
                    if let Err(e) = mgr.ensure_ready(&app, &cfg.server_addr).await {
                        log::warn!("ssh X11: 补拉本地 X Server 失败，拒绝 channel: {e}");
                        return Ok(()); // reply 落下 → reject 远端 channel
                    }
                    match TcpStream::connect(&cfg.server_addr).await {
                        Ok(s) => s,
                        Err(e) => {
                            log::warn!(
                                "ssh X11: 补拉后连接本地 X Server {} 仍失败: {e}",
                                cfg.server_addr
                            );
                            return Ok(());
                        }
                    }
                }
            };
            reply.accept().await;
            let (mut chan_read, chan_write) = channel.split();
            let (mut x_read, mut x_write) = stream.into_split();
            // 方向一：远端 X11 客户端 → 本地 X Server
            tokio::spawn(async move {
                while let Some(msg) = chan_read.wait().await {
                    match msg {
                        ChannelMsg::Data { data } => {
                            if x_write.write_all(&data).await.is_err() {
                                break;
                            }
                        }
                        ChannelMsg::Close | ChannelMsg::Eof => break,
                        _ => {}
                    }
                }
                let _ = x_write.shutdown().await;
            });
            // 方向二：本地 X Server → 远端 X11 客户端
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                loop {
                    match x_read.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if chan_write.data_bytes(buf[..n].to_vec()).await.is_err() {
                                break;
                            }
                        }
                    }
                }
                let _ = chan_write.close().await;
            });
            Ok(())
        }
    }
}

/// 从加密存储加载 known_hosts（`known_hosts` / `hosts`）。
fn load_known_hosts(app: &AppHandle) -> HashMap<String, String> {
    crate::secrets::open(app)
        .ok()
        .and_then(|s| s.get("known_hosts", "hosts"))
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// 持久化 known_hosts 到加密存储。
fn persist_known_hosts(app: &AppHandle, map: &HashMap<String, String>) {
    if let Ok(store) = crate::secrets::open(app) {
        let _ = store.set(
            "known_hosts",
            "hosts",
            serde_json::to_value(map).unwrap_or(serde_json::Value::Null),
        );
    }
}

/// SSH 认证：优先公钥（public_key 引用），否则密码（保留现有方案）。
/// `pub(crate)` 供文件穿梭的临时 SFTP 连接复用同一套认证逻辑。
pub(crate) async fn authenticate(
    session: &mut client::Handle<SshHandler>,
    params: &SshConnectParams,
    app: &AppHandle,
) -> Result<russh::client::AuthResult, String> {
    if let Some(pk) = &params.public_key {
        let key_data = resolve_private_key(app, pk)?;
        let private = load_private_key(&key_data, pk.passphrase.as_deref())?;
        let key_with_hash = PrivateKeyWithHashAlg::new(Arc::new(private), None);
        session
            .authenticate_publickey(&params.user, key_with_hash)
            .await
            .map_err(|e| format!("ssh 公钥认证失败: {e}"))
    } else {
        session
            .authenticate_password(&params.user, &params.password)
            .await
            .map_err(|e| format!("ssh 认证失败: {e}"))
    }
}

/// 解析私钥来源：key_id 从加密存储 `keys` 命名空间取 `private_key` 字段，否则用内联 key_data。
fn resolve_private_key(app: &AppHandle, pk: &PublicKeyRef) -> Result<String, String> {
    match (&pk.key_id, &pk.key_data) {
        (Some(id), _) => {
            let store = crate::secrets::open(app).map_err(|e| format!("加密存储打开失败: {e}"))?;
            let val = store
                .get("keys", id)
                .ok_or_else(|| format!("未找到密钥 {id}"))?;
            val.get("private_key")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .ok_or_else(|| format!("密钥 {id} 缺失 private_key 字段"))
        }
        (None, Some(d)) => Ok(d.clone()),
        (None, None) => Err("公钥认证缺少私钥来源".into()),
    }
}

/// 解析 / 解密私钥（支持 OpenSSH / PEM；加密私钥透传 passphrase 由 russh 便捷函数处理）。
fn load_private_key(data: &str, passphrase: Option<&str>) -> Result<PrivateKey, String> {
    // 优先 russh 便捷函数：统一处理 OpenSSH / PEM 以及加密私钥（passphrase 透传）
    if let Ok(k) = russh::keys::load_secret_key(data, passphrase) {
        return Ok(k);
    }
    // 回退：直接解析未加密 OpenSSH 格式私钥
    PrivateKey::from_openssh(data).map_err(|e| format!("解析私钥失败: {e}"))
}

/// 建立 SSH 连接并装配后台 task，返回 command 侧 SessionHandle。
///
/// 连接本身为异步，由调用方（Tauri command）在注入的 tokio runtime 上 spawn 执行，
/// 按「先解析已缓冲字节，再 resize」的铁律把远端输出与待处理 resize 应用到 Term。
///
/// 本地会话的 ConPTY 重绘帧只由我们调 `master.resize` 触发，队列里的字节必然是旧尺寸产生的，
/// 必须按旧尺寸解析完再 resize；SSH 虽由远端产生输出，同样的顺序也能保证 resize 前到达的
/// 旧尺寸字节不被按新尺寸错误折行（DEF-07）。抽出供主循环与单测共用，确保顺序可断言。
fn apply_buffered_and_resize(
    st: &mut TermState,
    chunks: impl IntoIterator<Item = Vec<u8>>,
    resize: Option<(u16, u16)>,
) {
    for bytes in chunks {
        st.feed_bytes(&bytes);
    }
    if let Some((cols, rows)) = resize {
        st.resize(cols, rows);
    }
}

/// 本函数只做 channel / TermState 准备与 task 装配，立即返回，不阻塞 command handler。
pub fn spawn_ssh_session(
    runtime: &tokio::runtime::Runtime,
    app: AppHandle,
    session_id: String,
    params: SshConnectParams,
) -> SessionHandle {
    // channel 对：输入（tokio mpsc，丢新）+ 中断优先通道 + resize 控制 + 关闭信号（容量小，关闭为一次性）
    let (input_tx, input_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(CHANNEL_CAP);
    let (interrupt_tx, interrupt_rx) = tokio::sync::mpsc::channel::<()>(1);
    let (resize_tx, resize_rx) = tokio::sync::mpsc::channel::<(u16, u16)>(16);
    // 滚动请求有序通道：与本地会话同构，滚轮 / 滚动条 / 打字回底按提交序执行（DEF-05）
    let (scroll_tx, scroll_rx) = tokio::sync::mpsc::channel::<ScrollRequest>(64);
    let (close_tx, close_rx) = tokio::sync::mpsc::channel::<()>(1);

    let mut ts = TermState::new_with_history(params.cols, params.rows, params.scrollback);
    ts.set_trace_id(&params.host_id);
    // 群发专属会话（bc_ 前缀）关闭 resize 残影自愈，理由同本地会话：
    // 一次性命令输出无 readline 重画，误判反而清空正常行、留下随机空行。
    if session_id.starts_with("bc_") {
        ts.disable_resize_heal();
    }
    let term_state = Arc::new(std::sync::Mutex::new(ts));

    // 占位 SessionHandle：PTY 字段为 None，关闭走 ssh_close_tx；
    // 连接成功前输入进队缓冲（连接失败随 handle 移除丢弃），不影响主流程。
    let handle = SessionHandle {
        input_tx: input_tx.clone(),
        interrupt_tx,
        resize_tx: resize_tx.clone(),
        scroll_tx,
        term: Arc::clone(&term_state),
        child: None,
        ssh_close_tx: Some(close_tx),
    };

    runtime.spawn(ssh_connect_task(
        app,
        session_id,
        params,
        term_state,
        input_rx,
        interrupt_rx,
        resize_rx,
        scroll_rx,
        close_rx,
    ));

    handle
}

/// 异步连接 + 装配 SSH 会话后台 task（读/写/攒包三合一）。连接失败仅记日志，
/// 主机状态由调用方在 ensure_ssh_host 置 connecting，失败路径按剩余会话数重新推导。
// 参数较多但拆 builder 反而更糟（CODING_STANDARD §17 明确允许 too_many_arguments）。
#[allow(clippy::too_many_arguments)]
async fn ssh_connect_task(
    app: AppHandle,
    session_id: String,
    params: SshConnectParams,
    term_state: Arc<std::sync::Mutex<TermState>>,
    input_rx: Receiver<Vec<u8>>,
    interrupt_rx: Receiver<()>,
    resize_rx: Receiver<(u16, u16)>,
    scroll_rx: Receiver<ScrollRequest>,
    close_rx: Receiver<()>,
) {
    if let Err(e) = connect_and_run(
        &app,
        &session_id,
        &params,
        term_state,
        input_rx,
        interrupt_rx,
        resize_rx,
        scroll_rx,
        close_rx,
    )
    .await
    {
        log::error!("ssh connect failed for {session_id}: {e}");
        // 连接失败：主机状态转 disconnected，移除占位会话条目（释放注册表），
        // 并通知前端关闭对应 tab——占位 handle 无人消费输入、无 task 推快照，
        // 前端保留 tab 即得到无法输入/无法滚动的僵尸视图（连接失败原因见 Rust 日志）
        // 先把失败原因推给前端（断开遮罩据此展示），再走通用的会话清理与关闭通知
        let _ = app.emit(
            "ssh-connect-error",
            SshConnectError {
                session_id: session_id.clone(),
                message: e.clone(),
            },
        );
        let mgr = app.state::<crate::session::SessionManager>();
        let registry = app.state::<crate::session::SessionRegistry>();
        registry.kill_then_remove(&session_id);
        mgr.unregister_session(&session_id);
        // 同主机可能还有其它会话在工作：按剩余会话数推导，不能把整台主机硬置为 disconnected
        mgr.recompute_host_status(&params.host_id);
        let _ = app.emit("session-ended", session_id);
    }
}

/// 「永久保持」模式（保活间隔 = -1）下的心跳周期：不取用户配置，固定 60 秒，
/// 足够短于常见 NAT 回收时间（5 分钟以上），又不会给链路增加可感知负担。
const FOREVER_KEEPALIVE_SECS: u64 = 60;

/// 构造 SSH 客户端配置：把设置页「保活间隔（秒）」换算成 russh 的心跳参数。
///
/// 语义与设置页一致：
/// - `0`：不主动保活，`keepalive_interval = None`——连接是否断开完全由服务器的空闲策略
///   与链路本身决定（russh 默认行为）；
/// - `-1`：永久保持——仍定期发心跳（否则空闲连接照样会被中间设备回收），但
///   `keepalive_max = 0` 让 russh 永不因心跳无回应而主动断开；
/// - `>0`：每隔 N 秒发一次心跳，连续 `keepalive_max`（默认 3）次无回应才判定失效。
///
/// 服务器与中间设备（NAT / 防火墙 / 云负载均衡）对空闲 TCP 普遍有回收超时，常见
/// 5~30 分钟。终端切走一段时间没有任何数据往来后，连接会被中间设备悄悄回收，
/// 回来时只剩「连接已断开」。
///
/// 保活只在建连时读取一次配置，因此对已建立的会话不生效——改设置后需重连。
fn client_config(app: &AppHandle) -> Config {
    let keepalive_secs = app.state::<crate::config::ConfigState>().keepalive_secs();
    let mut config = Config {
        // 通道接收窗口：russh 默认 2MB。跨公网传输时这 2MB 就是未确认数据的上限，
        // 100ms RTT 下下载方向会被限到约 20MB/s；放大到 8MB 才能让 SFTP 流水线
        // 跑满链路。窗口只是流控计数器，实际内存随在途数据增长，空闲通道不会预分配。
        window_size: 8 * 1024 * 1024,
        ..Config::default()
    };
    if keepalive_secs < 0 {
        config.keepalive_interval = Some(Duration::from_secs(FOREVER_KEEPALIVE_SECS));
        // 0 = 不因心跳无回应而断开（russh 语义：连续 keepalive_max 次无回应才断开）
        config.keepalive_max = 0;
    } else if keepalive_secs > 0 {
        config.keepalive_interval = Some(Duration::from_secs(keepalive_secs as u64));
    }
    config
}

/// 文件穿梭的临时 SFTP 连接：只完成 TCP + 认证，不开 PTY、不登记会话、不推 session-ended。
///
/// 与 `connect_and_run` 共用 Config/SshHandler/认证逻辑，但返回的 Handle 仅用于开 SFTP
/// channel。russh 的 `client::connect` 内部已 spawn `session.run`，拿到 Handle 即可直接使用；
/// 调用方把 Handle 登记到 `SessionRegistry::ssh_handles`，用完由 `sftp_release` 摘除并 drop。
///
/// # 参数
/// - `params`：由 SFTP 端点构造（cols/rows/cwd 对无 PTY 连接无意义）。
///
/// # 返回
/// 底层 russh Handle 的 Arc（便宜的引用计数 clone，可被多处持有）。
pub(crate) async fn connect_sftp_endpoint(
    app: &AppHandle,
    params: &SshConnectParams,
) -> Result<Arc<client::Handle<SshHandler>>, String> {
    let config = Arc::new(client_config(app));
    let handler = SshHandler {
        host: params.host.clone(),
        port: params.port,
        app: app.clone(),
        known: Arc::new(std::sync::Mutex::new(load_known_hosts(app))),
        x11: params.x11.clone(),
    };
    let mut session = client::connect(config, (params.host.as_str(), params.port), handler)
        .await
        .map_err(|e| format!("ssh 连接失败: {e}"))?;
    let auth = authenticate(&mut session, params, app).await?;
    if !auth.success() {
        return Err("ssh 认证失败：凭证错误或认证方式不支持".into());
    }
    Ok(Arc::new(session))
}

/// 发给前端的 root 预警事件载荷。
#[derive(serde::Serialize, Clone)]
struct RootAlert {
    session_id: String,
    is_root: bool,
}

/// 连接失败原因载荷：前端在断开遮罩上原样展示。
/// 以前失败只写日志，界面只剩「正在连接」和冻结画面，用户无法判断是网络、认证还是 PTY 环节出错。
#[derive(serde::Serialize, Clone)]
struct SshConnectError {
    session_id: String,
    message: String,
}

/// 登录身份探测：在同一 SSH 连接上开独立 exec channel 执行只读 `id -u`。
///
/// 仅在建立连接时执行一次；exec channel 以 sshd 登录用户身份运行，反映的是「登录身份」，
/// 不能反映会话内 su/sudo 后的当前身份（那由 shell 钩子的 OSC 上报覆盖）。
/// 命令输出异常 / 通道失败时返回 None，由调用方回退到用户名判断。
async fn probe_login_uid(session: &client::Handle<SshHandler>) -> Option<u32> {
    let mut chan = session.channel_open_session().await.ok()?;
    chan.exec(true, "id -u").await.ok()?;
    let mut out = String::new();
    loop {
        match chan.wait().await {
            Some(russh::ChannelMsg::Data { data }) => {
                if let Ok(s) = std::str::from_utf8(&data) {
                    out.push_str(s);
                }
                // id -u 输出仅几字节，超长视为异常直接放弃
                if out.len() > 16 {
                    return None;
                }
            }
            Some(russh::ChannelMsg::Close | russh::ChannelMsg::Eof) | None => break,
            _ => {}
        }
    }
    out.trim().parse().ok()
}

/// root 钩子回显过滤器：剔除注入命令被远端 PTY / readline 回显出来的原文。
///
/// 钩子经交互 shell 的 stdin 注入，远端 line discipline（shell 就绪前）与 bash readline
/// （提示符处）都会把命令原文回显，连接瞬间刷出一大段脚本文本。注入串固定且较长
/// （约 290 字节），正常输出几乎不可能完整包含，故用跨包字节状态机精确匹配并剔除。
/// 不在远端用 `stty -echo` 抑制：连接若在关/开之间中断会永久丢回显；这里纯客户端过滤，
/// 失败只退化成显示原文、不影响会话。最多剔除 MAX_ECHOES 次后直通，避免误伤后续输出。
///
/// readline 回显超过终端列宽的长行时，会在折行处插入 `\r` 并把该行最后一个字符在
/// 新行重印一次（捕获字节形如 `...printf\rf ... fi\ri\r\n`）。匹配期间把这对折行噪声
/// 跳过、但不推进匹配进度；原始字节留在 `pending` 里，失配时原样补回，避免误吞正文。
struct HookEchoFilter {
    /// 待匹配的回显原文（注入串去掉结尾 `\r`：回显时它被转换成 `\r\n`）。
    target: &'static [u8],
    /// 当前已连续匹配的字节数（0 表示未进入匹配）。
    matched: usize,
    /// 当前候选回显已消费的原始字节（含 `\r` 折行噪声与重印字符），失配时整体补回。
    pending: Vec<u8>,
    /// 匹配期间刚吞掉一个作为折行噪声的 `\r`，下一个字节可能是被重印的末字符。
    after_cr: bool,
    /// 完整命中后吞掉行尾 `\r`/`\n`，避免留下空行。
    swallow_eol: bool,
    /// 完整命中后最近吞掉的是 `\r`：行尾折行可能紧跟一个重印的 target 末字符。
    after_match_cr: bool,
    /// 完整命中后是否已吞掉收尾折行残留的重印字符（只吞一次）。
    dup_swallowed: bool,
    /// 剩余可剔除次数，用尽后直通。
    remaining: usize,
    /// 匹配窗口截止时刻：回显在注入后极短时间内到达，过期后一律直通。
    ///
    /// 必须有这个窗口：`target` 以空格开头（注入串首个字节就是空格），过滤器会把
    /// 「末尾的空格」当成潜在回显缓冲起来，等下一字节到达才原样吐出。用户敲空格时
    /// 远端只回显一个空格、之后终端空闲，这个空格被无限期挂起，进不了终端状态——
    /// 光标不前进（空格本身不可见，表现为「按了空格光标没动」），此时幽灵提示与
    /// 画布光标会分列两格。窗口过后不再匹配，用户输入的空格照常显示。
    until: Instant,
}

impl HookEchoFilter {
    /// 注入串通常回显两次（line discipline 一次、readline 一次），留一倍余量。
    const MAX_ECHOES: usize = 4;
    /// 匹配窗口：钩子在连接后约 120ms 注入，回显紧随其后；3s 足够覆盖慢链路，
    /// 又远短于用户开始输入的时间。
    const WINDOW: Duration = Duration::from_secs(3);

    fn new() -> Self {
        Self {
            target: ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes(),
            matched: 0,
            pending: Vec::with_capacity(ROOT_HOOK_CMD.len() + 64),
            after_cr: false,
            swallow_eol: false,
            after_match_cr: false,
            dup_swallowed: false,
            remaining: Self::MAX_ECHOES,
            until: Instant::now() + Self::WINDOW,
        }
    }

    /// 完整命中一段回显：丢弃缓冲的原始回显，转入行尾吞噬态。
    fn complete_echo(&mut self) {
        self.pending.clear();
        self.matched = 0;
        self.after_cr = false;
        self.swallow_eol = true;
        self.after_match_cr = false;
        self.dup_swallowed = false;
        self.remaining -= 1;
    }

    /// 喂入一段远端输出，返回剔除回显后的字节；跨包保持匹配状态。
    fn feed(&mut self, chunk: &[u8]) -> Vec<u8> {
        // 窗口过期：把可能滞留的前缀原样吐出（过滤失败只退化成显示原文），此后全部直通。
        // 不做这一步的话，空闲时最后到达的那个空格会永远卡在过滤器里。
        if Instant::now() >= self.until {
            let mut out = Vec::with_capacity(chunk.len() + self.pending.len());
            out.extend_from_slice(&self.pending);
            self.pending.clear();
            self.matched = 0;
            self.after_cr = false;
            self.swallow_eol = false;
            self.after_match_cr = false;
            self.dup_swallowed = false;
            self.remaining = 0;
            out.extend_from_slice(chunk);
            return out;
        }
        let mut out = Vec::with_capacity(chunk.len());
        let mut i = 0;
        while i < chunk.len() {
            let b = chunk[i];
            if self.swallow_eol {
                if b == b'\r' || b == b'\n' {
                    self.after_match_cr = b == b'\r';
                    i += 1;
                    continue;
                }
                // 收尾折行残留：末字符恰在列边界时回显形如 `<target>\r<末字符>\r\n`。
                if self.after_match_cr && !self.dup_swallowed && Some(&b) == self.target.last() {
                    self.after_match_cr = false;
                    self.dup_swallowed = true;
                    i += 1;
                    continue;
                }
                self.swallow_eol = false;
                self.after_match_cr = false;
                self.dup_swallowed = false;
            }
            // 次数用尽：剩余字节直通（行尾已在上面吞掉）。
            if self.remaining == 0 {
                out.extend_from_slice(&chunk[i..]);
                break;
            }
            if self.matched > 0 {
                // readline 折行噪声：`\r` 后重印该行最后一个字符。两者都不推进匹配，
                // 但记入 pending；若后续失配，会把原始字节顺序完整补回。
                if b == b'\r' {
                    self.pending.push(b);
                    self.after_cr = true;
                    i += 1;
                    continue;
                }
                if self.after_cr {
                    self.after_cr = false;
                    if b == self.target[self.matched - 1] {
                        self.pending.push(b);
                        i += 1;
                        continue;
                    }
                }
                if b == self.target[self.matched] {
                    self.pending.push(b);
                    self.matched += 1;
                    i += 1;
                    if self.matched == self.target.len() {
                        self.complete_echo();
                    }
                    continue;
                }
                // 失配：之前缓冲的前缀并非回显，原样补回，再重新判定当前字节。
                out.extend_from_slice(&self.pending);
                self.pending.clear();
                self.matched = 0;
                self.after_cr = false;
            }
            if b == self.target[0] {
                self.pending.push(b);
                self.matched = 1;
            } else {
                out.push(b);
            }
            i += 1;
        }
        out
    }
}

/// 增量扫描 OSC 序列 `ESC ] 777 ; R|U BEL` 的零分配字节状态机。
///
/// shell 钩子在每个提示符前输出 `R`（uid=0）或 `U`（非 0）；逐字节推进、跨包保持状态，
/// 因此一个 OSC 序列被拆到两个 PTY 包里也能识别。只用一个 u8 状态字段，无堆分配、无 clone，
/// 可安全放在 SSH 会话的 16ms 攒包循环里。
#[derive(Default)]
struct OscScanner {
    /// 0=等 ESC；1..=4=依次匹配 `]777`；5=等 `;`；6=等 R/U；7=等 BEL
    state: u8,
    /// 状态 6 暂存的判定：R→true（root），U→false
    pending: bool,
}

impl OscScanner {
    fn new() -> Self {
        Self::default()
    }

    /// 喂入一段输出字节；返回本段中**最后一条**完整 root 上报（无则 None）。
    /// 逐字节推进、跨包保持状态，因此 OSC 序列被拆到两个 PTY 包也能识别；
    /// 一段里含多条时取最后一条（最新状态优先）。全程零分配、无 clone。
    fn feed(&mut self, bytes: &[u8]) -> Option<bool> {
        let mut found = None;
        for &b in bytes {
            match self.state {
                0 => {
                    if b == 0x1b {
                        self.state = 1;
                    }
                }
                1..=4 => {
                    // 依次匹配 `]` `7` `7` `7`（state 1..=4 对应索引 0..=3）
                    const TAIL: &[u8; 4] = b"]777";
                    if b == TAIL[(self.state - 1) as usize] {
                        self.state += 1;
                    } else if b == 0x1b {
                        // 中途遇到新的 ESC：从新序列重新开始（兼容半截序列后紧跟新序列）
                        self.state = 1;
                    } else {
                        self.state = 0;
                    }
                }
                5 => {
                    if b == b';' {
                        self.state = 6;
                    } else if b == 0x1b {
                        self.state = 1;
                    } else {
                        self.state = 0;
                    }
                }
                6 => match b {
                    b'R' => {
                        self.pending = true;
                        self.state = 7;
                    }
                    b'U' => {
                        self.pending = false;
                        self.state = 7;
                    }
                    0x1b => self.state = 1,
                    _ => self.state = 0,
                },
                7 => {
                    if b == 0x07 {
                        // BEL：序列完整，记录判定并复位，继续扫描本包剩余字节
                        self.state = 0;
                        found = Some(self.pending);
                    } else if b == 0x1b {
                        self.state = 1;
                    } else {
                        self.state = 0;
                    }
                }
                _ => self.state = 0,
            }
        }
        found
    }
}

/// 完成 TCP 连接 → 密码认证 → 开 shell 通道 → 启动读/写/攒包 task。
// 参数较多但拆 builder 反而更糟（CODING_STANDARD §17 明确允许 too_many_arguments）。
#[allow(clippy::too_many_arguments)]
async fn connect_and_run(
    app: &AppHandle,
    session_id: &str,
    params: &SshConnectParams,
    term_state: Arc<std::sync::Mutex<TermState>>,
    input_rx: Receiver<Vec<u8>>,
    interrupt_rx: Receiver<()>,
    resize_rx: Receiver<(u16, u16)>,
    scroll_rx: Receiver<ScrollRequest>,
    mut close_rx: Receiver<()>,
) -> Result<(), String> {
    // 用户可能在 TCP/认证完成前就关掉 tab；关闭信号平时由 ssh_session_task 消费，
    // 连接阶段无人接收，这里主动检查，避免稍后 register_session 复活一个已取消的幽灵会话。
    if close_rx.try_recv().is_ok() {
        return Err("ssh 会话在连接建立前已关闭".into());
    }
    // 与临时 SFTP 连接共用同一套配置：保活间隔来自设置页，防止空闲会话被服务器/NAT 回收
    let config = Arc::new(client_config(app));
    let handler = SshHandler {
        host: params.host.clone(),
        port: params.port,
        app: app.clone(),
        known: Arc::new(std::sync::Mutex::new(load_known_hosts(app))),
        x11: params.x11.clone(),
    };
    // TCP + 密钥交换阶段：服务器丢包或不响应 SSH banner 时 await 不会自行结束，必须设上限
    let mut session = tokio::time::timeout(
        TCP_TIMEOUT,
        client::connect(config, (params.host.as_str(), params.port), handler),
    )
    .await
    .map_err(|_| {
        format!(
            "ssh 连接超时（{} 秒）：{}:{} 无响应，请检查地址、端口与防火墙",
            TCP_TIMEOUT.as_secs(),
            params.host,
            params.port
        )
    })?
    .map_err(|e| format!("ssh 连接失败: {e}"))?;

    // 认证阶段：部分服务器（如仅允许 keyboard-interactive / 二次验证）会让密码方法长时间无回应
    let auth = tokio::time::timeout(AUTH_TIMEOUT, authenticate(&mut session, params, app))
        .await
        .map_err(|_| {
            format!(
                "ssh 认证超时（{} 秒）：服务器未完成认证，可能只接受 keyboard-interactive 或二次验证",
                AUTH_TIMEOUT.as_secs()
            )
        })??;
    if !auth.success() {
        return Err("ssh 认证失败：凭证错误或认证方式不支持".into());
    }
    if close_rx.try_recv().is_ok() {
        return Err("ssh 会话在认证完成后已关闭".into());
    }

    // root 预警：仅在开关开启时探测登录身份。以 exec `id -u` 为准（用户名可能是别名），
    // 探测失败回退到「用户名 root」。关闭时 initial_root 恒为 false，且后续不注入钩子、不解析 OSC。
    let warn_root = app.state::<crate::config::ConfigState>().warn_root();
    let initial_root = if warn_root {
        // 探测失败或超时都退回用户名判断：这是附加能力，不能拖住连接主流程
        match tokio::time::timeout(PROBE_TIMEOUT, probe_login_uid(&session)).await {
            Ok(Some(uid)) => uid == 0,
            _ => params.user == "root",
        }
    } else {
        false
    };

    let channel = tokio::time::timeout(CHANNEL_TIMEOUT, session.channel_open_session())
        .await
        .map_err(|_| format!("ssh 打开通道超时（{} 秒）", CHANNEL_TIMEOUT.as_secs()))?
        .map_err(|e| format!("ssh 打开通道失败: {e}"))?;

    // X11 转发：发 x11-req 前先确保本地 X Server 就绪（复用已有实例或拉起本机 VcXsrv）。
    // 就绪失败仅记日志并把本次 X11 降级为不可用，不阻断 SSH shell 连接。
    if let Some(cfg) = &params.x11 {
        let mgr = app.state::<XServerManager>();
        if let Err(e) = mgr.ensure_ready(app, &cfg.server_addr).await {
            log::warn!("ssh X11: 本地 X Server 未就绪，本次不启用转发: {e}");
        }
    }

    // X11 转发：在 session channel 上发 x11-req，告知远端 sshd 后续可反向打开 x11 channel。
    // 单连接=false（允许远端为多个 GUI 程序开多条 x11 channel）；cookie 绝不打印到日志。
    if let Some(cfg) = &params.x11 {
        if let Err(e) = channel
            .request_x11(
                true,
                false,
                cfg.auth_protocol.as_str(),
                cfg.cookie.as_str(),
                cfg.screen,
            )
            .await
        {
            log::warn!("ssh X11 x11-req 请求失败（会话仍可用，X11 转发不可用）: {e}");
        } else {
            log::info!("ssh X11 转发已请求（screen {}）", cfg.screen);
        }
    }

    // 申请 PTY / 启动 shell 都要等远端 reply；服务器不回应时同样会永久挂起
    tokio::time::timeout(
        CHANNEL_TIMEOUT,
        channel.request_pty(
            true,
            "xterm-256color",
            params.cols as u32,
            params.rows as u32,
            0,
            0,
            &[],
        ),
    )
    .await
    .map_err(|_| format!("ssh 申请 PTY 超时（{} 秒）", CHANNEL_TIMEOUT.as_secs()))?
    .map_err(|e| format!("ssh 申请 PTY 失败: {e}"))?;
    tokio::time::timeout(CHANNEL_TIMEOUT, channel.request_shell(true))
        .await
        .map_err(|_| format!("ssh 启动 shell 超时（{} 秒）", CHANNEL_TIMEOUT.as_secs()))?
        .map_err(|e| format!("ssh 启动 shell 失败: {e}"))?;

    // 远端起始目录：显式 cwd（文件面板「在新标签打开」）优先，其次主机默认进入路径。
    // 用短延时等 shell 完成初始化再写 stdin，否则部分 shell 会丢弃启动瞬间的输入；
    // 命令由 build_startup_cd_command 做单引号转义与 `~` 展开，防注入到远端 shell。
    let (startup_dir, warn_on_failure) = match params.cwd.as_deref() {
        Some(dir) => (Some(dir), false),
        None => (params.default_path.as_deref(), true),
    };
    if let Some(dir) = startup_dir {
        if let Some(cmd) = build_startup_cd_command(dir, warn_on_failure) {
            tokio::time::sleep(Duration::from_millis(120)).await;
            if let Err(e) = channel.data_bytes(cmd).await {
                log::warn!("ssh 初始 cd 失败（会话仍可用）: {e}");
            }
        } else {
            log::warn!("ssh 初始目录含非法字符，跳过 cd");
        }
    }

    // root 预警钩子：shell 就绪后注册「每次出提示符前上报当前 uid」的 OSC 序列。
    // 仅 bash（PROMPT_COMMAND）/ zsh（precmd_functions）生效，POSIX sh 无钩子则退化为仅登录身份判定。
    // 已知边界：su - / sudo -i 重置环境会丢失钩子，exec channel 又永远以登录身份运行，
    // 故这类切换不会被感知；plain su / exit 退回普通用户可被钩子捕捉。该信号可被用户伪造，
    // 仅作 UI 预警、非安全边界。注入串固定无外部输入，不引入命令注入面；失败只 warn 不阻断连接。
    if warn_root {
        // 复用 cd 注入的就绪延时语义；即便无 cwd 也单独等待，确保 shell 已完成初始化
        tokio::time::sleep(Duration::from_millis(120)).await;
        if let Err(e) = channel.data_bytes(ROOT_HOOK_CMD.as_bytes()).await {
            log::warn!("ssh root 预警: 注入 shell 钩子失败（会话仍可用）: {e}");
        }
    }

    // shell 就绪后最后确认一次：期间用户关了 tab 就不登记会话，避免幽灵连接
    if close_rx.try_recv().is_ok() {
        return Err("ssh 会话在 shell 就绪前已关闭".into());
    }

    // 连接成功：登记会话（host status → connected）
    let mgr = app.state::<crate::session::SessionManager>();
    mgr.register_session(&params.host_id, session_id, &params.display_name);

    // 暴露底层 russh Handle，供 SFTP / 资源监控在同一连接开额外 channel，
    // 不影响当前交互式 PTY 会话（russh 多 channel 是标准能力）。Arc 共享底层连接。
    let registry = app.state::<crate::session::SessionRegistry>();
    let handle = Arc::new(session);
    registry.attach_ssh_handle(session_id, Arc::clone(&handle));

    ssh_session_task(
        app.clone(),
        session_id.to_string(),
        params.host_id.clone(),
        initial_root,
        warn_root,
        handle,
        channel,
        term_state,
        input_rx,
        interrupt_rx,
        resize_rx,
        scroll_rx,
        close_rx,
    )
    .await;
    Ok(())
}

/// SSH 会话主循环：单 task 合并「读远端输出」「写本地输入」「攒包推送」「关闭」。
///
/// 读与写共用同一 russh Channel（split 为 read/write 半端：读用 `wait`、写用 `data`/`window_change`，互不冲突）。
/// select! 五路：关闭信号 / 键盘输入 / resize / 16ms tick / 远端数据；任意一路结束即退出。
///
/// 同时维护 root 预警状态：登录身份作为初值，shell 钩子的 OSC 上报为更权威的当前身份，
/// 仅在状态翻转时 emit `root-alert`，避免每个提示符都推 IPC。
// 参数较多但拆 builder 反而更糟（CODING_STANDARD §17 明确允许 too_many_arguments）
#[allow(clippy::too_many_arguments)]
async fn ssh_session_task(
    app: AppHandle,
    session_id: String,
    host_id: String,
    initial_root: bool,
    warn_root: bool,
    _session: Arc<client::Handle<SshHandler>>,
    channel: russh::Channel<russh::client::Msg>,
    term_state: Arc<std::sync::Mutex<TermState>>,
    mut input_rx: Receiver<Vec<u8>>,
    mut interrupt_rx: Receiver<()>,
    mut resize_rx: Receiver<(u16, u16)>,
    mut scroll_rx: Receiver<ScrollRequest>,
    mut close_rx: Receiver<()>,
) {
    // split 为读/写半端：读端 wait() 需 &mut，写端 data/window_change 只需 &self
    let (mut read_half, write_half) = channel.split();

    let pty_out = DropOldQueue::new(CHANNEL_CAP);
    let mut ticker = tokio::time::interval(Duration::from_millis(FLUSH_INTERVAL_MS));
    // 待应用的 resize：resize_rx 分支只发 window_change + 记录尺寸，真正的 st.resize 推迟到
    // tick 内 drain 旧尺寸字节之后，与本地会话同构（DEF-07）
    let mut pending_resize: Option<(u16, u16)> = None;

    // root 预警状态：登录身份为初值，OSC 上报（若有）覆盖；仅翻转时 emit
    let mut osc_scanner = OscScanner::new();
    // 仅注入过钩子的会话才可能有回显；未启用预警时不做逐字节扫描。
    let mut echo_filter = warn_root.then(HookEchoFilter::new);
    let mut current_root = initial_root;
    let mut last_emitted: Option<bool> = None;
    // 密码提示识别：规则在会话启动时读一次（设置页修改后对新开终端生效）；
    // 群发专用会话（bc_ 前缀）是分块执行容器，不参与密码提示交互。
    let prompt_matcher = crate::password_prompt::PromptMatcher::new(
        &app.state::<crate::config::ConfigState>()
            .password_prompt_rules(),
    );
    let detect_prompt = !session_id.starts_with("bc_");
    let mut prompt_line = String::new();
    let mut last_prompt: Option<String> = None;
    if initial_root {
        let _ = app.emit(
            "root-alert",
            RootAlert {
                session_id: session_id.clone(),
                is_root: true,
            },
        );
        last_emitted = Some(true);
    }

    loop {
        tokio::select! {
            biased;
            // 关闭信号（用户关 tab / kill_then_remove）：立即退出
            _ = close_rx.recv() => break,
            // 中断信号优先通道（DEF-63）：普通输入塞满 input_rx 时 Ctrl+C 仍能送达远端
            Some(()) = interrupt_rx.recv() => {
                if write_half
                    .data(std::io::Cursor::new([0x03u8]))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            // 键盘输入：即时写远端（不等 tick，回显延迟最低）；写失败 = 通道已断
            Some(bytes) = input_rx.recv() => {
                if write_half
                    .data(std::io::Cursor::new(bytes))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            // resize：本分支只通知远端 PTY 并登记尺寸，不重排本地 Term。
            // 本地 st.resize 推迟到 tick 内先 drain 旧尺寸字节之后——否则在途的旧尺寸输出
            // 会被按新尺寸 grid 解析，折行 / 光标错位（DEF-07，与本地会话铁律同构）。
            // 两端仍会一致：登记的尺寸在下一 tick 被应用，resize 内部置 dirty 触发快照推送。
            Some((cols, rows)) = resize_rx.recv() => {
                let _ = write_half.window_change(cols as u32, rows as u32, 0, 0).await;
                pending_resize = Some((cols, rows));
            }
            Some(req) = scroll_rx.recv() => {
                // 与本地会话同构：滚动请求按提交序逐个执行（DEF-05），不在此直接发事件，
                // scroll/scroll_to 置 dirty 后由 tick 统一推快照。
                let mut st = term_state.lock().expect("term state poisoned");
                match req {
                    ScrollRequest::Delta(d) => st.scroll(d),
                    ScrollRequest::To(off) => st.scroll_to(off),
                }
            }
            // 16ms tick：排空远端输出 → Term → 攒包推快照
            _ = ticker.tick() => {
                // root 预警扫描 + 钩子回显剔除：resize 前后两批 drain 共用，身份上报保持一致。
                let mut prepare = |bytes: Vec<u8>| {
                    if let Some(is_root) = osc_scanner.feed(&bytes) {
                        current_root = is_root;
                    }
                    match echo_filter.as_mut() {
                        Some(f) => f.feed(&bytes),
                        None => bytes,
                    }
                };
                let mut buffered: Vec<Vec<u8>> =
                    pty_out.drain().into_iter().map(&mut prepare).collect();
                let resize = pending_resize.take();
                if resize.is_some() {
                    // resize 前再排空一次：window_change 之后仍可能到达旧尺寸下产生的字节，
                    // 必须一并按旧尺寸解析，否则 resize 后会按新尺寸错位折行（DEF-07）。
                    buffered.extend(pty_out.drain().into_iter().map(&mut prepare));
                }
                let (snapshot, replies, scan_prompt) = {
                    let mut st = term_state.lock().expect("term state poisoned");
                    // 铁律（DEF-07）：先按旧尺寸解析所有已缓冲字节，再应用 resize。
                    // 与本地会话 term_task 的「drain → resize」同构，不再在 resize_rx 分支里抢先 resize。
                    let had_output = !buffered.is_empty();
                    apply_buffered_and_resize(&mut st, buffered, resize);
                    // 终端应答（DSR 光标位置报告等）写回远端，否则远端 readline 定位不到光标
                    let replies = st.take_pty_replies();
                    // 密码提示识别：只在本 tick 有输出时取一次光标行；alt-screen 跳过。
                    let scan_prompt = had_output && detect_prompt && !st.is_alt_screen();
                    if scan_prompt {
                        st.cursor_line_text_into(&mut prompt_line);
                    }
                    let snapshot = st.take_dirty().then(|| st.snapshot(&session_id));
                    (snapshot, replies, scan_prompt)
                };
                if !replies.is_empty() {
                    let _ = write_half.data(std::io::Cursor::new(replies)).await;
                }
                // 仅在命中状态或提示文本变化时推 IPC（与 root-alert 同策略）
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
                // root 状态翻转才 emit，避免每个提示符都推一次 IPC
                if last_emitted != Some(current_root) {
                    let _ = app.emit(
                        "root-alert",
                        RootAlert {
                            session_id: session_id.clone(),
                            is_root: current_root,
                        },
                    );
                    last_emitted = Some(current_root);
                }
                if let Some(snapshot) = snapshot {
                    let _ = app.emit("session-output", snapshot);
                }
            }
            // 远端数据：Data 入丢旧队列；Close/Eof/None → 退出
            msg = read_half.wait() => {
                match msg {
                    Some(russh::ChannelMsg::Data { data }) => {
                        // CryptoVec 转自有 Vec<u8> 存入丢旧队列（按包分配，非逐字符）
                        pty_out.push(data[..].to_vec());
                    }
                    Some(russh::ChannelMsg::Close | russh::ChannelMsg::Eof) | None => break,
                    _ => {}
                }
            }
        }
    }

    // 退出：远端断开或用户关闭 → 移出注册表 + 注销会话 + 按剩余会话数重算主机状态，
    // 并通知前端关闭对应 tab。不同步移出注册表会残留僵尸 handle（Term 常驻内存）；
    // 前端保留 tab 也只会得到无法输入/滚动的死视图，故按 id 幂等关闭。
    let registry = app.state::<crate::session::SessionRegistry>();
    let mgr = app.state::<crate::session::SessionManager>();
    registry.kill_then_remove(&session_id);
    registry.detach_ssh_handle(&session_id);
    mgr.unregister_session(&session_id);
    // 同主机其它会话仍在工作时保持 connected，只有会话归零才置 disconnected
    mgr.recompute_host_status(&host_id);
    let _ = app.emit("session-ended", session_id.clone());
    // 会话结束清掉前端残留的 root 预警状态（前端 session-ended 也会清理，这里双保险）
    if last_emitted == Some(true) {
        let _ = app.emit(
            "root-alert",
            RootAlert {
                session_id: session_id.clone(),
                is_root: false,
            },
        );
    }
    log::info!("ssh session ended: {session_id}");
}

#[cfg(test)]
mod tests {
    use super::{
        apply_buffered_and_resize, build_startup_cd_command, parse_x11_display, HookEchoFilter,
        OscScanner, ROOT_HOOK_CMD,
    };
    use crate::terminal::TermState;
    use std::time::Instant;

    /// root 上报 OSC 序列：ESC ] 777 ; R|U BEL
    fn osc(payload: u8) -> Vec<u8> {
        vec![0x1b, b']', b'7', b'7', b'7', b';', payload, 0x07]
    }

    /// DEF-07 AC2：已缓冲输出必须先按旧尺寸解析，再 resize；反序会改变历史行数。
    #[test]
    fn ssh_output_is_fed_before_resize() {
        let feed = b"a\r\nb\r\nc\r\n";
        // 正确顺序：旧尺寸 2 行下先 feed（3 行输出产生 1 行历史），再 resize 到 4 行
        let mut ordered = TermState::new_with_history(8, 2, 20);
        apply_buffered_and_resize(&mut ordered, vec![feed.to_vec()], Some((8, 4)));
        let ordered_history = ordered.snapshot("p").history_rows;

        // 反序对照：先 resize 再 feed，3 行输出直接落在新尺寸的可见区，不产生历史
        let mut reversed = TermState::new_with_history(8, 2, 20);
        reversed.resize(8, 4);
        reversed.feed_bytes(feed);
        let reversed_history = reversed.snapshot("p").history_rows;

        assert_eq!(ordered_history, 2, "旧尺寸下 3 行输出产生的历史应保留");
        assert_eq!(
            reversed_history, 0,
            "反序对照：3 行输出直接落在新尺寸可见区"
        );
        assert_ne!(
            ordered_history, reversed_history,
            "顺序影响结果，证明铁律必要"
        );
    }

    #[test]
    fn osc_scanner_single_packet() {
        let mut s = OscScanner::new();
        assert_eq!(s.feed(&osc(b'R')), Some(true), "R 应识别为 root");
        assert_eq!(s.feed(&osc(b'U')), Some(false), "U 应识别为非 root");
        // 状态复位后可继续识别
        assert_eq!(s.feed(&osc(b'R')), Some(true));
    }

    #[test]
    fn osc_scanner_split_across_packets() {
        let mut s = OscScanner::new();
        let full = osc(b'R');
        // 拆成两段：前半段未收齐，返回 None；后半段补齐后返回 Some(true)
        assert_eq!(s.feed(&full[..5]), None);
        assert_eq!(s.feed(&full[5..]), Some(true));
    }

    #[test]
    fn osc_scanner_ignores_noise_and_takes_last_in_packet() {
        let mut s = OscScanner::new();
        // 普通输出（含单独 ESC/半截序列）不应误报
        assert_eq!(s.feed(b"hello $ \x1b[32m world \x1b]777;R"), None);
        // 一段里两条上报：取最后一条（最新状态优先）
        let mut two = osc(b'R');
        two.extend_from_slice(&osc(b'U'));
        assert_eq!(s.feed(&two), Some(false));
    }

    #[test]
    fn x11_display_display_semantics() {
        // DISPLAY 语义：小编号按 6000 + n 换算，screen 解析
        assert_eq!(
            parse_x11_display("127.0.0.1:0.0").unwrap(),
            ("127.0.0.1:6000".to_string(), 0)
        );
        assert_eq!(
            parse_x11_display("localhost:1.2").unwrap(),
            ("localhost:6001".to_string(), 2)
        );
        // 空主机视为回环
        assert_eq!(
            parse_x11_display(":0").unwrap(),
            ("127.0.0.1:6000".to_string(), 0)
        );
    }

    #[test]
    fn x11_display_direct_port() {
        // 直写端口（>= 6000）原样使用
        assert_eq!(
            parse_x11_display("127.0.0.1:6010").unwrap(),
            ("127.0.0.1:6010".to_string(), 0)
        );
        // ::1 回环允许
        assert_eq!(
            parse_x11_display("::1:0").unwrap(),
            ("::1:6000".to_string(), 0)
        );
    }

    #[test]
    fn x11_display_rejects_remote_and_invalid() {
        // 安全：拒绝非回环主机（防止把本地 X 暴露到网络）
        assert!(parse_x11_display("192.168.1.10:0").is_err());
        assert!(parse_x11_display("example.com:0").is_err());
        // 格式 / 越界
        assert!(parse_x11_display("").is_err());
        assert!(parse_x11_display("127.0.0.1").is_err());
        assert!(parse_x11_display("127.0.0.1:abc").is_err());
        assert!(parse_x11_display("127.0.0.1:0.1.2").is_err());
        assert!(parse_x11_display("127.0.0.1:70000").is_err());
    }

    /// 注入串的单次回显（含行尾 CRLF）应被完整剔除，前后正常输出保留。
    #[test]
    fn hook_echo_filter_drops_single_echo() {
        let echo = ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes();
        let mut input = b"Last login: Sun Dec 13\n".to_vec();
        input.extend_from_slice(echo);
        input.extend_from_slice(b"\r\n");
        // 末尾提示符后的空格恰好等于 target 首字符，会被挂起等待下一字节；
        // 补一个换行冲刷，模拟真实 PTY 流持续有字节的场景。
        input.extend_from_slice(b"kermit@host:~$ \n");

        let out = HookEchoFilter::new().feed(&input);
        assert_eq!(out, b"Last login: Sun Dec 13\nkermit@host:~$ \n");
    }

    /// 回显被拆到多个 PTY 包时跨包保持状态，仍应剔除。
    #[test]
    fn hook_echo_filter_crosses_packets() {
        let echo = ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes();
        let cut = echo.len() / 2;
        let mut f = HookEchoFilter::new();
        let first = f.feed(&echo[..cut]);
        let second = f.feed(&echo[cut..]);
        assert!(first.is_empty() && second.is_empty(), "两半回显都应被吞掉");
    }

    /// 普通输出中的零散相同首字符不应被误删（失配时原样补回）。
    #[test]
    fn hook_echo_filter_keeps_non_echo_text() {
        let input = b"a normal prompt $ ls -l\r\nhello world\n";
        let out = HookEchoFilter::new().feed(input);
        assert_eq!(out, input);
    }

    /// 达到次数上限后直通，避免极端情况下持续误伤后续输出。
    #[test]
    fn hook_echo_filter_passthrough_after_limit() {
        let echo = ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes();
        let mut f = HookEchoFilter::new();
        for _ in 0..HookEchoFilter::MAX_ECHOES {
            let mut one = echo.to_vec();
            one.extend_from_slice(b"\r\n");
            assert!(f.feed(&one).is_empty());
        }
        let tail = b"late output\n";
        assert_eq!(f.feed(tail), tail, "次数用尽后应直通");
    }

    /// readline 在提示符后重显命令：提示符须保留，仅命令原文被剔除。
    #[test]
    fn hook_echo_filter_strips_echo_after_prompt() {
        let echo = ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes();
        let mut input = b"kermit@host:~$ ".to_vec();
        input.extend_from_slice(echo);
        input.extend_from_slice(b"\r\n");
        input.extend_from_slice(b"$ \n");

        let out = HookEchoFilter::new().feed(&input);
        assert_eq!(out, b"kermit@host:~$ $ \n", "只应删掉回显命令，提示符保留");
    }

    /// 模拟 readline 回显超宽长行：每行满 `per_line` 字节后输出 `\r` 并在新行重印末字符。
    fn readline_wrapped_echo(echo: &[u8], per_line: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for chunk in echo.chunks(per_line) {
            out.extend_from_slice(chunk);
            out.push(b'\r');
            out.push(*chunk.last().unwrap());
        }
        out.extend_from_slice(b"\r\n");
        out
    }

    /// readline 折行回显（列满插 `\r` 并重印末字符，含收尾折行重印）应完整剔除。
    #[test]
    fn hook_echo_filter_drops_readline_wrapped_echo() {
        let echo = ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes();
        let mut input = b"root@rhel:~# ".to_vec();
        input.extend_from_slice(&readline_wrapped_echo(echo, 37));
        input.extend_from_slice(b"root@rhel:~# \n");

        // 整包一次喂入
        let out = HookEchoFilter::new().feed(&input);
        assert_eq!(out, b"root@rhel:~# root@rhel:~# \n", "折行回显不应泄漏");

        // 拆成 5 字节小包跨包喂入，折行噪声与重复字符跨包也应剔除
        let mut f = HookEchoFilter::new();
        let mut streamed = Vec::new();
        for part in input.chunks(5) {
            streamed.extend_from_slice(&f.feed(part));
        }
        assert_eq!(streamed, b"root@rhel:~# root@rhel:~# \n");
    }

    /// 折行点落在连续相同字符（`;;`）中间：跳过重印字符后仍能匹配下一个同名目标字符。
    #[test]
    fn hook_echo_filter_readline_wrap_on_repeated_char() {
        let echo = ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes();
        let boundary = echo
            .windows(2)
            .position(|w| w == b";;")
            .expect("注入串应含连续分号")
            + 1;
        let mut input = b"$ ".to_vec();
        input.extend_from_slice(&readline_wrapped_echo(echo, boundary));
        input.extend_from_slice(b"$ \n");

        let out = HookEchoFilter::new().feed(&input);
        assert_eq!(out, b"$ $ \n", "连续同名字符处的折行重复应只吞一次");
    }

    /// 折行噪声后失配时必须把此前缓冲的 `\r` 与重印字符原样补回，不得误吞正文。
    #[test]
    fn hook_echo_filter_restores_wrap_noise_on_mismatch() {
        let echo = ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes();
        let mut broken = echo[..20].to_vec();
        broken.push(b'\r');
        broken.push(echo[19]);
        broken.push(b'X');
        let out = HookEchoFilter::new().feed(&broken);
        assert_eq!(out, broken, "失配应原样回放候选前缀与折行噪声");
    }

    /// 回显被控制序列打断（readline 折叠长行）时不完整匹配，正常正文不得被误吞。
    #[test]
    fn hook_echo_filter_keeps_broken_echo_text() {
        let echo = ROOT_HOOK_CMD.trim_end_matches('\r').as_bytes();
        let mut f = HookEchoFilter::new();
        // 只喂前半段 + 一个被打断的字符：失配后应把缓存前缀原样吐回
        let mut broken = echo[..20].to_vec();
        broken.push(b'X');
        let out = f.feed(&broken);
        assert_eq!(out, broken, "不完整回显应原样保留，不误删正文");
    }

    /// 窗口过期后末尾空格必须直通：用户敲空格时远端只回显一个空格、终端随即空闲，
    /// 若仍按「潜在回显」挂起，这个空格永远到不了终端状态 → 光标不前进。
    #[test]
    fn hook_echo_filter_passes_trailing_space_after_window() {
        let mut f = HookEchoFilter::new();
        f.until = Instant::now(); // 窗口已过期（注入回显早已过去）
        let line = b"kermit@host:~$ cd ";
        assert_eq!(f.feed(line), line, "窗口过期后空格应原样下发");
        assert_eq!(f.feed(b" "), b" ", "后续空格同样不得被挂起");
    }

    /// 过期瞬间仍有滞留前缀（回显还没到）：把它原样补回输出，不静默丢字节。
    #[test]
    fn hook_echo_filter_flushes_pending_on_expiry() {
        let mut f = HookEchoFilter::new();
        // 空格等于 target 首字符：窗口内先挂起，等下一字节判定
        assert!(f.feed(b" ").is_empty(), "窗口内应挂起待判定");
        f.until = Instant::now();
        assert_eq!(f.feed(b"ok"), b" ok", "过期后补回滞留前缀并直通");
    }

    /// 默认进入路径：绝对路径、空格、`~` 展开与危险字符转义（AC2 / AC6）。
    #[test]
    fn startup_cd_command_escapes_and_expands_tilde() {
        let cmd =
            String::from_utf8(build_startup_cd_command("/data/my app", true).unwrap()).unwrap();
        assert!(cmd.starts_with(" cd -- '/data/my app' 2>/dev/null || printf '%s\\r\\n' "));
        assert!(cmd.ends_with(" >&2\r"));
        assert!(cmd.contains("[MyTermBuddy] cannot enter default path: /data/my app"));

        let tilde =
            String::from_utf8(build_startup_cd_command("~/projects", false).unwrap()).unwrap();
        assert_eq!(tilde, "cd -- \"$HOME\"/'projects'\r");
        assert_eq!(
            String::from_utf8(build_startup_cd_command("~", false).unwrap()).unwrap(),
            "cd -- \"$HOME\"\r"
        );

        // 含单引号、分号、$()、反引号的路径全部落在单引号内，不产生命令拼接
        let dangerous = "/tmp/a'; rm -rf / # $(id) `id`";
        let escaped =
            String::from_utf8(build_startup_cd_command(dangerous, false).unwrap()).unwrap();
        assert_eq!(
            escaped,
            format!("cd -- '{}'\r", dangerous.replace('\'', "'\\''"))
        );

        // 控制字符 / 空串 / 超长路径一律拒绝
        assert!(build_startup_cd_command("", true).is_none());
        assert!(build_startup_cd_command("/data\nrm -rf /", true).is_none());
        assert!(build_startup_cd_command("/data\rm -rf /", true).is_none());
        assert!(build_startup_cd_command(&"x".repeat(4097), true).is_none());
    }
}
