/**
 * configStore —— 应用配置的前端镜像（Phase 7）
 *
 * 数据流：启动 `load()` 从后端 config.yaml 读 → 组件直接 `v-model` 改字段 →
 * deep watch 统一 `apply()`（主题/字号）+ 防抖 `set_config` 落盘。
 * 因此设置页无需为每个控件写 setter，新增配置项只要在 `AppConfig` 里加字段。
 */
import { defineStore } from "pinia";
import { ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { applyTheme, applyUiFontSize } from "../theme";

/** 快捷键（字符串格式如 `Ctrl+Shift+P`，空串=禁用） */
export interface ShortcutConfig {
  commandPalette: string;
  search: string;
  newTerminal: string;
  copy: string;
  paste: string;
  clearScreen: string;
}

/** 与 Rust `config::AppConfig` 字段一一对应（camelCase） */
export interface AppConfig {
  theme: string;
  language: string;
  uiFontSize: number;
  terminalFontSize: number;
  cursorStyle: "block" | "bar" | "underline";
  cursorBlink: boolean;
  scrollbackLines: number;
  connectTimeoutSecs: number;
  keepaliveSecs: number;
  defaultShell: string;
  showLineNumbers: boolean;
  showTimestamps: boolean;
  copyTrimTrailing: boolean;
  confirmCloseRunning: boolean;
  followTerminalCwd: boolean;
  shortcuts: ShortcutConfig;
}

/** 默认值（与 Rust Default 保持一致；后端不可用时也能正常渲染） */
export const DEFAULT_CONFIG: AppConfig = {
  theme: "mocha",
  language: "zh-CN",
  uiFontSize: 13,
  terminalFontSize: 14,
  cursorStyle: "block",
  cursorBlink: true,
  scrollbackLines: 10_000,
  connectTimeoutSecs: 10,
  keepaliveSecs: 30,
  defaultShell: "powershell",
  showLineNumbers: false,
  showTimestamps: false,
  copyTrimTrailing: true,
  confirmCloseRunning: true,
  followTerminalCwd: true,
  shortcuts: {
    commandPalette: "Ctrl+Shift+P",
    search: "Ctrl+Shift+F",
    newTerminal: "Ctrl+Shift+T",
    copy: "Ctrl+Shift+C",
    paste: "Ctrl+Shift+V",
    clearScreen: "Ctrl+Shift+K",
  },
};

/** 后端返回可能缺字段（旧版本 config.yaml），补齐默认值 */
const normalize = (raw: Partial<AppConfig>): AppConfig => ({
  ...DEFAULT_CONFIG,
  ...raw,
  shortcuts: { ...DEFAULT_CONFIG.shortcuts, ...(raw.shortcuts ?? {}) },
});

export const useConfigStore = defineStore("config", () => {
  const config = ref<AppConfig>(normalize({}));
  /** 配置是否已从后端加载（加载前的修改也会落盘，但可能被覆盖，UI 可据此禁用） */
  const loaded = ref(false);
  /** 最近一次落盘失败信息（设置页可展示提示） */
  const saveError = ref<string | null>(null);

  const apply = () => {
    applyTheme(config.value.theme);
    applyUiFontSize(config.value.uiFontSize);
  };

  let saveTimer: number | undefined;
  /** 防抖落盘：连续拖动/输入时只写最后一次 */
  const persist = () => {
    if (saveTimer !== undefined) window.clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => {
      saveTimer = undefined;
      invoke("set_config", { config: config.value })
        .then(() => (saveError.value = null))
        .catch((err) => {
          saveError.value = String(err);
          console.error("set_config failed:", err);
        });
    }, 250);
  };

  /** 启动时加载：失败则保持默认值（不阻断界面） */
  const load = async () => {
    try {
      const raw = await invoke<Partial<AppConfig>>("get_config");
      config.value = normalize(raw ?? {});
    } catch (err) {
      console.warn("get_config failed, use defaults:", err);
    } finally {
      apply();
      loaded.value = true;
    }
  };

  /** 恢复默认配置（后端落盘 + 前端同步） */
  const reset = async () => {
    try {
      const raw = await invoke<Partial<AppConfig>>("reset_config");
      config.value = normalize(raw ?? {});
      apply();
      saveError.value = null;
    } catch (err) {
      saveError.value = String(err);
    }
  };

  // 任意字段变化 → 应用主题/字号 + 防抖落盘（deep watch 覆盖嵌套 shortcuts）
  watch(
    config,
    () => {
      apply();
      persist();
    },
    { deep: true },
  );

  // 首帧即应用默认变量，避免组件样式引用 var() 时短暂失效
  apply();

  return { config, loaded, saveError, load, reset };
});
