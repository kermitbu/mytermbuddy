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
} as const;

/** codepoint → 可渲染字符串 */
export const nf = (cp: number): string => String.fromCodePoint(cp);

/**
 * nf-linux-* 系列图标（Nerd Fonts 内置的 Linux 发行版/系统字形），
 * 供「新建连接」弹窗让用户为主机挑选侧栏/标签页前的图标。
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

/** 取字形品牌色；未收录回退列表文字色（不抢眼） */
export const glyphColor = (cp: number): string => GLYPH_COLORS[cp] ?? "#cdd6f4";

/** 主机图标显示色：用户显式选色优先；旧版本默认蓝(#89b4fa)视为未选色，回退到图标品牌色 */
export const hostGlyphColor = (h: {
  iconColor?: string;
  hostType?: string;
  shell?: string;
  ssh?: unknown;
  icon?: number;
}): string => {
  const c = h.iconColor?.trim();
  if (c && c.toLowerCase() !== "#89b4fa") return c;
  return glyphColor(hostGlyph(h));
};
