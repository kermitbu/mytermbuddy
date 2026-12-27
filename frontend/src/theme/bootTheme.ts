/**
 * 启动底色缓存（WebView localStorage）
 *
 * 主题真正保存在 Rust 侧 `config.yaml`，但首帧之前 JS bundle 还没执行、IPC 也不可用；
 * 这里在每次 `applyTheme` 时把「当前主题的 id / 底色 / 明暗模式」写进同步可读的
 * localStorage，由 `index.html` 的 head 内联脚本在渲染前取出，消除启动期的黑/白闪屏。
 * 缓存只是加速与兜底，权威来源仍是 `cfg.load()` 读到的 `config.yaml`（会回写校正缓存）。
 */
export const BOOT_THEME_KEY = "mytermbuddy:boot-theme";

export interface BootTheme {
  id: string;
  bg: string;
  mode: "dark" | "light";
}

/** 只接受 hex 颜色，避免把任意字符串写进 CSS 变量 */
const isHexColor = (v: unknown): v is string =>
  typeof v === "string" &&
  /^#[0-9a-fA-F]{3}(?:[0-9a-fA-F]{3})?(?:[0-9a-fA-F]{2})?$/.test(v);

export const readBootTheme = (): BootTheme | null => {
  try {
    const raw = localStorage.getItem(BOOT_THEME_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<BootTheme>;
    if (typeof parsed.id !== "string" || !isHexColor(parsed.bg)) return null;
    return {
      id: parsed.id,
      bg: parsed.bg,
      mode: parsed.mode === "light" ? "light" : "dark",
    };
  } catch {
    return null;
  }
};

export const writeBootTheme = (theme: BootTheme): void => {
  try {
    localStorage.setItem(BOOT_THEME_KEY, JSON.stringify(theme));
  } catch {
    // WebView 禁用存储 / 配额不足时静默降级：启动底色回退默认主题色，不影响功能
  }
};
