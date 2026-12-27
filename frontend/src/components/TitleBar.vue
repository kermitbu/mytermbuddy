<script setup lang="ts">
/**
 * TitleBar —— 顶部自定义标题栏（VSCode 风格，需 tauri.conf.json decorations=false）
 *
 * 职责：
 * - 左侧：应用菜单（Chrome 风格下箭头，点击展开 命令中心 / 设置 / 反馈与建议 / 关于 / 退出）
 * - 中间：主机标签页（HostTabs，浏览器式，一个主机一个标签；命令中心已改为 Ctrl+Shift+P 浮层）
 * - 右侧：布局开关按钮（活动栏 / 主侧栏 / 辅助侧栏）+ 窗口控制（最小/最大/关闭）
 * - 原三横线统一菜单已移除：添加主机/新建群发走侧栏按钮，布局开关有右侧按钮与快捷键，
 *   行号/时间戳在设置页与终端右键菜单，设置/主题有活动栏图标与 Ctrl+,，关于改为点击 logo 打开
 * - 关于弹窗在 App.vue 全局挂载，这里只改 store.showAboutDialog
 * - 标题栏 @mousedown 用 mouse 事件 + setPosition 自管拖拽（Tauri 的 startDragging / data-tauri-drag-region 在本环境不稳定）；按钮 @mousedown.stop 阻止拖拽冒泡
 *
 * 注意：窗口控制仅在 Tauri 运行时生效（浏览器 vite 预览忽略，避免报错）。
 */
import { ref, computed, onMounted, onUnmounted } from "vue";
import { PANEL_SHORTCUTS, usePanelStore } from "../stores/panelStore";
import { useConfigStore } from "../stores/configStore";
import { getCurrentWindow, PhysicalPosition } from "@tauri-apps/api/window";
import HostTabs from "./HostTabs.vue";
import { ct } from "../lib/cursorTrace";
import { isTypingTarget, splitCombos } from "../lib/shortcuts";
import { t } from "../lib/i18n";

const store = usePanelStore();
const cfg = useConfigStore();

// 菜单里的快捷键提示取配置实际值（取首个组合），避免默认值调整后提示过期。
// splitCombos 会把键逗号改写成 "+Comma"（避免与多组合分隔符混淆），展示时还原。
const hintOf = (raw: string) =>
  (splitCombos(raw)[0] ?? "").trim().replace(/\+Comma/gi, "+,");
const settingsHint = computed(() => hintOf(cfg.config.shortcuts.openSettings));
const paletteHint = computed(() => hintOf(cfg.config.shortcuts.commandPalette));
const feedbackHint = computed(() => PANEL_SHORTCUTS.feedback ?? "");

// 布局快捷键（全局）：
// Ctrl+B 主侧栏 / Ctrl+Alt+B 辅助侧栏 / Ctrl+Shift+B 活动栏 / Ctrl+, 首选项。
// 注意：先匹配修饰键多的组合（Alt/Shift），否则 Ctrl+B 会截胡 Ctrl+Alt+B / Ctrl+Shift+B。
// 「打开设置」另有一份可配置快捷键（默认 Alt+,，Windows 上 Ctrl+, 常被输入法抢占），
// 由 App.vue 的全局捕获处理；这里的 Ctrl+, 是固定的兜底入口。
const onMenuKeydown = (e: KeyboardEvent) => {
  // 与 App.vue 捕获阶段一致：输入控件中不抢全局布局快捷键（终端 IME 承载层由 isTypingTarget 放行）
  if (e.defaultPrevented || isTypingTarget(e.target)) return;
  if (!(e.ctrlKey || e.metaKey)) return;
  const key = e.key.toLowerCase();
  if (key === "b" && e.altKey) {
    store.toggleRightSidebar();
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

// 左上角应用菜单（下箭头）：每个菜单项先关菜单再执行，避免下拉层与命令中心 / 关于弹窗叠加
const menuOpen = ref(false);
const menuRootEl = ref<HTMLElement | null>(null);
const openCommandCenter = () => {
  menuOpen.value = false;
  window.dispatchEvent(new CustomEvent("mytermbuddy:open-command-center"));
};
const openSettings = () => {
  menuOpen.value = false;
  store.selectPanel("settings");
};
const openFeedback = () => {
  menuOpen.value = false;
  store.selectPanel("feedback");
};
const openAbout = () => {
  menuOpen.value = false;
  store.showAboutDialog = true;
};
const openCheckUpdate = () => {
  menuOpen.value = false;
  store.showUpdateDialog = true;
};
const quitApp = () => {
  menuOpen.value = false;
  close();
};
/** 点击菜单外部关闭（捕获阶段：标题栏 mousedown 会启动窗口拖拽，不能依赖冒泡） */
const onDocPointerDown = (e: PointerEvent) => {
  if (!menuOpen.value) return;
  const root = menuRootEl.value;
  if (root && e.target instanceof Node && root.contains(e.target)) return;
  menuOpen.value = false;
};
/** Esc 关闭菜单：捕获阶段拦截，避免同一次按键继续被终端 / 命令中心处理 */
const onMenuEsc = (e: KeyboardEvent) => {
  if (e.key !== "Escape" || !menuOpen.value) return;
  menuOpen.value = false;
  e.stopPropagation();
};
onMounted(() => {
  window.addEventListener("pointerdown", onDocPointerDown, true);
  window.addEventListener("keydown", onMenuEsc, true);
});
onUnmounted(() => {
  window.removeEventListener("pointerdown", onDocPointerDown, true);
  window.removeEventListener("keydown", onMenuEsc, true);
});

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
  onDragEnd(); // 手动拖拽期间卸载时清理 document 监听与 .dragging
});
// 标题栏拖拽：首选系统原生拖拽 startDragging()（Windows 下即 ReleaseCapture + WM_NCLBUTTONDOWN(HTCAPTION)），
// 窗口移动/贴边吸附/最大化拖拽还原全部由系统处理，无逐帧 IPC，因此不会有抖动或卡顿。
// 此前它「不生效」的真实原因是项目缺 Tauri 2 capabilities（IPC 被静默拒绝），该文件后来已补齐。
//
// 下面的 beginManualDrag / onDragMove 仅作兜底（原生调用 reject 时）：位移用屏幕绝对坐标差 × 真实 DPR，
// 且每帧直接下发不等待回执（client 坐标会随窗口移动反向变化 → 自激震荡；串行等回执 → 丢帧卡顿）。
const beginManualDrag = (e: MouseEvent) => {
  // 原生 startDragging 若在松手后才 reject，此时按键已释放，不再启动手动拖拽
  if (e.buttons === 0) return;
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
      <!-- 左上角应用菜单：下箭头按钮（Chrome 风格，替代原应用 logo），点击展开命令中心 / 设置 / 关于 / 退出 -->
      <div ref="menuRootEl" class="tb-menu">
        <button
          class="tb-menu-btn"
          :class="{ 'is-open': menuOpen }"
          :title="t('titleBar.menu')"
          :aria-label="t('titleBar.menu')"
          :aria-expanded="menuOpen"
          aria-haspopup="menu"
          @mousedown.stop
          @click.stop="menuOpen = !menuOpen"
          @dblclick.stop
        >
          <svg class="tb-chevron" viewBox="0 0 16 16" aria-hidden="true">
            <path
              d="M4 6.4 8 10.2l4-3.8"
              fill="none"
              stroke="currentColor"
              stroke-width="1.6"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </button>
        <div v-if="menuOpen" class="tb-menu-list" role="menu">
          <button class="tb-menu-item" role="menuitem" @mousedown.stop @click.stop="openCommandCenter">
            <span>{{ t("titleBar.menu.commandPalette") }}</span>
            <span class="tb-menu-hint">{{ paletteHint }}</span>
          </button>
          <button class="tb-menu-item" role="menuitem" @mousedown.stop @click.stop="openSettings">
            <span>{{ t("titleBar.menu.settings") }}</span>
            <span class="tb-menu-hint">{{ settingsHint }}</span>
          </button>
          <button class="tb-menu-item" role="menuitem" @mousedown.stop @click.stop="openFeedback">
            <span>{{ t("feedback.title") }}</span>
            <span class="tb-menu-hint">{{ feedbackHint }}</span>
          </button>
          <button class="tb-menu-item" role="menuitem" @mousedown.stop @click.stop="openCheckUpdate">
            <span>{{ t("titleBar.menu.checkUpdate") }}</span>
          </button>
          <div class="tb-menu-sep" role="separator" />
          <button class="tb-menu-item" role="menuitem" @mousedown.stop @click.stop="openAbout">
            <span>{{ t("titleBar.about") }}</span>
          </button>
          <button class="tb-menu-item" role="menuitem" @mousedown.stop @click.stop="quitApp">
            <span>{{ t("titleBar.menu.quit") }}</span>
          </button>
        </div>
      </div>
    </div>

    <!-- 中间主机标签页：点击标签切回该主机最近激活的会话；空白区域放行 mousedown 以支持窗口拖拽 -->
    <HostTabs />

    <div class="tb-right">
      <button
        class="tb-layout-btn"
        :class="{ 'is-on': store.showActivityBar }"
        :aria-pressed="store.showActivityBar"
        :title="store.showActivityBar ? t('titleBar.hideActivityBar') : t('titleBar.showActivityBar')"
        @mousedown.stop
        @click="store.showActivityBar = !store.showActivityBar"
        @dblclick.stop
      >≡</button>
      <button
        class="tb-layout-btn"
        :class="{ 'is-on': store.showLeftSidebar }"
        :aria-pressed="store.showLeftSidebar"
        :title="store.showLeftSidebar ? t('titleBar.hideLeftSidebar') : t('titleBar.showLeftSidebar')"
        @mousedown.stop
        @click="store.showLeftSidebar = !store.showLeftSidebar"
        @dblclick.stop
      >◧</button>
      <button
        class="tb-layout-btn"
        :class="{ 'is-on': store.showRightSidebar }"
        :aria-pressed="store.showRightSidebar"
        :title="store.showRightSidebar ? t('titleBar.hideRightSidebar') : t('titleBar.showRightSidebar')"
        @mousedown.stop
        @click="store.toggleRightSidebar()"
        @dblclick.stop
      >◨</button>
      <button class="tb-win-btn" :title="t('titleBar.minimize')" @mousedown.stop @click="minimize" @dblclick.stop>
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 8h12v1H2z" /></svg>
      </button>
      <button
        class="tb-win-btn"
        :title="isMaximized ? t('titleBar.restore') : t('titleBar.maximize')"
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
      <button class="tb-win-btn tb-close" :title="t('titleBar.close')" @mousedown.stop @click="close" @dblclick.stop>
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
  /* 标题栏底色：整条标题栏（左图标 / 中标签 / 右按钮）统一用它；未选中标签在其上加一层过渡色。
     变量在 applyTheme 中按「accent 25% + base」写入 :root，标题栏与工作区卡片间隙共用，
     使标题栏与三块卡片之间的留白连成同一层底色。 */
  background: var(--tabbar-bg, var(--accent-soft));
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
  /* 底部横线由下方 .window-frame 的顶边绘制（随整圈圆角收口），这里不再重复画线；
     选中标签用 --bg-base 填充，与那条顶边同色相连。 */
  color: var(--fg);
  /* 标题栏整体字号比全局小一级，收窄后更紧凑；下拉项继承此字号 */
  font-size: calc(var(--ui-font-size) - 1px);
  user-select: none;
}
/* 拖拽中：关闭 backdrop-filter（移动非原生窗口时 Chromium 每帧重采样模糊会闪烁），
   背景改用不透明实底且必须与常态 --tabbar-bg 同色，否则拖动瞬间标题栏整体变色 */
.titlebar.dragging {
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  background: var(--tabbar-bg);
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
  padding-left: 10px;
}

/* 左上角应用菜单：下箭头按钮 + 下拉面板 */
.tb-menu {
  position: relative;
  display: flex;
  align-items: center;
}

/* 下箭头按钮：常驻圆角底色，平时就能看出是可点按钮；hover / 展开时加深并提亮箭头 */
.tb-menu-btn {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: none;
  border-radius: 7px;
  background: var(--hover);
  background: color-mix(in srgb, var(--fg) 10%, transparent);
  color: var(--fg-dim);
  cursor: pointer;
  transition: background-color 0.15s ease, color 0.15s ease;
}

.tb-menu-btn:hover,
.tb-menu-btn.is-open {
  background: color-mix(in srgb, var(--fg) 16%, transparent);
  color: var(--fg);
}

.tb-chevron {
  width: 16px;
  height: 16px;
  transition: transform 0.15s ease;
}

/* 展开时箭头翻转：用方向变化代替底色块作为「已打开」的反馈 */
.tb-menu-btn.is-open .tb-chevron {
  transform: rotate(180deg);
}

/* 下拉面板：沿用标题栏字号，浮在工作区之上（标题栏整体 z-index 已提到 100） */
.tb-menu-list {
  position: absolute;
  top: calc(100% + 6px);
  left: 0;
  z-index: 200;
  min-width: 208px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border);
  border-radius: 8px;
  box-shadow: 0 10px 28px rgb(0 0 0 / 28%);
}

.tb-menu-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  width: 100%;
  padding: 6px 10px;
  background: none;
  border: none;
  border-radius: 6px;
  color: var(--fg);
  cursor: pointer;
  text-align: left;
}

.tb-menu-item:hover {
  background: var(--accent-soft);
}

.tb-menu-hint {
  color: var(--fg-dim);
  font-size: 0.92em;
}

.tb-menu-sep {
  height: 1px;
  margin: 4px 6px;
  background: var(--border);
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
