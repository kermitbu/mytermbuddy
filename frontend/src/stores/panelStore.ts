/**
 * Panel Store —— 管理固定 Dock 面板的状态
 *
 * - 维护全部固定面板（会话/文件/快速命令/搜索/历史/设置/密钥/资源监控/文件穿梭）
 * - 每个面板独立维护 dockSide（'left' | 'right'）和 active（是否独占显示）
 * - 左栏/右栏各最多显示一个面板（VSCode 独占模式）
 * - 左/右栏宽度可拖拽调整
 * - 隐藏的面板完全不渲染

 * 数据流向：
 * - 面板状态（dock 侧 / 显隐 / 宽度）前端管理，变化防抖后写入 mytermbuddy.db 的 ui_layout（下次启动读回）
 * - 会话列表/文件树等真实数据由对应 Rust event 推送

 * 性能注意：
 * - state 里没有大数组，无需 markRaw
 * - 所有状态变更都是同步 set，不涉及深层 watch
 */
import { defineStore } from "pinia";
import { ref, computed, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useConfigStore } from "./configStore";
import { usePaneStore } from "./paneStore";
import { captureForFeedback } from "../lib/feedbackShots";

export type DockSide = "left" | "right";

/** 「检查更新」结果：与后端 update::UpdateInfo（serde camelCase）字段一一对应 */
export interface UpdateInfo {
  current: string;
  latest: string;
  hasUpdate: boolean;
  /** 发布页链接（AtomGit /tags/{tag}） */
  url: string;
  /** Windows 安装包直链（后端从 Release 附件里挑选）；发布无产物时为空字符串 */
  downloadUrl: string;
  publishedAt: string;
  notes: string;
}

/** 面板 ID（固定，不允许动态增减） */
export type PanelId =
  | "sessions"
  | "file-tree"
  | "quick-commands"
  | "search"
  | "command-history"
  | "settings"
  | "feedback"
  | "ssh-keys"
  | "resource-monitor"
  | "dir-compare";

/** 单个面板的状态 */
export interface Panel {
  /** 唯一标识 */
  id: PanelId;
  /** Activity Bar 上显示的 icon（SVG，见 getPanelIconSvg） */
  icon: string;
  /** 默认 dock 边 */
  defaultSide: DockSide;
  /** 当前 dock 边（可被拖拽改变） */
  dockSide: DockSide;
  /** 是否在该栏独占显示（VSCode 模式：同栏最多一个 active） */
  active: boolean;
  /** 展示位置：sidebar=侧栏独占面板；tab=主区标签页（如设置，不可 dock） */
  openIn: "sidebar" | "tab";
}

/** 侧栏面板在布局快照里的记录（只含 sidebar 型面板；设置等主区标签页不参与） */
interface LayoutPanelRecord {
  id: PanelId;
  dockSide: DockSide;
  active: boolean;
}

/** 一份完整的界面布局快照（字段与 Rust `layout::LayoutSnapshot` 一致，存在 mytermbuddy.db 的 ui_layout 单行） */
interface LayoutSnapshot {
  activityBarSide: DockSide;
  showActivityBar: boolean;
  showLeftSidebar: boolean;
  showRightSidebar: boolean;
  leftWidth: number;
  rightWidth: number;
  panels: LayoutPanelRecord[];
}

/** Dock 图标快捷键（固定映射，按用户指定键位）。
 *  采用 Alt+Shift+字母：避开现有不带 Shift 的 Alt+字母（复制/搜索/新建/关标签）
 *  及 Ctrl+Shift+字母（命令面板/清屏等）；settings 用 Ctrl+, 与既有 openSettings 一致。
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
  "dir-compare": "Alt+Shift+E",
  feedback: "Alt+Shift+I",
};
// 注：设置面板的快捷键沿用可配置项 config.shortcuts.openSettings（默认 Alt+,），
// 走 App.vue 既有 openSettings 分支，不在此固定映射中重复绑定。

/** 固定面板的初始定义（不允许动态增减；settings 为主区标签页（openIn: "tab"），其余按 dockSide 归左右栏）。
 *  默认列归属：左栏 = 连接管理 / 文件管理 / 搜索 / SSH 密钥；右栏 = 快速命令 / 命令历史 / 资源监控。
 *  搜索面板（search）功能为搜索主窗体终端文本（VSCode 风格），已接 Rust 全缓冲区搜索。
 *  面板标题不在此定义：随界面语言变化，统一用 `t("panel.<id>.title")` 取（见 lib/i18n.ts）。 */
const INITIAL_PANELS: Panel[] = [
  { id: "sessions",         icon: "📂", defaultSide: "left",  dockSide: "left",  active: true,  openIn: "sidebar" },
  { id: "file-tree",        icon: "📁", defaultSide: "left",  dockSide: "left",  active: false, openIn: "sidebar" },
  { id: "search",           icon: "🔍", defaultSide: "left",  dockSide: "left",  active: false, openIn: "sidebar" },
  { id: "quick-commands",   icon: "⚡", defaultSide: "right", dockSide: "right", active: false, openIn: "sidebar" },
  { id: "command-history", icon: "🐚", defaultSide: "right", dockSide: "right", active: false, openIn: "sidebar" },
  { id: "resource-monitor", icon: "💻", defaultSide: "right", dockSide: "right", active: false, openIn: "sidebar" },
  { id: "dir-compare",      icon: "⇄",  defaultSide: "right", dockSide: "right", active: false, openIn: "tab" },
  { id: "ssh-keys",         icon: "🔑", defaultSide: "right", dockSide: "right", active: false, openIn: "sidebar" },
  { id: "settings",         icon: "⚙️", defaultSide: "right", dockSide: "right", active: false, openIn: "tab" },
  { id: "feedback",         icon: "💬", defaultSide: "right", dockSide: "right", active: false, openIn: "tab" },
];

export const usePanelStore = defineStore("panel", () => {
  // --- state ---

  /** 默认面板列表（ref 包裹数组，数组元素的 dockSide/active 会响应式变化） */
  const panels = ref<Panel[]>(INITIAL_PANELS.map((p) => ({ ...p })));

  /** 左栏宽度（px，可拖拽调整） */
  const leftWidth = ref<number>(280);

  /** 右栏宽度（px，可拖拽调整） */
  const rightWidth = ref<number>(320);

  /** 完全隐藏的面板 id 集合（点击 Activity Bar 已选中的 icon 可收起） */
  const hiddenIds = ref<Set<PanelId>>(new Set());

  /** 各 UI 区域显隐（布局开关 / VSCode 风格，true=显示） */
  const showActivityBar = ref(true);
  const leftSidebarVisible = ref(true);
  /** 右栏默认没有 active 面板，开关初始为关，避免标题栏按钮高亮却看不到侧栏；首次开启由 toggleRightSidebar 自动激活一个面板 */
  const rightSidebarVisible = ref(false);
  /**
   * 页面型标签（设置/反馈/文件穿梭）激活期间独占主区，两侧栏一律收起。
   * 用带守卫的 computed 拦截所有外部展开写入（标题栏按钮、Ctrl+B 系列、命令中心），
   * 避免页面期侧栏与页面并存、退出时又被旧快照覆盖。
   */
  const showLeftSidebar = computed({
    get: () => leftSidebarVisible.value,
    set: (v: boolean) => {
      if (v && isPageTab(pane.activeTabKind)) return;
      leftSidebarVisible.value = v;
    },
  });
  const showRightSidebar = computed({
    get: () => rightSidebarVisible.value,
    set: (v: boolean) => {
      if (v && isPageTab(pane.activeTabKind)) return;
      rightSidebarVisible.value = v;
    },
  });

  /**
   * Activity Bar（dock）停靠位置：left=窗口左缘（默认，与主侧栏同卡片），
   * right=窗口右缘（与辅助侧栏同卡片）。右键 dock 空白处切换；
   * 与其他侧栏布局一同持久化到 mytermbuddy.db（见下方 loadLayout / persistLayout）。
   */
  const activityBarSide = ref<DockSide>("left");

  /** 切换 Activity Bar 停靠侧（右键菜单入口） */
  const setActivityBarSide = (side: DockSide) => {
    activityBarSide.value = side;
  };

  /** 「关于 MyTermBuddy」弹窗显隐：由标题栏 logo 点击打开，弹窗在 App.vue 全局挂载一次 */
  const showAboutDialog = ref(false);

  /** 「检查更新」弹窗显隐：由标题栏应用菜单打开，弹窗在 App.vue 全局挂载一次 */
  const showUpdateDialog = ref(false);

  /**
   * 启动自动检查带回的新版本信息：后端 emit `update-available` 时写入，
   * 弹窗打开后直接使用该结果，避免再发一次同样的请求（手动打开时为空，走实时检查）。
   */
  const autoUpdateInfo = ref<UpdateInfo | null>(null);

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

  // --- getters ---

  /** 左栏当前独占显示的面板（最多 1 个；主区标签页型面板如设置不参与侧栏渲染） */
  const activeLeftPanel = computed<Panel | null>(() => {
    return (
      panels.value.find(
        (p) =>
          p.dockSide === "left" &&
          p.active &&
          p.openIn !== "tab" &&
          !hiddenIds.value.has(p.id),
      ) ?? null
    );
  });

  /** 右栏当前独占显示的面板（最多 1 个；主区标签页型面板如设置不参与侧栏渲染） */
  const activeRightPanel = computed<Panel | null>(() => {
    return (
      panels.value.find(
        (p) =>
          p.dockSide === "right" &&
          p.active &&
          p.openIn !== "tab" &&
          !hiddenIds.value.has(p.id),
      ) ?? null
    );
  });

  /** 工具函数：按 id 找面板 */
  const getPanel = (id: PanelId): Panel | undefined =>
    panels.value.find((p) => p.id === id);

  /**
   * 主区当前是否有可交互的终端内容：活动 pane 的活动 tab 是终端会话（activeSessionId），
   * 群发 / 设置等同为无单会话的视图 tab，此时搜索、快速命令等不适用。
   */
  const hasTerminalContent = computed(() => !!pane.activeSessionId);

  /** 资源监控目标：活动终端是 SSH 会话时采远端（exec 读 /proc），
   *  本地会话时采本机（Rust 端 sysinfo）。无终端（含设置 tab 激活）时为 null。 */
  const monitorTarget = computed<{ kind: "local" | "ssh"; sessionId: string } | null>(() => {
    const sid = pane.activeSessionId;
    if (!sid) return null;
    const tab = pane.collectTabs().find((t) => t.tab.sessionId === sid)?.tab;
    if (!tab) return null;
    return { kind: tab.ssh ? "ssh" : "local", sessionId: sid };
  });

  /** 设置页待跳转的分类（如启动冲突气泡的「去设置」指定 shortcuts）：
   *  由调用方先写入再 selectPanel("settings")，设置页挂载后消费并清空，避免依赖延时等待 */
  const pendingSettingsSection = ref<string | null>(null);

  /** 面板启用规则：连接管理是打开终端的入口，设置 / 反馈是主区标签页，
   *  SSH 密钥管理（生成/导入密钥）与文件穿梭也不依赖终端，因此这些面板始终可用；
   *  搜索依赖终端缓冲区、资源监控跟随活动终端；其余面板（文件管理、命令历史、
   *  快速命令）同样需要主区有终端内容。无 tab 时 Activity Bar 图标禁用，
   *  已打开的面板在最后一个会话关闭时自动收起。 */
  const ALWAYS_AVAILABLE: PanelId[] = [
    "sessions",
    "settings",
    "feedback",
    "ssh-keys",
    "dir-compare",
  ];
  const isPanelEnabled = (id: PanelId): boolean => {
    if (ALWAYS_AVAILABLE.includes(id)) return true;
    if (id === "resource-monitor") return monitorTarget.value !== null;
    return hasTerminalContent.value;
  };

  /** 页面型标签（设置 / 反馈 / 文件穿梭）：显示期间两侧栏收起，退出后恢复 */
  const isPageTab = (kind: string | undefined): boolean =>
    kind === "settings" || kind === "feedback" || kind === "dir-compare";

  /** 所有终端会话关闭时，依附主窗体的 sidebar 面板随之关闭（dock 图标此时也已禁用）：
   *  active 置空后 activeLeft/RightPanel 变 null，SidePanel 与分隔条一起消失。
   *  只看活动会话 id：群发 tab 激活时没有活动会话，同样收起这些面板。 */
  watch(
    () => pane.activeSessionId,
    (sid) => {
      if (sid) {
        // 固定会话恢复就绪后补激活启动期暂缓的面板与显隐（只补一次，不覆盖后续用户操作）
        if (pendingLayoutActivation) {
          const pending = pendingLayoutActivation;
          pendingLayoutActivation = null;
          for (const item of pending) {
            if (!isPanelEnabled(item.id)) continue;
            for (const p of panels.value) {
              if (p.dockSide === item.dockSide && p.openIn === "sidebar") {
                p.active = p.id === item.id;
              }
            }
            if (item.dockSide === "left") showLeftSidebar.value = item.visible;
            else showRightSidebar.value = item.visible;
          }
        }
        return;
      }
      // 页面型标签（设置 / 反馈）期间只是临时收起两侧栏（见下方 watch），面板 active 状态保留
      if (isPageTab(pane.activeTabKind)) return;
      for (const p of panels.value) {
        if (p.openIn === "sidebar" && p.id !== "sessions" && !isPanelEnabled(p.id)) {
          p.active = false;
        }
      }
    },
  );

  /** 启动恢复布局时因尚无终端会话而暂缓激活的面板与显隐，待会话恢复后补应用 */
  let pendingLayoutActivation: Array<{ id: PanelId; dockSide: DockSide; visible: boolean }> | null =
    null;

  /** 页面型标签显示期间的侧栏显隐快照（进入时记录、退出时恢复，无需响应式） */
  let sidebarBeforePage: { left: boolean; right: boolean } | null = null;

  /**
   * 设置 / 反馈页的显示逻辑与改造前的「设置整页」一致：主区被页面占满，两侧栏一律收起；
   * 切回终端（或关闭页面 tab）时把两侧栏恢复到进入前的显隐。
   * 页面只在主区占位，不改各面板的 active 状态，退出后侧栏内容与原来完全一致。
   */
  watch(
    () => pane.activeTabKind,
    (kind, prev) => {
      if (isPageTab(kind) && !isPageTab(prev)) {
        sidebarBeforePage = { left: showLeftSidebar.value, right: showRightSidebar.value };
        showLeftSidebar.value = false;
        showRightSidebar.value = false;
        return;
      }
      if (!isPageTab(kind) && isPageTab(prev) && sidebarBeforePage) {
        showLeftSidebar.value = sidebarBeforePage.left;
        showRightSidebar.value = sidebarBeforePage.right;
        sidebarBeforePage = null;
      }
    },
  );

  // --- actions ---

  /**
   * 点击 Activity Bar icon：切换该面板在其 dockSide 栏的 active 状态（VSCode 独占模式）。
   * - 点击设置等主区标签页型面板 → 打开/激活主区里的设置 tab（设置画面显示期间两侧栏收起）
   * - 设置画面正在显示时点侧栏面板 → 视为「退出设置画面」，先切回终端再展开侧栏
   * - 点击未 active 的 → 设为 active，展开该栏，同栏其他面板 inactive
   * - 点击已 active 且栏可见的 → 收起该栏，并取消该图标的选中（active=false），
   *   使"栏关闭"与"图标不高亮"视觉一致；再次点击同一图标重新激活并展开
   */
  const selectPanel = (id: PanelId) => {
    const target = getPanel(id);
    if (!target) return;
    // 统一拦截：图标点击、快捷键、命令中心都走这里，避免绕过禁用规则打开面板
    if (!isPanelEnabled(id)) return;

    // 主区标签页型面板（设置 / 反馈 / 文件穿梭）：打开/激活主区里对应 tab。
    // 关闭由标签栏的 × 负责，这里不 toggle，重复触发只会把已有 tab 切到前台。
    if (target.openIn === "tab") {
      if (target.id === "settings") pane.openSettingsTab();
      else if (target.id === "dir-compare") pane.openDirCompareTab();
      else if (target.id === "feedback") {
        if (pane.activeTabKind === "feedback") {
          pane.openFeedbackTab();
        } else {
          // 打开反馈页前先截取当前页面，作为默认截图带过去；已在反馈页时不重复截
          void captureForFeedback().finally(() => pane.openFeedbackTab());
        }
      }
      return;
    }

    // 页面型标签占满主区时，点侧栏面板等同改造前的「退出设置页」：同 pane 里还有别的 tab
    // 就切回去（页面 tab 保留，可从标题栏顶层标签再切回），只剩页面 tab 就直接关掉它；
    // 随后的激活逻辑再展开侧栏，避免页面与侧栏并存
    if (isPageTab(pane.activeTabKind)) {
      // 同步修正退出快照：activeTabKind 的 pre watcher 会在退出页面后异步恢复显隐，
      // 若不把用户点选的侧栏写入快照，恢复动作会覆盖本次 selectPanel 的展开结果
      if (sidebarBeforePage) {
        if (target.dockSide === "left") sidebarBeforePage.left = true;
        else sidebarBeforePage.right = true;
      }
      const paneId = pane.activePaneId;
      const rest = pane
        .collectTabs()
        .filter((x) => x.paneId === paneId && !isPageTab(x.tab.kind));
      if (paneId && rest.length) pane.activateTab(paneId, rest[rest.length - 1].tab.id);
      else pane.closeActiveTab();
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
    // 主区标签页型面板（如设置）不可 dock
    if (!target || target.openIn === "tab" || target.dockSide === newSide)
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

    // 仅当旧栏拖走后已无 active 面板才收起旧栏；若仍有面板 active，保持原侧栏可见
    const oldSideHasActive = panels.value.some(
      (p) => p.dockSide === oldSide && p.active,
    );
    if (!oldSideHasActive) {
      const oldVisible = oldSide === "left" ? showLeftSidebar : showRightSidebar;
      oldVisible.value = false;
    }
    const newVisible = newSide === "left" ? showLeftSidebar : showRightSidebar;
    newVisible.value = true;
  };

  /**
   * 根据鼠标 clientX 判定 dock 到哪一侧，作为拖拽 dock 的唯一坐标判定来源。
   * 区域划分（Activity Bar 固定 48px，停靠侧由 activityBarSide 决定）：
   * - clientX <= 停靠侧偏移 + leftWidth（左栏右边界）→ 'left'
   * - clientX >= innerWidth - 停靠侧偏移 - rightWidth（右栏左边界）→ 'right'
   * - 落在中间主区 → null（拖拽取消，不改变 dockSide）
   * Activity Bar 与侧边面板标题区共用同一判定，保证行为一致。
   */
  const dockSideFromX = (clientX: number): DockSide | null => {
    // 活动栏隐藏时不占宽度；停靠在哪一侧就从那一侧扣掉 48px，保证判定与真实布局一致
    const railW = showActivityBar.value ? 48 : 0;
    const leftBound = (activityBarSide.value === "left" ? railW : 0) + leftWidth.value;
    const rightBound =
      window.innerWidth - (activityBarSide.value === "right" ? railW : 0) - rightWidth.value;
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

  // ========== 布局持久化（mytermbuddy.db · ui_layout 单行快照） ==========
  // 启动时读回上次布局，缺失或非法值回落默认；之后任一布局变化防抖回写。
  // 与 config.yaml 的分工：这里只存纯界面布局（dock 停靠侧 / 三栏显隐 / 左右栏宽度 / 面板归属与激活），
  // 业务配置仍在 config.yaml（见 configStore）。

  /** 当前布局快照（只含 sidebar 型面板：设置等主区标签页不参与侧栏布局） */
  const layoutSnapshot = (): LayoutSnapshot => ({
    activityBarSide: activityBarSide.value,
    showActivityBar: showActivityBar.value,
    showLeftSidebar: showLeftSidebar.value,
    showRightSidebar: showRightSidebar.value,
    leftWidth: leftWidth.value,
    rightWidth: rightWidth.value,
    panels: panels.value
      .filter((p) => p.openIn === "sidebar")
      .map((p) => ({ id: p.id, dockSide: p.dockSide, active: p.active })),
  });

  /** 把保存的布局合并回内存状态：未知面板 / 非法取值一律忽略，宽度沿用 setLeftWidth/setRightWidth 的收敛 */
  const applyLayout = (saved: Partial<LayoutSnapshot>) => {
    const side = saved.activityBarSide;
    if (side === "left" || side === "right") activityBarSide.value = side;
    if (typeof saved.showActivityBar === "boolean") showActivityBar.value = saved.showActivityBar;
    if (typeof saved.showLeftSidebar === "boolean") showLeftSidebar.value = saved.showLeftSidebar;
    if (typeof saved.showRightSidebar === "boolean")
      showRightSidebar.value = saved.showRightSidebar;
    if (typeof saved.leftWidth === "number") setLeftWidth(saved.leftWidth);
    if (typeof saved.rightWidth === "number") setRightWidth(saved.rightWidth);
    for (const entry of saved.panels ?? []) {
      const panel = getPanel(entry.id);
      if (!panel || panel.openIn !== "sidebar") continue;
      if (entry.dockSide === "left" || entry.dockSide === "right") panel.dockSide = entry.dockSide;
      // 恢复时暂缓当前不可用的面板：启动瞬间还没有任何终端会话，
      // 若无条件恢复 active，会凭空出现一条空侧栏；等固定会话恢复后再补应用
      panel.active = !!entry.active && isPanelEnabled(panel.id);
      if (entry.active && !panel.active) {
        const dockSide = panel.dockSide;
        const visible =
          dockSide === "left"
            ? (saved.showLeftSidebar ?? showLeftSidebar.value)
            : (saved.showRightSidebar ?? showRightSidebar.value);
        (pendingLayoutActivation ??= []).push({ id: panel.id, dockSide, visible });
      }
    }
    // 同侧只保留一个激活面板（数据异常时按面板定义顺序保留第一个）
    for (const s of ["left", "right"] as DockSide[]) {
      const actives = panels.value.filter(
        (p) => p.openIn === "sidebar" && p.dockSide === s && p.active,
      );
      actives.slice(1).forEach((p) => (p.active = false));
    }
    // 栏展开却没有任何可显示面板 → 收起，避免恢复后留下一条空白侧栏（与 toggleRightSidebar 语义一致）
    if (!activeLeftPanel.value) showLeftSidebar.value = false;
    if (!activeRightPanel.value) showRightSidebar.value = false;
  };

  let layoutSaveTimer: number | undefined;

  /** 防抖落盘：拖拽宽度 / 连续切换面板时只写最后一次 */
  const persistLayout = () => {
    if (layoutSaveTimer !== undefined) window.clearTimeout(layoutSaveTimer);
    layoutSaveTimer = window.setTimeout(() => {
      layoutSaveTimer = undefined;
      invoke("set_ui_layout", { layout: layoutSnapshot() }).catch((err) =>
        console.warn("set_ui_layout failed:", err),
      );
    }, 300);
  };

  /**
   * 启动时读回上次布局（App.vue onMounted 调用一次），随后才开始监听变化：
   * 先应用再挂 watch，避免恢复动作本身被当成用户修改、把默认值写回库。
   */
  const loadLayout = async () => {
    try {
      const saved = await invoke<Partial<LayoutSnapshot> | null>("get_ui_layout");
      if (saved) applyLayout(saved);
    } catch (err) {
      console.warn("get_ui_layout failed, use default layout:", err);
    }
    watch(() => JSON.stringify(layoutSnapshot()), persistLayout, { flush: "post" });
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
    activityBarSide,
    showAboutDialog,
    showUpdateDialog,
    autoUpdateInfo,
    showLineNumbers,
    showTimestamps,
    pendingSettingsSection,
    // getters
    activeLeftPanel,
    activeRightPanel,
    getPanel,
    hasTerminalContent,
    monitorTarget,
    isPanelEnabled,
    // actions
    selectPanel,
    toggleRightSidebar,
    setActivityBarSide,
    dockPanel,
    dockPanelByX,
    dockSideFromX,
    setLeftWidth,
    setRightWidth,
    hidePanel,
    showPanel,
    loadLayout,
  };
});
