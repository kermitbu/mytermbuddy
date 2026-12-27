/**
 * configStore —— 应用配置的前端镜像
 *
 * 数据流：启动 `load()` 从后端 config.yaml 读 → 组件直接 `v-model` 改字段 →
 * deep watch 统一 `apply()`（主题/字号）+ 防抖 `set_config` 落盘。
 * 因此设置页无需为每个控件写 setter，新增配置项只要在 `AppConfig` 里加字段。
 */
import { defineStore } from "pinia";
import { nextTick, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { applyTheme, applyUiFontSize } from "../theme/theme";
import { readBootTheme } from "../theme/bootTheme";
import { setTraceEnabled } from "../lib/cursorTrace";
import { splitCombos } from "../lib/shortcuts";
import { readCachedLocale, setLocale } from "../lib/i18n";
import { setContentHighlightRules } from "../lib/contentHighlight";

/** 快捷键（字符串格式如 `Ctrl+Shift+P`，支持逗号分隔多组合键；空串=禁用） */
export interface ShortcutConfig {
  commandPalette: string;
  search: string;
  newTerminal: string;
  copy: string;
  paste: string;
  clearScreen: string;
  closeTab: string;
  /** 主标签：标题栏主机标签页（同一主机的会话归为一组） */
  nextMainTab: string;
  prevMainTab: string;
  /** 子标签：当前主机内的会话标签（分屏时同主机的标签也计入） */
  nextTab: string;
  prevTab: string;
  selectAll: string;
  openSettings: string;
  /** 唤起 / 退出 AI 模式输入栏 */
  aiMode: string;
}

/** AI 助手配置（OpenAI 兼容协议）；API Key 不在这里，单独存加密 secrets */
export interface AiConfig {
  /** 接口根地址：填到 /v1 即可，调用时自动追加 /chat/completions */
  baseUrl: string;
  /** 模型名 */
  model: string;
  /** 采样温度 0-2 */
  temperature: number;
  /** 单次回复最大 token，0=不传 */
  maxTokens: number;
  /** git commit 提交信息格式模板：`{msg}`=AI 信息、`{id}`=功能号；留空按 `{msg}` 处理 */
  commitFormat: string;
  /** 功能号默认值（AI 提交气泡里预填、可改）；留空则模板中的 `{id}` 处不追加内容 */
  commitIssue: string;
}

/** 内容高亮自定义规则（与 Rust `ContentHighlightRule` 字段一一对应） */
export interface ContentHighlightRule {
  /** 正则表达式（大小写不敏感，在界面线程执行） */
  pattern: string;
  /** 颜色：色板名（见 theme.ts 的 RULE_SWATCHES）或 #rrggbb */
  color: string;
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
  /** SSH 保活间隔（秒）：0 = 不主动保活，-1 = 永久保持，正数 = 心跳间隔 */
  keepaliveSecs: number;
  defaultShell: string;
  showLineNumbers: boolean;
  showTimestamps: boolean;
  copyTrimTrailing: boolean;
  /** 鼠标选中终端文本后是否自动复制到剪贴板（选择即复制，默认开启）；
   *  关闭后仍可用右键菜单「复制」或复制快捷键手动复制 */
  copyOnSelect: boolean;
  confirmCloseRunning: boolean;
  followTerminalCwd: boolean;
  /** cd 模糊跳转：按「前缀 → 子串 → 首字符相同的子序列 → 任意子序列」逐级放宽，把单段目录名匹配到当前目录的子目录，默认关闭 */
  cdFuzzyMatch: boolean;
  /** 终端 Shell 增强（ble.sh）：新建 Git Bash 会话自动 source ble.sh（语法高亮 / 补全增强）；
   *  开启后这些会话的补全由 ble.sh 提供，应用侧候选浮层关闭 */
  shellEnhancement: boolean;
  /** 命令提示方式：ghost=行内幽灵提示 + 下拉候选同时展示（默认，↑↓/Alt+J·K 仍循环切换候选）；
   *  list=仅候选列表；off=关闭命令历史/目录/参数提示（密码候选与 cd 并列选择不受影响） */
  suggestMode: "ghost" | "list" | "off";
  /** 前端诊断日志（光标跟踪黑匣子 ct()）：默认关闭；排查光标/渲染问题时在设置页开启 */
  enableDiagnostics: boolean;
  /** 双击 tab 标题 / 连接树会话节点的行为：none=无动作；duplicate=复制开新 tab（默认）；rename=进入重命名 */
  tabDoubleClickAction: "none" | "duplicate" | "rename";
  /** 新建会话时是否沿用当前标签的当前工作目录（默认 true），覆盖「+」/双击标签栏空白/
   *  双击 tab/双击主机/Alt+N/命令面板等全部新建入口：
   *  true 时用源会话 live cwd（或该主机本次运行期最近目录）作为新会话起始目录，取不到则不指定（回家目录）；
   *  false 时保持原行为，沿用源 tab 创建时记录的 cwd（SSH 回退主机默认进入路径）。 */
  newTabInheritCwd: boolean;
  /** 本机 X Server（vcxsrv.exe）完整路径；留空时不指定固定路径，真需要时未找到会提示安装 */
  x11XserverPath: string;
  /** SSH 会话处于 root 时显示红色光晕预警（默认开启）；关闭后不探测、不注入钩子、不渲染光晕 */
  warnRoot: boolean;
  /** 密码提示自定义匹配规则：每行一条正则（大小写不敏感），空数组 = 仅用内置规则；
   *  会话启动时读取，修改后对新开终端生效 */
  passwordPromptRules: string[];
  /** 终端内容智能配色总开关（默认开启）：日志级别 / 数字 / 时间戳 / IP / 路径语义着色，
   *  只作用于无 ANSI 颜色的单元格，全屏程序（alt-screen）下不生效 */
  contentHighlight: boolean;
  /** 内容高亮自定义规则：正则 + 颜色（色板名或 #rrggbb），优先于内置类别；非法正则被忽略 */
  contentHighlightRules: ContentHighlightRule[];
  /** 「git commit 时 AI 辅助」气泡是否已使用过：用过一次后不再自动提示 */
  gitAiHintSeen: boolean;
  /** 启动后自动检查更新（默认开启）：发现新版本时弹窗提醒；关闭后仍可手动检查 */
  autoCheckUpdate: boolean;
  /** 外部搜索引擎网址模板（含 {q} 占位符）：终端右键「用 <引擎> 搜索」用它拼查询地址，
   *  交系统浏览器打开；默认百度 */
  externalSearchUrl: string;
  /** AI 助手（OpenAI 兼容协议） */
  ai: AiConfig;
  shortcuts: ShortcutConfig;
}

/** 默认值（与 Rust Default 保持一致；后端不可用时也能正常渲染） */
export const DEFAULT_CONFIG: AppConfig = {
  theme: "latte",
  language: "zh-CN",
  uiFontSize: 13,
  terminalFontSize: 14,
  cursorStyle: "bar",
  cursorBlink: true,
  scrollbackLines: 10_000,
  connectTimeoutSecs: 10,
  keepaliveSecs: 0,
  defaultShell: "powershell",
  showLineNumbers: false,
  showTimestamps: false,
  copyTrimTrailing: true,
  copyOnSelect: true,
  confirmCloseRunning: true,
  followTerminalCwd: true,
  cdFuzzyMatch: false,
  shellEnhancement: false,
  suggestMode: "ghost",
  enableDiagnostics: false,
  tabDoubleClickAction: "duplicate",
  newTabInheritCwd: true,
  x11XserverPath: "",
  warnRoot: true,
  passwordPromptRules: [],
  contentHighlight: true,
  contentHighlightRules: [],
  gitAiHintSeen: false,
  autoCheckUpdate: true,
  externalSearchUrl: "https://www.baidu.com/s?wd={q}",
  ai: {
    // 接口地址与模型默认留空：由用户按服务商填写，设置页给出示例占位
    baseUrl: "",
    model: "",
    temperature: 0.2,
    maxTokens: 1024,
    commitFormat: "{msg}",
    commitIssue: "",
  },
  shortcuts: {
    commandPalette: "Ctrl+Shift+P",
    search: "Ctrl+Shift+F,Alt+F",
    newTerminal: "Ctrl+Shift+T,Alt+N",
    copy: "Ctrl+Shift+C,Ctrl+Insert,Alt+C",
    paste: "Ctrl+Shift+V,Shift+Insert,Alt+V",
    clearScreen: "Ctrl+Shift+K,Ctrl+L",
    closeTab: "Ctrl+W,Alt+Q",
    nextMainTab: "Ctrl+Tab",
    prevMainTab: "Ctrl+Shift+Tab",
    nextTab: "Ctrl+Right",
    prevTab: "Ctrl+Left",
    selectAll: "Ctrl+Shift+A",
    openSettings: "Alt+,",
    aiMode: "Alt+I",
  },
};

/** 合并快捷键：用户已配置的保留，同时补齐新版默认组合键（用逗号追加，不覆盖用户自定义） */
function mergeShortcuts(
  raw: Partial<ShortcutConfig> | undefined,
): ShortcutConfig {
  const merged: ShortcutConfig = { ...DEFAULT_CONFIG.shortcuts, ...(raw ?? {}) } as ShortcutConfig;
  for (const key of Object.keys(DEFAULT_CONFIG.shortcuts) as (keyof ShortcutConfig)[]) {
    const def = DEFAULT_CONFIG.shortcuts[key];
    const user = (raw?.[key] ?? def) as string;
    if (!def || user === def) continue; // 未覆盖或完全等于默认，保持原样
    // 用 splitCombos 拆分：主键本身可能是逗号（如 openSettings 默认 "Alt+,"），
    // 直接 split(",") 会把它切成 "Ctrl+" 和空串，导致欢迎页展示的键位与实际绑定不一致。
    const userSet = new Set(
      splitCombos(user)
        .map((s) => s.trim().toLowerCase())
        .filter(Boolean),
    );
    const extras = splitCombos(def).filter((d) => !userSet.has(d.trim().toLowerCase()));
    if (extras.length) {
      merged[key] = [user, ...extras].filter(Boolean).join(",");
    }
  }
  return merged;
}

/** 后端返回可能缺字段（旧版本 config.yaml），补齐默认值 */
const normalize = (raw: Partial<AppConfig>): AppConfig => ({
  ...DEFAULT_CONFIG,
  ...raw,
  // 规则列表必须是数组：手改配置写错类型时整组回落为空，避免编辑器 / 匹配器遍历时抛错
  contentHighlightRules: Array.isArray(raw.contentHighlightRules) ? raw.contentHighlightRules : [],
  suggestMode:
    raw.suggestMode === "ghost" || raw.suggestMode === "list" || raw.suggestMode === "off"
      ? raw.suggestMode
      : DEFAULT_CONFIG.suggestMode,
  ai: { ...DEFAULT_CONFIG.ai, ...(raw.ai ?? {}) },
  shortcuts: mergeShortcuts(raw.shortcuts),
});

export const useConfigStore = defineStore("config", () => {
  // 首帧先采用上次主题（与 index.html 内联脚本同源），避免 store 创建时同步 apply()
  // 把刚着好的启动底色覆盖回默认主题（当前为 Latte）；cfg.load() 随后用 config.yaml 校正并回写缓存。
  // 界面语言同理取上次的缓存值，避免英文用户先看到一帧中文。
  const config = ref<AppConfig>(
    normalize({
      theme: readBootTheme()?.id ?? DEFAULT_CONFIG.theme,
      language: readCachedLocale(),
    }),
  );
  /** 配置是否已从后端加载（加载前的修改也会落盘，但可能被覆盖，UI 可据此禁用） */
  const loaded = ref(false);
  /** 最近一次落盘失败信息（设置页可展示提示） */
  const saveError = ref<string | null>(null);

  const apply = () => {
    applyTheme(config.value.theme);
    applyUiFontSize(config.value.uiFontSize);
    // 界面语言：启动 hydrate 与设置页切换都走这里，切换即时生效
    setLocale(config.value.language);
  };

  /** 启动 hydrate 期间为 true：读回配置触发的 watch 只应用主题，不做「读后立即写回」 */
  let hydrating = false;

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
    hydrating = true;
    try {
      const raw = await invoke<Partial<AppConfig>>("get_config");
      config.value = normalize(raw ?? {});
      // 同步诊断日志开关：加载的配置里无此项时 normalize 已补默认 false
      setTraceEnabled(config.value.enableDiagnostics);
    } catch (err) {
      console.warn("get_config failed, use defaults:", err);
    } finally {
      apply();
      loaded.value = true;
      // 等 pre-flush 的 watch 回调跑完再解除标志：既跳过「读后立即写回」，
      // 又不影响用户随后的真实修改落盘
      await nextTick();
      hydrating = false;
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
      // 启动 hydrate 只是把磁盘上已有的配置读进内存，无需再整份写回磁盘
      if (!hydrating) persist();
    },
    { deep: true },
  );

  // 诊断日志开关：用户改动即同步给 cursorTrace（开启才记录、关闭时零开销）
  watch(
    () => config.value.enableDiagnostics,
    (v) => setTraceEnabled(v),
  );

  // 内容高亮自定义规则 → 匹配器：重编译正则并作废按行缓存的着色片段（规则变了旧片段必须丢弃）。
  // 设置页编辑器每次整体替换规则数组，浅监听即可，不做深度遍历
  watch(
    () => config.value.contentHighlightRules,
    (rules) => setContentHighlightRules(rules),
    { immediate: true },
  );

  // 首帧即应用默认变量，避免组件样式引用 var() 时短暂失效
  apply();

  return { config, loaded, saveError, load, reset };
});
