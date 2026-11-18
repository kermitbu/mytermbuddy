<script setup lang="ts">
/**
 * TitleBar —— 顶部自定义标题栏（VSCode 风格，需 tauri.conf.json decorations=false）
 *
 * 职责：
 * - 左侧：应用 logo + 标题 + 菜单栏（连接/编辑/视图/帮助），四个菜单各有 Alt+字母访问键（标签里的 (X)）
 * - 右侧：布局开关按钮（活动栏 / 主侧栏 / 辅助侧栏）+ 窗口控制（最小/最大/关闭）
 * - 菜单栏"视图"含布局开关项，点击切换对应栏显隐（store.show*）
 * - 菜单栏"帮助"含"关于 MyTerm"，打开全局挂载的关于弹窗（store.showAboutDialog）
 * - 标题栏 @mousedown 用 mouse 事件 + setPosition 自管拖拽（Tauri 的 startDragging / data-tauri-drag-region 在本环境不稳定）；按钮 @mousedown.stop 阻止拖拽冒泡
 *
 * 注意：窗口控制仅在 Tauri 运行时生效（浏览器 vite 预览忽略，避免报错）。
 */
import { ref, onMounted, onUnmounted } from "vue";
import { usePanelStore } from "../stores/panelStore";
import { useSessionStore } from "../stores/sessionStore";
import { getCurrentWindow, PhysicalPosition } from "@tauri-apps/api/window";
import CommandCenter from "./CommandCenter.vue";
import { ct } from "../cursorTrace";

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
    name: "编辑(E)",
    items: [
      // 首选项：打开主区设置页面（设置已从 Phase 7 占位落地为独立页面）
      { label: "首选项", shortcut: "Ctrl+,", action: () => store.selectPanel("settings") },
    ],
  },
  {
    name: "视图(V)",
    items: [
      { label: "切换活动栏", shortcut: "Ctrl+Shift+B", action: () => (store.showActivityBar = !store.showActivityBar), checked: () => store.showActivityBar },
      { label: "切换主侧栏", shortcut: "Ctrl+B", action: () => (store.showLeftSidebar = !store.showLeftSidebar), checked: () => store.showLeftSidebar },
      { label: "切换辅助侧栏", shortcut: "Ctrl+Alt+B", action: () => (store.showRightSidebar = !store.showRightSidebar), checked: () => store.showRightSidebar },
      { label: "显示行号", action: () => (store.showLineNumbers = !store.showLineNumbers), checked: () => store.showLineNumbers },
      { label: "显示时间", action: () => (store.showTimestamps = !store.showTimestamps), checked: () => store.showTimestamps },
    ],
  },
  // 关于弹窗在 App.vue 全局挂载，这里只改 store 布尔，不依赖侧栏或主区当前状态
  { name: "帮助(H)", items: [{ label: "关于 MyTerm", action: () => (store.showAboutDialog = true) }] },
];

/**
 * 菜单访问键：键为 Alt 后的字母，值为菜单名（与按钮标签里的 (X) 标注一一对应）。
 * Alt+C 连接 / Alt+E 编辑 / Alt+V 视图 / Alt+H 帮助；集中成表避免每个键写一段分支。
 */
const MNEMONIC_MENUS: Record<string, string> = {
  c: "连接(C)",
  e: "编辑(E)",
  v: "视图(V)",
  h: "帮助(H)",
};
/** 从菜单名末尾的 (X) 取访问键，供按钮 tooltip 与 aria-keyshortcuts 使用 */
const menuShortcut = (name: string): string | undefined => {
  const m = /\(([A-Za-z])\)$/.exec(name);
  return m ? `Alt+${m[1].toUpperCase()}` : undefined;
};
const menuTitle = (name: string): string => {
  const sc = menuShortcut(name);
  return sc ? `${name}（${sc}）` : name;
};

const openMenu = ref<string | null>(null);
/** 菜单栏容器：键盘访问键打开菜单时按名称定位按钮 */
const menuNavEl = ref<HTMLElement | null>(null);
/** 下拉左偏移，与被点击的菜单按钮左边缘对齐（相对 .tb-menu 定位） */
const dropdownLeft = ref(0);

/** 访问键（Alt+C/E/V/H）没有点击目标时，按 data-menu-name 找到对应按钮 */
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
// Alt+C/E/V/H 菜单访问键；Ctrl+B 主侧栏 / Ctrl+Alt+B 辅助侧栏 / Ctrl+Shift+B 活动栏 / Ctrl+, 首选项
// 注意：先匹配修饰键多的组合（Alt/Shift），否则 Ctrl+B 会截胡 Ctrl+Alt+B / Ctrl+Shift+B
const onMenuKeydown = (e: KeyboardEvent) => {
  // 菜单访问键：仅单个 Alt（不带 Ctrl/Meta/Shift），按映射表打开对应菜单。
  // 监听留在 window 冒泡阶段：终端 / 命令中心会在自身 keydown 里 stopPropagation，
  // 因此 Alt+V 粘贴、Alt+H 关闭候选提示等既有键位在输入区仍由原组件优先处理。
  if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
    const menuName = MNEMONIC_MENUS[e.key.toLowerCase()];
    if (menuName) {
      e.preventDefault();
      toggleMenu(menuName);
      return;
    }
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
const toggleMax = async () => {
  if (!isTauri) return;
  const w = getCurrentWindow();
  // 不用 toggleMaximize：它依赖后端状态，状态滞后时会「先还原再最大化」，
  // 视觉上就是「放到最大后又缩一下」。这里按真实状态显式决定方向。
  const wasMax = await w.isMaximized();
  ct(`MAX_TOGGLE from=${wasMax}`);
  if (wasMax) await w.unmaximize();
  else await w.maximize();
  isMaximized.value = await w.isMaximized();
  ct(`MAX_DONE isMax=${isMaximized.value}`);
};
const close = () => {
  if (isTauri) getCurrentWindow().close();
};

// 最大化状态：标题栏「最大化」按钮的图标/提示随状态变化（最大化显示「向下还原」）
const isMaximized = ref(false);
let unlistenResize: (() => void) | null = null;
let unlistenMove: (() => void) | null = null;
/** 窗口当前物理位置（device px）缓存：由 onMoved 实时更新，拖拽时直接作基准，
 *  避免在 mousedown 内 await outerPosition()——该 await 偶发抛错会让整段中断、监听器加不上
 *  （表现为「拖不动」），或成功后延迟导致起点跳变（表现为「闪动」）。 */
let winPos = { x: 0, y: 0 };
let lastDownTime = 0;
let lastDownX = 0;
let lastDownY = 0;
let dragging = false;
let dragStartScreen = { x: 0, y: 0 };
let dragStartWin = { x: 0, y: 0 };
/** 标题栏 DOM 引用：拖拽时切换 .dragging 类，关闭 backdrop-filter 消除闪烁 */
const titlebarEl = ref<HTMLElement | null>(null);
// 用 rAF 合并一帧内的多次 mousemove，每帧只发一次 setPosition，避免 IPC 堆积导致窗口抖动/闪烁
let rafPending = false;
let lastMove: MouseEvent | null = null;
onMounted(async () => {
  if (!isTauri) return;
  const w = getCurrentWindow();
  isMaximized.value = await w.isMaximized();
  // 缓存初始物理位置（拖拽基准，同步读取、不再 await）
  const p0 = await w.outerPosition();
  winPos = { x: p0.x, y: p0.y };
  unlistenResize = await w.onResized(async ({ payload }) => {
    isMaximized.value = await w.isMaximized();
    // 连续两次 resize（先变大再变小）即为「放大后缩一下」的物理证据
    ct(`WIN_RESIZED w=${payload.width} h=${payload.height} max=${isMaximized.value}`);
  });
  unlistenMove = await w.onMoved(({ payload }) => {
    winPos = { x: payload.x, y: payload.y };
    ct(`WIN_MOVED win=${payload.x},${payload.y}`);
  });
});
onUnmounted(() => {
  unlistenResize?.();
  unlistenMove?.();
});
// 标题栏拖拽：首选系统原生拖拽 startDragging()（Windows 下即 ReleaseCapture + WM_NCLBUTTONDOWN(HTCAPTION)），
// 窗口移动/贴边吸附/最大化拖拽还原全部由系统处理，无逐帧 IPC，因此不会有抖动或卡顿。
// 此前它「不生效」的真实原因是项目缺 Tauri 2 capabilities（IPC 被静默拒绝），该文件后来已补齐。
//
// 下面的 beginManualDrag / onDragMove 仅作兜底（原生调用 reject 时）：位移用屏幕绝对坐标差 × 真实 DPR，
// 且每帧直接下发不等待回执（client 坐标会随窗口移动反向变化 → 自激震荡；串行等回执 → 丢帧卡顿）。
const beginManualDrag = (e: MouseEvent) => {
  dragging = true;
  dragStartScreen = { x: e.screenX, y: e.screenY };
  dragStartWin = { x: winPos.x, y: winPos.y };
  // 关闭 backdrop-filter 等移动时被反复重采样的特效，消除拖拽闪烁
  titlebarEl.value?.classList.add("dragging");
  document.addEventListener("mousemove", onDragMove);
  document.addEventListener("mouseup", onDragEnd);
};
// 双击序列（两次 mousedown 间隔 <300ms、位移 <8px）：直接切换最大化/还原，
// 不依赖 @dblclick —— startDragging() 的原生移动循环会抢走鼠标捕获，dblclick 不保证送达。
const onDragStart = (e: MouseEvent) => {
  const now = Date.now();
  const isDouble =
    now - lastDownTime < 300 &&
    Math.abs(e.clientX - lastDownX) < 8 &&
    Math.abs(e.clientY - lastDownY) < 8;
  lastDownTime = now;
  lastDownX = e.clientX;
  lastDownY = e.clientY;
  if (isDouble) {
    lastDownTime = 0; // 三击不再复用本次双击判定
    toggleMax();
    return;
  }
  if (!isTauri) return;
  const dpr = window.devicePixelRatio || 1;
  ct(`DRAG_START native screen=${e.screenX},${e.screenY} win=${winPos.x},${winPos.y} dpr=${dpr} max=${isMaximized.value}`);
  // 阻止原生选区/拖拽 ghost，避免拖拽时出现闪烁或误选文本
  e.preventDefault();
  // 交给系统：窗口移动、贴边吸附、最大化拖拽还原都由 Windows 处理
  getCurrentWindow()
    .startDragging()
    .catch((err) => {
      ct(`DRAG_NATIVE_ERR ${String(err)}`);
      beginManualDrag(e);
    });
};
const onDragMove = (e: MouseEvent) => {
  if (!dragging) return;
  lastMove = e;
  if (rafPending) return;
  rafPending = true;
  requestAnimationFrame(() => {
    rafPending = false;
    if (!dragging || !lastMove) return;
    // 位移用「屏幕绝对坐标」差 × 浏览器真实 DPR 得物理像素：
    // 屏幕坐标不受我们移动窗口影响，避免 client 坐标随窗口自身位移变化导致的自激震荡
    const dpr = window.devicePixelRatio || 1;
    const dx = (lastMove.screenX - dragStartScreen.x) * dpr;
    const dy = (lastMove.screenY - dragStartScreen.y) * dpr;
    const tx = dragStartWin.x + dx;
    const ty = dragStartWin.y + dy;
    ct(`DRAG_MOVE screen=${lastMove.screenX},${lastMove.screenY} target=${tx.toFixed(0)},${ty.toFixed(0)} win=${winPos.x},${winPos.y} lag=${(tx - winPos.x).toFixed(0)},${(ty - winPos.y).toFixed(0)}`);
    // 不再串行等待回执：目标是绝对坐标、IPC 保序，重复/滞后只表现为轻微落后而不会震荡；
    // 而串行化会在回执慢时按帧丢弃更新（60Hz 里掉几帧），正是拖拽「一顿一顿」的来源
    getCurrentWindow().setPosition(new PhysicalPosition(tx, ty))
      .then(() => {
        ct(`DRAG_ACK target=${tx.toFixed(0)},${ty.toFixed(0)} win=${winPos.x},${winPos.y} lag=${(tx - winPos.x).toFixed(0)},${(ty - winPos.y).toFixed(0)}`);
      })
      .catch((err) => {
        ct(`DRAG_ERR ${String(err)}`);
      });
  });
};
const onDragEnd = () => {
  if (dragging) ct(`DRAG_END win=${winPos.x},${winPos.y}`);
  dragging = false;
  titlebarEl.value?.classList.remove("dragging");
  document.removeEventListener("mousemove", onDragMove);
  document.removeEventListener("mouseup", onDragEnd);
};
</script>

<template>
  <div ref="titlebarEl" class="titlebar" @mousedown="onDragStart">
    <div class="tb-left">
      <img class="tb-logo" src="/app-icon.png" alt="MyTerm" />
      <nav class="tb-menu" ref="menuNavEl">
        <button
          v-for="m in menus"
          :key="m.name"
          class="tb-menu-btn"
          :class="{ active: openMenu === m.name }"
          :data-menu-name="m.name"
          :title="menuTitle(m.name)"
          :aria-keyshortcuts="menuShortcut(m.name)"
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
  min-height: 32px;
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
  /* 标题栏整体字号比全局小一级，收窄后更紧凑；下拉项继承此字号 */
  font-size: calc(var(--ui-font-size) - 1px);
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
  width: 18px;
  height: 18px;
  object-fit: contain;
  border-radius: 4px;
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
  /* 胶囊样式：不上下贴边，圆角括住文字；高度随标题栏收窄到 24px（32 - 上下各 4） */
  height: 24px;
  margin: 0 2px;
  border-radius: 6px;
  padding: 0 10px;
  cursor: default;
  /* 跟随标题栏基础字号（不再比全局大 1px） */
  font-size: inherit;
}

.tb-menu-btn:hover,
.tb-menu-btn.active {
  background: var(--border);
}

/* 宽度按最长一行内容自适应，不因固定宽度把短标签挤到换行；至少 200px 保持观感 */
.tb-dropdown {
  position: absolute;
  top: 32px;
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

/* 菜单项右侧快捷键提示：右对齐置灰，比菜单文字再小一级 */
.tb-shortcut {
  margin-left: auto;
  padding-left: 32px;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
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
  height: 32px;
  width: 30px;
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
  height: 32px;
  width: 40px;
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
