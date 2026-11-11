//! terminal —— alacritty_terminal::Term 封装 + grid → 游程编码快照
//!
//! Renderer 与 Source 解耦（架构铁律第 9 条）：`build_snapshot` 只从 Term 生成
//! 快照，不关心数据来自 PTY 还是 SSH。快照按「连续同色 cell 合并」游程编码，
//! 与前端 TerminalCanvas 的连续同色分块绘制对齐，一行 100 cell 从 200 次
//! Canvas API 调用降到 ≤6 次。
//!
//! 颜色编码（u32 约定，前端持有调色板负责最终颜色，渲染层职责归前端）：
//! - 0 = 默认前景，1 = 默认背景
//! - 2..=257 = ANSI 256 色调色板索引（2+idx；Named 16 色与 Indexed 0-15 天然重合）
//! - >= 0xFF000000 = 真彩 RGB（0xFFRRGGBB）
//!
//! flags（u8 位标记，与 alacritty Flags 位序无关）：bit0=bold, bit1=italic, bit2=dim

pub mod keys;

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

/// 回看历史上限（仅测试默认值）：生产环境由 config.scrollbackLines 传入，
/// 见 `TermState::new_with_history`
#[cfg(test)]
const SCROLLBACK_LINES: usize = 10_000;

/// 收集 alacritty 需要**写回 PTY** 的应答字节（DSR 光标位置报告 `ESC[行;列R`、
/// 主/次设备属性等）。
///
/// `VoidListener` 的 `send_event` 是空实现，这些应答会被静默丢弃：Git Bash 的
/// readline 在换行 / 重绘 / 窗口尺寸变化后会发 `ESC[6n` 查询光标位置，等不到
/// `\x1b[行;列R` 就只能按猜测重绘提示符——这是「光标随机落在倒数第 2/4/5 行」
/// 的根因之一。这里把应答攒进共享队列，`term_task` 每 tick 取走并写入 PTY。
#[derive(Clone, Default)]
pub struct PtyReplies(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl EventListener for PtyReplies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            self.0
                .lock()
                .expect("pty replies poisoned")
                .extend_from_slice(text.as_bytes());
        }
    }
}

impl PtyReplies {
    /// 取走并清空本 tick 累积的应答字节（零拷贝移交）。
    pub fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().expect("pty replies poisoned"))
    }
}

/// 帧归一化的字节预算（护栏）：窗口内最多检查这么多字节，
/// 之后无条件关闭，避免异常 PTY 长期不输出内容导致会话中途被干预。
const STARTUP_STRIP_BUDGET: usize = 4096;

/// ConPTY 清屏重绘信号 `ESC[3J`（ED 3，清 scrollback）。
///
/// 真实探针实测：CMD `cls`、Git Bash `clear`、PowerShell `cls` 的重绘帧都带它，
/// 而三种 shell 的启动帧都不带；用户程序里也极少主动发 ED 3。因此用它作为
/// 「重新激活归一化窗口」的可靠触发点，不与启动阶段混淆。
const CONPTY_REDRAW_SIGNAL: &[u8] = b"\x1b[3J";

/// 本包是否为 ConPTY 清屏重绘帧（零分配迭代，不复制字节）。
///
/// 双条件：含 `ESC[3J`，且同包含至少 8 组 `ESC[K\r\n` 逐行刷屏。
/// 探针实测 CMD `cls` / Git Bash `clear` / PowerShell `cls` 的重绘帧都满足，
/// 而启动帧、普通命令输出都不满足——用双条件避免误伤用户程序里的 ED 3。
fn is_conpty_redraw(bytes: &[u8]) -> bool {
    let has_ed3 = bytes
        .windows(CONPTY_REDRAW_SIGNAL.len())
        .any(|w| w == CONPTY_REDRAW_SIGNAL);
    if !has_ed3 {
        return false;
    }
    const WIPE_LINE: &[u8] = b"\x1b[K\r\n";
    let mut count = 0usize;
    for w in bytes.windows(WIPE_LINE.len()) {
        if w == WIPE_LINE {
            count += 1;
            if count >= 8 {
                return true;
            }
        }
    }
    false
}

/// 是否为「清屏重绘帧」（用于主动清 scrollback 的兜底，不参与启动窗口归一化）。
///
/// 与 `is_conpty_redraw` 的区别：这里不要求 `ESC[3J`。部分 TERM / `clear` 变体
/// （`clear -x`、`tput clear`、不带 E3 能力的远端）只发 `ESC[2J` + 逐行刷屏，
/// alacritty 的 ED2 只把可见区滚进历史，旧内容会原样保留；而即使带 ED3，
/// 同包内 24 组 `\e[K\r\n` 又会在历史清空后重新滚出一屏空白历史。
/// 因此识别到「ED2/ED3 + ≥8 组逐行刷屏」的帧后，在包末统一清一次历史。
/// 条件足够特异（普通输出与单独 ED2 都不会命中），不改变标准 ED2 语义。
fn is_clear_redraw(bytes: &[u8]) -> bool {
    const WIPE_LINE: &[u8] = b"\x1b[K\r\n";
    let mut wipes = 0usize;
    for w in bytes.windows(WIPE_LINE.len()) {
        if w == WIPE_LINE {
            wipes += 1;
            if wipes >= 8 {
                break;
            }
        }
    }
    if wipes < 8 {
        return false;
    }
    bytes
        .windows(4)
        .any(|w| w == b"\x1b[2J" || w == b"\x1b[3J")
}

/// 找出本包中所有「Git Bash 提示符前导换行」`ESC[<SGR>m\r\n` 里 `\n` 的下标（定长数组，零分配）。
///
/// 真实探针（`bash --login -i`，117×42）：启动提示符帧、空回车后的整屏重绘帧、新提示符帧
/// 都以 `ESC[32m\r\n` 开头；整屏重绘帧会为屏上**每个**历史提示符各发一次该前导换行。
/// 即 ConPTY 给每个提示符上方都留 1 行空白，这才是「回车后整体往下串一行」的来源。
/// SGR 必须带参数（`ESC[m\r\n` 是 PS1 自身的分行，不能吞）；CMD/PowerShell/清屏帧、
/// 普通彩色输出都不含此形态。
fn prompt_leading_lf_positions(bytes: &[u8], out: &mut [usize; 16]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i + 4 < bytes.len() && n < out.len() {
        if bytes[i] == 0x1b && bytes[i + 1] == b'[' {
            let mut j = i + 2;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b';') {
                j += 1;
            }
            if j > i + 2
                && j < bytes.len()
                && bytes[j] == b'm'
                && j + 2 < bytes.len()
                && bytes[j + 1] == b'\r'
                && bytes[j + 2] == b'\n'
            {
                out[n] = j + 2;
                n += 1;
                i = j + 3;
                continue;
            }
        }
        i += 1;
    }
    n
}

/// 帧内是否有带行列参数的绝对定位 `ESC[<行>;<列>H/f`（区别于无参归位 `ESC[H`）。
/// 作为「ConPTY 提示符/重绘帧」的护栏：普通彩色日志不会同时带绝对定位。
fn has_param_cup(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i + 4 < bytes.len() {
        if bytes[i] == 0x1b && bytes[i + 1] == b'[' {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 2 && j < bytes.len() && bytes[j] == b';' {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k < bytes.len() && (bytes[k] == b'H' || bytes[k] == b'f') {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// 启动帧归一化窗口（仅本地 PTY 会话启用，SSH 会话不启用）。
///
/// 真实 ConPTY 探针（Windows 11 / portable-pty 0.8）实测启动字节流：
/// - Git Bash：`\e[?25l\e[?2004h\e[2J\e[m\e[32m` + `\r\n` + 提示符首行 + `\r\n$ ` +
///   `\e[3;3H`（末位用 CUP 绝对定位光标）…
/// - CMD：`…\e[K\r\nC:\Users\...>` + 若干 `\e[K\r\n` + `\e[2;22H` …
/// - PowerShell：`\e[?25l\e[2J\e[m\e[H` + 提示符（用 `\e[H` 归位，无第 2 行偏移）
///
/// 即 ConPTY 把提示符/光标放在第 2 行（真实前导 `\r\n`，或直接 `ESC[2;nH` 绝对定位），
/// 第 1 行因此留空。本窗口做两件事：
/// 1. 吞掉「光标仍在第 0 行、且第 0 行全空白」时的 `\n`（ConPTY 的前导换行）；
/// 2. 把后续 `ESC[<行>;<列>H/f` 的行号减去已吞掉的换行数（夹紧到 1），
///    保证光标与屏幕上实际内容仍对齐——ConPTY 的绝对定位坐标是按「没吞」算的。
///
/// 后者是光标错位的根因：只吞换行、不修正后续 CUP，光标就会比提示符低一行。
///
/// 第 0 行一出现真实内容（banner / 提示符），窗口收敛；但行偏移 `shift` 继续保留，
/// 直到下一次无参归位 `ESC[H` 让 ConPTY 与 grid 重新对齐才清零。带参 CUP **不清零**：
/// ConPTY 每次重绘/新提示符都按「没吞换行」的累计布局发送 CUP，必须一直减去自上次
/// 归位以来累计吞掉的换行数，否则每按一次回车屏幕就多一行空白。
///
/// 清屏（`cls` / `clear`）与 Git Bash 空回车后的整屏重绘都会再次发送前导换行，
/// 而启动窗口早已收敛：`is_conpty_redraw` 重新激活窗口处理清屏；提示符重绘帧则由
/// `prompt_leading_lf_positions` 逐帧识别并临时重激活（见 `feed_bytes`）。
/// 清屏重绘帧本身只做偏移修正、**不吞 `\n`**（逐行刷屏必须原样保留），
/// 清屏后的提示符帧才恢复正常吞换行与收敛。
struct StartupStrip {
    /// 窗口是否仍生效
    active: bool,
    /// 刚发生过 resize：下一个 `\e[H` 整屏重绘（如 resize 后 ConPTY 按新布局重绘 ls 列表）
    /// 由 ConPTY 自行正确重排，绝不可再套用累计 shift 改写其 CUP，否则光标被顶到倒数几行。
    /// 该帧处理完后若仍是以 `\e[H` 开头的重绘帧则保持，直到首个非重绘帧才清除。
    just_resized: bool,
    /// 窗口内已检查的字节数，超过 `STARTUP_STRIP_BUDGET` 强制关闭
    budget: usize,
    /// 是否启用了归一化（SSH 会话始终为 false，不参与重绘重激活）
    enabled: bool,
    /// 自最近一次 `ESC[H` 归位以来被吞掉的 `\n` 数：带参 CUP 行号需同步上移这么多行；
    /// 带参 CUP 本身不清零，只有无参归位重新对齐时清零
    shift: u16,
}

/// 找出本包中所有「绝对光标定位」CSI 的起始下标（定长数组，零分配）。
///
/// 匹配无参归位 `ESC[H`，以及 `ESC[<行>;<列>H` / `ESC[<行>;<列>f`。
/// 必须逐个处理而不能一次性替换：同一包内被吞掉的 `\n` 可能出现在 CUP 之前，
/// 行偏移量在处理到该 CUP 时才确定。实测启动帧单包最多 3 处，16 足够。
fn startup_abs_positions(bytes: &[u8], out: &mut [usize; 16]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i + 2 < bytes.len() && n < out.len() {
        if bytes[i] == 0x1b && bytes[i + 1] == b'[' {
            if bytes[i + 2] == b'H' {
                out[n] = i;
                n += 1;
                i += 3;
                continue;
            }
            // `ESC[<行>;<列>H|f`：行、列都必须显式给出数字（省略参数的不是本窗口目标）
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b';' {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k < bytes.len() && (bytes[k] == b'H' || bytes[k] == b'f') {
                    out[n] = i;
                    n += 1;
                    i = k + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    n
}

/// 解析 `ESC[<行>;<列>H|f`，返回 `(行, 列, 序列结束后下标)`。调用方已按形态确认。
fn parse_cup(bytes: &[u8], at: usize) -> (usize, usize, usize) {
    let mut i = at + 2;
    let mut row = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        row = row * 10 + (bytes[i] - b'0') as usize;
        i += 1;
    }
    i += 1; // 跳过 ';'
    let mut col = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        col = col * 10 + (bytes[i] - b'0') as usize;
        i += 1;
    }
    (row.max(1), col.max(1), i + 1) // +1 跳过 H/f
}

/// 把十进制数写入栈缓冲（用于合成归一化后的 CUP），返回写入长度；零堆分配。
fn write_dec(buf: &mut [u8], mut v: usize) -> usize {
    let mut tmp = [0u8; 20];
    let mut n = 0;
    if v == 0 {
        tmp[n] = b'0';
        n += 1;
    }
    while v > 0 {
        tmp[n] = b'0' + (v % 10) as u8;
        v /= 10;
        n += 1;
    }
    for (i, slot) in buf.iter_mut().enumerate().take(n) {
        *slot = tmp[n - 1 - i];
    }
    n
}

/// grid 尺寸：实现 alacritty Dimensions trait（total=screen；scrollback 由 Term 内部
/// 的 grid 历史区承担，不进入 Dimensions）
#[derive(Clone, Copy)]
pub struct GridSize {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Term + VT 解析器组合：字节流唯一入口是 `feed_bytes`（vte 逐字节推进，Term 实现 Handler）。
///
/// 共享约定：TermState 装在 `Arc<Mutex<>>` 里（SessionHandle.term 供滚动 command
/// 短锁访问，term_task 持锁攒包/快照），所以 dirty 标志收进结构体而非 task 局部变量。
pub struct TermState {
    term: Term<PtyReplies>,
    /// alacritty 应答队列（与 term 内 event_proxy 共享）；term_task 每 tick 取走写回 PTY
    pty_replies: PtyReplies,
    parser: alacritty_terminal::vte::ansi::Processor,
    /// 内容/滚动/尺寸变化标记：term_task 每 tick 检查并重置，决定是否重推快照
    dirty: bool,
    /// 逐行时间戳（毫秒，Unix epoch；0=无）：索引 = 绝对内容行号(line_no) - 1，与 scrollback
    /// 同步滑移（淘汰时头部 drain，追加时尾部 resize）；仅新输出行赋当前时间，历史行保留产生时间
    line_times: Vec<i64>,
    /// 已见过的最大绝对行号（line_no）；用于判断哪些行是「本次新输出」需打时间戳
    prev_max_line_no: u32,
    /// 启动帧归一化窗口；默认关闭，仅本地 PTY 会话经 `enable_startup_crlf_strip` 启用
    startup: StartupStrip,
    /// 诊断用会话标识（多 tab 时区分日志来源）；空串表示未设置
    trace_id: String,
}

impl TermState {
    /// 测试专用默认构造（生产走 `new_with_history`，历史行数由配置决定）
    #[cfg(test)]
    pub fn new(cols: u16, rows: u16) -> Self {
        Self::new_with_history(cols, rows, SCROLLBACK_LINES)
    }

    /// 按配置的回滚行数创建（Phase 7：config.scrollbackLines，设置页可调）
    pub fn new_with_history(cols: u16, rows: u16, history: usize) -> Self {
        let config = Config {
            scrolling_history: history,
            ..Config::default()
        };
        let pty_replies = PtyReplies::default();
        Self {
            term: Term::new(
                config,
                &GridSize {
                    cols: cols as usize,
                    rows: rows as usize,
                },
                pty_replies.clone(),
            ),
            pty_replies,
            parser: alacritty_terminal::vte::ansi::Processor::new(),
            dirty: true, // 首帧强制推送
            line_times: Vec::new(),
            prev_max_line_no: 0,
            startup: StartupStrip {
                active: false,
                just_resized: false,
                budget: 0,
                enabled: false,
                shift: 0,
            },
            trace_id: String::new(),
        }
    }

    /// 设置诊断会话标识（创建会话时调用，仅影响日志）
    pub fn set_trace_id(&mut self, id: &str) {
        self.trace_id = id.to_string();
    }

    /// 诊断日志：带会话标识的 Rust 侧事件
    fn trace(&self, event: impl AsRef<str>) {
        crate::cursor_trace::log(
            "rust",
            format!("[{}] {}", self.trace_id, event.as_ref()),
        );
    }

    /// 启用 ConPTY 帧归一化（仅本地 PTY 会话调用）。
    ///
    /// SSH 远端字节流不做此归一化：远端 MOTD / shell rc 的首行空行属于真实内容，
    /// 且远端 locale/编码协商尚未纳入本迭代范围（远程 SSH 处理后置）。
    pub fn enable_startup_crlf_strip(&mut self) {
        self.startup.active = true;
        self.startup.budget = 0;
        self.startup.enabled = true;
        self.startup.shift = 0;
        self.startup.just_resized = false;
    }

    /// 调整 grid 尺寸（alacritty 内部自动重排并保留 scrollback）
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let old = (self.term.grid().screen_lines(), self.term.columns());
        self.trace(format!(
            "RESIZE_GRID old={}x{} new={}x{} old_shift={} old_active={}",
            old.1, old.0, cols, rows, self.startup.shift, self.startup.active,
        ));
        self.term.resize(GridSize {
            cols: cols as usize,
            rows: rows as usize,
        });
        // 尺寸变化后 ConPTY 会按新布局整屏重绘：旧的累计行偏移与「新屏幕的绝对行号」
        // 不再对应，必须解绑，否则 resize 后第一帧的所有 CUP 都被减去陈旧 shift，
        // 光标直接落到倒数几行（用户反馈「切换最大化/恢复时光标错乱」）。
        self.startup.shift = 0;
        self.startup.active = false;
        self.startup.budget = 0;
        // 标记刚 resize：随后的 `\e[H` 整屏重绘（如 ls 列表重排）由 ConPTY 自行正确重排，
        // 本帧（连同后续重绘帧）不再套用归一化，直到首个非重绘帧才解除。
        self.startup.just_resized = true;
        self.dirty = true;
    }

    /// 喂入 PTY 输出字节（vte 0.13 的 advance 逐字节处理，终端 VT 解析的标准路径）。
    ///
    /// 归一化依据本机真实 ConPTY 探针（见 `StartupStrip` 注释），分两条路径：
    /// 1. 启动窗口：吞掉「光标仍在第 0 行且第 0 行全空白」时的 `\n`；
    /// 2. 提示符/整屏重绘帧：按 `ESC[<SGR>m\r\n` 的位置精确吞掉每个提示符前的换行，
    ///    即使窗口早已收敛、光标也不在第 0 行，仍逐帧临时重激活。
    ///
    /// 两者都把 `ESC[<行>;<列>H/f` 的行号减去累计吞掉的换行数（夹紧到 1），
    /// 让 ConPTY 的绝对定位与屏幕上被上移的内容重新对齐；`shift` 只在 `ESC[H` 归位时清零。
    ///
    /// 归一化在**整包**上先定位目标序列的下标，再逐字节替换/合成
    /// （定长数组 + 栈缓冲，零堆分配），因此 CMD 尾部 `\e[2;22H` 与提示符同包时
    /// 能被一并处理；`\r` 只归列不换行，始终透传。
    /// 每帧包末即收敛，帧外字节流零干预（仅保留未消费的行偏移）。
    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        // 诊断：只记录含 ESC/换行的「有趣」包，纯文本输出不记（避免刷屏）。
        let interesting = crate::cursor_trace::interesting(bytes);
        let before = self.term.grid().cursor.point;
        if interesting {
            self.trace(format!(
                "PTY_IN len={} cy={} cx={} data={}",
                bytes.len(),
                before.line.0,
                before.column.0,
                crate::cursor_trace::escape(bytes, 160),
            ));
        }
        // clear/cls 会触发 ConPTY 再次整屏重绘，重新发送前导 CRLF/第 2 行定位。
        // 检测到重绘帧时重新激活窗口；本帧只做行偏移修正、不吞 `\n`，
        // 因为 `\e[K\r\n` × 24 是 ConPTY 逐行刷屏，吞掉会破坏屏幕重绘。
        let redraw = self.startup.enabled && is_conpty_redraw(bytes);

        // Git Bash 空回车（以及每次整屏重绘）会重发「SGR + 前导 CRLF + 提示符 + 绝对定位
        // CUP」帧，启动窗口此时早已收敛。若不重新归一化，每个新提示符都会多出一行空白
        // （用户反馈：首次打开后按回车，整体往下串 1 行）。
        // 护栏：帧内含带参 CUP 且不是清屏帧；普通彩色输出、CMD/PowerShell 提示符不命中。
        let candidate = self.startup.enabled
            && has_param_cup(bytes)
            && !bytes
                .windows(4)
                .any(|w| w == b"\x1b[2J" || w == b"\x1b[3J");
        // 整屏重绘帧（以 `\e[H` 开头且无 ED）：resize 后 ConPTY 按新布局重绘 ls 列表、
        // 空回车后重绘历史提示符都属此类。用于判定是否抑制归一化、以及何时解除抑制标记。
        let is_repaint = bytes
            .windows(3)
            .any(|w| w == b"\x1b[H")
            && !bytes
                .windows(4)
                .any(|w| w == b"\x1b[2J" || w == b"\x1b[3J");
        // 抑制归一化：仅在「刚 resize 且本帧是整屏重绘」时成立。这样：
        //  · resize 后 ConPTY 自行正确重排的整屏重绘（ls 列表……）完全跳过归一化，
        //    不会被累计 shift 改写绝对定位 CUP（见 cursor-trace.log 的 CUP_REWRITE 行）；
        //  · 中间的纯光标帧（`\e[?25h` 等，非重绘）不会误清标记；
        //  · 真实新提示符帧（`\e[H` 开头，prompt_n>0）不被抑制，仍正常归一化
        //    （否则空回车后提示符整体下移一行）。
        let suppress = self.startup.just_resized && is_repaint;
        let mut prompt_lf = [0usize; 16];
        let prompt_n = if candidate {
            prompt_leading_lf_positions(bytes, &mut prompt_lf)
        } else {
            0
        };
        // 只有真正命中提示符/重绘帧的帧才重激活并吞行，普通彩色输出不参与
        let prompt_frame = prompt_n > 0;
        if (redraw || prompt_frame) && !self.startup.active && !suppress {
            self.startup.active = true;
            self.startup.budget = 0;
        }

        // 整屏重绘帧（同帧含 ≥2 个提示符前导换行）会把屏上所有历史提示符重发一遍，
        // CUP 绝对行号从「当前新布局」重新起算。跨帧累计的 shift 必须归零，否则每重绘
        // 一次就翻倍叠加，光标被顶到倒数第 2 / 4 / 5 行（偏移量随重绘次数漂移）。
        if prompt_n > 1 {
            self.startup.shift = 0;
        }

        // 关键：只对**归一化目标帧**改写 CUP。
        // 旧实现 `adjust = active || shift > 0` 会在 shift 非零时改写任意后续包，
        // 包括普通彩色输出、用户程序自己发的 `ESC[行;列H`、resize 后的整屏重绘。
        // 这些字节的绝对坐标与「我们吞过几个 \n」无关，套用 shift 必然错位。
        // shift 本身仍需跨帧累计（ConPTY 的 CUP 行号按未吞换行的累计布局递增），
        // 但只在下面的布局重置事件（resize / clear / 整屏重绘）上失效。
        let adjust = (self.startup.active || redraw || prompt_frame) && !suppress;
        let mut abs_pos = [0usize; 16];
        let abs_n = if adjust {
            startup_abs_positions(bytes, &mut abs_pos)
        } else {
            0
        };
        if interesting {
            self.trace(format!(
                "NORM enabled={} active={} repaint={} redraw={} prompt_n={} adjust={} shift={} abs_n={} strip_lf={}",
                self.startup.enabled,
                self.startup.active,
                is_repaint,
                redraw,
                prompt_n,
                adjust,
                self.startup.shift,
                abs_n,
                self.startup.active && !redraw && !prompt_frame,
            ));
        }
        // 提示符帧按位置精确吞行，不再走启动窗口的严格条件（其首行可能已有内容、
        // 光标也可能不在第 0 行）；清屏重绘帧仍完全不吞。resize 重绘帧完全跳过。
        let strip_lf = self.startup.active && !redraw && !prompt_frame && !suppress;
        let mut abs_i = 0usize;
        let mut prompt_i = 0usize;
        let mut idx = 0usize;
        while idx < bytes.len() {
            if abs_i < abs_n && abs_pos[abs_i] == idx {
                let legacy_row2 = if bytes[idx + 2] == b'H' {
                    // 无参归位：ConPTY 与 grid 重新对齐，清空行偏移累计
                    for &b in b"\x1b[H" {
                        self.parser.advance(&mut self.term, b);
                    }
                    self.startup.shift = 0;
                    abs_i += 1;
                    idx += 3;
                    None
                } else {
                    let (row, col, end) = parse_cup(bytes, idx);
                    // 旧版 ConPTY 用 `ESC[2;nH` 代替提示符的前导换行：首屏仍空白且未吞过
                    // 换行时把行 2 上移到行 1（消除顶部空行），语义与吞换行等价。
                    let legacy = self.startup.shift == 0
                        && row == 2
                        && self.startup.active
                        && !self.startup_line0_has_content();
                    Some((legacy, row, col, end))
                };
                if let Some((legacy, row, col, end)) = legacy_row2 {
                    let orig_row = row;
                    let row = if legacy {
                        1
                    } else {
                        row.saturating_sub(self.startup.shift as usize).max(1)
                    };
                    if interesting {
                        self.trace(format!(
                            "CUP_REWRITE {orig_row};{col}H -> {row};{col}H legacy={legacy} shift={}",
                            self.startup.shift,
                        ));
                    }
                    let mut buf = [0u8; 24];
                    let mut n = 0;
                    buf[n] = 0x1b;
                    n += 1;
                    buf[n] = b'[';
                    n += 1;
                    n += write_dec(&mut buf[n..], row);
                    buf[n] = b';';
                    n += 1;
                    n += write_dec(&mut buf[n..], col);
                    buf[n] = b'H';
                    n += 1;
                    for &b in &buf[..n] {
                        self.parser.advance(&mut self.term, b);
                    }
                    // 带参 CUP 不清零 shift：ConPTY 后续帧仍按「没吞换行」的累计布局
                    // 发行号（[3;3H] → [6;3H] → [9;3H]），必须继续减掉累计偏移，
                    // 否则每次回车都会多出一行空白。只有无参归位 ESC[H 才清零。
                    abs_i += 1;
                    idx = end;
                }
                continue;
            }
            if prompt_i < prompt_n && prompt_lf[prompt_i] == idx {
                self.startup.shift = self.startup.shift.saturating_add(1);
                prompt_i += 1;
                idx += 1;
                continue;
            }
            let b = bytes[idx];
            if strip_lf && self.startup_should_skip(b) {
                if b == b'\n' {
                    self.startup.shift = self.startup.shift.saturating_add(1);
                }
                idx += 1;
                continue;
            }
            self.parser.advance(&mut self.term, b);
            idx += 1;
        }
        // 收敛：第 0 行已有真实内容即关闭窗口（CUP 已在整包预扫描中处理完）。
        // 清屏重绘帧末尾第 0 行通常仍空白（刷屏后 `\e[H` 归位），窗口保持到提示符帧，
        // 才能吞掉 Git Bash clear 之后提示符帧的前导 CRLF；提示符重绘帧则在下一帧
        // 被重新识别并重激活，无需跨帧保持窗口。
        if self.startup.active && self.startup_line0_has_content() {
            self.startup.active = false;
        }
        self.discard_startup_blank_history();
        // 清屏重绘帧兜底：ED2 只把可见区滚进历史（不清），ED3 虽会清但又被同包的
        // 逐行刷屏重新滚出一屏空白历史。两者都会让 clear 之后仍可回看旧内容/空白行，
        // 视口首行行号仍停在上限+1。识别到该帧就在包末统一清一次，与 clear_screen() 等价。
        if is_clear_redraw(bytes) {
            self.reset_after_clear();
        }
        if interesting {
            let grid = self.term.grid();
            self.trace(format!(
                "AFTER cy={} cx={} off={} hist={} rows={} shift={} active={} suppress={}",
                grid.cursor.point.line.0,
                grid.cursor.point.column.0,
                grid.display_offset(),
                grid.history_size(),
                grid.screen_lines(),
                self.startup.shift,
                self.startup.active,
                suppress,
            ));
        }
        // 清除 resize 抑制标记：仅当「真实新提示符帧」（非整屏重绘且 prompt_n>0）出现时才解除，
        // 恢复正常归一化。纯光标帧（`\e[?25h` 等）、整屏重绘帧都不解除，避免标记被提前清掉
        // 导致后续重绘帧漏抑制（见 cursor-trace.log 第二次 resize 的 CUP_REWRITE 错位）。
        if self.startup.just_resized && prompt_frame && !is_repaint {
            self.startup.just_resized = false;
        }
        self.dirty = true;
    }

    /// 启动窗口内判断当前字节是否应被吞掉，并维护字节预算护栏。
    ///
    /// 只吞 LF，条件为「光标仍在第 0 行且第 0 行全空白」。绝对光标定位
    /// 会让光标离开第 0 行，此时不再吞，CMD banner / 提示符自带换行不受影响。
    /// 未启用窗口时本方法不会被调用（热路径零额外开销）。
    fn startup_should_skip(&mut self, b: u8) -> bool {
        self.startup.budget = self.startup.budget.saturating_add(1);
        if self.startup.budget > STARTUP_STRIP_BUDGET {
            self.startup.active = false;
            return false;
        }
        if b != b'\n' {
            return false;
        }
        if self.term.grid().cursor.point.line != Line(0) {
            return false;
        }
        !self.startup_line0_has_content()
    }

    /// 可见区第 0 行是否已有任何可见内容。
    ///
    /// 只判断字符：空白 cell 即使带 SGR 颜色属性（ConPTY 启动常设色）仍是空白行，
    /// 若把属性也算作内容会误判「启动阶段已结束」，导致窗口提前收敛。
    fn startup_line0_has_content(&self) -> bool {
        let grid = self.term.grid();
        (0..grid.columns())
            .any(|c| grid[Line(0)][Column(c)].c != ' ' && grid[Line(0)][Column(c)].c != '\0')
    }

    /// 丢弃会话启动时 alacritty 多推入 scrollback 的那 1 行空白。
    ///
    /// 成因：cmd/ConPTY 启动固定发 `ESC[2J`（= ClearMode::All），alacritty 的
    /// `Grid::clear_viewport` 在空屏上仍会「至少上滚 1 行」，把 1 行空白推进 scrollback。
    /// 此后任意向上滚动都会露出这行空白，使可见内容整体下移一行、光标相对错位。
    ///
    /// 安全条件（避免误删用户真实历史）：仅在处于实时底部、历史恰好只有这 1 行、且该行
    /// 为空白（全空格且无属性修饰）时才清空历史。真实输出产生的历史会令行数 > 1，自然不会命中。
    fn discard_startup_blank_history(&mut self) {
        let (offset, hist, cols) = {
            let grid = self.term.grid();
            (grid.display_offset(), grid.history_size(), grid.columns())
        };
        if offset != 0 || hist != 1 {
            return;
        }
        let blank = {
            let grid = self.term.grid();
            let line = Line(-1);
            (0..cols).all(|c| {
                let cell = &grid[line][Column(c)];
                cell.c == ' ' && cell.flags.is_empty()
            })
        };
        if blank {
            self.term.grid_mut().clear_history();
        }
    }

    /// 相对滚动：正 delta 回看历史，负 delta 向实时区；到头/到底自动钳制
    pub fn scroll(&mut self, delta: i32) {
        if delta != 0 {
            self.term.scroll_display(Scroll::Delta(delta));
            self.dirty = true;
        }
    }

    /// 绝对滚动到指定 offset（0=实时底部，max=历史最顶），滚动条拖拽用
    pub fn scroll_to(&mut self, offset: usize) {
        let cur = self.term.grid().display_offset();
        // scroll_display 只有相对 Delta：目标与当前的差值即滚动量
        self.scroll(offset as i32 - cur as i32);
    }

    /// 清屏：与 shell `clear` 的屏幕效果一致——清可见区、清回滚历史、光标回左上。
    ///
    /// 做法是把 `clear` 命令固有的 VT 序列直接喂给本地解析器（ED2 清屏、ED3 清
    /// scrollback、CUP 归位），不写入 PTY。好处：不产生命令回显、也不依赖 shell
    /// 是否提供 clear/cls 命令，本地/SSH、PowerShell/CMD/Git Bash/WSL 行为统一。
    /// 注意 ED2 本身会把整屏内容滚入历史（而非丢弃），必须配合 ED3 才真正清空。
    pub fn clear_screen(&mut self) {
        let seq = b"\x1b[2J\x1b[3J\x1b[H";
        for byte in seq {
            self.parser.advance(&mut self.term, *byte);
        }
        self.reset_after_clear();
    }

    /// 清屏后的状态复位：清回滚历史 + 行时间戳/最大行号归零，并标脏。
    /// 供 UI 入口 `clear_screen()` 与字节流里识别到的 ConPTY 清屏重绘帧共用，
    /// 保证两条路径的历史、行号、滚动位置完全一致。
    fn reset_after_clear(&mut self) {
        self.term.grid_mut().clear_history();
        // 历史与屏幕同时清空：行时间戳与最大行号回到初始态，
        // 否则后续输出会落在旧行号区间而不被打时间戳
        self.line_times.clear();
        self.prev_max_line_no = 0;
        // 清屏后 ConPTY 从新布局重绘，累计行偏移必须归零。
        // 注意不可在此关闭 `active`：清屏重绘帧在包首已把它重新激活，需要一直保持到
        // 随后的提示符帧才能吞掉前导 CRLF（否则 clear 后首行又出现空白）。
        self.startup.shift = 0;
        self.dirty = true;
    }

    /// 取走 dirty 标志（读后即清，term_task 每 tick 一次）
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn term(&self) -> &Term<PtyReplies> {
        &self.term
    }

    /// 取走自上次调用以来 alacritty 产生的 PTY 应答（DSR 光标位置报告等）。
    /// `term_task` 在排空 PTY 输出后调用，把应答写回 PTY，shell 才能正确定位光标。
    pub fn take_pty_replies(&self) -> Vec<u8> {
        self.pty_replies.take()
    }

    /// 生成快照（含绝对行号、逐行时间戳、alt-screen 标记）。
    ///
    /// 行号：显示窗口每行按 grid 绝对位置映射为 1-based 内容行号（历史最早=1，实时底=
    /// history_rows+rows），滚动时稳定，与 `build_full_buffer` 算法一致（搜索行号同源）。
    /// 时间戳：仅对「本次新输出」的行（line_no 超过 prev_max_line_no）打当前时间；历史行保留
    /// 其产生时间。与 scrollback 同步：history_rows 缩减时头部 drain 并下调 prev_max，扩张时
    /// 尾部 resize，保证 line_no 索引与当前窗口对齐。
    /// alt-screen：`term.mode()` 含 `ALT_SCREEN`（top/vim/less 等应用模式）时置 true，前端隐藏行号/时间。
    pub fn snapshot(&mut self, session_id: &str) -> TermSnapshot {
        let grid = self.term.grid();
        let cols = grid.columns();
        let rows = grid.screen_lines();
        // 显示窗口顶 = 屏幕坐标 - 滚动偏移；负 Line 直接索引 grid 历史区
        let offset = grid.display_offset();
        let history_size = grid.history_size();
        let window_top = -(offset as i32);

        // 第一阶段：只读 grid，收集每行游程 + 绝对行号（时间戳暂置 0）
        let mut lines: Vec<LineSnapshot> = Vec::with_capacity(rows);
        let mut line_nos: Vec<u32> = Vec::with_capacity(rows);
        for row in 0..rows {
            let line = Line(window_top + row as i32);
            let mut runs: Vec<RunSnapshot> = Vec::new();
            // 当前游程状态（哨兵值保证首个 cell 必然触发新开游程）
            let (mut cur_fg, mut cur_bg, mut cur_flags) = (u32::MAX, u32::MAX, u8::MAX);
            let mut text = String::new();
            for col in 0..cols {
                let cell = &grid[line][Column(col)];
                // 双宽字符的第二格是占位 spacer，不产出文本（宽度由前端按字符宽度渲染）
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let (fg, bg, flags) = (color_id(cell.fg), color_id(cell.bg), flags_id(cell.flags));
                if fg != cur_fg || bg != cur_bg || flags != cur_flags {
                    if !text.is_empty() {
                        // 颜色切换前把已积累的游程推走（take 零 clone 移交）
                        runs.push(RunSnapshot {
                            fg: cur_fg,
                            bg: cur_bg,
                            flags: cur_flags,
                            text: std::mem::take(&mut text),
                        });
                    }
                    cur_fg = fg;
                    cur_bg = bg;
                    cur_flags = flags;
                }
                text.push(cell.c);
            }
            if !text.is_empty() {
                runs.push(RunSnapshot {
                    fg: cur_fg,
                    bg: cur_bg,
                    flags: cur_flags,
                    text,
                });
            }
            // 绝对内容行号：窗口行对应的 grid Line 索引平移到 [1, history_size+rows]
            let line_no = (((window_top + row as i32) + history_size as i32 + 1).max(0)) as u32;
            line_nos.push(line_no);
            lines.push(LineSnapshot {
                row,
                runs,
                line_no,
                timestamp: 0,
            });
        }
        // 取光标与 alt-screen 标记（仍处 grid 不可变借用阶段）
        let cursor = grid.cursor.point;
        let is_alt = self.term.mode().contains(TermMode::ALT_SCREEN);

        // 第二阶段：维护行时间戳（与 scrollback 同步后，回填到 lines）
        // 取巧方案：不逐行记时，只在有输出的 dirty tick 取一次 now（批次时间）；并给「本次产生的
        // 所有行」打时间戳——含已滚入历史区、当前不可见的行。否则一次性大量输出（如 ss）时，中间行
        // 从未进入可见窗口，只有最后留在屏上的几十行被打时间，滚动看历史就「只有最后一屏有」。
        // 行号 line_no 是自会话开始的绝对内容顺序号（与搜索一致），稳定不漂移，line_times[ln-1] 索引稳定。
        let total = history_size + rows;
        if self.line_times.len() > total {
            let drained = self.line_times.len() - total;
            self.line_times.drain(0..drained);
            self.prev_max_line_no = self.prev_max_line_no.saturating_sub(drained as u32);
        } else if self.line_times.len() < total {
            self.line_times.resize(total, 0);
        }
        // 本次新增行的下界 = 上次记录的最大行号 +1，上界 = 实时底行（history_size + rows，与滚动无关）
        let new_bottom = (history_size + rows) as u32;
        if new_bottom > self.prev_max_line_no {
            // 仅当确有新输出时取一次系统时间（批次时间：同一 tick 产生的多行时间一致，即「一样就都一样」）
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            for ln in (self.prev_max_line_no + 1)..=new_bottom {
                let idx = ln as usize - 1;
                if idx < self.line_times.len() {
                    self.line_times[idx] = now;
                }
            }
            self.prev_max_line_no = new_bottom;
        }
        // 回填可见行时间戳（历史/可见行均从 line_times 取；已产生的行都有值，未产生的为 0）
        for (ln, ls) in line_nos.iter().zip(lines.iter_mut()) {
            let idx = (*ln as usize).saturating_sub(1);
            ls.timestamp = if idx < self.line_times.len() {
                self.line_times[idx]
            } else {
                0
            };
        }

        TermSnapshot {
            session_id: session_id.to_string(),
            cols,
            rows,
            cursor_x: cursor.column.0,
            cursor_y: cursor.line.0,
            display_offset: offset,
            history_rows: history_size,
            is_alt,
            lines,
        }
    }
}

/// 单个游程：同 fg/bg/flags 的连续文本段
#[derive(Serialize, Clone)]
pub struct RunSnapshot {
    pub fg: u32,
    pub bg: u32,
    pub flags: u8,
    pub text: String,
}

/// 一行快照：行号 + 该行全部游程 + 该行时间戳
#[derive(Serialize, Clone)]
pub struct LineSnapshot {
    pub row: usize,
    pub runs: Vec<RunSnapshot>,
    /// 绝对内容行号（1-based；历史最早=1，实时底=history_rows+rows）；滚动时稳定，与搜索一致
    pub line_no: u32,
    /// 该行内容到达时间（毫秒，Unix epoch；0=早于统计起点/未知）
    pub timestamp: i64,
}

/// 终端快照（Tauri event `session.output` 的 payload）
#[derive(Serialize, Clone)]
pub struct TermSnapshot {
    pub session_id: String,
    pub cols: usize,
    pub rows: usize,
    /// 光标列（0 起；屏上 y = cursor_y - display_offset，超出可见区不画光标）
    pub cursor_x: usize,
    pub cursor_y: i32,
    /// 当前向上滚动行数（0=实时底部；负 Line 索引 = 历史区，前端滚动条定位用）
    pub display_offset: usize,
    /// 回看历史实际行数（滚动条长度比例；0=无历史不显示滚动条）
    pub history_rows: usize,
    /// 是否处于 alt-screen（应用模式，如 top/vim/less）：前端据此隐藏行号/时间
    pub is_alt: bool,
    /// 可见区行快照（每 tick 无输出且不脏时整个 event 不推送）
    pub lines: Vec<LineSnapshot>,
}

/// ANSI 16 色 → 调色板索引（Dim 变体归并到标准色，前端按 bold/dim 修饰二次调整）
fn palette_index(color: NamedColor) -> u32 {
    use NamedColor::*;
    match color {
        Black | DimBlack => 0,
        Red | DimRed => 1,
        Green | DimGreen => 2,
        Yellow | DimYellow => 3,
        Blue | DimBlue => 4,
        Magenta | DimMagenta => 5,
        Cyan | DimCyan => 6,
        White | DimWhite => 7,
        BrightBlack => 8,
        BrightRed => 9,
        BrightGreen => 10,
        BrightYellow => 11,
        BrightBlue => 12,
        BrightMagenta => 13,
        BrightCyan => 14,
        BrightWhite => 15,
        // Foreground/Background/Cursor/Hyperlink 等特殊色归默认前景
        _ => 0,
    }
}

/// cell 颜色 → 快照颜色编码（见模块头约定）
fn color_id(color: Color) -> u32 {
    match color {
        Color::Spec(rgb) => {
            0xFF00_0000 | ((rgb.r as u32) << 16) | ((rgb.g as u32) << 8) | rgb.b as u32
        }
        Color::Named(NamedColor::Foreground) => 0,
        Color::Named(NamedColor::Background) => 1,
        Color::Named(n) => 2 + palette_index(n),
        Color::Indexed(idx) => 2 + idx as u32,
    }
}

/// cell 修饰 flags → 快照位标记
fn flags_id(flags: Flags) -> u8 {
    let mut out = 0;
    if flags.contains(Flags::BOLD) {
        out |= 1;
    }
    if flags.contains(Flags::ITALIC) {
        out |= 2;
    }
    if flags.contains(Flags::DIM) {
        out |= 4;
    }
    out
}

/// 完整缓冲区单行（搜索用，仅文本，无需游程颜色）
#[derive(Serialize, Clone)]
pub struct BufferLine {
    /// 1-based 绝对行号（历史最早=1，实时底行=history_rows+rows）
    pub line_no: u32,
    /// 滚动坐标 absLine：0=实时底行；历史行为正、可见底行为负（与 build_snapshot 的 scrollCoord 约定一致）
    pub abs_line: i32,
    /// 整行可见文本（已去尾随空白）
    pub text: String,
}

/// 会话完整缓冲区（历史 scrollback + 当前可见），供前端搜索面板全量匹配
#[derive(Serialize)]
pub struct TermBuffer {
    pub session_id: String,
    pub cols: usize,
    pub rows: usize,
    pub history_rows: usize,
    pub lines: Vec<BufferLine>,
}

/// 导出会话完整缓冲区（历史区 + 可见区），用于「搜索整个会话内容（含已滚上去的历史）」。
/// 遍历从最早历史（Line(-history_size)）到实时底行（Line(rows-1)）；
/// abs_line = -L（与 build_snapshot 的 scrollCoord 约定一致，便于命中后 term_scroll_to 跳转居中）。
pub fn build_full_buffer(term: &Term<PtyReplies>, session_id: &str) -> TermBuffer {
    let grid = term.grid();
    let cols = grid.columns();
    let rows = grid.screen_lines();
    let hist = grid.history_size();
    let mut lines = Vec::with_capacity(hist + rows);
    for l in -(hist as i32)..(rows as i32) {
        let line = Line(l);
        let mut text = String::with_capacity(cols);
        for c in 0..cols {
            let cell = &grid[line][Column(c)];
            // 双宽字符的第二格是占位 spacer：与 snapshot() 一样跳过，
            // 否则搜索缓冲区的字符索引与画布游程文本错位（CJK 行的命中高亮会偏移）
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            text.push(cell.c);
        }
        lines.push(BufferLine {
            line_no: (hist as i32 + l + 1) as u32,
            abs_line: -l,
            text: text.trim_end().to_string(),
        });
    }
    TermBuffer {
        session_id: session_id.to_string(),
        cols,
        rows,
        history_rows: hist,
        lines,
    }
}

#[cfg(test)]
mod probe {
    use super::*;

    fn lines(n: usize, prefix: &str) -> String {
        let mut s = String::new();
        for i in 0..n {
            s.push_str(prefix);
            s.push_str(&format!("{i:04}"));
            s.push('\r');
            s.push('\n');
        }
        s
    }

    #[test]
    fn full_buffer_skips_wide_char_spacers() {
        let mut st = TermState::new(20, 4);
        st.feed_bytes("中文AB".as_bytes());
        let buf = build_full_buffer(st.term(), "p");
        let hit = buf
            .lines
            .iter()
            .find(|l| l.text.contains('中'))
            .expect("宽字符行应出现在完整缓冲区");
        // snapshot() 会跳过 WIDE_CHAR_SPACER；搜索缓冲区必须同源，
        // 否则 CJK 行的字符索引会与画布游程文本错位
        assert_eq!(hit.text.trim_end(), "中文AB");
    }

    fn dump(tag: &str, st: &TermState) {
        let g = st.term.grid();
        let buf = build_full_buffer(st.term(), "p");
        let first = buf
            .lines
            .first()
            .map(|l| l.text.trim().to_string())
            .unwrap_or_default();
        let last = buf
            .lines
            .last()
            .map(|l| l.text.trim().to_string())
            .unwrap_or_default();
        let total = buf.lines.len();
        let nonblank = buf
            .lines
            .iter()
            .filter(|l| !l.text.trim().is_empty())
            .count();
        println!(
            "[{tag}] hist={} screen={} cols={} offset={} buf_total={} nonblank={} first={first:?} last={last:?}",
            g.history_size(),
            g.screen_lines(),
            g.columns(),
            g.display_offset(),
            total,
            nonblank
        );
    }

    #[test]
    fn probe_grow_and_scroll() {
        // 场景1：60 行输出（30 行屏，history≈30）→ 放大 80x30 → 150x55
        let mut st = TermState::new(80, 30);
        st.feed_bytes(lines(60, "L").as_bytes());
        dump("feed60", &st);
        st.resize(150, 55);
        dump("grow150x55", &st);
        st.scroll(10);
        dump("scroll10", &st);
        let snap = st.snapshot("p");
        println!(
            "snap rows={} hist={} off={} top_line={:?}",
            snap.rows,
            snap.history_rows,
            snap.display_offset,
            snap.lines
                .first()
                .map(|l| l.runs.iter().map(|r| r.text.clone()).collect::<String>())
        );

        // 场景2：35 行（history 5 < 新增 25 行）→ 放大，验证内容是否被 grow_lines 丢弃
        let mut st2 = TermState::new(80, 30);
        st2.feed_bytes(lines(35, "M").as_bytes());
        dump("feed35", &st2);
        st2.resize(150, 55);
        dump("grow35", &st2);
        st2.scroll(5);
        dump("grow35-scroll5", &st2);

        // 场景3：重复 resize（模拟最大化动画期间前端多次下发 30↔55）
        let mut st3 = TermState::new(80, 30);
        st3.feed_bytes(lines(60, "N").as_bytes());
        dump("feed60c", &st3);
        st3.resize(150, 55);
        dump("c1-55", &st3);
        st3.resize(150, 30);
        dump("c2-30", &st3);
        st3.resize(150, 55);
        dump("c3-55", &st3);
        st3.scroll(20);
        dump("c4-scroll20", &st3);
    }

    /// 取快照某一行的可见文本（去尾部空格填充）
    fn line_text(line: &crate::terminal::LineSnapshot) -> String {
        line.runs
            .iter()
            .map(|r| r.text.as_str())
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    /// 简化模型（非真实字节流，仅用于测通用分帧/预算行为）
    const STARTUP: &[u8] =
        b"\x1b[?9001h\x1b[?1004h\x1b[?25l\x1b[2J\x1b[m\x1b[H\r\nuser@host MINGW64 ~\r\n$ ";

    // ===== 真实 ConPTY 探针字节流（Windows 11 / portable-pty 0.8，2026-11-07 实测） =====
    // 关键差异：ConPTY 用 CUP 绝对定位 `\e[2;1H` / `\e[2;17H` 把提示符/光标放在第 2 行，
    // 这才是首行空白与 CMD 光标错位的成因；PowerShell 用 `\e[H` 归位，故无此现象。

    /// Git Bash 第 1 帧（两种 shell 相同的模式设置）
    const REAL_F1: &[u8] = b"\x1b[?9001h\x1b[?1004h";

    /// Git Bash 第 2 帧（探针实测 118 字节）
    const REAL_GITBASH_F2: &[u8] = b"\x1b[?25l\x1b[?2004h\x1b[2J\x1b[m\x1b[32m\x1b[2;1Hkermit@DESKTOP-EBBN5S4 \x1b[35mMINGW64 \x1b[33m~\x1b[m\r\n$\x1b[1C\x1b]0;MINGW64:/c/Users/kermit\x07\x1b[?25h";

    /// CMD 第 2 帧（探针实测 69 字节）
    const REAL_CMD_F2: &[u8] = b"\x1b[?25l\x1b[2J\x1b[m\x1b[H\x1b]0;C:\\WINDOWS\\system32\\cmd.exe - chcp  65001 \x07\x1b[?25h";

    /// CMD 第 3 帧（`prompt $P$G$S` 生效后，第三次探针实测）：`\e[K\r\n` 逐行刷屏 +
    /// 提示符 + 尾部 `\e[2;18H` 光标定位（列号比原生 `$P$G` 多 1，留出提示符空格）
    fn real_cmd_f3() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"\x1b[?25l\x1b[K\r\n");
        v.extend_from_slice(b"C:\\Users\\kermit>\x1b[K\r\n");
        for _ in 0..20 {
            v.extend_from_slice(b"\x1b[K\r\n");
        }
        v.extend_from_slice(b"\x1b[K\x1b[2;18H\x1b]0;C:\\WINDOWS\\system32\\cmd.exe\x07\x1b[?25h");
        v
    }

    /// PowerShell 第 2 帧（探针实测 107 字节）：用 `\e[H` 归位，无第 2 行绝对定位
    const REAL_PS_F2: &[u8] = b"\x1b[?25l\x1b[2J\x1b[m\x1b[HPS C:\\Users\\kermit>\x1b[1C\x1b]0;C:\\WINDOWS\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\x07\x1b[?25h";

    #[test]
    fn real_gitbash_no_blank_line_and_cursor_ok() {
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(REAL_F1);
        st.feed_bytes(REAL_GITBASH_F2);
        let snap = st.snapshot("p");
        assert!(
            line_text(&snap.lines[0]).contains("kermit@DESKTOP"),
            "首行应是提示符而非空白，实际={:?}",
            line_text(&snap.lines[0])
        );
        assert_eq!(line_text(&snap.lines[1]), "$", "第 2 行应是 $ 提示符");
        assert_eq!(snap.cursor_y, 1, "光标应停在 $ 所在第 2 行");
    }

    /// 今日探针实测（Windows 11 / ConPTY）：提示符用真实 `\r\n` 分行，
    /// 末尾用 `ESC[3;3H` 绝对定位光标。只吞前导换行、不修正 CUP 时，
    /// 光标会比 `$` 低一行——本测试锁住该场景。
    #[test]
    fn real_gitbash_login_keeps_cursor_on_prompt_line() {
        let mut st = TermState::new(117, 42);
        st.enable_startup_crlf_strip();
        st.feed_bytes(b"\x1b[2J\x1b[?25l\x1b[m\x1b[H\r\n\r\n\x1b[H\x1b]0;bash.exe\x07\x1b[?25h");
        st.feed_bytes(
            b"\x1b[?2004h\x1b[?25l\x1b]0;UCRT64:/c/Users/me\x07\x1b[?25h\x1b[?25l\x1b[32m\r\nme@HOST \x1b[35mUCRT64 \x1b[33m~\x1b[m\r\n$ \x1b[33X\x1b[33C\x1b[3;3H\x1b[?25h",
        );
        let snap = st.snapshot("p");
        assert!(
            line_text(&snap.lines[0]).contains("me@HOST"),
            "首行应是提示符而非空白，实际={:?}",
            line_text(&snap.lines[0])
        );
        assert!(line_text(&snap.lines[1]).contains('$'), "第 2 行应是 $");
        assert_eq!(
            (snap.cursor_x, snap.cursor_y),
            (2, 1),
            "光标应停在 $ 所在行末尾"
        );
    }

    #[test]
    fn real_gitbash_without_normalize_shows_blank_line() {
        // 未启用窗口（SSH 语义）：字节流零干预，\e[2;1H 仍把提示符放第 2 行
        let mut st = TermState::new(80, 24);
        st.feed_bytes(REAL_F1);
        st.feed_bytes(REAL_GITBASH_F2);
        let snap = st.snapshot("p");
        assert_eq!(line_text(&snap.lines[0]), "");
        assert!(line_text(&snap.lines[1]).contains("kermit@DESKTOP"));
    }

    #[test]
    fn clear_screen_drops_history_and_resets_cursor() {
        let mut st = TermState::new(20, 6);
        // 输出超过一屏的内容，确保产生回滚历史
        st.feed_bytes(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven\r\n");
        let before = st.snapshot("p");
        assert!(before.history_rows > 0, "前置条件：应先产生回滚历史");
        st.clear_screen();
        let snap = st.snapshot("p");
        assert_eq!(snap.history_rows, 0, "清屏后回滚历史应为空");
        assert_eq!((snap.cursor_x, snap.cursor_y), (0, 0), "光标应回到左上角");
        for line in &snap.lines {
            assert_eq!(line_text(line), "", "可见区应全部为空白");
        }
        assert!(st.take_dirty(), "清屏后应置脏以触发重绘");
    }

    /// 用户反馈：输出超过 scrollback 上限后执行 `clear`，回滚里的旧内容仍在，
    /// 视口首行行号仍从「上限+1」（10000 行配置时即 10001）开始。
    /// 这里用小上限复现同一场景。
    #[test]
    fn clear_redraw_drops_full_scrollback() {
        let mut st = TermState::new_with_history(80, 24, 20);
        st.enable_startup_crlf_strip();
        st.feed_bytes(lines(100, "L").as_bytes());
        let before = st.snapshot("p");
        assert_eq!(before.history_rows, 20, "前置条件：回滚被钳在配置上限");
        assert_eq!(before.lines[0].line_no, 21, "实时底视口首行 = 上限+1");

        st.feed_bytes(&real_gitbash_clear_redraw());
        let after = st.snapshot("p");
        assert_eq!(after.history_rows, 0, "带 ED3 的重绘帧应清空回滚历史");
        assert_eq!(after.display_offset, 0, "清屏后应回到实时底部");
        assert_eq!(after.lines[0].line_no, 1, "行号应从 1 重新开始");
    }

    /// 部分 TERM / `clear` 变体只发 ED2 + 逐行刷屏、不带 ED3；alacritty 的 ED2
    /// 只把可见区滚进历史，历史不会被清空。
    #[test]
    fn clear_redraw_without_ed3_drops_full_scrollback() {
        let mut st = TermState::new_with_history(80, 24, 20);
        st.enable_startup_crlf_strip();
        st.feed_bytes(lines(100, "L").as_bytes());
        assert_eq!(st.snapshot("p").history_rows, 20);

        let mut frame = Vec::new();
        frame.extend_from_slice(b"\x1b[?25l\x1b[2J");
        for _ in 0..24 {
            frame.extend_from_slice(b"\x1b[K\r\n");
        }
        frame.extend_from_slice(b"\x1b[K\x1b[H\x1b[?25h");
        st.feed_bytes(&frame);
        let after = st.snapshot("p");
        assert_eq!(after.history_rows, 0, "无 ED3 的清屏重绘帧也应清空回滚历史");
        assert_eq!(after.display_offset, 0);
        assert_eq!(after.lines[0].line_no, 1);
    }

    /// 护栏：单独的 ED2 保持标准语义（内容滚入历史、不清历史），
    /// 避免把「清屏重绘帧」兜底扩大成对所有 ED2 的拦截。
    #[test]
    fn plain_ed2_keeps_scrollback() {
        let mut st = TermState::new_with_history(80, 24, 20);
        st.feed_bytes(lines(100, "L").as_bytes());
        st.feed_bytes(b"\x1b[2J\x1b[H");
        assert_eq!(
            st.snapshot("p").history_rows,
            20,
            "单独 ED2 不应清空回滚历史"
        );
    }

    /// 三种真实 ConPTY 清屏帧（CMD `cls` / Git Bash `clear` / PowerShell `cls`）
    /// 在回滚已满时都必须清空历史，不能只重绘视口。
    #[test]
    fn real_clear_frames_all_drop_full_scrollback() {
        let mut ps_cls = Vec::new();
        ps_cls.extend_from_slice(b"\x1b[?25l\x1b[?25l\x1b[m");
        for _ in 0..24 {
            ps_cls.extend_from_slice(b"\x1b[K\r\n");
        }
        ps_cls.extend_from_slice(b"\x1b[K\x1b[H\x1b[?25h\x1b[3JPS C:\\Users\\kermit>\x1b[1C");

        for frame in [
            real_cmd_cls_frame(),
            real_gitbash_clear_redraw(),
            ps_cls,
        ] {
            let mut st = TermState::new_with_history(80, 24, 20);
            st.enable_startup_crlf_strip();
            st.feed_bytes(lines(100, "L").as_bytes());
            assert_eq!(st.snapshot("p").history_rows, 20, "前置条件：回滚已满");
            st.feed_bytes(&frame);
            let snap = st.snapshot("p");
            assert_eq!(snap.history_rows, 0, "清屏帧应清空回滚历史");
            assert_eq!(snap.display_offset, 0, "清屏后应回到实时底部");
            assert_eq!(snap.lines[0].line_no, 1, "行号应从 1 重新开始");
        }
    }

    #[test]
    fn real_cmd_no_blank_line_and_cursor_ok() {
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(REAL_F1);
        st.feed_bytes(REAL_CMD_F2);
        st.feed_bytes(&real_cmd_f3());
        let snap = st.snapshot("p");
        assert!(
            line_text(&snap.lines[0]).contains("C:\\Users\\kermit>"),
            "首行应是提示符而非空白，实际={:?}",
            line_text(&snap.lines[0])
        );
        // 尾部 \e[2;17H 归一化为 \e[1;17H：光标回到提示符同一行（row 0），而非错位到 row 1
        assert_eq!(snap.cursor_y, 0, "光标应与提示符同行，不能错位到下一行");
    }

    #[test]
    fn real_powershell_unchanged() {
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(REAL_F1);
        st.feed_bytes(REAL_PS_F2);
        let snap = st.snapshot("p");
        assert!(line_text(&snap.lines[0]).contains("PS C:\\Users\\kermit>"));
        assert_eq!(snap.cursor_y, 0);
    }

    // ===== clear / cls 重绘帧（第二次 ConPTY 探针实测，2026-11-07） =====
    // 执行清屏后 ConPTY 会再发一轮「第 2 行」定位 / 前导 CRLF，启动窗口早已收敛，
    // 故需检测重绘帧重新激活归一化。

    /// CMD `cls` 重绘帧（`prompt $P$G$S` 生效后探针实测）：`\e[H` + 24 组 `\e[K\r\n` +
    /// `\e[3J` + `\e[2;1H` + 带尾随空格的提示符（探针 hex `3e 20`，`>` 后一个空格）
    fn real_cmd_cls_frame() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"\x1b[?25l\x1b[?25l\x1b[H");
        for _ in 0..24 {
            v.extend_from_slice(b"\x1b[K\r\n");
        }
        v.extend_from_slice(b"\x1b[K\x1b[3;1H\x1b]0;C:\\WINDOWS\\system32\\cmd.exe - cls\x07\x1b[?25h\x1b[3J\x1b[2;1HC:\\Users\\kermit> ");
        v
    }

    /// Git Bash `clear` 重绘帧：`\e[2J\e[3J` + 24 组 `\e[K\r\n` + `\e[K\e[H\e[?25h`
    fn real_gitbash_clear_redraw() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"\x1b[?25l\x1b[2J\x1b[3J");
        for _ in 0..24 {
            v.extend_from_slice(b"\x1b[K\r\n");
        }
        v.extend_from_slice(b"\x1b[K\x1b[H\x1b[?25h");
        v
    }

    /// Git Bash `clear` 之后的提示符帧（带前导 CRLF）
    const REAL_GITBASH_CLEAR_PROMPT: &[u8] =
        b"\x1b[?2004h\x1b[32m\r\nkermit@DESKTOP-EBBN5S4 \x1b[35mMINGW64 \x1b[33m~\x1b[m\r\n$ ";

    /// 完整模拟一个已启动并完成收敛的 Git Bash 会话
    fn started_gitbash() -> TermState {
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(REAL_F1);
        st.feed_bytes(REAL_GITBASH_F2);
        assert!(!st.startup.active, "启动帧结束后窗口应已收敛");
        st
    }

    // ===== Git Bash `bash --login -i` 空回车帧（真实 ConPTY 探针，UCRT64） =====
    // 探针实测：每个提示符前都有 `ESC[32m\r\n`（ConPTY 给提示符上方留 1 行空白），
    // 帧尾用带参 CUP 绝对定位；空回车后的整屏重绘帧会重画屏上所有历史提示符。
    // CUP 行号按「没吞换行」的累计布局递增：[3;3H] → [4;1H]/[6;3H] → [7;1H]/[9;3H]。

    /// 已启动并收敛的 login Git Bash（真实前导 CRLF + 尾部 `ESC[3;3H`）
    fn started_gitbash_login() -> TermState {
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(
            b"\x1b[2J\x1b[?25l\x1b[m\x1b[H\r\n\r\n\x1b[H\x1b]0;bash.exe\x07\x1b[?25h",
        );
        st.feed_bytes(
            b"\x1b[?2004h\x1b[?25l\x1b]0;UCRT64:/c/Users/me\x07\x1b[?25h\x1b[?25l\x1b[32m\r\nme@HOST \x1b[35mUCRT64 \x1b[33m~\x1b[m\r\n$ \x1b[33X\x1b[33C\x1b[3;3H\x1b[?25h",
        );
        assert!(!st.startup.active, "启动帧结束后窗口应已收敛");
        st
    }

    /// 新提示符帧：前导 `ESC[32m\r\n` + 两行 PS1 + 尾部绝对定位 CUP
    fn gitbash_prompt_frame(cup_row: usize) -> Vec<u8> {
        let mut v = Vec::from(
            &b"\x1b[?25l\x1b[32m\r\nme@HOST \x1b[35mUCRT64 \x1b[33m~\x1b[m\r\n$ \x1b[33X\x1b[33C"[..],
        );
        v.extend_from_slice(format!("\x1b[{cup_row};3H\x1b[?25h").as_bytes());
        v
    }

    /// 空回车后的整屏重绘帧：重画 `prompts` 个历史提示符，末尾 CUP 指向下一个提示符
    fn gitbash_redraw_frame(prompts: usize, cup_row: usize) -> Vec<u8> {
        let mut v = Vec::from(&b"\x1b[?25l\x1b[H\x1b[80X\x1b[80C"[..]);
        for _ in 0..prompts {
            v.extend_from_slice(
                b"\x1b[32m\r\nme@HOST \x1b[35mUCRT64 \x1b[33m~\x1b[m\x1b[82X\x1b[82C\r\n$ \x1b[115X\x1b[115C\r\n\x1b[80X\x1b[80C",
            );
        }
        for _ in 0..6 {
            v.extend_from_slice(b"\x1b[80X\x1b[80C\r\n");
        }
        v.extend_from_slice(format!("\x1b[{cup_row};1H\x1b[?25h").as_bytes());
        v
    }

    /// 一次空回车的完整分帧：回显换行、两帧整屏重绘、新提示符帧
    fn feed_gitbash_enter(
        st: &mut TermState,
        prompts: usize,
        redraw_cup: usize,
        prompt_cup: usize,
    ) {
        st.feed_bytes(b"\x1b[?25l\r\n\x1b[?25h");
        st.feed_bytes(b"\x1b[?2004l\x1b[?25l\x1b[?25h");
        let redraw = gitbash_redraw_frame(prompts, redraw_cup);
        st.feed_bytes(&redraw);
        st.feed_bytes(&redraw);
        st.feed_bytes(b"\x1b[?2004h");
        st.feed_bytes(&gitbash_prompt_frame(prompt_cup));
    }

    /// 断言 `groups` 组提示符连续排列（行 0/1、2/3、4/5…），组间无空白行
    fn assert_prompt_rows(snap: &TermSnapshot, groups: usize, cursor_y: i32) {
        let rows: Vec<String> = snap
            .lines
            .iter()
            .take(groups * 2 + 1)
            .map(line_text)
            .collect();
        for g in 0..groups {
            assert!(
                rows[g * 2].contains("me@HOST"),
                "第 {} 组提示符应在第 {} 行，实际={rows:?}",
                g + 1,
                g * 2
            );
            assert_eq!(
                rows[g * 2 + 1],
                "$",
                "第 {} 组 $ 应紧随提示符，实际={rows:?}",
                g + 1
            );
        }
        assert_eq!(snap.cursor_y, cursor_y, "光标应停在新提示符的 $ 行");
    }

    /// 用户反馈：首次打开 Git Bash 按回车，整体往下串 1 行（顶部多空白行、提示符从第 2 行起）。
    /// 用探针实测帧复现启动 + 连续两次空回车，锁定「每个提示符都不多空行」。
    #[test]
    fn gitbash_empty_enter_keeps_prompts_contiguous() {
        let mut st = started_gitbash_login();
        assert_prompt_rows(&st.snapshot("p"), 1, 1);

        feed_gitbash_enter(&mut st, 1, 4, 6);
        assert_prompt_rows(&st.snapshot("p"), 2, 3);

        feed_gitbash_enter(&mut st, 2, 7, 9);
        let snap = st.snapshot("p");
        assert_prompt_rows(&snap, 3, 5);
        assert_eq!(snap.history_rows, 0, "不应产生幻影空白历史");
        assert_eq!(snap.display_offset, 0, "视口应停在实时底部");
        assert_eq!(snap.lines[0].line_no, 1, "行号应从 1 连续开始");
    }

    /// 护栏：提示符前导换行识别不能误伤普通彩色输出、PS1 内部分行与清屏刷屏。
    #[test]
    fn prompt_frame_detector_guards() {
        let mut out = [0usize; 16];
        assert_eq!(prompt_leading_lf_positions(b"\x1b[32m\r\n", &mut out), 1);
        assert_eq!(
            prompt_leading_lf_positions(b"\x1b[38;5;42m\r\n", &mut out),
            1
        );
        assert_eq!(
            prompt_leading_lf_positions(b"\x1b[m\r\n", &mut out),
            0,
            "无参 SGR 是 PS1 内部换行"
        );
        assert_eq!(
            prompt_leading_lf_positions(b"\x1b[2J\x1b[K\r\n", &mut out),
            0,
            "清屏刷屏不是前导换行"
        );
        assert!(!has_param_cup(b"\x1b[H"), "无参归位不算带参 CUP");
        assert!(has_param_cup(b"\x1b[6;3H"));

        // 普通彩色输出虽含 SGR+CRLF，但没有带参 CUP，前导换行必须保留
        let mut st = started_gitbash_login();
        st.feed_bytes(b"\x1b[32m\r\nhello\r\n");
        let snap = st.snapshot("p");
        assert_eq!(
            line_text(&snap.lines[2]),
            "hello",
            "普通输出的换行不应被吞"
        );
    }

    #[test]
    fn real_gitbash_clear_no_blank_line() {
        let mut st = started_gitbash();
        st.feed_bytes(b"\x1b[?2004lclear\r\n"); // 命令回显
        st.feed_bytes(b"\x1b[?25l\x1b[H\x1b[?25h");
        st.feed_bytes(&real_gitbash_clear_redraw()); // 重绘帧
        st.feed_bytes(REAL_GITBASH_CLEAR_PROMPT); // 提示符帧
        let snap = st.snapshot("p");
        assert!(
            line_text(&snap.lines[0]).contains("kermit@DESKTOP"),
            "clear 后首行应是提示符而非空白，实际={:?}",
            line_text(&snap.lines[0])
        );
        assert_eq!(line_text(&snap.lines[1]), "$", "clear 后第 2 行应是 $");
    }

    #[test]
    fn real_cmd_cls_no_blank_line() {
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(REAL_F1);
        st.feed_bytes(REAL_CMD_F2);
        st.feed_bytes(&real_cmd_f3());
        assert!(!st.startup.active, "启动帧结束后窗口应已收敛");
        st.feed_bytes(&real_cmd_cls_frame());
        let snap = st.snapshot("p");
        assert!(
            line_text(&snap.lines[0]).contains("C:\\Users\\kermit>"),
            "cls 后首行应是提示符而非空白，实际={:?}",
            line_text(&snap.lines[0])
        );
    }

    #[test]
    fn redraw_frame_keeps_wipe_lines() {
        // 重绘帧内的 24 行 `\e[K\r\n` 必须原样保留，不能被吞掉（否则屏幕重绘被破坏）。
        // 判据：重绘帧自身末尾 `\e[H` 归位后第 0 行仍空白，窗口不收敛，
        // 直到后续提示符帧写入第 0 行才收敛——说明刷屏换行未被吞、窗口被正确重激活。
        let mut st = started_gitbash();
        st.feed_bytes(&real_gitbash_clear_redraw());
        let snap = st.snapshot("p");
        assert_eq!(
            line_text(&snap.lines[0]),
            "",
            "重绘帧本身不应在第 0 行写内容"
        );
        assert!(
            st.startup.active,
            "重绘帧末尾第 0 行仍空白，窗口应保持到提示符帧"
        );
        st.feed_bytes(REAL_GITBASH_CLEAR_PROMPT);
        assert!(!st.startup.active, "提示符帧后窗口应收敛");
    }

    #[test]
    fn ssh_session_ignores_redraw() {
        // SSH 会话未启用归一化：clear 重绘帧不应触发任何窗口重激活
        let mut st = TermState::new(80, 24);
        st.feed_bytes(&real_gitbash_clear_redraw());
        assert!(!st.startup.enabled);
        assert!(!st.startup.active, "SSH 会话不应响应 ConPTY 重绘");
        st.feed_bytes(REAL_GITBASH_CLEAR_PROMPT);
        let snap = st.snapshot("p");
        assert_eq!(line_text(&snap.lines[0]), "", "SSH 语义保留原始字节流");
    }

    #[test]
    fn plain_ed3_does_not_trigger_redraw() {
        // 双条件护栏：用户程序单独发 `\e[3J`（无逐行刷屏）不应重激活窗口
        let mut st = started_gitbash();
        st.feed_bytes(b"\x1b[3J\x1b[2;1Htext");
        assert!(!st.startup.active, "仅含 ED 3 的输出不应误判为 ConPTY 重绘");
        let snap = st.snapshot("p");
        assert!(
            line_text(&snap.lines[1]).contains("text"),
            "未被误判时 \\e[2;1H 应原样生效，实际首行={:?} 次行={:?}",
            line_text(&snap.lines[0]),
            line_text(&snap.lines[1])
        );
    }

    /// 不变量：三种 shell 的输入回显都是纯字符，vte 在光标列写入，
    /// 因此输入字符必须落在「输入前光标所在列」，光标随后右移一格。
    /// 用真实探针字节流锁住这一点，防止后续归一化改动引入列偏移。
    #[test]
    fn input_lands_on_prompt_cursor_column() {
        let check = |frames: &[&[u8]], input: &[u8], col: usize, row: usize| {
            let mut st = TermState::new(80, 24);
            st.enable_startup_crlf_strip();
            for f in frames {
                st.feed_bytes(f);
            }
            let before = st.snapshot("p");
            assert_eq!(before.cursor_x, col, "输入前光标列");
            assert_eq!(before.cursor_y as usize, row, "输入前光标行");
            st.feed_bytes(input);
            let after = st.snapshot("p");
            assert_eq!(after.cursor_x, col + 1, "输入后光标应右移一格");
            let text = line_text(&after.lines[row]);
            assert_eq!(
                text.chars().nth(col),
                Some('x'),
                "输入字符应写在输入前光标列，实际行={text:?}"
            );
        };
        // CMD（设 prompt $P$G$S 后）：\e[2;18H 定位到 col 17，
        // 提示符长 16 + $S 留出的一格空格 → 输入写在 col 17
        let cmd3 = real_cmd_f3();
        check(&[REAL_F1, REAL_CMD_F2, &cmd3], b"x", 17, 0);
        // Git Bash：提示符首行在第 0 行，`$` 在第 1 行 col 0，\e[1C 后光标在 col 2
        check(&[REAL_F1, REAL_GITBASH_F2], b"x", 2, 1);
        // PowerShell：`PS C:\Users\kermit>` 长 19，\e[1C 后光标在 col 20
        check(&[REAL_F1, REAL_PS_F2], b"\x1b[93mx\x1b[m", 20, 0);
    }

    /// 本次验收点：CMD 的 `>` 与输入内容之间有一格空格，与 Git Bash / PowerShell 视觉一致。
    /// 启动帧由 CUP `\e[2;18H` 留空格，cls 帧由 PROMPT 的 `$S` 直接输出空格，两条路径都要成立。
    #[test]
    fn cmd_prompt_and_input_are_separated_by_one_space() {
        let assert_spaced = |label: &str, after_input: &str| {
            assert!(
                after_input.contains("> x"),
                "{label} 应为 `> x`（> 与输入间隔一格），实际={after_input:?}"
            );
            assert!(
                !after_input.contains(">x"),
                "{label} 不应让输入紧贴 >，实际={after_input:?}"
            );
        };

        // 启动帧路径
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(REAL_F1);
        st.feed_bytes(REAL_CMD_F2);
        st.feed_bytes(&real_cmd_f3());
        st.feed_bytes(b"x");
        assert_spaced("启动", &line_text(&st.snapshot("p").lines[0]));

        // cls 重绘帧路径
        let mut st2 = TermState::new(80, 24);
        st2.enable_startup_crlf_strip();
        st2.feed_bytes(REAL_F1);
        st2.feed_bytes(REAL_CMD_F2);
        st2.feed_bytes(&real_cmd_f3());
        st2.feed_bytes(&real_cmd_cls_frame());
        st2.feed_bytes(b"x");
        assert_spaced("cls 后", &line_text(&st2.snapshot("p").lines[0]));
    }

    #[test]
    fn real_powershell_cls_unchanged() {
        // PowerShell `cls` 也带 \e[3J + 刷屏，会重激活窗口，但提示符用 \e[H 归位，
        // 没有行号 2 的 CUP，归一化不应改变其显示。
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(REAL_F1);
        st.feed_bytes(REAL_PS_F2);
        assert!(!st.startup.active);
        let mut cls = Vec::new();
        cls.extend_from_slice(b"\x1b[?25l\x1b[?25l\x1b[m");
        for _ in 0..24 {
            cls.extend_from_slice(b"\x1b[K\r\n");
        }
        cls.extend_from_slice(b"\x1b[K\x1b[H\x1b[?25h\x1b[3JPS C:\\Users\\kermit>\x1b[1C");
        st.feed_bytes(&cls);
        let snap = st.snapshot("p");
        assert!(
            line_text(&snap.lines[0]).contains("PS C:\\Users\\kermit>"),
            "PowerShell cls 后首行应仍是提示符，实际={:?}",
            line_text(&snap.lines[0])
        );
        assert_eq!(snap.cursor_y, 0);
    }

    /// 启动输出分多帧到达（真实 ConPTY 行为）：帧间夹任意控制序列/裸控制字节，
    /// 前导 CRLF 单独成帧、提示符分帧输出。按字节流前缀判断会被这些字节提前关闭窗口，
    /// 按 grid 状态判断则不受影响。
    fn feed_startup_in_frames(st: &mut TermState) {
        st.feed_bytes(b"\x1b[?9001h\x1b[?1004h\x1b[?25l");
        st.feed_bytes(b"\x00\x07"); // 帧间夹裸 C0 控制字节
        st.feed_bytes(b"\x1b[2J\x1b[m\x1b[H");
        st.feed_bytes(b"\x1b]0;MINGW64:/~\x07"); // OSC 标题（含大量可打印字节）
        st.feed_bytes(b"\r\n"); // 前导 CRLF 单独成帧
        st.feed_bytes(b"user@host MINGW64 ~"); // 提示符首行
        st.feed_bytes(b"\r\n$ "); // 提示符第二行
    }

    #[test]
    fn startup_strip_handles_split_packets() {
        let mut st = TermState::new(80, 8);
        st.enable_startup_crlf_strip();
        feed_startup_in_frames(&mut st);
        let snap = st.snapshot("p");
        assert!(
            line_text(&snap.lines[0]).contains("user@host"),
            "分帧时首行应是提示符，实际={:?}",
            line_text(&snap.lines[0])
        );
        assert!(
            line_text(&snap.lines[1]).contains('$'),
            "分帧时第 2 行应保留提示符换行，实际={:?}",
            line_text(&snap.lines[1])
        );
    }

    #[test]
    fn startup_strip_removes_leading_blank_line() {
        let mut st = TermState::new(80, 8);
        st.enable_startup_crlf_strip();
        st.feed_bytes(STARTUP);
        let snap = st.snapshot("p");
        // 前导 CRLF 被吞掉：第 1 行直接是提示符首行，而非空白行
        assert!(
            line_text(&snap.lines[0]).contains("user@host"),
            "首行应是提示符，实际={:?}",
            line_text(&snap.lines[0])
        );
        // 窗口关闭后 PS1 自身的换行必须保留：第 2 行是 `$`
        assert!(
            line_text(&snap.lines[1]).contains('$'),
            "第 2 行应保留提示符换行，实际={:?}",
            line_text(&snap.lines[1])
        );
    }

    #[test]
    fn startup_strip_keeps_banner_and_later_newlines() {
        let mut st = TermState::new(80, 8);
        st.enable_startup_crlf_strip();
        // 首个真实内容到达后窗口立即关闭：banner 内多个换行、提示符换行均原样生效
        st.feed_bytes(b"\r\nMicrosoft Windows [Version]\r\n(c) Microsoft\r\n\r\nC:\\> ");
        let snap = st.snapshot("p");
        let texts: Vec<String> = snap.lines.iter().take(5).map(line_text).collect();
        assert_eq!(texts[0], "Microsoft Windows [Version]");
        assert_eq!(texts[1], "(c) Microsoft");
        assert_eq!(texts[2], "");
        assert!(texts[3].contains("C:\\>"), "实际={texts:?}");
    }

    #[test]
    fn startup_strip_off_keeps_original_behavior() {
        // SSH 会话不启用窗口：字节流零干预，前导 CRLF 仍产生首行空白
        let mut st = TermState::new(80, 8);
        st.feed_bytes(STARTUP);
        let snap = st.snapshot("p");
        assert_eq!(line_text(&snap.lines[0]), "");
        assert!(line_text(&snap.lines[1]).contains("user@host"));
    }

    #[test]
    fn startup_strip_budget_closes_window() {
        let mut st = TermState::new(80, 8);
        st.enable_startup_crlf_strip();
        // 只有 ESC 序列、始终无真实内容的异常流：超过字节预算后窗口强制关闭，
        // 之后的换行不再被吞（避免异常 PTY 后续输出被持续吃掉）
        // 用完整合法的 CSI 序列（SGR reset）消耗预算：窗口视其为控制序列不关闭，
        // vte 状态也保持干净（不能用裸 0x1b，那会让 vte 一直等待序列终结符）。
        let mut noise = Vec::with_capacity(STARTUP_STRIP_BUDGET + 4);
        for _ in 0..(STARTUP_STRIP_BUDGET / 4 + 1) {
            noise.extend_from_slice(b"\x1b[0m");
        }
        st.feed_bytes(&noise);
        assert!(!st.startup.active, "超预算后窗口应关闭");
        st.feed_bytes(b"\r\nX");
        let snap = st.snapshot("p");
        assert_eq!(line_text(&snap.lines[0]), "");
        assert!(
            line_text(&snap.lines[1]).contains('X'),
            "窗口关闭后换行应正常生效，实际第 2 行={:?}",
            line_text(&snap.lines[1])
        );
    }

    // ===== 光标乱跳根因回归：DSR 应答 + 跨帧 shift 污染 =====

    #[test]
    fn ls_redraw_after_resize_is_not_normalized() {
        // 复现 cursor-trace.log：resize 后 ConPTY 以 `\e[H` 开头的整屏重绘 ls 列表
        // （含 `ESC[<SGR>m\r\n` 前导 + 带参 CUP），是 ConPTY 自己已正确重排的内容，
        // 必须完全跳过归一化，否则累计 shift 改写 CUP 会把光标顶到倒数第 2/4/5 行。
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.feed_bytes(b"\x1b[2J\x1b[m\x1b[H\x1b[32mABC"); // 首提示符收敛
        assert!(!st.startup.active);
        // 模拟此前累计的行偏移 + 刚发生 resize（设置 just_resized 标记）
        st.startup.shift = 3;
        st.startup.just_resized = true;
        let frame = b"\x1b[H\x1b[32m\r\nfile1\x1b[33X\x1b[33C\x1b[3;3H";
        st.feed_bytes(frame);
        // resize 重绘帧不得重新激活归一化窗口
        assert!(!st.startup.active, "resize 重绘帧不得重新激活归一化");
        // CUP 必须原样生效（行号 3 → 0-based 2），不可被陈旧 shift 改写到行首
        let snap = st.snapshot("p");
        assert_eq!(
            snap.cursor_y, 2,
            "resize 后 ls 重绘的 CUP 应原样渲染，光标应在第 3 行（0-based 2），而非被 shift 顶到行首"
        );
    }

    #[test]
    fn resize_repaint_keeps_just_resized_flag_until_normal_frame() {
        // 验证 just_resized 标记在首个真实提示符帧（非整屏重绘、prompt_n>0）前保持，
        // 避免 resize 后 ConPTY 连发多帧重绘时只有首帧被抑制。
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.startup.just_resized = true;
        // 第一帧：整屏重绘（\e[H 开头）
        st.feed_bytes(b"\x1b[H\x1b[32m\r\nfile1\x1b[3;3H");
        assert!(st.startup.just_resized, "重绘帧后标记应保留");
        // 第二帧：真实提示符（无 \e[H 开头、含 SGR 前导换行）
        st.feed_bytes(b"\x1b[?25l\x1b[32m\r\nuser@host\x1b[3;3H");
        assert!(!st.startup.just_resized, "真实提示符帧后标记应清除");
    }

    #[test]
    fn resize_repaint_suppressed_through_intervening_cursor_frame() {
        // 精确锁定 cursor-trace.log 第二次 resize 的 bug：RESIZE_GRID 设 just_resized 后，
        // 先到一帧纯光标切换（\e[?25h，非重绘、prompt_n=0），再到达 ls 整屏重绘。
        // 该光标帧不得提前清掉标记，否则重绘帧漏抑制、CUP 被 shift 改写（光标顶到倒数第 6 行）。
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        // 累积一个非零 shift：若重绘帧漏抑制，CUP 会被减成 (10-5)=5 行；被抑制则原样第 10 行。
        st.startup.shift = 5;
        st.startup.just_resized = true;
        // 中间纯光标帧（非重绘、prompt_n=0）
        st.feed_bytes(b"\x1b[?25l\x1b[?25h");
        assert!(st.startup.just_resized, "纯光标帧不得清除 just_resized");
        // 紧随其后的 ls 整屏重绘帧（\e[H 开头）——必须被抑制
        let frame = b"\x1b[H\x1b[32m\r\nfile1\x1b[33X\x1b[33C\x1b[10;3H";
        let mut lf = [0usize; 16];
        let pn = super::prompt_leading_lf_positions(frame, &mut lf);
        st.feed_bytes(frame);
        // 重绘帧被抑制：归一化窗口不应重新激活
        assert!(!st.startup.active, "resize 重绘帧必须被抑制、不激活归一化");
        let snap = st.snapshot("p");
        // 帧内 CUP 10;3H 原样渲染 → 0-based 行 9；若被陈旧 shift 改写则变成行 4
        assert_eq!(
            snap.cursor_y, 9,
            "resize 重绘 CUP 应原样渲染（行 9），不可被陈旧 shift 顶到上方（行 4）"
        );
        assert!(pn >= 1, "重绘帧本应含提示符前导换行（验证场景构造正确）");
    }

    #[test]
    fn dsr_cursor_position_query_produces_pty_reply() {
        // shell/readline 发 `ESC[6n` 查询光标位置时，终端必须把 `\x1b[行;列R`
        // 写回 PTY。旧实现用 VoidListener 直接丢弃这些应答，readline 只能靠猜测
        // 重绘提示符 → 光标随机落在倒数第几行。
        let mut st = TermState::new(80, 24);
        st.feed_bytes(b"hello");
        st.feed_bytes(b"\x1b[6n");
        let reply = String::from_utf8(st.take_pty_replies()).expect("应答应为 ASCII");
        assert_eq!(reply, "\x1b[1;6R", "光标在第 0 行第 5 列 → 1-based 报告");
        assert!(st.take_pty_replies().is_empty(), "take 后队列应清空");
    }

    #[test]
    fn device_attributes_query_produces_pty_reply() {
        let mut st = TermState::new(80, 24);
        st.feed_bytes(b"\x1b[c");
        assert_eq!(st.take_pty_replies(), b"\x1b[?6c".to_vec());
    }

    #[test]
    fn resize_resets_stale_shift_and_normalization_window() {
        // 尺寸变化后 ConPTY 按新布局整屏重绘，旧的累计行偏移必须归零，
        // 否则重绘帧里所有 CUP 都被减去陈旧 shift，光标被顶到倒数几行。
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.startup.shift = 5;
        st.startup.active = true;
        st.startup.budget = 123;
        st.resize(120, 40);
        assert_eq!(st.startup.shift, 0);
        assert!(!st.startup.active);
        assert_eq!(st.startup.budget, 0);
        let snap = st.snapshot("p");
        assert_eq!(snap.cols, 120);
        assert_eq!(snap.rows, 40);
    }

    #[test]
    fn ordinary_cup_frame_is_not_rewritten_when_shift_is_stale() {
        // 关键回归：shift 非零时，普通程序输出的绝对定位 `ESC[行;列H`
        // 不应被减去 shift（旧实现 `adjust = active || shift > 0` 会改写任意包）。
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.startup.active = false; // 启动窗口已收敛，只剩残留的跨帧 shift
        st.startup.shift = 4;
        // 不含前导换行 / 清屏刷屏，纯程序自己的定位
        st.feed_bytes(b"\x1b[10;1HPROGRAM");
        let snap = st.snapshot("p");
        assert_eq!(
            snap.cursor_y, 9,
            "CUP 行号 10 应原样生效（0-based 9），不能被 shift 改写"
        );
        assert!(
            line_text(&snap.lines[9]).contains("PROGRAM"),
            "文本应写在第 9 行，实际={:?}",
            line_text(&snap.lines[9])
        );
    }

    #[test]
    fn full_redraw_frame_resets_accumulated_shift() {
        // 整屏重绘帧会为屏上每个历史提示符各发一次前导换行；若不归零 shift，
        // 每重绘一次偏移就翻倍叠加（用户看到「倒数第 2 / 4 / 5 行」漂移）。
        let mut st = TermState::new(80, 24);
        st.enable_startup_crlf_strip();
        st.startup.shift = 9;
        // 同帧含 2 个「带参 SGR + CRLF」提示符 + 带参 CUP，构成整屏重绘帧
        let mut frame = Vec::new();
        frame.extend_from_slice(b"\x1b[32m\r\nprompt-a\r\n$ \x1b[3;3H");
        frame.extend_from_slice(b"\x1b[32m\r\nprompt-b\r\n$ \x1b[6;3H");
        st.feed_bytes(&frame);
        assert!(
            st.startup.shift < 9,
            "整屏重绘后累计偏移必须归零重算，实际={}",
            st.startup.shift
        );
    }
}
