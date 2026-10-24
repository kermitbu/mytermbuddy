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

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

/// 回看历史上限（行）：10k 行足够日常排障翻页，单会话内存约几 MB
const SCROLLBACK_LINES: usize = 10_000;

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
    term: Term<VoidListener>,
    parser: alacritty_terminal::vte::ansi::Processor,
    /// 内容/滚动/尺寸变化标记：term_task 每 tick 检查并重置，决定是否重推快照
    dirty: bool,
    /// 逐行时间戳（毫秒，Unix epoch；0=无）：索引 = 绝对内容行号(line_no) - 1，与 scrollback
    /// 同步滑移（淘汰时头部 drain，追加时尾部 resize）；仅新输出行赋当前时间，历史行保留产生时间
    line_times: Vec<i64>,
    /// 已见过的最大绝对行号（line_no）；用于判断哪些行是「本次新输出」需打时间戳
    prev_max_line_no: u32,
}

impl TermState {
    /// scrollback 上限 SCROLLBACK_LINES 行（0=不保留历史，超长输出直接丢弃）
    pub fn new(cols: u16, rows: u16) -> Self {
        let config = Config {
            scrolling_history: SCROLLBACK_LINES,
            ..Config::default()
        };
        Self {
            term: Term::new(
                config,
                &GridSize {
                    cols: cols as usize,
                    rows: rows as usize,
                },
                VoidListener,
            ),
            parser: alacritty_terminal::vte::ansi::Processor::new(),
            dirty: true, // 首帧强制推送
            line_times: Vec::new(),
            prev_max_line_no: 0,
        }
    }

    /// 调整 grid 尺寸（alacritty 内部自动重排并保留 scrollback）
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.term.resize(GridSize {
            cols: cols as usize,
            rows: rows as usize,
        });
        self.dirty = true;
    }

    /// 喂入 PTY 输出字节（vte 0.13 的 advance 逐字节处理，终端 VT 解析的标准路径）
    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.parser.advance(&mut self.term, *byte);
        }
        self.discard_startup_blank_history();
        self.dirty = true;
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

    /// 取走 dirty 标志（读后即清，term_task 每 tick 一次）
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn term(&self) -> &Term<VoidListener> {
        &self.term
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
pub fn build_full_buffer(term: &Term<VoidListener>, session_id: &str) -> TermBuffer {
    let grid = term.grid();
    let cols = grid.columns();
    let rows = grid.screen_lines();
    let hist = grid.history_size();
    let mut lines = Vec::with_capacity(hist + rows);
    for l in -(hist as i32)..(rows as i32) {
        let line = Line(l);
        let mut text = String::with_capacity(cols);
        for c in 0..cols {
            text.push(grid[line][Column(c)].c);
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
}
