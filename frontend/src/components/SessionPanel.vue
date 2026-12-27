<script setup lang="ts">
/**
 * SessionPanel —— 连接管理两段式面板（类 VSCode 资源管理器）
 *
 * 第一段：主机分组（按环境组织，像文件夹分组，可折叠）
 * 第二段：连接树（原「已连接主机」+「连接」两段整合）——已连接主机为父节点，
 *         展开后列出该主机的会话子节点；点击会话 → 主窗体切到该会话
 */
import { computed, reactive, ref, watch, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import { usePaneStore } from "../stores/paneStore";
import { sessionTabLabel, useSessionStore, type Host, type HostGroup, type Session } from "../stores/sessionStore";
import { useConfigStore } from "../stores/configStore";
import { usePinnedStore } from "../stores/pinnedStore";
import GroupTree from "./GroupTree.vue";
import { hostGlyph, hostGlyphColor, nf } from "../theme/nerdIcons";
import { t } from "../lib/i18n";

const session = useSessionStore();
const pane = usePaneStore();
const cfg = useConfigStore();
const pinnedStore = usePinnedStore();

/** 连接列表会话名：复用主区子标签命名规则（会话 N / 连接 N），保证两处显示一致 */
const sessionLabel = (s: Session, host: Host) =>
  sessionTabLabel(s.name, host.name, host.hostType === "ssh");

/**
 * 点击主机项以外的位置（分组标题、空白、连接树、其他面板）时取消主机列表选中态。
 * 用 pointerdown 捕获，早于行的 click 选中执行；主机行自身点击仍由 GroupTree 处理。
 */
const onDocPointerDown = (e: PointerEvent) => {
  const target = e.target as HTMLElement | null;
  if (!target || target.closest(".sp-item")) return;
  if (session.selectedHostId) session.clearHostSelection();
};
onMounted(() => document.addEventListener("pointerdown", onDocPointerDown, true));
onUnmounted(() => document.removeEventListener("pointerdown", onDocPointerDown, true));
// 两段折叠状态（false=展开，true=折叠），类 VSCode 资源管理器分区。
// 折叠/展开一律瞬间生效（不做高度过渡，也不做 FLIP 位移补间）：
// 之前的高度过渡 + transform 补间会让分组随点击上下滑动，观感上像内容跑位。
const collapsed = reactive({ groups: false, connections: false });

const toggle = (key: "groups" | "connections") => {
  collapsed[key] = !collapsed[key];
};

/** 连接树：主机父节点 + 该主机的会话子节点（一次 computed 生成，避免模板重复查询） */
const connectionTree = computed(() =>
  session.connectionTreeHosts.map((h) => ({ host: h, sessions: session.hostSessions(h.id) })),
);

/** 主机节点展开状态（按 hostId）；响应式对象，新增键也会被 Vue 追踪 */
const expandedHosts = reactive<Record<string, boolean>>({});
const isExpanded = (id: string): boolean => !!expandedHosts[id];
const toggleHost = (id: string) => {
  expandedHosts[id] = !isExpanded(id);
  session.selectHost(id);
};
// 主区切换 tab 会经 paneStore 联动 selectedHostId；自动展开对应主机，
// 保持「当前会话所属主机可见」的原有体验。仅在该主机从未被手动折叠过时才自动展开。
watch(
  () => session.selectedHostId,
  (id) => {
    if (id && expandedHosts[id] === undefined) expandedHosts[id] = true;
  },
  { immediate: true },
);
/** 折叠/展开所有时统一设置所有主机节点 */
const setAllHostsExpanded = (value: boolean) => {
  for (const h of session.connectionTreeHosts) expandedHosts[h.id] = value;
};

// --- 连接树会话子节点：单击选中、双击复制开新 tab；改名收归右键菜单 ---
const vFocus = { mounted: (el: HTMLInputElement) => { el.focus(); el.select(); } };
const editingId = ref<string | null>(null);
const editingName = ref("");
const startEdit = (s: { id: string; name: string }) => {
  editingId.value = s.id;
  editingName.value = s.name;
};
const onSessionClick = (s: { id: string; name: string }, hostId: string) => {
  if (editingId.value === s.id) return;
  // 树里可同时展开多个主机，点非选中主机的会话时先切 selectedHostId，
  // 保证 selectedHostSessions / selectedSession 与本节点一致，MainArea 才会切换
  session.selectHost(hostId);
  session.selectSession(s.id);
};
/** 双击会话节点：按设置页 tabDoubleClickAction 分发
 * - duplicate（默认）：为该主机再开一个新会话 tab
 * - rename：进入内联改名
 * - none：无动作
 */
const onSessionDblClick = (s: Session, host: Host) => {
  const action = cfg.config.tabDoubleClickAction;
  if (action === "none") return;
  if (action === "rename") {
    startEdit(s);
    return;
  }
  session.openHostNewTab(host);
};
const commitEdit = (s: { id: string }) => {
  session.renameSession(s.id, editingName.value);
  // 改名同步由 paneStore.renameTab 派发 SESSION_META_EVENT，pinnedStore 订阅后即时落盘
  editingId.value = null;
};
const cancelEdit = () => {
  editingId.value = null;
};

// --- 连接树右键菜单：主机 = 关闭全部连接；连接 = 固定 / 重命名 / 再开一个 / 关闭 ---
/** 菜单目标：主机父节点或某个具体连接（host 完整对象供「再开一个」复用其 shell/ssh 配置） */
type MenuTarget =
  | { kind: "host"; host: Host }
  | { kind: "session"; session: Session; host: Host };
const ctxMenu = ref<{ x: number; y: number; target: MenuTarget } | null>(null);
const ctxMenuEl = ref<HTMLElement | null>(null);
const closeMenu = () => {
  ctxMenu.value = null;
};

/** 打开菜单：按视口边界裁剪，贴右/下边缘时菜单不会被截断 */
const openMenu = (e: MouseEvent, target: MenuTarget) => {
  const MENU_W = 160;
  // 会话菜单 4 项（固定/取消固定 + 重命名 + 再开一个 + 关闭），主机菜单 1 项
  const MENU_H = target.kind === "host" ? 40 : 144;
  ctxMenu.value = {
    x: Math.min(e.clientX, window.innerWidth - MENU_W - 8),
    y: Math.min(e.clientY, window.innerHeight - MENU_H - 8),
    target,
  };
};

/** 关闭主机的全部连接：终端 tab 与后端 PTY 一并关闭（复用删除主机所用的清理路径） */
const closeHostConnections = () => {
  const target = ctxMenu.value?.target;
  closeMenu();
  if (target?.kind !== "host") return;
  pane.closeHostTabs(target.host.id);
};

/** 关闭单个连接：store 内按 tab.id / sessionId 统一定位 */
const closeConnection = () => {
  const target = ctxMenu.value?.target;
  closeMenu();
  if (target?.kind !== "session") return;
  session.closeSession(target.session.id);
};

/** 复制连接：按同一主机配置再开一个终端 tab（本地 shell / SSH 参数沿用 Host） */
const duplicateConnection = () => {
  const target = ctxMenu.value?.target;
  closeMenu();
  if (target?.kind !== "session") return;
  session.openHostNewTab(target.host);
};

/** 重命名连接：复用连接树的内联改名输入框 */
const renameConnection = () => {
  const target = ctxMenu.value?.target;
  closeMenu();
  if (target?.kind !== "session") return;
  startEdit(target.session);
};

/** 固定 / 取消固定连接：固定后保存该 tab 的类型、所在目录与名字，下次启动自动恢复。
 *  会话 id 统一取 session.id（本地会话 = tab.id，SSH 会话 = tab.sessionId，pin 内部两者都匹配） */
const togglePinConnection = () => {
  const target = ctxMenu.value?.target;
  closeMenu();
  if (target?.kind !== "session") return;
  if (pinnedStore.isPinned(target.session.id)) pinnedStore.unpinSession(target.session.id);
  else pinnedStore.pinSession(target.session.id);
};

/** 点击菜单外部 / Esc 关闭；捕获阶段判断菜单内部，避免菜单项 click 落空 */
const onGlobalPointerDown = (e: PointerEvent) => {
  if (ctxMenuEl.value && e.target instanceof Node && ctxMenuEl.value.contains(e.target)) return;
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



// --- 新建分组（弹窗）：前端生成顶层分组并同步到 Rust / 数据库 ---
const showGroupDialog = ref(false);
const groupNameInput = ref("");
const openGroupDialog = () => {
  groupNameInput.value = "";
  showGroupDialog.value = true;
};
const confirmCreateGroup = () => {
  if (!groupNameInput.value.trim()) return;
  session.createGroup(groupNameInput.value);
  showGroupDialog.value = false;
};
const cancelCreateGroup = () => {
  showGroupDialog.value = false;
};

// --- 主机列表导出（JSON 格式，含凭据明文；明文仅在预览弹窗内存驻留，关闭即清空） ---
/**
 * 是否存在远程（SSH）主机：一台都没有时不展示导出入口。
 * 本机 shell 是后端按已安装项自动 seed 的条目，只有它们时导出没有意义；
 * hostGroups 是分组树，需递归到子分组，不能用只扫顶层的 allHosts。
 */
const hasRemoteHosts = computed(() => {
  const walk = (groups: HostGroup[]): boolean =>
    groups.some((g) => g.hosts.some((h) => h.hostType === "ssh") || walk(g.children ?? []));
  return walk(session.hostGroups);
});
const showHostExport = ref(false);
const hostExportText = ref("");
const hostExportBusy = ref(false);
/** 提示条数：按顶层主机项计数，解析失败退回 0 */
const hostExportCount = computed(() => {
  if (!hostExportText.value) return 0;
  try {
    const parsed: unknown = JSON.parse(hostExportText.value);
    return Array.isArray(parsed) ? parsed.length : 0;
  } catch {
    return 0;
  }
});

/** 打开导出：后端读库并把加密存储里的凭据合并进导出文本；空列表直接提示、不弹窗 */
const openHostExport = async () => {
  if (hostExportBusy.value) return;
  hostExportBusy.value = true;
  try {
    const text = await session.exportHostsJson();
    if (!text) {
      showTip(t("sessions.hostExportEmpty"));
      return;
    }
    hostExportText.value = text;
    showHostExport.value = true;
  } catch (e) {
    showTip(t("sessions.hostExportFailed", { msg: String(e) }));
  } finally {
    hostExportBusy.value = false;
  }
};

const closeHostExport = () => {
  showHostExport.value = false;
  hostExportText.value = ""; // 关闭即清空明文预览，减少驻留
};

/** 写剪贴板走 Rust 原生命令，避开 WebView 剪贴板权限弹窗 */
const copyHostExport = async () => {
  try {
    await invoke("write_clipboard_text", { text: hostExportText.value });
    showTip(t("sessions.hostExportCopied", { count: hostExportCount.value }));
    closeHostExport();
  } catch (e) {
    showTip(t("sessions.hostExportFailed", { msg: String(e) }));
  }
};

const saveHostExport = async () => {
  try {
    const path = await saveFileDialog({
      defaultPath: "mytermbuddy-hosts.json",
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (!path) return;
    await session.saveHostsExportJson(path);
    showTip(t("sessions.hostExportSaved", { path }));
    closeHostExport();
  } catch (e) {
    showTip(t("sessions.hostExportFailed", { msg: String(e) }));
  }
};

// --- 操作提示（导出成功 / 失败等瞬时反馈） ---
const tip = ref("");
let tipTimer: number | undefined;
const showTip = (m: string) => {
  tip.value = m;
  window.clearTimeout(tipTimer);
  tipTimer = window.setTimeout(() => (tip.value = ""), 3000);
};

// --- 折叠/展开所有：两种状态切换（全折叠时按钮变为「展开所有」） ---
const allCollapsed = computed(
  () =>
    collapsed.groups &&
    collapsed.connections &&
    session.areAllGroupsCollapsed() &&
    session.connectionTreeHosts.every((h) => !isExpanded(h.id)),
);
const toggleAll = () => {
  if (allCollapsed.value) {
    collapsed.groups = false;
    collapsed.connections = false;
    session.expandAllGroups();
    setAllHostsExpanded(true);
  } else {
    collapsed.groups = true;
    collapsed.connections = true;
    session.collapseAllGroups();
    setAllHostsExpanded(false);
  }
};

/** 拖到树空白区（根级）：分组提到根级末尾；主机提到其顶层祖先分组（见 moveNodeToRoot） */
const onDropRoot = (e: DragEvent) => {
  const nid = e.dataTransfer?.getData("text/node-id");
  const ntype = e.dataTransfer?.getData("text/node-type") as "host" | "group" | undefined;
  session.setDragOver(null);
  session.setDragging(null, null);
  if (nid && ntype) session.moveNodeToRoot(nid, ntype);
};

/** 根级空白区拖拽高亮（内部分组块已 stopPropagation，此处仅空白区触发） */
const onDragOverRoot = () => {
  session.setDragOver({ id: session.ROOT_DROP_ID, position: "into" });
};
const onLeaveRoot = () => {
  if (session.dragOver?.id === session.ROOT_DROP_ID) session.setDragOver(null);
};
</script>

<template>
  <div class="session-panel" :class="{ 'is-connections-collapsed': collapsed.connections }">
    <!-- 第一段：主机分组（独立滚动；内容少时高度贴合内容，最多占左栏一半） -->
    <section class="sp-section sp-section--groups" :class="{ 'is-collapsed': collapsed.groups }">
      <div class="sp-head" @click="toggle('groups')">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.groups }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">{{ t("sessions.hostList") }}</span>
        <div class="sp-tools">
          <button class="sp-tool" :title="t('sessions.addHost')" @click.stop="session.requestCreateHost()">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
          </button>
          <button class="sp-tool" :title="t('sessions.newGroup')" @click.stop="openGroupDialog">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M1.5 3.5h4L7 5h7v7.5H1.5z" /><path d="M8 7v4M6 9h4" /></svg>
          </button>
          <button
            v-if="hasRemoteHosts"
            class="sp-tool"
            :disabled="hostExportBusy"
            :title="t('sessions.exportHosts')"
            @click.stop="openHostExport"
          >
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 2v8m0 0l-3-3m3 3l3-3M3 11v2a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1v-2" /></svg>
          </button>
        </div>
      </div>
      <!-- 树空白区也允许放置：拖到根级空白 = 提到最外层（分组→根级末尾；主机→无分组根级列表）
           收起动画由分区网格行高过渡完成，列表本身保持挂载（不再用 v-show 瞬间消失） -->
      <div
        class="sp-list"
        :class="{ 'drop-root': session.dragOver?.id === session.ROOT_DROP_ID }"
        @dragover.prevent="onDragOverRoot"
        @dragleave="onLeaveRoot"
        @drop.prevent="onDropRoot"
      >
        <GroupTree :groups="session.hostGroups" :depth="0" />
      </div>
    </section>

    <!-- 第二段：连接树（原「已连接主机」+「连接」两段整合，主机为父节点、会话为子节点）。
         独立滚动，占据主机分组区之后的剩余高度 -->
    <section
      class="sp-section sp-section--connections"
      :class="{ 'is-collapsed': collapsed.connections }"
    >
      <div class="sp-head" @click="toggle('connections')">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.connections }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">{{ t("sessions.connectionList") }}</span>
        <div class="sp-tools">
          <button class="sp-tool" :title="t('sessions.newBroadcast')" @click.stop="session.showBroadcastDialog = true">
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M9.3 3.1 3.1 5.4H2.3A1.3 1.3 0 0 0 1 6.7v2.6a1.3 1.3 0 0 0 1.3 1.3h.8l6.2 2.3z" />
              <path d="M4.1 10.7v2.1a1 1 0 0 0 1 1h.5a1 1 0 0 0 1-1v-1.5" />
              <path d="M11.4 5.4a3.4 3.4 0 0 1 0 5.2" />
              <path d="M13.2 3.7a6 6 0 0 1 0 8.6" />
            </svg>
          </button>
        </div>
      </div>
      <div class="sp-list">
        <template v-for="node in connectionTree" :key="node.host.id">
          <!-- 父节点：已连接主机；点击展开/折叠并选中。
               选中高亮仅在「折叠」时出现——展开时下方具体会话已可见，高亮落在会话上；
               折叠时才用父节点代表该分组，避免展开态父节点与子会话同时高亮显得重复突兀 -->
          <div
            class="sp-item sp-tree-host"
            :class="{ sel: session.selectedHostId === node.host.id && !isExpanded(node.host.id) }"
            :title="node.host.remark || undefined"
            @click="toggleHost(node.host.id)"
            @contextmenu.prevent.stop="openMenu($event, { kind: 'host', host: node.host })"
          >
            <span class="sp-caret" :class="{ 'is-collapsed': !isExpanded(node.host.id) }">
              <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
            </span>
            <!-- 远程连接断开后仍留在此树中：绿点变红点，提示曾连过但当前不可用 -->
            <span
              class="sp-dot"
              :class="node.host.connected ? 'on' : 'lost'"
              :title="node.host.connected ? t('sessions.connected') : t('sessions.disconnected')"
            />
            <span class="sp-ico" :style="{ color: hostGlyphColor(node.host) }">
              {{ nf(hostGlyph(node.host)) }}
            </span>
            <span class="sp-name">{{ node.host.name }}</span>
            <!-- 主机 tab 显隐开关（会话数 badge 左侧）：隐藏后该主机的 tab 不在主区 TabBar
                 展示标签，仅激活中的 tab 例外（点选连接列表具体会话即临时显示）；
                 张眼=正常展示，闭眼（accent 色）=已隐藏。@click.stop 避免触发主机行选中/折叠 -->
            <button
              v-if="node.host.sessionCount"
              class="sp-hide-tabs"
              :class="{ 'is-hidden': pane.hiddenHostTabs.has(node.host.id) }"
              :title="pane.hiddenHostTabs.has(node.host.id) ? t('sessions.showHostTabs') : t('sessions.hideHostTabs')"
              @click.stop="pane.toggleHostTabsHidden(node.host.id)"
            >
              <svg viewBox="0 0 16 16" aria-hidden="true">
                <path d="M1.5 8s2.7-4.3 6.5-4.3S14.5 8 14.5 8s-2.7 4.3-6.5 4.3S1.5 8 1.5 8z" />
                <circle cx="8" cy="8" r="2.1" />
                <path v-if="pane.hiddenHostTabs.has(node.host.id)" d="M2.5 2.8l10.8 10.4" />
              </svg>
            </button>
            <!-- 会话数 badge：来自 Rust SessionManager session_count -->
            <span v-if="node.host.sessionCount" class="sp-badge">{{ node.host.sessionCount }}</span>
          </div>

          <!-- 子节点：该主机的会话；缩进形成 tree 层级 -->
          <div v-show="isExpanded(node.host.id)" class="sp-tree-children">
            <div
              v-for="s in node.sessions"
              :key="s.id"
              class="sp-item sp-tree-session"
              :class="{ sel: session.selectedSessionId === s.id, 'is-dead': s.dead === true }"
              @click="onSessionClick(s, node.host.id)"
              @dblclick="onSessionDblClick(s, node.host)"
              @contextmenu.prevent.stop="openMenu($event, { kind: 'session', session: s, host: node.host })"
            >
              <!-- 固定标识列：固定在图标左侧；未固定时留空占位，保证各行名字对齐 -->
              <span
                class="sp-pin"
                :title="editingId !== s.id && pinnedStore.isPinned(s.id)
                  ? t('sessions.pinTooltip')
                  : undefined"
              >
                <svg v-if="editingId !== s.id && pinnedStore.isPinned(s.id)" viewBox="0 0 16 16" aria-hidden="true">
                  <path d="M9.5 2.5l4 4-2.6.7-2.4 2.4-.7 2.9-4.2-4.2 2.9-.7 2.4-2.4z" />
                  <path d="M5.6 10.4L2.5 13.5" />
                </svg>
              </span>
              <!-- 会话图标列：复刻 VSCode 资源管理器——子项也保留一列图标，
                   让会话名与主机名对齐，而不是缩到主机图标左侧显得层级错乱 -->
              <span class="sp-ico" :style="{ color: hostGlyphColor(node.host) }">
                {{ nf(hostGlyph(node.host)) }}
              </span>
              <input
                v-if="editingId === s.id"
                v-model="editingName"
                v-focus
                class="sp-rename-input"
                :size="Math.max(4, editingName.length || 4)"
                @click.stop
                @keydown.enter="commitEdit(s)"
                @keydown.esc="cancelEdit"
                @blur="commitEdit(s)"
              />
              <span v-else class="sp-name">{{ sessionLabel(s, node.host) }}</span>
              <!-- 断开标记：远程断线后会话保留在列表（红点），点击激活既有 tab 自动重连 -->
              <span
                v-if="editingId !== s.id && s.dead"
                class="sp-dead-dot"
                :title="t('sessions.deadHint')"
              />
              <!-- 悬停出现的关闭小叉：点击断开该连接（阻止冒泡避免触发选中/改名） -->
              <span
                v-if="editingId !== s.id"
                class="sp-close"
                :title="t('sessions.closeConnection')"
                @click.stop="session.closeSession(s.id)"
              >×</span>
            </div>
            <div v-if="!node.sessions.length" class="sp-empty">{{ t("sessions.noSessionsForHost") }}</div>
          </div>
        </template>
        <div v-if="!connectionTree.length" class="sp-empty">{{ t("sessions.noConnectedHosts") }}</div>
      </div>
    </section>

    <div v-if="tip" class="sp-tip">{{ tip }}</div>
  </div>

  <!-- 连接树右键菜单（Teleport 到 body，固定定位，避免被侧栏滚动容器裁剪） -->
  <Teleport to="body">
    <div
      v-if="ctxMenu"
      ref="ctxMenuEl"
      class="sp-ctx-menu"
      :style="{ left: `${ctxMenu.x}px`, top: `${ctxMenu.y}px` }"
      @contextmenu.prevent
    >
      <template v-if="ctxMenu.target.kind === 'host'">
        <button class="sp-ctx-item" @click="closeHostConnections">{{ t("sessions.closeHostConnections") }}</button>
      </template>
      <template v-else>
        <button class="sp-ctx-item" @click="togglePinConnection">
          {{ pinnedStore.isPinned(ctxMenu.target.session.id) ? t("sessions.unpin") : t("sessions.pin") }}
        </button>
        <button class="sp-ctx-item" @click="renameConnection">{{ t("sessions.rename") }}</button>
        <button class="sp-ctx-item" @click="duplicateConnection">{{ t("sessions.duplicate") }}</button>
        <button class="sp-ctx-item" @click="closeConnection">{{ t("sessions.close") }}</button>
      </template>
    </div>
  </Teleport>

  <!-- 新建分组弹窗 -->
  <Teleport to="body">
    <div v-if="showGroupDialog" class="modal-mask" @click.self="cancelCreateGroup" v-esc-close="cancelCreateGroup">
      <div class="modal">
        <div class="modal-title">{{ t("sessions.newGroup") }}</div>
        <div class="modal-body">
          <p class="modal-desc">{{ t("sessions.groupDialogDesc") }}</p>
          <label class="modal-row">
            <span>{{ t("sessions.groupPath") }}</span>
            <input
              v-model="groupNameInput"
              :placeholder="t('sessions.groupPathPlaceholder')"
              @keyup.enter="confirmCreateGroup"
            />
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="cancelCreateGroup">{{ t("sessions.cancel") }}</button>
          <button class="btn ok" @click="confirmCreateGroup">{{ t("sessions.ok") }}</button>
        </div>
      </div>
    </div>
  </Teleport>

  <!-- 主机列表导出弹窗：JSON 明文（含凭据）仅在此临时展示，关闭即清空 -->
  <Teleport to="body">
    <div v-if="showHostExport" class="modal-mask" @click.self="closeHostExport" v-esc-close="closeHostExport">
      <div class="modal export-modal">
        <div class="modal-title">{{ t("sessions.hostExportTitle") }}</div>
        <div class="modal-body">
          <p class="modal-desc export-warn">{{ t("sessions.hostExportWarning") }}</p>
          <textarea class="export-preview" :value="hostExportText" readonly rows="10" spellcheck="false"></textarea>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="closeHostExport">{{ t("sessions.cancel") }}</button>
          <button class="btn" @click="saveHostExport">{{ t("sessions.hostExportSave") }}</button>
          <button class="btn ok" @click="copyHostExport">{{ t("sessions.hostExportCopy") }}</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>

<style scoped>
/* 会话行悬停时出现的关闭小叉：默认隐藏（opacity 而非 display，始终占位避免行内文字抖动） */
.sp-tree-session .sp-close {
  margin-left: auto;
  flex-shrink: 0;
  width: 16px;
  height: 16px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 3px;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1;
  color: var(--fg-dim);
  opacity: 0;
  transition: opacity 150ms ease;
}
.sp-tree-session:hover .sp-close {
  opacity: 1;
}
.sp-tree-session .sp-close:hover {
  background: var(--border-strong);
  color: var(--fg);
}

/* 固定标识：位于名字左侧常驻显示，配色取主题强调色。
   不设 margin-right：与名字的间距交给 .sp-item 的 gap: 8px，和主机列表图标/文字间距一致 */
.sp-tree-session .sp-pin {
  flex-shrink: 0;
  width: 12px;
  height: 12px;
  display: flex;
  align-items: center;
  color: var(--accent);
}
.sp-tree-session .sp-pin svg {
  width: 100%;
  height: 100%;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
}
/* 固定行的关闭小叉与普通行同一套悬停显隐（.sp-tree-session:hover .sp-close）：
   不再常驻显示，固定取消走右键菜单的「取消固定」入口 */

/* SSH 断开会话：名字降透明 + 红点标记；条目保留在列表中，点击激活既有 tab 自动重连 */
.sp-tree-session.is-dead .sp-name {
  opacity: 0.55;
}
.sp-dead-dot {
  flex-shrink: 0;
  width: 6px;
  height: 6px;
  margin-left: auto;
  border-radius: 50%;
  background: var(--danger);
}
.sp-tree-session.is-dead .sp-close {
  margin-left: 6px;
}

/* 连接树右键菜单：深色浮层，配色全部取自主题 CSS 变量 */
.sp-ctx-menu {
  position: fixed;
  z-index: 2000;
  min-width: 152px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
}

/* 菜单项：整行可点，悬停提亮；不使用手型光标以贴合桌面观感 */
.sp-ctx-item {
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
.sp-ctx-item:hover {
  background: var(--bg-panel);
  color: var(--fg);
}

/* 左侧栏改为「两个分区各自滚动」：容器本身不再整体滚动 */
.session-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow: hidden;
}

/* 分区通用：网格两行（标题 auto / 内容 1fr），标题固定、列表区可收缩滚动。
   收起时内容行直接由 1fr 变 0fr，列表随分区瞬间隐藏——不做高度过渡：
   过渡会让上半段内容在收起过程中被逐帧裁切/挤压，看起来像分组在上下滑动。 */
.session-panel .sp-section {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  grid-template-rows: auto 1fr;
  min-height: 0;
}
.session-panel .sp-section.is-collapsed {
  grid-template-rows: auto 0fr;
}
/* 收起后清掉列表自身上下内边距，避免连接区标题离侧栏底部还差 8px */
.session-panel .sp-section.is-collapsed > .sp-list {
  padding-top: 0;
  padding-bottom: 0;
}

/* 折叠/展开均为瞬时切换：不加 transform，也不加高度过渡，
   避免点击分区标题时整块分组跟着上下滑动。 */

/* 分区头（28px）是标题性质：加一层很弱的中性提亮底，与下方透明子项区分。
   不用 --border 那种实心灰块，避免在深色侧栏里形成割裂的亮条；
   左内边距由 12px 收到 6px，箭头/标题左移，与下层具体分组箭头拉开层级差；
   同时不参与收缩，滚动只发生在下方列表 */
.session-panel .sp-section > .sp-head {
  flex-shrink: 0;
  padding-left: 6px;
  background: var(--hover);
}

/* 主机分组区：高度贴合内容，最多占左栏 50%。
   flex-shrink: 0 是关键——连接内容再多也不能把分组区压小（此前 shrink 为 1，
   连接过多时按比例收缩，导致分组区被「挤占」出现滚动条） */
.session-panel .sp-section--groups {
  flex: 0 0 auto;
  max-height: 50%;
}

/* 列表占满分区剩余高度（超过 max-height 时由该列表内部滚动） */
.session-panel .sp-section--groups .sp-list {
  flex: 1 1 auto;
  overflow-y: auto;
  min-height: 0;
}

/* 连接区：按内容高度、不主动撑满（连接少时列表紧贴分组区下方）；
   空间不足时只收缩自己（flex-shrink: 1），在自身列表内滚动，且不影响分组区高度。
   分区标题之间不再画分隔线：左右侧栏已是圆角卡片，标题用自身弱底色和留白区分即可；
   去掉线条后 FLIP 展开动画也不会再出现「静止横线先到位」的割裂感。 */
.session-panel .sp-section--connections {
  flex: 0 1 auto;
  min-height: 0;
  overflow: hidden;
}

.session-panel .sp-section--connections .sp-list {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
}

/* 连接列表收起时（类 VSCode 视图收起）：标题吸附到侧栏最底端，
   上方「主机列表」顺势撑满剩余空间并在内部滚动，避免中间留一大块空白。
   两者都收起时 margin-top:auto 保证两个标题分别贴顶 / 贴底。 */
.session-panel .sp-section--connections.is-collapsed {
  margin-top: auto;
}
.session-panel.is-connections-collapsed .sp-section--groups {
  max-height: none;
  flex: 1 1 auto;
}

.sp-group {
  margin-bottom: 4px;
}

/* VSCode 风格：分区头部工具按钮（添加主机/新建分组/折叠所有/新建群发）默认隐藏，
   鼠标进入整个分区（标题或列表区域）时淡入，避免入口只在标题上悬停才出现、过于隐蔽 */
.sp-tools {
  opacity: 0;
  transition: opacity 0.12s ease;
}
.sp-section:hover .sp-tools {
  opacity: 1;
}

/* 根级空白放置区高亮：拖到树空白处（提到最外层）时整块描边 */
.sp-list.drop-root {
  box-shadow: inset 0 0 0 1px var(--accent);
  border-radius: 4px;
}

.sp-group-title {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
  padding: 3px 12px;
  cursor: default;
  user-select: none;
}
.sp-group-title:hover {
  color: var(--fg);
}
.sp-group-title:hover .sp-caret {
  color: var(--fg);
}

/* 群发目标勾选框：独立于行选中的自定义复选框 */
.sp-check {
  width: 14px;
  height: 14px;
  flex-shrink: 0;
  border: 1px solid var(--fg-subtle);
  border-radius: 3px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: default;
  transition: background 0.12s ease, border-color 0.12s ease;
}
.sp-check:hover {
  border-color: var(--accent);
}
.sp-check.on {
  background: var(--accent);
  border-color: var(--accent);
}
.sp-check svg {
  width: 10px;
  height: 10px;
  fill: none;
  stroke: var(--bg-base);
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.sp-rename-input {
  flex: 0 1 auto;
  min-width: 60px;
  width: auto;
  background: var(--bg-base);
  border: 1px solid var(--accent);
  border-radius: 4px;
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 2px);
  padding: 1px 4px;
  outline: none;
}

/* 已连接主机项前的 Nerd Fonts 图标（与 GroupTree 主机项一致） */
.sp-ico {
  flex-shrink: 0;
  font-family: var(--nerd-font);
  font-size: var(--ui-font-size);
  color: var(--accent);
  line-height: 1;
}

/* ===== 连接树：主机为父节点、会话为子节点 ===== */
/* 父节点多一个 caret，缩小 gap 让 状态点/图标/名称 不被挤出 */
.sp-tree-host {
  gap: 6px;
  cursor: default;
}
.sp-tree-host .sp-caret {
  flex-shrink: 0;
}
.sp-tree-host:hover .sp-caret {
  color: var(--fg);
}

/* 主机行 tab 显隐按钮（会话数 badge 左侧）：margin-left:auto 与 badge 一起推到行右端；
   张眼=正常展示，闭眼（accent 色）=该主机 tab 已从 TabBar 隐藏 */
.sp-hide-tabs {
  margin-left: auto;
  flex-shrink: 0;
  width: 13px;
  height: 13px;
  padding: 0;
  border: none;
  background: none;
  color: var(--fg-dim);
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}
.sp-hide-tabs svg {
  width: 100%;
  height: 100%;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.3;
  stroke-linecap: round;
}
.sp-hide-tabs:hover {
  color: var(--fg);
}
.sp-hide-tabs.is-hidden {
  color: var(--accent);
}
/* 全局 .sp-badge 用 margin-left:auto 推右；按钮出现后两个 auto 会平分剩余空间，
   故主机行内 badge 归零、紧随按钮（按钮的 auto 承担推右职责） */
.sp-tree-host .sp-badge {
  margin-left: 0;
}

/* 子节点容器：复刻 VSCode 树形缩进
   - 引导线用绝对定位固定在 x=20px（分区左内边距 12 + 折叠箭头 16/2），与主机 caret 中心对齐；
   - 子项内容整体缩进到 28px（基础 12px + 一级 16px），与引导线保持 8px 间距，并保留「固定 + 图标」两列；
   - 图标列固定 16px，与主机行图标列对齐，使会话名正好落在主机名下方（VSCode 父子标签对齐效果）。
   折叠主机时容器随 v-show 隐藏，引导线一并收起，不会残留。 */
.sp-tree-children {
  position: relative;
}
.sp-tree-children::before {
  content: "";
  position: absolute;
  left: 20px;
  top: 0;
  bottom: 0;
  width: 1px;
  background: var(--border-strong);
  pointer-events: none;
}
/* 子项图钉列距引导线 6px，与主机列表「引导线→图标」间距一致；
   避免具体连接名字右侧留大片空白 */
.sp-tree-children .sp-item,
.sp-tree-children .sp-empty {
  padding-left: 28px;
}
/* 主机行与图标列固定宽度：让子项图标列能与主机图标列严格对齐 */
.sp-tree-host .sp-ico,
.sp-tree-session .sp-ico {
  flex: none;
  width: 16px;
  text-align: center;
}
.sp-tree-session .sp-ico {
  font-size: calc(var(--ui-font-size) - 1px);
  opacity: 0.9;
}

/* 导出 / 失败等瞬时提示：贴侧栏底部，不挤压上方两个分区（flex-shrink: 0） */
.sp-tip {
  flex-shrink: 0;
  padding: 4px 12px 8px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--success);
  word-break: break-all;
}

/* 导出预览弹窗：加宽以容纳格式化 JSON，警示文案用 warning 色强调含明文凭据 */
.export-modal {
  width: 560px;
  max-width: 90vw;
}
.export-warn {
  color: var(--warning);
}
.export-preview {
  width: 100%;
  box-sizing: border-box;
  resize: vertical;
  background: var(--bg-base);
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  color: var(--fg);
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 2px);
  padding: 8px;
  outline: none;
}
</style>
