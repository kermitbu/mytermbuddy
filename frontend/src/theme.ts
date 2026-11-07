/**
 * theme.ts —— 主题预设与全局 CSS 变量应用（Phase 7）
 *
 * 设计：
 * - 主题 = 一组「语义变量」（背景/前景/边框/强调色）+ 一份终端 16 色板；
 * - 组件样式统一引用 CSS 变量（`var(--fg)` 等），切换主题只改 `:root` 变量值，零重渲染；
 * - 终端 Canvas 不能读 CSS 变量做逐 cell 绘制，故同时导出结构化色板供 TerminalCanvas 使用。
 *
 * 当前主题均以深色为基底（浅色主题会让大量既有面板配色失配，列为后续微调项）。
 */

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
  };
  term: TermTheme;
}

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

const HC_ANSI = [
  "#222222", "#ff5370", "#7bd88f", "#ffcb6b",
  "#4fc3f7", "#ff79c6", "#89ddff", "#ffffff",
  "#555555", "#ff5370", "#7bd88f", "#ffcb6b",
  "#4fc3f7", "#ff79c6", "#89ddff", "#ffffff",
];

export const THEMES: ThemePreset[] = [
  {
    id: "mocha",
    label: "Catppuccin Mocha",
    desc: "经典深色，低饱和柔和",
    ui: {
      base: "#11111b", panel: "#181825", panelTranslucent: "rgba(30, 30, 46, 0.72)",
      elevated: "#1e1e2e", border: "#313244", borderStrong: "#45475a",
      fg: "#cdd6f4", fgMuted: "#a6adc8", fgDim: "#6c7086", fgSubtle: "#585b70",
      accent: "#89b4fa", accentSoft: "rgba(137, 180, 250, 0.18)",
      danger: "#f38ba8", warning: "#f9e2af", success: "#a6e3a1",
      selection: "rgba(137, 180, 250, 0.35)",
    },
    term: {
      fg: "#cdd6f4", bg: "#11111b", cursor: "rgba(137, 180, 250, 0.55)",
      selection: "rgba(137, 180, 250, 0.35)", ansi16: MOCHA_ANSI,
    },
  },
  {
    id: "macchiato",
    label: "Catppuccin Macchiato",
    desc: "偏冷的深色，蓝色更清透",
    ui: {
      base: "#181926", panel: "#1e2030", panelTranslucent: "rgba(30, 32, 48, 0.72)",
      elevated: "#24273a", border: "#363a4f", borderStrong: "#494d64",
      fg: "#cad3f5", fgMuted: "#a5adcb", fgDim: "#8087a2", fgSubtle: "#6e738d",
      accent: "#8aadf4", accentSoft: "rgba(138, 173, 244, 0.18)",
      danger: "#ed8796", warning: "#eed49f", success: "#a6da95",
      selection: "rgba(138, 173, 244, 0.35)",
    },
    term: {
      fg: "#cad3f5", bg: "#181926", cursor: "rgba(138, 173, 244, 0.55)",
      selection: "rgba(138, 173, 244, 0.35)", ansi16: MACCHIATO_ANSI,
    },
  },
  {
    id: "frappe",
    label: "Catppuccin Frappé",
    desc: "灰调深色，长时间阅读更省眼",
    ui: {
      base: "#232634", panel: "#292c3c", panelTranslucent: "rgba(41, 44, 60, 0.72)",
      elevated: "#303446", border: "#414559", borderStrong: "#51576d",
      fg: "#c6d0f5", fgMuted: "#b5bfe2", fgDim: "#838ba7", fgSubtle: "#737994",
      accent: "#8caaee", accentSoft: "rgba(140, 170, 238, 0.18)",
      danger: "#e78284", warning: "#e5c890", success: "#a6d189",
      selection: "rgba(140, 170, 238, 0.35)",
    },
    term: {
      fg: "#c6d0f5", bg: "#232634", cursor: "rgba(140, 170, 238, 0.55)",
      selection: "rgba(140, 170, 238, 0.35)", ansi16: FRAPPE_ANSI,
    },
  },
  {
    id: "dracula",
    label: "Dracula",
    desc: "高饱和紫调，对比鲜明",
    ui: {
      base: "#282a36", panel: "#44475a", panelTranslucent: "rgba(68, 71, 90, 0.72)",
      elevated: "#343746", border: "#44475a", borderStrong: "#6272a4",
      fg: "#f8f8f2", fgMuted: "#d8d8d2", fgDim: "#9aa0c0", fgSubtle: "#6272a4",
      accent: "#bd93f9", accentSoft: "rgba(189, 147, 249, 0.18)",
      danger: "#ff5555", warning: "#f1fa8c", success: "#50fa7b",
      selection: "rgba(189, 147, 249, 0.35)",
    },
    term: {
      fg: "#f8f8f2", bg: "#282a36", cursor: "rgba(189, 147, 249, 0.6)",
      selection: "rgba(189, 147, 249, 0.35)", ansi16: DRACULA_ANSI,
    },
  },
  {
    id: "high-contrast",
    label: "高对比度",
    desc: "纯黑背景，弱视/强光环境友好",
    ui: {
      base: "#000000", panel: "#0d0d0d", panelTranslucent: "rgba(13, 13, 13, 0.88)",
      elevated: "#141414", border: "#3a3a3a", borderStrong: "#5a5a5a",
      fg: "#ffffff", fgMuted: "#d0d0d0", fgDim: "#999999", fgSubtle: "#7a7a7a",
      accent: "#4fc3f7", accentSoft: "rgba(79, 195, 247, 0.2)",
      danger: "#ff5370", warning: "#ffcb6b", success: "#7bd88f",
      selection: "rgba(79, 195, 247, 0.4)",
    },
    term: {
      fg: "#ffffff", bg: "#000000", cursor: "rgba(79, 195, 247, 0.7)",
      selection: "rgba(79, 195, 247, 0.4)", ansi16: HC_ANSI,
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
  const vars: Record<string, string> = {
    "--bg-base": t.ui.base,
    "--bg-panel": t.ui.panel,
    "--bg-panel-translucent": t.ui.panelTranslucent,
    "--bg-elevated": t.ui.elevated,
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
  };
  for (const [k, v] of Object.entries(vars)) style.setProperty(k, v);
  document.documentElement.dataset.theme = t.id;
  return t;
};

/** 界面字号（px）：写入变量，供各组件 `font-size: var(--ui-font-size)` 使用 */
export const applyUiFontSize = (px: number) => {
  document.documentElement.style.setProperty(
    "--ui-font-size",
    `${Math.max(10, Math.min(24, Math.round(px)))}px`,
  );
};
