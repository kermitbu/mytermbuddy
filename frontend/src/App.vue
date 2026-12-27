<script setup lang="ts">
/**
 * App.vue —— 全局布局容器
 *
 * 应用外壳与全局联动：
 * - Activity Bar（7 个 icon，固定 48px，可停靠窗口左/右）
 * - 左栏（独占模式，显示 activeLeftPanel，宽度可拖拽）
 * - 中间主区（Pane 树 + TerminalCanvas）
 * - 右栏（独占模式，显示 activeRightPanel，宽度可拖拽）
 * - 两个 SplitBar（可拖拽调整左/右栏宽度）
 * - Activity Bar icon 可拖拽 dock 到另一栏（改变 panel.dockSide）
 * - 侧边面板标题区也可拖拽 dock 到另一栏
 * - 拖拽 dock 时目标栏显示蓝色高亮提示（dock-drag-move 事件驱动）
 * - SplitBar 可拖拽调整左/右栏宽度
 * - 布局为 Vue DOM；业务数据通过 invoke / event 与各 store 联动
 *
 * 性能注意（CODING_STANDARD 1.4/1.7/1.8 节）：
 * - 终端 Canvas 的 `contain: paint layout; will-change: transform;`（禁用 `will-change: contents`，非标准）在 TerminalCanvas.vue 内
 * - 主区布局用 `contain: layout paint style;` 隔离重排/重绘（见下方 .app-layout）
 * - 所有响应式状态变更都是同步 set，没有深层 watch
 * - v-show 而不是 v-if 控制左/右栏显示（避免 DOM 销毁重建开销）
 */
import { ref, computed, onMounted, onUnmounted, defineAsyncComponent } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { usePanelStore, PANEL_SHORTCUTS, type DockSide, type UpdateInfo } from "./stores/panelStore";
import { usePaneStore } from "./stores/paneStore";
import { useSessionStore } from "./stores/sessionStore";
import ActivityBar from "./components/ActivityBar.vue";
import SidePanel from "./components/SidePanel.vue";
import SplitBar from "./components/SplitBar.vue";
import MainArea from "./components/MainArea.vue";
import TitleBar from "./components/TitleBar.vue";
import NewHostDialog from "./components/NewHostDialog.vue";
import AboutDialog from "./components/AboutDialog.vue";
import QuickCommandArgsDialog from "./components/QuickCommandArgsDialog.vue";
import UpdateDialog from "./components/UpdateDialog.vue";
import X11MissingDialog from "./components/X11MissingDialog.vue";
import RootWarningOverlay from "./components/RootWarningOverlay.vue";
import ShortcutConflictToast from "./components/ShortcutConflictToast.vue";
import GitAiToast from "./components/GitAiToast.vue";
import StatusBar from "./components/StatusBar.vue";
import CommandCenter from "./components/CommandCenter.vue";
import { getPanelIconSvg } from "./components/icons";
import { useQuickCommandStore } from "./stores/quickCommandStore";
import { useConfigStore } from "./stores/configStore";
import { usePinnedStore } from "./stores/pinnedStore";
import { useDirCompareStore } from "./stores/dirCompareStore";
import { useAiStore } from "./stores/aiStore";
import { requestPanelFocus } from "./lib/panelFocus";
import { t } from "./lib/i18n";

// 群发栏 / 群发目标弹窗只在 v-if 为真时渲染，首屏不加载。
// 命令中心（Ctrl+Shift+P 浮层）与添加主机弹窗保持同步：前者在自身 onMounted 注册全局快捷键，
// 后者无条件挂载且靠 watch 预填表单，异步化会破坏启动期语义（收益也有限）。
const BroadcastBar = defineAsyncComponent(() => import("./components/BroadcastBar.vue"));
const BroadcastTargetDialog = defineAsyncComponent(() =>
  import("./components/BroadcastTargetDialog.vue"),
);
const store = usePanelStore();
const pane = usePaneStore();
const session = useSessionStore();
const cfg = useConfigStore();
const dirCompare = useDirCompareStore();
const ai = useAiStore();

// 启动后检测本机可用 shell，在「连接管理」生成「本地环境」子分组；
// 并订阅后端「会话结束」事件（本地 shell 退出 / SSH 断连 / 连接失败）：按 sessionId
// 关闭对应 tab——后端此时已清理注册表，前端保留 tab 只会得到无法输入、无法滚动的死视图。
/** 启动耗时埋点：dev 控制台可见（[boot] 前缀），用于定位前端初始化到首帧的耗时 */
const bootT0 = performance.now();
const bootMark = (label: string) => {
  console.debug(`[boot] ${label} +${Math.round(performance.now() - bootT0)}ms`);
};
// 双 rAF 后再记录：第一帧真正上屏的时刻（受布局与字体影响）
requestAnimationFrame(() => requestAnimationFrame(() => bootMark("first-paint")));

onMounted(async () => {
  bootMark("mounted");
  // 启动占位：没有任何会话时先开一个「欢迎」标签（类浏览器新标签页）；
  // 固定会话随后恢复时，新会话 tab 会顶替它，因此有固定会话的启动不会看到欢迎页
  pane.ensureWelcomeTab();
  // 读回上次保存的界面布局（dock 停靠侧 / 侧栏显隐与宽度 / 面板归属），异步进行：
  // 读失败或首次启动时保持默认布局，不阻塞下面的启动流程。
  void store.loadLayout();
  // 启动优化：这些初始化互不依赖，全部并行发出，避免一串 IPC 串行累加成启动瀑布。
  // 事件订阅也立刻登记（原先排在多个 await 之后，早到的事件会漏收）。
  const openDir = (dir: string) => {
    if (dir) pane.openDirectoryTab(dir);
  };
  const listeners = Promise.all([
    listen<string>("session-ended", (e) => {
      const hit = pane.collectTabs().find((x) => x.tab.sessionId === e.payload);
      // 找不到 = 用户已手动关过该 tab（幂等）；bc_ 群发会话无 tab，同样安全跳过。
      // SSH 会话结束（远程主动断线 / 连接失败）：tab 保留进入断开态、连接列表不清除，
      // 重新激活该 tab 时自动按原参数重连（TerminalCanvas watch active 触发 rebindSession）；
      // 本地 shell 退出（用户 exit）维持原行为：关 tab（clearPin=false 不清固定快照）。
      if (hit?.tab.ssh) pane.markSessionDisconnected(e.payload);
      else if (hit) pane.closeTab(hit.paneId, hit.tab.id, false);
    }).catch((err) => console.error("session-ended listen failed:", err)),
    listen<string>("open-directory", (e) => openDir(e.payload)).catch((err) =>
      console.error("open-directory listen failed:", err),
    ),
    // 启动后后端旁路检查更新：发现新版本时带数据直接打开弹窗（弹窗复用该结果，不再重复请求）
    listen<UpdateInfo>("update-available", (e) => {
      if (!e.payload?.hasUpdate) return;
      store.autoUpdateInfo = e.payload;
      store.showUpdateDialog = true;
    }).catch((err) => console.error("update-available listen failed:", err)),
    // SSH 连接失败原因：先落到 tab 上（断开遮罩展示），随后到的事件 session-ended 再把 tab 置为断开态
    listen<{ session_id: string; message: string }>("ssh-connect-error", (e) => {
      pane.setSshError(e.payload.session_id, e.payload.message);
    }).catch((err) => console.error("ssh-connect-error listen failed:", err)),
  ]);

  // 启动只读主机/会话数据（host_list + list_sessions）；命令历史按需加载，
  // 由首个终端 / 历史面板 / 首次补全触发，启动期不再拉 500 条历史 + 5000 条高频集。
  // 主机列表就绪后恢复「已固定的连接」：逐条重开 tab、还原名字并 cd 进保存的目录。
  // 放在同步完成之后：恢复要按 hostId 查主机配置，列表没就绪查不到；此时快照原样保留不丢。
  // 会话断线 emit 的 session-ended 走 closeTab(clearPin=false)，只关 tab 不删快照。
  const sessionStore = useSessionStore();
  const pinned = usePinnedStore();
  // 复用同一个同步 Promise：冷启动目录与固定恢复都依赖主机列表就绪，
  // 且 initSessionSync 内部会注册 session-list 监听，不能重复调用。
  const sessionReady = sessionStore.initSessionSync();
  void sessionReady.then(async () => {
    await pinned.load();
    pinned.restore();
    bootMark("pins-restored");
  });

  // config 含默认 shell + 主机列表（localShells）：资源管理器「用 MyTermBuddy 打开」据此建 tab。
  // 冷启动目录必须等两者就绪后再处理：否则 resolveDefaultShell 在 localShells 为空时
  // 回退到硬编码 powershell，若本机未安装该 shell 会 spawn 失败，表现为「开了 tab 但没进目录」。
  // take_open_directory 放在 initSessionSync 之后的同一异步块，保证 shell 列表已就绪。
  await cfg.load();
  bootMark("config");
  await listeners;
  bootMark("listeners");
  let coldStartDir: string | null = null;
  try {
    coldStartDir = await invoke<string | null>("take_open_directory");
  } catch (err) {
    console.warn("take_open_directory failed:", err);
  }
  if (coldStartDir) {
    // 等本机 shell 主机就绪（复用上面已启动的同步 Promise，不重复注册监听）
    await sessionReady;
    openDir(coldStartDir);
  }
});

// 文件穿梭的穿梭进度/冲突/完成由后端 dir-compare-transfer-* 事件推送，按 transferId 过滤。
onMounted(() => {
  dirCompare.bindEvents();
  // AI 流式增量：全局只订阅一次，事件按请求 id 过滤（见 aiStore.bindStream）
  void ai.bindStream();
});
onUnmounted(() => {
  dirCompare.unbindEvents();
  ai.unbindStream();
});

// 快速命令全局快捷键触发（store 内匹配 → 命中即发送真实命令 + 广播事件给面板提示；Phase 9 收编统一快捷键管理）
useQuickCommandStore().bindShortcutTrigger();

// ===== 全局快捷键（搜索 / 新建终端）=====
import { comboMatches, isTypingTarget } from "./lib/shortcuts";

/** 确保搜索面板打开（selectPanel 是 toggle，已打开时调用会把它关掉） */
const openSearchPanel = () => {
  const p = store.getPanel("search");
  const sideVisible =
    p?.dockSide === "left" ? store.showLeftSidebar : store.showRightSidebar;
  if (!p?.active || !sideVisible) store.selectPanel("search");
  // 搜索面板是异步组件：selectPanel 只改 store，组件要等 chunk 挂载后才存在。
  // requestPanelFocus 同时留一条 pending 请求供 onMounted 消费，避免焦点丢失。
  requestPanelFocus("search");
};

/** 全局快捷键：捕获阶段先于终端 keydown，命中即阻止事件继续下传 */
const onGlobalShortcut = (e: KeyboardEvent) => {
  // F5：WebView2（Chromium）默认把 F5 当「刷新页面」。桌面终端应用没有刷新网页语义，
  // 且刷新会清空前端 pane/tab 状态、让后端会话变成孤儿（列表有数字却无具体终端）。
  // 放在 isTypingTarget 之前，保证任何焦点下都不刷新；只 preventDefault 不 stopPropagation，
  // 让终端聚焦时 F5 仍能被 TerminalCanvas 作为功能键转发给 shell。
  if (e.key === "F5") {
    e.preventDefault();
    return;
  }
  // 输入框（含标题栏命令中心）里不抢全局快捷键；终端 IME 例外见 isTypingTarget
  if (isTypingTarget(e.target)) return;
  if (comboMatches(e, cfg.config.shortcuts.closeTab)) {
    e.preventDefault();
    e.stopPropagation();
    pane.closeActiveTab();
    return;
  }
  // 主标签（标题栏主机标签页）与子标签（当前主机的会话标签）各占一组键位，
  // 默认 Ctrl+Tab / Ctrl+Shift+Tab 切主标签，Ctrl+Right / Ctrl+Left 切子标签。
  if (comboMatches(e, cfg.config.shortcuts.nextMainTab)) {
    e.preventDefault();
    e.stopPropagation();
    pane.nextMainTab();
    return;
  }
  if (comboMatches(e, cfg.config.shortcuts.prevMainTab)) {
    e.preventDefault();
    e.stopPropagation();
    pane.prevMainTab();
    return;
  }
  if (comboMatches(e, cfg.config.shortcuts.nextTab)) {
    e.preventDefault();
    e.stopPropagation();
    pane.nextTab();
    return;
  }
  if (comboMatches(e, cfg.config.shortcuts.prevTab)) {
    e.preventDefault();
    e.stopPropagation();
    pane.prevTab();
    return;
  }
  if (comboMatches(e, cfg.config.shortcuts.openSettings)) {
    e.preventDefault();
    e.stopPropagation();
    store.selectPanel("settings");
    return;
  }
  // AI 模式：在当前终端提示符行进入 / 退出 AI 辅助（终端 IME 不在 isTypingTarget 内，
  // 所以此处能先于终端拿到按键；AI 输入框自身也会处理 Esc / 再次触发）
  if (comboMatches(e, cfg.config.shortcuts.aiMode)) {
    // 设置/反馈标签页占用了主区（没有活动终端），此时不进入 AI 模式
    if (pane.activeTabKind === "settings" || pane.activeTabKind === "feedback") return;
    e.preventDefault();
    e.stopPropagation();
    ai.toggle(pane.activeSessionId ?? undefined);
    return;
  }
  if (comboMatches(e, cfg.config.shortcuts.search)) {
    e.preventDefault();
    e.stopPropagation();
    openSearchPanel();
    return;
  }
  if (comboMatches(e, cfg.config.shortcuts.newTerminal)) {
    e.preventDefault();
    e.stopPropagation();
    pane.newTerminalSmart();
    return;
  }
  // Dock 图标快捷键（Alt+Shift+字母）：按固定映射切换对应面板。
  // selectPanel 内部已统一拦截禁用规则（无终端 / 页面型），快捷键与点击行为一致。
  // 设置面板不在此列：其快捷键走上方可配置的 openSettings（默认 Ctrl+,）。
  for (const panel of store.panels) {
    const combo = PANEL_SHORTCUTS[panel.id];
    if (combo && comboMatches(e, combo)) {
      e.preventDefault();
      e.stopPropagation();
      store.selectPanel(panel.id);
      return;
    }
  }
  // 仅 Alt 修饰的组合（避开 Alt+Shift 的 Dock 面板，那些已在上方先匹配）。
  // 注：Alt+L 已不再在此占用——改为终端 / 命令中心的「采用候选 / 执行选中项」快捷键，
  // 让历史提示的 Alt+L 选择语义不再被行号切换抢走（见 KEYMAP 面板内导航章节）。
  if (e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey) {
    // Alt+F1 一键切换三栏（活动栏 Dock + 左右侧栏）：
    // 任一栏可见 → 全部隐藏；三栏全隐藏 → 全部恢复。用 e.code 判定物理键位，
    // 避免不同键盘布局下 e.key 变形；只拦截带 Alt 的组合，裸 F1 仍交给 shell。
    if (e.code === "F1") {
      e.preventDefault();
      e.stopPropagation();
      const anyVisible =
        store.showActivityBar || store.showLeftSidebar || store.showRightSidebar;
      store.showActivityBar = !anyVisible;
      store.showLeftSidebar = !anyVisible;
      store.showRightSidebar = !anyVisible;
      return;
    }
    // Alt+T 切换时间戳
    if (e.code === "KeyT") {
      e.preventDefault();
      e.stopPropagation();
      cfg.config.showTimestamps = !cfg.config.showTimestamps;
      return;
    }
  }
};

onMounted(() => window.addEventListener("keydown", onGlobalShortcut, true));
onUnmounted(() => window.removeEventListener("keydown", onGlobalShortcut, true));

/**
 * 全局屏蔽 WebView 默认右键菜单（即「刷新 / 另存为 / 检查元素」等网页菜单）。
 * 例外：
 * - 终端画布自带自绘菜单：其 contextmenu 处理已 preventDefault，这里不再干预；
 * - 输入框 / 文本域 / 可编辑区保留原生编辑菜单（剪切、复制、粘贴），贴合桌面应用习惯。
 */
const onGlobalContextMenu = (e: MouseEvent) => {
  if (e.defaultPrevented) return;
  const target = e.target as HTMLElement | null;
  // 终端透明的 IME 承载层本质属于终端，不保留浏览器菜单
  const editable = target?.closest("input, textarea, [contenteditable='true']");
  if (editable && !editable.closest(".term-ime")) return;
  e.preventDefault();
};

onMounted(() => window.addEventListener("contextmenu", onGlobalContextMenu));
onUnmounted(() => window.removeEventListener("contextmenu", onGlobalContextMenu));

// ========== 分割条拖拽 ==========

type SplitterSide = "left" | "right";

const activeSplitter = ref<SplitterSide | null>(null);
let splitterStartX = 0;
let splitterStartWidth = 0;

/** 分割条拖拽锁定的 pointerId：多指针环境下只响应起始指针 */
let activeSplitterPointerId: number | null = null;

/** 分割条 pointerdown —— 开始拖拽（仅主键） */
const onSplitterPointerDown = (side: SplitterSide, e: PointerEvent) => {
  if (e.button !== 0) return;
  activeSplitter.value = side;
  activeSplitterPointerId = e.pointerId;
  splitterStartX = e.clientX;
  splitterStartWidth =
    side === "left" ? store.leftWidth : store.rightWidth;
  (e.target as HTMLElement).setPointerCapture(e.pointerId);
  document.body.style.cursor = "col-resize";
  document.body.style.userSelect = "none";
  e.preventDefault();
};

/** 全局 pointermove —— 仅起始指针拖拽中更新宽度 */
const onGlobalPointerMove = (e: PointerEvent) => {
  if (activeSplitter.value && e.pointerId === activeSplitterPointerId) {
    const delta = e.clientX - splitterStartX;
    const newWidth =
      activeSplitter.value === "left"
        ? splitterStartWidth + delta
        : splitterStartWidth - delta;
    if (activeSplitter.value === "left") {
      store.setLeftWidth(newWidth);
    } else {
      store.setRightWidth(newWidth);
    }
  }
};

/** 全局 pointerup —— 分割条拖拽结束；顺带清 dock 高亮（拖拽 dock 意外结束也清） */
const onGlobalPointerUp = (e: PointerEvent) => {
  if (activeSplitter.value && e.pointerId === activeSplitterPointerId) {
    activeSplitter.value = null;
    activeSplitterPointerId = null;
    document.body.style.cursor = "";
    document.body.style.userSelect = "";
  }
  dockHint.value = null;
  draggingGhost.value = null;
};

// ========== 拖拽 dock 高亮 + ghost 预览 ==========

/** 拖拽 dock 时目标栏高亮提示（'left' | 'right' | null），由 SidePanel/ActivityBar 广播驱动 */
const dockHint = ref<DockSide | null>(null);

/**
 * 拖拽中跟随鼠标的 ghost 预览。dock-drag-start 时记录被拖拽面板与初始指针位置，
 * dock-drag-move 时更新坐标，dock-drag-end 时清空。模板用它渲染一个 fixed 预览元素。
 */
const draggingGhost = ref<{ panelId: string; x: number; y: number } | null>(null);
const ghostPanel = computed(() =>
  store.panels.find((p) => p.id === draggingGhost.value?.panelId) ?? null,
);

// ========== 左侧工作区卡片（Modern UI） ==========
// 活动栏与主侧栏合并为同一张圆角卡片，共用同一层表面；仅在两栏之间保留 1px 接缝。
// 卡片与标题栏、主区之间的间隔由外边距和分割条留白体现。
// 计算为普通 computed，避免在模板里重复写两段相同的可见性条件。
const leftSidebarVisible = computed(
  () => !!store.activeLeftPanel && store.showLeftSidebar,
);
/** 活动栏停靠侧：left=窗口左缘（与主侧栏同卡片，默认）；right=窗口右缘（与辅助侧栏同卡片） */
const activityBarOnLeft = computed(() => store.activityBarSide === "left");
const showLeftCluster = computed(
  () => (store.showActivityBar && activityBarOnLeft.value) || leftSidebarVisible.value,
);
const rightSidebarVisible = computed(
  () => !!store.activeRightPanel && store.showRightSidebar,
);
/** 右侧卡片：辅助侧栏，或停靠在右侧的活动栏；两者同时存在时共处一张卡片（活动栏在最右） */
const showRightCluster = computed(
  () => rightSidebarVisible.value || (store.showActivityBar && !activityBarOnLeft.value),
);

/** 左侧分割条 pointerdown：只有主侧栏可见时才允许拖拽调宽；仅活动栏时该区域只作留白 */
const onLeftSplitterPointerDown = (e: PointerEvent) => {
  if (!leftSidebarVisible.value) return;
  onSplitterPointerDown("left", e);
};

/** 拖拽起点：记录被拖拽面板 + 初始指针位置，立即出现 ghost 预览 */
const onDockDragStart = (e: Event) => {
  const detail = (e as CustomEvent<{ x: number; y: number; panelId: string }>).detail;
  draggingGhost.value = { panelId: detail.panelId, x: detail.x, y: detail.y };
};

/** 拖拽中：根据鼠标 x 判定高亮目标栏，并同步 ghost 位置 */
const onDockDragMove = (e: Event) => {
  const detail = (e as CustomEvent<{ x: number; y: number; panelId: string }>).detail;
  dockHint.value = store.dockSideFromX(detail.x);
  if (draggingGhost.value) {
    draggingGhost.value.x = detail.x;
    draggingGhost.value.y = detail.y;
  }
};

/** 拖拽结束：清高亮 + 清 ghost */
const onDockDragEnd = () => {
  dockHint.value = null;
  draggingGhost.value = null;
};

// 注册全局 pointer 事件（监听整个 body，保证拖拽不丢事件）
if (typeof window !== "undefined") {
  window.addEventListener("pointermove", onGlobalPointerMove);
  window.addEventListener("pointerup", onGlobalPointerUp);
  window.addEventListener("pointercancel", onGlobalPointerUp);
  window.addEventListener("dock-drag-move", onDockDragMove as EventListener);
  window.addEventListener("dock-drag-end", onDockDragEnd as EventListener);
  window.addEventListener("dock-drag-cancel", onDockDragEnd as EventListener);
  window.addEventListener("dock-drag-start", onDockDragStart as EventListener);
}

onUnmounted(() => {
  window.removeEventListener("pointermove", onGlobalPointerMove);
  window.removeEventListener("pointerup", onGlobalPointerUp);
  window.removeEventListener("pointercancel", onGlobalPointerUp);
  window.removeEventListener("dock-drag-move", onDockDragMove as EventListener);
  window.removeEventListener("dock-drag-end", onDockDragEnd as EventListener);
  window.removeEventListener("dock-drag-cancel", onDockDragEnd as EventListener);
  window.removeEventListener("dock-drag-start", onDockDragStart as EventListener);
});
</script>

<template>
  <div id="root">
    <div class="app-layout">
      <!-- 顶部自定义标题栏（VSCode 风格，需 tauri.conf decorations=false） -->
      <TitleBar />

      <!-- 主体外框：顶边由标题栏底部横线充当，左右下三边贴住窗口边缘，
           把工作区与状态栏一起包成一个大矩形。 -->
      <div class="window-frame">
        <!-- 工作区：左侧卡片（活动栏 + 左栏）+ 主区 + 右栏（活动栏可停靠到右卡片的右边缘） -->
        <div class="workbench">
          <!-- 活动栏与主侧栏同属一张圆角卡片：外圈一条边框，两栏之间仅 1px 接缝。
               任一栏可见时卡片存在；两栏都隐藏时整卡消失，主区占满剩余空间。
               活动栏停靠在右时本卡片只含主侧栏（见 App.vue 的 activityBarOnLeft）。 -->
          <div
            v-show="showLeftCluster"
            class="left-cluster"
            :class="{ 'dock-hint': dockHint === 'left' }"
          >
            <ActivityBar v-if="activityBarOnLeft" v-show="store.showActivityBar" />
            <span
              v-if="activityBarOnLeft && store.showActivityBar && leftSidebarVisible"
              class="dock-seam"
            />
            <SidePanel
              v-show="leftSidebarVisible"
              dock-side="left"
              embedded
              :style="{ width: `${store.leftWidth}px` }"
            />
          </div>
          <!-- 左分割条同时承担卡片与主区之间的留白；仅活动栏可见时保留留白但不可拖拽 -->
          <div
            v-if="showLeftCluster"
            class="splitter-zone"
            :class="{ 'is-static': !leftSidebarVisible }"
            @pointerdown="onLeftSplitterPointerDown"
          >
            <SplitBar />
          </div>

          <!-- 中间主区：纵向容器（主区 + 底部群发栏），与活动栏/侧栏同列 -->
          <!-- 等 config 加载完成再挂主区：否则终端会先用默认字号/行号设置挂载、创建 PTY，
               config 到达后触发 fitCanvas → resize_session，启动期多一次 SIGWINCH
               （Git Bash 会在提示符/输出中途重排，表现为偶发丢行、空行错位）。 -->
          <div
            class="main-wrap"
            :class="{ 'flush-left': !showLeftCluster, 'flush-right': !showRightCluster }"
          >
            <MainArea v-if="cfg.loaded" />
            <BroadcastBar v-if="session.broadcastTargetCount > 0 && pane.activeTabIsBroadcast" />
          </div>

          <!-- 右分割条 + 右栏：与左侧卡片同款圆角浮层，右侧/底部留白，分割条即两卡之间的间隙 -->
          <div
            v-if="rightSidebarVisible"
            class="splitter-zone"
            @pointerdown="onSplitterPointerDown('right', $event)"
          >
            <SplitBar />
          </div>
          <!-- 仅活动栏停靠在右时：与左侧「仅活动栏」一致，分割条只作留白、不可拖拽 -->
          <div v-else-if="showRightCluster" class="splitter-zone is-static">
            <SplitBar />
          </div>
          <div
            v-show="showRightCluster"
            class="right-cluster"
            :class="{ 'dock-hint': dockHint === 'right' }"
          >
            <SidePanel
              v-show="rightSidebarVisible"
              dock-side="right"
              embedded
              :style="{ width: `${store.rightWidth}px` }"
            />
            <!-- 活动栏停靠在右时排在辅助侧栏右侧（窗口最右缘），与左卡片的「活动栏 | 侧栏」镜像 -->
            <span
              v-if="!activityBarOnLeft && rightSidebarVisible && store.showActivityBar"
              class="dock-seam"
            />
            <ActivityBar v-if="!activityBarOnLeft" v-show="store.showActivityBar" />
          </div>

          <!-- 拖拽 dock 时跟随鼠标的预览（pointer-events:none，不拦截指针事件） -->
          <div
            v-if="draggingGhost"
            class="drag-ghost"
            :style="{ left: draggingGhost?.x + 'px', top: draggingGhost?.y + 'px' }"
          >
            <span class="ghost-icon" v-html="ghostPanel ? getPanelIconSvg(ghostPanel.id) : ''" />
            <span class="ghost-title">{{ ghostPanel ? t(`panel.${ghostPanel.id}.title`) : "" }}</span>
          </div>
        </div>

        <!-- 底部状态栏（编码 / 语言 / 活动会话 / 连接信息） -->
        <StatusBar />
      </div>
    </div>
  </div>
  <!-- 群发目标选择弹窗（全局挂载，由顶部「会话」菜单触发，挂载点无关，内部 Teleport 到 body） -->
  <BroadcastTargetDialog v-if="session.showBroadcastDialog" @close="session.showBroadcastDialog = false" />
  <!-- 添加/编辑主机弹窗（全局挂载，独立于侧栏显隐；标题栏与侧栏按钮共用） -->
  <NewHostDialog />
  <!-- 命令中心：Ctrl+Shift+P / 点击状态栏提示时以浮层出现（Teleport 到 body） -->
  <CommandCenter />
  <!-- 关于弹窗（帮助菜单触发，全局挂载一次，显隐由 store.showAboutDialog 控制） -->
  <AboutDialog />
  <!-- 检查更新弹窗（应用菜单触发，全局挂载一次，显隐由 store.showUpdateDialog 控制） -->
  <UpdateDialog />
  <!-- 快速命令参数填写弹窗（▶ / 全局快捷键命中 {{参数}} 时由 quickCommandStore 状态驱动） -->
  <QuickCommandArgsDialog />
  <!-- X11 转发缺少本机 X Server 时的安装指引（全局挂载，监听后端 x11-server-missing 事件） -->
  <X11MissingDialog />
  <!-- root 权限预警：当前活动 SSH 会话为 root 时显示静态红色光晕（全局挂载，事件驱动） -->
  <RootWarningOverlay />
  <!-- 启动时的快捷键冲突气泡（右下角；配置加载后检查一次，改键即时反馈在设置页） -->
  <ShortcutConflictToast />
  <!-- git commit 时的 AI 辅助气泡（右下角；拦截回车后由 gitAiStore 控制） -->
  <GitAiToast />
</template>

<style>
/* 全局样式 */
* {
  box-sizing: border-box;
  margin: 0;
  padding: 0;
}

html, body, #app, #root {
  width: 100%;
  height: 100%;
  overflow: hidden;
  background: var(--bg-base);
  color: var(--fg);
  font-family: var(--nerd-font);
  font-size: var(--ui-font-size);
  -webkit-font-smoothing: antialiased;
}

/* 表单控件的 UA 样式默认使用系统字体、不继承父级：显式继承，保证设置页输入框 / 下拉框、
   菜单栏按钮、弹窗控件等与全局一样使用 AdwaitaMono Nerd Font */
button, input, select, textarea, optgroup, option {
  font-family: inherit;
}
</style>

<style scoped>
.app-layout {
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 100%;
  overflow: hidden;
  /* CODING_STANDARD 9.8: CSS containment — 告诉浏览器整个 app 是独立布局单元 */
  contain: layout paint style;
}

/* 主体外框：完整的一圈边框（四边 + 四角圆角），把工作区与状态栏包成一张大圆角面板。
   顶边即标签下方那条横线，颜色取 --bg-base（选中标签填充色），与选中标签连成一体。 */
.window-frame {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border: 2px solid var(--bg-base);
  border-radius: 8px;
}

.workbench {
  flex: 1;
  display: flex;
  width: 100%;
  min-height: 0;
  overflow: hidden;
  /* 卡片之间的间隙直接露出标题栏底色：左右侧栏与主区之间形成一条与标题栏同色的
     分隔带，视觉上把三块内容分成浮在窗口底色上的独立卡片 */
  background: var(--tabbar-bg, var(--accent-soft));
}

/* 左侧工作区卡片：活动栏 + 主侧栏合并为一个圆角表面。
   不在此处使用 backdrop-filter / transform / contain：它们会把 position: fixed 的
   右键菜单变成该容器的定位子元素并被 overflow:hidden 裁掉（SessionPanel 等面板的
   固定菜单需要相对视口定位）。 */
.left-cluster {
  display: flex;
  flex-direction: row;
  flex-shrink: 0;
  min-width: 0;
  /* 顶部 2px 留白：与标题栏底部 2px 分隔线之间保留一丝间隙，三块卡片从同一基线开始 */
  margin: 2px 0 4px 4px;
  background: var(--bg-base);
  border-radius: 8px;
  overflow: hidden;
}

/* 右侧辅助侧栏卡片：与左侧卡片同一套表面与圆角，右侧/底部留白 */
.right-cluster {
  display: flex;
  flex-direction: row;
  flex-shrink: 0;
  min-width: 0;
  margin: 2px 4px 4px 0;
  background: var(--bg-base);
  border-radius: 8px;
  overflow: hidden;
}

/* 活动栏与主侧栏之间的接缝：两栏合并成一张卡片后，只保留这条 1px 内部分隔线 */
.dock-seam {
  flex-shrink: 0;
  width: 1px;
  background: var(--border);
}

/* 拖拽 dock 时整张侧栏卡片高亮：SidePanel 自身的 box-shadow 会被卡片圆角裁掉，
   因此高亮改由卡片外层承担（外阴影不受自身 overflow 影响） */
.left-cluster.dock-hint,
.right-cluster.dock-hint {
  box-shadow: 0 0 0 2px var(--accent);
}

/* 主区纵向容器：主区 + 底部群发栏（在 row 布局的工作区里作为单列子项）。
   与左右侧栏一样是一张圆角卡片：四角圆角 + 顶部 2px / 底部 4px 留白；
   左右两侧的留白由分割条（有侧栏时）或自身外边距（无侧栏时）补上。 */
.main-wrap {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  margin: 2px 0 4px;
  background: var(--bg-base);
  border-radius: 8px;
}

/* 对应一侧没有卡片时，主区自己留出与窗口边缘的 4px 间隙，避免圆角贴边 */
.main-wrap.flush-left {
  margin-left: 4px;
}
.main-wrap.flush-right {
  margin-right: 4px;
}

.splitter-zone {
  display: flex;
  align-items: stretch;
  cursor: col-resize;
  flex-shrink: 0;
  /* 与卡片上下边对齐：拖拽高亮线不跨过卡片顶部 2px / 底部 4px 的间隙 */
  margin: 2px 0 4px;
}

/* 仅活动栏可见时左分割条只作为卡片右侧留白，不参与拖拽 */
.splitter-zone.is-static {
  cursor: default;
  pointer-events: none;
}

/* 拖拽 dock 时跟随鼠标的预览卡片 */
.drag-ghost {
  position: fixed;
  z-index: 9999;
  pointer-events: none;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  background: rgba(49, 50, 68, 0.92);
  border: 1px solid var(--accent);
  border-radius: 8px;
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.45);
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
  transform: translate(14px, 14px);
  will-change: left, top;
}

.ghost-icon {
  display: flex;
  align-items: center;
}
.ghost-icon :deep(.codicon) {
  width: 14px;
  height: 14px;
  display: block;
}

.ghost-title {
  font-weight: 600;
}
</style>
