<script setup lang="ts">
/**
 * TitleBar —— 顶部自定义标题栏（VSCode 风格，需 tauri.conf.json decorations=false）
 *
 * 职责：
 * - 左侧：应用 logo + 标题 + 菜单栏（文件/编辑/视图/帮助）
 * - 右侧：布局开关按钮（活动栏 / 主侧栏 / 辅助侧栏）+ 窗口控制（最小/最大/关闭）
 * - 菜单栏"视图"含布局开关项，点击切换对应栏显隐（store.show*）
 * - 标题栏 @mousedown 调 startDragging 移动窗口（data-tauri-drag-region 在本环境未触发）；按钮 @mousedown.stop 阻止拖拽冒泡
 *
 * 注意：窗口控制仅在 Tauri 运行时生效（浏览器 vite 预览忽略，避免报错）。
 */
import { ref, onMounted, onUnmounted } from "vue";
import { usePanelStore } from "../stores/panelStore";
import { useSessionStore } from "../stores/sessionStore";
import { getCurrentWindow } from "@tauri-apps/api/window";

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
  unlistenResize = await w.onResized(async () => {
    isMaximized.value = await w.isMaximized();
  });
});
onUnmounted(() => unlistenResize?.());
// 标题栏拖拽移动窗口（data-tauri-drag-region 在本环境未触发，故主动调用 startDragging）。
// 但 startDragging 必须在 mousedown 同步调用，会启动 OS 拖拽会话并吞掉 dblclick —— 故检测双击序列，
// 第二次快速 mousedown 跳过 startDragging，让 @dblclick 正常触发最大化/还原。
let lastDownTime = 0;
let lastDownX = 0;
let lastDownY = 0;
const onDragStart = (e: MouseEvent) => {
  const now = Date.now();
  const isDouble =
    now - lastDownTime < 300 &&
    Math.abs(e.clientX - lastDownX) < 8 &&
    Math.abs(e.clientY - lastDownY) < 8;
  lastDownTime = now;
  lastDownX = e.clientX;
  lastDownY = e.clientY;
  if (isDouble) return; // 双击序列：跳过拖拽，交给 @dblclick 最大化
  if (isTauri) getCurrentWindow().startDragging();
};
</script>

<template>
  <div class="titlebar" @mousedown="onDragStart" @dblclick="toggleMax">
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

    <!-- 标题栏不再放搜索框：搜索入口保留在活动栏 / 侧栏面板与 Ctrl+Shift+F -->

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
      <span class="tb-sep" />
      <button class="tb-win-btn" title="最小化" @mousedown.stop @click="minimize" @dblclick.stop>
        <svg class="tb-win-ico" viewBox="0 0 16 16" aria-hidden="true"><path d="M2 8h12v1H2z" /></svg>
      </button>
      <!-- 最大化按钮不拦截 dblclick：双击它也会触发标题栏最大化/还原（与单击切换一致） -->
      <button
        class="tb-win-btn"
        :title="isMaximized ? '向下还原' : '最大化'"
        @mousedown.stop
        @click="toggleMax"
      >
        <svg v-if="!isMaximized" class="tb-win-ico" viewBox="0 0 16 16" aria-hidden="true"><path d="M2 2h12v12H2V2zm1 1v10h10V3H3z" /></svg>
        <svg v-else class="tb-win-ico" viewBox="0 0 16 16" aria-hidden="true"><path d="M5 3h8v8h-1V4H6V3zm-2 2h8v8H3V5zm1 1v6h6V6H4z" /></svg>
      </button>
      <button class="tb-win-btn tb-close" title="关闭" @mousedown.stop @click="close" @dblclick.stop>
        <svg class="tb-win-ico" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 6.6L4.4 3l-1.4 1.4L6.6 8 3 11.6 4.4 13 8 9.4l3.6 3.6 1.4-1.4L9.4 8 13 4.4 11.6 3z" /></svg>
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
  background: rgba(30, 30, 46, 0.85);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  border-bottom: 1px solid var(--border);
  color: var(--fg);
  font-size: var(--ui-font-size);
  user-select: none;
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
  gap: 4px;
  padding-right: 8px;
}

/* 布局开关：与窗口按钮同高热区、更宽松的间距；左侧透明占位边保持开关等宽 */
.tb-layout-btn {
  background: none;
  border: none;
  border-left: 2px solid transparent;
  color: var(--fg-dim);
  height: 40px;
  min-width: 44px;
  border-radius: 6px;
  cursor: default;
  font-size: calc(var(--ui-font-size) + 6px);
  line-height: 1;
  transition: background 0.12s ease, color 0.12s ease, border-color 0.12s ease;
}

/* 打开态：参考 VS Code 活动栏 / CodeBuddy dock 图标——仅左侧强调竖条 + 图标高亮，
   不填充背景；关闭态是灰字无底（左侧透明占位保持等宽）。hover 由通用规则给淡灰背景。 */
.tb-layout-btn.is-on {
  color: var(--accent);
  border-left-color: var(--accent);
}
.tb-layout-btn.is-on:hover {
  color: var(--accent);
}

/* 窗口控制：保持 Windows 惯例的通高热区；图标用 codicon 风格 SVG（与 VS Code 一致） */
.tb-win-btn {
  background: none;
  border: none;
  color: var(--fg);
  height: 40px;
  min-width: 48px;
  border-radius: 6px;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: default;
  font-size: calc(var(--ui-font-size) + 3px);
}

.tb-win-ico {
  width: 14px;
  height: 14px;
  fill: currentColor;
}

.tb-layout-btn:hover,
.tb-win-btn:hover {
  background: var(--border);
  color: var(--fg);
}

.tb-close:hover {
  background: var(--danger);
  color: var(--bg-base);
}

.tb-sep {
  width: 1px;
  height: 22px;
  background: var(--border-strong);
  margin: 0 8px;
}
</style>
