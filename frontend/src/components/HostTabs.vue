<script setup lang="ts">
/**
 * HostTabs —— 标题栏「主机标签页」（浏览器式）
 *
 * 职责：
 * - 把所有已开终端按主机归组，一个主机一个标签；群发视图 / 无法解析主机的标签各自成组；
 * - 点击标签切回该主机最近激活的会话（paneStore.activateHost）；
 * - × 关闭该主机下全部会话（前端标签 + 后端 PTY）。
 *
 * 布局：参考浏览器标签页——不出现左右滚动箭头，标签等宽平分可用空间并设最大宽度；
 * 主机很多时标签自动变窄、文案省略。真正的会话切换由 pane 内二级子标签负责，
 * 这里只承担「按主机分类」的职责。
 *
 * 交互：标签可左右拖拽重排（顺序仅运行期有效，见 paneStore.hostTabOrder）；
 * 右键菜单提供关闭 / 关闭其他 / 关闭左侧 / 关闭右侧，边界项按位置隐藏。
 *
 * 交互注意：单个标签 @mousedown.stop，避免触发标题栏的窗口拖拽；
 * 标签条的空白区域仍放行冒泡，保证窗口可以拖动。右键菜单 Teleport 到 body，
 * 避免落在窗口拖动区内被标题栏拦截。
 */
import { computed, onMounted, onUnmounted, ref } from "vue";
import { usePaneStore, BROADCAST_HOST_KEY, SETTINGS_HOST_KEY, FEEDBACK_HOST_KEY, DIR_COMPARE_HOST_KEY, WELCOME_HOST_KEY, OTHER_HOST_KEY, type HostTabGroup } from "../stores/paneStore";
import { useSessionStore, type Host } from "../stores/sessionStore";
import { glyphColor, hostGlyph, hostGlyphColor, NERD, nf } from "../theme/nerdIcons";
import { t } from "../lib/i18n";

const pane = usePaneStore();
const session = useSessionStore();

/** 分组对应的主机配置（群发/未知分组没有 Host） */
const groupHost = (g: HostTabGroup): Host | null =>
  g.hostId ? (session.findHostById(g.hostId) ?? null) : null;

/** 标签文案：主机名；群发用其唯一标签标题；设置 / 反馈固定取页面标题；未知归入「其他」 */
const groupLabel = (g: HostTabGroup): string => {
  if (g.key === BROADCAST_HOST_KEY) return g.tabs[0]?.tab.title ?? t("hostTabs.broadcast");
  if (g.key === SETTINGS_HOST_KEY) return t("settings.title");
  if (g.key === FEEDBACK_HOST_KEY) return t("feedback.title");
  if (g.key === DIR_COMPARE_HOST_KEY) return t("panel.dir-compare.title");
  if (g.key === WELCOME_HOST_KEY) return t("welcome.tabTitle");
  if (g.key === OTHER_HOST_KEY) return t("hostTabs.other");
  const host = groupHost(g);
  if (host?.name) return host.name;
  // 主机配置尚未同步时退回标签标题（去掉「序号. 」前缀）
  return (g.tabs[0]?.tab.title ?? t("hostTabs.terminal")).replace(/^\d+\.\s*/, "");
};

/** 图标：群发喇叭、设置齿轮、反馈对话；其余沿用主机品牌图标（与侧栏、pane 标签一致） */
const groupGlyph = (g: HostTabGroup): number => {
  if (g.key === BROADCAST_HOST_KEY) return NERD.bullhorn;
  if (g.key === SETTINGS_HOST_KEY) return NERD.gear;
  if (g.key === FEEDBACK_HOST_KEY) return NERD.comment;
  if (g.key === DIR_COMPARE_HOST_KEY) return NERD.exchange;
  if (g.key === WELCOME_HOST_KEY) return NERD.robot;
  const host = groupHost(g);
  return host ? hostGlyph(host) : hostGlyph(g.tabs[0]?.tab ?? {});
};

const groupIconColor = (g: HostTabGroup): string => {
  if (g.key === BROADCAST_HOST_KEY) return glyphColor(NERD.bullhorn);
  if (g.key === SETTINGS_HOST_KEY) return "var(--accent)";
  if (g.key === FEEDBACK_HOST_KEY) return "var(--accent)";
  if (g.key === DIR_COMPARE_HOST_KEY) return "var(--accent)";
  if (g.key === WELCOME_HOST_KEY) return "var(--accent)";
  const host = groupHost(g);
  return host ? hostGlyphColor(host) : glyphColor(groupGlyph(g));
};

const groupTitle = (g: HostTabGroup): string =>
  t("hostTabs.tooltip", { label: groupLabel(g), count: g.tabs.length });

/**
 * 渲染的主标签：欢迎页激活时只显示「欢迎」一个标签。
 * 欢迎页代表空工作区，其他主机标签此时不应并列展示（切回任一主机后自动恢复全量）。
 */
const shownGroups = computed<HostTabGroup[]>(() =>
  pane.activeHostKey === WELCOME_HOST_KEY
    ? pane.hostTabGroups.filter((g) => g.key === WELCOME_HOST_KEY)
    : pane.hostTabGroups,
);

// --- 拖拽重排：拖起标签记录来源，经过其他标签时按鼠标落在左/右半边决定插入位置 ---
const dragKey = ref<string | null>(null);
/** 当前放置目标：目标标签 key + 插入到它的左侧还是右侧 */
const dropTarget = ref<{ key: string; side: "before" | "after" } | null>(null);

const onDragStart = (g: HostTabGroup, e: DragEvent) => {
  dragKey.value = g.key;
  // 部分平台只有写了数据才开始真正的拖拽；数据本身在本地状态里，不依赖读回
  e.dataTransfer?.setData("text/plain", g.key);
  if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
};

const onDragOver = (g: HostTabGroup, e: DragEvent) => {
  // 拖到自己身上不显示指示、也不接受放置
  if (!dragKey.value || dragKey.value === g.key) {
    dropTarget.value = null;
    return;
  }
  e.preventDefault();
  if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
  dropTarget.value = {
    key: g.key,
    side: e.clientX < rect.left + rect.width / 2 ? "before" : "after",
  };
};

const onDrop = (e: DragEvent) => {
  e.preventDefault();
  const from = dragKey.value;
  const target = dropTarget.value;
  dragKey.value = null;
  dropTarget.value = null;
  if (!from || !target) return;
  pane.moveHostTab(from, target.key, target.side);
};

/** 拖拽结束（含拖到非法区域 / Esc 取消）统一清理状态，避免残留半透明与指示线 */
const onDragEnd = () => {
  dragKey.value = null;
  dropTarget.value = null;
};

const dropClass = (g: HostTabGroup): Record<string, boolean> => ({
  "is-drag-src": dragKey.value === g.key,
  "is-drop-before": dropTarget.value?.key === g.key && dropTarget.value.side === "before",
  "is-drop-after": dropTarget.value?.key === g.key && dropTarget.value.side === "after",
});

// --- 右键菜单：关闭 / 关闭其他 / 关闭左侧 / 关闭右侧 ---
const menu = ref<{ x: number; y: number; key: string } | null>(null);
const menuEl = ref<HTMLElement | null>(null);
const closeMenu = () => {
  menu.value = null;
};

/** 右键目标在标签条上的下标：用于判定「左侧 / 右侧」是否有可关的标签 */
const menuIndex = computed(() =>
  menu.value ? shownGroups.value.findIndex((g) => g.key === menu.value!.key) : -1,
);
const menuHasOthers = computed(() => shownGroups.value.length > 1);
const menuHasLeft = computed(() => menuIndex.value > 0);
const menuHasRight = computed(
  () => menuIndex.value >= 0 && menuIndex.value < shownGroups.value.length - 1,
);

/** 打开菜单：按视口边界裁剪，贴右/下边缘时菜单不会被截断 */
const openMenu = (e: MouseEvent, g: HostTabGroup) => {
  // 欢迎标签是空工作区的占位（关掉会立即补回），没有可执行的关闭语义，不弹菜单
  if (g.key === WELCOME_HOST_KEY) return;
  const MENU_W = 168;
  const MENU_H = 132;
  menu.value = {
    x: Math.min(e.clientX, window.innerWidth - MENU_W - 8),
    y: Math.min(e.clientY, window.innerHeight - MENU_H - 8),
    key: g.key,
  };
};

/** 执行菜单动作：先把目标标签激活，再按标签条实际顺序关闭对应分组 */
const runMenuAction = (mode: "close" | "others" | "left" | "right") => {
  const target = menu.value;
  closeMenu();
  if (!target) return;
  const keys = shownGroups.value.map((g) => g.key);
  const i = keys.indexOf(target.key);
  if (i < 0) return;
  if (mode === "close") {
    pane.closeHostGroup(target.key);
    return;
  }
  // 关闭其他 / 左侧 / 右侧时激活被右键的标签，避免当前激活标签被一起关掉后落到意外位置
  pane.activateHost(target.key);
  if (mode === "others") pane.closeHostGroups(keys.filter((k) => k !== target.key));
  else if (mode === "left") pane.closeHostGroups(keys.slice(0, i));
  else pane.closeHostGroups(keys.slice(i + 1));
};

/** 点击菜单外部 / Esc 关闭；捕获阶段判断菜单内部，避免菜单项 click 落空 */
const onGlobalPointerDown = (e: PointerEvent) => {
  if (menuEl.value && e.target instanceof Node && menuEl.value.contains(e.target)) return;
  closeMenu();
};
const onGlobalKeyDown = (e: KeyboardEvent) => {
  if (e.key === "Escape") closeMenu();
};
onMounted(() => {
  window.addEventListener("pointerdown", onGlobalPointerDown, true);
  window.addEventListener("keydown", onGlobalKeyDown);
});
onUnmounted(() => {
  window.removeEventListener("pointerdown", onGlobalPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeyDown);
});
</script>

<template>
  <div class="host-tabs">
    <div class="ht-strip" role="tablist">
      <div
        v-for="g in shownGroups"
        :key="g.key"
        class="ht-tab"
        :class="[{ 'is-active': g.key === pane.activeHostKey }, dropClass(g)]"
        role="tab"
        :aria-selected="g.key === pane.activeHostKey"
        :title="groupTitle(g)"
        :draggable="shownGroups.length > 1"
        @mousedown.stop
        @dblclick.stop
        @click="pane.activateHost(g.key)"
        @dragstart="onDragStart(g, $event)"
        @dragover="onDragOver(g, $event)"
        @drop="onDrop($event)"
        @dragend="onDragEnd"
        @contextmenu.prevent.stop="openMenu($event, g)"
      >
        <span class="ht-ico" :style="{ color: groupIconColor(g) }">{{ nf(groupGlyph(g)) }}</span>
        <span class="ht-title">{{ groupLabel(g) }}</span>
        <span v-if="g.tabs.length > 1" class="ht-count">{{ g.tabs.length }}</span>
        <!-- 欢迎页是空工作区占位，不提供「关闭全部」入口（关掉也会立即补回） -->
        <span
          v-if="g.key !== WELCOME_HOST_KEY"
          class="ht-close"
          :title="t('hostTabs.closeAll')"
          @mousedown.stop
          @dblclick.stop
          @click.stop="pane.closeHostGroup(g.key)"
        >×</span>
      </div>
    </div>
  </div>

  <!-- 右键菜单：Teleport 到 body，避开标题栏的窗口拖动区 -->
  <Teleport to="body">
    <div
      v-if="menu"
      ref="menuEl"
      class="ht-menu"
      :style="{ left: `${menu.x}px`, top: `${menu.y}px` }"
      @contextmenu.prevent
    >
      <button class="ht-menu-item" @click="runMenuAction('close')">{{ t("hostTabs.close") }}</button>
      <button v-if="menuHasOthers" class="ht-menu-item" @click="runMenuAction('others')">
        {{ t("hostTabs.closeOthers") }}
      </button>
      <button v-if="menuHasLeft" class="ht-menu-item" @click="runMenuAction('left')">
        {{ t("hostTabs.closeLeft") }}
      </button>
      <button v-if="menuHasRight" class="ht-menu-item" @click="runMenuAction('right')">
        {{ t("hostTabs.closeRight") }}
      </button>
    </div>
  </Teleport>
</template>

<style scoped>
.host-tabs {
  flex: 1;
  min-width: 0;
  /* 标题栏是 align-items:center：显式拉伸，让标签铺满整条标题栏高度 */
  align-self: stretch;
  display: flex;
  align-items: stretch;
  overflow: hidden;
  /* 与左侧 logo、右侧布局/窗口按钮留出呼吸间距 */
  margin: 0 6px 0 4px;
}

.ht-strip {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: stretch;
  gap: 2px;
  /* 浏览器式：不滚动、不出箭头，标签多时靠收缩宽度容纳 */
  overflow: hidden;
  /* 标签栏底色与凹角填充色：继承标题栏根元素上的 --tabbar-bg，整条标题栏统一底色，
     未选中标签在其上叠加过渡色，不再各自定义 */
  background: var(--tabbar-bg);
}

/* 单个主机标签：等宽平分空间，最大 190px；数量多时自动变窄、文案省略 */
.ht-tab {
  position: relative;
  flex: 1 1 0;
  min-width: 0;
  max-width: 190px;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 6px 0 10px;
  overflow: hidden;
  color: var(--fg-muted);
  /* 未选中标签：介于标签栏与选中色之间的过渡色，与子标签栏共用同一组主题变量 */
  background: var(--tab-inactive-bg, var(--bg-elevated));
  border-radius: 6px 6px 0 0;
  cursor: default;
  user-select: none;
  white-space: nowrap;
  /* 激活/取消激活时下角圆角平滑过渡，避免生硬跳变 */
  transition: background-color 0.16s ease, color 0.12s ease, border-radius 0.16s ease;
}
.ht-tab:hover {
  /* 悬停再向选中色靠近一步，反馈比未选中态更亮 */
  background: var(--hover);
  background: var(--tab-hover-bg, var(--hover));
  color: var(--fg);
}
/* 激活标签：与主窗体/终端背景同色（深色主题更暗、浅色主题更亮），
   视觉上"长"进下方内容区；未激活标签使用标签栏与选中色之间的过渡色。
   选中标签凌驾于相邻标签之上，并允许左右下角的凸出块伸到相邻区域。 */
.ht-tab.is-active {
  background: var(--bg-base);
  color: var(--fg);
  border-radius: 8px 8px 0 0;
  z-index: 2;
  overflow: visible;
}
/* 浏览器式反向圆角（inverted border radius）：选中标签向相邻区域凸出一块，
   但这块是"矩形刨掉一个扇形后剩余的部分"——边缘是一条向内收的凹弧，不是向外鼓的圆。
   用径向渐变：圆心落在伪元素【外侧】的角，圆内透明（被刨掉的扇形，露出相邻区域底色），
   圆外为内容区色（剩余的凸出块）。单个标签时两侧同样有此过渡。 */
.ht-tab.is-active::before,
.ht-tab.is-active::after {
  content: "";
  position: absolute;
  bottom: 0;
  width: 12px;
  height: 12px;
  pointer-events: none;
}
/* 左下凸出块：圆心在伪元素左上角（外侧），刨掉扇形后右下剩余块贴着标签左边与底边 */
.ht-tab.is-active::before {
  left: -12px;
  background: radial-gradient(circle at 0 0, transparent 12px, var(--bg-base) 12px);
}
/* 右下凸出块：圆心在伪元素右上角（外侧） */
.ht-tab.is-active::after {
  right: -12px;
  background: radial-gradient(circle at 100% 0, transparent 12px, var(--bg-base) 12px);
}

.ht-ico {
  flex: none;
  font-family: var(--nerd-font);
  font-size: var(--ui-font-size);
  line-height: 1;
}

.ht-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: calc(var(--ui-font-size) - 1px);
}

/* 会话数徽标：同一主机开了多个终端时提示数量；标签过窄时优先保留图标与徽标 */
.ht-count {
  flex: none;
  min-width: 15px;
  padding: 0 4px;
  border-radius: 8px;
  background: var(--hover);
  background: color-mix(in srgb, var(--fg) 12%, transparent);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 4px);
  line-height: 15px;
  text-align: center;
}
/* 激活标签的徽标同步用强调色，避免在填色背景上对比度不足 */
.ht-tab.is-active .ht-count {
  background: var(--accent-soft);
  background: color-mix(in srgb, var(--accent) 26%, transparent);
  color: var(--fg);
}

.ht-close {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  border-radius: 4px;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) + 1px);
  line-height: 1;
  opacity: 0;
  transition: opacity 0.12s ease, background-color 0.12s ease;
}
.ht-tab:hover .ht-close,
.ht-tab.is-active .ht-close {
  opacity: 1;
}
.ht-close:hover {
  background: var(--border-strong);
  color: var(--fg);
}

/* 拖拽：来源标签半透明，放置目标用内阴影画一条 2px 插入线（不挤占布局） */
.ht-tab.is-drag-src {
  opacity: 0.45;
}
.ht-tab.is-drop-before {
  box-shadow: inset 2px 0 0 var(--accent);
}
.ht-tab.is-drop-after {
  box-shadow: inset -2px 0 0 var(--accent);
}

/* 右键菜单：与连接树菜单同观感，position: fixed 配合视口裁剪后的坐标 */
.ht-menu {
  position: fixed;
  z-index: 2000;
  min-width: 152px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
}
.ht-menu-item {
  display: block;
  width: 100%;
  padding: 6px 10px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  text-align: left;
  cursor: default;
}
.ht-menu-item:hover {
  background: var(--bg-panel);
  color: var(--fg);
}
</style>
