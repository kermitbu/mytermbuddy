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
import { locale } from "../lib/i18n";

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
  /** 英文主题名（界面语言为 en-US 时使用；缺省回退 label） */
  labelEn?: string;
  /** 预览卡片用的一句描述 */
  desc: string;
  /** 英文描述（界面语言为 en-US 时使用；缺省回退 desc） */
  descEn?: string;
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
  { hex: "#cdd6f4", label: "白色", labelEn: "White" },
  { hex: "#89b4fa", label: "蓝色", labelEn: "Blue" },
  { hex: "#a6e3a1", label: "绿色", labelEn: "Green" },
  { hex: "#f38ba8", label: "红色", labelEn: "Red" },
  { hex: "#fab387", label: "橙色", labelEn: "Orange" },
  { hex: "#f9e2af", label: "黄色", labelEn: "Yellow" },
  { hex: "#cba6f7", label: "紫色", labelEn: "Purple" },
  { hex: "#94e2d5", label: "青色", labelEn: "Teal" },
  { hex: "#f5c2e7", label: "粉色", labelEn: "Pink" },
] as const;

/**
 * 终端字符高亮专用色板：高饱和纯色，不用 Catppuccin 那组中间调。
 * 高亮是以 30%+ 透明度叠在深色背景上的，中间调（灰蓝/灰绿）叠完偏灰、辨识度差，
 * 这组色在暗底上区分度更明显。label 供色板 tooltip / 无障碍名称使用。
 */
export const HIGHLIGHT_SWATCHES = [
  { hex: "#ff4d4f", label: "红色", labelEn: "Red" },
  { hex: "#ff9f1a", label: "橙色", labelEn: "Orange" },
  { hex: "#ffd60a", label: "黄色", labelEn: "Yellow" },
  { hex: "#a3e635", label: "青柠", labelEn: "Lime" },
  { hex: "#22d36b", label: "绿色", labelEn: "Green" },
  { hex: "#00d4d4", label: "青色", labelEn: "Cyan" },
  { hex: "#3b9bff", label: "蓝色", labelEn: "Blue" },
  { hex: "#7a5cff", label: "靛蓝", labelEn: "Indigo" },
  { hex: "#b06bff", label: "紫色", labelEn: "Purple" },
  { hex: "#ff5ec4", label: "粉色", labelEn: "Pink" },
] as const;

/**
 * 内容高亮自定义规则的色板：配置里存「色板名」（red / blue …），绘制时按主题明暗取对应
 * 变体——同一个黄色在深底上要亮、在浅底上要深才可读，固定 hex 做不到。
 * 与 HIGHLIGHT_SWATCHES 的区别：那组是叠在深色底上的半透明底色，这组直接作文字前景色。
 */
export const RULE_SWATCHES = [
  { id: "red", label: "红色", labelEn: "Red", dark: "#ff6b6b", light: "#d20f39" },
  { id: "orange", label: "橙色", labelEn: "Orange", dark: "#ffa657", light: "#c2570c" },
  { id: "yellow", label: "黄色", labelEn: "Yellow", dark: "#ffd166", light: "#956100" },
  { id: "green", label: "绿色", labelEn: "Green", dark: "#7ce38b", light: "#1a7f37" },
  { id: "cyan", label: "青色", labelEn: "Cyan", dark: "#5eead4", light: "#0e7490" },
  { id: "blue", label: "蓝色", labelEn: "Blue", dark: "#7aa2f7", light: "#1d4ed8" },
  { id: "purple", label: "紫色", labelEn: "Purple", dark: "#b4a7ff", light: "#6d28d9" },
  { id: "pink", label: "粉色", labelEn: "Pink", dark: "#f9a8d4", light: "#be185d" },
] as const;

/**
 * 解析自定义规则的颜色：色板名按主题明暗取变体；`#rrggbb`（手写配置的自定义色值）原样返回。
 * 无法识别的值返回 null，由调用方回落到默认前景色——配置经后端清洗后正常不会出现，仅作兜底。
 */
export const resolveRuleColor = (color: string, mode: "dark" | "light"): string | null => {
  const swatch = RULE_SWATCHES.find((s) => s.id === color);
  if (swatch) return mode === "light" ? swatch.light : swatch.dark;
  return /^#[0-9a-f]{6}$/.test(color) ? color : null;
};

/**
 * 色板显示名：英文界面取 labelEn。
 * 必须在渲染期（模板 / computed）调用才能随语言切换刷新。
 */
export const swatchLabel = (swatch: { label: string; labelEn: string }): string =>
  locale.value === "en-US" ? swatch.labelEn : swatch.label;

/**
 * 主题显示名：中国风主题有独立英文名，其余（Catppuccin / Dracula 等）中英一致。
 * 同样必须在渲染期调用才能随语言切换刷新。
 */
export const themeLabel = (theme: ThemePreset): string =>
  locale.value === "en-US" ? (theme.labelEn ?? theme.label) : theme.label;


/** 「添加主机」对话框只需 hex 列表（随机默认图标色 + 色块渲染） */
export const ACCENT_HEXES: readonly string[] = ACCENT_SWATCHES.map((c) => c.hex);

const MOCHA_ANSI = [
  "#45475a", "#f38ba8", "#a6e3a1", "#f9e2af",
  "#89b4fa", "#f5c2e7", "#94e2d5", "#bac2de",
  "#585b70", "#f38ba8", "#a6e3a1", "#f9e2af",
  "#89b4fa", "#f5c2e7", "#94e2d5", "#a6adc8",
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

/** 青花瓷（浅色）：瓷白底 + 钴蓝，红绿黄取传统矿物色，保证浅底可读 */
const PORCELAIN_ANSI = [
  "#2b3a4a", "#b03a48", "#3f7f6f", "#a97b2f",
  "#1f5fa8", "#7a5c9e", "#2f8a97", "#7e93a6",
  "#5a6f83", "#c94f5c", "#4f9a86", "#bf8f3a",
  "#3a7cc4", "#9377b5", "#46a3b0", "#c9d6e2",
];

/** 水墨（浅色）：宣纸底 + 墨色 + 朱砂印 */
const INK_WASH_ANSI = [
  "#3a3630", "#a3322b", "#4a6b4f", "#a97b2f",
  "#3d5a70", "#6f5068", "#3f6b6a", "#8d867a",
  "#6b655b", "#b84a40", "#5c8060", "#bf9448",
  "#4f7088", "#86627e", "#518280", "#d6d0c2",
];

/** 玄青（深色）：墨黑底 + 青瓷绿 */
const INK_NIGHT_ANSI = [
  "#2b3037", "#d1615a", "#86b89c", "#d6a95f",
  "#6e93b8", "#a98bbd", "#6fb3ad", "#b4bac1",
  "#454c55", "#e07b72", "#9cc9ae", "#e3bd7c",
  "#85a9cc", "#b9a0cb", "#86c5bf", "#eef0f2",
];

/** 宫墙（深色）：深褐底 + 琉璃金 + 宫墙红 */
const FORBIDDEN_ANSI = [
  "#3d2823", "#c8443b", "#7f9e6a", "#d4a24c",
  "#6f8fae", "#a8788f", "#6ea3a0", "#cbb9a4",
  "#57392f", "#e06a5f", "#96b381", "#e6bb6f",
  "#87a7c4", "#c094a9", "#85b8b4", "#f0e2d0",
];

export const THEMES: ThemePreset[] = [
  {
    id: "mocha",
    label: "Catppuccin Mocha",
    desc: "经典深色，低饱和柔和",
    descEn: "Classic dark, soft and low saturation",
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
    id: "dracula",
    label: "Dracula",
    desc: "高饱和紫调，对比鲜明",
    descEn: "Vivid purple with strong contrast",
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
    descEn: "Neon dark blue, the default LazyVim theme",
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
    labelEn: "High Contrast",
    desc: "纯黑背景，弱视/强光环境友好",
    descEn: "Pure black background for low vision or bright light",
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
    id: "ink-night",
    label: "玄青",
    labelEn: "Ink Celadon",
    desc: "墨黑底配青瓷绿，静谧中国风深色",
    descEn: "Ink black with celadon green — a quiet Chinese-style dark theme",
    mode: "dark",
    ui: {
      base: "#121417", panel: "#191c20", panelTranslucent: "rgba(25, 28, 32, 0.78)",
      elevated: "#20242a", border: "#2b3037", borderStrong: "#3d444d",
      fg: "#e2e5e8", fgMuted: "#b4bac1", fgDim: "#7f8790", fgSubtle: "#5c646d",
      accent: "#7fae9a", accentSoft: "rgba(127, 174, 154, 0.16)",
      danger: "#d1615a", warning: "#d6a95f", success: "#86b89c",
      selection: "rgba(127, 174, 154, 0.3)", hover: "rgba(255, 255, 255, 0.05)",
    },
    term: {
      fg: "#e2e5e8", bg: "#121417", cursor: "#7fae9a",
      selection: "rgba(127, 174, 154, 0.3)", ansi16: INK_NIGHT_ANSI,
    },
  },
  {
    id: "forbidden-city",
    label: "宫墙",
    labelEn: "Palace Wall",
    desc: "深褐宫墙配琉璃金，沉厚中国风深色",
    descEn: "Deep brown walls with glazed gold — a solid Chinese-style dark theme",
    mode: "dark",
    ui: {
      base: "#1b1210", panel: "#241814", panelTranslucent: "rgba(36, 24, 20, 0.78)",
      elevated: "#2e1d18", border: "#3d2823", borderStrong: "#57392f",
      fg: "#f0e2d0", fgMuted: "#cbb9a4", fgDim: "#9a8472", fgSubtle: "#6f5b4c",
      accent: "#d4a24c", accentSoft: "rgba(212, 162, 76, 0.16)",
      danger: "#c8443b", warning: "#d4a24c", success: "#7f9e6a",
      selection: "rgba(212, 162, 76, 0.28)", hover: "rgba(255, 255, 255, 0.05)",
    },
    term: {
      fg: "#f0e2d0", bg: "#1b1210", cursor: "#d4a24c",
      selection: "rgba(212, 162, 76, 0.28)", ansi16: FORBIDDEN_ANSI,
    },
  },
  {
    id: "latte",
    label: "Catppuccin Latte",
    desc: "浅色柔和，白天/强光环境阅读舒适",
    descEn: "Soft light theme, comfortable by day or in bright light",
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
    descEn: "Clean white background for clear code reading",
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
    descEn: "Low-contrast warm tones, gentle for long reading",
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
    descEn: "Retro warm yellow, easy on the eyes",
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
    id: "porcelain",
    label: "青花瓷",
    labelEn: "Blue Porcelain",
    desc: "瓷白底配钴蓝，清爽中国风浅色",
    descEn: "Porcelain white with cobalt blue — a crisp Chinese-style light theme",
    mode: "light",
    ui: {
      base: "#f2f6f9", panel: "#e7eef5", panelTranslucent: "rgba(231, 238, 245, 0.78)",
      elevated: "#fbfdfe", border: "#cddbe7", borderStrong: "#b0c6d8",
      fg: "#1c3348", fgMuted: "#3a5877", fgDim: "#6b87a2", fgSubtle: "#93aabe",
      accent: "#1f5fa8", accentSoft: "rgba(31, 95, 168, 0.14)",
      danger: "#b03a48", warning: "#a97b2f", success: "#3f7f6f",
      selection: "rgba(31, 95, 168, 0.18)", hover: "rgba(28, 51, 72, 0.06)",
    },
    term: {
      fg: "#1c3348", bg: "#f2f6f9", cursor: "#1f5fa8",
      selection: "rgba(31, 95, 168, 0.18)", ansi16: PORCELAIN_ANSI,
    },
  },
  {
    id: "ink-wash",
    label: "水墨",
    labelEn: "Ink Wash",
    desc: "宣纸底配墨色朱砂，素雅中国风浅色",
    descEn: "Rice paper with ink and vermilion — an elegant Chinese-style light theme",
    mode: "light",
    ui: {
      base: "#f4f1ea", panel: "#eae6dc", panelTranslucent: "rgba(234, 230, 220, 0.78)",
      elevated: "#fbf9f4", border: "#d8d2c4", borderStrong: "#bdb5a3",
      fg: "#262421", fgMuted: "#4a4640", fgDim: "#777065", fgSubtle: "#9a9386",
      accent: "#8c2f28", accentSoft: "rgba(140, 47, 40, 0.12)",
      danger: "#a3322b", warning: "#a97b2f", success: "#4a6b4f",
      selection: "rgba(140, 47, 40, 0.16)", hover: "rgba(38, 36, 33, 0.05)",
    },
    term: {
      fg: "#262421", bg: "#f4f1ea", cursor: "#8c2f28",
      selection: "rgba(140, 47, 40, 0.16)", ansi16: INK_WASH_ANSI,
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
