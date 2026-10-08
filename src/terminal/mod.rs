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
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use serde::Serialize;

/// grid 尺寸：实现 alacritty Dimensions trait（total=screen，Phase 3 无 scrollback）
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

/// Term + VT 解析器组合：字节流唯一入口是 `feed_bytes`（vte 逐字节推进，Term 实现 Handler）
pub struct TermState {
    term: Term<VoidListener>,
    parser: alacritty_terminal::vte::ansi::Processor,
}

impl TermState {
    /// scrolling_history 置 0：Phase 8 做滚动条时再开 scrollback，避免多会话白占内存
    pub fn new(cols: u16, rows: u16) -> Self {
        let config = Config { scrolling_history: 0, ..Config::default() };
        Self {
            term: Term::new(config, &GridSize { cols: cols as usize, rows: rows as usize }, VoidListener),
            parser: alacritty_terminal::vte::ansi::Processor::new(),
        }
    }

    /// 调整 grid 尺寸
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.term.resize(GridSize { cols: cols as usize, rows: rows as usize });
    }

    /// 喂入 PTY 输出字节（vte 0.13 的 advance 逐字节处理，终端 VT 解析的标准路径）
    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.parser.advance(&mut self.term, *byte);
        }
    }

    pub fn term(&self) -> &Term<VoidListener> {
        &self.term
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

/// 一行快照：行号 + 该行全部游程
#[derive(Serialize, Clone)]
pub struct LineSnapshot {
    pub row: usize,
    pub runs: Vec<RunSnapshot>,
}

/// 终端快照（Tauri event `session.output` 的 payload）
#[derive(Serialize, Clone)]
pub struct TermSnapshot {
    pub session_id: String,
    pub cols: usize,
    pub rows: usize,
    /// 光标列（0 起；行号超出显示区时前端不画光标）
    pub cursor_x: usize,
    pub cursor_y: i32,
    /// 可见区行快照（每 tick 无输出时整个 event 不推送）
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

/// 遍历 Term 可见 grid，生成游程编码快照（热路径：仅字符串按 run 粒度分配，cell 级零 clone）
pub fn build_snapshot(term: &Term<VoidListener>, session_id: &str) -> TermSnapshot {
    let grid = term.grid();
    let cols = grid.columns();
    let rows = grid.screen_lines();

    let mut lines = Vec::with_capacity(rows);
    for row in 0..rows {
        let line = Line(row as i32);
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
                    runs.push(RunSnapshot { fg: cur_fg, bg: cur_bg, flags: cur_flags, text: std::mem::take(&mut text) });
                }
                cur_fg = fg;
                cur_bg = bg;
                cur_flags = flags;
            }
            text.push(cell.c);
        }
        if !text.is_empty() {
            runs.push(RunSnapshot { fg: cur_fg, bg: cur_bg, flags: cur_flags, text });
        }
        lines.push(LineSnapshot { row, runs });
    }

    let cursor = grid.cursor.point;
    TermSnapshot {
        session_id: session_id.to_string(),
        cols,
        rows,
        cursor_x: cursor.column.0,
        cursor_y: cursor.line.0,
        lines,
    }
}
