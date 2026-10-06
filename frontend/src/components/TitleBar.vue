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
import { getCurrentWindow } from "@tauri-apps/api/window";

const store = usePanelStore();

interface MenuItem {
  label: string;
  disabled?: boolean;
  action?: () => void;
  checked?: () => boolean;
}
interface MenuGroup {
  name: string;
  items: MenuItem[];
}

const menus: MenuGroup[] = [
  { name: "文件", items: [{ label: "新建连接…（Phase 5 实现）", disabled: true }] },
  { name: "编辑", items: [{ label: "首选项（Phase 7 实现）", disabled: true }] },
  {
    name: "视图",
    items: [
      { label: "切换活动栏", action: () => (store.showActivityBar = !store.showActivityBar), checked: () => store.showActivityBar },
      { label: "切换主侧栏", action: () => (store.showLeftSidebar = !store.showLeftSidebar), checked: () => store.showLeftSidebar },
      { label: "切换辅助侧栏", action: () => (store.showRightSidebar = !store.showRightSidebar), checked: () => store.showRightSidebar },
    ],
  },
  { name: "帮助", items: [{ label: "关于 MyTerm（Phase 8 实现）", disabled: true }] },
];

const openMenu = ref<string | null>(null);
const toggleMenu = (name: string) => {
  openMenu.value = openMenu.value === name ? null : name;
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
    <div class="tb-left" @dblclick.stop>
      <img class="tb-logo" src="/app-icon.png" alt="MyTerm" />
      <nav class="tb-menu">
        <button
          v-for="m in menus"
          :key="m.name"
          class="tb-menu-btn"
          :class="{ active: openMenu === m.name }"
          @mousedown.stop
          @click.stop="toggleMenu(m.name)"
        >{{ m.name }}</button>
        <div v-if="openMenu" class="tb-dropdown" @mousedown.stop @click.stop>
          <div
            v-for="(it, i) in (menus.find((m) => m.name === openMenu)?.items ?? [])"
            :key="i"
            class="tb-item"
            :class="{ disabled: it.disabled }"
            @click="runItem(it)"
          >
            <span class="tb-check">{{ it.checked && it.checked() ? "✓" : "" }}</span>
            <span class="tb-label">{{ it.label }}</span>
          </div>
        </div>
      </nav>
    </div>

    <div class="tb-right" @dblclick.stop>
      <button class="tb-layout-btn" title="切换活动栏" @mousedown.stop @click="store.showActivityBar = !store.showActivityBar">≡</button>
      <button class="tb-layout-btn" title="切换主侧栏" @mousedown.stop @click="store.showLeftSidebar = !store.showLeftSidebar">◧</button>
      <button class="tb-layout-btn" title="切换辅助侧栏" @mousedown.stop @click="store.showRightSidebar = !store.showRightSidebar">◨</button>
      <span class="tb-sep" />
      <button class="tb-win-btn" title="最小化" @mousedown.stop @click="minimize">—</button>
      <button class="tb-win-btn" title="最大化" @mousedown.stop @click="toggleMax">▢</button>
      <button class="tb-win-btn tb-close" title="关闭" @mousedown.stop @click="close">✕</button>
    </div>
  </div>
</template>

<style scoped>
.titlebar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 35px;
  flex-shrink: 0;
  background: rgba(30, 30, 46, 0.85);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  border-bottom: 1px solid #313244;
  color: #cdd6f4;
  font-size: 12px;
  user-select: none;
}

.tb-left {
  display: flex;
  align-items: center;
  gap: 4px;
  padding-left: 8px;
}

.tb-logo {
  width: 18px;
  height: 18px;
  object-fit: contain;
  border-radius: 4px;
}

.tb-menu {
  display: flex;
  align-items: center;
  position: relative;
}

.tb-menu-btn {
  background: none;
  border: none;
  color: #cdd6f4;
  height: 35px;
  padding: 0 8px;
  cursor: pointer;
  font-size: 12px;
}

.tb-menu-btn:hover,
.tb-menu-btn.active {
  background: #313244;
}

.tb-dropdown {
  position: absolute;
  top: 35px;
  left: 0;
  min-width: 200px;
  background: #1e1e2e;
  border: 1px solid #313244;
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
  cursor: pointer;
}

.tb-item:hover {
  background: #313244;
}

.tb-item.disabled {
  color: #6c7086;
  cursor: default;
}

.tb-item.disabled:hover {
  background: none;
}

.tb-check {
  width: 12px;
  color: #89b4fa;
}

.tb-right {
  display: flex;
  align-items: center;
  gap: 2px;
  padding-right: 4px;
}

.tb-layout-btn,
.tb-win-btn {
  background: none;
  border: none;
  color: #cdd6f4;
  height: 35px;
  min-width: 34px;
  cursor: pointer;
  font-size: 13px;
}

.tb-layout-btn:hover,
.tb-win-btn:hover {
  background: #313244;
}

.tb-close:hover {
  background: #f38ba8;
  color: #11111b;
}

.tb-sep {
  width: 1px;
  height: 18px;
  background: #313244;
  margin: 0 4px;
}
</style>
