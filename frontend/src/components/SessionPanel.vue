<script setup lang="ts">
/**
 * SessionPanel —— 会话管理两段式面板（类 VSCode 资源管理器）
 *
 * 第一段：主机分组（按环境组织，像文件夹分组，可折叠）
 * 第二段：连接树（原「已连接主机」+「连接」两段整合）——已连接主机为父节点，
 *         展开后列出该主机的会话子节点；点击会话 → 主窗体切到该会话
 */
import { computed, reactive, ref, watch, onMounted, onUnmounted } from "vue";
import { usePaneStore } from "../stores/paneStore";
import { useSessionStore, type Host, type Session } from "../stores/sessionStore";
import { useConfigStore } from "../stores/configStore";
import { usePinnedStore } from "../stores/pinnedStore";
import GroupTree from "./GroupTree.vue";
import { hostGlyph, hostGlyphColor, nf } from "../nerdIcons";

const session = useSessionStore();
const pane = usePaneStore();
const cfg = useConfigStore();
const pinnedStore = usePinnedStore();
// 两段折叠状态（false=展开，true=折叠），类 VSCode 资源管理器分区
const collapsed = reactive({ groups: false, connections: false });
const toggle = (key: "groups" | "connections") => {
  collapsed[key] = !collapsed[key];
};

/** 连接树：主机父节点 + 该主机的会话子节点（一次 computed 生成，避免模板重复查询） */
const connectionTree = computed(() =>
  session.connectedHostList.map((h) => ({ host: h, sessions: session.hostSessions(h.id) })),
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
  for (const h of session.connectedHostList) expandedHosts[h.id] = value;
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
  editingId.value = null;
};
const cancelEdit = () => {
  editingId.value = null;
};

// --- 连接树右键菜单：主机 = 关闭该主机全部连接；连接 = 关闭 / 复制 / 重命名 ---
/** 菜单目标：主机父节点或某个具体连接（host 完整对象供「复制」复用其 shell/ssh 配置） */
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
  // 会话菜单 4 项（钉住/取消钉住 + 重命名 + 复制 + 关闭），主机菜单 1 项
  const MENU_H = target.kind === "host" ? 40 : 144;
  ctxMenu.value = {
    x: Math.min(e.clientX, window.innerWidth - MENU_W - 8),
    y: Math.min(e.clientY, window.innerHeight - MENU_H - 8),
    target,
  };
};

/** 关闭主机的全部连接：终端 tab 与后端 PTY 一并关闭（复用删除主机所用的清理路径） */
const closeHostConnections = () => {
  const t = ctxMenu.value?.target;
  closeMenu();
  if (t?.kind !== "host") return;
  pane.closeHostTabs(t.host.id);
};

/** 关闭单个连接：store 内按 tab.id / sessionId 统一定位 */
const closeConnection = () => {
  const t = ctxMenu.value?.target;
  closeMenu();
  if (t?.kind !== "session") return;
  session.closeSession(t.session.id);
};

/** 复制连接：按同一主机配置再开一个终端 tab（本地 shell / SSH 参数沿用 Host） */
const duplicateConnection = () => {
  const t = ctxMenu.value?.target;
  closeMenu();
  if (t?.kind !== "session") return;
  session.openHostNewTab(t.host);
};

/** 重命名连接：复用连接树的内联改名输入框 */
const renameConnection = () => {
  const t = ctxMenu.value?.target;
  closeMenu();
  if (t?.kind !== "session") return;
  startEdit(t.session);
};

/** 钉住 / 取消钉住连接：钉住后保存该 tab 的类型、所在目录与名字，下次启动自动恢复。
 *  会话 id 统一取 session.id（本地会话 = tab.id，SSH 会话 = tab.sessionId，pin 内部两者都匹配） */
const togglePinConnection = () => {
  const t = ctxMenu.value?.target;
  closeMenu();
  if (t?.kind !== "session") return;
  if (pinnedStore.isPinned(t.session.id)) pinnedStore.unpinSession(t.session.id);
  else pinnedStore.pinSession(t.session.id);
};

/**
 * 「已钉住」管理区：固定收藏的快照常驻磁盘，会话关闭后连接树里不再有该节点，
 * 因此需要独立入口查看全部钉住项、按快照 id 恢复打开或取消钉住。
 * 快照顺序即钉住顺序；恢复失败（主机已删）时保留快照并提示。
 */
const pinnedList = computed(() => pinnedStore.pinned);
/** 快照对应的主机是否仍存在（主机已删时恢复按钮禁用，只能取消钉住） */
const pinnedHostAlive = (hostId: string): boolean => !!session.findHostById(hostId);
const pinnedHostName = (hostId: string): string => session.findHostById(hostId)?.name ?? "主机已删除";
/** 从管理区恢复单条钉住：恢复后激活对应 tab 并同步连接树选中态（新增与复用已开 tab 走同一路径） */
const restorePinned = (id: string) => {
  const sid = pinnedStore.restorePinById(id);
  if (!sid) return;
  const hit = pane.collectTabs().find((x) => x.tab.sessionId === sid || x.tab.id === sid);
  if (hit) pane.activateTab(hit.paneId, hit.tab.id);
  session.selectSession(sid);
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

// --- 折叠/展开所有：两种状态切换（全折叠时按钮变为「展开所有」） ---
const allCollapsed = computed(
  () =>
    collapsed.groups &&
    collapsed.connections &&
    session.areAllGroupsCollapsed() &&
    session.connectedHostList.every((h) => !isExpanded(h.id)),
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
  <div class="session-panel">
    <!-- 第一段：主机分组（独立滚动；内容少时高度贴合内容，最多占左栏一半） -->
    <section class="sp-section sp-section--groups">
      <div class="sp-head" @click="toggle('groups')">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.groups }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">主机列表</span>
        <div class="sp-tools">
          <button class="sp-tool" title="新建连接" @click.stop="session.requestCreateHost()">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
          </button>
          <button class="sp-tool" title="新建分组" @click.stop="openGroupDialog">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M1.5 3.5h4L7 5h7v7.5H1.5z" /><path d="M8 7v4M6 9h4" /></svg>
          </button>
          <button
            class="sp-tool"
            :title="allCollapsed ? '展开所有' : '折叠所有'"
            @click.stop="toggleAll"
          >
            <svg v-if="allCollapsed" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 4l5 5 5-5" /><path d="M3 8l5 5 5-5" /></svg>
            <svg v-else viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8l5-5 5 5" /><path d="M3 12l5-5 5 5" /></svg>
          </button>
        </div>
      </div>
      <!-- 树空白区也允许放置：拖到根级空白 = 提到最外层（分组→根级末尾；主机→无分组根级列表） -->
      <div
        v-show="!collapsed.groups"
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
    <section class="sp-section sp-section--connections">
      <div class="sp-head" @click="toggle('connections')">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.connections }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">连接列表</span>
      </div>
      <div v-show="!collapsed.connections" class="sp-list">
        <template v-for="node in connectionTree" :key="node.host.id">
          <!-- 父节点：已连接主机；点击展开/折叠并选中。
               选中高亮仅在「折叠」时出现——展开时下方具体会话已可见，高亮落在会话上；
               折叠时才用父节点代表该分组，避免展开态父节点与子会话同时高亮显得重复突兀 -->
          <div
            class="sp-item sp-tree-host"
            :class="{ sel: session.selectedHostId === node.host.id && !isExpanded(node.host.id) }"
            @click="toggleHost(node.host.id)"
            @contextmenu.prevent.stop="openMenu($event, { kind: 'host', host: node.host })"
          >
            <span class="sp-caret" :class="{ 'is-collapsed': !isExpanded(node.host.id) }">
              <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
            </span>
            <span class="sp-dot on" />
            <span class="sp-ico" :style="{ color: hostGlyphColor(node.host) }">
              {{ nf(hostGlyph(node.host)) }}
            </span>
            <span class="sp-name">{{ node.host.name }}</span>
            <!-- 会话数 badge：来自 Rust SessionManager session_count -->
            <span v-if="node.host.sessionCount" class="sp-badge">{{ node.host.sessionCount }}</span>
          </div>

          <!-- 子节点：该主机的会话；缩进形成 tree 层级 -->
          <div v-show="isExpanded(node.host.id)" class="sp-tree-children">
            <div
              v-for="s in node.sessions"
              :key="s.id"
              class="sp-item sp-tree-session"
              :class="{ sel: session.selectedSessionId === s.id }"
              @click="onSessionClick(s, node.host.id)"
              @dblclick="onSessionDblClick(s, node.host)"
              @contextmenu.prevent.stop="openMenu($event, { kind: 'session', session: s, host: node.host })"
            >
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
              <span v-else class="sp-name">{{ s.name }}</span>
              <!-- 钉住标识：该连接已钉住（下次启动自动恢复），常驻显示 -->
              <span
                v-if="editingId !== s.id && pinnedStore.isPinned(s.id)"
                class="sp-pin"
                title="已钉住：固定收藏此连接的目录与名字，下次启动自动恢复；关闭标签或断线不会解除"
              >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                  <path d="M9.5 2.5l4 4-2.6.7-2.4 2.4-.7 2.9-4.2-4.2 2.9-.7 2.4-2.4z" />
                  <path d="M5.6 10.4L2.5 13.5" />
                </svg>
              </span>
              <!-- 悬停出现的关闭小叉：点击断开该连接（阻止冒泡避免触发选中/改名） -->
              <span
                v-if="editingId !== s.id"
                class="sp-close"
                title="关闭连接"
                @click.stop="session.closeSession(s.id)"
              >×</span>
            </div>
            <div v-if="!node.sessions.length" class="sp-empty">该主机暂无会话</div>
          </div>
        </template>
        <div v-if="!connectionTree.length" class="sp-empty">无已连接主机</div>
      </div>
    </section>

    <!-- 第三段：已钉住（固定收藏）：快照常驻，会话关闭后仍在这里，可恢复打开或取消钉住 -->
    <section class="sp-section sp-section--pinned">
      <div class="sp-head">
        <span class="sp-caret sp-caret--static">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true">
            <path d="M9.5 2.5l4 4-2.6.7-2.4 2.4-.7 2.9-4.2-4.2 2.9-.7 2.4-2.4z" />
            <path d="M5.6 10.4L2.5 13.5" />
          </svg>
        </span>
        <span class="sp-head-title">已钉住</span>
        <span v-if="pinnedList.length" class="sp-badge">{{ pinnedList.length }}</span>
      </div>
      <div class="sp-list">
        <div
          v-for="item in pinnedList"
          :key="item.id"
          class="sp-item sp-pinned-item"
          :title="`${item.title} · ${pinnedHostName(item.hostId)}${item.cwd ? ' · ' + item.cwd : ''}`"
        >
          <span class="sp-pin sp-pin--list">
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M9.5 2.5l4 4-2.6.7-2.4 2.4-.7 2.9-4.2-4.2 2.9-.7 2.4-2.4z" />
              <path d="M5.6 10.4L2.5 13.5" />
            </svg>
          </span>
          <span class="sp-name">{{ item.title }}</span>
          <span class="sp-pinned-host">{{ pinnedHostName(item.hostId) }}</span>
          <button
            v-if="pinnedHostAlive(item.hostId)"
            class="sp-pinned-action"
            title="恢复打开"
            @click="restorePinned(item.id)"
          >↗</button>
          <button
            class="sp-pinned-action sp-pinned-action--danger"
            title="取消钉住"
            @click="pinnedStore.unpinById(item.id)"
          >×</button>
        </div>
        <div v-if="!pinnedList.length" class="sp-empty">暂无钉住的连接</div>
      </div>
    </section>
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
        <button class="sp-ctx-item" @click="closeHostConnections">关闭主机连接</button>
      </template>
      <template v-else>
        <button class="sp-ctx-item" @click="togglePinConnection">
          {{ pinnedStore.isPinned(ctxMenu.target.session.id) ? "取消钉住" : "钉住" }}
        </button>
        <button class="sp-ctx-item" @click="renameConnection">重命名</button>
        <button class="sp-ctx-item" @click="duplicateConnection">复制</button>
        <button class="sp-ctx-item" @click="closeConnection">关闭</button>
      </template>
    </div>
  </Teleport>

  <!-- 新建分组弹窗 -->
  <Teleport to="body">
    <div v-if="showGroupDialog" class="modal-mask" @click.self="cancelCreateGroup">
      <div class="modal">
        <div class="modal-title">新建分组</div>
        <div class="modal-body">
          <p class="modal-desc">新建一个主机分组（如按环境、按业务划分），用于归类主机。支持用「/」定义多级分组，例如 <code>环境/区域/集群</code>。</p>
          <label class="modal-row">
            <span>路径</span>
            <input
              v-model="groupNameInput"
              placeholder="如 生产环境/华东/Web 或 测试环境"
              @keyup.enter="confirmCreateGroup"
            />
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="cancelCreateGroup">取消</button>
          <button class="btn ok" @click="confirmCreateGroup">确定</button>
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

/* 钉住标识：跟随名字右侧常驻显示，配色取主题强调色 */
.sp-tree-session .sp-pin {
  flex-shrink: 0;
  width: 12px;
  height: 12px;
  margin-left: 4px;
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
/* 已钉住的行：关闭小叉始终显示（钉住行常需要取消入口，不用等悬停） */
.sp-tree-session:has(.sp-pin) .sp-close {
  opacity: 0.55;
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

/* 分区通用：竖向 flex 容器，标题固定、列表区可收缩滚动 */
.session-panel .sp-section {
  display: flex;
  flex-direction: column;
  min-height: 0;
}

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
   空间不足时只收缩自己（flex-shrink: 1），在自身列表内滚动，且不影响分组区高度 */
.session-panel .sp-section--connections {
  flex: 0 1 auto;
  min-height: 0;
  overflow: hidden;
  border-bottom: none;
}

.session-panel .sp-section--connections .sp-list {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
}

/* 已钉住区：固定收藏的常驻入口，高度贴合内容、最多占左栏 30%；
   空间不足时自身列表滚动，不像连接区那样被其它分区挤占到底部不可见 */
.session-panel .sp-section--pinned {
  flex: 0 1 auto;
  min-height: 0;
  max-height: 30%;
  overflow: hidden;
  border-top: 1px solid var(--border);
}
.session-panel .sp-section--pinned .sp-list {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
}
/* 静态 caret：该分区不可折叠，仅用图钉代替箭头保持与其它分区头视觉一致 */
.sp-caret--static {
  color: var(--accent);
}
/* 钉住项：图钉 + 名字 + 主机名（弱化），右侧恢复/取消按钮悬停才显形 */
.sp-pinned-item {
  gap: 4px;
}
.sp-pin--list {
  width: 12px;
  height: 12px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  color: var(--accent);
}
.sp-pin--list svg {
  width: 100%;
  height: 100%;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.sp-pinned-host {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
.sp-pinned-action {
  flex-shrink: 0;
  width: 16px;
  height: 16px;
  padding: 0;
  border: 0;
  border-radius: 3px;
  background: transparent;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1;
  cursor: pointer;
  opacity: 0;
  transition: opacity 150ms ease;
}
.sp-pinned-item:hover .sp-pinned-action {
  opacity: 1;
}
.sp-pinned-action:hover {
  background: var(--border-strong);
  color: var(--fg);
}
.sp-pinned-action--danger:hover {
  color: var(--error-fg, var(--fg));
}

.sp-group {
  margin-bottom: 4px;
}

/* VSCode 风格：分区头部工具按钮（新建连接/新建分组/折叠所有）默认隐藏，鼠标悬停分区头时淡入 */
.sp-tools {
  opacity: 0;
  transition: opacity 0.12s ease;
}
.sp-head:hover .sp-tools {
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

/* 子节点容器：左侧引导线（类 VSCode 树），子项相对父节点缩进一级 */
.sp-tree-children {
  margin-left: 19px;
  border-left: 1px solid var(--border);
}
/* 子项文字对齐到父节点图标列（父节点 caret+状态点之后），形成清晰的父子层次 */
.sp-tree-children .sp-item,
.sp-tree-children .sp-empty {
  padding-left: 32px;
}
</style>
