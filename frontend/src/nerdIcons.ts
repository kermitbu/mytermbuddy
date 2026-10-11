/**
 * Nerd Fonts 图标映射
 *
 * 主机 / 终端 tab 前的图标用 Nerd Fonts 字形（与 LazyVim / TokyoNight 风格一致）。
 * 需本机安装 Nerd Font（如 JetBrains Mono Nerd Font / FiraCode Nerd Font）才能渲染，
 * 否则对应图标会显示成豆腐块（□）。
 *
 * codepoint 取自 Nerd Fonts 内置的 Font Awesome 集：
 *   linux    = nf-fa-linux      (企鹅，0xf17c)  —— 远程 SSH 主机
 *   server   = nf-fa-server     (机架，0xf233)  —— 可选：用服务器机架代替企鹅
 *   terminal = nf-fa-terminal   (终端，0xf120)  —— 本地 shell
 *   windows  = nf-fa-windows    (窗口，0xf17a)  —— 本地 PowerShell/cmd
 *   bullhorn = nf-fa-bullhorn   (喇叭，0xf0a1)  —— 群发视图
 */
export const NERD = {
  linux: 0xf17c,
  server: 0xf233,
  terminal: 0xf120,
  windows: 0xf17a,
  bullhorn: 0xf0a1,
} as const;

/** codepoint → 可渲染字符串 */
export const nf = (cp: number): string => String.fromCodePoint(cp);

/** 渲染图标用的字体栈（DOM 文本需显式指定 Nerd Font，否则继承 UI 字体时不显示字形） */
export const NERD_FONT_FAMILY =
  '"AdwaitaMono Nerd Font", "JetBrainsMono Nerd Font", "FiraCode Nerd Font", "Cascadia Code", monospace';

/** 按主机信息决定图标：ssh 远程→linux 企鹅；本地 powershell/cmd→windows；其它本地→终端 */
export const hostGlyph = (h: {
  hostType?: string;
  shell?: string;
  ssh?: unknown;
}): number => {
  if (h.hostType === "ssh" || h.ssh) return NERD.linux;
  const s = (h.shell || "").toLowerCase();
  if (s.includes("powershell") || s.includes("cmd")) return NERD.windows;
  return NERD.terminal;
};
