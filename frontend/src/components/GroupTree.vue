<script setup lang="ts">
/**
 * GroupTree —— 递归渲染主机分组树（类 VSCode 文件夹，支持多层嵌套）
 *
 * 每个分组标题可点击折叠/展开，主机相对所在分组缩进，子分组再缩进，
 * 形成清晰的层次关系。折叠状态来自 sessionStore.collapsedGroups（按 id 记录）。
 */
import { useSessionStore } from "../stores/sessionStore";
import type { HostGroup } from "../stores/sessionStore";
import { usePaneStore } from "../stores/paneStore";

defineOptions({ name: "GroupTree" });
defineProps<{ groups: HostGroup[]; depth: number }>();
const session = useSessionStore();
const pane = usePaneStore();

// 点击主机：本地 shell 主机直接开本地终端（sessionId 编码 shell 种类）；
// 其余主机沿用 SSH 选中流程（决定第三段会话列表）
const onHostClick = (h: { id: string; name: string; shell?: string }) => {
  if (h.shell) {
    pane.openSessionTab({ id: `local-${h.shell}`, name: h.name });
  } else {
    session.selectHost(h.id);
  }
};

// --- 拖拽：把主机拖到其它分组（含嵌套） ---
// 高亮用 store 全局单一状态：递归树各实例私有 ref 会造成父子同时高亮、拖完残留
const onDragStart = (e: DragEvent, hostId: string) => {
  if (!e.dataTransfer) return;
  e.dataTransfer.setData("text/host-id", hostId);
  e.dataTransfer.effectAllowed = "move";
};
const onDragOver = (e: DragEvent, groupId: string) => {
  // 关键：必须 preventDefault 才允许放置，否则光标变禁止图标
  e.preventDefault();
  if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
  session.setDragOverGroup(groupId);
};
const onGroupLeave = (e: DragEvent, groupId: string) => {
  // 仅当真正离开本分组（而非进入其内部子分组）才清除高亮
  const cur = e.currentTarget as Node;
  const rel = e.relatedTarget as Node | null;
  if (rel && cur.contains(rel)) return;
  if (session.dragOverGroupId === groupId) session.setDragOverGroup(null);
};
const onDrop = (e: DragEvent, groupId: string) => {
  if (!e.dataTransfer) return;
  const hostId = e.dataTransfer.getData("text/host-id");
  session.setDragOverGroup(null);
  if (hostId) session.moveHost(hostId, groupId);
};
</script>

<template>
  <div
    v-for="g in groups"
    :key="g.id"
    class="sp-group"
    :class="{ 'drag-over': session.dragOverGroupId === g.id }"
    @dragenter.prevent.stop="onDragOver($event, g.id)"
    @dragover.prevent.stop="onDragOver($event, g.id)"
    @dragleave="onGroupLeave($event, g.id)"
    @drop.prevent.stop="onDrop($event, g.id)"
  >
    <div
      class="sp-group-title"
      :style="{ paddingLeft: 12 + depth * 14 + 'px' }"
      @click="session.toggleGroup(g.id)"
    >
      <span class="sp-caret" :class="{ 'is-collapsed': session.collapsedGroups[g.id] }">
        <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
      </span>
      <span class="sp-group-name">{{ g.name }}</span>
    </div>
    <div v-show="!session.collapsedGroups[g.id]" class="sp-group-hosts">
      <div
        v-for="h in g.hosts"
        :key="h.id"
        class="sp-item"
        :class="{ sel: session.selectedHostId === h.id }"
        :style="{ paddingLeft: 12 + (depth + 1) * 14 + 'px' }"
        :draggable="!h.shell"
        @click="onHostClick(h)"
        @dragstart="onDragStart($event, h.id)"
        @dragend="session.setDragOverGroup(null)"
      >
        <span class="sp-dot" :class="h.connected ? 'on' : 'off'" />
        <span class="sp-name">{{ h.name }}</span>
      </div>
      <GroupTree v-if="g.children && g.children.length" :groups="g.children" :depth="depth + 1" />
    </div>
  </div>
</template>

<style scoped>
.sp-group {
  margin-bottom: 4px;
}

.sp-group-title {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 11px;
  color: #a6adc8;
  padding: 3px 12px;
  cursor: pointer;
  user-select: none;
}

.sp-group-title:hover {
  color: #cdd6f4;
}
/* 拖拽放置目标高亮（整个分组区块） */
.sp-group.drag-over {
  background: #313244;
  box-shadow: inset 2px 0 0 #89b4fa;
}
.sp-group.drag-over > .sp-group-title {
  color: #cdd6f4;
}

.sp-group-title:hover .sp-caret {
  color: #cdd6f4;
}

.sp-caret {
  width: 16px;
  height: 16px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: #6c7086;
  transition: color 0.12s ease;
  flex-shrink: 0;
}

.sp-caret .chev {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition: transform 0.12s ease;
}

/* 折叠时箭头朝右（顺时针 90°），类 VSCode 资源管理器分区 */
.sp-caret.is-collapsed .chev {
  transform: rotate(90deg);
}

.sp-item {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 26px;
  padding: 0 12px;
  cursor: default;
  font-size: 12px;
  color: #cdd6f4;
}

.sp-item:hover {
  background: #313244;
}

.sp-item.sel {
  background: #45475a;
}

.sp-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex-shrink: 0;
}

.sp-dot.on {
  background: #a6e3a1;
}

.sp-dot.off {
  background: #585b70;
}

.sp-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
