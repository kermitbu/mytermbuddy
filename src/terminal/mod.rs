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
use alacritty_terminal::grid::{Dimensions, Grid, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use encoding_rs::{Decoder, Encoding, UTF_8};
use serde::Serialize;
use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// resize 后等待 ConPTY 重绘帧的上限：超时后照常推快照，
/// 避免 shell 恰好无输出时画面一直冻结在旧帧
const RESIZE_REPAINT_WAIT: Duration = Duration::from_millis(200);

/// resize 后「重复残行」自愈窗口：ConPTY 的重绘帧与 shell 的重画帧通常在几十毫秒内到达
const RESIZE_HEAL_WINDOW: Duration = Duration::from_millis(800);

/// 自愈判定前的「输出静默」门槛：ConPTY 整屏重绘常拆成多个包到达，
/// 必须等最后一包落定再判定，否则会把中间态当最终画面（误删内容 / 挪错光标）。
const RESIZE_HEAL_SETTLE: Duration = Duration::from_millis(48);

/// 自愈时向上检查的最大行数（残影行数 = 折行数变化量，几行足够）
const RESIZE_HEAL_MAX_ROWS: usize = 4;

/// 自愈时向上检查的最大「输入行长度」（输入行折行后的行数上限）
const RESIZE_HEAL_MAX_LINE_ROWS: usize = 8;

/// 回看历史上限（仅测试默认值）：生产环境由 config.scrollbackLines 传入，
/// 见 `TermState::new_with_history`
#[cfg(test)]
const SCROLLBACK_LINES: usize = 10_000;

/// 编码切换重放用的原始输出缓冲上限（字节）。
///
/// 切编码时只换解码器无法修正已进 grid 的字符，必须拿原始字节重建 grid 重放；
/// 只保留最近这段（通常够「当前屏幕 + 近若干屏回滚」），把每会话常驻内存限制在 2MiB。
const RAW_REPLAY_LIMIT: usize = 2 * 1024 * 1024;

/// 判定「已收到真实命令输出」的可见文本量阈值：启动提示符（含当前路径）通常远小于此值，
/// 而命令输出一般超过它。超过即关闭启动空白历史的清理窗口（DEF-04）。
const STARTUP_REAL_OUTPUT_TEXT: usize = 200;

/// 把 grid 某一行的可见文本写入 `buf`（跳过双宽字符占位格，去掉行尾空白）。
/// 复用调用方缓冲，供 resize 自愈与密码提示识别共用，避免重复分配。
fn row_text_into(grid: &Grid<Cell>, line: Line, buf: &mut String) {
    buf.clear();
    let cols = grid.columns();
    for col in 0..cols {
        let cell = &grid[line][Column(col)];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        buf.push(cell.c);
    }
    let keep = buf.trim_end().len();
    buf.truncate(keep);
}

/// 读取屏幕某一行的可见文本（跳过双宽字符占位格，去掉行尾空白）。
/// 仅用于 resize 自愈的局部判定，不参与快照生成。
fn screen_row_text(grid: &Grid<Cell>, line: Line) -> String {
    let mut s = String::with_capacity(grid.columns());
    row_text_into(grid, line, &mut s);
    s
}

/// 屏幕某行实际占用的显示列数（最右非空白 cell 的下一列；双宽字符占位格也算占用）。
/// 自愈移动光标时用它定位提示符末尾，中文路径等宽字符不会按字符数少算列。
fn screen_row_used_cols(grid: &Grid<Cell>, line: Line) -> usize {
    let mut used = 0;
    for col in 0..grid.columns() {
        let cell = &grid[line][Column(col)];
        if cell.c != ' ' || cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            used = col + 1;
        }
    }
    used
}

/// 提示符行的尾字符（Git Bash `$`、root `#`、zsh `%`、PowerShell/CMD `>` 等）；
/// 去掉行尾空白后取最后一个字符，不是提示符尾返回 None。
fn prompt_tail_char(s: &str) -> Option<char> {
    match s.trim_end().chars().next_back() {
        Some(c @ ('$' | '#' | '%' | '>')) => Some(c),
        _ => None,
    }
}

/// 是否是单独一个提示符尾字符（Git Bash 第二行 `$ `、root `# ` 等）
fn is_prompt_tail(s: &str) -> bool {
    let t = s.trim();
    matches!(t, "$" | "#" | "%" | ">")
}

/// 是否像 Windows 驱动器绝对路径（`C:\...` / `C:/...`）
fn looks_like_windows_path(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// 是否是一整行 shell 提示符（单字符 `$` 或带主机/路径/驱动器的完整提示符行）。
///
/// 除了单字符提示符尾，完整提示符必须带明确的 shell 特征（`user@host` + 路径/环境标识、
/// PowerShell `PS C:\...`、CMD `C:\...`、`[user@host dir]` 等）；普通输出里以 `>` / `$`
/// 结尾的代码行或 `echo $` 等不会被误认，避免自愈误删用户真实内容。
fn is_prompt_line(s: &str) -> bool {
    let t = s.trim_end();
    let Some(tail) = prompt_tail_char(t) else {
        return false;
    };
    if is_prompt_tail(t) {
        return true;
    }
    let Some(head) = t.strip_suffix(tail) else {
        return false;
    };
    let head = head.trim_end();
    if head.is_empty() {
        return true;
    }
    if tail == '>' {
        // PowerShell（`PS C:\Users\me>`）与 CMD（`C:\Windows\System32>`）
        if let Some(rest) = head.strip_prefix("PS ") {
            return looks_like_windows_path(rest.trim());
        }
        return looks_like_windows_path(head);
    }
    // Git Bash / WSL / 常见 bash/zsh 提示符：含 user@host，且带路径、环境名或方括号提示
    if head.contains('@') {
        return head.contains(':')
            || head.contains('~')
            || head.contains('/')
            || head.contains('\\')
            || head.contains('[')
            || head.contains(']')
            || head.contains("MINGW")
            || head.contains("MSYS")
            || head.contains("WSL")
            || head.contains("CYGWIN")
            || head.contains("Git");
    }
    false
}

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

/// 统计字节流里「非控制序列的可打印文本」量，用于区分清屏帧与整屏重绘帧。
///
/// 真清屏帧几乎只有 CSI/OSC 控制序列 + 末尾一行提示符；ConPTY 在 resize 或
/// 输出高峰时的整屏重绘会把目录名、命令输出等实际内容一起重画，文本量明显更大。
/// CSI 形态（`ESC[` + 参数/中间字节 + 0x40..=0x7E 终字节）整段跳过；
/// 其它 ESC 形态只跳过 ESC 与其后一个字节（OSC 标题正文会被计入，量很小）；
/// CR/LF/TAB 等控制字符不算内容，其余字节按可打印文本计数。
fn visible_text_len(bytes: &[u8]) -> usize {
    let mut i = 0;
    let mut n = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == 0x1b {
            if i + 1 < bytes.len() && bytes[i + 1] == b'[' {
                i += 2;
                while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            } else if i + 1 < bytes.len() {
                i += 2;
            } else {
                i += 1;
            }
        } else if b < 0x20 || b == 0x7f {
            i += 1;
        } else {
            n += 1;
            i += 1;
        }
    }
    n
}

/// 是否为「清屏重绘帧」（用于主动清 scrollback 的兜底）。
///
/// 不要求 `ESC[3J`：部分 TERM / `clear` 变体
/// （`clear -x`、`tput clear`、不带 E3 能力的远端）只发 `ESC[2J` + 逐行刷屏，
/// alacritty 的 ED2 只把可见区滚进历史，旧内容会原样保留；而即使带 ED3，
/// 同包内 24 组 `\e[K\r\n` 又会在历史清空后重新滚出一屏空白历史。
/// 因此识别到「ED2/ED3 + ≥8 组逐行刷屏」的帧后，在包末统一清一次历史。
///
/// 附加两道护栏：真清屏帧是几百字节、几乎全是控制序列的短包。大量输出或
/// 带实际内容的整屏重绘帧会在长度/可见文本量上远超阈值，不能被当成清屏 ——
/// 否则用户输出超过 scrollback 上限时，历史会被整段清空、行号从 1 重新开始。
fn is_clear_redraw(bytes: &[u8]) -> bool {
    if bytes.len() > 2048 || visible_text_len(bytes) > 200 {
        return false;
    }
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
    bytes.windows(4).any(|w| w == b"\x1b[2J" || w == b"\x1b[3J")
}

/// 把未被识别为清屏帧的 `ESC[3J`（ED3：清可见区 + 清 scrollback）等长替换为
/// `ESC[0K`（EL0：只清当前行光标右侧）。
///
/// 动机：ConPTY 在大量输出 / 整屏重绘时也会发 ED3，alacritty 按标准语义会直接
/// `grid.clear_history()`，用户没执行 clear 也会丢掉全部回滚历史、行号从 1 重来。
/// 等长替换不改变字节流长度与后续 CUP 绝对坐标的偏移；EL0 在光标位于行首时几乎
/// 无副作用，逐行刷屏帧本身会完成可见区清空。
///
/// 真清屏帧（`is_clear_redraw` 命中）不做替换，ED3 仍按标准语义清空 scrollback；
/// UI 主动清屏走 `clear_screen()`，字节直接进 parser，也不经过本函数。
/// 返回 None 表示没有 ED3，调用方直接用原切片，避免热路径额外分配。
fn downgrade_saved_clear(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.windows(4).any(|w| w == b"\x1b[3J") {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"\x1b[3J") {
            out.extend_from_slice(b"\x1b[0K");
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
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
    /// 本批输出中换行符（`\n`）的个数：满回滚后 `history_size` 被钳住、alacritty 的 ring buffer
    /// 只 rotate 不增长，无法从公开 API 得知推进了多少行；换行数是其近似推进量，供 snapshot
    /// 同步 `line_times` 头部淘汰用（见 DEF-02）。仅在实时底部时统计，回看历史时 alacritty 只
    /// 增加 display_offset 不产生新行，故不计。每帧 snapshot 后清零。
    pending_newlines: usize,
    /// 编码切换重放中：重放只为按新编码重绘字符，行的到达时间语义不变，期间暂停时间戳打标
    /// 与满回滚补偿（见 DEF-08）
    replaying: bool,
    /// 是否已收到真实命令输出（区别于启动提示符）：只在启动阶段清理 ConPTY `ESC[2J` 多推入
    /// 的空白历史（DEF-04）；一旦有真实输出就关闭清理窗口，避免误删用户历史
    seen_real_output: bool,
    /// 清屏代次：每次 `reset_after_clear()` 自增，随快照透出给前端清理按绝对行号登记的
    /// 命令组/粗体段/字符高亮（否则 `clear`/`cls` 后旧输出区间会拖到新提示符，竖线错乱）
    clear_seq: u32,
    /// 诊断用会话标识（多 tab 时区分日志来源）；空串表示未设置
    trace_id: String,
    /// resize 后等待 ConPTY 重绘帧的截止时间（None = 无需等待）。
    ///
    /// resize 与 ConPTY 回传的整屏重绘帧之间，我们的 grid 只有「本地按新尺寸重排」
    /// 的中间态，与 ConPTY 缓冲区并不一致；此时推快照会把这份中间态画到屏幕上
    /// （表现为拖拽/最大化瞬间的排版错乱）。故 resize 后先等 ConPTY 的重绘帧到达。
    await_repaint_until: Option<Instant>,
    /// resize 后清理「重复残行」的自愈窗口截止时间（None = 无需自愈）。
    ///
    /// ConPTY（conhost）reflow 与 shell（readline）重画语义冲突会在缓冲区里留下
    /// 一段重复内容，详见 `heal_resize_remnant`。
    resize_heal_until: Option<Instant>,
    /// 是否启用残影自愈。默认 true（交互式 tab 需要清理 readline 重画残影）。
    /// 群发会话（bc_ 前缀）关闭：其命令是一次性输出（ls 等），无 readline 重画，
    /// 而宽泛的前缀匹配会把相似的正常输出行（重复 ls 目录列表）误判为残影清空，
    /// 造成空行位置随机（用户实测）。
    resize_heal_enabled: bool,
    /// 最近一次收到 PTY 输出的时刻：自愈需等输出静默后判定（见 RESIZE_HEAL_SETTLE）
    last_output_at: Option<Instant>,
    /// 当前这批输出静默后是否已做过一次自愈判定（避免同一稳定画面反复强制重推快照）；
    /// 收到新输出即复位，让晚到的重绘帧静默后还能再判定一次（窗口内可重试）
    heal_checked: bool,
    /// PTY 输出解码编码：默认 UTF-8（vte 直接按 UTF-8 解析）。
    /// 状态栏手动切换后（如 GBK/Big5），`feed_bytes` 先把字节转码成 UTF-8 再喂解析器。
    decode_encoding: &'static Encoding,
    /// 转码解码器（跨包保存状态：多字节字符被拆到两个 read 边界也不会出错）
    decoder: Decoder,
    /// 回滚行数上限：切换编码重建 grid 时复用（见 `set_encoding`）
    history: usize,
    /// 最近收到的原始 PTY 输出包（未解码）：切换编码时按原包边界重放，
    /// 让切换前的画面按新编码重新渲染；超限时整包丢弃最旧的（保留最新一包）
    raw_out: VecDeque<Vec<u8>>,
    /// `raw_out` 的总字节数（用于限流，避免每次求和）
    raw_out_len: usize,
    /// ConPTY 折行推断：Windows 本机会话由 ConPTY 自行按列宽折行并输出显式 CRLF，
    /// grid 行末不会带 alacritty `WRAPLINE`；开启后把「末列非空白」的满行也视为折行首段，
    /// 供前端内容配色拼接续行（原始 PTY / SSH 保持关闭，只认 `WRAPLINE` 权威标记）
    infer_conpty_wrap: bool,
}

/// 本行是否因行宽自动折到下一行。
///
/// 原始 PTY 由 alacritty 自动折行，行末单元带 `WRAPLINE`（宽字符占位格也保留该标记），
/// 以该标记为准、不靠列数猜测——恰好写满 cols 后紧跟 CRLF 的真实换行不带标记。
/// ConPTY 丢失了软折行语义（自行折行后输出显式 CRLF），仅在 `infer_conpty_wrap` 开启时，
/// 以「最后列是实际字符而非空白」推断续行；真实写满整行的极少数边界会与续行等价。
fn row_wraps(grid: &Grid<Cell>, line: Line, cols: usize, infer_conpty_wrap: bool) -> bool {
    if cols == 0 {
        return false;
    }
    let last = &grid[line][Column(cols - 1)];
    if last.flags.contains(Flags::WRAPLINE) {
        return true;
    }
    // 宽字符占位格 c 仍是空格，但代表该行确实写到了末列
    infer_conpty_wrap && (last.c != ' ' || last.flags.contains(Flags::WIDE_CHAR_SPACER))
}

/// 把 grid 某一行的 cell 压缩成颜色游程，跳过双宽字符占位格。
///
/// `snapshot()` 与按行号取行（`fetch_lines`）共用同一实现，保证折叠视口拿到的
/// 文本/颜色与正常快照逐格一致；内部 `take` 转移字符串，不在热路径 clone。
fn row_runs(grid: &Grid<Cell>, line: Line, cols: usize) -> Vec<RunSnapshot> {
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
    runs
}

impl TermState {
    /// 测试专用默认构造（生产走 `new_with_history`，历史行数由配置决定）
    #[cfg(test)]
    pub fn new(cols: u16, rows: u16) -> Self {
        Self::new_with_history(cols, rows, SCROLLBACK_LINES)
    }

    /// 按配置的回滚行数创建（config.scrollbackLines，设置页可调）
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
            pending_newlines: 0,
            replaying: false,
            seen_real_output: false,
            clear_seq: 0,
            trace_id: String::new(),
            await_repaint_until: None,
            resize_heal_until: None,
            resize_heal_enabled: true,
            last_output_at: None,
            heal_checked: false,
            decode_encoding: UTF_8,
            decoder: UTF_8.new_decoder(),
            history,
            raw_out: VecDeque::new(),
            raw_out_len: 0,
            infer_conpty_wrap: false,
        }
    }

    /// 启用/关闭 ConPTY 折行推断（仅 Windows 本机会话由 ConPTY 自行折行且不产生
    /// alacritty `WRAPLINE`；原始 PTY / SSH 保持关闭，避免把恰好写满整行的真实换行并入下一行）。
    pub fn set_conpty_wrap_inference(&mut self, enabled: bool) {
        self.infer_conpty_wrap = enabled;
    }

    /// 切换输出解码编码（状态栏「编码」菜单）；返回规范化编码名。
    ///
    /// 重建 grid 后用 `raw_out` 里的原始字节按新编码重放：只换解码器无法回改已进
    /// grid 的字符，而清屏又会丢掉切换前的画面，所以整屏按新编码重新渲染一遍。
    /// 重放期间终端产生的应答（DSR/DA 等）直接丢弃，不能写回 PTY。
    pub fn set_encoding(&mut self, encoding: &'static Encoding) -> &'static str {
        self.decode_encoding = encoding;
        self.decoder = encoding.new_decoder();
        let (cols, rows) = self.size();
        // 重建 grid：同尺寸、同回滚上限，行时间戳保持不变（重放后行号连续，直接沿用）
        self.term = Term::new(
            Config {
                scrolling_history: self.history,
                ..Config::default()
            },
            &GridSize {
                cols: cols as usize,
                rows: rows as usize,
            },
            self.pty_replies.clone(),
        );
        self.parser = alacritty_terminal::vte::ansi::Processor::new();
        // 按原包边界重放（与实时同一路径、同样的包切分），保证清屏帧/ED3 等判定一致。
        // 重放期间暂停时间戳同步：重放只是把已有输出按新编码重绘一次，并非新到达的行，
        // 若照常打标（尤其重放序列含清屏帧时）会把行时间改写成切换编码这一刻。
        let chunks = std::mem::take(&mut self.raw_out);
        let saved_len = std::mem::take(&mut self.raw_out_len);
        self.replaying = true;
        for chunk in &chunks {
            self.apply_bytes(chunk);
        }
        self.replaying = false;
        self.raw_out = chunks;
        self.raw_out_len = saved_len;
        self.pty_replies.take();
        self.dirty = true;
        encoding.name()
    }

    /// 当前输出解码编码名（仅单元测试断言用，故随测试一起编译）
    #[cfg(test)]
    pub fn encoding_name(&self) -> &'static str {
        self.decode_encoding.name()
    }

    /// 关闭 resize 残影自愈（群发会话专用：一次性命令输出无 readline 重画残影，
    /// 宽泛前缀匹配反而误删正常输出行）。创建会话后、喂字节前调用。
    pub fn disable_resize_heal(&mut self) {
        self.resize_heal_enabled = false;
    }

    /// 设置诊断会话标识（创建会话时调用，仅影响日志）
    pub fn set_trace_id(&mut self, id: &str) {
        self.trace_id = id.to_string();
    }

    /// 当前 grid 尺寸（列, 行）：供注册表在 resize 前判断尺寸是否真的变化。
    pub fn size(&self) -> (u16, u16) {
        let grid = self.term.grid();
        (grid.columns() as u16, grid.screen_lines() as u16)
    }

    /// 请求重推一帧快照（前端组件重挂载后本地没有快照，需要后端主动推一次重绘）。
    ///
    /// 只置脏，不改尺寸、不动 grid：组件重新挂载（如从设置页返回）会再次 create_session，
    /// 此时后台 tab 量不到真实几何、带的是占位尺寸；若借 create 顺带 resize，会把活动 PTY
    /// 缩到占位尺寸、切回时再放大，两次 SIGWINCH 正是 Git Bash 光标漂移的高危来源。
    pub fn request_refresh(&mut self) {
        self.dirty = true;
    }

    /// 诊断日志：带会话标识的 Rust 侧事件
    fn trace(&self, event: impl AsRef<str>) {
        crate::cursor_trace::log("rust", format!("[{}] {}", self.trace_id, event.as_ref()));
    }

    /// 调整 grid 尺寸（alacritty 内部自动重排并保留 scrollback）。
    ///
    /// 变高时 alacritty 的 `grow_lines` 会把 `min(历史行数, 新增行数)` 行从 scrollback
    /// **回拉**进可见区（并下移光标），而 ConPTY 不做这件事：它的缓冲区在缩小时就丢掉了
    /// 这些行，变高后的整屏重绘只画它自己剩下的内容。于是回拉出来的历史（例如刚执行的
    /// `ls -l` 输出）会先显示、随即被重绘抹掉，看起来就是「命令结果没了」。
    ///
    /// 这里把回拉量用 SU（`CSI n S`，主屏会真正滚进 scrollback）推回去，让可见区保持
    /// ConPTY 的顶对齐语义：内容位置不动、空白补在底部，历史仍可滚动查看。SU 不动光标，
    /// 故再补一个 CUP 让光标跟着内容上移，避免中间帧光标落在空行上。
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let old = (self.term.grid().screen_lines(), self.term.columns());
        self.trace(format!(
            "RESIZE_GRID old={}x{} new={}x{}",
            old.1, old.0, cols, rows,
        ));
        // 与 grow_lines 的 from_history 保持一致：行数增量与当前历史行数取小。
        // 但 SU 回推仅限实时底部（offset==0）：回看历史时 alacritty 的 grow_lines 已按
        // lines_added 下调 display_offset，再喂 SU 会二次抬升 offset，把错误行推入历史 /
        // 顶部造出空白历史行（DEF-06 子项2，探针 resize_while_scrolled_* 已复现）。
        let offset = self.term.grid().display_offset();
        let history = self.term.grid().history_size();
        let pulled = if offset == 0 {
            (rows as usize).saturating_sub(old.0).min(history)
        } else {
            0
        };
        self.term.resize(GridSize {
            cols: cols as usize,
            rows: rows as usize,
        });
        if pulled > 0 {
            let point = self.term.grid().cursor.point;
            let row = (point.line.0 - pulled as i32).max(0);
            let seq = format!("\x1b[{}S\x1b[{};{}H", pulled, row + 1, point.column.0 + 1);
            for byte in seq.bytes() {
                self.parser.advance(&mut self.term, byte);
            }
            self.trace(format!("RESIZE_UNPULL lines={} cursor_row={}", pulled, row));
        }
        // resize 与 ConPTY 回传的整屏重绘帧之间，我们的 grid 只有「本地按新尺寸重排」的
        // 中间态，与 ConPTY 缓冲区不一致；此时推快照会把中间态画到屏幕上（拖拽/最大化
        // 瞬间的排版错乱）。先等 ConPTY 的重绘帧到达，期间不推快照。
        self.await_repaint_until = Some(Instant::now() + RESIZE_REPAINT_WAIT);
        // 打开「重复残行」自愈窗口：ConPTY reflow 与 shell 重画语义冲突会留下重复内容。
        // 群发会话（一次性命令输出）已禁用自愈，不打开窗口，避免误删正常输出行。
        if self.resize_heal_enabled {
            self.resize_heal_until = Some(Instant::now() + RESIZE_HEAL_WINDOW);
            // 新的 resize 窗口：允许（也要求）在输出静默后重新做一次自愈判定
            self.heal_checked = false;
        }
        self.dirty = true;
    }

    /// 清理 resize 后 ConPTY reflow 残留的「重复行」。
    ///
    /// 根因（实测 Git Bash + ConPTY，见 `probe_reflow_dup` 探针）：
    /// conhost 在窗口宽度变化时把折行内容**顶对齐**重排（首行留在原行、其余向下延伸），
    /// 而 Git Bash 的 readline 收到 SIGWINCH 后按自己的旧模型把整行**重画一遍**，
    /// 落点比 conhost 的重排结果低 Δ 行（Δ = 折行数变化量）。同一段输入因此在缓冲区里
    /// 出现两份：上半是 conhost 重排留下的首行残影，下半是 readline 重画的完整内容。
    ///
    /// 这里只**清空残影行**、不移动任何内容：清空后我们的坐标系与 ConPTY 仍然一致
    /// （shell 后续输出继续落在正确行），残影原位置留一行空白，正好补上 readline
    /// 那 Δ 行的落差。
    ///
    /// 判定必须足够严格，否则会误删用户真实内容：
    /// 1. 只在 resize 之后的一小段窗口内尝试；
    /// 2. 候选残影行（输入行上方的若干行）的内容必须是「输入行及其下方各行拼接内容」
    ///    的前缀 —— 只有同一段文本被写了两遍时才成立。
    fn heal_resize_remnant(&mut self) {
        if !self.resize_heal_enabled {
            self.resize_heal_until = None;
            return;
        }
        let Some(until) = self.resize_heal_until else {
            return;
        };
        if Instant::now() > until {
            self.resize_heal_until = None;
            return;
        }
        // 回看历史或全屏程序（alt-screen）中不参与自愈：此时画面不是实时命令输入，
        // 清行/挪光标会误删 TUI 内容或打扰用户回看（DEF-19）。
        // 同样标记已判定，避免 apply_bytes 复位后 take_dirty 每 tick 强制重推快照。
        if self.term.grid().display_offset() != 0 || self.term.mode().contains(TermMode::ALT_SCREEN)
        {
            self.heal_checked = true;
            return;
        }
        // 重绘输出必须已静默：ConPTY 整屏重绘分多包到达，在中间态判定会误删内容、挪错光标
        if let Some(t) = self.last_output_at {
            if Instant::now().duration_since(t) < RESIZE_HEAL_SETTLE {
                return;
            }
        }
        // 标记「本窗口已判定过」：即使没命中也不再强制重推快照
        self.heal_checked = true;
        // 取光标行及其上方一个小窗口内的文本（0-based 屏幕行）
        let (cursor_row, texts) = {
            let grid = self.term.grid();
            let cursor_row = grid.cursor.point.line.0;
            if cursor_row < 0 {
                // 光标在回滚历史区（用户正在回看历史）：与 resize 无关，不参与判定
                return;
            }
            let cols = grid.columns();
            let first = (cursor_row as usize)
                .saturating_sub(RESIZE_HEAL_MAX_LINE_ROWS + RESIZE_HEAL_MAX_ROWS);
            let texts: Vec<String> = (first..=cursor_row as usize)
                .map(|r| {
                    let line = Line(r as i32);
                    let mut s = String::with_capacity(cols);
                    for c in 0..cols {
                        let cell = &grid[line][Column(c)];
                        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                            continue;
                        }
                        s.push(cell.c);
                    }
                    s.trim_end().to_string()
                })
                .collect();
            (cursor_row as usize, texts)
        };
        let base = cursor_row + 1 - texts.len(); // texts[0] 对应的屏幕行号
                                                 // 从光标行往上找「输入行的起始行 s」，并检查 s 上方是否存在内容为前缀的残影行
        for s in (0..texts.len()).rev() {
            let line_text: String = texts[s..].concat();
            if line_text.is_empty() {
                continue;
            }
            let max_k = s.min(RESIZE_HEAL_MAX_ROWS);
            for k in 1..=max_k {
                let remnant: String = texts[s - k..s].concat();
                if remnant.is_empty() {
                    continue;
                }
                if line_text.starts_with(&remnant) {
                    // 命中：清空这 k 行残影（只清内容，不动行序，坐标系保持不变）
                    let start = (base + s - k) as i32;
                    self.term
                        .grid_mut()
                        .reset_region::<Color, _>(Line(start)..Line(start + k as i32));
                    self.resize_heal_until = None;
                    self.dirty = true;
                    self.trace(format!("RESIZE_HEAL rows={} start={}", k, start));
                    return;
                }
            }
        }
        // 场景 2：readline 收到 SIGWINCH 后，先把输入行的 `$` 画在原位置，再按 DSR 回执
        // 把整段提示符重画到下方；旧位置只剩单独一行提示符尾字符（Git Bash 的 `$`），
        // 与下方新提示符之间隔着一行被清空的空白。此时残影是下方内容的【尾部】而非
        // 头部，上面的前缀判定清不掉，实测切 tab 后会多出一行 `$`。
        // 规则从严：残影行必须是同尾字符的提示符（单字符或完整提示符行）、紧邻其下是空行、
        // 再往下存在真正的提示符文本（长度 > 1），且仅在 resize 后 800ms 窗口内生效，
        // 避免误删正常输出。
        let last_trimmed = texts.last().map(|s| s.trim()).unwrap_or("");
        if is_prompt_line(last_trimmed) {
            let last_tail = prompt_tail_char(last_trimmed);
            for r in (0..texts.len().saturating_sub(1)).rev() {
                let candidate = texts[r].trim();
                // 残影必须是同尾字符的提示符行（旧位置可能只剩单字符 `$`，也可能是整串旧提示符）
                if !is_prompt_line(candidate) || prompt_tail_char(candidate) != last_tail {
                    continue;
                }
                // 残影下方必须紧跟一个空行（被清空的旧提示符文本行）
                if !texts.get(r + 1).map(|s| s.is_empty()).unwrap_or(false) {
                    continue;
                }
                // 空行之后必须还有真实提示符文本，否则可能只是正常的多行提示符
                let has_prompt_text = texts
                    .get(r + 2..)
                    .map(|rest| rest.iter().any(|s| s.trim().len() > 1))
                    .unwrap_or(false);
                if !has_prompt_text {
                    continue;
                }
                let start = (base + r) as i32;
                self.term
                    .grid_mut()
                    .reset_region::<Color, _>(Line(start)..Line(start + 1));
                self.resize_heal_until = None;
                self.dirty = true;
                self.trace(format!("RESIZE_HEAL_PROMPT_TAIL row={start}"));
                return;
            }
        }
        // 场景 3：光标没跟上内容。ConPTY 重排 + readline 按 DSR 重画后，可能出现
        // 「提示符已画在光标下方的两行里，光标却停在上面一行孤立的 `$` 后面」。
        // 光标位置是本地 grid 推算的，此时它比真实内容落后，静置后不会自愈。
        self.heal_cursor_desync();
    }

    /// resize 后修复「光标停在内容上方」的脱节（见场景 3）。
    /// 只在 resize 自愈窗口内调用，规则从严，避免干扰正常命令输出：
    ///
    /// - 光标行必须是空行或提示符行（单字符提示符尾，或带主机/路径的完整提示符）；
    /// - 光标下方最靠底的非空行必须是提示符行，且与光标行同尾字符（旧提示符残影/完整提示符均可）；
    /// - 两者相距不超过 4 行，中间至少一行空白、至多一条其他非空行（如两行提示符的首行）；
    /// - 仅实时底部、非 alt-screen（回看历史或全屏程序不参与）。
    ///
    /// 命中后清掉光标行残影，并把光标移到下方提示符末尾。
    fn heal_cursor_desync(&mut self) {
        if self.term.grid().display_offset() != 0 {
            return;
        }
        let rows = self.term.grid().screen_lines() as i32;
        let cur_row = self.term.grid().cursor.point.line.0;
        if cur_row < 0 || cur_row >= rows {
            return;
        }
        let cur_text = screen_row_text(self.term.grid(), Line(cur_row));
        if !cur_text.is_empty() && !is_prompt_line(&cur_text) {
            return;
        }
        // 光标下方最靠底的非空行（重画后的真实提示符目标行）
        let mut below: Option<(i32, String)> = None;
        for r in (cur_row + 1..rows).rev() {
            let text = screen_row_text(self.term.grid(), Line(r));
            if !text.is_empty() {
                below = Some((r, text));
                break;
            }
        }
        let Some((tail_row, tail_text)) = below else {
            return;
        };
        if !is_prompt_line(&tail_text) {
            return;
        }
        // 光标行非空时只要求同为提示符且尾字符一致：旧位置可能是单字符 `$`，
        // 下方是新画出的完整 `user@host MINGW64 ~ $`（或两行提示符的 `$` 行）。
        if !cur_text.is_empty() && prompt_tail_char(&cur_text) != prompt_tail_char(&tail_text) {
            return;
        }
        if tail_row - cur_row > RESIZE_HEAL_MAX_ROWS as i32 {
            return;
        }
        // 中间必须「至少一行空白 + 最多一条提示符文本」，否则可能是正常的多行输出
        let (mut nonempty, mut blank) = (0, 0);
        for r in cur_row + 1..tail_row {
            if screen_row_text(self.term.grid(), Line(r)).is_empty() {
                blank += 1;
            } else {
                nonempty += 1;
            }
        }
        if blank == 0 || nonempty > 1 {
            return;
        }
        // 清掉光标行残留的旧提示符（内容已在下方的重画结果里）
        if !cur_text.is_empty() {
            self.term
                .grid_mut()
                .reset_region::<Color, _>(Line(cur_row)..Line(cur_row + 1));
        }
        // 光标移到末行末尾：馈入 CUP，让本地 grid 与内容重新对齐
        let col = screen_row_used_cols(self.term.grid(), Line(tail_row));
        let seq = format!("\x1b[{};{}H", tail_row + 1, col + 1);
        for byte in seq.bytes() {
            self.parser.advance(&mut self.term, byte);
        }
        self.resize_heal_until = None;
        self.dirty = true;
        self.trace(format!(
            "RESIZE_HEAL_CURSOR from={} to={} col={}",
            cur_row, tail_row, col,
        ));
    }

    /// 喂入 PTY 输出字节（vte 的 advance 整包处理，终端 VT 解析的标准路径）。
    ///
    /// ConPTY 的输出原样交给 alacritty：Git Bash 提示符前的换行是 PS1 自带的真实输出，
    /// 无需也不应在字节层做任何归一化。
    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        self.record_raw(bytes);
        self.apply_bytes(bytes);
    }

    /// 记录原始输出供编码切换重放（只保留最近 `RAW_REPLAY_LIMIT` 字节）。
    fn record_raw(&mut self, bytes: &[u8]) {
        self.raw_out.push_back(bytes.to_vec());
        self.raw_out_len += bytes.len();
        // 整包丢弃最旧的，且至少保留最新一包（否则超大单包会把缓冲清空）
        while self.raw_out_len > RAW_REPLAY_LIMIT && self.raw_out.len() > 1 {
            if let Some(dropped) = self.raw_out.pop_front() {
                self.raw_out_len -= dropped.len();
            }
        }
    }

    /// 解码 + 喂解析器（实时与编码切换重放共用同一条路径，保证重放结果与实时一致）。
    fn apply_bytes(&mut self, bytes: &[u8]) {
        // 记录最近输出时刻：resize 自愈要等重绘输出静默后再判定（见 RESIZE_HEAL_SETTLE）
        self.last_output_at = Some(Instant::now());
        // 新输出意味着画面可能刚发生变化（晚到的重绘帧）：本窗口内允许静默后再做一次自愈判定，
        // 不再被此前的 heal_checked 锁死（DEF-19）
        self.heal_checked = false;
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
        let clear_frame = is_clear_redraw(bytes);
        // 收到 PTY 输出即认为 ConPTY 的重绘帧已到达：解除「等待重绘」状态，
        // 快照可以正常推送（此前推的是本地重排的中间态）
        self.await_repaint_until = None;
        // 非清屏帧里的 ED3 降级为 EL0：ConPTY 在大量输出 / 整屏重绘时也会发 ED3，
        // 原样交给 alacritty 会按标准语义清空整个 scrollback（用户没执行 clear 也丢历史）。
        // 真清屏帧保留 ED3，由下面的 reset_after_clear() 统一复位历史与行号。
        let guarded = if clear_frame {
            None
        } else {
            downgrade_saved_clear(bytes)
        };
        let stream: &[u8] = guarded.as_deref().unwrap_or(bytes);
        // 统计本批换行数：满回滚后 alacritty 的 ring buffer 只 rotate、history_size 不再增长，
        // 公开 API 无法得知推进行数，换行数是其近似值（实时底部每 `\n` 基本对应一行滚动）。
        // 清屏帧的 `\n` 是逐行刷屏而非内容推进，重放则不是新到达的行，均不计。
        if !self.replaying && !clear_frame {
            let n = stream.iter().filter(|&&b| b == b'\n').count();
            self.pending_newlines = self.pending_newlines.saturating_add(n);
            // 启动提示符文本很短，真实命令输出远超阈值；一旦出现即关闭启动清理窗口。
            // 清屏帧的逐行刷屏不计，重放也不是新到达的输出。
            if visible_text_len(stream) > STARTUP_REAL_OUTPUT_TEXT {
                self.seen_real_output = true;
            }
        }
        if self.decode_encoding == UTF_8 {
            for byte in stream {
                self.parser.advance(&mut self.term, *byte);
            }
        } else {
            // 非 UTF-8 输出（状态栏手动切换，如 GBK/Big5）：先转码成 UTF-8 再喂解析器。
            // 解码器保留跨包状态，多字节字符被拆到两次 read 之间也不会变成乱码。
            let mut text = String::with_capacity(stream.len() * 3 + 8);
            let mut src = stream;
            while !src.is_empty() {
                let (result, read, _had_errors) =
                    self.decoder.decode_to_string(src, &mut text, false);
                src = &src[read..];
                if result == encoding_rs::CoderResult::OutputFull {
                    // 输出缓冲不够（异常字节会膨胀成 U+FFFD）：扩容后继续消费剩余输入
                    text.reserve(src.len() * 3 + 8);
                    continue;
                }
                break;
            }
            for byte in text.as_bytes() {
                self.parser.advance(&mut self.term, *byte);
            }
        }
        self.discard_startup_blank_history();
        // 清屏重绘帧兜底：ED2 只把可见区滚进历史（不清），ED3 虽会清但又被同包的
        // 逐行刷屏重新滚出一屏空白历史。两者都会让 clear 之后仍可回看旧内容/空白行，
        // 视口首行行号仍停在上限+1。识别到该帧就在包末统一清一次，与 clear_screen() 等价。
        if clear_frame {
            self.reset_after_clear();
        }
        if interesting {
            let grid = self.term.grid();
            self.trace(format!(
                "AFTER cy={} cx={} off={} hist={} rows={}",
                grid.cursor.point.line.0,
                grid.cursor.point.column.0,
                grid.display_offset(),
                grid.history_size(),
                grid.screen_lines(),
            ));
        }
        self.dirty = true;
    }

    /// 丢弃会话启动时 alacritty 多推入 scrollback 的空白行（最多 2 行）。
    ///
    /// 成因：cmd/ConPTY 启动固定发 `ESC[2J`（= ClearMode::All），alacritty 的
    /// `Grid::clear_viewport` 在空屏上仍会「至少上滚 1 行」，把 1 行空白推进 scrollback。
    /// 此后任意向上滚动都会露出这行空白，使可见内容整体下移一行、光标相对错位。
    ///
    /// 安全条件：处于实时底部、历史 1~2 行且每行都是纯默认空白（全空格且无属性修饰），
    /// 且尚未收到真实命令输出（DEF-04）。真实输出产生的内容行不全空白，自然不会命中。
    ///
    /// 不再要求「可见区全空」：DEF-04 的触发场景正是 `ESC[2J` 与 shell 首段提示符同包
    /// 到达，可见区已有提示符文本，旧条件使清理窗口被永久错过，滚动条一启动就出现。
    /// 启动阶段行号尚未被命令粗体/搜索引用，清理后 `snapshot()` 按 `total` 长度差同步
    /// 收敛 `line_times` / `prev_max`，不留时间戳错位。
    fn discard_startup_blank_history(&mut self) {
        let (offset, hist, cols) = {
            let grid = self.term.grid();
            (grid.display_offset(), grid.history_size(), grid.columns())
        };
        if self.seen_real_output || offset != 0 || hist == 0 || hist > 2 {
            return;
        }
        let history_blank = {
            let grid = self.term.grid();
            (1..=hist).all(|i| {
                let line = Line(-(i as i32));
                (0..cols).all(|c| {
                    let cell = &grid[line][Column(c)];
                    cell.c == ' ' && cell.flags.is_empty()
                })
            })
        };
        if !history_blank {
            return;
        }
        self.term.grid_mut().clear_history();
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
        // 重放期间的清屏帧只为按新编码重绘字符，行到达时间语义不变：保留时间戳与最大行号，
        // 否则切编码后同一条内容的 timestamp 会被改写为重放时刻（DEF-08）。
        if !self.replaying {
            // 正常清屏：历史与屏幕同时清空，行时间戳与最大行号回初始态，
            // 否则后续输出会落在旧行号区间而不被打时间戳
            self.line_times.clear();
            self.prev_max_line_no = 0;
        }
        self.pending_newlines = 0;
        self.clear_seq = self.clear_seq.saturating_add(1);
        self.dirty = true;
    }

    /// 诊断用：屏幕各行文本摘要（仅非空行，`>` 标记光标行，单行截断 60 字）。
    ///
    /// 临时埋点：定位「缩放后再切窗口」时 grid 里残留的脏字符（如行中间多出的 `$`）。
    /// 只在 resize 后调用，`||` 分隔多行。
    pub fn screen_digest(&self) -> String {
        let grid = self.term.grid();
        let rows = grid.screen_lines();
        let cols = grid.columns();
        let cursor_row = grid.cursor.point.line.0;
        let mut out = String::new();
        for row in 0..rows {
            let line = Line(row as i32);
            let mut text = String::new();
            for col in 0..cols {
                let cell = &grid[line][Column(col)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                text.push(cell.c);
            }
            let trimmed = text.trim_end();
            if trimmed.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str(" || ");
            }
            out.push_str(&format!(
                "{}{}|{}",
                if row as i32 == cursor_row { ">" } else { "" },
                row,
                trimmed.chars().take(60).collect::<String>()
            ));
        }
        out
    }

    /// 取走 dirty 标志（读后即清，term_task 每 tick 一次）
    ///
    /// resize 后仍在等待 ConPTY 重绘帧时保持置脏并返回 false：这一帧的 grid 只是
    /// 本地重排的中间态，推给前端会把拖拽/最大化瞬间的错位画面显示出来。
    pub fn take_dirty(&mut self) -> bool {
        if let Some(until) = self.await_repaint_until {
            if Instant::now() < until {
                // 还没等到 ConPTY 的重绘帧：保持置脏，等下一帧再推
                return false;
            }
            // 超时（shell 恰好无输出）：照常推，避免画面冻结
            self.await_repaint_until = None;
        }
        // resize 自愈：重绘输出静默后**强制**再推一帧，让 heal 在稳定画面上判定一次。
        // 否则最后一包重绘与本判定同 tick（未静默而跳过），之后无新输出、dirty 已清，
        // 自愈永远不会真正执行。
        if !self.heal_checked {
            if let Some(until) = self.resize_heal_until {
                if Instant::now() < until {
                    let settled = self
                        .last_output_at
                        .map(|t| Instant::now().duration_since(t) >= RESIZE_HEAL_SETTLE)
                        .unwrap_or(false);
                    if settled {
                        self.dirty = true;
                    }
                }
            }
        }
        std::mem::take(&mut self.dirty)
    }

    pub fn term(&self) -> &Term<PtyReplies> {
        &self.term
    }

    /// 取光标所在行的可见文本（去尾部空白）写入复用缓冲，供密码提示识别。
    ///
    /// 只在会话任务「本 tick 有输出」时调用，且缓冲由调用方跨 tick 复用，
    /// 不在 16ms 热路径上反复分配。
    pub fn cursor_line_text_into(&self, buf: &mut String) {
        let grid = self.term.grid();
        row_text_into(grid, grid.cursor.point.line, buf);
    }

    /// 是否处于 alt-screen（vim / less / top 等全屏程序）。
    /// 全屏程序的光标行常是随机内容，参与密码提示识别会频繁误弹，识别侧直接跳过。
    pub fn is_alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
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
        // 快照前先清理 resize 残留的重复行（ConPTY reflow 顶行残影）
        self.heal_resize_remnant();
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
            let runs = row_runs(grid, line, cols);
            // 绝对内容行号：窗口行对应的 grid Line 索引平移到 [1, history_size+rows]
            let line_no = (((window_top + row as i32) + history_size as i32 + 1).max(0)) as u32;
            line_nos.push(line_no);
            lines.push(LineSnapshot {
                row,
                runs,
                line_no,
                wrapped: row_wraps(grid, line, cols, self.infer_conpty_wrap),
                timestamp: 0,
            });
        }
        // 取光标、alt-screen 与鼠标上报模式（仍处 grid 不可变借用阶段）
        let cursor = grid.cursor.point;
        let mode = self.term.mode();
        let is_alt = mode.contains(TermMode::ALT_SCREEN);
        // alacritty 已解析 DECSET/DECRST 鼠标模式，这里只把位状态透出给前端：
        // bit0=上报开启(1000/1002/1003)，bit1=SGR 1006，bit2=拖拽 1002，
        // bit3=任意移动 1003，bit4=UTF8 1005（前端未实现，遇到时退回本地选择）。
        let mouse_mode = {
            let mut bits = 0u8;
            if mode.intersects(TermMode::MOUSE_MODE) {
                bits |= 1;
            }
            if mode.contains(TermMode::SGR_MOUSE) {
                bits |= 2;
            }
            if mode.contains(TermMode::MOUSE_DRAG) {
                bits |= 4;
            }
            if mode.contains(TermMode::MOUSE_MOTION) {
                bits |= 8;
            }
            if mode.contains(TermMode::UTF8_MOUSE) {
                bits |= 16;
            }
            bits
        };

        // 第二阶段：维护行时间戳（回填到 lines）。
        // alt-screen：主/次 grid 共用同一份 line_times，进 alt 时活动 grid 切为 history_size==0
        // 的次屏，二者 total 量纲完全不同；照常同步会把主屏历史整体 drain 掉，退出后 resize 全 0
        // （DEF-03）。alt 期间完全跳过同步、可见行时间戳保持 0（前端 alt 本就不画 gutter）。
        if is_alt {
            self.pending_newlines = 0;
        } else {
            let total = history_size + rows;
            // 已写入内容行的上界 = 光标行 line_no。光标下方从未写入的留白行保持 0，即便回看时
            // 它们进入视口也不会被画出时间/行号（DEF-01）。注意用光标行而非 rows：未满屏时
            // cursor_y < rows-1，下方留白不应被打标。
            let new_bottom = (history_size + cursor.line.0.max(0) as usize + 1) as u32;

            if self.line_times.len() > total {
                let drained = self.line_times.len() - total;
                self.line_times.drain(0..drained);
                self.prev_max_line_no = self.prev_max_line_no.saturating_sub(drained as u32);
            } else if self.line_times.len() < total {
                self.line_times.resize(total, 0);
            }

            // 取巧方案：不逐行记时，只在有输出的 dirty tick 取一次 now（批次时间）；并给「本次
            // 产生的所有行」打时间戳——含已滚入历史区、当前不可见的行。否则一次性大量输出时中间
            // 行从未进入可见窗口，滚动看历史就「只有最后一屏有」。同一 tick 多行时间一致。
            let now = || {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0)
            };

            if new_bottom > self.prev_max_line_no {
                // 常规推进：line_no 上界增长（未满回滚 / 内容增加），给这些新行打当前时间。
                let now = now();
                for ln in (self.prev_max_line_no + 1)..=new_bottom {
                    let idx = ln as usize - 1;
                    if idx < self.line_times.len() {
                        self.line_times[idx] = now;
                    }
                }
                self.prev_max_line_no = new_bottom;
            } else if offset == 0
                && self.history > 0
                && history_size >= self.history
                && self.pending_newlines > 0
                && !self.replaying
            {
                // 满回滚补偿：history_size 被配置上限钳住、line_no 上界不再增长，但 alacritty 的
                // ring buffer 实际已 rotate，旧行被淘汰、新行进入。公开 API 不暴露 rotate 行数，
                // 以本批换行数 k 作为推进量近似（实时底部每个 \n 基本对应一行滚动）：line_times
                // 跟着内容左移 k 行，末 k 行打当前时间（DEF-02）。这样「时间跟着内容走」，旧行
                // 保留其产生时间，新行拿到到达时间。
                let k = self.pending_newlines.min(total);
                let now = now();
                self.line_times.drain(0..k);
                self.line_times.resize(total, 0);
                for ln in (total - k + 1)..=total {
                    self.line_times[ln - 1] = now;
                }
            }
            self.pending_newlines = 0;

            // 回填可见行时间戳（时间戳随 line_no 与 grid 内容对齐）
            for (ln, ls) in line_nos.iter().zip(lines.iter_mut()) {
                let idx = (*ln as usize).saturating_sub(1);
                ls.timestamp = if idx < self.line_times.len() {
                    self.line_times[idx]
                } else {
                    0
                };
            }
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
            mouse_mode,
            clear_seq: self.clear_seq,
            lines,
        }
    }

    /// 按绝对内容行号取行（颜色游程 + 时间戳），供前端折叠视图补齐当前快照窗口之外的行。
    ///
    /// 参数：
    /// - `line_nos`：1-based 绝对行号（与快照 `line_no` 同源）；越界行直接忽略，
    ///   重复行号原样返回（由调用方按需索引）。
    ///
    /// 返回：仅包含合法行号的 `FetchedLine`，按入参顺序排列。
    ///
    /// 约束：只读 grid，不改滚动偏移、不改 dirty、不触碰时间戳同步状态；调用方
    /// 每次只应传视口缺失的少量行（`SessionRegistry::fetch_lines` 会限制批量上限）。
    pub fn fetch_lines(&self, line_nos: &[u32]) -> Vec<FetchedLine> {
        let grid = self.term.grid();
        let cols = grid.columns();
        let rows = grid.screen_lines();
        let history_size = grid.history_size();
        let max_line_no = history_size + rows;
        let mut out = Vec::with_capacity(line_nos.len());
        for &line_no in line_nos {
            // 行号 1..=history_size+rows 对应 grid Line(-history_size)..Line(rows)
            if line_no == 0 || (line_no as usize) > max_line_no {
                continue;
            }
            let grid_line = line_no as i32 - 1 - history_size as i32;
            let runs = row_runs(grid, Line(grid_line), cols);
            out.push(FetchedLine {
                line_no,
                runs,
                wrapped: row_wraps(grid, Line(grid_line), cols, self.infer_conpty_wrap),
                timestamp: 0,
            });
        }
        // grid 借用结束后再回填时间戳（与 line_times 字段不重叠借用）
        for line in out.iter_mut() {
            let idx = line.line_no as usize - 1;
            if let Some(&ts) = self.line_times.get(idx) {
                line.timestamp = ts;
            }
        }
        out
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
    /// 本行是否因行宽自动折到下一行（alacritty WRAPLINE 或 ConPTY 满行推断）：前端据此把折行链当一条逻辑行做内容着色
    pub wrapped: bool,
    /// 该行内容到达时间（毫秒，Unix epoch；0=早于统计起点/未知）
    pub timestamp: i64,
}

/// 按行号取回的单行（折叠视图补充行缓存用）：不含 `row`，由前端按 line_no 定位
#[derive(Serialize, Clone)]
pub struct FetchedLine {
    /// 1-based 绝对内容行号（与 LineSnapshot::line_no 同源）
    pub line_no: u32,
    pub runs: Vec<RunSnapshot>,
    /// 本行是否因行宽自动折到下一行（与 LineSnapshot::wrapped 同源）
    pub wrapped: bool,
    /// 该行内容到达时间（毫秒，Unix epoch；0=未知/alt 期间）
    pub timestamp: i64,
}

/// `term_fetch_lines` 的返回载荷
#[derive(Serialize, Clone)]
pub struct TermLines {
    pub session_id: String,
    pub lines: Vec<FetchedLine>,
}

/// 终端快照（Tauri event `session.output` 的 payload）
#[derive(Serialize, Clone)]
pub struct TermSnapshot {
    pub session_id: String,
    pub cols: usize,
    pub rows: usize,
    /// 光标列（0 起）
    pub cursor_x: usize,
    /// 光标行（实时底部 grid 坐标系）；屏上行 y = cursor_y + display_offset
    /// （回看历史时视口整体上移，光标随之下移可能移出视口）
    pub cursor_y: i32,
    /// 当前向上滚动行数（0=实时底部；负 Line 索引 = 历史区，前端滚动条定位用）
    pub display_offset: usize,
    /// 回看历史实际行数（滚动条长度比例；0=无历史不显示滚动条）
    pub history_rows: usize,
    /// 是否处于 alt-screen（应用模式，如 top/vim/less）：前端据此隐藏行号/时间
    pub is_alt: bool,
    /// 鼠标上报模式位：bit0=开启, bit1=SGR1006, bit2=拖拽1002, bit3=任意移动1003, bit4=UTF8_1005(不支持)
    pub mouse_mode: u8,
    /// 清屏代次：每次真正清屏（UI 清屏或识别到 clear/cls 重绘帧）递增；
    /// 前端据此清理按绝对行号登记的命令组/竖线/字符高亮，避免旧区间贴到新画面
    pub clear_seq: u32,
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

/// 导出一个会话的完整缓冲区为纯文本：历史区 + 可见区逐行拼接，`\n` 分隔。
///
/// 与 `build_full_buffer` 同一遍历顺序与字符口径（跳过双宽字符占位格、裁行尾空白），
/// 区别是直接拼进一个 String：导出是用户点击触发的冷路径，不必为每行各建 String 再 join
/// 二次拷贝（10 万行 scrollback 时差别明显）。
///
/// 行尾空白（未使用格的空格 / NUL 填充）与整体尾部空行都不写出：终端底部通常是整片空白格，
/// 导出后拖一堆空行只会在编辑器里浪费滚动。
///
/// # 返回
/// `(文本, 行数)`，行数按裁剪后的内容计。
pub fn build_export_text(term: &Term<PtyReplies>) -> (String, usize) {
    let grid = term.grid();
    let cols = grid.columns();
    let rows = grid.screen_lines();
    let hist = grid.history_size();
    // 预估容量按平均每行 64 字符，避免超大 scrollback 反复扩容
    let mut text = String::with_capacity((hist + rows).saturating_mul(64));
    // 已写行数 / 裁掉尾部空行后保留的行数（中间的空行要保留，只有整体尾部才裁）
    let mut pushed_lines = 0usize;
    let mut kept_lines = 0usize;
    // 最后一个非空行末尾偏移：整体尾部空行据此裁掉
    let mut keep_end = 0usize;
    for l in -(hist as i32)..(rows as i32) {
        let line = Line(l);
        let line_start = text.len();
        for c in 0..cols {
            let cell = &grid[line][Column(c)];
            // 占位格跳过，否则 CJK 行会混进重复的半角字符
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            text.push(cell.c);
        }
        while text.len() > line_start && matches!(text.as_bytes().last(), Some(b' ') | Some(0)) {
            text.pop();
        }
        let blank = text.len() == line_start;
        text.push('\n');
        pushed_lines += 1;
        if !blank {
            keep_end = text.len();
            kept_lines = pushed_lines;
        }
    }
    text.truncate(keep_end);
    (text, kept_lines)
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

    /// 光标行文本：去尾部空白、跟随光标所在行，供密码提示识别使用。
    #[test]
    fn cursor_line_text_tracks_cursor_row() {
        let mut st = TermState::new(30, 4);
        st.feed_bytes(b"first line\r\nPassword:   ");
        let mut buf = String::new();
        st.cursor_line_text_into(&mut buf);
        assert_eq!(buf, "Password:");
        // 换行后光标离开提示行，取到的是新的空行
        st.feed_bytes(b"\r\n");
        st.cursor_line_text_into(&mut buf);
        assert_eq!(buf, "");
    }

    /// alt-screen（vim / less 等）判定：识别侧据此跳过，避免全屏程序内误弹
    #[test]
    fn alt_screen_is_detected() {
        let mut st = TermState::new(30, 4);
        assert!(!st.is_alt_screen());
        st.feed_bytes(b"\x1b[?1049h");
        assert!(st.is_alt_screen());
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

    /// 折行标记：自动折行后的上一行带 WRAPLINE（wrapped=true）、下一行不带；
    /// 恰好写满 cols 后紧跟 CRLF 不折行，不得误标；fetch_lines 与快照同口径。
    #[test]
    fn wrapped_flag_follows_alacritty_line_wrap() {
        let mut st = TermState::new(10, 3);
        st.feed_bytes(b"/very/long/path\r\n");
        let snap = st.snapshot("p");
        assert!(snap.lines[0].wrapped, "折行首行应标记 wrapped");
        assert!(!snap.lines[1].wrapped, "折行尾行不继续折向下一行");
        assert_eq!(line_text(&snap.lines[0]), "/very/long");
        assert_eq!(line_text(&snap.lines[1]), "/path");
        let line_nos: Vec<u32> = snap.lines.iter().take(2).map(|l| l.line_no).collect();
        let fetched = st.fetch_lines(&line_nos);
        assert_eq!(fetched.len(), 2);
        assert!(fetched[0].wrapped, "fetch_lines 应透传 wrapped");
        assert!(!fetched[1].wrapped);

        let mut exact = TermState::new(10, 3);
        exact.feed_bytes(b"0123456789\r\n");
        let snap = exact.snapshot("p");
        assert!(
            !snap.lines[0].wrapped,
            "原始 PTY 下写满整行后 CRLF 不构成自动折行"
        );
        assert_eq!(line_text(&snap.lines[0]), "0123456789");
    }

    /// ConPTY 会自行按列宽折行并插入显式 CRLF，grid 无 WRAPLINE；启用推断后，
    /// 末列有实际字符的满行应标记 wrapped（下一行续行依赖 prev.wrapped），空白行不误标，
    /// 关闭推断时恢复只看 WRAPLINE。
    #[test]
    fn conpty_wrap_fallback_marks_only_occupied_full_row() {
        let mut st = TermState::new(10, 4);
        st.set_conpty_wrap_inference(true);
        // 模拟 ConPTY 输出：恰好写满 10 列的满行后直接输出显式 CRLF，续行写 5 列
        st.feed_bytes(b"/very/long\r\n/path\r\n\r\n");
        let snap = st.snapshot("p");
        assert!(snap.lines[0].wrapped, "ConPTY 满行应推断为 wrapped");
        assert_eq!(line_text(&snap.lines[0]), "/very/long");
        assert!(!snap.lines[1].wrapped, "续行 /path 未写满不应标 wrapped");
        assert_eq!(line_text(&snap.lines[1]), "/path");
        assert!(!snap.lines[2].wrapped, "空白满格行不应误标 wrapped");
        let line_nos: Vec<u32> = snap.lines.iter().take(3).map(|l| l.line_no).collect();
        let fetched = st.fetch_lines(&line_nos);
        assert!(fetched[0].wrapped);
        assert!(!fetched[1].wrapped);
        assert!(!fetched[2].wrapped);

        let mut off = TermState::new(10, 4);
        off.feed_bytes(b"/very/long\r\n/path\r\n");
        assert!(
            !off.snapshot("p").lines[0].wrapped,
            "未启用推断时只认 WRAPLINE"
        );
    }

    /// 按绝对行号取行必须与快照同源：文本游程一致、越界行号忽略，
    /// 且时间戳与快照回填结果一致（折叠视图取历史行依赖此接口）。
    #[test]
    fn fetch_lines_matches_snapshot_and_ignores_out_of_range() {
        let mut st = TermState::new_with_history(20, 3, 100);
        st.feed_bytes(b"a0\r\na1\r\na2\r\na3\r\na4\r\na5\r\na6\r\n");
        let snap = st.snapshot("p");
        assert!(snap.history_rows > 0, "前置条件：应产生回滚历史");
        let line_nos: Vec<u32> = snap.lines.iter().map(|l| l.line_no).collect();
        let fetched = st.fetch_lines(&line_nos);
        assert_eq!(fetched.len(), snap.lines.len(), "合法行号应全部返回");
        for (snap_line, got) in snap.lines.iter().zip(fetched.iter()) {
            assert_eq!(got.line_no, snap_line.line_no);
            let got_text: String = got.runs.iter().map(|r| r.text.as_str()).collect();
            let snap_text: String = snap_line.runs.iter().map(|r| r.text.as_str()).collect();
            assert_eq!(got_text, snap_text, "行 {} 文本应一致", snap_line.line_no);
            assert_eq!(got.timestamp, snap_line.timestamp, "时间戳应与快照一致");
        }
        // 历史最早行（line_no=1）也能按行号取到，越界行号被忽略
        let history = st.fetch_lines(&[0, 1, 9999, snap.lines[0].line_no]);
        assert_eq!(history.len(), 2, "0 与越界行号应被忽略");
        assert_eq!(history[0].line_no, 1);
        assert_eq!(history[1].line_no, snap.lines[0].line_no);
    }

    /// 切换显示编码：GBK 字节先转成 UTF-8 再进 grid，且被拆到两次 read 的多字节
    /// 字符不能乱码（解码器跨包保持状态）。
    #[test]
    fn gbk_encoding_transcodes_across_split_reads() {
        let mut st = TermState::new(20, 4);
        assert_eq!(st.encoding_name(), "UTF-8");
        assert_eq!(st.set_encoding(encoding_rs::GBK), "GBK");
        // 「中文」的 GBK 编码为 D6 D0 CE C4，故意从字符中间拆成两次写入
        st.feed_bytes(&[0xD6, 0xD0]);
        st.feed_bytes(&[0xCE, 0xC4]);
        assert_eq!(line_text(&st.snapshot("p").lines[0]), "中文");
    }

    /// 变高时 alacritty 的 `grow_lines` 会从 scrollback 回拉内容进可见区，而 ConPTY 不做
    /// 这一步（它变高后只重绘自己剩下的内容）。回拉的行必须推回历史，保持顶对齐，
    /// 否则历史内容会先显示、随后被 ConPTY 的重绘抹掉（实机表现为 `ls -l` 结果消失）。
    #[test]
    fn resize_grow_keeps_screen_top_anchored() {
        let mut st = TermState::new_with_history(20, 3, 100);
        st.feed_bytes(b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n");
        let before = st.snapshot("p");
        assert!(before.history_rows >= 3, "前置条件：应先产生回滚历史");
        let (cursor_x, cursor_y) = (before.cursor_x, before.cursor_y);
        let rows: Vec<String> = before.lines.iter().map(line_text).collect();

        st.resize(20, 6);

        let after = st.snapshot("p");
        assert_eq!(
            after.history_rows, before.history_rows,
            "回拉的行应被 SU 推回历史，历史行数不变"
        );
        assert_eq!(
            (after.cursor_x, after.cursor_y),
            (cursor_x, cursor_y),
            "光标应跟随内容，不随回拉下移"
        );
        for (i, text) in rows.iter().enumerate() {
            assert_eq!(&line_text(&after.lines[i]), text, "第 {i} 行内容应保持原位");
        }
        for line in after.lines.iter().skip(rows.len()) {
            assert_eq!(line_text(line), "", "新增行应为空白（空白补在底部）");
        }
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

    /// 打开未过期的自愈窗口，并把最近输出时间设为已静默（避免测试真实睡眠 48ms）
    fn arm_heal_window(st: &mut TermState, checked: bool) {
        st.resize_heal_until = Some(Instant::now() + Duration::from_secs(1));
        st.last_output_at = Some(Instant::now() - Duration::from_millis(120));
        st.heal_checked = checked;
    }

    /// 构造「光标停在旧提示符行，下方 4 行处重画了新提示符」的错位画面，返回 (旧行, 新行)
    fn feed_desync_screen(st: &mut TermState, prompt: &str) -> (i32, i32) {
        let seq = format!(
            "\x1b[3;1H{prompt}\x1b[7;1H{prompt}\x1b[3;{}H",
            prompt.chars().count() + 1
        );
        st.feed_bytes(seq.as_bytes());
        (2, 6)
    }

    /// DEF-19：提示符识别覆盖完整 Git Bash / PowerShell / CMD 提示符，同时拒绝普通输出
    #[test]
    fn prompt_line_detection_covers_common_shells_without_matching_output() {
        for prompt in [
            "$",
            "user@host MINGW64 ~ $",
            "kermit@DESKTOP MINGW64 /c/Users/kermit $",
            "user@host MINGW64 /c/work (main)$",
            "[root@localhost ~]#",
            "PS C:\\Users\\me>",
            "C:\\Windows\\System32>",
        ] {
            assert!(is_prompt_line(prompt), "应识别为提示符: {prompt}");
        }
        for output in [
            "",
            "normal output",
            "echo $",
            "if (a >",
            "user@host MINGW64 ~",
            "price: 10$",
        ] {
            assert!(!is_prompt_line(output), "不应误识别为提示符: {output}");
        }
    }

    /// DEF-19：完整 Git Bash 提示符下光标停在旧提示符行时，自愈应清旧残影并把光标移到新提示符末尾
    #[test]
    fn heal_cursor_desync_moves_cursor_to_full_gitbash_prompt() {
        let mut st = TermState::new(60, 12);
        let prompt = "user@host MINGW64 ~ $";
        let (old_row, new_row) = feed_desync_screen(&mut st, prompt);
        let before = st.snapshot("p");
        assert_eq!(before.cursor_y, old_row, "前置：光标停在旧提示符行");

        arm_heal_window(&mut st, false);
        let after = st.snapshot("p");
        assert_eq!(after.cursor_y, new_row, "应把光标移到下方新提示符行");
        assert_eq!(after.cursor_x, prompt.len(), "光标应落在提示符末尾");
        assert_eq!(
            line_text(&after.lines[old_row as usize]),
            "",
            "旧提示符残影应被清掉"
        );
        assert_eq!(
            line_text(&after.lines[new_row as usize]),
            prompt,
            "新提示符内容不应被破坏"
        );
    }

    /// DEF-19：PowerShell / CMD 完整提示符同样能识别并自愈
    #[test]
    fn heal_cursor_desync_covers_powershell_and_cmd_prompts() {
        for prompt in ["PS C:\\Users\\me>", "C:\\Windows\\System32>"] {
            let mut st = TermState::new(60, 12);
            let (old_row, new_row) = feed_desync_screen(&mut st, prompt);
            arm_heal_window(&mut st, false);
            let after = st.snapshot("p");
            assert_eq!(after.cursor_y, new_row, "提示符 {prompt} 应自愈到新行");
            assert_eq!(
                after.cursor_x,
                prompt.len(),
                "提示符 {prompt} 光标列应到末尾"
            );
            assert_eq!(line_text(&after.lines[old_row as usize]), "");
        }
    }

    /// DEF-19：窗口内晚到的重绘帧在静默后必须能再次自愈，不被首次 heal_checked 锁死
    #[test]
    fn heal_cursor_desync_retries_after_late_output_within_window() {
        let mut st = TermState::new(60, 12);
        let prompt = "user@host MINGW64 ~ $";
        // 前置：窗口已开且此前静默判定过一次（heal_checked=true），光标停在旧提示符行
        st.feed_bytes(format!("\x1b[3;1H{prompt}\x1b[3;{}H", prompt.len() + 1).as_bytes());
        arm_heal_window(&mut st, true);
        assert_eq!(st.snapshot("p").cursor_y, 2);

        // 晚到的重绘帧：新提示符画在下方 4 行，光标仍被留在旧行；收到输出应复位 heal_checked
        st.feed_bytes(format!("\x1b[7;1H{prompt}\x1b[3;{}H", prompt.len() + 1).as_bytes());
        assert!(st.take_dirty(), "新输出应置脏推快照");
        let early = st.snapshot("p");
        assert_eq!(early.cursor_y, 2, "距最后输出不足 48ms 时不应判定自愈");

        // 输出静默后：即使 dirty 已被上一帧清空，也要强制再推一帧完成重试
        st.last_output_at = Some(Instant::now() - Duration::from_millis(120));
        assert!(st.take_dirty(), "窗口内新输出静默后应再次强制推帧重试");
        let healed = st.snapshot("p");
        assert_eq!(healed.cursor_y, 6, "重试后光标应回到新提示符行");
        assert_eq!(healed.cursor_x, prompt.len());
    }

    /// DEF-19：旧位置只剩单字符 `$`、下方是新完整提示符时，场景 2 残影清理也应按同尾字符命中
    #[test]
    fn heal_prompt_tail_remnant_clears_single_tail_above_full_prompt() {
        let mut st = TermState::new(60, 12);
        let prompt = "user@host MINGW64 ~ $";
        st.feed_bytes(
            format!("\x1b[3;1H$\x1b[6;1H{prompt}\x1b[6;{}H", prompt.len() + 1).as_bytes(),
        );
        arm_heal_window(&mut st, false);
        let snap = st.snapshot("p");
        assert_eq!(
            line_text(&snap.lines[2]),
            "",
            "空行上方的旧 `$` 残影应被清掉"
        );
        assert_eq!(line_text(&snap.lines[5]), prompt);
        assert_eq!(snap.cursor_y, 5);
        assert_eq!(snap.cursor_x, prompt.len());
    }

    /// DEF-19：真实输出、窗口过期、回看历史、alt-screen 与超距场景都不得误清理/误移光标
    #[test]
    fn heal_cursor_desync_ignores_real_output_scrolled_alt_expired_and_far() {
        // 普通输出以 `$` / `>` 结尾但不是提示符：不清行、不挪光标
        let mut st = TermState::new(60, 12);
        st.feed_bytes(b"\x1b[7;1Hecho $\x1b[8;1Hif (a >\x1b[3;1H");
        arm_heal_window(&mut st, false);
        let snap = st.snapshot("p");
        assert_eq!(snap.cursor_y, 2, "普通输出不应被误判为提示符");
        assert_eq!(line_text(&snap.lines[6]), "echo $");
        assert_eq!(line_text(&snap.lines[7]), "if (a >");

        // 窗口过期：不处理
        let mut expired = TermState::new(60, 12);
        let prompt = "user@host MINGW64 ~ $";
        feed_desync_screen(&mut expired, prompt);
        expired.resize_heal_until = Some(Instant::now() - Duration::from_secs(1));
        expired.last_output_at = Some(Instant::now() - Duration::from_millis(120));
        assert_eq!(expired.snapshot("p").cursor_y, 2, "窗口过期后不再改动光标");

        // 回看历史（display_offset>0）：不清内容、不挪光标
        let mut scrolled = TermState::new_with_history(60, 12, 100);
        scrolled.feed_bytes(lines(20, "L").as_bytes());
        scrolled.feed_bytes(b"\x1b[2J");
        feed_desync_screen(&mut scrolled, prompt);
        scrolled.scroll(1);
        assert!(
            scrolled.term.grid().display_offset() > 0,
            "前置：应处于回看状态"
        );
        arm_heal_window(&mut scrolled, false);
        let _ = scrolled.snapshot("p");
        assert_eq!(
            screen_row_text(scrolled.term.grid(), Line(2)),
            prompt,
            "回看历史时不应清除旧提示符"
        );
        assert_eq!(
            scrolled.term.grid().cursor.point.line.0,
            2,
            "回看历史时不应移动光标"
        );
        // 跳过判定后也应视为已检查，窗口内静默不再反复强制推快照
        let _ = scrolled.take_dirty(); // 清掉前置 feed_bytes 的普通脏
        scrolled.last_output_at = Some(Instant::now() - Duration::from_millis(120));
        assert!(!scrolled.take_dirty(), "回看历史跳过自愈后不应持续强制置脏");

        // alt-screen（vim/less）：不处理
        let mut alt = TermState::new(60, 12);
        alt.feed_bytes(b"\x1b[?1049h");
        feed_desync_screen(&mut alt, prompt);
        assert!(alt.is_alt_screen(), "前置：应处于 alt-screen");
        arm_heal_window(&mut alt, false);
        let snap = alt.snapshot("p");
        assert_eq!(snap.cursor_y, 2, "alt-screen 内不应移动光标");
        assert_eq!(
            line_text(&snap.lines[2]),
            prompt,
            "alt-screen 内不应清理内容"
        );
        let _ = alt.take_dirty(); // 清掉前置 feed_bytes 的普通脏
        alt.last_output_at = Some(Instant::now() - Duration::from_millis(120));
        assert!(!alt.take_dirty(), "alt-screen 跳过自愈后不应持续强制置脏");

        // 距离超过 4 行：不处理
        let mut far = TermState::new(60, 14);
        far.feed_bytes(
            format!(
                "\x1b[2;1H{prompt}\x1b[8;1H{prompt}\x1b[2;{}H",
                prompt.len() + 1
            )
            .as_bytes(),
        );
        arm_heal_window(&mut far, false);
        let snap = far.snapshot("p");
        assert_eq!(snap.cursor_y, 1, "距离超过 4 行不应自愈");
        assert_eq!(line_text(&snap.lines[1]), prompt, "超距时不应清理内容");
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

    /// 切换编码不是清屏：用保存的原始输出重放，切换前的画面按新编码重新渲染。
    #[test]
    fn switch_encoding_replays_previous_screen() {
        let mut st = TermState::new(20, 6);
        // GBK「你好」= 0xC4 0xE3 0xBA 0xC3：按 UTF-8 解是替换字符（乱码）
        st.feed_bytes(b"\xC4\xE3\xBA\xC3\r\nok\r\n");
        let before: Vec<String> = st.snapshot("p").lines.iter().map(line_text).collect();
        assert_ne!(before[0], "你好", "前置条件：默认 UTF-8 解码应无法还原中文");

        st.set_encoding(encoding_rs::GBK);

        assert_eq!(st.encoding_name(), "GBK");
        let after: Vec<String> = st.snapshot("p").lines.iter().map(line_text).collect();
        assert_eq!(after[0], "你好", "切到 GBK 后重放应按新编码解出中文");
        assert_eq!(after[1], "ok", "重放应保留切换前的画面内容（不是清屏）");
        assert!(st.take_dirty(), "切换编码后应置脏以触发重绘");
    }

    /// DEF-06 子项2 探针/回归：回看历史时窗口变高，alacritty 的 grow_lines 已把
    /// display_offset 下调 lines_added；若 resize() 再喂 SU 回推，offset 会被二次抬升。
    #[test]
    fn resize_while_scrolled_does_not_double_advance_offset() {
        let mut st = TermState::new_with_history(20, 4, 100);
        st.feed_bytes(lines(20, "L").as_bytes());
        let base = st.snapshot("p");
        assert!(base.history_rows >= 8, "前置：应有足够历史行");
        st.scroll(6);
        let scrolled = st.snapshot("p");
        assert_eq!(scrolled.display_offset, 6, "前置：已回看 6 行");
        let top = scrolled.lines.first().map(line_text).unwrap_or_default();

        // 窗口从 4 行变 8 行：grow_lines 应把 offset 从 6 调到 6-(8-4)=2
        st.resize(20, 8);
        let after = st.snapshot("p");
        assert_eq!(
            after.display_offset, 2,
            "回看时 resize 变高不应二次抬升 offset（SU 回推仅限 offset==0）"
        );
        assert!(
            after.lines.iter().any(|l| line_text(l) == top),
            "回看中顶部内容行应仍在视口，不应被推入历史或造出空白行"
        );
    }

    /// DEF-01 AC3：未满屏（有历史、光标下方留白）时留白行不得带时间戳。
    #[test]
    fn blank_lines_below_cursor_have_no_timestamp() {
        let mut st = TermState::new_with_history(20, 4, 100);
        st.feed_bytes(b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n");
        assert!(st.snapshot("p").history_rows >= 1, "前置：应产生回滚历史");
        // 拉高窗口：内容停留在上部，光标下方出现大片留白
        st.resize(20, 12);
        let snap = st.snapshot("p");
        assert!(
            (snap.cursor_y as usize) < snap.rows - 1,
            "前置：应未满屏，cursor_y={} rows={}",
            snap.cursor_y,
            snap.rows
        );
        let content_bottom = snap.history_rows + snap.cursor_y as usize + 1;
        for ls in &snap.lines {
            if (ls.line_no as usize) > content_bottom {
                assert_eq!(ls.timestamp, 0, "留白 line_no={} 不应有时间", ls.line_no);
            }
        }
        // 回看：留白行进入视口后仍不得有时间
        for _ in 0..2 {
            st.scroll(1);
            let snap = st.snapshot("p");
            if snap.display_offset == 0 {
                continue;
            }
            for ls in &snap.lines {
                if (ls.line_no as usize) > content_bottom {
                    assert_eq!(
                        ls.timestamp, 0,
                        "offset={} 留白 line_no={} 不应有时间",
                        snap.display_offset, ls.line_no
                    );
                }
            }
        }
    }

    /// DEF-02 AC1：满回滚后新输出行拿到当前到达时间，旧行时间跟着内容保留。
    #[test]
    fn full_scrollback_new_lines_get_fresh_timestamps() {
        let mut st = TermState::new_with_history(80, 24, 20);
        st.feed_bytes(lines(100, "L").as_bytes());
        let before = st.snapshot("p");
        assert_eq!(before.history_rows, 20, "前置：回滚已满");
        let n = before.lines.len();
        let old_last_ts = before.lines[n - 1].timestamp;
        assert!(old_last_ts > 0, "前置：末行应有时间戳");
        // Windows 时钟精度有限，留足余量让「当前时间」区别于批次时间
        std::thread::sleep(std::time::Duration::from_millis(30));
        st.feed_bytes(b"FRESH\r\n");
        let after = st.snapshot("p");
        assert!(
            after.lines[n - 1].timestamp > old_last_ts,
            "新行时间戳 {} 应晚于旧值 {}",
            after.lines[n - 1].timestamp,
            old_last_ts
        );
        assert_eq!(
            after.lines[n - 2].timestamp,
            old_last_ts,
            "原末行时间戳应随内容移到倒数第二行"
        );
    }

    /// DEF-03：进入/退出 alt-screen 不得清空主屏历史时间戳。
    #[test]
    fn alt_screen_keeps_primary_history_timestamps() {
        let mut st = TermState::new_with_history(80, 24, 100);
        st.feed_bytes(lines(40, "L").as_bytes());
        let before = st.snapshot("p");
        let history_rows = before.history_rows;
        let timestamps: Vec<i64> = before.lines.iter().map(|l| l.timestamp).collect();
        assert!(history_rows > 0, "前置：应有回滚历史");
        assert!(timestamps.iter().any(|&t| t > 0), "前置：历史行应有时间戳");

        st.feed_bytes(b"\x1b[?1049h");
        let in_alt = st.snapshot("p");
        assert!(in_alt.is_alt, "应进入 alt-screen");
        assert!(
            in_alt.lines.iter().all(|l| l.timestamp == 0),
            "alt 期间不显示时间戳"
        );

        st.feed_bytes(b"\x1b[?1049l");
        let after = st.snapshot("p");
        assert!(!after.is_alt, "应退出 alt-screen");
        assert_eq!(after.history_rows, history_rows, "退出后历史行数应恢复");
        let after_ts: Vec<i64> = after.lines.iter().map(|l| l.timestamp).collect();
        assert_eq!(
            after_ts, timestamps,
            "主屏历史时间戳应跨 alt-screen 保持不变"
        );
    }

    /// DEF-04 AC1：`ESC[2J` 与提示符同包到达时启动空白历史仍被清理（可见区不必全空）。
    #[test]
    fn startup_blank_history_cleared_with_prompt_in_same_frame() {
        let mut st = TermState::new_with_history(40, 6, 100);
        // ConPTY 启动帧：ED2 把空白推入 scrollback，同一包尾随 shell 提示符
        st.feed_bytes(b"\x1b[2J\x1b[Huser@host:~$ ");
        let snap = st.snapshot("p");
        assert_eq!(snap.history_rows, 0, "启动空白历史应被清理，滚动条不出现");
        assert!(
            snap.lines[0]
                .runs
                .iter()
                .any(|r| r.text.contains("user@host")),
            "同包到达的提示符文本应保留"
        );
        assert_eq!(snap.lines[0].line_no, 1, "清理后行号从 1 起");
    }

    /// DEF-04 护栏：收到真实命令输出后启动清理窗口关闭，历史不再被清。
    #[test]
    fn startup_cleanup_window_closes_after_real_output() {
        let mut st = TermState::new_with_history(40, 6, 100);
        st.feed_bytes(lines(20, "REAL-").as_bytes());
        let before = st.snapshot("p").history_rows;
        assert!(before > 0, "前置：已产生真实历史");
        st.feed_bytes(b"\x1b[2J\x1b[H");
        let after = st.snapshot("p").history_rows;
        assert!(after > 0, "真实输出之后不得再按启动残留清历史");
    }

    /// DEF-08：含真清屏帧的输出流切编码前后，各行到达时间不变。
    #[test]
    fn encoding_switch_keeps_timestamps_across_clear_frame() {
        let mut st = TermState::new_with_history(80, 24, 100);
        // 首屏输出（超过启动阈值，确保 seen_real_output=true，避免启动清理干扰）
        st.feed_bytes(format!("{}\r\n", "FIRST-LINE ".repeat(24)).as_bytes());
        // 真清屏帧：ED2/ED3 + 24 组逐行刷屏，切编码重放时会再次命中 reset_after_clear
        let mut clear = Vec::new();
        clear.extend_from_slice(b"\x1b[2J\x1b[3J");
        for _ in 0..24 {
            clear.extend_from_slice(b"\x1b[K\r\n");
        }
        clear.extend_from_slice(b"\x1b[K\x1b[H");
        st.feed_bytes(&clear);
        st.feed_bytes(b"AFTER-CLEAR-MARKER\r\n");

        let before = st.snapshot("p");
        let before_ts: Vec<i64> = before.lines.iter().map(|l| l.timestamp).collect();
        assert!(before_ts.iter().any(|&t| t > 0), "前置：应有时间戳");
        let marker_ts = before
            .lines
            .iter()
            .find(|l| line_text(l).contains("AFTER-CLEAR"))
            .unwrap()
            .timestamp;

        st.set_encoding(encoding_rs::GBK);

        let after = st.snapshot("p");
        let after_ts: Vec<i64> = after.lines.iter().map(|l| l.timestamp).collect();
        assert_eq!(after_ts, before_ts, "切编码重放不应改写各行到达时间");
        let marker_after = after
            .lines
            .iter()
            .find(|l| line_text(l).contains("AFTER-CLEAR"))
            .unwrap()
            .timestamp;
        assert_eq!(marker_after, marker_ts, "标记行 timestamp 切编码前后一致");
    }

    /// 用户反馈：输出超过 scrollback 上限后执行 `clear`，回滚里的旧内容仍在，
    /// 视口首行行号仍从「上限+1」（10000 行配置时即 10001）开始。
    /// 这里用小上限复现同一场景。
    #[test]
    fn clear_redraw_drops_full_scrollback() {
        let mut st = TermState::new_with_history(80, 24, 20);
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

    /// DEF-22：清屏代次只在真正清屏时递增，供前端撤销按旧行号登记的竖线/折叠/高亮。
    #[test]
    fn clear_seq_advances_only_on_clear() {
        let mut st = TermState::new_with_history(80, 24, 20);
        st.feed_bytes(lines(30, "L").as_bytes());
        assert_eq!(st.snapshot("p").clear_seq, 0, "普通输出不递增清屏代次");

        st.feed_bytes(&real_gitbash_clear_redraw());
        assert_eq!(st.snapshot("p").clear_seq, 1, "clear 重绘帧递增清屏代次");

        st.feed_bytes(b"echo hi\r\n");
        assert_eq!(st.snapshot("p").clear_seq, 1, "清屏后的普通输出不递增代次");

        st.clear_screen();
        assert_eq!(st.snapshot("p").clear_seq, 2, "UI 清屏也递增清屏代次");
    }

    /// 部分 TERM / `clear` 变体只发 ED2 + 逐行刷屏、不带 ED3；alacritty 的 ED2
    /// 只把可见区滚进历史，历史不会被清空。
    #[test]
    fn clear_redraw_without_ed3_drops_full_scrollback() {
        let mut st = TermState::new_with_history(80, 24, 20);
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

    /// 用户反馈：输出超过 scrollback 上限后（没执行 clear），历史被整段清空、行号从 1 重来。
    /// 诊断日志抓到 ConPTY 自动发的 `\e[3J` + 逐行 ECH/CUF 刷屏帧（不是 `\e[K\r\n` 清屏帧），
    /// alacritty 收到 ED3 会直接 `clear_history()`。非清屏帧的 ED3 必须降级，历史与行号都要保住。
    #[test]
    fn auto_ed3_frame_keeps_scrollback() {
        let mut st = TermState::new_with_history(80, 24, 20);
        st.feed_bytes(lines(100, "L").as_bytes());
        let before = st.snapshot("p");
        assert_eq!(before.history_rows, 20, "前置条件：回滚被钳在配置上限");
        assert_eq!(
            before.lines[0].line_no, 21,
            "前置条件：实时底视口首行 = 上限+1"
        );

        let mut frame = Vec::new();
        frame.extend_from_slice(b"\x1b[3J\x1b[H\x1b[?25l");
        for _ in 0..16 {
            frame.extend_from_slice(b"\x1b[117X\x1b[117C\r\n");
        }
        frame.extend_from_slice(b"\x1b[?25h");
        st.feed_bytes(&frame);

        let after = st.snapshot("p");
        assert_eq!(after.history_rows, 20, "自动 ED3 帧不应清空回滚历史");
        assert_eq!(after.lines[0].line_no, 21, "行号不应从 1 重新开始");
    }

    /// 护栏：带实际内容的整屏重绘帧（ED2 + 逐行刷屏）不能被当成清屏帧。
    /// 旧判定只在整包内找 ED2/ED3 + ≥8 组刷屏，输出高峰时会误清掉上万行历史。
    #[test]
    fn content_redraw_frame_keeps_scrollback() {
        let mut st = TermState::new_with_history(80, 24, 20);
        st.feed_bytes(lines(100, "L").as_bytes());
        assert_eq!(st.snapshot("p").history_rows, 20, "前置条件：回滚已满");

        let mut frame = Vec::new();
        frame.extend_from_slice(b"\x1b[2J\x1b[H");
        for i in 0..24 {
            frame.extend_from_slice(
                format!("\x1b[Kdirectory-entry-{i:03} with a long visible name\r\n").as_bytes(),
            );
        }
        st.feed_bytes(&frame);

        let after = st.snapshot("p");
        assert_eq!(after.history_rows, 20, "带内容的重绘帧不应清空回滚历史");
        assert_eq!(after.lines[0].line_no, 21, "行号不应从 1 重新开始");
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

        for frame in [real_cmd_cls_frame(), real_gitbash_clear_redraw(), ps_cls] {
            let mut st = TermState::new_with_history(80, 24, 20);
            st.feed_bytes(lines(100, "L").as_bytes());
            assert_eq!(st.snapshot("p").history_rows, 20, "前置条件：回滚已满");
            st.feed_bytes(&frame);
            let snap = st.snapshot("p");
            assert_eq!(snap.history_rows, 0, "清屏帧应清空回滚历史");
            assert_eq!(snap.display_offset, 0, "清屏后应回到实时底部");
            assert_eq!(snap.lines[0].line_no, 1, "行号应从 1 重新开始");
        }
    }

    // ===== clear / cls 重绘帧（ConPTY 探针实测） =====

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

    // ===== 临时探针（排查 Git Bash 回车/最大化后光标与空行问题，定位后删除） =====
    // 运行：cargo test --no-default-features -- --ignored --nocapture probe_gitbash
    // 真实 ConPTY 起 Git Bash，连续回车 + 模拟最大化/恢复，打印各阶段屏幕内容
    // （`·` 代表空行）与光标。

    /// 复现用户反馈 #9：输入长行 → 拖窄（内容换行）→ 最大化（内容错乱/重复/排版错）。
    ///
    /// 运行：cargo test --no-default-features -- --ignored --nocapture probe_reflow_dup
    #[test]
    #[ignore]
    fn probe_reflow_dup() {
        run_reflow_dup_probe();
    }

    fn run_reflow_dup_probe() {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        use std::io::{Read, Write};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let bash = [
            r"D:\Programs\Git\bin\bash.exe",
            r"C:\Program Files\Git\bin\bash.exe",
            r"C:\Program Files (x86)\Git\bin\bash.exe",
        ]
        .into_iter()
        .find(|p| std::path::Path::new(p).is_file())
        .unwrap_or("bash.exe");
        let (cols0, rows0) = (117u16, 37u16);
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: rows0,
                cols: cols0,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(bash);
        cmd.args(["--login", "-i"]);
        if let Ok(home) = std::env::var("USERPROFILE") {
            cmd.cwd(home);
        }
        let mut child = pair.slave.spawn_command(cmd).expect("spawn bash");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().expect("reader");
        let mut writer = pair.master.take_writer().expect("writer");
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut st = TermState::new(cols0, rows0);
        let pump = |st: &mut TermState, w: &mut Box<dyn Write + Send>, ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                if let Ok(b) = rx.recv_timeout(Duration::from_millis(20)) {
                    st.feed_bytes(&b);
                    let replies = st.take_pty_replies();
                    if !replies.is_empty() {
                        println!(
                            "    [DSR REPLY] {}",
                            crate::cursor_trace::escape(&replies, 64)
                        );
                        let _ = w.write_all(&replies);
                        let _ = w.flush();
                    }
                }
            }
        };

        pump(&mut st, &mut writer, 3000);
        // 输入长行（远超过半行，多个尺寸下都会换行）
        const MARKER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        writer.write_all(MARKER.as_bytes()).unwrap();
        writer.flush().unwrap();
        pump(&mut st, &mut writer, 800);
        dump_full(&mut st, "after-type");

        // 镜像网格：喂同样的字节、同样 resize，但【不做 reflow】——
        // 它代表「ConPTY 缓冲区（conhost）的真实布局」，用来区分
        // 「重复来自 conhost」还是「重复来自我们的 reflow」。
        let mut mirror = TermState::new(cols0, rows0);

        // 模拟「拖拽窗口右侧边缘」：只改宽度，行数不变（用户拖右边缘的真实行为）
        for c in [110u16, 100, 92, 84, 76, 68, 60] {
            let r = rows0;
            let _ = pair.master.resize(PtySize {
                rows: r,
                cols: c,
                pixel_width: 0,
                pixel_height: 0,
            });
            st.resize(c, r);
            mirror.term.grid_mut().resize(false, r as usize, c as usize);
            let raw = pump_capture2(&mut st, &mut mirror, &mut writer, &rx, 150);
            let raw_len = raw.len();
            let dup = count_marker(&mut st) > 1;
            let dup_m = count_marker(&mut mirror) > 1;
            println!(
                ">>> resize {c}x{r}: dup_in_grid={dup} dup_in_mirror={dup_m} stream_bytes={raw_len}"
            );
        }
        dump_full(&mut st, "after-drag");
        dump_full(&mut mirror, "MIRROR-after-drag");

        // 最大化
        {
            let (c, r) = (200u16, 50u16);
            let _ = pair.master.resize(PtySize {
                rows: r,
                cols: c,
                pixel_width: 0,
                pixel_height: 0,
            });
            st.resize(c, r);
            mirror.term.grid_mut().resize(false, r as usize, c as usize);
            let raw = pump_capture2(&mut st, &mut mirror, &mut writer, &rx, 400);
            let raw_len = raw.len();
            println!(">>> maximize {c}x{r}: stream_bytes={raw_len}");
            dump_full(&mut st, &format!("after-max-{c}x{r}"));
            dump_full(&mut mirror, &format!("MIRROR-after-max-{c}x{r}"));
        }
        let _ = child.kill();
    }

    /// 快速连发 resize（不等渲染到达）：模拟真实拖拽/最大化时尺寸快速变化
    #[test]
    #[ignore]
    fn probe_reflow_rapid() {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        use std::io::{Read, Write};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let bash = [
            r"D:\Programs\Git\bin\bash.exe",
            r"C:\Program Files\Git\bin\bash.exe",
        ]
        .into_iter()
        .find(|p| std::path::Path::new(p).is_file())
        .unwrap_or("bash.exe");
        let (cols0, rows0) = (117u16, 37u16);
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: rows0,
                cols: cols0,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(bash);
        cmd.args(["--login", "-i"]);
        if let Ok(home) = std::env::var("USERPROFILE") {
            cmd.cwd(home);
        }
        let mut child = pair.slave.spawn_command(cmd).expect("spawn bash");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().expect("reader");
        let mut writer = pair.master.take_writer().expect("writer");
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut st = TermState::new(cols0, rows0);
        let pump = |st: &mut TermState, w: &mut Box<dyn Write + Send>, ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                if let Ok(b) = rx.recv_timeout(Duration::from_millis(20)) {
                    st.feed_bytes(&b);
                    let replies = st.take_pty_replies();
                    if !replies.is_empty() {
                        let _ = w.write_all(&replies);
                        let _ = w.flush();
                    }
                }
            }
        };
        pump(&mut st, &mut writer, 3000);
        const MARKER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        writer.write_all(MARKER.as_bytes()).unwrap();
        writer.flush().unwrap();
        pump(&mut st, &mut writer, 800);
        dump_full(&mut st, "after-type");

        // 快速连发：每个尺寸只等 15ms（小于一帧），渲染会滞后于尺寸变化
        for (c, r) in [
            (100u16, 35u16),
            (84, 31),
            (68, 27),
            (60, 26),
            (110, 36),
            (200, 50),
        ] {
            let _ = pair.master.resize(PtySize {
                rows: r,
                cols: c,
                pixel_width: 0,
                pixel_height: 0,
            });
            st.resize(c, r);
            std::thread::sleep(Duration::from_millis(15));
        }
        pump(&mut st, &mut writer, 800);
        dump_full(&mut st, "after-rapid");
        let _ = child.kill();
    }

    /// 统计屏幕上 marker 出现次数（>1 即为重复）
    fn count_marker(st: &mut TermState) -> usize {
        let snap = st.snapshot("probe");
        let all: String = snap
            .lines
            .iter()
            .map(line_text)
            .collect::<Vec<_>>()
            .join("\n");
        all.matches("ABCDEFGHIJKLMNOPQRSTUVWXYZ").count()
    }

    /// 同 `pump_capture`，但把同一串字节同时喂给两个网格：
    /// `st` = 生产网格（resize 时会 reflow），`mirror` = 不 reflow 的镜像网格。
    ///
    /// DSR 应答只从 `st` 取（两者光标一致），写回同一个 PTY。
    fn pump_capture2(
        st: &mut TermState,
        mirror: &mut TermState,
        w: &mut Box<dyn std::io::Write + Send>,
        rx: &std::sync::mpsc::Receiver<Vec<u8>>,
        ms: u64,
    ) -> Vec<u8> {
        use std::time::{Duration, Instant};
        let mut raw = Vec::new();
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            if let Ok(b) = rx.recv_timeout(Duration::from_millis(20)) {
                println!(
                    "    [chunk {} bytes] {}",
                    b.len(),
                    crate::cursor_trace::escape(&b, 4000)
                );
                raw.extend_from_slice(&b);
                st.feed_bytes(&b);
                mirror.feed_bytes(&b);
                let replies = st.take_pty_replies();
                if !replies.is_empty() {
                    println!(
                        "    >>> DSR REPLY to shell: {}",
                        crate::cursor_trace::escape(&replies, 64)
                    );
                    let _ = w.write_all(&replies);
                    let _ = w.flush();
                }
            }
        }
        raw
    }

    /// 打印整屏（含空白行）+ marker 出现次数（判断是否重复）
    fn dump_full(st: &mut TermState, tag: &str) {
        let snap = st.snapshot("probe");
        let mut all = String::new();
        println!(
            "--- {tag}: cursor=({},{}) rows={} hist={}",
            snap.cursor_x, snap.cursor_y, snap.rows, snap.history_rows
        );
        for line in snap.lines.iter() {
            let text = line_text(line);
            all.push_str(&text);
            all.push('\n');
            if !text.trim().is_empty() {
                println!(
                    "{:>2}{}|{}",
                    line.row,
                    if line.row as i32 == snap.cursor_y {
                        ">"
                    } else {
                        " "
                    },
                    text
                );
            }
        }
        let n = all.matches("ABCDEFGHIJKLMNOPQRSTUVWXYZ").count();
        let n2 = all.matches("abcdefghijklmnopqrstuvwxyz").count();
        println!(">>> {tag}: marker_upper={n} marker_lower={n2}");
    }

    #[test]
    #[ignore]
    fn probe_gitbash_enter_and_resize() {
        run_gitbash_probe();
    }

    fn run_gitbash_probe() {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        use std::io::{Read, Write};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let bash = [
            r"D:\Programs\Git\bin\bash.exe",
            r"C:\Program Files\Git\bin\bash.exe",
            r"C:\Program Files (x86)\Git\bin\bash.exe",
        ]
        .into_iter()
        .find(|p| std::path::Path::new(p).is_file())
        .unwrap_or("bash.exe");
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 37,
                cols: 117,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new(bash);
        cmd.args(["--login", "-i"]);
        if let Ok(home) = std::env::var("USERPROFILE") {
            cmd.cwd(home);
        }
        let mut child = pair.slave.spawn_command(cmd).expect("spawn bash");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().expect("reader");
        let mut writer = pair.master.take_writer().expect("writer");
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut st = TermState::new(117, 37);
        // 与生产路径对齐：解析 `ESC[6n` 等查询后必须把应答写回 PTY（readline 靠它定位
        // 光标）。此前探针丢弃应答，readline 只能靠猜测，因此复现不出实机的多余提示符。
        let pump = |st: &mut TermState, w: &mut Box<dyn Write + Send>, ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                if let Ok(b) = rx.recv_timeout(Duration::from_millis(20)) {
                    st.feed_bytes(&b);
                    let replies = st.take_pty_replies();
                    if !replies.is_empty() {
                        let _ = w.write_all(&replies);
                        let _ = w.flush();
                    }
                }
            }
        };
        pump(&mut st, &mut writer, 3000);
        dump_probe(&mut st, "startup");
        // 先产生长行内容（复现实机 `ls -la` 后再缩放的换行场景）
        writer.write_all(b"ls -la /c/Windows | head -40\r").unwrap();
        writer.flush().unwrap();
        pump(&mut st, &mut writer, 1500);
        dump_probe(&mut st, "filled");
        for i in 0..3 {
            writer.write_all(b"\r").unwrap();
            writer.flush().unwrap();
            pump(&mut st, &mut writer, 700);
            dump_probe(&mut st, &format!("enter#{i}"));
        }
        // 模拟「滚轮缩放 + 窗口切换」的尺寸序列（取自实机 cursor-trace.log），
        // 与 registry.resize 顺序一致：先 master.resize，再改本地 grid
        let sizes: [(u16, u16); 15] = [
            (132, 41),
            (149, 44),
            (239, 71),
            (85, 24),
            (74, 21),
            (66, 20),
            (74, 21),
            (199, 55),
            (49, 14),
            (56, 16),
            (149, 44),
            (132, 41),
            (239, 71),
            (85, 24),
            (74, 21),
        ];
        for (cols, rows) in sizes {
            pair.master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .unwrap();
            st.resize(cols, rows);
            pump(&mut st, &mut writer, 250);
            probe_cursor_rows(&mut st, &format!("{cols}x{rows}"));
        }
        // 缩放后再按一次回车：若 grid 残留脏字符，会在这里暴露
        writer.write_all(b"\r").unwrap();
        writer.flush().unwrap();
        pump(&mut st, &mut writer, 800);
        dump_probe(&mut st, "after-enter");
        // 扫描：位置不在行首的 `$`（提示符只会出现在第 0 列）
        let snap = st.snapshot("probe");
        let mut stray = 0;
        for (row, line) in snap.lines.iter().enumerate() {
            let text = line_text(line);
            if let Some(pos) = text.rfind('$') {
                if pos > 0 && !text[..pos].trim().ends_with('~') && !text.contains("buxiangkun") {
                    println!("STRAY $ row={row} col={pos} text={text}");
                    stray += 1;
                }
            }
        }
        println!("stray_rows={stray}");
        let _ = child.kill();
    }

    /// 紧凑打印：光标位置 + 光标所在行及其上两行（判断光标是否停在提示符行）
    fn probe_cursor_rows(st: &mut TermState, tag: &str) {
        let snap = st.snapshot("probe");
        let cy = snap.cursor_y as usize;
        println!(
            "--- {tag}: cursor=({},{}) rows={} hist={}",
            snap.cursor_x, snap.cursor_y, snap.rows, snap.history_rows
        );
        // 用 enumerate + take/skip 遍历光标行及上两行，避免按索引访问触发 needless_range_loop。
        // row 仍用于标记当前行，直接由 enumerate 提供。
        for (row, line) in snap
            .lines
            .iter()
            .enumerate()
            .take(cy.min(snap.lines.len().saturating_sub(1)) + 1)
            .skip(cy.saturating_sub(2))
        {
            let text = line_text(line);
            println!(
                "{:>2}{}|{}",
                row,
                if row == cy { ">" } else { " " },
                if text.is_empty() {
                    "·".to_string()
                } else {
                    text
                }
            );
        }
    }

    fn dump_probe(st: &mut TermState, tag: &str) {
        let snap = st.snapshot("probe");
        println!(
            "--- {tag}: cursor=({},{}) rows={} hist={} off={}",
            snap.cursor_x, snap.cursor_y, snap.rows, snap.history_rows, snap.display_offset
        );
        // 只打印末尾 12 行：排查「切换后多出回车符/提示符」，关注屏底
        for line in snap.lines.iter().skip(snap.lines.len().saturating_sub(12)) {
            let text = line_text(line);
            println!(
                "{:>2}|{}",
                line.row,
                if text.is_empty() {
                    "·".to_string()
                } else {
                    text
                }
            );
        }
    }
}
