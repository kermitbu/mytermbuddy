/**
 * theme.ts —— 主题预设与全局 CSS 变量应用
 *
 * 设计：
 * - 主题 = 一组「语义变量」（背景/前景/边框/强调色）+ 一份终端 16 色板；
 * - 组件样式统一引用 CSS 变量（`var(--fg)` 等），切换主题只改 `:root` 变量值，零重渲染；
 * - 终端 Canvas 不能读 CSS 变量做逐 cell 绘制，故同时导出结构化色板供 TerminalCanvas 使用。
 *
 * 主题含多组深色与浅色预设；浅色主题均为 `mode: "light"`，
 * 同时写入 `color-scheme` 让原生滚动条/表单控件跟随变浅。
 */

import { writeBootTheme } from "./bootTheme";
import { FILE_ICON_COLORS, GLYPH_COLOR_VARS } from "./nerdIcons";

/** 终端色板（Canvas 绘制专用） */
export interface TermTheme {
  fg: string;
  bg: string;
  cursor: string;
  selection: string;
  /** ANSI 0-15 */
  ansi16: string[];
}

/** 主题预设 */
export interface ThemePreset {
  id: string;
  label: string;
  /** 预览卡片用的一句描述 */
  desc: string;
  /** 明暗模式：写入 `color-scheme`，影响原生滚动条与内置控件 */
  mode: "dark" | "light";
  /** 界面语义色 */
  ui: {
    base: string;
    panel: string;
    /** 侧栏毛玻璃底色（带透明度） */
    panelTranslucent: string;
    elevated: string;
    border: string;
    borderStrong: string;
    fg: string;
    fgMuted: string;
    fgDim: string;
    fgSubtle: string;
    accent: string;
    accentSoft: string;
    danger: string;
    warning: string;
    success: string;
    selection: string;
    /** 列表行 hover 底色（深色主题用白色叠加，浅色主题用黑色叠加） */
    hover: string;
  };
  term: TermTheme;
}

/**
 * 界面强调色板（Catppuccin）：连接图标色与终端 tab 标签色共用同一组值，
 * 避免两处各写一份 hex；label 供色板 tooltip / 无障碍名称使用，hex 直接写进 CSS。
 */
export const ACCENT_SWATCHES = [
  { hex: "#cdd6f4", label: "白色" },
  { hex: "#89b4fa", label: "蓝色" },
  { hex: "#a6e3a1", label: "绿色" },
  { hex: "#f38ba8", label: "红色" },
  { hex: "#fab387", label: "橙色" },
  { hex: "#f9e2af", label: "黄色" },
  { hex: "#cba6f7", label: "紫色" },
  { hex: "#94e2d5", label: "青色" },
  { hex: "#f5c2e7", label: "粉色" },
] as const;

/** 「添加主机」对话框只需 hex 列表（随机默认图标色 + 色块渲染） */
export const ACCENT_HEXES: readonly string[] = ACCENT_SWATCHES.map((c) => c.hex);

const MOCHA_ANSI = [
  "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af",
  "#89b4fa", "#f5c2e7", "#94e2d5", "#bac2de",
  "#585b70", "#f38ba8", "#a6e3a1", "#f9e2af",
  "#89b4fa", "#f5c2e7", "#94e2d5", "#a6adc8",
];

const MACCHIATO_ANSI = [
  "#494d64", "#ed8796", "#a6da95", "#eed49f",
  "#8aadf4", "#f5bde6", "#8bd5ca", "#b8c0e0",
  "#5b6078", "#ed8796", "#a6da95", "#eed49f",
  "#8aadf4", "#f5bde6", "#8bd5ca", "#a5adcb",
];

const FRAPPE_ANSI = [
  "#51576d", "#e78284", "#a6d189", "#e5c890",
  "#8caaee", "#f4b8e4", "#81c8be", "#b5bfe2",
  "#626880", "#e78284", "#a6d189", "#e5c890",
  "#8caaee", "#f4b8e4", "#81c8be", "#a5adce",
];

const DRACULA_ANSI = [
  "#21222c", "#ff5555", "#50fa7b", "#f1fa8c",
  "#bd93f9", "#ff79c6", "#8be9fd", "#f8f8f2",
  "#6272a4", "#ff6e6e", "#69ff94", "#ffffa5",
  "#d6acff", "#ff92df", "#a4ffff", "#ffffff",
];

/** LazyVim 默认 Tokyo Night (night 变体) 终端 16 色 */
const TOKYO_NIGHT_ANSI = [
  "#15161e", "#f7768e", "#9ece6a", "#e0af68",
  "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6",
  "#414868", "#f7768e", "#9ece6a", "#e0af68",
  "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
];

const HC_ANSI = [
  "#222222", "#ff5370", "#7bd88f", "#ffcb6b",
  "#4fc3f7", "#ff79c6", "#89ddff", "#ffffff",
  "#555555", "#ff5370", "#7bd88f", "#ffcb6b",
  "#4fc3f7", "#ff79c6", "#89ddff", "#ffffff",
];

const LATTE_ANSI = [
  "#5c5f77", "#d20f39", "#40a02b", "#df8e1d",
  "#1e66f5", "#ea76cb", "#179299", "#acb0be",
  "#6c6f85", "#d20f39", "#40a02b", "#df8e1d",
  "#1e66f5", "#ea76cb", "#179299", "#bcc0cc",
];

const GITHUB_LIGHT_ANSI = [
  "#24292e", "#cf222e", "#1a7f37", "#9a6700",
  "#0969da", "#8250df", "#1b7c83", "#8c959f",
  "#57606a", "#d1242f", "#2da44e", "#bf8700",
  "#0969da", "#a371f7", "#0a7f8d", "#d0d7de",
];

const SOLARIZED_LIGHT_ANSI = [
  "#073642", "#dc322f", "#859900", "#b58900",
  "#268bd2", "#d33682", "#2aa198", "#839496",
  "#002b36", "#cb4b16", "#93a1a1", "#657b83",
  "#586e75", "#6c71c4", "#073642", "#fdf6e3",
];

const GRUVBOX_LIGHT_ANSI = [
  "#282828", "#cc241d", "#98971a", "#d79921",
  "#458588", "#b16286", "#689d6a", "#7c6f64",
  "#928374", "#9d0006", "#79740e", "#b57614",
  "#076678", "#8f3f71", "#427b58", "#3c3836",
];

const ONE_LIGHT_ANSI = [
  "#383a42", "#e45649", "#50a14f", "#c18401",
  "#4078f2", "#a626a4", "#0184bc", "#a0a1a7",
  "#4f525e", "#e45649", "#50a14f", "#c18401",
  "#4078f2", "#a626a4", "#0184bc", "#f4f4f5",
];

const TOKYO_DAY_ANSI = [
  "#343b58", "#b0414e", "#4f6c4b", "#a4662a",
  "#34548a", "#8a68aa", "#3b6c98", "#6f7b9e",
  "#5a6489", "#b0414e", "#4f6c4b", "#a4662a",
  "#34548a", "#8a68aa", "#3b6c98", "#e1e2e7",
];

export const THEMES: ThemePreset[] = [
  {
    id: "mocha",
    label: "Catppuccin Mocha",
    desc: "经典深色，低饱和柔和",
    mode: "dark",
    ui: {
      base: "#11111b", panel: "#181825", panelTranslucent: "rgba(30, 30, 46, 0.72)",
      elevated: "#1e1e2e", border: "#313244", borderStrong: "#45475a",
      fg: "#cdd6f4", fgMuted: "#a6adc8", fgDim: "#6c7086", fgSubtle: "#585b70",
      accent: "#89b4fa", accentSoft: "rgba(137, 180, 250, 0.18)",
      danger: "#f38ba8", warning: "#f9e2af", success: "#a6e3a1",
      selection: "rgba(137, 180, 250, 0.35)", hover: "rgba(255, 255, 255, 0.05)",
    },
    term: {
      fg: "#cdd6f4", bg: "#11111b", cursor: "#89b4fa",
      selection: "rgba(137, 180, 250, 0.35)", ansi16: MOCHA_ANSI,
    },
  },
  {
    id: "macchiato",
    label: "Catppuccin Macchiato",
    desc: "偏冷的深色，蓝色更清透",
    mode: "dark",
    ui: {
      base: "#181926", panel: "#1e2030", panelTranslucent: "rgba(30, 32, 48, 0.72)",
      elevated: "#24273a", border: "#363a4f", borderStrong: "#494d64",
      fg: "#cad3f5", fgMuted: "#a5adcb", fgDim: "#8087a2", fgSubtle: "#6e738d",
      accent: "#8aadf4", accentSoft: "rgba(138, 173, 244, 0.18)",
      danger: "#ed8796", warning: "#eed49f", success: "#a6da95",
      selection: "rgba(138, 173, 244, 0.35)", hover: "rgba(255, 255, 255, 0.05)",
    },
    term: {
      fg: "#cad3f5", bg: "#181926", cursor: "#8aadf4",
      selection: "rgba(138, 173, 244, 0.35)", ansi16: MACCHIATO_ANSI,
    },
  },
  {
    id: "frappe",
    label: "Catppuccin Frappé",
    desc: "灰调深色，长时间阅读更省眼",
    mode: "dark",
    ui: {
      base: "#232634", panel: "#292c3c", panelTranslucent: "rgba(41, 44, 60, 0.72)",
      elevated: "#303446", border: "#414559", borderStrong: "#51576d",
      fg: "#c6d0f5", fgMuted: "#b5bfe2", fgDim: "#838ba7", fgSubtle: "#737994",
      accent: "#8caaee", accentSoft: "rgba(140, 170, 238, 0.18)",
      danger: "#e78284", warning: "#e5c890", success: "#a6d189",
      selection: "rgba(140, 170, 238, 0.35)", hover: "rgba(255, 255, 255, 0.05)",
    },
    term: {
      fg: "#c6d0f5", bg: "#232634", cursor: "#8caaee",
      selection: "rgba(140, 170, 238, 0.35)", ansi16: FRAPPE_ANSI,
    },
  },
  {
    id: "dracula",
    label: "Dracula",
    desc: "高饱和紫调，对比鲜明",
    mode: "dark",
    ui: {
      base: "#282a36", panel: "#44475a", panelTranslucent: "rgba(68, 71, 90, 0.72)",
      elevated: "#343746", border: "#44475a", borderStrong: "#6272a4",
      fg: "#f8f8f2", fgMuted: "#d8d8d2", fgDim: "#9aa0c0", fgSubtle: "#6272a4",
      accent: "#bd93f9", accentSoft: "rgba(189, 147, 249, 0.18)",
      danger: "#ff5555", warning: "#f1fa8c", success: "#50fa7b",
      selection: "rgba(189, 147, 249, 0.35)", hover: "rgba(255, 255, 255, 0.05)",
    },
    term: {
      fg: "#f8f8f2", bg: "#282a36", cursor: "#bd93f9",
      selection: "rgba(189, 147, 249, 0.35)", ansi16: DRACULA_ANSI,
    },
  },
  {
    id: "lazyvim",
    label: "LazyVim (Tokyo Night)",
    desc: "深蓝霓虹风，LazyVim 默认主题",
    mode: "dark",
    ui: {
      base: "#1a1b26", panel: "#1f2335", panelTranslucent: "rgba(31, 35, 53, 0.72)",
      elevated: "#24283b", border: "#2f334d", borderStrong: "#3b4261",
      fg: "#c0caf5", fgMuted: "#a9b1d6", fgDim: "#565f89", fgSubtle: "#3b4261",
      accent: "#7aa2f7", accentSoft: "rgba(122, 162, 247, 0.18)",
      danger: "#f7768e", warning: "#e0af68", success: "#9ece6a",
      selection: "rgba(122, 162, 247, 0.35)", hover: "rgba(255, 255, 255, 0.05)",
    },
    term: {
      fg: "#c0caf5", bg: "#1a1b26", cursor: "#c0caf5",
      selection: "rgba(122, 162, 247, 0.35)", ansi16: TOKYO_NIGHT_ANSI,
    },
  },
  {
    id: "high-contrast",
    label: "高对比度",
    desc: "纯黑背景，弱视/强光环境友好",
    mode: "dark",
    ui: {
      base: "#000000", panel: "#0d0d0d", panelTranslucent: "rgba(13, 13, 13, 0.88)",
      elevated: "#141414", border: "#3a3a3a", borderStrong: "#5a5a5a",
      fg: "#ffffff", fgMuted: "#d0d0d0", fgDim: "#999999", fgSubtle: "#7a7a7a",
      accent: "#4fc3f7", accentSoft: "rgba(79, 195, 247, 0.2)",
      danger: "#ff5370", warning: "#ffcb6b", success: "#7bd88f",
      selection: "rgba(79, 195, 247, 0.4)", hover: "rgba(255, 255, 255, 0.06)",
    },
    term: {
      fg: "#ffffff", bg: "#000000", cursor: "#4fc3f7",
      selection: "rgba(79, 195, 247, 0.4)", ansi16: HC_ANSI,
    },
  },
  {
    id: "latte",
    label: "Catppuccin Latte",
    desc: "浅色柔和，白天/强光环境阅读舒适",
    mode: "light",
    ui: {
      base: "#eff1f5", panel: "#e6e9ef", panelTranslucent: "rgba(230, 233, 239, 0.72)",
      elevated: "#ffffff", border: "#ccd0da", borderStrong: "#bcc0cc",
      fg: "#4c4f69", fgMuted: "#5c5f77", fgDim: "#8c8fa1", fgSubtle: "#9ca0b0",
      accent: "#1e66f5", accentSoft: "rgba(30, 102, 245, 0.14)",
      danger: "#d20f39", warning: "#df8e1d", success: "#40a02b",
      selection: "rgba(30, 102, 245, 0.22)", hover: "rgba(76, 79, 105, 0.06)",
    },
    term: {
      fg: "#4c4f69", bg: "#eff1f5", cursor: "#1e66f5",
      selection: "rgba(30, 102, 245, 0.22)", ansi16: LATTE_ANSI,
    },
  },
  {
    id: "github-light",
    label: "GitHub Light",
    desc: "干净白底，代码阅读清晰",
    mode: "light",
    ui: {
      base: "#ffffff", panel: "#f6f8fa", panelTranslucent: "rgba(246, 248, 250, 0.78)",
      elevated: "#ffffff", border: "#d0d7de", borderStrong: "#afb8c1",
      fg: "#1f2328", fgMuted: "#59636e", fgDim: "#6e7781", fgSubtle: "#8c959f",
      accent: "#0969da", accentSoft: "rgba(9, 105, 218, 0.12)",
      danger: "#cf222e", warning: "#9a6700", success: "#1a7f37",
      selection: "rgba(9, 105, 218, 0.18)", hover: "rgba(31, 35, 40, 0.05)",
    },
    term: {
      fg: "#1f2328", bg: "#ffffff", cursor: "#0969da",
      selection: "rgba(9, 105, 218, 0.18)", ansi16: GITHUB_LIGHT_ANSI,
    },
  },
  {
    id: "solarized-light",
    label: "Solarized Light",
    desc: "低对比暖色，长时间阅读柔和",
    mode: "light",
    ui: {
      base: "#fdf6e3", panel: "#eee8d5", panelTranslucent: "rgba(238, 232, 213, 0.78)",
      elevated: "#fffbf0", border: "#d8cbb3", borderStrong: "#c4b497",
      fg: "#657b83", fgMuted: "#586e75", fgDim: "#93a1a1", fgSubtle: "#a5a395",
      accent: "#268bd2", accentSoft: "rgba(38, 139, 210, 0.14)",
      danger: "#dc322f", warning: "#b58900", success: "#859900",
      selection: "rgba(38, 139, 210, 0.18)", hover: "rgba(101, 123, 131, 0.07)",
    },
    term: {
      fg: "#657b83", bg: "#fdf6e3", cursor: "#268bd2",
      selection: "rgba(38, 139, 210, 0.18)", ansi16: SOLARIZED_LIGHT_ANSI,
    },
  },
  {
    id: "gruvbox-light",
    label: "Gruvbox Light",
    desc: "复古暖黄，护眼低疲劳",
    mode: "light",
    ui: {
      base: "#fbf1c7", panel: "#ebdbb2", panelTranslucent: "rgba(235, 219, 178, 0.78)",
      elevated: "#fff8dc", border: "#d5c4a1", borderStrong: "#bdae93",
      fg: "#3c3836", fgMuted: "#504945", fgDim: "#7c6f64", fgSubtle: "#928374",
      accent: "#076678", accentSoft: "rgba(7, 102, 120, 0.13)",
      danger: "#9d0006", warning: "#b57614", success: "#79740e",
      selection: "rgba(7, 102, 120, 0.18)", hover: "rgba(60, 56, 54, 0.06)",
    },
    term: {
      fg: "#3c3836", bg: "#fbf1c7", cursor: "#076678",
      selection: "rgba(7, 102, 120, 0.18)", ansi16: GRUVBOX_LIGHT_ANSI,
    },
  },
  {
    id: "one-light",
    label: "One Light",
    desc: "明亮简洁，高对比白底",
    mode: "light",
    ui: {
      base: "#ffffff", panel: "#fafafa", panelTranslucent: "rgba(250, 250, 250, 0.78)",
      elevated: "#ffffff", border: "#e5e5e5", borderStrong: "#d3d3d3",
      fg: "#383a42", fgMuted: "#4f525e", fgDim: "#696c77", fgSubtle: "#a0a1a7",
      accent: "#4078f2", accentSoft: "rgba(64, 120, 242, 0.13)",
      danger: "#e45649", warning: "#c18401", success: "#50a14f",
      selection: "rgba(64, 120, 242, 0.18)", hover: "rgba(56, 58, 66, 0.05)",
    },
    term: {
      fg: "#383a42", bg: "#ffffff", cursor: "#4078f2",
      selection: "rgba(64, 120, 242, 0.18)", ansi16: ONE_LIGHT_ANSI,
    },
  },
  {
    id: "tokyo-day",
    label: "Tokyo Night Day",
    desc: "冷蓝灰浅色，Tokyo Night 日间版",
    mode: "light",
    ui: {
      base: "#e1e2e7", panel: "#d5d8e0", panelTranslucent: "rgba(213, 216, 224, 0.78)",
      elevated: "#f0f1f5", border: "#c8ccd9", borderStrong: "#b4bacb",
      fg: "#343b58", fgMuted: "#4d5474", fgDim: "#6f7b9e", fgSubtle: "#8a93ad",
      accent: "#34548a", accentSoft: "rgba(52, 84, 138, 0.14)",
      danger: "#b0414e", warning: "#a4662a", success: "#4f6c4b",
      selection: "rgba(52, 84, 138, 0.18)", hover: "rgba(52, 59, 88, 0.06)",
    },
    term: {
      fg: "#343b58", bg: "#e1e2e7", cursor: "#34548a",
      selection: "rgba(52, 84, 138, 0.18)", ansi16: TOKYO_DAY_ANSI,
    },
  },
];

/** 按 id 取主题（未知 id 回退 Mocha，保证配置写错也能正常显示） */
export const getTheme = (id: string): ThemePreset =>
  THEMES.find((t) => t.id === id) ?? THEMES[0];

/** 把主题写入 `:root` CSS 变量（组件样式统一引用这些变量） */
export const applyTheme = (themeId: string): ThemePreset => {
  const t = getTheme(themeId);
  const style = document.documentElement.style;
  // 标签栏底色 = accent 按比例叠加在 base 上：主/子标签栏共用同一变量；
  // 选中标签统一用 --bg-base，与主窗体/终端背景连成一体。
  const mixHex = (fg: string, bg: string, ratio: number) => {
    const ch = (i: number) => {
      const f = parseInt(fg.slice(i, i + 2), 16);
      const b = parseInt(bg.slice(i, i + 2), 16);
      return Math.round(f * ratio + b * (1 - ratio))
        .toString(16)
        .padStart(2, "0");
    };
    return `#${ch(1)}${ch(3)}${ch(5)}`;
  };
  const tabbarBg = mixHex(t.ui.accent, t.ui.base, 0.25);
  // 选中标签与主窗体/终端背景一致（--bg-base）：深色主题更暗、浅色主题更亮；
  // 未选中标签在标签栏与选中色之间取过渡色，既不同与标签栏底色，也能看出是独立标签。
  // 深色主题往标签栏方向混（base 比 panel 更暗），浅色主题取面板与标签栏的中间色。
  const tabInactiveBg =
    t.mode === "dark"
      ? mixHex(t.ui.base, tabbarBg, 0.5)
      : mixHex(t.ui.panel, tabbarBg, 0.55);
  const tabHoverBg =
    t.mode === "dark"
      ? mixHex(t.ui.base, tabbarBg, 0.78)
      : mixHex(t.ui.panel, tabbarBg, 0.75);
  const vars: Record<string, string> = {
    "--bg-base": t.ui.base,
    "--bg-panel": t.ui.panel,
    "--bg-panel-translucent": t.ui.panelTranslucent,
    "--bg-elevated": t.ui.elevated,
    "--tabbar-bg": tabbarBg,
    "--tab-inactive-bg": tabInactiveBg,
    "--tab-hover-bg": tabHoverBg,
    "--border": t.ui.border,
    "--border-strong": t.ui.borderStrong,
    "--fg": t.ui.fg,
    "--fg-muted": t.ui.fgMuted,
    "--fg-dim": t.ui.fgDim,
    "--fg-subtle": t.ui.fgSubtle,
    "--accent": t.ui.accent,
    "--accent-soft": t.ui.accentSoft,
    "--danger": t.ui.danger,
    "--warning": t.ui.warning,
    "--success": t.ui.success,
    "--selection": t.ui.selection,
    "--hover": t.ui.hover,
  };
  for (const [k, v] of Object.entries(vars)) style.setProperty(k, v);
  // 文件图标颜色按明暗模式取对应变体（浅黄/亮灰品牌色在浅色主题下不可辨，
  // 如 Gruvbox Light 下目录图标发白）：写入 `--ficon-<codepoint>`，切主题零重渲染
  for (const c of FILE_ICON_COLORS) {
    style.setProperty(`--ficon-${c.cp.toString(16)}`, t.mode === "light" ? (c.light ?? c.dark) : c.dark);
  }
  // 主机 / Shell 图标品牌色同理：浅色主题取加深变体（CMD 为近黑），
  // 解决浅底上「灰色半透明、看不清」的问题；组件 inline style 只引用变量，切主题零重渲染
  for (const c of GLYPH_COLOR_VARS) {
    style.setProperty(`--glyph-${c.cp.toString(16)}`, t.mode === "light" ? c.light : c.dark);
  }
  document.documentElement.dataset.theme = t.id;
  // 原生滚动条 / 输入框等内置控件跟随明暗（浅色主题下不改会残留深色滚动条）
  style.colorScheme = t.mode;
  // 记录本次主题，供下次启动首帧同步着色（index.html 的内联脚本读取）
  writeBootTheme({ id: t.id, bg: t.ui.base, mode: t.mode });
  return t;
};

/** 界面字号（px）：写入变量，供各组件 `font-size: var(--ui-font-size)` 使用 */
export const applyUiFontSize = (px: number) => {
  document.documentElement.style.setProperty(
    "--ui-font-size",
    `${Math.max(10, Math.min(24, Math.round(px)))}px`,
  );
};
