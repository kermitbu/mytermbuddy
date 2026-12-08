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
 * 交互注意：单个标签 @mousedown.stop，避免触发标题栏的窗口拖拽；
 * 标签条的空白区域仍放行冒泡，保证窗口可以拖动。
 */
import { usePaneStore, BROADCAST_HOST_KEY, OTHER_HOST_KEY, type HostTabGroup } from "../stores/paneStore";
import { useSessionStore, type Host } from "../stores/sessionStore";
import { glyphColor, hostGlyph, hostGlyphColor, NERD, nf } from "../theme/nerdIcons";

const pane = usePaneStore();
const session = useSessionStore();

/** 分组对应的主机配置（群发/未知分组没有 Host） */
const groupHost = (g: HostTabGroup): Host | null =>
  g.hostId ? (session.findHostById(g.hostId) ?? null) : null;

/** 标签文案：主机名；群发用其唯一标签标题；未知归入「其他」 */
const groupLabel = (g: HostTabGroup): string => {
  if (g.key === BROADCAST_HOST_KEY) return g.tabs[0]?.tab.title ?? "群发";
  if (g.key === OTHER_HOST_KEY) return "其他";
  const host = groupHost(g);
  if (host?.name) return host.name;
  // 主机配置尚未同步时退回标签标题（去掉「序号. 」前缀）
  return (g.tabs[0]?.tab.title ?? "终端").replace(/^\d+\.\s*/, "");
};

/** 图标：群发喇叭；其余沿用主机品牌图标（与侧栏、pane 标签一致） */
const groupGlyph = (g: HostTabGroup): number => {
  if (g.key === BROADCAST_HOST_KEY) return NERD.bullhorn;
  const host = groupHost(g);
  return host ? hostGlyph(host) : hostGlyph(g.tabs[0]?.tab ?? {});
};

const groupIconColor = (g: HostTabGroup): string => {
  if (g.key === BROADCAST_HOST_KEY) return glyphColor(NERD.bullhorn);
  const host = groupHost(g);
  return host ? hostGlyphColor(host) : glyphColor(groupGlyph(g));
};

const groupTitle = (g: HostTabGroup): string =>
  `${groupLabel(g)} · ${g.tabs.length} 个会话\n点击切换；× 关闭该主机下全部会话`;
</script>

<template>
  <div class="host-tabs">
    <div class="ht-strip" role="tablist">
      <div
        v-for="g in pane.hostTabGroups"
        :key="g.key"
        class="ht-tab"
        :class="{ 'is-active': g.key === pane.activeHostKey }"
        role="tab"
        :aria-selected="g.key === pane.activeHostKey"
        :title="groupTitle(g)"
        @mousedown.stop
        @dblclick.stop
        @click="pane.activateHost(g.key)"
      >
        <span class="ht-ico" :style="{ color: groupIconColor(g) }">{{ nf(groupGlyph(g)) }}</span>
        <span class="ht-title">{{ groupLabel(g) }}</span>
        <span v-if="g.tabs.length > 1" class="ht-count">{{ g.tabs.length }}</span>
        <span
          class="ht-close"
          title="关闭该主机下全部会话"
          @mousedown.stop
          @dblclick.stop
          @click.stop="pane.closeHostGroup(g.key)"
        >×</span>
      </div>
    </div>
  </div>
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
  border-radius: 6px 6px 0 0;
  cursor: default;
  user-select: none;
  white-space: nowrap;
  transition: background-color 0.12s ease, color 0.12s ease;
}
.ht-tab:hover {
  /* 旧版 WebView2（Chromium <111）不支持 color-mix，回退到主题预置的半透明 hover 色 */
  background: var(--hover);
  background: color-mix(in srgb, var(--fg) 8%, transparent);
  color: var(--fg);
}
/* 激活标签：整块填充主题强调色（叠加在底色上，深浅主题都可辨识），
   不再只靠底部横杠提示当前主机 */
.ht-tab.is-active {
  /* 旧版 WebView2 回退：accent-soft 即 18% 强调色，和混色结果观感接近 */
  background: var(--accent-soft);
  background: color-mix(in srgb, var(--accent) 18%, var(--bg-base));
  color: var(--fg);
}
/* 激活态底部强调线（贴标题栏底边） */
.ht-tab.is-active::after {
  content: "";
  position: absolute;
  left: 8px;
  right: 8px;
  bottom: 0;
  height: 2px;
  border-radius: 2px 2px 0 0;
  background: var(--accent);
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
</style>
