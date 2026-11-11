<script setup lang="ts">
/**
 * TitleBar —— 顶部自定义标题栏（VSCode 风格，需 tauri.conf.json decorations=false）
 *
 * 职责：
 * - 左侧：应用 logo + 标题 + 菜单栏（文件/编辑/视图/帮助）
 * - 右侧：布局开关按钮（活动栏 / 主侧栏 / 辅助侧栏）+ 窗口控制（最小/最大/关闭）
 * - 菜单栏"视图"含布局开关项，点击切换对应栏显隐（store.show*）
 * - 标题栏 @mousedown 用 mouse 事件 + setPosition 自管拖拽（Tauri 的 startDragging / data-tauri-drag-region 在本环境不稳定）；按钮 @mousedown.stop 阻止拖拽冒泡
 *
 * 注意：窗口控制仅在 Tauri 运行时生效（浏览器 vite 预览忽略，避免报错）。
 */
import { ref, onMounted, onUnmounted } from "vue";
import { usePanelStore } from "../stores/panelStore";
import { useSessionStore } from "../stores/sessionStore";
import { getCurrentWindow, PhysicalPosition } from "@tauri-apps/api/window";
import CommandCenter from "./CommandCenter.vue";

const store = usePanelStore();
const session = useSessionStore();

interface MenuItem {
  label: string;
  /** 右侧显示的快捷键提示（如 "Ctrl+B"） */
  shortcut?: string;
  disabled?: boolean;
  action?: () => void;
  checked?: () => boolean;
}
interface MenuGroup {
  name: string;
  items: MenuItem[];
}

const menus: MenuGroup[] = [
  // 连接菜单（访问键 Alt+C）：终端软件以「连接」为中心，文件菜单不符合产品语义
  {
    name: "连接(C)",
    items: [
      { label: "新建连接…", action: () => session.requestCreateHost() },
      { label: "新建群发…", action: () => (session.showBroadcastDialog = true) },
    ],
  },
  {
    name: "编辑",
    items: [
      // 首选项：打开主区设置页面（设置已从 Phase 7 占位落地为独立页面）
      { label: "首选项", shortcut: "Ctrl+,", action: () => store.selectPanel("settings") },
    ],
  },
  {
    name: "视图",
    items: [
      { label: "切换活动栏", shortcut: "Ctrl+Shift+B", action: () => (store.showActivityBar = !store.showActivityBar), checked: () => store.showActivityBar },
      { label: "切换主侧栏", shortcut: "Ctrl+B", action: () => (store.showLeftSidebar = !store.showLeftSidebar), checked: () => store.showLeftSidebar },
      { label: "切换辅助侧栏", shortcut: "Ctrl+Alt+B", action: () => (store.showRightSidebar = !store.showRightSidebar), checked: () => store.showRightSidebar },
      { label: "显示行号", action: () => (store.showLineNumbers = !store.showLineNumbers), checked: () => store.showLineNumbers },
      { label: "显示时间", action: () => (store.showTimestamps = !store.showTimestamps), checked: () => store.showTimestamps },
    ],
  },
  { name: "帮助", items: [{ label: "关于 MyTerm（Phase 8 实现）", disabled: true }] },
];

const openMenu = ref<string | null>(null);
/** 菜单栏容器：键盘访问键打开菜单时按名称定位按钮 */
const menuNavEl = ref<HTMLElement | null>(null);
/** 下拉左偏移，与被点击的菜单按钮左边缘对齐（相对 .tb-menu 定位） */
const dropdownLeft = ref(0);

/** 访问键（Alt+C）没有点击目标时，按 data-menu-name 找到对应按钮 */
const findMenuButton = (name: string): HTMLElement | null => {
  const buttons = menuNavEl.value?.querySelectorAll<HTMLButtonElement>("button[data-menu-name]");
  if (!buttons) return null;
  return Array.from(buttons).find((b) => b.dataset.menuName === name) ?? null;
};
const alignDropdown = (name: string, btn?: HTMLElement) => {
  // .tb-menu 是 position: relative，按钮 offsetLeft 与下拉的 containing block 同基准
  dropdownLeft.value = (btn ?? findMenuButton(name))?.offsetLeft ?? 0;
};
/** 点击 / 访问键打开菜单：先按目标按钮对齐再切换，点同一项则关闭 */
const toggleMenu = (name: string, btn?: HTMLElement) => {
  if (openMenu.value === name) {
    openMenu.value = null;
    return;
  }
  alignDropdown(name, btn);
  openMenu.value = name;
};
const onMenuClick = (name: string, e: MouseEvent) => {
  toggleMenu(name, e.currentTarget as HTMLElement);
};
const closeMenu = () => {
  openMenu.value = null;
};
const runItem = (item: MenuItem) => {
  if (item.disabled) return;
  item.action?.();
  closeMenu();
};

// 点击标题栏外部关闭下拉菜单
const onDocClick = (e: MouseEvent) => {
  const el = e.target as HTMLElement;
  if (!el.closest(".titlebar")) closeMenu();
};
onMounted(() => document.addEventListener("click", onDocClick));
onUnmounted(() => document.removeEventListener("click", onDocClick));

// 菜单快捷键（全局，Phase 9 快捷键体系落地前的最小实现）：
// Ctrl+B 主侧栏 / Ctrl+Alt+B 辅助侧栏 / Ctrl+Shift+B 活动栏 / Ctrl+, 首选项（设置页）
// 注意：先匹配修饰键多的组合（Alt/Shift），否则 Ctrl+B 会截胡 Ctrl+Alt+B / Ctrl+Shift+B
const onMenuKeydown = (e: KeyboardEvent) => {
  // Alt+C：连接菜单访问键（菜单名标注的 (C)）
  if (e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === "c") {
    e.preventDefault();
    toggleMenu("连接(C)");
    return;
  }
  if (!(e.ctrlKey || e.metaKey)) return;
  const key = e.key.toLowerCase();
  if (key === "b" && e.altKey) {
    store.showRightSidebar = !store.showRightSidebar;
  } else if (key === "b" && e.shiftKey) {
    store.showActivityBar = !store.showActivityBar;
  } else if (key === "b") {
    store.showLeftSidebar = !store.showLeftSidebar;
  } else if (key === ",") {
    store.selectPanel("settings");
  } else {
    return;
  }
  e.preventDefault();
  closeMenu();
};
onMounted(() => window.addEventListener("keydown", onMenuKeydown));
onUnmounted(() => window.removeEventListener("keydown", onMenuKeydown));

// 窗口控制（仅 Tauri 环境生效）
const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const minimize = () => {
  if (isTauri) getCurrentWindow().minimize();
};
const toggleMax = () => {
  if (isTauri) getCurrentWindow().toggleMaximize();
};
const close = () => {
  if (isTauri) getCurrentWindow().close();
};

// 最大化状态：标题栏「最大化」按钮的图标/提示随状态变化（最大化显示「向下还原」）
const isMaximized = ref(false);
let unlistenResize: (() => void) | null = null;
onMounted(async () => {
  if (!isTauri) return;
  const w = getCurrentWindow();
  isMaximized.value = await w.isMaximized();
  scaleFactor = await w.scaleFactor();
  unlistenResize = await w.onResized(async () => {
    isMaximized.value = await w.isMaximized();
    scaleFactor = await w.scaleFactor();
  });
});
onUnmounted(() => unlistenResize?.());
// 标题栏拖拽移动窗口：Tauri 的 startDragging() / data-tauri-drag-region 在本机环境均不稳定，
// 故改用原生 mouse 事件 + setPosition 自管，保证「点击住拖拽」可靠可用。
// 按下即跟随、松手结束；DPR 缩放用 scaleFactor 把 CSS 像素差换算成物理像素。
// 双击序列（两次 mousedown 间隔 <300ms、位移 <8px）跳过拖拽，交给 @dblclick 最大化/还原。
let lastDownTime = 0;
let lastDownX = 0;
let lastDownY = 0;
let dragging = false;
let dragStartMouse = { x: 0, y: 0 };
let dragStartWin = { x: 0, y: 0 };
let scaleFactor = 1;
/** 标题栏 DOM 引用：拖拽时切换 .dragging 类，关闭 backdrop-filter 消除闪烁 */
const titlebarEl = ref<HTMLElement | null>(null);
// 用 rAF 合并一帧内的多次 mousemove，每帧只发一次 setPosition，避免 IPC 堆积导致窗口抖动/闪烁
let rafPending = false;
let lastMove: MouseEvent | null = null;
const onDragStart = async (e: MouseEvent) => {
  const now = Date.now();
  const isDouble =
    now - lastDownTime < 300 &&
    Math.abs(e.clientX - lastDownX) < 8 &&
    Math.abs(e.clientY - lastDownY) < 8;
  lastDownTime = now;
  lastDownX = e.clientX;
  lastDownY = e.clientY;
  if (isDouble) return; // 双击序列：跳过拖拽，交给 @dblclick 最大化
  if (!isTauri) return;
  dragging = true;
  dragStartMouse = { x: e.clientX, y: e.clientY };
  // 阻止原生选区/拖拽 ghost，避免拖拽时出现闪烁或误选文本
  e.preventDefault();
  // 关闭 backdrop-filter 等移动时会被反复重采样的特效，消除拖拽闪烁
  titlebarEl.value?.classList.add("dragging");
  // 记录窗口当前物理位置作为拖拽基准；await 完成后才挂监听，避免基准未就绪时跳变
  const p = await getCurrentWindow().outerPosition();
  dragStartWin = { x: p.x, y: p.y };
  document.addEventListener("mousemove", onDragMove);
  document.addEventListener("mouseup", onDragEnd);
};
const onDragMove = (e: MouseEvent) => {
  if (!dragging) return;
  lastMove = e;
  if (rafPending) return;
  rafPending = true;
  requestAnimationFrame(() => {
    rafPending = false;
    if (!dragging || !lastMove) return;
    const dx = (lastMove.clientX - dragStartMouse.x) * scaleFactor;
    const dy = (lastMove.clientY - dragStartMouse.y) * scaleFactor;
    // 不 await：避免每帧 IPC 串行阻塞，窗口跟随更跟手
    void getCurrentWindow().setPosition(new PhysicalPosition(dragStartWin.x + dx, dragStartWin.y + dy));
  });
};
const onDragEnd = () => {
  dragging = false;
  titlebarEl.value?.classList.remove("dragging");
  document.removeEventListener("mousemove", onDragMove);
  document.removeEventListener("mouseup", onDragEnd);
};
</script>

<template>
  <div ref="titlebarEl" class="titlebar" @mousedown="onDragStart" @dblclick="toggleMax">
    <div class="tb-left">
      <img class="tb-logo" src="/app-icon.png" alt="MyTerm" />
      <nav class="tb-menu" ref="menuNavEl">
        <button
          v-for="m in menus"
          :key="m.name"
          class="tb-menu-btn"
          :class="{ active: openMenu === m.name }"
          :data-menu-name="m.name"
          @mousedown.stop
          @click.stop="onMenuClick(m.name, $event)"
          @dblclick.stop
        >{{ m.name }}</button>
        <div
          v-if="openMenu"
          class="tb-dropdown"
          :style="{ left: dropdownLeft + 'px' }"
          @mousedown.stop
          @click.stop
          @dblclick.stop
        >
          <div
            v-for="(it, i) in (menus.find((m) => m.name === openMenu)?.items ?? [])"
            :key="i"
            class="tb-item"
            :class="{ disabled: it.disabled }"
            @click="runItem(it)"
            @dblclick.stop
          >
            <span class="tb-check">{{ it.checked && it.checked() ? "✓" : "" }}</span>
            <span class="tb-label">{{ it.label }}</span>
            <span v-if="it.shortcut" class="tb-shortcut">{{ it.shortcut }}</span>
          </div>
        </div>
      </nav>
    </div>

    <!-- 标题栏命令中心：平时轮换快捷键弱提示，点击后原地变搜索框 -->
    <CommandCenter @activated="closeMenu" />

    <div class="tb-right">
      <button
        class="tb-layout-btn"
        :class="{ 'is-on': store.showActivityBar }"
        :aria-pressed="store.showActivityBar"
        :title="store.showActivityBar ? '隐藏活动栏' : '显示活动栏'"
        @mousedown.stop
        @click="store.showActivityBar = !store.showActivityBar"
        @dblclick.stop
      >≡</button>
      <button
        class="tb-layout-btn"
        :class="{ 'is-on': store.showLeftSidebar }"
        :aria-pressed="store.showLeftSidebar"
        :title="store.showLeftSidebar ? '隐藏主侧栏' : '显示主侧栏'"
        @mousedown.stop
        @click="store.showLeftSidebar = !store.showLeftSidebar"
        @dblclick.stop
      >◧</button>
      <button
        class="tb-layout-btn"
        :class="{ 'is-on': store.showRightSidebar }"
        :aria-pressed="store.showRightSidebar"
        :title="store.showRightSidebar ? '隐藏辅助侧栏' : '显示辅助侧栏'"
        @mousedown.stop
        @click="store.showRightSidebar = !store.showRightSidebar"
        @dblclick.stop
      >◨</button>
      <button class="tb-win-btn" title="最小化" @mousedown.stop @click="minimize" @dblclick.stop>
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 8h12v1H2z" /></svg>
      </button>
      <button
        class="tb-win-btn"
        :title="isMaximized ? '向下还原' : '最大化'"
        @mousedown.stop
        @click="toggleMax"
      >
        <svg v-if="!isMaximized" viewBox="0 0 16 16" aria-hidden="true"><path d="M2 2h12v12H2V2zm1 1v10h10V3H3z" /></svg>
        <!-- 还原：前置方框完整、后置方框只画未被遮挡的边，与 Chrome / Edge 的 Windows 标题栏一致 -->
        <svg v-else viewBox="0 0 16 16" aria-hidden="true">
          <path d="M5.5 2.5h8v8h-3M5.5 2.5v3" fill="none" stroke="currentColor" stroke-width="1" />
          <rect x="2.5" y="5.5" width="8" height="8" fill="none" stroke="currentColor" stroke-width="1" />
        </svg>
      </button>
      <button class="tb-win-btn tb-close" title="关闭" @mousedown.stop @click="close" @dblclick.stop>
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 6.6L4.4 3l-1.4 1.4L6.6 8 3 11.6 4.4 13 8 9.4l3.6 3.6 1.4-1.4L9.4 8 13 4.4 11.6 3z" /></svg>
      </button>
    </div>
  </div>
</template>

<style scoped>
.titlebar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  min-height: 40px;
  flex-shrink: 0;
  /* 标题栏的 backdrop-filter 会形成独立层叠上下文，下拉菜单的 z-index 被困在里面；
     必须整体提升标题栏层级，否则 DOM 靠后的侧栏（同样有 backdrop-filter）会盖住下拉菜单 */
  position: relative;
  z-index: 100;
  /* 跟随主题（浅色主题下不能沿用深色固定值） */
  background: color-mix(in srgb, var(--bg-panel) 85%, transparent);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  border-bottom: 1px solid var(--border);
  color: var(--fg);
  font-size: var(--ui-font-size);
  user-select: none;
}
/* 拖拽中：关闭 backdrop-filter（移动非原生窗口时 Chromium 每帧重采样模糊会闪烁），
   背景改为不透明白色实底，彻底消除闪烁；松手即恢复毛玻璃 */
.titlebar.dragging {
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  background: var(--bg-panel);
}

/* 中间命令中心占剩余空间，左右菜单 / 窗口按钮保持固定宽度不被挤压 */
.titlebar > .tb-left,
.titlebar > .tb-right {
  flex: none;
}

.tb-left {
  display: flex;
  align-items: center;
  gap: 6px;
  padding-left: 12px;
}

.tb-logo {
  width: 22px;
  height: 22px;
  object-fit: contain;
  border-radius: 5px;
}

.tb-menu {
  display: flex;
  align-items: center;
  position: relative;
  margin-left: 4px;
}

.tb-menu-btn {
  background: none;
  border: none;
  color: var(--fg);
  /* 胶囊样式：不上下贴边，圆角括住文字 */
  height: 30px;
  margin: 0 2px;
  border-radius: 6px;
  padding: 0 10px;
  cursor: default;
  font-size: calc(var(--ui-font-size) + 1px);
}

.tb-menu-btn:hover,
.tb-menu-btn.active {
  background: var(--border);
}

/* 宽度按最长一行内容自适应，不因固定宽度把短标签挤到换行；至少 200px 保持观感 */
.tb-dropdown {
  position: absolute;
  top: 40px;
  left: 0;
  width: max-content;
  min-width: 200px;
  background: var(--bg-elevated);
  border: 1px solid var(--border);
  border-radius: 6px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  padding: 4px 0;
  z-index: 10000;
}

.tb-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  cursor: default;
  /* 标签与快捷键都不折行，所需宽度由菜单的 max-content 撑开 */
  white-space: nowrap;
}

.tb-item:hover {
  background: var(--border);
}

.tb-item.disabled {
  color: var(--fg-dim);
  cursor: default;
}

.tb-item.disabled:hover {
  background: none;
}

.tb-check {
  width: 12px;
  color: var(--accent);
}

/* 菜单项右侧快捷键提示：右对齐置灰 */
.tb-shortcut {
  margin-left: auto;
  padding-left: 32px;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}

.tb-right {
  display: flex;
  align-items: center;
  gap: 0;
  padding-right: 0;
}

/* 布局图标按钮：简洁无背景 */
.tb-layout-btn {
  background: none;
  border: none;
  color: var(--fg-dim);
  height: 40px;
  width: 36px;
  border-radius: 0;
  cursor: default;
  font-size: 20px;
  line-height: 1;
  transition: color 0.1s;
}
.tb-layout-btn:hover {
  color: var(--fg);
}
.tb-layout-btn.is-on {
  color: var(--fg);
}

/* 窗口控制：与 Trae / VS Code 一致 —— 直角矩形 */
.tb-win-btn {
  background: none;
  border: none;
  color: var(--fg);
  height: 40px;
  width: 46px;
  border-radius: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: default;
  transition: background 0.1s, color 0.1s;
}
.tb-win-btn svg {
  width: 15px;
  height: 15px;
  fill: currentColor;
}

.tb-win-btn:hover {
  background: rgba(120, 120, 120, 0.25);
  color: var(--fg);
}

.tb-close:hover {
  background: #e81123;
  color: #fff;
}
</style>
