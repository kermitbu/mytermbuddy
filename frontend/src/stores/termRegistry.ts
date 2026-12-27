/**
 * termRegistry —— 终端快照注册表（纯前端、非响应式）
 *
 * 用途：搜索面板需要遍历「主窗体当前所有打开终端」的可见文本内容。
 * 终端为 Canvas 2D 自绘，文本来自后端 `session-output` 推送的 `TermSnapshot`
 * （每行 `runs[].text` 拼接 = 可见文本），该快照由 TerminalCanvas 持有（普通变量，非响应式）。
 *
 * 为避免把大快照塞进 Vue 响应式系统（每帧重绘/重渲，性能灾难），这里用独立
 * 的普通 Map 做注册表：TerminalCanvas 收到新快照时登记最新引用，搜索面板按需读取。
 *
 * 数据流向：
 * - TerminalCanvas（session-output 回调）→ registerSnapshot(sessionId, snap)
 * - SearchPanel（点击搜索）→ 遍历 paneStore.collectTabs() → 对每个 tab 的 sessionId 调 getSnapshot
 * - SearchPanel（搜索结果 / 点击结果）→ setSearchHighlights / setActiveSearchMatch
 *   → 派发 SEARCH_HIGHLIGHT_EVENT 通知画布标脏 → TerminalCanvas 读取 getSearchHighlights 叠加高亮
 *
 * 注意：仅登记「当前屏幕可见」内容（前端不持有完整滚动历史）；完整 scrollback 搜索需后端配合。
 * 本模块刻意保持非响应式，状态变化必须由事件显式通知重绘，不能依赖 Vue 自动更新。
 */
export interface SnapLine {
  /** grid 绝对屏上行（0=屏顶） */
  row: number;
  /** 游程文本（拼接即得本行可见文本） */
  runs: { text: string }[];
  /** 绝对内容行号（1-based，与搜索结果一致） */
  line_no: number;
  /** 本行是否因行宽自动折到下一行（后端 alacritty WRAPLINE） */
  wrapped: boolean;
  /** 该行内容到达时间（毫秒，Unix epoch；0=无） */
  timestamp: number;
}

export interface TermSnap {
  /** 当前向上滚动行数（0=实时底部）；屏顶行对应的整体历史行索引 = display_offset */
  display_offset: number;
  /** 屏上可见行数（决定跳转时居中偏移） */
  rows: number;
  /** 回看历史实际行数（用于换算 1-based 绝对行号） */
  history_rows: number;
  /** 是否处于 alt-screen（top/vim/less 等应用模式）：前端据此隐藏行号/时间 */
  is_alt: boolean;
  /** 当前屏上可见行（数量 ≈ rows） */
  lines: SnapLine[];
}

/** 搜索结果变化时通知所有终端画布重绘（画布自行按 sessionId 过滤） */
export const SEARCH_HIGHLIGHT_EVENT = "mytermbuddy:search-highlight";

/**
 * 搜索命中的定位请求（可取消）：由 SearchPanel 在点击结果时派发，
 * 目标会话的 TerminalCanvas 同步处理折叠展开与虚拟视口定位并 preventDefault()；
 * 未被画布受理（无折叠视图）时保持默认行为，由 SearchPanel 调 term_scroll_to 定位。
 */
export const SEARCH_LOCATE_EVENT = "mytermbuddy:search-locate";
export interface SearchLocateDetail {
  sessionId: string;
  lineNo: number;
}

/** 字符高亮标记变化时通知画布重绘（与搜索高亮同构，画布自行按 sessionId 过滤） */
export const CHAR_MARK_EVENT = "mytermbuddy:char-mark";

/**
 * 把文件路径插入到命令行光标处：由文件管理面板 / 搜索结果派发，
 * 目标会话的 TerminalCanvas 按自己的 shell 规则加引号后写入 PTY（只写文本、不发回车）。
 * 引号规则依赖 shell 种类，故统一收在终端侧，面板不重复实现。
 */
export const PATH_INSERT_EVENT = "mytermbuddy:path-insert";
export interface PathInsertDetail {
  sessionId: string;
  paths: string[];
}

/**
 * 文件条目拖拽到终端时使用的私有 MIME：只认本应用自己的拖拽，
 * 普通文本 / 外部文件拖放仍按各自默认行为处理，不会被当成路径插入。
 */
export const PATH_DRAG_MIME = "application/x-mytermbuddy-paths";

/** 一条搜索命中：列索引基于后端缓冲行文本的 JS 字符串（与画布游程文本同源） */
export interface SearchMatch {
  /** 1-based 绝对内容行号，滚动时稳定 */
  lineNo: number;
  /** 命中起点（字符索引） */
  start: number;
  /** 命中终点（字符索引，不含） */
  end: number;
}

export interface SearchHighlights {
  /** 按绝对行号分组，画布只查当前视口出现的行 */
  byLine: Map<number, SearchMatch[]>;
  /** 当前点击跳转的命中，用更醒目的颜色绘制 */
  active: SearchMatch | null;
}

/** 一段字符高亮：显示列范围 [c0,c1)，宽字符占 2 列（与 selection.sc/ec 同量纲） */
export interface CharMarkRange {
  c0: number;
  c1: number;
}

/** 单行标记：附带打标瞬间的「内容身份」，绘制时校验失败即不画，防行号被复用后贴到无关新行 */
export interface CharLineMark {
  ranges: CharMarkRange[];
  /** 可见文本 FNV-1a 指纹（不含颜色/游程切分） */
  fingerprint: number;
  /** 打标时该行 timestamp（0=无），与指纹共同构成内容身份 */
  ts: number;
}

/** sessionId → (颜色 hex 小写 → (line_no → 行标记))；按颜色分桶使「按色清除」O(1) */
export type CharMarkTable = Map<string, Map<number, CharLineMark>>;

/** 打标输入：由 TerminalCanvas 在右键打开时从当前快照算好 */
export interface CharMarkInput {
  lineNo: number;
  fingerprint: number;
  ts: number;
  c0: number;
  c1: number;
}

const registry = new Map<string, TermSnap>();
const searchHighlights = new Map<string, SearchHighlights>();
const charMarks = new Map<string, CharMarkTable>();

/** TerminalCanvas 收到 session-output 时登记最新快照（sessionId 为空则忽略） */
export const registerSnapshot = (sessionId: string, snap: TermSnap): void => {
  if (!sessionId) return;
  registry.set(sessionId, snap);
};

/** 读取某会话最新快照（无输出过的会话返回 null） */
export const getSnapshot = (sessionId: string): TermSnap | null =>
  registry.get(sessionId) ?? null;

/** 写入某会话的搜索命中（整批覆盖上一次搜索的结果） */
export const setSearchHighlights = (sessionId: string, matches: SearchMatch[]): void => {
  if (!sessionId) return;
  const byLine = new Map<number, SearchMatch[]>();
  for (const m of matches) {
    const list = byLine.get(m.lineNo) ?? [];
    list.push(m);
    byLine.set(m.lineNo, list);
  }
  searchHighlights.set(sessionId, { byLine, active: null });
};

/** 点击结果跳转时标记当前命中（必须已 setSearchHighlights） */
export const setActiveSearchMatch = (sessionId: string, m: SearchMatch): void => {
  const h = searchHighlights.get(sessionId);
  if (h) h.active = m;
};

/** 清空搜索高亮：不传 sessionId 清全部（重搜 / 搜索面板卸载），传则只清该会话 */
export const clearSearchHighlights = (sessionId?: string): void => {
  if (sessionId) searchHighlights.delete(sessionId);
  else searchHighlights.clear();
};

/** 画布按会话读取命中（无搜索时返回 null） */
export const getSearchHighlights = (sessionId: string): SearchHighlights | null =>
  searchHighlights.get(sessionId) ?? null;

/**
 * 行可见文本指纹：逐 UTF-16 码元 FNV-1a，零字符串分配，可在 draw 热路径对每行调用。
 * 注意：只基于文本字符，不含颜色/游程切分，故主题/高亮色变化不影响指纹。
 */
export const lineFingerprint = (line: { runs: { text: string }[] }): number => {
  let h = 2166136261;
  for (const run of line.runs) {
    const t = run.text;
    for (let i = 0; i < t.length; i++) {
      h = Math.imul(h ^ t.charCodeAt(i), 16777619);
    }
  }
  return h >>> 0;
};

/** 通知画布重绘字符高亮（无订阅者无害；画布按 sessionId 自行取标记） */
const notifyCharMarks = (): void => {
  window.dispatchEvent(new CustomEvent(CHAR_MARK_EVENT));
};

/**
 * 从待标区间里扣掉「已被任意颜色覆盖」的部分，返回尚未上色的子区间。
 * 已高亮的字符保持原色不再重涂（两色半透明叠加会发灰），未覆盖的剩余部分照常上色，
 * 因此局部重叠的选区也不会被整段跳过。内容身份不一致（指纹/时间戳变了）的旧标记视为失效，不参与扣除。
 */
const uncoveredRanges = (table: CharMarkTable, m: CharMarkInput): CharMarkRange[] => {
  let segs: CharMarkRange[] = [{ c0: m.c0, c1: m.c1 }];
  for (const byLine of table.values()) {
    const cur = byLine.get(m.lineNo);
    if (!cur || cur.fingerprint !== m.fingerprint || cur.ts !== m.ts) continue;
    for (const r of cur.ranges) {
      const next: CharMarkRange[] = [];
      for (const s of segs) {
        if (r.c1 <= s.c0 || r.c0 >= s.c1) {
          next.push(s);
          continue;
        }
        if (r.c0 > s.c0) next.push({ c0: s.c0, c1: r.c0 });
        if (r.c1 < s.c1) next.push({ c0: r.c1, c1: s.c1 });
      }
      segs = next;
    }
  }
  return segs;
};

/** 新增/合并标记：同色同行且内容身份一致时追加 ranges；每条写操作后通知重绘。
 *  已高亮过的区间只补未覆盖部分，保证一处文字只有一层底色。 */
export const addCharMarks = (sessionId: string, hex: string, inputs: CharMarkInput[]): void => {
  if (!sessionId || !hex || inputs.length === 0) return;
  let table = charMarks.get(sessionId);
  if (!table) {
    table = new Map();
    charMarks.set(sessionId, table);
  }
  const key = hex.toLowerCase();
  let byLine = table.get(key);
  if (!byLine) {
    byLine = new Map();
    table.set(key, byLine);
  }
  for (const m of inputs) {
    if (m.c1 <= m.c0) continue;
    for (const seg of uncoveredRanges(table, m)) {
      const cur = byLine.get(m.lineNo);
      if (cur && cur.fingerprint === m.fingerprint && cur.ts === m.ts) {
        cur.ranges.push(seg);
      } else {
        byLine.set(m.lineNo, {
          ranges: [seg],
          fingerprint: m.fingerprint,
          ts: m.ts,
        });
      }
    }
  }
  notifyCharMarks();
};

/**
 * 该区间是否已被某个颜色完整覆盖（内容身份一致才算有效覆盖）。
 * 滚动补标时先问一遍：已带底色的位置不必再进 addCharMarks，否则每次输出都要白跑一轮通知重绘。
 */
export const isRangeCovered = (sessionId: string, m: CharMarkInput): boolean => {
  if (m.c1 <= m.c0) return true;
  const table = charMarks.get(sessionId);
  if (!table) return false;
  return uncoveredRanges(table, m).length === 0;
};

/** 按颜色清除：删一个颜色桶；桶空了顺带删会话项，避免空 Map 残留。
 *  同时丢掉该色登记的追踪文本，避免清掉后一滚动又自己长回来。 */
export const clearCharMarkColor = (sessionId: string, hex: string): void => {
  clearMarkTexts(sessionId, hex);
  const table = charMarks.get(sessionId);
  if (!table) return;
  table.delete(hex.toLowerCase());
  if (table.size === 0) charMarks.delete(sessionId);
  notifyCharMarks();
};

/** 清空标记：不传 sessionId 清全部会话，传则只清该会话；追踪文本一并清掉 */
export const clearAllCharMarks = (sessionId?: string): void => {
  if (sessionId) {
    charMarks.delete(sessionId);
    clearMarkTexts(sessionId);
  } else {
    charMarks.clear();
    markTexts.clear();
  }
  notifyCharMarks();
};

/** 画布每帧读取（返回内部 Map 引用，仅只读遍历，勿在外部改） */
export const getCharMarks = (sessionId: string): CharMarkTable | null =>
  charMarks.get(sessionId) ?? null;

/** 菜单「已用颜色」列表：冷路径，右键打开时算一次 */
export const getMarkedColors = (sessionId: string): string[] => {
  const t = charMarks.get(sessionId);
  return t ? Array.from(t.keys()) : [];
};

/**
 * 用户主动输入的命令在终端网格上占据的一段：一条命令可能因超宽自动折行，
 * 因此按「行号 + 显示列区间」逐段登记，绘制时逐段叠加粗体。
 */
export interface CommandSpan {
  /** 绝对内容行号（1-based，与 line_no 同量纲，滚动时稳定） */
  lineNo: number;
  /** 起始显示列（含），宽字符占 2 列 */
  c0: number;
  /** 结束显示列（不含） */
  c1: number;
  /** 期望出现在该区间的命令原文：绘制前逐字校验，回显未追上时不画、行号复用后不贴错 */
  text: string;
}

/** sessionId → (line_no → 命令段)；按行号索引，绘制时随视口行 O(1) 命中 */
const commandSpans = new Map<string, Map<number, CommandSpan>>();

/** 一条已提交命令占用的连续命令行（可能因自动折行占多行） */
export interface CommandGroup {
  /** 命令行首行 line_no（分组/折叠状态的主键） */
  startLine: number;
  /** 命令行末行 line_no（命令自动折行时大于 startLine） */
  endLine: number;
  /** 各命令行上的粗体段，用于内容身份校验（行号复用后不贴错、不误折叠） */
  spans: CommandSpan[];
}

/** sessionId → 按 startLine 升序排列的命令组；折叠归属与输出区间按它计算 */
const commandGroups = new Map<string, CommandGroup[]>();

/** sessionId → 当前处于折叠状态的命令组 startLine 集合（按会话隔离，不持久化） */
const foldedGroups = new Map<string, Set<number>>();

/** 单会话最多保留的命令段数（含折行段）：回滚窗口内正常达不到此上限，仅作异常增长兜底 */
const COMMAND_SPAN_MAX = 4096;
/** 单会话最多保留的命令组数：限制折叠布局遍历与右键归属查找的规模 */
const COMMAND_GROUP_MAX = 2048;

/** 登记一条命令折行后的全部段；空段（c1<=c0）与空文本忽略 */
export const addCommandSpans = (sessionId: string, spans: CommandSpan[]): void => {
  if (!sessionId || spans.length === 0) return;
  let byLine = commandSpans.get(sessionId);
  if (!byLine) {
    byLine = new Map();
    commandSpans.set(sessionId, byLine);
  }
  const valid: CommandSpan[] = [];
  for (const s of spans) {
    if (s.c1 > s.c0 && s.text) {
      byLine.set(s.lineNo, s);
      valid.push(s);
    }
  }
  // Map 保持插入序，而 line_no 随输出单调递增：从最早插入的键开始丢弃即是丢弃最老命令
  if (byLine.size > COMMAND_SPAN_MAX) {
    let drop = byLine.size - COMMAND_SPAN_MAX;
    for (const key of byLine.keys()) {
      if (drop <= 0) break;
      byLine.delete(key);
      drop -= 1;
    }
  }
  if (valid.length === 0) return;
  // 同一次登记的各行属于同一条命令：取最小/最大行号为命令组范围。
  // 同一命令改写（cd 模糊匹配等）会先 removeCommandSpans 清旧组再登记新组；
  // 这里仍按行号重叠做一次去重，避免异常重叠产生两个互相覆盖的组。
  const startLine = Math.min(...valid.map((s) => s.lineNo));
  const endLine = Math.max(...valid.map((s) => s.lineNo));
  const group: CommandGroup = {
    startLine,
    endLine,
    spans: [...valid].sort((a, b) => a.lineNo - b.lineNo),
  };
  let groups = commandGroups.get(sessionId);
  if (!groups) {
    groups = [];
    commandGroups.set(sessionId, groups);
  }
  groups = groups.filter((g) => g.endLine < startLine || g.startLine > endLine);
  groups.push(group);
  groups.sort((a, b) => a.startLine - b.startLine);
  if (groups.length > COMMAND_GROUP_MAX) {
    groups.splice(0, groups.length - COMMAND_GROUP_MAX);
  }
  commandGroups.set(sessionId, groups);
  // 被裁剪掉或重叠替换掉的旧组，其折叠状态一并清理，避免指向不存在的组
  const folded = foldedGroups.get(sessionId);
  if (folded) {
    const alive = new Set(groups.map((g) => g.startLine));
    for (const ln of Array.from(folded)) {
      if (!alive.has(ln)) folded.delete(ln);
    }
    if (folded.size === 0) foldedGroups.delete(sessionId);
  }
};

/**
 * 移除某条已登记命令占用的粗体段（按行号删除）：供 Enter 后命令文本被改写时先清旧段，
 * 再按最终文本重新登记，避免旧折行残段与改写后的新段重叠。
 */
export const removeCommandSpans = (sessionId: string, lineNos: number[]): void => {
  const byLine = commandSpans.get(sessionId);
  if (byLine) {
    for (const ln of lineNos) byLine.delete(ln);
    if (byLine.size === 0) commandSpans.delete(sessionId);
  }
  const groups = commandGroups.get(sessionId);
  if (groups && lineNos.length) {
    let lo = Infinity;
    let hi = -Infinity;
    for (const ln of lineNos) {
      if (ln < lo) lo = ln;
      if (ln > hi) hi = ln;
    }
    const kept = groups.filter((g) => g.endLine < lo || g.startLine > hi);
    if (kept.length !== groups.length) {
      if (kept.length) commandGroups.set(sessionId, kept);
      else commandGroups.delete(sessionId);
      const folded = foldedGroups.get(sessionId);
      if (folded) {
        for (const ln of lineNos) folded.delete(ln);
        const alive = new Set(kept.map((g) => g.startLine));
        for (const ln of Array.from(folded)) {
          if (!alive.has(ln)) folded.delete(ln);
        }
        if (folded.size === 0) foldedGroups.delete(sessionId);
      }
    }
  }
};

/** 画布每帧读取（返回内部 Map 引用，仅只读遍历，勿在外部修改） */
export const getCommandSpans = (sessionId: string): Map<number, CommandSpan> | null =>
  commandSpans.get(sessionId) ?? null;

/** 读取某会话的命令组（返回内部只读数组，调用方不得修改） */
export const getCommandGroups = (sessionId: string): readonly CommandGroup[] | null =>
  commandGroups.get(sessionId) ?? null;

/** 清空命令粗体登记：不传 sessionId 清全部（清屏），传则只清该会话；折叠状态同步清空 */
export const clearCommandSpans = (sessionId?: string): void => {
  if (sessionId) {
    commandSpans.delete(sessionId);
    commandGroups.delete(sessionId);
    foldedGroups.delete(sessionId);
  } else {
    commandSpans.clear();
    commandGroups.clear();
    foldedGroups.clear();
  }
};

/** 某会话是否有处于折叠状态的命令（用于右键菜单与搜索联动快速判断） */
export const hasAnyFold = (sessionId: string): boolean =>
  (foldedGroups.get(sessionId)?.size ?? 0) > 0;

/** 读取某会话已折叠命令的 startLine 集合（返回内部引用，调用方只读遍历） */
export const getFoldedGroups = (sessionId: string): ReadonlySet<number> | null =>
  foldedGroups.get(sessionId) ?? null;

/** 查询某条命令是否已折叠 */
export const isGroupFolded = (sessionId: string, startLine: number): boolean =>
  foldedGroups.get(sessionId)?.has(startLine) ?? false;

/** 折叠一条命令：只记录命令组 startLine，隐藏范围由画布按当前快照动态计算 */
export const foldGroup = (sessionId: string, startLine: number): void => {
  if (!sessionId) return;
  const groups = commandGroups.get(sessionId);
  if (!groups?.some((g) => g.startLine === startLine)) return;
  let folded = foldedGroups.get(sessionId);
  if (!folded) {
    folded = new Set();
    foldedGroups.set(sessionId, folded);
  }
  folded.add(startLine);
};

/** 批量折叠命令（「折叠所有命令」一次写入，避免多次通知） */
export const foldGroups = (sessionId: string, startLines: number[]): void => {
  if (!sessionId || startLines.length === 0) return;
  const groups = commandGroups.get(sessionId);
  if (!groups || groups.length === 0) return;
  const known = new Set(groups.map((g) => g.startLine));
  let folded = foldedGroups.get(sessionId);
  if (!folded) {
    folded = new Set();
    foldedGroups.set(sessionId, folded);
  }
  for (const startLine of startLines) {
    if (known.has(startLine)) folded.add(startLine);
  }
  if (folded.size === 0) foldedGroups.delete(sessionId);
};

/** 展开一条命令（无该折叠状态时无副作用） */
export const unfoldGroup = (sessionId: string, startLine: number): void => {
  if (!sessionId) return;
  const folded = foldedGroups.get(sessionId);
  if (!folded) return;
  folded.delete(startLine);
  if (folded.size === 0) foldedGroups.delete(sessionId);
};

/** 展开某会话全部折叠命令 */
export const unfoldAllGroups = (sessionId: string): void => {
  if (!sessionId) return;
  foldedGroups.delete(sessionId);
};

/**
 * 已高亮文本登记表：sessionId → (颜色 hex → 文本集合)。
 * 标记是按「行号 + 内容身份」存的，视口里没出现过的行不会被标到；为了让用户回看历史 /
 * 新输出滚入时冒出来的同样字符也带高亮，这里记住用户高亮过的文本本身，
 * 由画布在快照更新时按它做增量补标（见 TerminalCanvas.syncWatchedMarks）。
 */
const markTexts = new Map<string, Map<string, Set<string>>>();

/** 登记一串被高亮过的文本（同色同串自动去重） */
export const addMarkText = (sessionId: string, hex: string, text: string): void => {
  if (!sessionId || !hex || !text) return;
  let byColor = markTexts.get(sessionId);
  if (!byColor) {
    byColor = new Map();
    markTexts.set(sessionId, byColor);
  }
  const key = hex.toLowerCase();
  let set = byColor.get(key);
  if (!set) {
    set = new Set();
    byColor.set(key, set);
  }
  set.add(text);
};

/** 读取某会话的追踪文本（返回内部 Map 引用，调用方只读遍历） */
export const getMarkTexts = (sessionId: string): Map<string, Set<string>> | null =>
  markTexts.get(sessionId) ?? null;

/** 清追踪文本：传 hex 只清该色，不传清整个会话 */
export const clearMarkTexts = (sessionId: string, hex?: string): void => {
  if (!hex) {
    markTexts.delete(sessionId);
    return;
  }
  const byColor = markTexts.get(sessionId);
  if (!byColor) return;
  byColor.delete(hex.toLowerCase());
  if (byColor.size === 0) markTexts.delete(sessionId);
};

/** 终端提交 cd 类命令时通知文件面板（detail: { sessionId, target }）。
 *  target 是终端侧已折算并校验过存在性的**绝对目录**（不是用户敲的原始参数）：
 *  面板可能已被手动导航到别处，交给它按自己的当前目录二次解析会算错并回写坏值（DEF-70）。 */
export const SESSION_CWD_EVENT = "mytermbuddy:session-cwd";

/**
 * 会话元数据变化事件（改名 / 改目录）：由修改源头在底层统一派发，订阅方据此同步自身状态。
 * detail: { sessionId, title?, cwd? }——各字段可选，只带本次真正变化的项。
 * 用途：固定快照需要实时跟随 tab 的名字与目录变化，不必等周期 sweep 或各 UI 入口手动调用。
 * 放在非响应式的 termRegistry 而非 store 中，避免 store 间互相 import 形成循环依赖。
 */
export const SESSION_META_EVENT = "mytermbuddy:session-meta";
export interface SessionMetaChange {
  sessionId: string;
  title?: string;
  cwd?: string;
}
/** 派发会话元数据变化（浏览器环境用 window CustomEvent，与 SESSION_CWD_EVENT 同模式） */
export const emitSessionMeta = (change: SessionMetaChange): void => {
  window.dispatchEvent(new CustomEvent(SESSION_META_EVENT, { detail: change }));
};

/**
 * 需要查进程真实 cwd 的 shell：chdir 会同步到 Win32 进程 cwd（PEB），查询最准。
 * Git Bash(MSYS2)/WSL 进程 cwd 不随 cd 变化，查到的是启动时旧值，必须排除；
 * SSH 由远端 shell 解析，进程 cwd 同样无意义。放在本模块供 paneStore / pinnedStore
 * 共用，避免两处各写一份集合产生分类漂移。
 */
export const PEB_CWD_SHELLS = new Set(["cmd", "powershell", "pwsh"]);

/** cd 跟踪记录：目录 + 最近生效时刻。与进程 cwd 实时值比较新旧，统一「当前目录」真值源（DEF-09） */
export interface SessionCwdRecord {
  path: string;
  at: number;
}

/** 每个会话最近一次生效的 cd 目录（切 tab 时恢复；非响应式，由事件显式通知） */
const sessionCwd = new Map<string, SessionCwdRecord>();

/**
 * 每个主机最近一次已知工作目录（仅本次运行期有效，不落盘）。
 * 同主机再开新会话时用它作为起始目录，优先于主机配置的「默认进入路径」。
 * 与 sessionCwd 分开存放：tab 卸载时 dropSnapshot 会清 sessionCwd，
 * 但主机目录要保留到进程结束，否则「关掉旧 tab 再新建」就继承不到上一个会话的目录。
 */
const hostCwd = new Map<string, SessionCwdRecord>();

/** 记录会话当前目录（仅目录校验通过后写入），并派发元数据事件通知固定快照等订阅方。
 *  hostId 非空时顺带刷新「该主机最近目录」，供同主机新会话继承起始目录。 */
export const setSessionCwd = (sessionId: string, path: string, hostId?: string): void => {
  if (!sessionId) return;
  const at = Date.now();
  sessionCwd.set(sessionId, { path, at });
  if (hostId && path) hostCwd.set(hostId, { path, at });
  emitSessionMeta({ sessionId, cwd: path });
};

/** 读取主机最近一次已知工作目录（无记录返回 null）：新会话据此继承起始目录 */
export const getHostCwd = (hostId: string): string | null =>
  hostId ? (hostCwd.get(hostId)?.path ?? null) : null;

/** 清除某主机的最近目录记忆：嵌套 ssh 后本会话记录的目录属于内层主机，不能带给外层主机的新会话 */
export const clearHostCwd = (hostId?: string): void => {
  if (hostId) hostCwd.delete(hostId);
};

/** 读取会话当前目录（无 cd 记录返回 null） */
export const getSessionCwd = (sessionId: string): string | null =>
  sessionCwd.get(sessionId)?.path ?? null;

/** 读取带时间戳的 cd 跟踪记录：resolveLiveCwd 据此判断跟踪值与进程 cwd 的新旧（DEF-09） */
export const getSessionCwdInfo = (sessionId: string): SessionCwdRecord | null =>
  sessionCwd.get(sessionId) ?? null;

/** 重置会话的 cd 跟踪：进入嵌套 SSH 后旧目录属于外层主机，不可再沿用到内层会话（DEF-09） */
export const clearSessionCwd = (sessionId: string): void => {
  sessionCwd.delete(sessionId);
};

/**
 * 每个会话最近一次「尚未被文件面板消费」的 cd 目标（原样保存）。
 * 文件面板是 v-if 挂载的：关闭期间的 cd 事件没人接，先记下目标字符串，
 * 面板再次打开时再按当时的基准目录解析 + 校验。
 * Git Bash（MSYS2）不把 chdir 同步到 Win32 进程 cwd，只能走这条命令跟踪链路。
 */
const pendingCwdTarget = new Map<string, string>();

/** 登记一次 cd 目标（覆盖式，只保留最近一次） */
export const setPendingCwdTarget = (sessionId: string, target: string): void => {
  if (sessionId) pendingCwdTarget.set(sessionId, target);
};

/** 取走并清除待处理的 cd 目标（面板打开时消费一次） */
export const takePendingCwdTarget = (sessionId: string): string | null => {
  const t = pendingCwdTarget.get(sessionId);
  if (t === undefined) return null;
  pendingCwdTarget.delete(sessionId);
  return t;
};

/** 面板已实时跟随过该目标时清除待处理记录（避免下次打开被旧目标再跳一次） */
export const clearPendingCwdTarget = (sessionId: string, target: string): void => {
  if (pendingCwdTarget.get(sessionId) === target) pendingCwdTarget.delete(sessionId);
};

/** tab 卸载时清理（避免残留；搜索只遍历现有 tab，残留本身无害，仅求干净） */
export const dropSnapshot = (sessionId: string): void => {
  if (!sessionId) return;
  registry.delete(sessionId);
  searchHighlights.delete(sessionId);
  charMarks.delete(sessionId);
  commandSpans.delete(sessionId);
  commandGroups.delete(sessionId);
  foldedGroups.delete(sessionId);
  markTexts.delete(sessionId);
  sessionCwd.delete(sessionId);
  pendingCwdTarget.delete(sessionId);
};
