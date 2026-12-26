/**
 * Nerd Fonts 图标映射
 *
 * 主机 / 终端 tab 前的图标用 Nerd Fonts 字形（与 LazyVim / TokyoNight 风格一致）。
 * 需本机安装 Nerd Font（如 JetBrains Mono Nerd Font / FiraCode Nerd Font）才能渲染，
 * 否则对应图标会显示成豆腐块（□）。
 *
 * codepoint 取自 Nerd Fonts 内置字形集：
 *   linux      = nf-fa-linux        (企鹅，0xf17c)  —— 远程 SSH 主机
 *   server     = nf-fa-server       (机架，0xf233)  —— 可选：用服务器机架代替企鹅
 *   terminal   = nf-fa-terminal     (终端，0xf120)  —— 本地 shell（bash 等）
 *   windows    = nf-fa-windows      (窗口，0xf17a)  —— 兜底：未识别的本地 shell
 *   powershell = 0xf0a0a            —— 本地 PowerShell（md-powershell）
 *   cmd        = 0xebc4             —— 本地 cmd（cod-terminal_cmd）
 *   gitbash    = 0xec71             —— 本地 Git Bash（cod-terminal_git_bash）
 *   bullhorn   = nf-fa-bullhorn     (喇叭，0xf0a1)  —— 群发视图
 *   gear       = nf-fa-cog          (齿轮，0xf013)  —— 设置页视图 tab
 *   comment    = nf-fa-comment      (对话气泡，0xf0e5) —— 反馈与建议视图 tab
 *   robot      = nf-md-robot        (机器人，0xf06a9) —— AI 模式的提示符前缀（画布内绘制）
 *   anglesLeft / anglesRight = nf-fa-angles_left / right (0xf100 / 0xf101) —— 文件穿梭「复制到左/右」
 *   trash      = nf-fa-trash        (垃圾桶，0xf1f8) —— 文件穿梭「删除选中」
 *   eraser     = nf-fa-eraser       (橡皮擦，0xf12d) —— 文件穿梭「清空选择」
 *   arrowUp    = nf-fa-arrow_up     (上箭头，0xf062) —— 文件穿梭「上级目录」
 *   checkSquare = nf-fa-check_square_o (勾选方框，0xf046) —— 文件穿梭「全选」
 *   square     = nf-fa-square_o     (空方框，0xf096) —— 文件穿梭已全选时切换为「取消全选」
 *   exchange   = nf-fa-exchange     (双向箭头，0xf0ec) —— 文件穿梭主标签 / 双栏穿梭
 *   link       = nf-fa-link         (链条，0xf0c1) —— 文件穿梭「同步进入」开关
 *   eye        = nf-fa-eye          (眼睛，0xf06e) —— 文件穿梭「显示隐藏文件」开启
 *   eyeSlash   = nf-fa-eye_slash    (眼睛划线，0xf070) —— 文件穿梭「显示隐藏文件」关闭
 *   folder     = nf-fa-folder       (文件夹，0xf07b) —— 智能补全候选里的目录项
 *   file       = nf-fa-file         (文件，0xf15b) —— 智能补全候选里的文件项
 */
export const NERD = {
  linux: 0xf17c,
  server: 0xf233,
  terminal: 0xf120,
  windows: 0xf17a,
  powershell: 0xf0a0a,
  cmd: 0xebc4,
  gitbash: 0xec71,
  bullhorn: 0xf0a1,
  gear: 0xf013,
  comment: 0xf0e5,
  robot: 0xf06a9,
  anglesLeft: 0xf100,
  anglesRight: 0xf101,
  trash: 0xf1f8,
  eraser: 0xf12d,
  arrowUp: 0xf062,
  checkSquare: 0xf046,
  square: 0xf096,
  exchange: 0xf0ec,
  link: 0xf0c1,
  eye: 0xf06e,
  eyeSlash: 0xf070,
  folder: 0xf07b,
  file: 0xf15b,
} as const;

/** codepoint → 可渲染字符串 */
export const nf = (cp: number): string => String.fromCodePoint(cp);

/**
 * nf-linux-* 系列图标（Nerd Fonts 内置的 Linux 发行版/系统字形），
 * 供「添加主机」弹窗让用户为主机挑选侧栏/标签页前的图标。
 * codepoint 均经 fonttools 核对「打包的 AdwaitaMonoNerdFont-Regular.ttf」实际字形名，
 * 随字体分发，无需本机安装即可渲染。（注意：此字体 nf-linux-* 的真实码位与网上常见
 * Nerd Fonts 备忘录用值整体偏移，故以本字体 cmap 为准，非标准速查表。）
 */
export interface LinuxIcon {
  cp: number;
  label: string;
}
// 以 Linux 为主：企鹅(默认项)置顶，随后常见发行版在前，Windows / macOS 放最后。
// Windows 用 nf-fa-windows (0xf17a)，其余为 nf-linux-* 系列（码位已核对打包字体 cmap）。
export const LINUX_ICONS: LinuxIcon[] = [
  { cp: 0xf31a, label: "Linux (Tux)" },
  { cp: 0xf31b, label: "Ubuntu" },
  { cp: 0xf306, label: "Debian" },
  { cp: 0xf30a, label: "Fedora" },
  { cp: 0xf304, label: "CentOS" },
  { cp: 0xf31d, label: "AlmaLinux" },
  { cp: 0xf316, label: "Red Hat" },
  { cp: 0xf303, label: "Arch" },
  { cp: 0xf30e, label: "Mint" },
  { cp: 0xf312, label: "Manjaro" },
  { cp: 0xf314, label: "openSUSE" },
  { cp: 0xf315, label: "Raspberry Pi" },
  { cp: 0xf30d, label: "Gentoo" },
  { cp: 0xf30c, label: "FreeBSD" },
  { cp: 0xf300, label: "Alpine" },
  { cp: 0xf301, label: "AOSC" },
  { cp: 0xf305, label: "CoreOS" },
  { cp: 0xf307, label: "Devuan" },
  { cp: 0xf308, label: "Docker" },
  { cp: 0xf309, label: "Elementary" },
  { cp: 0xf310, label: "Mageia" },
  { cp: 0xf311, label: "Mandriva" },
  { cp: 0xf313, label: "NixOS" },
  { cp: 0xf318, label: "Slackware" },
  { cp: 0xf317, label: "Sabayon" },
  { cp: 0xf17a, label: "Windows" },
  { cp: 0xf302, label: "macOS (Apple)" },
];

/** 渲染图标用的字体栈（DOM 文本需显式指定 Nerd Font，否则继承 UI 字体时不显示字形） */
export const NERD_FONT_FAMILY =
  '"AdwaitaMono Nerd Font", "JetBrainsMono Nerd Font", "FiraCode Nerd Font", "Cascadia Code", monospace';

/** WSL 发行版名 → nf-linux-* 图标 codepoint（取自主机 shell 标识里的发行版名，如 `local-wsl-Ubuntu-24.04` 的 shell 为 `wsl-ubuntu-24.04`）。
 * 未匹配到具体发行版时回退到「Linux (Tux)」企鹅（0xf31a，即新建窗口图标列表的第一项 / 默认项）。 */
const WSL_DISTRO_ICONS: { test: RegExp; cp: number }[] = [
  { test: /ubuntu/i, cp: 0xf31b },
  { test: /debian/i, cp: 0xf306 },
  { test: /fedora/i, cp: 0xf30a },
  { test: /centos/i, cp: 0xf304 },
  { test: /alma(?:linux)?/i, cp: 0xf31d },
  { test: /(?:red\s?hat|rhel)/i, cp: 0xf316 },
  { test: /arch/i, cp: 0xf303 },
  { test: /mint/i, cp: 0xf30e },
  { test: /manjaro/i, cp: 0xf312 },
  { test: /opensuse|suse/i, cp: 0xf314 },
  { test: /raspberry|rpi/i, cp: 0xf315 },
  { test: /gentoo/i, cp: 0xf30d },
  { test: /freebsd/i, cp: 0xf30c },
  { test: /alpine/i, cp: 0xf300 },
  { test: /docker/i, cp: 0xf308 },
  { test: /elementary/i, cp: 0xf309 },
  { test: /mageia/i, cp: 0xf310 },
  { test: /mandriva/i, cp: 0xf311 },
  { test: /nix/i, cp: 0xf313 },
  { test: /slackware/i, cp: 0xf318 },
  { test: /sabayon/i, cp: 0xf317 },
];

/** 由 WSL 发行版名解析图标；无匹配回退 Tux 企鹅（0xf31a）。 */
export const wslGlyph = (distro: string): number => {
  for (const { test, cp } of WSL_DISTRO_ICONS) {
    if (test.test(distro)) return cp;
  }
  return 0xf31a; // Linux (Tux)
};

/** 按主机信息决定图标：用户显式选的 icon 优先；否则 ssh 远程→linux 企鹅；本地按 shell 区分：
 * WSL 发行版→对应 nf-linux-* 图标（默认 Tux），powershell/cmd/gitbash 各自图标，其余本地 shell→终端。 */
export const hostGlyph = (h: {
  hostType?: string;
  shell?: string;
  ssh?: unknown;
  icon?: number;
}): number => {
  if (typeof h.icon === "number") return h.icon;
  if (h.hostType === "ssh" || h.ssh) return NERD.linux;
  const s = (h.shell || "").toLowerCase();
  if (s.startsWith("wsl")) {
    // shell 形如 `wsl-ubuntu-24-04`（host_id 去掉 `local-` 前缀），截取发行版名选对应 Linux 图标
    return wslGlyph(s.replace(/^wsl[-_]/, "").replace(/[-_]/g, " "));
  }
  if (s.includes("gitbash") || s.includes("git_bash")) return NERD.gitbash;
  if (s.includes("powershell")) return NERD.powershell;
  if (s.includes("cmd")) return NERD.cmd;
  return NERD.terminal;
};

/**
 * 图标品牌色：按 Nerd Font 字形 codepoint 映射该发行版/工具的代表色，
 * 让侧栏、标签页等列表里的图标不再统一主题蓝。未收录的字形回退到列表文字色。
 * （颜色仅用于字形着色，不涉及数据持久化。）
 */
const GLYPH_COLORS: Record<number, string> = {
  [NERD.linux]: "#f9e2af", // Tux / SSH Linux
  [NERD.server]: "#94e2d5", // 服务器机架
  [NERD.terminal]: "#a6e3a1", // 本地终端
  [NERD.windows]: "#0078d4", // Windows
  [NERD.powershell]: "#5391fe", // PowerShell
  [NERD.cmd]: "#c9c9c9", // 命令提示符 CMD（灰白）
  [NERD.gitbash]: "#f05032", // Git Bash（Git 橙）
  [NERD.bullhorn]: "#f9e2af", // 群发
  [NERD.comment]: "#89b4fa", // 反馈与建议
  0xf31a: "#f9e2af", // Linux (Tux)
  0xf31b: "#e95420", // Ubuntu
  0xf306: "#d70a53", // Debian
  0xf30a: "#51a2da", // Fedora
  0xf304: "#932279", // CentOS
  0xf31d: "#00a3e0", // AlmaLinux
  0xf316: "#ee0000", // Red Hat
  0xf303: "#1793d1", // Arch
  0xf30e: "#86be43", // Mint
  0xf312: "#35bfab", // Manjaro
  0xf314: "#73ba25", // openSUSE
  0xf315: "#a22846", // Raspberry Pi
  0xf30d: "#9c8fd0", // Gentoo
  0xf30c: "#ab2b28", // FreeBSD
  0xf300: "#0d597f", // Alpine
  0xf301: "#3b82f6", // AOSC
  0xf305: "#53a3da", // CoreOS
  0xf307: "#8b5cf6", // Devuan
  0xf308: "#2496ed", // Docker
  0xf309: "#64baff", // Elementary
  0xf310: "#2397d4", // Mageia
  0xf311: "#ffcc00", // Mandriva
  0xf313: "#5277c3", // NixOS
  0xf318: "#cbd5e1", // Slackware
  0xf317: "#c0392b", // Sabayon
  0xf302: "#a2aaad", // macOS
};

/**
 * 浅色主题下的加深变体：深色主题里为浅底调的浅黄 / 亮灰 / 淡绿在浅色主题几乎不可辨，
 * 这里统一取同色相更深的值；CMD 直接取近黑色，避免「灰色半透明」的观感。
 * 未列出的字形沿用 GLYPH_COLORS（本身足够深）。
 */
const GLYPH_LIGHT_COLORS: Record<number, string> = {
  [NERD.linux]: "#9a6b00",
  [NERD.server]: "#0f766e",
  [NERD.terminal]: "#2f7a3d",
  [NERD.windows]: "#005a9e",
  [NERD.powershell]: "#1d4ed8",
  [NERD.cmd]: "#1f2328", // 命令提示符：浅色主题下用近黑，彻底解决发灰问题
  [NERD.gitbash]: "#c2410c",
  [NERD.bullhorn]: "#9a6b00",
  [NERD.comment]: "#1d4ed8",
  0xf31a: "#9a6b00", // Linux Tux
  0xf301: "#1d4ed8", // AOSC
  0xf302: "#4b5563", // macOS
  0xf303: "#0369a1", // Arch
  0xf305: "#1d6fa5", // CoreOS
  0xf307: "#6d28d9", // Devuan
  0xf308: "#0369a1", // Docker
  0xf309: "#1d6fd0", // Elementary
  0xf30a: "#1d6fa5", // Fedora
  0xf30e: "#4d7c0f", // Mint
  0xf310: "#1d6fa5", // Mageia
  0xf311: "#9a6b00", // Mandriva
  0xf312: "#0f766e", // Manjaro
  0xf313: "#3451a3", // NixOS
  0xf314: "#4d7c0f", // openSUSE
  0xf318: "#475569", // Slackware
};

/** 供 theme.applyTheme 按明暗模式写入 `--glyph-<codepoint>` 的一套颜色 */
export const GLYPH_COLOR_VARS: { cp: number; dark: string; light: string }[] = Object.entries(
  GLYPH_COLORS,
).map(([cp, dark]) => ({
  cp: Number(cp),
  dark,
  light: GLYPH_LIGHT_COLORS[Number(cp)] ?? dark,
}));

/** codepoint → CSS 变量名（由 theme.applyTheme 按当前主题模式写入 :root） */
const GLYPH_VAR: Record<number, string> = Object.fromEntries(
  Object.keys(GLYPH_COLORS).map((k) => [Number(k), `--glyph-${Number(k).toString(16)}`]),
);

/**
 * 取字形品牌色：返回 CSS 变量引用（切换主题零重渲染），
 * 变量缺失时回退深色主题基准值；未收录的字形回退次要文字色。
 */
export const glyphColor = (cp: number): string => {
  const v = GLYPH_VAR[cp];
  return v ? `var(${v}, ${GLYPH_COLORS[cp]})` : "var(--fg-muted)";
};

/** 主机信息（图标 + 可选自定义色） */
interface HostGlyphSource {
  iconColor?: string;
  hostType?: string;
  shell?: string;
  ssh?: unknown;
  icon?: number;
}

/** 主机图标显示色：用户显式选色优先；旧版本默认蓝(#89b4fa)视为未选色，回退到图标品牌色 */
export const hostGlyphColor = (h: HostGlyphSource): string => {
  const c = h.iconColor?.trim();
  if (c && c.toLowerCase() !== "#89b4fa") return c;
  return glyphColor(hostGlyph(h));
};

/** 主机图标的具体色值：用于颜色选择器等不能消费 CSS 变量的场景，浅色主题返回加深变体 */
export const hostGlyphHexColor = (h: HostGlyphSource): string => {
  const c = h.iconColor?.trim();
  if (c && c.toLowerCase() !== "#89b4fa") return c;
  const cp = hostGlyph(h);
  const isLight = document.documentElement.style.colorScheme === "light";
  return (isLight ? GLYPH_LIGHT_COLORS[cp] : undefined) ?? GLYPH_COLORS[cp] ?? "#cdd6f4";
};

// ============ 文件类型图标（文件面板列表） ============
//
// 全部 codepoint 已用 fonttools 思路解析打包字体 cmap 核验存在（Node 解析 cmap format 12），
// 语义取 Nerd Fonts v3 标准 devicons 段（nf-dev-*）与 Font Awesome 段（nf-fa-*）。
// 注意：nf-linux-* 那批自定义图标在本字体有偏移（见上文 LINUX_ICONS 注释），
// 但 devicons / fa 是另一套标准段，不受那批偏移影响。

/** 目录 / 链接 / 默认文件的图标（fa 段，标准稳定） */
const FILE_BASE = {
  dir: 0xf07b,        // nf-fa-folder
  dirOpen: 0xf115,    // nf-fa-folder-open（保留备用）
  symlink: 0xf0c1,    // nf-fa-link
  file: 0xf15b,       // nf-fa-file
} as const;

/**
 * 扩展名 → Nerd Fonts 图标码位。key 为小写扩展名（不含点）；特殊整文件名（如 Dockerfile）
 * 走 FILE_NAMES。未命中的文件用通用 FILE_BASE.file。
 */
const EXT_ICONS: Record<string, number> = {
  // 编程语言
  py: 0xe606,        // nf-dev-python
  pyc: 0xe606,
  cpp: 0xe61d,       // nf-dev-cplusplus
  cc: 0xe61d,
  cxx: 0xe61d,
  hpp: 0xe61d,
  hh: 0xe61d,
  h: 0xe61e,         // nf-dev-c
  cs: 0xe61e,        // C# 暂用 C 图标
  rs: 0xe7a8,        // nf-dev-rust
  js: 0xe60c,        // nf-dev-javascript
  mjs: 0xe60c,
  cjs: 0xe60c,
  jsx: 0xe60c,
  ts: 0xe628,        // nf-dev-typescript
  tsx: 0xe628,
  java: 0xe738,      // nf-dev-java
  class: 0xe738,
  jar: 0xe738,
  html: 0xe736,      // nf-dev-html5
  htm: 0xe736,
  vue: 0xe60c,
  css: 0xe749,       // nf-dev-css3
  scss: 0xe749,
  less: 0xe749,
  go: 0xe627,        // nf-dev-go
  rb: 0xe621,        // nf-dev-ruby
  php: 0xe60d,       // nf-dev-php
  lua: 0xe620,       // nf-dev-lua
  sh: 0xe60f,        // nf-dev-terminal (shell)
  bash: 0xe60f,
  zsh: 0xe60f,
  ps1: 0xf0a0a,      // md-powershell（与主机图标一致）
  bat: 0xebc4,       // cod-terminal_cmd
  cmd: 0xebc4,
  sql: 0xe5fa,       // nf-dev-database
  db: 0xe5fa,
  sqlite: 0xe5fa,
  json: 0xe60b,      // nf-dev-json
  yaml: 0xe615,      // nf-dev-yaml
  yml: 0xe615,
  toml: 0xe615,
  ini: 0xe615,
  conf: 0xe615,
  md: 0xe60e,        // nf-dev-markdown
  markdown: 0xe60e,
  txt: 0xf15c,       // nf-fa-file-text-o
  log: 0xf15c,
  // 文档 / 数据
  pdf: 0xf1c1,       // nf-fa-file-pdf-o
  doc: 0xf1c2,
  docx: 0xf1c2,
  xls: 0xf1c3,
  xlsx: 0xf1c3,
  ppt: 0xf1c4,
  pptx: 0xf1c4,
  csv: 0xf1c3,
  // 图片 / 音视频
  png: 0xf1c5,       // nf-fa-file-image-o
  jpg: 0xf1c5,
  jpeg: 0xf1c5,
  gif: 0xf1c5,
  svg: 0xf1c5,
  webp: 0xf1c5,
  ico: 0xf1c5,
  mp3: 0xf1c7,
  wav: 0xf1c7,
  mp4: 0xf1c8,
  avi: 0xf1c8,
  // 压缩包
  zip: 0xf1c6,       // nf-fa-file-archive-o
  rar: 0xf1c6,
  "7z": 0xf1c6,
  tar: 0xf1c6,
  gz: 0xf1c6,
  bz2: 0xf1c6,
  xz: 0xf1c6,
  // 可执行程序（按平台区分）
  exe: 0xf17a,       // nf-fa-windows：Windows 可执行文件
  dll: 0xf17a,
  msi: 0xf17a,
  app: 0xf179,       // nf-fa-apple：macOS 应用
  deb: 0xf17c,       // nf-fa-linux：Linux 包
  rpm: 0xf17c,
  bin: 0xe600,       // nf-dev-code：通用二进制
  out: 0xe600,
  o: 0xe600,
  obj: 0xe600,
  so: 0xe600,
  dylib: 0xe600,
  wasm: 0xe600,
};

/** 无扩展名但语义明确的文件名（全小写匹配） */
const FILE_NAMES: Record<string, number> = {
  dockerfile: 0xf308,  // nf-fa-docker
  "docker-compose.yml": 0xf308,
  makefile: 0xf031,    // nf-fa-wrench
  "cmakelists.txt": 0xf031,
  "package.json": 0xe60c,
  "cargo.toml": 0xe7a8,
  license: 0xf02d,     // nf-fa-book
  readme: 0xf02d,
  "gitignore": 0xe5fb, // nf-dev-git
  ".gitignore": 0xe5fb,
  ".env": 0xe615,
};

/** 取文件条目的 Nerd 图标字符：目录 / 链接优先，再按扩展名与特殊文件名匹配 */
export const fileGlyph = (name: string, isDir: boolean, isSymlink: boolean): string => {
  if (isDir) return nf(FILE_BASE.dir);
  if (isSymlink) return nf(FILE_BASE.symlink);
  const lower = name.toLowerCase();
  const named = FILE_NAMES[lower];
  if (named) return nf(named);
  const dot = lower.lastIndexOf(".");
  if (dot > 0) {
    const ext = lower.slice(dot + 1);
    return nf(EXT_ICONS[ext] ?? FILE_BASE.file);
  }
  return nf(FILE_BASE.file);
};

/**
 * 文件图标显示色（按类别分组，加深类型辨识度）——主题感知。
 *
 * 每项 dark 为深色主题用色；light 为浅色主题变体（缺省 = 明暗同色，对比度足够）。
 * 浅黄 / 亮灰这类「为深底调的浅色系」在浅色主题下几乎不可见（Gruvbox Light 下目录
 * 图标发白），light 变体统一取同色相更深的值；theme.applyTheme 按主题 mode 把每项
 * 写成 `--ficon-<codepoint>` CSS 变量，组件 inline style 引用变量，切主题零重渲染。
 */
interface FileIconColor {
  cp: number;
  dark: string;
  light?: string;
}
export const FILE_ICON_COLORS: FileIconColor[] = [
  { cp: FILE_BASE.dir, dark: "#f9e2af", light: "#b57614" },      // 目录：黄
  { cp: FILE_BASE.symlink, dark: "#a6adc8", light: "#7c7f93" },  // 链接：灰
  { cp: 0xe606, dark: "#3572a5" },                                // Python 蓝
  { cp: 0xe61d, dark: "#00599c" },                                // C++ 蓝
  { cp: 0xe61e, dark: "#a8b9cc", light: "#6d7f95" },             // C 灰蓝
  { cp: 0xe7a8, dark: "#dea584", light: "#b05a2a" },             // Rust 橙
  { cp: 0xe60c, dark: "#f1e05a", light: "#8f7f1e" },             // JavaScript 黄
  { cp: 0xe628, dark: "#3178c6" },                                // TypeScript 蓝
  { cp: 0xe738, dark: "#b07219" },                                // Java 棕
  { cp: 0xe736, dark: "#e34c26" },                                // HTML 橙红
  { cp: 0xe749, dark: "#563d7c" },                                // CSS 紫
  { cp: 0xe60e, dark: "#083fa1" },                                // Markdown 深蓝
  { cp: 0xe615, dark: "#cb171e" },                                // YAML 红
  { cp: 0xe60b, dark: "#a6adc8", light: "#6c6f85" },             // JSON 中性灰
  { cp: 0xe60f, dark: "#89e051", light: "#3f9c22" },             // Shell 绿
  { cp: 0xe5fa, dark: "#e38c00", light: "#a35c00" },             // SQL / 数据库 橙
  { cp: 0xf17a, dark: "#0078d4" },                                // Windows 可执行 蓝
  { cp: 0xf179, dark: "#999999", light: "#6b6b6b" },             // macOS 应用 灰
  { cp: 0xf17c, dark: "#fcc624", light: "#b58900" },             // Linux 包 黄
  { cp: 0xe600, dark: "#cdd6c4", light: "#767d6b" },             // 通用二进制
  { cp: 0xf1c5, dark: "#a6adc8", light: "#6c6f85" },             // 图片 灰
  { cp: 0xf1c6, dark: "#f9e2af", light: "#b57614" },             // 压缩包 黄
  { cp: 0xf1c1, dark: "#e38c00", light: "#a35c00" },             // PDF 橙
];

/** codepoint → CSS 变量名（由 theme.applyTheme 按 currentTheme 写入 :root） */
const FILE_ICON_VAR: Record<number, string> = Object.fromEntries(
  FILE_ICON_COLORS.map((c) => [c.cp, `--ficon-${c.cp.toString(16)}`]),
);

/** 文件图标显示色：返回主题变量引用（未收录的图标回退普通文字色 var(--fg-muted)） */
export const fileGlyphColor = (name: string, isDir: boolean, isSymlink: boolean): string => {
  if (isDir) return `var(${FILE_ICON_VAR[FILE_BASE.dir]})`;
  if (isSymlink) return `var(${FILE_ICON_VAR[FILE_BASE.symlink]})`;
  const lower = name.toLowerCase();
  const named = FILE_NAMES[lower];
  const dot = lower.lastIndexOf(".");
  const ext = dot > 0 ? lower.slice(dot + 1) : "";
  const cp = named ?? (ext ? EXT_ICONS[ext] : undefined) ?? FILE_BASE.file;
  const v = FILE_ICON_VAR[cp];
  return v ? `var(${v})` : "var(--fg-muted)";
};
