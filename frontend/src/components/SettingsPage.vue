<script setup lang="ts">
/**
 * SettingsPage —— 主区设置页面（VSCode 风格独立 Tab 页）
 *
 * 所有设置项直连 configStore（~/.mytermbuddy/config.yaml），改动即生效并防抖落盘：
 * - 外观：界面语言 / 界面字号 / 终端字号 / 光标样式 / 光标闪烁 / 行号 / 时间戳
 * - 主题：配色卡片网格（界面色板 + 终端 ANSI 色条），点击即生效
 * - 终端：回滚行数 / 复制去尾随空白 / 关闭运行中会话二次确认 / 默认 shell
 * - 连接：SSH 超时 / 保活间隔
 * - 快捷键：命令面板 / 打开设置 / 搜索 / 新建终端 / 复制 / 粘贴 / 清屏 / 关闭 tab / 切换 tab / 全选
 * - AI 助手：OpenAI 兼容接口地址 / 模型 / API Key（加密存储）/ 采样参数 / 连接测试 / 唤起快捷键
 * - 系统集成：资源管理器右键菜单（写 HKCU 注册表，实时读取状态）
 * - 文件穿梭：对比规则（只比存在性/数量或流式 SHA-256 校验内容）
 *
 * 关闭方式：设置是主区标签页（入口为标题栏顶层「设置」标签），关闭走该标签的 × / Ctrl+W，
 * 页面自身不提供关闭按钮，也不监听 Esc（Esc 交给 pane 的右键菜单关闭逻辑）。
 * 快捷键分区会实时标记「应用内重复绑定」的冲突（见 lib/shortcutConflicts.ts）。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { usePanelStore } from "../stores/panelStore";
import { useConfigStore, type ContentHighlightRule, type ShortcutConfig } from "../stores/configStore";
import { useSessionStore } from "../stores/sessionStore";
import { THEMES, RULE_SWATCHES, getTheme, resolveRuleColor, swatchLabel, themeLabel } from "../theme/theme";
import {
  SHORTCUT_KEYS,
  buildShortcutEntries,
  detectShortcutConflicts,
} from "../lib/shortcutConflicts";
import { locale, t } from "../lib/i18n";
import { attachOverlayScrollbar } from "../lib/overlayScrollbar";
import { SEARCH_ENGINES, engineName, isValidSearchUrl, matchPreset } from "../lib/externalSearch";

const panel = usePanelStore();
const cfg = useConfigStore();
const session = useSessionStore();

// ========== 快捷键冲突标记（应用内重复绑定；系统级抢占无法自动检测） ==========

/** 快捷键分区渲染的行（aiMode 的输入框在 AI 分区，不在此列） */
const shortcutRows = SHORTCUT_KEYS.filter((k) => k !== "aiMode");

/** 全部参与检测的条目（含固定项），用于把冲突里的 id 翻成展示名 */
const shortcutEntries = computed(() => buildShortcutEntries(cfg.config.shortcuts));

/** 当前所有冲突：配置一变（改键 / 恢复默认）这里就重算，标记随之出现或消失 */
const shortcutConflicts = computed(() => detectShortcutConflicts(cfg.config.shortcuts));

/** 某一项涉及的冲突（输入框红框 + 行内提示用） */
const conflictsOf = (key: keyof ShortcutConfig) =>
  shortcutConflicts.value.filter((c) => c.ids.includes(key));

/** 冲突里除自己以外的占用方名称（如「关闭当前 tab」） */
const othersOf = (ids: string[], self: keyof ShortcutConfig): string =>
  ids
    .filter((id) => id !== self)
    .map((id) => shortcutEntries.value.find((e) => e.id === id)?.name ?? id)
    .join(t("settings.shortcut.conflictOthersSep"));

/** 密码提示规则编辑缓冲：按行编辑，改动即同步到配置（空行自动丢弃） */
const passwordPromptRulesText = ref((cfg.config.passwordPromptRules ?? []).join("\n"));

/** 非法正则的行号（1-based）：只做提示不阻断保存——非法规则在匹配侧被忽略 */
const invalidRuleLines = computed(() => {
  const out: number[] = [];
  passwordPromptRulesText.value.split("\n").forEach((line, i) => {
    const pattern = line.trim();
    if (!pattern) return;
    try {
      new RegExp(pattern);
    } catch {
      out.push(i + 1);
    }
  });
  return out;
});

/** 编辑缓冲 → 配置：去掉空行后整体替换（deep watch 负责防抖落盘） */
watch(passwordPromptRulesText, (text) => {
  cfg.config.passwordPromptRules = text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
});

/** 配置 → 编辑缓冲：后端读回 / 恢复默认后同步，避免覆盖用户正在输入的内容 */
watch(
  () => cfg.config.passwordPromptRules,
  (rules) => {
    const text = (rules ?? []).join("\n");
    if (text !== passwordPromptRulesText.value) passwordPromptRulesText.value = text;
  },
);

// ========== 内容高亮自定义规则编辑器 ==========
/** 编辑模型：uid 只用于列表 key，不写入配置（配置里的规则没有稳定标识，不能拿下标当 key） */
interface HighlightRuleRow {
  uid: number;
  pattern: string;
  color: string;
}
/** 规则条数上限：与后端 sanitize 一致，超出部分保存时会被丢弃，故这里直接拦住 */
const HIGHLIGHT_RULE_MAX = 32;
let highlightRuleUid = 1;
/** 配置 → 编辑模型；取值无法识别的颜色（手改配置写错）回落到蓝色 */
const rowsFromConfig = (rules: ContentHighlightRule[]): HighlightRuleRow[] =>
  rules.map((r) => ({
    uid: highlightRuleUid++,
    pattern: r.pattern,
    color: resolveRuleColor(r.color, "dark") ? r.color : RULE_SWATCHES[5].id,
  }));
const highlightRuleRows = ref<HighlightRuleRow[]>(rowsFromConfig(cfg.config.contentHighlightRules));

/** 正则无法编译的规则序号（1-based）：只提示不阻断保存——非法规则在匹配侧被忽略 */
const invalidHighlightRules = computed(() => {
  const out: number[] = [];
  highlightRuleRows.value.forEach((row, i) => {
    if (!row.pattern.trim()) return;
    try {
      new RegExp(row.pattern, "i");
    } catch {
      out.push(i + 1);
    }
  });
  return out;
});

const addHighlightRule = (): void => {
  if (highlightRuleRows.value.length >= HIGHLIGHT_RULE_MAX) return;
  highlightRuleRows.value.push({ uid: highlightRuleUid++, pattern: "", color: RULE_SWATCHES[5].id });
};

const removeHighlightRule = (uid: number): void => {
  highlightRuleRows.value = highlightRuleRows.value.filter((row) => row.uid !== uid);
};

/** 颜色是否为内置色板名（否则按手写的 #rrggbb 处理，下拉里临时补一项展示原值） */
const isRuleSwatch = (color: string): boolean => RULE_SWATCHES.some((s) => s.id === color);
/** 规则行色点：按当前主题明暗解析后的实际显示色，与终端里的着色一致 */
const ruleSwatchCss = (color: string): string =>
  resolveRuleColor(color, getTheme(cfg.config.theme).mode) ?? "transparent";

// 编辑模型 → 配置：整体替换（configStore 负责同步到匹配器与防抖落盘）。模型最多 32 行，
// 深度监听成本可忽略；配置内容未变时不回写，避免「读回 → 再写盘」的空转
watch(
  highlightRuleRows,
  (rows) => {
    const next: ContentHighlightRule[] = rows.map((row) => ({ pattern: row.pattern, color: row.color }));
    const cur = cfg.config.contentHighlightRules;
    const same =
      cur.length === next.length && cur.every((r, i) => r.pattern === next[i].pattern && r.color === next[i].color);
    if (!same) cfg.config.contentHighlightRules = next;
  },
  { deep: true },
);

// 配置 → 编辑模型：后端读回 / 恢复默认后同步，避免覆盖用户正在输入的内容
watch(
  () => cfg.config.contentHighlightRules,
  (rules) => {
    const rows = highlightRuleRows.value;
    const same =
      rules.length === rows.length &&
      rules.every((r, i) => r.pattern === rows[i].pattern && r.color === rows[i].color);
    if (!same) highlightRuleRows.value = rowsFromConfig(rules);
  },
);

/** 默认 Shell 只列本机已安装项（来源同会话侧栏「本地环境」分组） */
const shellOptions = computed(() => session.localShells);
/** 配置里残留的未安装 shell（如换机后的 pwsh）自动回退，避免下拉框空选且新建终端失败 */
watch(
  shellOptions,
  (options) => {
    if (!options.length || options.some((s) => s.id === cfg.config.defaultShell)) return;
    const fallback = options.find((s) => s.id === "powershell") ?? options[0];
    cfg.config.defaultShell = fallback.id;
  },
  { immediate: true },
);

/** VcXsrv 官方 21.1.16.1 noadmin 安装包直链（免管理员权限）；用 opener 插件交系统浏览器打开 */
const VCXSRV_RELEASE_URL = "https://github.com/marchaesen/vcxsrv/releases/download/21.1.16.1/vcxsrv-64.21.1.16.1.installer.noadmin.exe";
const openVcxsrvRelease = () => {
  void openUrl(VCXSRV_RELEASE_URL).catch(() => window.open(VCXSRV_RELEASE_URL, "_blank"));
};

/**
 * 浏览选择 X Server 可执行文件：原生文件选择弹窗，过滤器只列 exe（Windows 上 vcxsrv.exe）。
 * 取消（返回 null）时不改动原值；路径回填后由 configStore 的 deep watch 自动落盘。
 */
const pickXserver = async () => {
  try {
    const picked = await openFileDialog({
      multiple: false,
      directory: false,
      filters: [{ name: t("settings.x11.exeFilter"), extensions: ["exe"] }],
    });
    if (typeof picked === "string" && picked) cfg.config.x11XserverPath = picked;
  } catch (err) {
    console.warn("选择 X Server 路径失败:", err);
  }
};

/** 主题卡片描述：英文界面优先取主题自带的英文描述（缺失时回退中文） */
const themeDesc = (theme: (typeof THEMES)[number]): string =>
  locale.value === "en-US" ? (theme.descEn ?? theme.desc) : theme.desc;

/** 界面字号输入框允许临时输入任意数字，失焦后收敛到 10-24（与后端 clamp 一致，避免显示值与实际生效值不符） */
const clampUiFont = () => {
  const v = Math.round(Number(cfg.config.uiFontSize)) || 13;
  cfg.config.uiFontSize = Math.min(24, Math.max(10, v));
};

/** 资源管理器右键菜单是否已注册（真实状态来自注册表，不在 config.yaml 里） */
const shellIntegration = ref(false);
/** 写入注册表期间的忙碌标志，避免连点重复写 */
const shellBusy = ref(false);

const loadShellIntegration = async () => {
  try {
    shellIntegration.value = await invoke<boolean>("shell_integration_status");
  } catch (err) {
    console.warn("shell_integration_status failed:", err);
  }
};

/** 切换右键菜单：先写后端再更新 UI，失败时回滚显示，保证 UI 与注册表一致 */
const toggleShellIntegration = async () => {
  if (shellBusy.value) return;
  shellBusy.value = true;
  const next = !shellIntegration.value;
  try {
    await invoke("set_shell_integration", { enabled: next });
    shellIntegration.value = next;
  } catch (err) {
    console.error("set_shell_integration failed:", err);
    shellIntegration.value = !next;
  } finally {
    shellBusy.value = false;
  }
};

// ===== AI 助手 =====

/** AES 加密存储中的命名空间 / 键（与后端 ai.rs 保持一致） */
const SECRET_NS = "ai";
const SECRET_KEY = "apiKey";

const apiKey = ref("");
const keyLoaded = ref(false);
const keyStatus = ref("");
const testing = ref(false);
const testStatus = ref("");
const testError = ref("");

/** 读取已保存的 API Key（password 输入框，用户可修改后重新保存） */
const loadApiKey = async () => {
  try {
    const value = await invoke<string | null>("secret_kv_get", {
      ns: SECRET_NS,
      k: SECRET_KEY,
    });
    apiKey.value = value ?? "";
    keyLoaded.value = true;
  } catch (err) {
    keyStatus.value = t("settings.ai.apiKey.loadFailed", { msg: String(err) });
  }
};

/** 保存密钥：留空时删除，避免加密存储里残留空串 */
const saveApiKey = async () => {
  const key = apiKey.value.trim();
  try {
    if (key) {
      await invoke("secret_kv_set", { ns: SECRET_NS, k: SECRET_KEY, v: key });
      keyStatus.value = t("settings.ai.apiKey.saved");
    } else {
      await invoke("secret_kv_remove", { ns: SECRET_NS, k: SECRET_KEY });
      keyStatus.value = t("settings.ai.apiKey.cleared");
    }
    apiKey.value = key;
  } catch (err) {
    keyStatus.value = t("settings.ai.apiKey.saveFailed", { msg: String(err) });
  }
};

/** AI 配置由 configStore 防抖落盘；测试前先同步写一次，保证后端读到的是最新值 */
const flushAiConfig = async () => {
  // 数字输入框被清空时 v-model.number 会得到空串，先收敛成合法数值再落盘
  const ai = cfg.config.ai;
  const temperature = Number(ai.temperature);
  const maxTokens = Number(ai.maxTokens);
  ai.temperature = Number.isFinite(temperature) ? Math.min(2, Math.max(0, temperature)) : 0.2;
  ai.maxTokens = Number.isFinite(maxTokens) ? Math.min(32768, Math.max(0, Math.trunc(maxTokens))) : 1024;
  await invoke("set_config", { config: cfg.config });
};

const testAiConnection = async () => {
  if (testing.value) return;
  testing.value = true;
  testStatus.value = "";
  testError.value = "";
  try {
    await saveApiKey();
    await flushAiConfig();
    testStatus.value = await invoke<string>("ai_test");
  } catch (err) {
    testError.value = String(err);
  } finally {
    testing.value = false;
  }
};

/** 选择主题（写配置 → configStore 的 watch 自动 apply + 落盘） */
const chooseTheme = (id: string) => {
  if (cfg.config.theme !== id) cfg.config.theme = id;
};

/** 外部搜索下拉值：命中预设则为预设 id，手改网址后归为 custom；选预设即把模板写入配置 */
const searchEngineId = computed<string>({
  get: () => matchPreset(cfg.config.externalSearchUrl)?.id ?? "custom",
  set: (id) => {
    const preset = SEARCH_ENGINES.find((e) => e.id === id);
    // 选「自定义」不改写网址：用户通常是在现有模板上微调，清空反而碍事
    if (preset) cfg.config.externalSearchUrl = preset.url;
  },
});
/** 网址模板是否可用（http(s) + 含 `{q}`）：不可用时终端右键不展示该项，这里就地提示 */
const searchUrlInvalid = computed(() => !isValidSearchUrl(cfg.config.externalSearchUrl));
/** 引擎展示名（预设用本地化名称，自定义用域名），用于预览右键菜单文案 */
const searchEngineLabel = computed(() => engineName(cfg.config.externalSearchUrl));

/** 恢复默认（后端 reset_config → 前端同步） */
const resetting = ref(false);
const resetAll = async () => {
  if (resetting.value) return;
  resetting.value = true;
  try {
    await cfg.reset();
  } finally {
    resetting.value = false;
  }
};

/** 左侧分类导航：id 与各 `<section data-section="…">` 一一对应，label 是 i18n 键 */
const SECTIONS = [
  { id: "appearance", label: "settings.section.appearance" },
  { id: "theme", label: "settings.section.theme" },
  { id: "terminal", label: "settings.section.terminal" },
  { id: "search", label: "settings.section.search" },
  { id: "connection", label: "settings.section.connection" },
  { id: "x11", label: "settings.section.x11" },
  { id: "system", label: "settings.section.system" },
  { id: "ai", label: "settings.section.ai" },
  { id: "shortcuts", label: "settings.section.shortcuts" },
] as const;
type SectionId = (typeof SECTIONS)[number]["id"];

/** X11 转发依赖 Windows 下的 VcXsrv：其他平台（自带 X Server / 无可用 TCP X Server）不展示该分类 */
const IS_WINDOWS = /win/i.test(navigator.platform);
const visibleSections = computed(() => SECTIONS.filter((s) => IS_WINDOWS || s.id !== "x11"));

const bodyEl = ref<HTMLElement | null>(null);
const navEl = ref<HTMLElement | null>(null);
/** 分类栏外框：自绘滚动条 thumb 的宿主，thumb 贴右侧分隔线绘制 */
const navHostEl = ref<HTMLElement | null>(null);
/** 页面根：内容区竖向 thumb 挂在根上，贴页面右边界（不受正文左右内边距影响） */
const pageEl = ref<HTMLElement | null>(null);
/** 自绘滚动条清理函数（卸载时移除监听与自绘节点） */
let scrollbarCleanups: Array<() => void> = [];
const activeSection = ref<SectionId>("appearance");

/** 滚动联动：以视口 35% 处为探测线，落在哪一节就高亮哪个导航项；
 *  滚到底部强制高亮最后一节（末尾区块较短，可能永远到不了探测线）。 */
const onScroll = () => {
  const root = bodyEl.value;
  if (!root) return;
  const probe = root.scrollTop + root.clientHeight * 0.35;
  let current: SectionId = SECTIONS[0].id;
  root.querySelectorAll<HTMLElement>("[data-section]").forEach((el) => {
    if (el.offsetTop <= probe) current = el.dataset.section as SectionId;
  });
  if (root.scrollTop + root.clientHeight >= root.scrollHeight - 4) {
    current = SECTIONS[SECTIONS.length - 1].id;
  }
  activeSection.value = current;
};

/** 点导航：平滑滚动到对应分类，并立即高亮 */
const jumpTo = (id: SectionId) => {
  const el = bodyEl.value?.querySelector<HTMLElement>(`[data-section="${id}"]`);
  if (!el) return;
  activeSection.value = id;
  el.scrollIntoView({ behavior: "smooth", block: "start" });
};

/** 数据目录（配置文件、数据库、加密机密所在）：绿色版固定在 exe 同级 .config，普通版可改，重启后生效 */
const dataDir = ref({ path: "", portable: false, custom: false });
const dataDirInput = ref("");
const dataDirBusy = ref(false);
const dataDirMsg = ref("");

const loadDataDir = async () => {
  try {
    const info = await invoke<typeof dataDir.value>("get_data_dir");
    dataDir.value = info;
    dataDirInput.value = info.path;
  } catch (err) {
    console.error("get_data_dir failed:", err);
  }
};

/** 选择目录：调用系统目录选择弹窗，只填输入框，仍需点保存才写入记录 */
const pickDataDir = async () => {
  const picked = await openFileDialog({
    directory: true,
    multiple: false,
    title: t("settings.system.dataDir.pick"),
  });
  if (typeof picked === "string") dataDirInput.value = picked;
};

/** 保存数据目录：后端只写路径记录，真正的切换在下次启动，避免运行中迁移到一半 */
const saveDataDir = async () => {
  if (dataDirBusy.value) return;
  dataDirBusy.value = true;
  dataDirMsg.value = "";
  try {
    const info = await invoke<typeof dataDir.value>("set_data_dir", { path: dataDirInput.value });
    dataDir.value = info;
    dataDirInput.value = info.path;
    dataDirMsg.value = t("settings.system.dataDir.saved");
  } catch (err) {
    dataDirMsg.value = String(err);
  } finally {
    dataDirBusy.value = false;
  }
};

// 页面进入时读取系统集成状态与已保存的 API Key（关闭页面由标签栏负责，不在此监听 Esc）
onMounted(() => {
  void loadShellIntegration();
  void loadApiKey();
  void loadDataDir();
  // 滚动条与侧栏面板统一：原生滚动条置透明，可见 thumb 由 overlayScrollbar 自绘并渐隐
  scrollbarCleanups = [
    ...(bodyEl.value && pageEl.value
      ? [attachOverlayScrollbar(bodyEl.value, "vertical", pageEl.value)]
      : []),
    ...(navEl.value && navHostEl.value
      ? [attachOverlayScrollbar(navEl.value, "vertical", navHostEl.value)]
      : []),
  ];
});
onUnmounted(() => {
  scrollbarCleanups.splice(0).forEach((fn) => fn());
});

/**
 * 外部入口（如启动时的快捷键冲突气泡「去设置」）可以指定要跳到哪个分类：
 * 写入 panel.pendingSettingsSection 后打开设置，本组件挂载/显示时消费一次。
 * 用 watch + nextTick 而不是 onMounted，保证已挂载（只是被 v-show 隐藏）时也能跳。
 */
watch(
  () => panel.pendingSettingsSection,
  (id) => {
    if (!id) return;
    void nextTick(() => {
      jumpTo(id as SectionId);
      panel.pendingSettingsSection = null;
    });
  },
  { immediate: true },
);
</script>

<template>
  <div ref="pageEl" class="settings-page">
    <header class="sp-head-row">
      <h1 class="page-title">{{ t("settings.title") }}</h1>
    </header>

    <div class="sp-layout">
      <!-- 左侧分类栏：滚动联动高亮，点击跳转到对应分块 -->
      <div ref="navHostEl" class="sp-nav-wrap">
        <aside ref="navEl" class="sp-nav" :aria-label="t('settings.navAria')">
          <button
            v-for="s in visibleSections"
            :key="s.id"
            class="sp-nav-item"
            :class="{ active: activeSection === s.id }"
            @click="jumpTo(s.id)"
          >
            {{ t(s.label) }}
          </button>
        </aside>
      </div>

      <div ref="bodyEl" class="settings-body" @scroll="onScroll">
      <!-- ===== 外观 ===== -->
      <section class="settings-group" data-section="appearance">
        <h2 class="group-title">{{ t("settings.section.appearance") }}</h2>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.language.name") }}</div>
            <div class="setting-desc">{{ t("settings.language.desc") }}</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.language">
              <option value="zh-CN">{{ t("settings.language.zh") }}</option>
              <option value="en-US">{{ t("settings.language.en") }}</option>
            </select>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.uiFont.name") }}</div>
            <div class="setting-desc">{{ t("settings.uiFont.desc") }}</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.uiFontSize" type="number" min="10" max="24" @change="clampUiFont" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.termFont.name") }}</div>
            <div class="setting-desc">{{ t("settings.termFont.desc") }}</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.terminalFontSize" type="number" min="8" max="40" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.cursorStyle.name") }}</div>
            <div class="setting-desc">{{ t("settings.cursorStyle.desc") }}</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.cursorStyle">
              <option value="block">{{ t("settings.cursorStyle.block") }}</option>
              <option value="bar">{{ t("settings.cursorStyle.bar") }}</option>
              <option value="underline">{{ t("settings.cursorStyle.underline") }}</option>
            </select>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.cursorBlink.name") }}</div>
            <div class="setting-desc">{{ t("settings.cursorBlink.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" :title="t('settings.cursorBlink.toggle')">
              <input type="checkbox" v-model="cfg.config.cursorBlink" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.lineNumbers.name") }}</div>
            <div class="setting-desc">{{ t("settings.lineNumbers.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" :title="t('settings.lineNumbers.toggle')">
              <input type="checkbox" v-model="cfg.config.showLineNumbers" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.timestamps.name") }}</div>
            <div class="setting-desc">{{ t("settings.timestamps.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" :title="t('settings.timestamps.toggle')">
              <input type="checkbox" v-model="cfg.config.showTimestamps" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>
      </section>

      <!-- ===== 主题 ===== -->
      <section class="settings-group" data-section="theme">
        <h2 class="group-title">{{ t("settings.section.theme") }}</h2>
        <p class="group-note">{{ t("settings.theme.note") }}</p>

        <!-- 循环变量名用 th，避免遮蔽 i18n 的 t() -->
        <div class="theme-grid">
          <button
            v-for="th in THEMES"
            :key="th.id"
            class="theme-card"
            :class="{ selected: cfg.config.theme === th.id }"
            :title="t('settings.theme.use', { name: themeLabel(th) })"
            @click="chooseTheme(th.id)"
          >
            <!-- 预览：用主题自身色板绘制，不依赖当前全局变量 -->
            <div class="card-preview" :style="{ background: th.ui.base }">
              <div class="preview-panel" :style="{ background: th.ui.panel, borderColor: th.ui.border }">
                <span class="dot" :style="{ background: th.ui.accent }" />
                <span class="dot" :style="{ background: th.ui.danger }" />
                <span class="dot" :style="{ background: th.ui.success }" />
                <span class="preview-fg" :style="{ color: th.ui.fg }">Aa</span>
                <span class="preview-muted" :style="{ color: th.ui.fgDim }">{{ t("settings.theme.previewText") }}</span>
              </div>
              <!-- 终端 16 色板，直观看出 ANSI 配色差异 -->
              <div class="ansi-strip">
                <span v-for="(c, i) in th.term.ansi16" :key="i" :style="{ background: c }" />
              </div>
            </div>
            <div class="card-meta">
              <div class="card-title-row">
                <span class="card-title">{{ themeLabel(th) }}</span>
                <span v-if="cfg.config.theme === th.id" class="card-check">✓</span>
              </div>
              <div class="card-desc">{{ themeDesc(th) }}</div>
            </div>
          </button>
        </div>
      </section>

      <!-- ===== 终端 ===== -->
      <section class="settings-group" data-section="terminal">
        <h2 class="group-title">{{ t("settings.section.terminal") }}</h2>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.tabDoubleClick.name") }}</div>
            <div class="setting-desc">{{ t("settings.tabDoubleClick.desc") }}</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.tabDoubleClickAction">
              <option value="duplicate">{{ t("settings.tabDoubleClick.duplicate") }}</option>
              <option value="rename">{{ t("settings.tabDoubleClick.rename") }}</option>
              <option value="none">{{ t("settings.tabDoubleClick.none") }}</option>
            </select>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.newTabInheritCwd.name") }}</div>
            <div class="setting-desc">{{ t("settings.newTabInheritCwd.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" :title="t('settings.newTabInheritCwd.toggle')">
              <input type="checkbox" v-model="cfg.config.newTabInheritCwd" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.scrollback.name") }}</div>
            <div class="setting-desc">{{ t("settings.scrollback.desc") }}</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.scrollbackLines" type="number" min="1000" max="100000" step="1000" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.followCwd.name") }}</div>
            <div class="setting-desc">{{ t("settings.followCwd.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.followTerminalCwd" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.cdFuzzy.name") }}</div>
            <div class="setting-desc">{{ t("settings.cdFuzzy.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.cdFuzzyMatch" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.suggestMode.name") }}</div>
            <div class="setting-desc">{{ t("settings.suggestMode.desc") }}</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.suggestMode">
              <option value="ghost">{{ t("settings.suggestMode.ghost") }}</option>
              <option value="list">{{ t("settings.suggestMode.list") }}</option>
              <option value="off">{{ t("settings.suggestMode.off") }}</option>
            </select>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.shellEnhancement.name") }}</div>
            <div class="setting-desc">{{ t("settings.shellEnhancement.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.shellEnhancement" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.diagnostics.name") }}</div>
            <div class="setting-desc">{{ t("settings.diagnostics.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.enableDiagnostics" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.autoCheckUpdate.name") }}</div>
            <div class="setting-desc">{{ t("settings.autoCheckUpdate.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.autoCheckUpdate" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.copyTrim.name") }}</div>
            <div class="setting-desc">{{ t("settings.copyTrim.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.copyTrimTrailing" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.copyOnSelect.name") }}</div>
            <div class="setting-desc">{{ t("settings.copyOnSelect.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.copyOnSelect" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.confirmClose.name") }}</div>
            <div class="setting-desc">{{ t("settings.confirmClose.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.confirmCloseRunning" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.warnRoot.name") }}</div>
            <div class="setting-desc">{{ t("settings.warnRoot.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.warnRoot" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row setting-row-stack">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.passwordPromptRules.name") }}</div>
            <div class="setting-desc">{{ t("settings.passwordPromptRules.desc") }}</div>
          </div>
          <div class="setting-control setting-control-stack">
            <textarea
              v-model="passwordPromptRulesText"
              class="rule-textarea"
              :class="{ 'is-invalid': invalidRuleLines.length > 0 }"
              rows="3"
              spellcheck="false"
              :placeholder="t('settings.passwordPromptRules.placeholder')"
            />
            <div v-if="invalidRuleLines.length" class="key-conflict">
              {{ t("settings.passwordPromptRules.invalid", { lines: invalidRuleLines.join(", ") }) }}
            </div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.contentHighlight.name") }}</div>
            <div class="setting-desc">{{ t("settings.contentHighlight.desc") }}</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" :title="t('settings.contentHighlight.toggle')">
              <input type="checkbox" v-model="cfg.config.contentHighlight" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row setting-row-stack">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.contentHighlightRules.name") }}</div>
            <div class="setting-desc">{{ t("settings.contentHighlightRules.desc") }}</div>
          </div>
          <div class="setting-control setting-control-stack">
            <div v-for="(row, i) in highlightRuleRows" :key="row.uid" class="hl-rule-row">
              <input
                v-model="row.pattern"
                type="text"
                class="hl-rule-pattern"
                :class="{ 'is-invalid': invalidHighlightRules.includes(i + 1) }"
                spellcheck="false"
                :placeholder="t('settings.contentHighlightRules.patternPlaceholder')"
                :aria-label="t('settings.contentHighlightRules.patternLabel')"
              />
              <span class="hl-rule-dot" :style="{ background: ruleSwatchCss(row.color) }" />
              <select
                v-model="row.color"
                class="hl-rule-color"
                :aria-label="t('settings.contentHighlightRules.colorLabel')"
              >
                <option v-for="sw in RULE_SWATCHES" :key="sw.id" :value="sw.id">{{ swatchLabel(sw) }}</option>
                <!-- 手写配置里的 #rrggbb：不在色板内，补一项展示原值，避免下拉框空白 -->
                <option v-if="!isRuleSwatch(row.color)" :value="row.color">{{ row.color }}</option>
              </select>
              <button
                type="button"
                class="hl-rule-remove"
                :title="t('settings.contentHighlightRules.remove')"
                :aria-label="t('settings.contentHighlightRules.remove')"
                @click="removeHighlightRule(row.uid)"
              >
                ×
              </button>
            </div>
            <button
              type="button"
              class="mini-btn hl-rule-add"
              :disabled="highlightRuleRows.length >= HIGHLIGHT_RULE_MAX"
              @click="addHighlightRule"
            >
              {{ t("settings.contentHighlightRules.add") }}
            </button>
            <div v-if="invalidHighlightRules.length" class="key-conflict">
              {{ t("settings.contentHighlightRules.invalid", { lines: invalidHighlightRules.join(", ") }) }}
            </div>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.defaultShell.name") }}</div>
            <div class="setting-desc">{{ t("settings.defaultShell.desc") }}</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.defaultShell">
              <option v-for="shell in shellOptions" :key="shell.id" :value="shell.id">
                {{ shell.name }}
              </option>
            </select>
          </div>
        </div>
      </section>

      <!-- ===== 外部搜索 ===== -->
      <section class="settings-group" data-section="search">
        <h2 class="group-title">{{ t("settings.section.search") }}</h2>
        <p class="group-note">{{ t("settings.externalSearch.note") }}</p>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.externalSearch.engine.name") }}</div>
            <div class="setting-desc">{{ t("settings.externalSearch.engine.desc") }}</div>
          </div>
          <div class="setting-control">
            <select v-model="searchEngineId">
              <option v-for="engine in SEARCH_ENGINES" :key="engine.id" :value="engine.id">
                {{ t(engine.label) }}
              </option>
              <option value="custom">{{ t("settings.externalSearch.engine.custom") }}</option>
            </select>
          </div>
        </div>

        <div class="setting-row setting-row-stack">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.externalSearch.url.name") }}</div>
            <div class="setting-desc">{{ t("settings.externalSearch.url.desc") }}</div>
          </div>
          <div class="setting-control setting-control-stack">
            <input
              v-model="cfg.config.externalSearchUrl"
              type="text"
              spellcheck="false"
              :class="{ 'is-invalid': searchUrlInvalid }"
              :placeholder="t('settings.externalSearch.url.placeholder')"
            />
            <div v-if="searchUrlInvalid" class="key-conflict">
              {{ t("settings.externalSearch.url.invalid") }}
            </div>
            <div v-else-if="searchEngineLabel" class="setting-hint">
              {{ t("settings.externalSearch.preview", { name: searchEngineLabel }) }}
            </div>
          </div>
        </div>
      </section>

      <!-- ===== 连接 ===== -->
      <section class="settings-group" data-section="connection">
        <h2 class="group-title">{{ t("settings.section.connection") }}</h2>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.timeout.name") }}</div>
            <div class="setting-desc">{{ t("settings.timeout.desc") }}</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.connectTimeoutSecs" type="number" min="1" max="300" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.keepalive.name") }}</div>
            <div class="setting-desc">{{ t("settings.keepalive.desc") }}</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.keepaliveSecs" type="number" min="-1" max="3600" step="1" />
          </div>
        </div>
      </section>

      <!-- ===== X11 转发（仅 Windows） ===== -->
      <section v-if="IS_WINDOWS" class="settings-group" data-section="x11">
        <h2 class="group-title">{{ t("settings.section.x11") }}</h2>
        <p class="group-note">
          {{ t("settings.x11.notePrefix") }}<button type="button" class="x11-text-link" @click="openVcxsrvRelease">{{ t("settings.x11.download") }}</button>{{ t("settings.x11.noteSuffix") }}
        </p>

        <div class="setting-row x11-path-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.x11.path.name") }}</div>
            <div class="setting-desc">
              {{ t("settings.x11.path.desc") }}
            </div>
          </div>
          <div class="x11-path-control">
            <input
              v-model="cfg.config.x11XserverPath"
              type="text"
              :placeholder="t('settings.x11.placeholder')"
            />
            <button type="button" class="mini-btn" @click="pickXserver">{{ t("settings.x11.browse") }}</button>
          </div>
        </div>
      </section>

      <!-- ===== 系统集成 ===== -->
      <section class="settings-group" data-section="system">
        <h2 class="group-title">{{ t("settings.section.system") }}</h2>
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.system.rightMenu.name") }}</div>
            <div class="setting-desc">
              {{ t("settings.system.rightMenu.desc") }}
            </div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" :title="t('settings.system.rightMenu.toggle')">
              <input
                type="checkbox"
                :checked="shellIntegration"
                :disabled="shellBusy"
                @change="toggleShellIntegration"
              />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <!-- 数据目录：绿色版固定不可改，普通版可指定，改动重启后生效 -->
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.system.dataDir.name") }}</div>
            <div class="setting-desc">
              {{
                dataDir.portable
                  ? t("settings.system.dataDir.portable")
                  : t("settings.system.dataDir.desc")
              }}
            </div>
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="dataDirInput"
              type="text"
              spellcheck="false"
              :disabled="dataDir.portable || dataDirBusy"
            />
            <button class="mini-btn" :disabled="dataDir.portable || dataDirBusy" @click="pickDataDir">
              {{ t("settings.system.dataDir.browse") }}
            </button>
            <button class="mini-btn" :disabled="dataDir.portable || dataDirBusy" @click="saveDataDir">
              {{ t("settings.system.dataDir.save") }}
            </button>
            <span v-if="dataDirMsg" class="setting-hint">{{ dataDirMsg }}</span>
          </div>
        </div>
      </section>

      <!-- ===== AI 助手 ===== -->
      <section class="settings-group" data-section="ai">
        <h2 class="group-title">{{ t("settings.ai.title") }}</h2>
        <p class="group-note">
          {{ t("settings.ai.note") }}
        </p>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.baseUrl.name") }}</div>
            <div class="setting-desc" v-html="t('settings.ai.baseUrl.desc')" />
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="cfg.config.ai.baseUrl"
              type="text"
              spellcheck="false"
              placeholder="https://api.openai.com/v1"
            />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.model.name") }}</div>
            <div class="setting-desc" v-html="t('settings.ai.model.desc')" />
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="cfg.config.ai.model"
              type="text"
              spellcheck="false"
              placeholder="gpt-4o-mini"
            />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.apiKey.name") }}</div>
            <div class="setting-desc" v-html="t('settings.ai.apiKey.desc')" />
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="apiKey"
              type="password"
              autocomplete="new-password"
              spellcheck="false"
              :placeholder="keyLoaded ? t('settings.ai.apiKey.empty') : t('settings.ai.apiKey.loading')"
            />
            <button class="mini-btn" @click="saveApiKey">{{ t("settings.ai.apiKey.save") }}</button>
          </div>
        </div>
        <div v-if="keyStatus" class="status-line">{{ keyStatus }}</div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.temperature.name") }}</div>
            <div class="setting-desc">{{ t("settings.ai.temperature.desc") }}</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.ai.temperature" type="number" min="0" max="2" step="0.1" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.maxTokens.name") }}</div>
            <div class="setting-desc">{{ t("settings.ai.maxTokens.desc") }}</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.ai.maxTokens" type="number" min="0" max="32768" step="128" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.commitFormat.name") }}</div>
            <div class="setting-desc" v-html="t('settings.ai.commitFormat.desc')" />
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="cfg.config.ai.commitFormat"
              type="text"
              spellcheck="false"
              placeholder="{msg} [{id}]"
            />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.commitIssue.name") }}</div>
            <div class="setting-desc" v-html="t('settings.ai.commitIssue.desc')" />
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="cfg.config.ai.commitIssue"
              type="text"
              spellcheck="false"
              :placeholder="t('settings.ai.commitIssue.placeholder')"
            />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.test.name") }}</div>
            <div class="setting-desc">{{ t("settings.ai.test.desc") }}</div>
          </div>
          <div class="setting-control wide-control">
            <button class="mini-btn" :disabled="testing" @click="testAiConnection">
              {{ testing ? t("settings.ai.test.running") : t("settings.ai.test.run") }}
            </button>
          </div>
        </div>
        <div v-if="testStatus" class="status-line ok">{{ testStatus }}</div>
        <div v-if="testError" class="status-line error">{{ testError }}</div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t("settings.ai.shortcut.name") }}</div>
            <div class="setting-desc" v-html="t('settings.ai.shortcut.desc')" />
          </div>
          <div class="setting-control key-control">
            <input
              v-model="cfg.config.shortcuts.aiMode"
              class="key-input"
              :class="{ 'is-conflict': conflictsOf('aiMode').length > 0 }"
              type="text"
              spellcheck="false"
              placeholder="Alt+I"
            />
            <div v-if="conflictsOf('aiMode').length" class="key-conflict">
              <div v-for="c in conflictsOf('aiMode')" :key="c.combo">
                {{ t("settings.shortcut.conflict", { combo: c.combo, others: othersOf(c.ids, "aiMode") }) }}
              </div>
            </div>
          </div>
        </div>
      </section>

      <!-- ===== 快捷键 ===== -->
      <section class="settings-group" data-section="shortcuts">
        <h2 class="group-title">{{ t("settings.section.shortcuts") }}</h2>
        <!-- 说明文字里有 <code> 强调，用 v-html 保持单条语句（内容为本文件静态文案，无外部输入） -->
        <p class="group-note" v-html="t('settings.shortcuts.noteFormat')" />
        <p class="group-note" v-html="t('settings.shortcuts.noteFixed')" />
        <p class="group-note" v-html="t('settings.shortcuts.noteShell')" />

        <!-- 冲突汇总：只在存在应用内重复绑定时出现（改键后即时更新） -->
        <template v-if="shortcutConflicts.length">
          <p class="group-note conflict-note">
            {{
              t("settings.shortcut.conflictSummary", {
                count: shortcutConflicts.length,
                list: shortcutConflicts.map((c) => c.combo).join(", "),
              })
            }}
          </p>
          <p class="group-note conflict-note">{{ t("settings.shortcut.conflictNote") }}</p>
        </template>

        <div v-for="key in shortcutRows" :key="key" class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ t(`settings.shortcut.${key}.name`) }}</div>
            <div class="setting-desc">{{ t(`settings.shortcut.${key}.desc`) }}</div>
          </div>
          <div class="setting-control key-control">
            <input
              v-model="cfg.config.shortcuts[key]"
              class="key-input"
              :class="{ 'is-conflict': conflictsOf(key).length > 0 }"
              type="text"
              spellcheck="false"
            />
            <!-- 冲突标记：同一组合键被应用内其他动作占用（系统级抢占无法自动检测） -->
            <div v-if="conflictsOf(key).length" class="key-conflict">
              <div v-for="c in conflictsOf(key)" :key="c.combo">
                {{ t("settings.shortcut.conflict", { combo: c.combo, others: othersOf(c.ids, key) }) }}
              </div>
            </div>
          </div>
        </div>
      </section>

      <div class="sp-footer">
        <button class="reset-btn" :disabled="resetting" @click="resetAll">{{ t("settings.reset") }}</button>
        <span v-if="cfg.saveError" class="save-error">{{ t("settings.saveError", { msg: cfg.saveError }) }}</span>
        <span v-else class="save-hint">{{ t("settings.saveHint") }}</span>
      </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.settings-page {
  width: 100%;
  /* 作为 pane 内容区的 flex 子项撑满剩余高度（和终端 canvas 同样的策略，避免 height:100% 叠加 padding 溢出） */
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 滚动条与侧栏面板保持一致：原生滚动条透明（仍占位、仍可拖拽），
   可见的细 thumb 由 lib/overlayScrollbar.ts 自绘，并带淡入淡出过渡。 */
.settings-page *::-webkit-scrollbar {
  width: 14px;
  height: 14px;
}
.settings-page *::-webkit-scrollbar-track {
  background: transparent;
}
.settings-page *::-webkit-scrollbar-thumb {
  background: transparent;
  border-radius: 6px;
}
.settings-page *::-webkit-scrollbar-button {
  display: none;
  width: 0;
  height: 0;
}
.settings-page *::-webkit-scrollbar-corner {
  background: transparent;
}

/* 标题行：页面标题（关闭按钮已移除，统一用标签栏的 × 关闭） */
.sp-head-row {
  display: flex;
  align-items: center;
  padding: 10px 24px;
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}

.page-title {
  margin: 0;
  font-size: calc(var(--ui-font-size) + 2px);
  font-weight: 600;
  color: var(--fg);
}

/* 分类栏 + 内容区两列布局 */
.sp-layout {
  flex: 1;
  min-height: 0;
  display: flex;
}

/* 分类栏外框：承载右分隔线，同时作为自绘滚动条 thumb 的宿主（thumb 贴分隔线绘制） */
.sp-nav-wrap {
  position: relative;
  width: 168px;
  flex: none;
  min-height: 0;
  display: flex;
  flex-direction: column;
  border-right: 1px solid var(--border);
}

/* 左侧分类栏：与右侧内容滚动联动 */
.sp-nav {
  flex: 1;
  min-height: 0;
  padding: 12px 8px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  overflow-y: auto;
}
.sp-nav-item {
  position: relative;
  padding: 7px 10px 7px 12px;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  text-align: left;
  cursor: default;
  transition: background 0.12s ease, color 0.12s ease;
}
.sp-nav-item:hover {
  background: var(--border);
  color: var(--fg);
}
.sp-nav-item.active {
  background: var(--accent-soft);
  color: var(--accent);
}
/* 选中态左侧指示条 */
.sp-nav-item.active::before {
  content: "";
  position: absolute;
  left: 3px;
  top: 50%;
  width: 2px;
  height: 14px;
  margin-top: -7px;
  border-radius: 1px;
  background: var(--accent);
}

/* 设置列表主体：限宽居中，可滚动 */
.settings-body {
  flex: 1;
  min-width: 0;
  overflow-y: auto;
  padding: 16px 24px 28px;
  /* 滚动联动用 offsetTop 定位，需要成为子元素的 offsetParent */
  position: relative;
}

/* 每个分类一张圆角卡片 */
.settings-group {
  max-width: 900px;
  margin: 0 auto 16px;
  padding: 2px 16px 14px;
  border: 1px solid var(--border);
  border-radius: 12px;
  background: var(--bg-elevated);
  scroll-margin-top: 12px;
}

.group-title {
  margin: 14px 0 2px;
  font-size: calc(var(--ui-font-size) + 1px);
  font-weight: 600;
  color: var(--fg);
}

/* 窗口较窄时收起分类栏，避免挤压设置项 */
@media (max-width: 880px) {
  .sp-nav-wrap {
    display: none;
  }
}

.group-note {
  margin: 6px 0 0;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
}
.group-note code,
.setting-desc code {
  padding: 1px 4px;
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
}
/* X11 下载指引：文字按钮交系统浏览器打开 */
.x11-text-link {
  border: none;
  background: none;
  padding: 0;
  color: var(--accent);
  font: inherit;
  font-size: calc(var(--ui-font-size) - 1px);
  text-decoration: underline;
  cursor: default;
}
/* X11 路径：说明在上、输入框整行铺满顶格；双类选择器确保覆盖后面的 .setting-row flex 布局 */
.setting-row.x11-path-row {
  display: block;
}
.x11-path-control {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  margin-top: 6px;
}
.x11-path-control input {
  flex: 1;
  min-width: 0;
}

/* 单条设置项：左信息（名称+说明），右控件 */
.setting-row {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 10px 0;
  border-bottom: 1px solid var(--border);
}

.setting-info {
  flex: 1;
  min-width: 0;
}

.setting-name {
  font-size: var(--ui-font-size);
  color: var(--fg);
}

.setting-desc {
  margin-top: 3px;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.5;
  color: var(--fg-dim);
}

.setting-control {
  flex-shrink: 0;
  width: 150px;
}

/* 快捷键行：控件稍宽，给下方的冲突提示留出可读宽度 */
.key-control {
  width: 210px;
}

/* 快捷键冲突：输入框转红 + 行内说明（冲突来自应用内重复绑定，系统级抢占无法自动检测） */
.key-input.is-conflict {
  border-color: var(--danger);
  color: var(--danger);
}
.key-conflict {
  margin-top: 4px;
  font-size: calc(var(--ui-font-size) - 3px);
  line-height: 1.5;
  color: var(--danger);
  word-break: break-word;
}
.group-note.conflict-note {
  color: var(--danger);
}

/* 宽控件：输入框/下拉框 + 按钮并排 */
.wide-control {
  width: 200px;
  display: flex;
  gap: 6px;
}
.wide-control select {
  flex: 1;
  min-width: 0;
}

/* ===== 主题卡片：用主题自身色板预览，不依赖当前全局变量 ===== */
.theme-grid {
  margin-top: 12px;
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  gap: 12px;
}

.theme-card {
  display: flex;
  flex-direction: column;
  /* 显式 stretch + 子项 100% 宽：个别 WebView 内核对 <button> 上的 flex 子项默认收缩为内容宽，
     会导致预览区只占卡片一半宽度 */
  align-items: stretch;
  padding: 0;
  border: 1px solid var(--border);
  border-radius: 8px;
  overflow: hidden;
  background: var(--bg-panel);
  cursor: pointer;
  text-align: left;
  transition: border-color 0.15s, transform 0.12s;
}
.theme-card:hover {
  border-color: var(--border-strong);
  transform: translateY(-1px);
}
.theme-card.selected {
  border-color: var(--accent);
  box-shadow: 0 0 0 1px var(--accent) inset;
}

.card-preview {
  width: 100%;
  padding: 10px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.preview-panel {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 7px 9px;
  border: 1px solid;
  border-radius: 5px;
}
.dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
}
.preview-fg {
  margin-left: 4px;
  font-size: var(--ui-font-size);
  font-weight: 600;
}
.preview-muted {
  margin-left: auto;
  font-size: calc(var(--ui-font-size) - 2px);
}
.ansi-strip {
  display: flex;
  gap: 3px;
}
.ansi-strip span {
  flex: 1;
  height: 6px;
  border-radius: 2px;
}
.card-meta {
  width: 100%;
  padding: 9px 12px 11px;
  border-top: 1px solid var(--border);
}
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.card-title {
  font-size: var(--ui-font-size);
  font-weight: 600;
  color: var(--fg);
}
.card-check {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--accent);
}
.card-desc {
  margin-top: 3px;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.5;
  color: var(--fg-dim);
}

/* 多行规则编辑：整行铺开（说明在上、输入框在下），不与左侧说明挤在同一行 */
.setting-row-stack {
  flex-direction: column;
  align-items: stretch;
}
.setting-row-stack .setting-control-stack {
  width: 100%;
}
.rule-textarea {
  width: 100%;
  min-height: 62px;
  resize: vertical;
  background: var(--bg-base);
  border: 1px solid var(--border-strong);
  color: var(--fg);
  border-radius: 4px;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.5;
  padding: 6px 8px;
  outline: none;
}
.rule-textarea:focus {
  border-color: var(--accent);
}
.rule-textarea.is-invalid {
  border-color: var(--danger);
}
/* 单行输入同样支持就地标红（如外部搜索网址不合法） */
.setting-control input.is-invalid {
  border-color: var(--danger);
}

/* 内容高亮自定义规则编辑器：一行一条「正则 + 色点 + 颜色下拉 + 删除」 */
.hl-rule-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 6px;
}
.hl-rule-row .hl-rule-pattern {
  flex: 1;
  min-width: 0;
  font-family: var(--nerd-font);
}
.hl-rule-row .hl-rule-pattern.is-invalid {
  border-color: var(--danger);
}
/* 色点展示按当前主题解析后的实际着色，与终端里看到的一致 */
.hl-rule-dot {
  flex-shrink: 0;
  width: 12px;
  height: 12px;
  border-radius: 50%;
  border: 1px solid var(--border-strong);
}
.hl-rule-row .hl-rule-color {
  flex-shrink: 0;
  width: 96px;
}
.hl-rule-remove {
  flex-shrink: 0;
  width: 26px;
  height: 26px;
  border-radius: 4px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) + 1px);
  line-height: 1;
  cursor: pointer;
}
.hl-rule-remove:hover {
  border-color: var(--border-strong);
  color: var(--danger);
}
.hl-rule-add {
  margin-top: 2px;
}

.setting-control select,
.setting-control input,
.x11-path-control input {
  width: 100%;
  background: var(--bg-base);
  border: 1px solid var(--border-strong);
  color: var(--fg);
  border-radius: 4px;
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 5px 8px;
  outline: none;
}

/* 设置项内的轻量提示（如「已保存，重启后生效」）：独占一行，不挤压控件 */
.setting-hint {
  flex-basis: 100%;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
  text-align: right;
}

.setting-control select:focus,
.setting-control input:focus,
.x11-path-control input:focus {
  border-color: var(--accent);
}

/* 快捷键输入框用统一等宽字体，便于核对组合键 */
.key-input {
  font-family: var(--nerd-font);
}

.mini-btn {
  flex-shrink: 0;
  padding: 5px 10px;
  border-radius: 4px;
  border: 1px solid var(--border-strong);
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: pointer;
}
.mini-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--fg);
}
.mini-btn:disabled {
  opacity: 0.6;
  cursor: default;
}

/* AI 密钥 / 连接测试的提示行 */
.status-line {
  margin-top: 6px;
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.5;
  color: var(--fg-dim);
  white-space: pre-wrap;
  word-break: break-word;
}
.status-line.ok {
  color: var(--success);
}
.status-line.error {
  color: var(--danger);
}

/* 数字输入框隐藏 spinner，与弹窗风格一致 */
.setting-control input[type="number"] {
  -moz-appearance: textfield;
  appearance: textfield;
}
.setting-control input[type="number"]::-webkit-outer-spin-button,
.setting-control input[type="number"]::-webkit-inner-spin-button {
  -webkit-appearance: none;
  margin: 0;
}

/* ===== 开关控件：VSCode 风格小巧滑块 ===== */
.sp-switch {
  position: relative;
  display: inline-block;
  width: 36px;
  height: 18px;
  cursor: pointer;
}
/* 隐藏原生 checkbox（绝对定位覆盖，不受通用 input 样式影响） */
.sp-switch input {
  position: absolute;
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 0;
  opacity: 0;
  cursor: pointer;
}
.sp-switch-track {
  position: absolute;
  inset: 0;
  border-radius: 9px;
  background: var(--border);
  border: 1px solid var(--border-strong);
  transition: background 0.15s, border-color 0.15s;
  pointer-events: none;
}
.sp-switch-track::after {
  content: "";
  position: absolute;
  left: 2px;
  top: 2px;
  width: 12px;
  height: 12px;
  border-radius: 50%;
  background: var(--fg-muted);
  transition: transform 0.15s, background 0.15s;
}
.sp-switch input:checked + .sp-switch-track {
  background: var(--accent-soft);
  border-color: var(--accent);
}
.sp-switch input:checked + .sp-switch-track::after {
  transform: translateX(18px);
  background: var(--accent);
}
.sp-switch input:disabled + .sp-switch-track {
  opacity: 0.5;
  cursor: default;
}

.sp-footer {
  max-width: 900px;
  margin: 4px auto 0;
  display: flex;
  align-items: center;
  gap: 12px;
}
.reset-btn {
  padding: 5px 12px;
  border-radius: 4px;
  border: 1px solid var(--border-strong);
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: pointer;
}
.reset-btn:hover:not(:disabled) {
  border-color: var(--danger);
  color: var(--danger);
}
.reset-btn:disabled {
  opacity: 0.5;
  cursor: default;
}
.save-hint {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
  font-style: italic;
}
.save-error {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--danger);
}
</style>
