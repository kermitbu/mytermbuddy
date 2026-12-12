<script setup lang="ts">
/**
 * SettingsPage —— 主区设置页面（VSCode 风格独立 Tab 页）
 *
 * 所有设置项直连 configStore（~/.myterm/config.yaml），改动即生效并防抖落盘：
 * - 外观：界面语言 / 界面字号 / 终端字号 / 光标样式 / 光标闪烁 / 行号 / 时间戳
 * - 主题：配色卡片网格（界面色板 + 终端 ANSI 色条），点击即生效
 * - 终端：回滚行数 / 复制去尾随空白 / 关闭运行中会话二次确认 / 默认 shell
 * - 连接：SSH 超时 / 保活间隔
 * - 快捷键：命令面板 / 打开设置 / 搜索 / 新建终端 / 复制 / 粘贴 / 清屏 / 关闭 tab / 切换 tab / 全选
 * - AI 助手：OpenAI 兼容接口地址 / 模型 / API Key（加密存储）/ 采样参数 / 连接测试 / 唤起快捷键
 * - 系统集成：资源管理器右键菜单（写 HKCU 注册表，实时读取状态）
 *
 * 关闭方式：右上角 × 按钮、Esc 键、再次点击活动栏设置图标。
 */
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { usePanelStore } from "../stores/panelStore";
import { useConfigStore } from "../stores/configStore";
import { useSessionStore } from "../stores/sessionStore";
import { THEMES } from "../theme/theme";

const panel = usePanelStore();
const cfg = useConfigStore();
const session = useSessionStore();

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
      filters: [{ name: "可执行文件", extensions: ["exe"] }],
    });
    if (typeof picked === "string" && picked) cfg.config.x11XserverPath = picked;
  } catch (err) {
    console.warn("选择 X Server 路径失败:", err);
  }
};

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
    keyStatus.value = `读取密钥失败：${String(err)}`;
  }
};

/** 保存密钥：留空时删除，避免加密存储里残留空串 */
const saveApiKey = async () => {
  const key = apiKey.value.trim();
  try {
    if (key) {
      await invoke("secret_kv_set", { ns: SECRET_NS, k: SECRET_KEY, v: key });
      keyStatus.value = "已保存到本机加密存储";
    } else {
      await invoke("secret_kv_remove", { ns: SECRET_NS, k: SECRET_KEY });
      keyStatus.value = "已清除密钥（本地服务通常无需鉴权）";
    }
    apiKey.value = key;
  } catch (err) {
    keyStatus.value = `保存失败：${String(err)}`;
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

/** 关闭设置页：复用 selectPanel 的切换语义（当前已开 → 关闭并取消图标高亮） */
const close = () => panel.selectPanel("settings");

/** 选择主题（写配置 → configStore 的 watch 自动 apply + 落盘） */
const chooseTheme = (id: string) => {
  if (cfg.config.theme !== id) cfg.config.theme = id;
};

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

/** 左侧分类导航：id 与各 `<section data-section="…">` 一一对应 */
const SECTIONS = [
  { id: "appearance", label: "外观" },
  { id: "theme", label: "主题" },
  { id: "terminal", label: "终端" },
  { id: "connection", label: "连接" },
  { id: "x11", label: "X11 转发" },
  { id: "shortcuts", label: "快捷键" },
  { id: "ai", label: "AI 助手" },
  { id: "system", label: "系统集成" },
] as const;
type SectionId = (typeof SECTIONS)[number]["id"];

const bodyEl = ref<HTMLElement | null>(null);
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

// Esc 键关闭（挂载期间监听，卸载时移除）
const onKeydown = (e: KeyboardEvent) => {
  if (e.key === "Escape") close();
};
onMounted(() => {
  window.addEventListener("keydown", onKeydown);
  void loadShellIntegration();
  void loadApiKey();
});
onUnmounted(() => window.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div class="settings-page">
    <header class="sp-head-row">
      <h1 class="page-title">设置</h1>
      <button class="close-btn" title="关闭 (Esc)" @click="close">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 3l10 10M13 3L3 13" /></svg>
      </button>
    </header>

    <div class="sp-layout">
      <!-- 左侧分类栏：滚动联动高亮，点击跳转到对应分块 -->
      <aside class="sp-nav" aria-label="设置分类">
        <button
          v-for="s in SECTIONS"
          :key="s.id"
          class="sp-nav-item"
          :class="{ active: activeSection === s.id }"
          @click="jumpTo(s.id)"
        >
          {{ s.label }}
        </button>
      </aside>

      <div ref="bodyEl" class="settings-body" @scroll="onScroll">
      <!-- ===== 外观 ===== -->
      <section class="settings-group" data-section="appearance">
        <h2 class="group-title">外观</h2>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">界面语言</div>
            <div class="setting-desc">界面文案语言（初版已记录配置，仅状态栏少量文案跟随，后续逐步补齐）。</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.language">
              <option value="zh-CN">简体中文</option>
              <option value="en-US">English</option>
            </select>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">界面字号（px）</div>
            <div class="setting-desc">侧栏、标签页等界面文字大小，范围 10-24；终端字号在下一项单独设置。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.uiFontSize" type="number" min="10" max="24" @change="clampUiFont" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">终端字号（px）</div>
            <div class="setting-desc">终端字符大小，修改后 grid 自动重测并通知 PTY resize（会话内即时生效）。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.terminalFontSize" type="number" min="8" max="40" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">光标样式</div>
            <div class="setting-desc">终端光标外观：块状 / 竖线 / 下划线。</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.cursorStyle">
              <option value="block">块状</option>
              <option value="bar">竖线</option>
              <option value="underline">下划线</option>
            </select>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">光标闪烁</div>
            <div class="setting-desc">实时区光标按 530ms 周期闪烁；关闭后保持常亮。</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" title="切换光标闪烁">
              <input type="checkbox" v-model="cfg.config.cursorBlink" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">显示行号</div>
            <div class="setting-desc">终端左侧显示绝对行号（含历史行），占用少量横向空间。</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" title="切换行号显示">
              <input type="checkbox" v-model="cfg.config.showLineNumbers" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">显示时间戳</div>
            <div class="setting-desc">每行左侧显示该行内容到达的时间，便于排查长时间任务。</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" title="切换时间戳显示">
              <input type="checkbox" v-model="cfg.config.showTimestamps" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>
      </section>

      <!-- ===== 主题 ===== -->
      <section class="settings-group" data-section="theme">
        <h2 class="group-title">主题</h2>
        <p class="group-note">配色风格立即应用到界面与终端，保存在 config.yaml 中，重启后保持。</p>

        <div class="theme-grid">
          <button
            v-for="t in THEMES"
            :key="t.id"
            class="theme-card"
            :class="{ selected: cfg.config.theme === t.id }"
            :title="`使用 ${t.label}`"
            @click="chooseTheme(t.id)"
          >
            <!-- 预览：用主题自身色板绘制，不依赖当前全局变量 -->
            <div class="card-preview" :style="{ background: t.ui.base }">
              <div class="preview-panel" :style="{ background: t.ui.panel, borderColor: t.ui.border }">
                <span class="dot" :style="{ background: t.ui.accent }" />
                <span class="dot" :style="{ background: t.ui.danger }" />
                <span class="dot" :style="{ background: t.ui.success }" />
                <span class="preview-fg" :style="{ color: t.ui.fg }">Aa</span>
                <span class="preview-muted" :style="{ color: t.ui.fgDim }">终端</span>
              </div>
              <!-- 终端 16 色板，直观看出 ANSI 配色差异 -->
              <div class="ansi-strip">
                <span v-for="(c, i) in t.term.ansi16" :key="i" :style="{ background: c }" />
              </div>
            </div>
            <div class="card-meta">
              <div class="card-title-row">
                <span class="card-title">{{ t.label }}</span>
                <span v-if="cfg.config.theme === t.id" class="card-check">✓</span>
              </div>
              <div class="card-desc">{{ t.desc }}</div>
            </div>
          </button>
        </div>
      </section>

      <!-- ===== 终端 ===== -->
      <section class="settings-group" data-section="terminal">
        <h2 class="group-title">终端</h2>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">命令历史提示方式</div>
            <div class="setting-desc">输入命令时如何展示历史候选：列表弹窗一次列出最多 5 条并按使用频度从高到低排序；幽灵文字只在光标后叠半透明续写文本，不遮挡输出；也可选择「无提示」完全关闭候选。有提示的两种方式共用同一套选择 / 采用 / 删除键位。</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.historyHintMode">
              <option value="list">候选列表（按频度列 5 条）</option>
              <option value="ghost">幽灵文字（不遮挡）</option>
              <option value="off">无提示（关闭候选）</option>
            </select>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">双击 tab / 会话节点行为</div>
            <div class="setting-desc">双击主区 tab 标题或连接树里的会话条目时执行什么操作。重命名入口始终保留在右键菜单，不受此项影响。</div>
          </div>
          <div class="setting-control">
            <select v-model="cfg.config.tabDoubleClickAction">
              <option value="duplicate">复制开新 tab（默认）</option>
              <option value="rename">进入重命名</option>
              <option value="none">无动作</option>
            </select>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">主机子标签栏</div>
            <div class="setting-desc">默认开启：每个分屏窗格的标签栏只显示「当前主机」（该窗格活动标签所属主机）的会话；关闭后显示该窗格内的全部标签。标题栏始终按主机分组展示标签，不受此项影响。</div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" title="切换主机子标签栏">
              <input type="checkbox" v-model="cfg.config.hostSubTabs" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">回滚行数</div>
            <div class="setting-desc">每个会话保留的历史行数（1000 ~ 100000），超出后丢弃最旧的行。对已打开会话不生效，新会话才使用新值。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.scrollbackLines" type="number" min="1000" max="100000" step="1000" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">文件管理跟随终端目录</div>
            <div class="setting-desc">终端执行 cd / Set-Location 后，文件管理自动切到新目录（目录可访问才切换）。仅识别单条目录命令，不跟随脚本内部切换；WSL 的 /mnt 路径暂不支持。</div>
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
            <div class="setting-name">cd 模糊跳转</div>
            <div class="setting-desc">开启后输入 `cd action` 回车，若当前目录没有名为 action 的子目录，会按 ble.sh 模糊补全规则（前缀 → 子串 → 首字符锚定子序列 → 子序列）匹配并进入，例如 dev_action。只处理单条 cd / Set-Location 的单段相对目录名，多个候选同等匹配时不改写；关闭时终端保持原生 cd 语义。</div>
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
            <div class="setting-name">Shell 增强 (ble.sh)</div>
            <div class="setting-desc">为新建的 Git Bash 会话自动 source ble.sh，提供语法高亮、补全增强等体验。需将 blesh 放到内置资源 resources/blesh 或 ~/.local/share/blesh 等常见路径。</div>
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
            <div class="setting-name">诊断日志（黑匣子）</div>
            <div class="setting-desc">开启后才记录诊断事件（前端光标/缩放/快照 + 后端窗口缩放、终端数据流等埋点），用于排查光标错位、换屏渲染等问题；默认关闭，零开销。开启并复现问题后，在终端右键菜单「导出光标诊断日志」获取文件。</div>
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
            <div class="setting-name">复制时去掉行尾空白</div>
            <div class="setting-desc">复制选中文本时裁剪每行行尾空格，避免粘贴后带出多余空白。</div>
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
            <div class="setting-name">关闭运行中会话时确认</div>
            <div class="setting-desc">关闭仍在运行命令的终端 tab 时弹出确认，防止误关导致任务中断。</div>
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
            <div class="setting-name">root 权限预警</div>
            <div class="setting-desc">
              SSH 会话处于 root 时主界面四周显示红色光晕。可可靠识别「以 root 登录」；会话内 su -
              / sudo -i 因环境重置无法可靠感知。关闭后不探测、不注入钩子，光晕也不显示（仅影响新连接）。
            </div>
          </div>
          <div class="setting-control">
            <label class="sp-switch">
              <input type="checkbox" v-model="cfg.config.warnRoot" />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">默认 Shell</div>
            <div class="setting-desc">新建本地终端时使用的 shell，只列本机已安装项（资源管理器右键打开时同样使用）。</div>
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

      <!-- ===== 连接 ===== -->
      <section class="settings-group" data-section="connection">
        <h2 class="group-title">连接</h2>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">连接超时（秒）</div>
            <div class="setting-desc">建立 SSH 连接的最长等待时间，超时视为连接失败（初版已记录，接入 russh 待后续微调）。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.connectTimeoutSecs" type="number" min="1" max="300" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">保活间隔（秒）</div>
            <div class="setting-desc">定期发送心跳防止空闲连接被断开，0 表示禁用（初版已记录，待后续接入）。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.keepaliveSecs" type="number" min="0" max="600" />
          </div>
        </div>
      </section>

      <!-- ===== X11 转发 ===== -->
      <section class="settings-group" data-section="x11">
        <h2 class="group-title">X11 转发</h2>
        <p class="group-note">
          MyTerm 不内置 X Server（GPL，需自行下载安装：<button type="button" class="x11-text-link" @click="openVcxsrvRelease">下载 VcXsrv 21.1.16.1（noadmin）</button>）。
          填入 vcxsrv.exe 路径后即可使用 X11 转发。
        </p>

        <div class="setting-row x11-path-row">
          <div class="setting-info">
            <div class="setting-name">X Server 路径（vcxsrv.exe）</div>
            <div class="setting-desc">
              本机 VcXsrv 可执行文件的完整路径，也可点「浏览…」选择。
            </div>
          </div>
          <div class="x11-path-control">
            <input
              v-model="cfg.config.x11XserverPath"
              type="text"
              placeholder="如 C:\Program Files\VcXsrv\vcxsrv.exe"
            />
            <button type="button" class="mini-btn" @click="pickXserver">浏览…</button>
          </div>
        </div>
      </section>

      <!-- ===== 快捷键 ===== -->
      <section class="settings-group" data-section="shortcuts">
        <h2 class="group-title">快捷键</h2>
        <p class="group-note">格式为修饰键 + 主键，如 <code>Ctrl+Shift+P</code>；留空表示禁用该快捷键。</p>
        <p class="group-note">左侧 Dock 图标固定快捷键（不可配置）：<code>Alt+Shift+S</code> 会话管理、<code>Alt+Shift+F</code> 文件管理、<code>Alt+Shift+Q</code> 搜索、<code>Alt+Shift+D</code> SSH 密钥、<code>Alt+Shift+C</code> 快速命令、<code>Alt+Shift+H</code> 命令历史、<code>Alt+Shift+M</code> 资源监控、<code>Alt+Shift+V</code> 数据摆渡；「打开设置」在下方单独配置（默认 <code>Ctrl+,</code>）。</p>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">命令中心</div>
            <div class="setting-desc">呼出命令中心（搜索命令 / 主机 / 会话 / 历史命令；Ctrl+Shift+P 或点击标题栏搜索框）。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.commandPalette" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">打开设置</div>
            <div class="setting-desc">打开本设置页（默认 Ctrl+,，主键是逗号时按此处格式写）。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.openSettings" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">搜索</div>
            <div class="setting-desc">打开搜索面板并聚焦搜索框；无终端时面板显示占位提示。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.search" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">新建终端</div>
            <div class="setting-desc">在活动 pane 新建本地终端 tab。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.newTerminal" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">复制</div>
            <div class="setting-desc">复制终端选区（终端内 Ctrl+C 是中断信号，故默认 Ctrl+Shift+C）。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.copy" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">粘贴</div>
            <div class="setting-desc">粘贴剪贴板内容到终端（多行粘贴按行发送）。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.paste" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">清屏</div>
            <div class="setting-desc">向活动会话发送 Ctrl+L 清屏。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.clearScreen" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">关闭当前 tab</div>
            <div class="setting-desc">关闭终端 tab 并清理对应会话（默认 Ctrl+W、Alt+Q）。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.closeTab" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">下一个 tab</div>
            <div class="setting-desc">切换到当前 pane 的下一个终端 tab。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.nextTab" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">上一个 tab</div>
            <div class="setting-desc">切换到当前 pane 的上一个终端 tab。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.prevTab" class="key-input" type="text" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">全选</div>
            <div class="setting-desc">选中当前终端的全部回滚内容。</div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.selectAll" class="key-input" type="text" />
          </div>
        </div>
      </section>

      <!-- ===== AI 助手 ===== -->
      <section class="settings-group" data-section="ai">
        <h2 class="group-title">AI 助手（OpenAI 兼容）</h2>
        <p class="group-note">
          在终端中按唤起快捷键进入 AI 模式：当前提示符行显示机器人图标，输入内容直接发送给大模型，
          返回的命令需确认后才会写入终端。内置提示词参考 opencode 的终端助手风格。
        </p>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">接口地址</div>
            <div class="setting-desc">
              填到 <code>/v1</code> 即可，调用时会自动追加
              <code>/chat/completions</code>。例如 OpenAI：
              <code>https://api.openai.com/v1</code>；Ollama：
              <code>http://127.0.0.1:11434/v1</code>。
            </div>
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
            <div class="setting-name">模型</div>
            <div class="setting-desc">模型名需与服务端一致，如 <code>gpt-4o-mini</code>、<code>qwen2.5-coder</code>。</div>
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
            <div class="setting-name">API Key</div>
            <div class="setting-desc">
              加密保存在本机，不写入 <code>config.yaml</code>；本地无鉴权服务可留空。
            </div>
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="apiKey"
              type="password"
              autocomplete="new-password"
              spellcheck="false"
              :placeholder="keyLoaded ? '未设置（本地服务可留空）' : '读取中…'"
            />
            <button class="mini-btn" @click="saveApiKey">保存密钥</button>
          </div>
        </div>
        <div v-if="keyStatus" class="status-line">{{ keyStatus }}</div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">采样温度</div>
            <div class="setting-desc">0-2，越低越稳定；生成命令建议 0-0.3。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.ai.temperature" type="number" min="0" max="2" step="0.1" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">最大输出 token</div>
            <div class="setting-desc">0 表示不传该字段；部分本地服务要求必填。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.ai.maxTokens" type="number" min="0" max="32768" step="128" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">连接测试</div>
            <div class="setting-desc">发送一条极短请求，验证地址、密钥与模型是否可用。</div>
          </div>
          <div class="setting-control wide-control">
            <button class="mini-btn" :disabled="testing" @click="testAiConnection">
              {{ testing ? "测试中…" : "测试连接" }}
            </button>
          </div>
        </div>
        <div v-if="testStatus" class="status-line ok">{{ testStatus }}</div>
        <div v-if="testError" class="status-line error">{{ testError }}</div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">AI 模式快捷键</div>
            <div class="setting-desc">
              在终端中按下该组合键，会在当前提示符行进入 AI 模式；输入内容发给大模型而非 shell。
              返回命令后 <code>Enter</code> 执行、<code>Tab</code> 插入到命令行、<code>Esc</code> 取消。
            </div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.aiMode" class="key-input" type="text" spellcheck="false" placeholder="Alt+I" />
          </div>
        </div>
      </section>

      <!-- ===== 系统集成 ===== -->
      <section class="settings-group" data-section="system">
        <h2 class="group-title">系统集成</h2>
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">资源管理器右键菜单</div>
            <div class="setting-desc">
              在文件夹或其空白处右键显示「在此目录打开 MyTerm」；点击后在当前窗口新建终端 tab，
              并直接以该目录为起始工作目录。
            </div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" title="启用/禁用右键菜单">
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
      </section>

      <div class="sp-footer">
        <button class="reset-btn" :disabled="resetting" @click="resetAll">恢复默认设置</button>
        <span v-if="cfg.saveError" class="save-error">保存失败：{{ cfg.saveError }}</span>
        <span v-else class="save-hint">配置自动保存到 ~/.myterm/config.yaml</span>
      </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.settings-page {
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 标题行：左侧页面标题，右侧关闭按钮 */
.sp-head-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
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

.close-btn {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: var(--fg-muted);
  border-radius: 4px;
  cursor: default;
  transition: background 0.12s ease, color 0.12s ease;
}
.close-btn:hover {
  background: var(--border-strong);
  color: var(--fg);
}
.close-btn svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
}

/* 分类栏 + 内容区两列布局 */
.sp-layout {
  flex: 1;
  min-height: 0;
  display: flex;
}

/* 左侧分类栏：与右侧内容滚动联动 */
.sp-nav {
  width: 168px;
  flex: none;
  padding: 12px 8px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  border-right: 1px solid var(--border);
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
  .sp-nav {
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
