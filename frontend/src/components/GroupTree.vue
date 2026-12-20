<script setup lang="ts">
/**
 * GroupTree —— 递归渲染主机分组树（类 VSCode 文件夹，支持多层嵌套）
 *
 * 层级基准：面板分区头「主机列表」是第 0 级，顶层具体分组（本地环境/测试…）
 * 只比分区头多缩进 8px，能看出上下级即可；分组下的主机再退 16px，
 * 给子项引导线与主机图标之间留出间距。
 * 每个分组展开后，子项区域左侧有一条与该分组折叠箭头中心对齐的贯穿竖线，
 * 折叠时随子项一起隐藏；多层分组各自成线，形成树形层级引导。
 * 折叠状态来自 sessionStore.collapsedGroups（按 id 记录）。
 */
import { ref, onMounted, onUnmounted } from "vue";
import { useSessionStore, ROOT_GROUP_ID, LOCAL_ENV_GROUP, groupDisplayName } from "../stores/sessionStore";
import type { Host, HostGroup, DropPosition } from "../stores/sessionStore";
import { hostGlyph, hostGlyphColor, nf } from "../theme/nerdIcons";
import { t } from "../lib/i18n";

defineOptions({ name: "GroupTree" });
defineProps<{ groups: HostGroup[]; depth: number }>();
const session = useSessionStore();

/** 根级主机（无分组）的左内边距：比分组内主机更靠左，表示不属于任何分组 */
const ROOT_HOST_INDENT = 12;
/** 无分组容器只承载主机，不渲染折叠箭头与分组标题 */
const isRootGroup = (g: HostGroup): boolean => g.id === ROOT_GROUP_ID;

/** 顶层具体分组缩进：比分区头（6px）多 8px，恰好能看出上下级 */
const GROUP_INDENT = 14;
/** 分组下主机缩进：比分组多 16px，让引导线与主机图标分开不重叠 */
const HOST_INDENT = 30;
/** 每多嵌一层分组的递进量 */
const INDENT_STEP = 10;
/** 折叠箭头宽 16px，中心距其左边缘 8px；引导线据此对齐箭头中心 */
const CARET_CENTER = 8;

/**
 * 第一段「主机列表」单击主机：仅更新选中态（高亮），不联动切换主区会话。
 * 开终端仍用双击 / 右键「打开」。
 * 这里手写双击识别而不用 @dblclick：浏览器在「快速连续多次点击」时只在第二下派发
 * dblclick，连续双击同一主机时后一组点击拿不到 dblclick，表现为只能建出一个会话。
 * 以 500ms 内的同主机两次点击为一组，每组都触发一次新建，即可连续开多个会话。
 */
const DOUBLE_CLICK_MS = 500;
let lastClickHostId = "";
let lastClickAt = 0;
const onHostClick = (h: Host) => {
  session.selectHost(h.id);
  const now = performance.now();
  if (lastClickHostId === h.id && now - lastClickAt <= DOUBLE_CLICK_MS) {
    // 成对消费后重置，下一次点击重新计一组（连续三次以上点击也能稳定两两触发）
    lastClickHostId = "";
    lastClickAt = 0;
    openHost(h);
    return;
  }
  lastClickHostId = h.id;
  lastClickAt = now;
};

/**
 * 双击 / 右键「打开」= 为主机开一个「新终端」（永远新建独立 tab，可开多个，与 SSH 一致）。
 * 同时：选中该主机 → 首次打开时它自动出现在第二段「连接树」并展开；
 *       选中新会话 → 连接树中该主机节点下立即列出会话子项（多个 tab 即多条），供点击切换。
 * shell 种类随 tab 透传到 create_session，确保启动正确 shell。
 */
const openHost = (h: Host) => {
  // 统一走 store 的 openHostNewTab（内部显式构造 ssh 对象，避免回退本地 shell）
  session.openHostNewTab(h);
};

// --- 右键菜单：主机与分组共用一套浮层，用 kind 区分 ---
type CtxMenuState =
  | { kind: "host"; x: number; y: number; host: Host }
  | { kind: "group"; x: number; y: number; group: HostGroup };
const ctxMenu = ref<CtxMenuState | null>(null);
const onHostContextMenu = (e: MouseEvent, h: Host) => {
  // 右键先选中该主机，避免弹出菜单后底下看不出操作对象
  e.preventDefault();
  session.selectHost(h.id);
  ctxMenu.value = { kind: "host", x: e.clientX, y: e.clientY, host: h };
};
/** 分组右键：根容器不提供删除；菜单只含「删除分组」 */
const onGroupContextMenu = (e: MouseEvent, g: HostGroup) => {
  e.preventDefault();
  if (isRootGroup(g)) return;
  ctxMenu.value = { kind: "group", x: e.clientX, y: e.clientY, group: g };
};
/** 本地环境分组由本机 shell 自动生成，不允许删除 */
const isLocalEnvGroup = (g: HostGroup) => g.name === LOCAL_ENV_GROUP;
/** 统计分组子树内的主机数（含子分组），用于删除前提示 */
const countGroupHosts = (g: HostGroup): number =>
  g.hosts.length + (g.children ?? []).reduce((n, c) => n + countGroupHosts(c), 0);
/** 删除分组：有主机时二选一（主机上移 / 连同主机删除），删除前给出对应确认 */
const deleteGroupCtx = (g: HostGroup, deleteHosts = false) => {
  const count = countGroupHosts(g);
  const tip =
    count === 0
      ? t("groupTree.confirmDeleteEmpty", { name: groupDisplayName(g.name) })
      : deleteHosts
        ? t("groupTree.confirmDeleteGroupWithHosts", { name: groupDisplayName(g.name), count })
        : t("groupTree.confirmDeleteGroupMoveHosts", { name: groupDisplayName(g.name), count });
  if (!window.confirm(tip)) return;
  session.deleteGroup(g.id, { deleteHosts });
};
const closeCtxMenu = () => {
  ctxMenu.value = null;
};

/** 右键「删除」：二次确认后真正删除（清分组树 + 关 tab + 同步后端） */
const deleteHostCtx = (h: Host) => {
  if (window.confirm(t("groupTree.confirmDeleteHost", { name: h.name }))) {
    session.deleteHost(h.id);
  }
};

/** 快速重命名：右键菜单进入内联输入，Enter/失焦提交，Esc 取消 */
const vFocus = {
  mounted: (el: HTMLInputElement) => {
    el.focus();
    el.select();
  },
};
const editingHostId = ref<string | null>(null);
const editingName = ref("");
const renameInputEl = ref<HTMLInputElement | null>(null);
const startRename = (h: Host) => {
  editingHostId.value = h.id;
  editingName.value = h.name;
};
const commitRename = () => {
  const id = editingHostId.value;
  if (!id) return;
  session.renameHost(id, editingName.value);
  editingHostId.value = null;
};
const cancelRename = () => {
  editingHostId.value = null;
};
/** 点击输入框以外任意位置：提交并退出编辑（点空白区域不一定触发 input 的 blur） */
const onGlobalPointerDown = (e: PointerEvent) => {
  if (!editingHostId.value) return;
  const el = renameInputEl.value;
  if (el && e.target instanceof Node && el.contains(e.target)) return;
  commitRename();
};
onMounted(() => window.addEventListener("pointerdown", onGlobalPointerDown, true));
onUnmounted(() => {
  window.removeEventListener("pointerdown", onGlobalPointerDown, true);
  commitRename(); // 面板收起/组件卸载时若仍在改名，保存当前输入
});

// --- 拖拽：主机 / 分组 可在分组间移动、嵌套、上下重排 ---
// 拖拽源在 dataTransfer 写入 node-id + node-type；放置目标分两种：
//  - 落在分组「区块」上（标题/项目之外的空白处）= 嵌套进该分组（into）
//  - 落在分组标题 / 主机项上，按光标在元素上/下半区 = 作为同级 before/after（上下重排）
const onDragStart = (e: DragEvent, id: string, type: "host" | "group") => {
  if (!e.dataTransfer) return;
  e.dataTransfer.setData("text/node-id", id);
  e.dataTransfer.setData("text/node-type", type);
  // Firefox 需要 text/plain 才会真正发起拖拽，兜底写入
  e.dataTransfer.setData("text/plain", id);
  e.dataTransfer.effectAllowed = "move";
  // 记住拖拽源（dragover 阶段 dataTransfer 不可读类型，提取判定需要）
  session.setDragging(id, type);
};

const onDragEnd = () => {
  session.setDragOver(null);
  session.setDragging(null, null);
};

/** 按光标在元素的上/下半区判定 before / after（用于同级插入重排） */
const positionFromEvent = (e: DragEvent): DropPosition => {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  return e.clientY < r.top + r.height / 2 ? "before" : "after";
};

/** 分组块内的放置位置：
 *  - 拖拽源（host/group）已处于目标组内（host 的父分组 / group 的祖先）→ 提取为同级前/后（before/after）
 *  - 标题区（含空分组，整块即标题）→ 嵌套进该分组（into）
 *  - 分组体的上/下边缘（15% 带）→ 同级 before/after（上下重排）
 *  - 其余（分组体内部）→ 嵌套（into）
 * 这样「把 A 分组拖到 B 分组上」默认成子分组；把已嵌套的 A 拖回 B 上则被「提取」为 B 的同级。 */
const computeGroupPosition = (e: DragEvent, targetId: string): DropPosition => {
  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
  const mid = rect.top + rect.height / 2;
  const targetEl = e.target as HTMLElement;
  const onTitle = !!targetEl.closest(".sp-group-title");
  // 主机源：拖回自己父分组的标题 = 提取到上一层（组内空白仍按常规判定，避免放回原组误触提取）
  if (onTitle && session.draggingType === "host" && session.draggingId) {
    const parent = session.parentGroupOf(session.draggingId);
    if (parent?.id === targetId) return e.clientY < mid ? "before" : "after";
  }
  // 分组源已处于目标组的祖先链内 → 拖到该组任意位置即视为「提出到同级」
  if (session.draggingType === "group" && session.draggingId && session.isDescendant(targetId, session.draggingId)) {
    return e.clientY < mid ? "before" : "after";
  }
  if (onTitle) return "into";
  const r = (e.clientY - rect.top) / rect.height;
  if (r < 0.15) return "before";
  if (r > 0.85) return "after";
  return "into";
};

// 分组区块（标题/项目之外）= 嵌套进该分组（或边缘/提取重排，见 computeGroupPosition）；
// 无分组容器没有标题与边缘语义，一律按 into 处理，拖进去即变成无分组主机
const onDragOverGroup = (e: DragEvent, id: string) => {
  e.preventDefault();
  if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
  const position: DropPosition = id === ROOT_GROUP_ID ? "into" : computeGroupPosition(e, id);
  session.setDragOver({ id, position });
};

// 分组标题 / 主机项 = 同级前/后插入（上下重排）；.stop 阻止冒泡到父分组，避免父也高亮
const onDragOverPos = (e: DragEvent, id: string) => {
  e.preventDefault();
  e.stopPropagation();
  if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
  session.setDragOver({ id, position: positionFromEvent(e) });
};

const onGroupLeave = (e: DragEvent, id: string) => {
  // 仅当真正离开本分组（而非进入其内部子分组）才清除高亮
  const cur = e.currentTarget as Node;
  const rel = e.relatedTarget as Node | null;
  if (rel && cur.contains(rel)) return;
  if (session.dragOver?.id === id) session.setDragOver(null);
};

// drop 一律采用 dragover 时高亮的 position（所见即所得）：
// drop 事件里 e.target / 拖拽态可能与 dragover 不同，重算会造成「高亮 before、落地 into」分裂
const posFromDragOver = (id: string): DropPosition | null => {
  return session.dragOver?.id === id ? session.dragOver.position : null;
};

const onDropGroup = (e: DragEvent, id: string) => {
  e.preventDefault();
  e.stopPropagation();
  const nid = e.dataTransfer?.getData("text/node-id");
  const ntype = e.dataTransfer?.getData("text/node-type") as "host" | "group" | undefined;
  // 先取高亮位置再清状态（computeGroupPosition 依赖 draggingId，清空后重算会失效）
  const pos = posFromDragOver(id) ?? computeGroupPosition(e, id);
  session.setDragOver(null);
  session.setDragging(null, null);
  if (nid && ntype) {
    // 拖到无分组容器 = 回到根级：分组提到根级末尾，主机变成无分组主机；
    // 统一走 moveNodeToRoot，避免分组被嵌进这个不渲染标题的容器里
    if (id === ROOT_GROUP_ID) {
      session.moveNodeToRoot(nid, ntype);
      return;
    }
    session.moveNode(nid, ntype, id, "group", pos);
    // 主机拖拽归类后持久化分组路径（提取/嵌套/同级同理），后端事件回推后前端按新路径重排
    if (ntype === "host") session.setHostGroup(nid, session.hostCurrentPath(nid).join("/"));
  }
};

const onDropPos = (e: DragEvent, id: string, type: "host" | "group") => {
  e.preventDefault();
  e.stopPropagation();
  const nid = e.dataTransfer?.getData("text/node-id");
  const ntype = e.dataTransfer?.getData("text/node-type") as "host" | "group" | undefined;
  const pos = posFromDragOver(id) ?? positionFromEvent(e);
  session.setDragOver(null);
  session.setDragging(null, null);
  if (nid && ntype) {
    session.moveNode(nid, ntype, id, type, pos);
    // 主机拖拽归类后持久化分组路径（同级重排也适用：同一分组内位置变化无需更新）
    if (ntype === "host") session.setHostGroup(nid, session.hostCurrentPath(nid).join("/"));
  }
};
</script>

<template>
  <div
    v-for="g in groups"
    :key="g.id"
    class="sp-group"
    :class="{
      'drag-over': session.dragOver?.id === g.id && session.dragOver.position === 'into',
      'drop-before': session.dragOver?.id === g.id && session.dragOver.position === 'before',
      'drop-after': session.dragOver?.id === g.id && session.dragOver.position === 'after',
    }"
    :style="{ '--guide-left': GROUP_INDENT + depth * INDENT_STEP + CARET_CENTER + 'px' }"
    @dragenter.prevent.stop="onDragOverGroup($event, g.id)"
    @dragover.prevent.stop="onDragOverGroup($event, g.id)"
    @dragleave="onGroupLeave($event, g.id)"
    @drop.prevent.stop="onDropGroup($event, g.id)"
  >
    <!-- 分区头「主机列表」是第 0 级，具体分组按 depth 递进；
         子项引导线的水平位置由父级 .sp-group 按 depth 统一下发。
         无分组容器没有标题/箭头，主机直接以根级缩进显示 -->
    <div
      v-if="!isRootGroup(g)"
      class="sp-group-title"
      :style="{ paddingLeft: GROUP_INDENT + depth * INDENT_STEP + 'px' }"
      draggable="true"
      @click="session.toggleGroup(g.id)"
      @contextmenu.prevent.stop="onGroupContextMenu($event, g)"
      @dragstart="onDragStart($event, g.id, 'group')"
      @dragend="onDragEnd"
    >
      <span class="sp-caret" :class="{ 'is-collapsed': session.collapsedGroups[g.id] }">
        <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
      </span>
      <span class="sp-group-name">{{ groupDisplayName(g.name) }}</span>
    </div>
    <div
      v-show="isRootGroup(g) || !session.collapsedGroups[g.id]"
      class="sp-group-hosts"
      :class="{ 'is-root': isRootGroup(g) }"
    >
      <div
        v-for="h in g.hosts"
        :key="h.id"
        class="sp-item"
        :class="{
          sel: session.selectedHostId === h.id && !session.suppressHostListHighlight,
          'drop-before': session.dragOver?.id === h.id && session.dragOver.position === 'before',
          'drop-after': session.dragOver?.id === h.id && session.dragOver.position === 'after',
        }"
        :style="{ paddingLeft: (isRootGroup(g) ? ROOT_HOST_INDENT : HOST_INDENT + depth * INDENT_STEP) + 'px' }"
        :draggable="!h.shell"
        :title="h.remark || undefined"
        @click="onHostClick(h)"
        @contextmenu="onHostContextMenu($event, h)"
        @dragstart="onDragStart($event, h.id, 'host')"
        @dragend="onDragEnd"
        @dragover.prevent.stop="onDragOverPos($event, h.id)"
        @drop.prevent.stop="onDropPos($event, h.id, 'host')"
      >
        <span class="sp-ico" :style="{ color: hostGlyphColor(h) }">{{ nf(hostGlyph(h)) }}</span>
        <input
          v-if="editingHostId === h.id"
          v-model="editingName"
          v-focus
          ref="renameInputEl"
          class="sp-rename-input"
          :size="Math.max(4, editingName.length || 4)"
          @click.stop
          @dblclick.stop
          @keydown.enter.stop.prevent="commitRename"
          @keydown.esc.stop.prevent="cancelRename"
          @blur="commitRename"
        />
        <span v-else class="sp-name">{{ h.name }}</span>
      </div>
      <GroupTree v-if="g.children && g.children.length" :groups="g.children" :depth="depth + 1" />
    </div>
  </div>

  <!-- 右键菜单：主机（重命名/编辑/复制/打开/删除）与分组（删除分组）共用 -->
  <Teleport to="body">
    <div
      v-if="ctxMenu"
      class="ctx-backdrop"
      @click="closeCtxMenu"
      @contextmenu.prevent="closeCtxMenu"
    >
      <div
        class="ctx-menu"
        :style="{ left: ctxMenu.x + 'px', top: ctxMenu.y + 'px' }"
        @click.stop
      >
        <template v-if="ctxMenu.kind === 'host'">
          <div class="ctx-item" @click="openHost(ctxMenu.host); closeCtxMenu()">{{ t("groupTree.open") }}</div>
          <div class="ctx-item" @click="startRename(ctxMenu.host); closeCtxMenu()">{{ t("groupTree.rename") }}</div>
          <div class="ctx-item" @click="session.openEditHost(ctxMenu.host); closeCtxMenu()">{{ t("groupTree.edit") }}</div>
          <div v-if="ctxMenu.host.address" class="ctx-item" @click="session.requestDuplicateHost(ctxMenu.host); closeCtxMenu()">{{ t("groupTree.duplicateAsHost") }}</div>
          <div class="ctx-item danger" @click="deleteHostCtx(ctxMenu.host); closeCtxMenu()">{{ t("groupTree.delete") }}</div>
        </template>
        <template v-else>
          <div v-if="isLocalEnvGroup(ctxMenu.group)" class="ctx-item disabled" :title="t('groupTree.localEnvLockedTitle')">{{ t("groupTree.localEnvLocked") }}</div>
          <template v-else-if="countGroupHosts(ctxMenu.group) > 0">
            <div class="ctx-item" @click="deleteGroupCtx(ctxMenu.group, false); closeCtxMenu()">{{ t("groupTree.deleteGroupMoveHosts") }}</div>
            <div class="ctx-item danger" @click="deleteGroupCtx(ctxMenu.group, true); closeCtxMenu()">{{ t("groupTree.deleteGroupWithHosts") }}</div>
          </template>
          <div v-else class="ctx-item danger" @click="deleteGroupCtx(ctxMenu.group); closeCtxMenu()">{{ t("groupTree.deleteGroup") }}</div>
        </template>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.sp-group {
  margin-bottom: 4px;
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

/* 分组展开后的子项引导线：对齐该分组折叠箭头中心（--guide-left 由 .sp-group 按 depth 下发），
   只贯穿本分组的主机与嵌套子分组，分组折叠时随 .sp-group-hosts 一起隐藏。
   线在主机图标左侧约 8px，作为分组内容的左边界，让整组主机一眼可辨且不压住图标；
   pointer-events: none 保证主机点击与拖拽放置判定不受影响 */
.sp-group-hosts {
  position: relative;
}
.sp-group-hosts::before {
  content: "";
  position: absolute;
  left: var(--guide-left);
  top: 0;
  bottom: 0;
  width: 1px;
  background: var(--border-strong);
  pointer-events: none;
}
/* 无分组容器没有父级箭头，根级主机不需要引导线 */
.sp-group-hosts.is-root::before {
  display: none;
}

.sp-group-title:hover {
  color: var(--fg);
}

/* 缩进后分组名可用宽度变小：允许 flex 子项收缩并以省略号收尾，
   避免自定义长分组名把整行撑出横向滚动条 */
.sp-group-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 拖拽放置目标高亮（整个分组区块 = 嵌套进该分组） */
.sp-group.drag-over {
  background: var(--border);
  box-shadow: inset 2px 0 0 var(--accent);
}
.sp-group.drag-over > .sp-group-title {
  color: var(--fg);
}

/* 同级重排指示：分组块自身的上/下沿蓝色横条（拖到分组顶/底边缘时） */
.sp-group.drop-before {
  box-shadow: inset 0 2px 0 var(--accent);
}
.sp-group.drop-after {
  box-shadow: inset 0 -2px 0 var(--accent);
}

/* 同级插入指示（上下重排）：标题/项目上/下沿的蓝色横条 */
.sp-group-title.drop-before,
.sp-item.drop-before {
  box-shadow: inset 0 2px 0 var(--accent);
}
.sp-group-title.drop-after,
.sp-item.drop-after {
  box-shadow: inset 0 -2px 0 var(--accent);
}

.sp-group-title:hover .sp-caret {
  color: var(--fg);
}

.sp-caret {
  width: 16px;
  height: 16px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--fg-dim);
  transition: color 0.12s ease;
  flex-shrink: 0;
}

/* 分组树折叠箭头同样用 2px 线宽，与侧栏其它分区头一致 */
.sp-caret .chev {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition: transform 0.12s ease;
}

/* 展开态箭头朝下，折叠时逆时针 90° 指向右侧，类 VSCode 资源管理器分区 */
.sp-caret.is-collapsed .chev {
  transform: rotate(-90deg);
}

.sp-item {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 26px;
  padding: 0 12px;
  cursor: default;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
  /* 主机条目非文本内容：禁止双击/拖拽选中文字 */
  user-select: none;
}

.sp-item:hover {
  background: var(--border);
}

/* 选中态：与连接树保持一致（弱蓝填充 + 左侧 accent 条） */
.sp-item.sel {
  background: rgba(137, 180, 250, 0.14);
  box-shadow: inset 2px 0 0 var(--accent);
}

.sp-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 主机内联改名输入框：宽度随内容增长但可被容器压缩，避免撑破侧栏 */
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

/* 主机项前的 Nerd Fonts 图标（linux 企鹅 / windows / 终端），需本机装有 Nerd Font */
.sp-ico {
  flex-shrink: 0;
  font-family: var(--nerd-font);
  font-size: var(--ui-font-size);
  color: var(--accent);
  line-height: 1;
}

/* 右键上下文菜单（双击的等价入口，开新终端） */
.ctx-backdrop {
  position: fixed;
  inset: 0;
  z-index: 1000;
}
.ctx-menu {
  position: absolute;
  min-width: 120px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  padding: 4px;
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
}
.ctx-item {
  padding: 6px 10px;
  border-radius: 4px;
  cursor: default;
}
.ctx-item:hover {
  background: var(--border);
}
.ctx-item.danger {
  color: var(--danger);
}
.ctx-item.danger:hover {
  background: rgba(243, 139, 168, 0.15);
}
/* 受保护分组的禁用项：弱化且无 hover 反馈 */
.ctx-item.disabled {
  color: var(--fg-dim);
}
.ctx-item.disabled:hover {
  background: transparent;
}
</style>
