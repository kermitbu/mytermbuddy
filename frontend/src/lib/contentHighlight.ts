/**
 * contentHighlight —— 终端内容智能配色匹配器（纯前端渲染层叠加）
 *
 * 用途：对终端输出做语义着色——日志级别（error/warn/info/debug）、数字与十六进制、
 * 时间戳 / IP / 路径 / URL 与普通文字颜色区分，便于扫读定位。
 * 只改显示颜色，不改文本本身：复制、搜索、选区语义均不受影响。
 *
 * 分层：
 * - 本模块负责「按行匹配出着色片段」，结果按 (sessionId, 行内容键) 缓存——滚动与重绘走
 *   缓存零正则，只有内容变化 / 新出现的行才重新匹配；
 * - TerminalCanvas 负责绘制：只让「无 ANSI 显式颜色（前景、背景均为默认色）」的单元格
 *   跟随片段颜色，ls / git diff / 彩色日志框架的输出保持原色；全屏程序（alt-screen）不启用。
 *   片段只记「颜色槽位」，具体色值由画布按当前主题解析——主题切换无需作废缓存；
 * - configStore 在规则配置变化时调 setContentHighlightRules（重编译并作废全部缓存）。
 *
 * 片段表编码：Int32Array，每片段 3 个整数 [c0, c1, slot]——显示列区间 [c0,c1)（宽字符占
 * 2 列，与选区 / 命令段同量纲）+ 颜色槽位（内置类别 0..7，自定义规则 HL_RULE_BASE + 规则序号）。
 * 按 c0 升序且互不重叠（优先级抢占保证）。
 */

/** 内置着色类别；数组下标即槽位，绘制侧按同一下标取主题色 */
export const HL_KINDS = ["error", "warn", "info", "debug", "number", "timestamp", "ip", "path"] as const;
export type ContentKind = (typeof HL_KINDS)[number];
const KIND_SLOT: Record<ContentKind, number> = Object.fromEntries(
  HL_KINDS.map((k, i) => [k, i]),
) as Record<ContentKind, number>;

/** 自定义规则片段的槽位起点：槽位 = HL_RULE_BASE + 规则在配置中的序号 */
export const HL_RULE_BASE = 16;

/** 设置页下发的自定义规则（与 Rust `ContentHighlightRule` 字段一一对应） */
export interface ContentHighlightRuleInput {
  pattern: string;
  color: string;
}

// ===== 内置模式 =====
// 扫描顺序即优先级：后扫到的命中若与已占区间重叠则整段放弃（先到先得）。
// 先占「大块结构」（时间戳 / IP / URL / 路径），再是关键字，最后数字——
// 这样 /var/log/nginx/error.log 整条按路径着色，而不是只染其中的 error 再把路径整段丢掉。
// 正则均为模块级 /g 常量：匹配在同步单线程内完成，exec 循环前重置 lastIndex 即可复用。

/** 全角标点：URL 与 Windows 路径的终点（否则「见 https://a.b/c。详情」会把句号后的文字吞进去）。
 *  只收全角字符——半角冒号是端口 / 盘符的一部分，不能当终点 */
const CJK_PUNCT = "，。；、！？：“”‘’《》〈〉（）【】「」『』";

/**
 * 日志级别关键字：整词、大小写不敏感（cargo / npm / systemd 用小写，Spring / syslog 用大写）；
 * 排除紧跟「.扩展名」的写法（error.log / warn.txt 是文件名，不是日志级别）。
 */
const RE_KEYWORD =
  /\b(ERROR|FATAL|FAIL|FAILED|FAILURE|PANIC|CRITICAL|CRIT|WARN|WARNING|INFO|SUCCESS|SUCCEEDED|DEBUG|TRACE)\b(?!\.[A-Za-z0-9_])/gi;
/** 级别词（大写归一后）→ 类别 */
const KEYWORD_KIND: Record<string, ContentKind> = {
  ERROR: "error",
  FATAL: "error",
  FAIL: "error",
  FAILED: "error",
  FAILURE: "error",
  PANIC: "error",
  CRITICAL: "error",
  CRIT: "error",
  WARN: "warn",
  WARNING: "warn",
  INFO: "info",
  SUCCESS: "info",
  SUCCEEDED: "info",
  DEBUG: "debug",
  TRACE: "debug",
};

/**
 * 时间戳：ISO 日期（可带 T/空格 + 时间，秒 / 毫秒 / 时区可选）、斜杠日期（可带时间），
 * 以及必须带秒的裸时间 HH:MM:SS[.ms]（含 [HH:MM:SS]）。裸时间不带秒时不认——
 * 16:9 这类比值与 HH:MM 无法区分，交由数字着色。
 */
const RE_TIMESTAMP =
  /\b\d{4}-\d{2}-\d{2}(?:[ T]\d{2}:\d{2}(?::\d{2}(?:[.,]\d+)?)?(?:Z|[+-]\d{2}:?\d{2})?)?|\b\d{4}\/\d{2}\/\d{2}(?: \d{2}:\d{2}(?::\d{2})?)?|\b\d{2}:\d{2}:\d{2}(?:[.,]\d+)?/g;

/** IPv4：点分四段（端口不属于 IP 本体，不抢） */
const RE_IP = /\b\d{1,3}(?:\.\d{1,3}){3}\b/g;

/** URL：http / https，到空白、引号、括号或中英文标点为止 */
const RE_URL = new RegExp(`\\bhttps?:\\/\\/[^\\s'"<>()\\[\\],${CJK_PUNCT}]+`, "gi");

/** Windows 盘符绝对路径 */
const RE_WIN_PATH = new RegExp(`\\b[A-Za-z]:\\\\[^\\s'"(),;\\[\\]${CJK_PUNCT}]+`, "g");

/** Unix 绝对路径与 ~ 家目录路径（可含多段）；匹配后校验前导字符，见 isPathStart */
const RE_UNIX_PATH = /(?:~\/|\/)[A-Za-z0-9._@+-]+(?:\/[A-Za-z0-9._@+-]+)*/g;

/**
 * 数字：十六进制优先（否则 0x1F 会被拆成 0 + x）；支持千分位、小数与百分比。
 * 不要求结尾词边界——「10ms」「3.5s」这类带单位的量也应整体识别；起始要求词边界，
 * 使 x86_64 / S3 这类「字母紧贴数字」的标识符不被当成数量。
 */
const RE_NUMBER = /\b0x[0-9A-Fa-f]+\b|\b(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?%?/g;

/** 单行片段数上限：整行都是数字 / 超长十六进制 dump 的病态行不拖垮绘制 */
const MAX_SEGMENTS_PER_LINE = 256;
/** 单会话缓存行数上限：超出按 Map 插入序淘汰最旧（与折叠行缓存同量级） */
const CACHE_MAX_PER_SESSION = 2048;
/** 自定义规则条数上限（与 Rust sanitize 的上限一致，超出部分忽略） */
const MAX_RULES = 32;

/** 空片段表：无命中的行共用这一份，绘制侧以 length === 0 快速跳过 */
const EMPTY: Int32Array = new Int32Array(0);

/** sessionId → (行内容键 → 片段表)；命中路径只做两次 Map 查找 */
const cache = new Map<string, Map<number, Int32Array>>();

/** 已编译的自定义规则：按配置序号对齐（槽位 = HL_RULE_BASE + 序号），非法正则为 null 永不命中 */
let compiledRules: ({ re: RegExp } | null)[] = [];
/** 自定义规则的颜色原值（色板名或 #rrggbb，与 compiledRules 同序），由画布按主题解析 */
let ruleColorIds: string[] = [];

/**
 * 下发自定义规则：重编译并作废全部缓存。规则变了旧片段的颜色槽位即失效，必须丢弃。
 * 非法正则按约定忽略（设置页已标出无效行），不阻断其它规则。
 */
export const setContentHighlightRules = (rules: readonly ContentHighlightRuleInput[] | undefined): void => {
  const next: ({ re: RegExp } | null)[] = [];
  const colors: string[] = [];
  for (const rule of Array.isArray(rules) ? rules.slice(0, MAX_RULES) : []) {
    const pattern = typeof rule?.pattern === "string" ? rule.pattern.trim() : "";
    const color = typeof rule?.color === "string" ? rule.color.trim() : "";
    colors.push(color);
    let compiled: { re: RegExp } | null = null;
    if (pattern) {
      try {
        // 大小写不敏感与 config.yaml 注释口径一致；/g 支持一行多命中
        compiled = { re: new RegExp(pattern, "gi") };
      } catch {
        // 非法正则：compiled 保持 null，该规则永不命中
      }
    }
    next.push(compiled);
  }
  compiledRules = next;
  ruleColorIds = colors;
  cache.clear();
};

/** 自定义规则的颜色原值列表（只读，与槽位 HL_RULE_BASE + i 对应） */
export const getContentRuleColors = (): readonly string[] => ruleColorIds;

/** tab 卸载 / 会话换绑时清理该会话缓存（不传 sessionId 清全部） */
export const dropContentHighlightCache = (sessionId?: string): void => {
  if (sessionId) cache.delete(sessionId);
  else cache.clear();
};

/** 匹配用预分配缓冲（模块级复用、按需扩容，避免逐行分配 typed array） */
let claimedScratch = new Uint8Array(1024);
/** 码元边界 → 显示列映射 cols[i]（长 n+1）；宽字符占 2 列，代理对整体推进 */
let colsScratch = new Int32Array(1025);
/** 片段暂存（每片段 3 个整数），结果复制出连续片段表后即可复用 */
let segScratch = new Int32Array(MAX_SEGMENTS_PER_LINE * 3);

/** 单会话缓存超上限时按 Map 插入序淘汰最旧条目（单行与折行链共用同一配额） */
const evictContentCache = (byLine: Map<number, Int32Array>): void => {
  let drop = byLine.size - CACHE_MAX_PER_SESSION;
  if (drop <= 0) return;
  for (const k of byLine.keys()) {
    if (drop <= 0) break;
    byLine.delete(k);
    drop -= 1;
  }
};

/**
 * 取一行的着色片段表（Int32Array，[c0,c1,slot] × n，按 c0 升序；返回内部引用，调用方只读）。
 * 缓存命中只做指纹计算 + Map 查找；未命中才做正则匹配。
 * @param sessionId 会话 id（缓存分桶）
 * @param runs 行游程（只读 text，拼接即行文本）
 */
export const getContentSegments = (sessionId: string, runs: { text: string }[]): Int32Array => {
  if (!sessionId) return EMPTY;
  // 行内容键：逐 UTF-16 码元 FNV-1a（零分配）再混入长度——不同长度的行即便指纹撞车也不共用片段表
  let n = 0;
  let h = 2166136261;
  for (const run of runs) {
    const t = run.text;
    for (let i = 0; i < t.length; i++) {
      h = Math.imul(h ^ t.charCodeAt(i), 16777619);
    }
    n += t.length;
  }
  const key = (Math.imul(h >>> 0, 31) ^ n) >>> 0;
  let byLine = cache.get(sessionId);
  if (!byLine) {
    byLine = new Map();
    cache.set(sessionId, byLine);
  }
  const hit = byLine.get(key);
  if (hit !== undefined) return hit;
  const segs = matchLine(runs, n);
  byLine.set(key, segs);
  evictContentCache(byLine);
  return segs;
};

/** Unix 路径起点校验：前导字符是字母数字 / 点 / 斜杠 / 冒号等时说明匹配落在更长 token 内部
 *  （ftp:// 的后半段、a/b/c、3/4 这类），拒绝染色；行首（无前导字符）放行 */
const isPathStart = (text: string, index: number): boolean => {
  if (index === 0) return true;
  return !/[A-Za-z0-9._/@+~:\-]/.test(text[index - 1]);
};

/**
 * 对一段逻辑行文本按优先级匹配全部类别并输出片段表（仅缓存未命中调用，可用暂存缓冲）。
 * 文本既可来自单个物理行，也可来自自动折行链的无分隔拼接：终端折行不插入换行符，
 * 拼接后的长路径 / URL / 数字与原始输出一致。
 * @param text 逻辑行完整文本
 * @param n 文本长度（UTF-16 码元数）
 * @returns 片段表 `[c0,c1,slot] × count`（按 c0 升序、互不重叠）；无命中返回共享空表
 */
const matchText = (text: string, n: number): Int32Array => {
  if (n === 0) return EMPTY;
  if (claimedScratch.length < n) {
    // 一次扩到 2 倍，减少长行反复 grow
    const cap = Math.max(1024, n * 2);
    claimedScratch = new Uint8Array(cap);
    colsScratch = new Int32Array(cap + 1);
  }
  const claimed = claimedScratch;
  const cols = colsScratch;
  claimed.fill(0, 0, n);
  // 码元边界 → 显示列：宽字符占 2 列；代理对整体作为一个字符推进（与画布 isWide 同口径）
  let col = 0;
  for (let i = 0; i < n; ) {
    const cp = text.codePointAt(i) ?? 0;
    const len = cp > 0xffff ? 2 : 1;
    col += isWide(cp) ? 2 : 1;
    for (let k = 1; k <= len; k++) cols[i + k] = col;
    i += len;
  }

  let count = 0;
  /** 优先级抢占：区间内任一码元已被更高优先级占用则整段放弃（先到先得） */
  const claim = (start: number, end: number, slot: number): void => {
    if (end <= start || count >= MAX_SEGMENTS_PER_LINE) return;
    for (let i = start; i < end; i++) {
      if (claimed[i] !== 0) return;
    }
    for (let i = start; i < end; i++) claimed[i] = 1;
    segScratch[count * 3] = cols[start];
    segScratch[count * 3 + 1] = cols[end];
    segScratch[count * 3 + 2] = slot;
    count += 1;
  };
  /**
   * 在整行上跑一个模式：逐命中调 claim。accept 返回颜色槽位，返回负值表示放弃该命中
   * （如非路径起点的 Unix 路径候选）。exec 循环前重置 lastIndex（/g 有状态）。
   */
  const scan = (re: RegExp, accept: (m: RegExpExecArray) => number): void => {
    re.lastIndex = 0;
    for (let m = re.exec(text); m !== null; m = re.exec(text)) {
      const slot = accept(m);
      if (slot >= 0) claim(m.index, m.index + m[0].length, slot);
      if (m[0].length === 0) re.lastIndex += 1; // 防零宽匹配死循环
    }
  };

  // 1. 用户自定义规则：显式意图最高优先
  for (let i = 0; i < compiledRules.length; i++) {
    const rule = compiledRules[i];
    if (rule) scan(rule.re, () => HL_RULE_BASE + i);
  }
  // 2. 时间戳
  scan(RE_TIMESTAMP, () => KIND_SLOT.timestamp);
  // 3. IPv4
  scan(RE_IP, () => KIND_SLOT.ip);
  // 4. URL
  scan(RE_URL, () => KIND_SLOT.path);
  // 5. 绝对路径（Windows 盘符 / Unix 与 ~ 家目录）
  scan(RE_WIN_PATH, () => KIND_SLOT.path);
  scan(RE_UNIX_PATH, (m) => (isPathStart(text, m.index) ? KIND_SLOT.path : -1));
  // 6. 日志级别关键字
  scan(RE_KEYWORD, (m) => KIND_SLOT[KEYWORD_KIND[m[0].toUpperCase()]]);
  // 7. 数字 / 十六进制 / 百分比
  scan(RE_NUMBER, () => KIND_SLOT.number);

  if (count === 0) return EMPTY;
  // 片段互不重叠故 c0 唯一；个数是个位到两位数，插入排序零分配且最快
  for (let i = 1; i < count; i++) {
    const c0 = segScratch[i * 3];
    const c1 = segScratch[i * 3 + 1];
    const slot = segScratch[i * 3 + 2];
    let j = i - 1;
    while (j >= 0 && segScratch[j * 3] > c0) {
      segScratch[(j + 1) * 3] = segScratch[j * 3];
      segScratch[(j + 1) * 3 + 1] = segScratch[j * 3 + 1];
      segScratch[(j + 1) * 3 + 2] = segScratch[j * 3 + 2];
      j -= 1;
    }
    segScratch[(j + 1) * 3] = c0;
    segScratch[(j + 1) * 3 + 1] = c1;
    segScratch[(j + 1) * 3 + 2] = slot;
  }
  return segScratch.slice(0, count * 3);
};

/** 对单个物理行的游程匹配着色片段（冷路径可有少量分配） */
const matchLine = (runs: { text: string }[], n: number): Int32Array => {
  if (n === 0) return EMPTY;
  // 直接累加成行文本（V8 rope 优化），不经中间数组
  let text = "";
  for (const r of runs) text += r.text;
  return matchText(text, n);
};

/**
 * 折行链行片段缓存键：由整条逻辑行内容指纹与总长度打底，混入列宽、链行数与目标行下标，
 * 最后映射到负整数——单行内容键始终非负，保证同内容单行与折行链片段不会互相串用。
 * @param h 折行链逐码元 FNV-1a 哈希
 * @param n 折行链总码元数
 * @param cols 终端列数（每行全局列跨度）
 * @param rowCount 链内物理行数
 * @param rowIndex 目标行在链中的下标
 */
const wrappedCacheKey = (
  h: number,
  n: number,
  cols: number,
  rowCount: number,
  rowIndex: number,
): number => {
  let k = (Math.imul(h >>> 0, 31) ^ n) >>> 0;
  k = (Math.imul(k ^ (cols | 0), 0x9e3779b1) ^ Math.imul(rowCount, 0x85ebca6b)) >>> 0;
  k = (Math.imul(k, 0xc2b2ae35) ^ Math.imul(rowIndex + 1, 0x27d4eb2f)) >>> 0;
  return -(1 + (k & 0x7fffffff));
};

/** 自动折行链中的一个物理行（画布传入行数据子集，避免依赖组件内部类型） */
export interface WrappedContentRow {
  runs: { text: string }[];
}

/**
 * 取自动折行逻辑行中某一物理行的着色片段表（返回内部引用，调用方只读）。
 * 终端自动折行会把一条逻辑行拆成多个 grid 行（例如长路径第二行开头没有 `/` 或盘符前缀），
 * 单行匹配会漏染续行。本函数把整条链无分隔拼接后统一匹配，再按每行列宽把全局显示列片段
 * 裁剪回目标行，并顺带缓存链上所有行：首次未命中只跑一次正则，之后各物理行绘制直接命中缓存。
 * @param sessionId 会话 id（缓存分桶）
 * @param rows 折行链各物理行（按屏幕顺序，链首到链尾）
 * @param rowIndex 目标行在链中的下标
 * @param cols 终端列数：每条物理行固定 cols 个显示列，行 i 覆盖全局列 [i*cols,(i+1)*cols)
 * @returns 目标行局部列坐标片段表 `[c0,c1,slot] × n`；无命中返回共享空表
 */
export const getWrappedContentSegments = (
  sessionId: string,
  rows: readonly WrappedContentRow[],
  rowIndex: number,
  cols: number,
): Int32Array => {
  if (!sessionId || cols <= 0 || rowIndex < 0 || rowIndex >= rows.length) return EMPTY;
  if (rows.length === 1) return getContentSegments(sessionId, rows[0].runs);
  // 折行链内容键：逐行逐游程哈希，不拼接字符串（命中路径零分配）
  let totalN = 0;
  let h = 2166136261;
  for (const row of rows) {
    for (const run of row.runs) {
      const t = run.text;
      for (let i = 0; i < t.length; i++) {
        h = Math.imul(h ^ t.charCodeAt(i), 16777619);
      }
      totalN += t.length;
    }
  }
  const key = wrappedCacheKey(h, totalN, cols, rows.length, rowIndex);
  let byLine = cache.get(sessionId);
  if (!byLine) {
    byLine = new Map();
    cache.set(sessionId, byLine);
  }
  const hit = byLine.get(key);
  if (hit !== undefined) return hit;

  // 未命中：拼接整条逻辑行（V8 rope）跑一次匹配，再按物理行裁剪并缓存链上所有行
  let text = "";
  for (const row of rows) {
    for (const run of row.runs) text += run.text;
  }
  const global = matchText(text, totalN);
  let result: Int32Array = EMPTY;
  for (let r = 0; r < rows.length; r++) {
    const rowStart = r * cols;
    const rowEnd = rowStart + cols;
    let count = 0;
    for (let i = 0; i < global.length; i += 3) {
      if (global[i] >= rowEnd) break; // 全局片段按 c0 升序
      if (global[i + 1] > rowStart) count += 1;
    }
    let rowSegs: Int32Array = EMPTY;
    if (count > 0) {
      rowSegs = new Int32Array(count * 3);
      let w = 0;
      for (let i = 0; i < global.length; i += 3) {
        const c0 = global[i];
        if (c0 >= rowEnd) break;
        const c1 = global[i + 1];
        if (c1 <= rowStart) continue;
        rowSegs[w] = Math.max(c0, rowStart) - rowStart;
        rowSegs[w + 1] = Math.min(c1, rowEnd) - rowStart;
        rowSegs[w + 2] = global[i + 2];
        w += 3;
      }
    }
    byLine.set(wrappedCacheKey(h, totalN, cols, rows.length, r), rowSegs);
    if (r === rowIndex) result = rowSegs;
  }
  evictContentCache(byLine);
  return result;
};

// ===== 终端链接识别（Ctrl+左键跳转；独立于内容配色总开关与自定义规则） =====
// 与着色片段分开缓存：自定义规则或高亮开关变化不得改变可点击的 URL / 路径集合，
// 且悬停查询按行内容指纹命中缓存，不在 mousemove 事件里重跑正则。
// 片段编码 Int32Array，每项 3 个整数 [c0, c1, kind]，按 c0 升序且互不重叠。

/** 链接类型：http/https URL（打开用系统默认浏览器） */
export const LINK_KIND_URL = 0;
/** 链接类型：本机绝对路径（`/...`、`~/...`、`C:\...`；用系统默认方式打开） */
export const LINK_KIND_PATH = 1;

const MAX_LINKS_PER_LINE = 64;
const LINK_CACHE_MAX_PER_SESSION = 2048;
const EMPTY_LINKS: Int32Array = new Int32Array(0);
/** 折行链命中链接的全局显示列跨度 `[g0,g1,kind]`（共享 scratch，调用方立即拷贝） */
const linkSpanScratch = new Int32Array(3);
/** sessionId → (行内容键 → 链接片段表) */
const linkCache = new Map<string, Map<number, Int32Array>>();

/** URL：与着色同一字符集，但点击前裁掉句尾标点（见 trimLinkEnd） */
const RE_LINK_URL = new RegExp(`\\bhttps?:\\/\\/[^\\s'"<>()\\[\\],${CJK_PUNCT}]+`, "gi");
/** Windows 盘符绝对路径：正反斜杠都接受；排除后续冒号/通配符等非法文件名字符 */
const RE_LINK_WIN_PATH = new RegExp(
  `\\b[A-Za-z]:[\\\\/][^\\s'"(),;:<>|?*\\[\\]${CJK_PUNCT}]+`,
  "g",
);
/** Unix 绝对路径 / `~/...` 家目录路径（与着色同一结构，前导字符由 isPathStart 复核） */
const RE_LINK_UNIX_PATH = /(?:~\/|\/)[A-Za-z0-9._@+-]+(?:\/[A-Za-z0-9._@+-]+)*/g;

/** 链接尾部常见句读：`见 https://a.b/c。` / `文件在 /tmp/a.txt.` 不应把标点带进目标 */
const isLinkTailPunct = (code: number): boolean =>
  code === 46 || // .
  code === 44 || // ,
  code === 59 || // ;
  code === 58 || // :
  code === 33 || // !
  code === 63; // ?

const trimLinkEnd = (text: string, start: number, end: number): number => {
  while (end > start && isLinkTailPunct(text.charCodeAt(end - 1))) end -= 1;
  return end;
};

/** 链接匹配用预分配缓冲（仅缓存未命中路径使用，避免逐行分配） */
let linkClaimedScratch = new Uint8Array(1024);
let linkColsScratch = new Int32Array(1025);
let linkScratch = new Int32Array(MAX_LINKS_PER_LINE * 3);

/** 对一段逻辑行文本识别 URL 与本机绝对路径（仅缓存未命中时调用，可用暂存缓冲） */
const matchLinkText = (text: string, n: number): Int32Array => {
  if (n === 0) return EMPTY_LINKS;
  if (linkClaimedScratch.length < n) {
    const cap = Math.max(1024, n * 2);
    linkClaimedScratch = new Uint8Array(cap);
    linkColsScratch = new Int32Array(cap + 1);
  }
  const claimed = linkClaimedScratch;
  const cols = linkColsScratch;
  claimed.fill(0, 0, n);
  // 码元边界 → 显示列（宽字符占 2 列，与绘制/选区同口径）
  let col = 0;
  cols[0] = 0;
  for (let i = 0; i < n; ) {
    const cp = text.codePointAt(i) ?? 0;
    const len = cp > 0xffff ? 2 : 1;
    col += isWide(cp) ? 2 : 1;
    for (let k = 1; k <= len; k++) cols[i + k] = col;
    i += len;
  }

  let count = 0;
  const claim = (start: number, end: number, kind: number): void => {
    if (end <= start || count >= MAX_LINKS_PER_LINE) return;
    for (let i = start; i < end; i++) {
      if (claimed[i] !== 0) return;
    }
    for (let i = start; i < end; i++) claimed[i] = 1;
    linkScratch[count * 3] = cols[start];
    linkScratch[count * 3 + 1] = cols[end];
    linkScratch[count * 3 + 2] = kind;
    count += 1;
  };

  // 1. URL 优先：其内部路径片段不再单独成链接
  RE_LINK_URL.lastIndex = 0;
  for (let m = RE_LINK_URL.exec(text); m !== null; m = RE_LINK_URL.exec(text)) {
    const start = m.index;
    const end = trimLinkEnd(text, start, start + m[0].length);
    // 去掉尾部标点后至少还要保留 `http://` / `https://` + 1 个主机字符
    const schemeLen = text.slice(start, start + 5).toLowerCase() === "https" ? 8 : 7;
    if (end - start > schemeLen) claim(start, end, LINK_KIND_URL);
    if (m[0].length === 0) RE_LINK_URL.lastIndex += 1;
  }
  // 2. Windows 盘符路径
  RE_LINK_WIN_PATH.lastIndex = 0;
  for (let m = RE_LINK_WIN_PATH.exec(text); m !== null; m = RE_LINK_WIN_PATH.exec(text)) {
    const start = m.index;
    const end = trimLinkEnd(text, start, start + m[0].length);
    // 至少保留 `X:\` + 1 个字符，避免把孤立盘符根当成可打开路径
    if (end - start > 3) claim(start, end, LINK_KIND_PATH);
    if (m[0].length === 0) RE_LINK_WIN_PATH.lastIndex += 1;
  }
  // 3. Unix / `~/` 家目录路径：复核前导字符，排除 `foo/bar`、`ftp://...` 内部片段
  RE_LINK_UNIX_PATH.lastIndex = 0;
  for (let m = RE_LINK_UNIX_PATH.exec(text); m !== null; m = RE_LINK_UNIX_PATH.exec(text)) {
    if (!isPathStart(text, m.index)) continue;
    const start = m.index;
    const end = trimLinkEnd(text, start, start + m[0].length);
    if (end - start > 1) claim(start, end, LINK_KIND_PATH);
    if (m[0].length === 0) RE_LINK_UNIX_PATH.lastIndex += 1;
  }

  if (count === 0) return EMPTY_LINKS;
  for (let i = 1; i < count; i++) {
    const c0 = linkScratch[i * 3];
    const c1 = linkScratch[i * 3 + 1];
    const kind = linkScratch[i * 3 + 2];
    let j = i - 1;
    while (j >= 0 && linkScratch[j * 3] > c0) {
      linkScratch[(j + 1) * 3] = linkScratch[j * 3];
      linkScratch[(j + 1) * 3 + 1] = linkScratch[j * 3 + 1];
      linkScratch[(j + 1) * 3 + 2] = linkScratch[j * 3 + 2];
      j -= 1;
    }
    linkScratch[(j + 1) * 3] = c0;
    linkScratch[(j + 1) * 3 + 1] = c1;
    linkScratch[(j + 1) * 3 + 2] = kind;
  }
  return linkScratch.slice(0, count * 3);
};

/** 对单个物理行的游程识别链接片段（冷路径可有少量分配） */
const matchLineLinks = (runs: { text: string }[], n: number): Int32Array => {
  if (n === 0) return EMPTY_LINKS;
  let text = "";
  for (const r of runs) text += r.text;
  return matchLinkText(text, n);
};

/** 链接缓存超上限时按 Map 插入序淘汰最旧条目（单行与折行链共用同一配额） */
const evictLinkCache = (byLine: Map<number, Int32Array>): void => {
  let drop = byLine.size - LINK_CACHE_MAX_PER_SESSION;
  if (drop <= 0) return;
  for (const k of byLine.keys()) {
    if (drop <= 0) break;
    byLine.delete(k);
    drop -= 1;
  }
};

/**
 * 取一行的可点击链接片段表（Int32Array，[c0,c1,kind] × n，按 c0 升序；返回内部引用，调用方只读）。
 * 按 (sessionId, 行内容 FNV 指纹 + 长度) 缓存，命中零正则分配。
 * @param sessionId 会话 id（缓存分桶）
 * @param runs 行游程（只读 text，拼接即行文本）
 */
export const getTerminalLinks = (sessionId: string, runs: { text: string }[]): Int32Array => {
  if (!sessionId) return EMPTY_LINKS;
  let n = 0;
  let h = 2166136261;
  for (const run of runs) {
    const t = run.text;
    for (let i = 0; i < t.length; i++) {
      h = Math.imul(h ^ t.charCodeAt(i), 16777619);
    }
    n += t.length;
  }
  const key = (Math.imul(h >>> 0, 31) ^ n) >>> 0;
  let byLine = linkCache.get(sessionId);
  if (!byLine) {
    byLine = new Map();
    linkCache.set(sessionId, byLine);
  }
  const hit = byLine.get(key);
  if (hit !== undefined) return hit;
  const links = matchLineLinks(runs, n);
  byLine.set(key, links);
  evictLinkCache(byLine);
  return links;
};

/**
 * 计算折行链内容 FNV-1a 指纹与总码元数，写入复用槽位（悬停热路径零对象分配）。
 * 调用方须在再次调用本函数前同步读取槽位结果。
 */
let linkChainHash = 0;
let linkChainLen = 0;
const hashLinkChain = (rows: readonly WrappedContentRow[]): void => {
  let totalN = 0;
  let h = 2166136261;
  for (const row of rows) {
    for (const run of row.runs) {
      const t = run.text;
      for (let i = 0; i < t.length; i++) {
        h = Math.imul(h ^ t.charCodeAt(i), 16777619);
      }
      totalN += t.length;
    }
  }
  linkChainHash = h;
  linkChainLen = totalN;
};

/**
 * 取自动折行逻辑行中某一物理行的可点击链接片段表（返回内部引用，调用方只读）。
 * 与 getWrappedContentSegments 同构：把整条折行链无分隔拼接后统一识别链接，再按各物理行
 * 列宽把全局显示列片段裁剪回目标行并缓存链上所有行，链接跨折行时续行也能命中。
 * 负整数缓存键与单行非负键隔离；命中路径只做指纹哈希与 Map 查找（零正则、零分配）。
 * @param sessionId 会话 id（缓存分桶）
 * @param rows 折行链各物理行（按屏幕顺序，链首到链尾）
 * @param rowIndex 目标行在链中的下标
 * @param cols 终端列数：每条物理行固定 cols 个显示列
 * @returns 目标行局部列坐标片段表 `[c0,c1,kind] × n`；无命中返回共享空表
 */
export const getWrappedTerminalLinks = (
  sessionId: string,
  rows: readonly WrappedContentRow[],
  rowIndex: number,
  cols: number,
): Int32Array => {
  if (!sessionId || cols <= 0 || rowIndex < 0 || rowIndex >= rows.length) return EMPTY_LINKS;
  if (rows.length === 1) return getTerminalLinks(sessionId, rows[0].runs);
  hashLinkChain(rows);
  const h = linkChainHash;
  const totalN = linkChainLen;
  const key = wrappedCacheKey(h, totalN, cols, rows.length, rowIndex);
  let byLine = linkCache.get(sessionId);
  if (!byLine) {
    byLine = new Map();
    linkCache.set(sessionId, byLine);
  }
  const hit = byLine.get(key);
  if (hit !== undefined) return hit;

  // 未命中：拼接整条逻辑行跑一次链接识别，再按物理行裁剪并缓存链上所有行
  let text = "";
  for (const row of rows) {
    for (const run of row.runs) text += run.text;
  }
  const global = matchLinkText(text, totalN);
  let result: Int32Array = EMPTY_LINKS;
  for (let r = 0; r < rows.length; r++) {
    const rowStart = r * cols;
    const rowEnd = rowStart + cols;
    let count = 0;
    for (let i = 0; i < global.length; i += 3) {
      if (global[i] >= rowEnd) break;
      if (global[i + 1] > rowStart) count += 1;
    }
    let rowSegs: Int32Array = EMPTY_LINKS;
    if (count > 0) {
      rowSegs = new Int32Array(count * 3);
      let w = 0;
      for (let i = 0; i < global.length; i += 3) {
        const c0 = global[i];
        if (c0 >= rowEnd) break;
        const c1 = global[i + 1];
        if (c1 <= rowStart) continue;
        rowSegs[w] = Math.max(c0, rowStart) - rowStart;
        rowSegs[w + 1] = Math.min(c1, rowEnd) - rowStart;
        rowSegs[w + 2] = global[i + 2];
        w += 3;
      }
    }
    byLine.set(wrappedCacheKey(h, totalN, cols, rows.length, r), rowSegs);
    if (r === rowIndex) result = rowSegs;
  }
  // 链级全局链接表存到 rowIndex = -1 的专用键：悬停时据此把整条链接拆回各物理行
  byLine.set(wrappedCacheKey(h, totalN, cols, rows.length, -1), global);
  evictLinkCache(byLine);
  return result;
};

/**
 * 取折行链中命中链接在整条逻辑行上的全局显示列跨度 `[g0,g1,kind]`。
 * 悬停热路径调用：复用折行链链接缓存（命中只做指纹哈希与 Map 查找，零正则、零分配），
 * 供画布把同一链接的折行所有片段一起画下划线；返回共享 scratch，调用方须立即拷贝消费。
 * @param sessionId 会话 id（缓存分桶）
 * @param rows 折行链各物理行（按屏幕顺序，链首到链尾）
 * @param rowIndex 命中所在行在链中的下标
 * @param localCol 命中行内显示列（传命中片段起点 c0 即可，必然落在完整链接内）
 * @param cols 终端列数
 * @returns 共享 scratch `[g0,g1,kind]`；未命中返回共享空表
 */
export const getWrappedTerminalLinkSpan = (
  sessionId: string,
  rows: readonly WrappedContentRow[],
  rowIndex: number,
  localCol: number,
  cols: number,
): Int32Array => {
  if (!sessionId || cols <= 0 || rowIndex < 0 || rowIndex >= rows.length) return EMPTY_LINKS;
  hashLinkChain(rows);
  const h = linkChainHash;
  const totalN = linkChainLen;
  const chainKey = wrappedCacheKey(h, totalN, cols, rows.length, -1);
  let byLine = linkCache.get(sessionId);
  if (!byLine) {
    byLine = new Map();
    linkCache.set(sessionId, byLine);
  }
  let global = byLine.get(chainKey);
  if (global === undefined) {
    // 正常悬停流程已先由 getWrappedTerminalLinks 填好链缓存；仅在缓存被淘汰时兜底重算一次
    getWrappedTerminalLinks(sessionId, rows, rowIndex, cols);
    byLine = linkCache.get(sessionId);
    global = byLine && byLine.get(chainKey);
    if (global === undefined) return EMPTY_LINKS;
  }
  const globalCol = rowIndex * cols + localCol;
  for (let i = 0; i < global.length; i += 3) {
    if (globalCol < global[i]) break;
    if (globalCol < global[i + 1]) {
      linkSpanScratch[0] = global[i];
      linkSpanScratch[1] = global[i + 1];
      linkSpanScratch[2] = global[i + 2];
      return linkSpanScratch;
    }
  }
  return EMPTY_LINKS;
};

/**
 * 取折行逻辑行中命中链接的完整目标文本（跨越折行时拼接整条逻辑行）。
 * 仅 Ctrl+左键打开时调用（不是悬停热路径）：按整条链识别一次链接，找出覆盖命中全局列的
 * 完整链接区间，再按显示列映射回逻辑行文本，避免只拿到续行上的半截路径 / URL。
 * @param rows 折行链各物理行（按屏幕顺序，链首到链尾）
 * @param rowIndex 命中所在行在链中的下标
 * @param col 命中行内显示列（传命中片段起点 c0 即可，必然落在完整链接内）
 * @param cols 终端列数
 * @returns 完整链接文本；未命中返回空串
 */
export const getWrappedTerminalLinkTarget = (
  rows: readonly WrappedContentRow[],
  rowIndex: number,
  col: number,
  cols: number,
): string => {
  if (cols <= 0 || rowIndex < 0 || rowIndex >= rows.length) return "";
  let text = "";
  for (const row of rows) {
    for (const run of row.runs) text += run.text;
  }
  const n = text.length;
  if (n === 0) return "";
  const globalCol = rowIndex * cols + col;
  const links = matchLinkText(text, n);
  let linkC0 = -1;
  let linkC1 = -1;
  for (let i = 0; i < links.length; i += 3) {
    if (globalCol < links[i]) break;
    if (globalCol < links[i + 1]) {
      linkC0 = links[i];
      linkC1 = links[i + 1];
      break;
    }
  }
  if (linkC0 < 0) return "";
  // 显示列区间 → 码元区间：逐字符累计显示宽度（与 matchLinkText 的列换算同口径）
  let start = -1;
  let end = -1;
  let displayCol = 0;
  for (let i = 0; i < n; ) {
    if (displayCol >= linkC1) {
      end = i;
      break;
    }
    if (start < 0 && displayCol >= linkC0) start = i;
    const cp = text.codePointAt(i) ?? 0;
    const len = cp > 0xffff ? 2 : 1;
    displayCol += isWide(cp) ? 2 : 1;
    i += len;
  }
  if (start < 0) return "";
  if (end < 0) end = n;
  return text.slice(start, end);
};

/** tab 卸载 / 会话换绑时清理链接缓存（不传 sessionId 清全部） */
export const dropTerminalLinkCache = (sessionId?: string): void => {
  if (sessionId) linkCache.delete(sessionId);
  else linkCache.clear();
};

/**
 * CJK / 全角宽字符判定（与 TerminalCanvas.isWide 同一判定集）：列宽换算必须与绘制侧
 * 逐字符 advance 一致。
 */
function isWide(code: number): boolean {
  return (
    (code >= 0x1100 && code <= 0x115f) ||
    (code >= 0x2e80 && code <= 0xa4cf) ||
    (code >= 0xac00 && code <= 0xd7a3) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0xfe30 && code <= 0xfe6f) ||
    (code >= 0xff00 && code <= 0xff60) ||
    (code >= 0xffe0 && code <= 0xffe6) ||
    (code >= 0x20000 && code <= 0x3fffd)
  );
}
