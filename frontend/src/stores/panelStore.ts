/**
 * Panel Store —— 管理固定 Dock 面板的状态
 *
 * - 维护全部固定面板（会话/文件/快速命令/搜索/历史/设置/密钥/资源监控/数据摆渡/主题）
 * - 每个面板独立维护 dockSide（'left' | 'right'）和 active（是否独占显示）
 * - 左栏/右栏各最多显示一个面板（VSCode 独占模式）
 * - 左/右栏宽度可拖拽调整
 * - 隐藏的面板完全不渲染

 * 数据流向：
 * - 面板状态 100% 前端管理，不 invoke Rust
 * - 会话列表/文件树等真实数据由对应 Rust event 推送

 * 性能注意：
 * - state 里没有大数组，无需 markRaw
 * - 所有状态变更都是同步 set，不涉及深层 watch
 */
import { defineStore } from "pinia";
import { ref, computed, watch } from "vue";
import { useConfigStore } from "./configStore";
import { usePaneStore } from "./paneStore";

export type DockSide = "left" | "right";

/** 面板 ID（固定 7 个，不允许动态增减） */
export type PanelId =
  | "sessions"
  | "file-tree"
  | "quick-commands"
  | "search"
  | "command-history"
  | "settings"
  | "theme"
  | "ssh-keys"
  | "resource-monitor"
  | "data-ferry"
  | "ai";

/** 单个面板的状态 */
export interface Panel {
  /** 唯一标识 */
  id: PanelId;
  /** Activity Bar 上显示的 icon（SVG，见 getPanelIconSvg） */
  icon: string;
  /** 面板标题 */
  title: string;
  /** 默认 dock 边 */
  defaultSide: DockSide;
  /** 当前 dock 边（可被拖拽改变） */
  dockSide: DockSide;
  /** 是否在该栏独占显示（VSCode 模式：同栏最多一个 active） */
  active: boolean;
  /** 展示位置：sidebar=侧栏独占面板；page=主区独立页面（如设置，不可 dock） */
  openIn: "sidebar" | "page";
}

/** Dock 图标快捷键（固定映射，按用户指定键位）。
 *  采用 Alt+Shift+字母：避开现有不带 Shift 的 Alt+字母（复制/搜索/新建/关标签）
 *  及 Ctrl+Shift+字母（命令面板/清屏等）；Alt+Shift+T 也与 Alt+T 时间戳互不干扰
 *  （时间戳 handler 要求 !shiftKey）。settings 用 Ctrl+, 与既有 openSettings 一致。
 *  固定映射而非 config 项：与布局开关（Ctrl+B 系列）一致，属导航类固定键。
 *  由 App.vue 全局捕获阶段匹配后调 selectPanel（其内统一拦截禁用规则）。 */
export const PANEL_SHORTCUTS: Partial<Record<PanelId, string>> = {
  sessions: "Alt+Shift+S",
  "file-tree": "Alt+Shift+F",
  search: "Alt+Shift+Q",
  "ssh-keys": "Alt+Shift+D",
  "quick-commands": "Alt+Shift+C",
  "command-history": "Alt+Shift+H",
  "resource-monitor": "Alt+Shift+M",
  "data-ferry": "Alt+Shift+V",
  theme: "Alt+Shift+T",
  ai: "Alt+Shift+A",
};
// 注：设置面板的快捷键沿用可配置项 config.shortcuts.openSettings（默认 Ctrl+,），
// 走 App.vue 既有 openSettings 分支，不在此固定映射中重复绑定。

/** 8 个面板的初始定义（固定，不允许动态增减；settings 为主区页面固定最底部，其余按 dockSide 归左右栏）。
 *  默认列归属：左栏 = 会话管理 / 文件管理 / 搜索 / SSH 密钥；右栏 = 快速命令 / 命令历史 / 资源监控。
 *  搜索面板（search）功能为搜索主窗体终端文本（VSCode 风格），已接 Rust 全缓冲区搜索。 */
const INITIAL_PANELS: Panel[] = [
  { id: "sessions",         icon: "📂", title: "会话管理",   defaultSide: "left",  dockSide: "left",  active: true,  openIn: "sidebar" },
  { id: "file-tree",        icon: "📁", title: "文件管理",   defaultSide: "left",  dockSide: "left",  active: false, openIn: "sidebar" },
  { id: "search",           icon: "🔍", title: "搜索",       defaultSide: "left",  dockSide: "left",  active: false, openIn: "sidebar" },
  { id: "ssh-keys",         icon: "🔑", title: "SSH 密钥",   defaultSide: "left",  dockSide: "left",  active: false, openIn: "sidebar" },
  { id: "quick-commands",   icon: "⚡", title: "快速命令",   defaultSide: "right", dockSide: "right", active: false, openIn: "sidebar" },
  { id: "command-history", icon: "🐚", title: "命令历史",   defaultSide: "right", dockSide: "right", active: false, openIn: "sidebar" },
  { id: "resource-monitor", icon: "💻", title: "资源监控",   defaultSide: "right", dockSide: "right", active: false, openIn: "sidebar" },
  { id: "data-ferry",       icon: "🚢", title: "数据摆渡",   defaultSide: "right", dockSide: "right", active: false, openIn: "sidebar" },
  { id: "ai",               icon: "🤖", title: "AI 设置",    defaultSide: "right", dockSide: "right", active: false, openIn: "page" },
  { id: "theme",            icon: "🎨", title: "主题",       defaultSide: "right", dockSide: "right", active: false, openIn: "page" },
  { id: "settings",         icon: "⚙️", title: "设置",       defaultSide: "right", dockSide: "right", active: false, openIn: "page" },
];

export const usePanelStore = defineStore("panel", () => {
  // --- state ---

  /** 7 个固定面板（ref 包裹数组，数组元素的 dockSide/active 会响应式变化） */
  const panels = ref<Panel[]>(INITIAL_PANELS.map((p) => ({ ...p })));

  /** 左栏宽度（px，可拖拽调整） */
  const leftWidth = ref<number>(280);

  /** 右栏宽度（px，可拖拽调整） */
  const rightWidth = ref<number>(320);

  /** 完全隐藏的面板 id 集合（点击 Activity Bar 已选中的 icon 可收起） */
  const hiddenIds = ref<Set<PanelId>>(new Set());

  /** 各 UI 区域显隐（布局开关 / VSCode 风格，true=显示） */
  const showActivityBar = ref(true);
  const showLeftSidebar = ref(true);
  /** 右栏默认没有 active 面板，开关初始为关，避免标题栏按钮高亮却看不到侧栏；首次开启由 toggleRightSidebar 自动激活一个面板 */
  const showRightSidebar = ref(false);

  /** 「关于 MyTerm」弹窗显隐：由标题栏 logo 点击打开，弹窗在 App.vue 全局挂载一次 */
  const showAboutDialog = ref(false);

  // 终端显示增强：行号 / 每行时间戳（统一由 config.yaml 管理，面板 store 只做只读转发）
  const cfg = useConfigStore();
  const pane = usePaneStore();
  const showLineNumbers = computed({
    get: () => cfg.config.showLineNumbers,
    set: (v: boolean) => (cfg.config.showLineNumbers = v),
  });
  const showTimestamps = computed({
    get: () => cfg.config.showTimestamps,
    set: (v: boolean) => (cfg.config.showTimestamps = v),
  });

  /** 当前打开的主区独立页面（如设置页，null=未打开）*/
  const mainPage = ref<PanelId | null>(null);

  /** 打开主区页面前的侧栏显隐快照（页面关闭时恢复，无需响应式），初值与两侧栏默认值一致 */
  let sidebarVisibleBeforePage = { left: true, right: false };

  // --- getters ---

  /** 左栏当前独占显示的面板（最多 1 个；主区页面型面板如设置不参与侧栏渲染） */
  const activeLeftPanel = computed<Panel | null>(() => {
    return (
      panels.value.find(
        (p) =>
          p.dockSide === "left" &&
          p.active &&
          p.openIn !== "page" &&
          !hiddenIds.value.has(p.id),
      ) ?? null
    );
  });

  /** 右栏当前独占显示的面板（最多 1 个；主区页面型面板如设置不参与侧栏渲染） */
  const activeRightPanel = computed<Panel | null>(() => {
    return (
      panels.value.find(
        (p) =>
          p.dockSide === "right" &&
          p.active &&
          p.openIn !== "page" &&
          !hiddenIds.value.has(p.id),
      ) ?? null
    );
  });

  /** 工具函数：按 id 找面板 */
  const getPanel = (id: PanelId): Panel | undefined =>
    panels.value.find((p) => p.id === id);

  /**
   * 主区当前是否有可交互的终端内容：存在具体会话（activeSessionId），
   * 且主区未被设置/主题整页替换（mainPage）。搜索、快速命令等以此为前提。
   */
  const hasTerminalContent = computed(
    () => !!pane.activeSessionId && mainPage.value === null,
  );

  /** 当前活动终端是 SSH 会话时返回其 sessionId，否则 null（本地终端 / 无终端 / 设置主题页）。
   *  资源监控通过 SSH exec 采集远端 /proc 数据，本地会话没有可监控的远端资源。 */
  const activeSshSessionId = computed<string | null>(() => {
    const sid = pane.activeSessionId;
    if (!sid || mainPage.value !== null) return null;
    const tab = pane.collectTabs().find((t) => t.tab.sessionId === sid)?.tab;
    return tab?.ssh ? sid : null;
  });

  /** 面板启用规则：会话管理是打开终端的入口，主题/设置是主区页面，搜索面板在无终端时
   *  也会显示「请先打开终端会话」占位，SSH 密钥管理（生成/导入密钥）也不依赖终端，
   *  因此这五者始终可用（快捷键能打开并有反馈）；资源监控仅跟随活动 SSH 会话；
   *  其余面板（文件管理、命令历史、快速命令）都需要主区有终端内容，
   *  无 tab 时 Activity Bar 图标禁用，已打开的面板在最后一个会话关闭时自动收起。 */
  const ALWAYS_AVAILABLE: PanelId[] = [
    "sessions",
    "theme",
    "settings",
    "search",
    "ssh-keys",
    "data-ferry",
    "ai",
  ];
  const isPanelEnabled = (id: PanelId): boolean => {
    if (ALWAYS_AVAILABLE.includes(id)) return true;
    if (id === "resource-monitor") return activeSshSessionId.value !== null;
    return hasTerminalContent.value;
  };

  /** 所有终端会话关闭时，依附主窗体的 sidebar 面板随之关闭（dock 图标此时也已禁用）：
   *  active 置空后 activeLeft/RightPanel 变 null，SidePanel 与分隔条一起消失。
   *  只看活动会话 id：设置/主题页仅替换主区显示，终端仍在，不因此关闭侧栏。 */
  watch(
    () => pane.activeSessionId,
    (sid) => {
      if (sid) return;
      for (const p of panels.value) {
        if (p.openIn === "sidebar" && p.id !== "sessions" && !isPanelEnabled(p.id)) {
          p.active = false;
        }
      }
    },
  );

  // --- actions ---

  /**
   * 点击 Activity Bar icon：切换该面板在其 dockSide 的 active 状态。
   * VSCode 独占模式：同 dockSide 只能有一个 active。
   * - 点击未 active 的 → 设为 active，同栏其他面板设为 inactive
   * - 点击已 active 的 → 隐藏该面板（整栏收起，后续点击重新展开）
   */
  /**
   * 点击 Activity Bar icon：切换该面板在其 dockSide 栏的 active 状态（VSCode 独占模式）。
   * - 点击设置等主区页面型面板 → 独占主区，期间收起两侧栏；再次点击退出并恢复两侧栏显隐
   * - 点击侧栏面板时若正处于设置页：先退出设置页（主区回到进入设置前的终端 tab 页、
   *   两侧栏恢复原显隐），再按下方规则切换到所点功能，避免设置页与侧栏面板并存
   * - 点击未 active 的 → 设为 active，展开该栏，同栏其他面板 inactive
   * - 点击已 active 且栏可见的 → 收起该栏，并取消该图标的选中（active=false），
   *   使"栏关闭"与"图标不高亮"视觉一致；再次点击同一图标重新激活并展开
   */
  const selectPanel = (id: PanelId) => {
    const target = getPanel(id);
    if (!target) return;
    // 统一拦截：图标点击、快捷键、命令中心都走这里，避免绕过禁用规则打开面板
    if (!isPanelEnabled(id)) return;

    // 主区页面型面板（如设置）：切换 mainPage 开合，同步图标高亮
    if (target.openIn === "page") {
      const opening = mainPage.value !== target.id;
      mainPage.value = opening ? target.id : null;
      // 主区页面互斥：同一时间只高亮一个页面型面板（设置 / 主题 / AI）
      if (opening) {
        for (const p of panels.value) {
          if (p.openIn === "page" && p.id !== target.id) p.active = false;
        }
      }
      target.active = opening;
      // 页面打开期间收起两侧栏（资源监控等主机相关页面不与设置页并存），关闭时恢复原状
      if (opening) {
        sidebarVisibleBeforePage = {
          left: showLeftSidebar.value,
          right: showRightSidebar.value,
        };
        showLeftSidebar.value = false;
        showRightSidebar.value = false;
      } else {
        showLeftSidebar.value = sidebarVisibleBeforePage.left;
        showRightSidebar.value = sidebarVisibleBeforePage.right;
      }
      return;
    }

    // 若当前正处于设置等主区页面：先退出该页面（主区还原为进入设置前的终端 tab 页，
    // 两侧栏恢复进入前的显隐），再切换到所点功能，避免设置页与侧栏面板并存
    if (mainPage.value) {
      const settingsPanel = getPanel("settings");
      if (settingsPanel) settingsPanel.active = false;
      mainPage.value = null;
      showLeftSidebar.value = sidebarVisibleBeforePage.left;
      showRightSidebar.value = sidebarVisibleBeforePage.right;
    }

    const side = target.dockSide;
    const sideVisible = side === "left" ? showLeftSidebar : showRightSidebar;

    // 已 active 且栏可见 → 收起该栏，并取消选中（避免栏关闭后图标仍高亮）
    if (target.active && sideVisible.value) {
      sideVisible.value = false;
      target.active = false;
      return;
    }

    // 否则展开该栏并独占激活该面板（同栏其他 inactive）
    sideVisible.value = true;
    if (hiddenIds.value.has(id)) hiddenIds.value.delete(id);
    for (const p of panels.value) {
      if (p.dockSide === side) p.active = p.id === id;
    }
  };

  /**
   * 切换辅助侧栏显隐（菜单「视图 → 切换辅助侧栏」/ Ctrl+Alt+B / 标题栏 ◨ 三处共用）。
   * 只翻转布尔值时若右栏没有活动面板，界面不会有任何变化；因此打开时若无活动面板，
   * 按面板定义顺序自动激活首个当前可用的右侧 sidebar 面板，让切换立刻可见。
   */
  const toggleRightSidebar = () => {
    if (showRightSidebar.value || activeRightPanel.value) {
      showRightSidebar.value = !showRightSidebar.value;
      return;
    }
    const fallback = panels.value.find(
      (p) => p.dockSide === "right" && p.openIn === "sidebar" && isPanelEnabled(p.id),
    );
    if (fallback) {
      // selectPanel 内部会展开右栏并独占激活该面板；启用规则在上方已过滤
      selectPanel(fallback.id);
    } else {
      // 无可用面板（如尚无终端会话）时只切开关，右栏因无内容仍不渲染
      showRightSidebar.value = true;
    }
  };

  /**
   * 拖拽 dock：修改面板的 dockSide。
   * 拖拽完成后，如果目标栏当前有 active 面板 → 切到被拖拽面板；
   * 如果目标栏没有 active 面板 → 被拖拽面板自动成为 active。
   */
  const dockPanel = (id: PanelId, newSide: DockSide) => {
    const target = getPanel(id);
    // 主区页面型面板（如设置）不可 dock
    if (!target || target.openIn === "page" || target.dockSide === newSide)
      return;

    const oldSide = target.dockSide;
    target.dockSide = newSide;
    target.active = false;

    // 新栏若已有 active 面板 → 让其他 inactive，被拖拽面板成为新 active（独占）
    const hasActiveInNewSide = panels.value.some(
      (p) => p.id !== id && p.dockSide === newSide && p.active,
    );
    if (hasActiveInNewSide) {
      for (const p of panels.value) {
        if (p.dockSide === newSide && p.id !== id) p.active = false;
      }
    }
    target.active = true;

    // VSCode 风格：拖走后旧栏收起（无内容），新栏展开显示被拖拽面板
    const oldVisible = oldSide === "left" ? showLeftSidebar : showRightSidebar;
    const newVisible = newSide === "left" ? showLeftSidebar : showRightSidebar;
    oldVisible.value = false;
    newVisible.value = true;
  };

  /**
   * 根据鼠标 clientX 判定 dock 到哪一侧，作为拖拽 dock 的唯一坐标判定来源。
   * 区域划分（Activity Bar 固定 48px 在最左）：
   * - clientX <= 48 + leftWidth（左栏右边界）→ 'left'
   * - clientX >= innerWidth - rightWidth（右栏左边界）→ 'right'
   * - 落在中间主区 → null（拖拽取消，不改变 dockSide）
   * Activity Bar 与侧边面板标题区共用同一判定，保证行为一致。
   */
  const dockSideFromX = (clientX: number): DockSide | null => {
    const leftBound = 48 + leftWidth.value; // Activity Bar 48px + 左栏宽
    const rightBound = window.innerWidth - rightWidth.value;
    if (clientX <= leftBound) return "left";
    if (clientX >= rightBound) return "right";
    // 落点在中部主区：按中线二分，拖到屏幕右半即停靠右侧（贴合"拖到右边"直觉，
    // 避免落在主区时整次拖拽被取消导致面板 dockSide 不变、原栏不隐藏）
    return clientX < (leftBound + rightBound) / 2 ? "left" : "right";
  };

  /**
   * 拖拽 dock 到鼠标位置对应的栏：用 dockSideFromX 判定目标侧，
   * 落点为主区则视为取消（不改变 dockSide）。判定有效且与当前侧不同才调 dockPanel。
   */
  const dockPanelByX = (id: PanelId, clientX: number) => {
    const target = dockSideFromX(clientX);
    if (target) dockPanel(id, target);
  };

  /** 设置左栏宽度（拖拽分割条时调用） */
  const setLeftWidth = (w: number) => {
    // 约束范围：180px ~ 480px
    leftWidth.value = Math.max(180, Math.min(480, w));
  };

  /** 设置右栏宽度（拖拽分割条时调用） */
  const setRightWidth = (w: number) => {
    rightWidth.value = Math.max(200, Math.min(560, w));
  };

  /** 完全隐藏面板（比 active=false 更强） */
  const hidePanel = (id: PanelId) => hiddenIds.value.add(id);

  /** 恢复隐藏面板 */
  const showPanel = (id: PanelId) => {
    hiddenIds.value.delete(id);
    selectPanel(id);
  };

  return {
    // state
    panels,
    leftWidth,
    rightWidth,
    hiddenIds,
    showActivityBar,
    showLeftSidebar,
    showRightSidebar,
    showAboutDialog,
    showLineNumbers,
    showTimestamps,
    mainPage,
    // getters
    activeLeftPanel,
    activeRightPanel,
    getPanel,
    hasTerminalContent,
    activeSshSessionId,
    isPanelEnabled,
    // actions
    selectPanel,
    toggleRightSidebar,
    dockPanel,
    dockPanelByX,
    dockSideFromX,
    setLeftWidth,
    setRightWidth,
    hidePanel,
    showPanel,
  };
});
