<script setup lang="ts">
/**
 * SessionPanel —— 会话管理三段式面板（类 VSCode 资源管理器）
 *
 * 第一段：主机分组（按环境组织，像文件夹分组，可折叠）
 * 第二段：已连接主机列表（点击选中 → 决定第三段）
 * 第三段：选中主机的会话列表（二级选项，点击 → 主窗体切到该会话）
 */
import { computed, reactive, ref, watch } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import GroupTree from "./GroupTree.vue";

const session = useSessionStore();
// 三段折叠状态（false=展开，true=折叠），类 VSCode 资源管理器分区
const collapsed = reactive({ groups: false, connected: false, sessions: false });
const toggle = (key: "groups" | "connected" | "sessions") => {
  collapsed[key] = !collapsed[key];
};

// --- 第三段「会话」内联改名：双击进入编辑，回车/失焦提交，Esc 取消 ---
const vFocus = { mounted: (el: HTMLInputElement) => { el.focus(); el.select(); } };
const editingId = ref<string | null>(null);
const editingName = ref("");
const startEdit = (s: { id: string; name: string }) => {
  editingId.value = s.id;
  editingName.value = s.name;
};
/**
 * Windows 习惯：两次「有间隔的单击」改名——间隔太短（< RENAME_MIN，等同双击）不改名，
 * 间隔太长（> RENAME_MAX，视为两次独立选中）也不改名；只有落在 [MIN, MAX] 区间才进入改名。
 */
const RENAME_MIN = 500;
const RENAME_MAX = 1000;
let lastClickId: string | null = null;
let lastClickTs = 0;
const onSessionClick = (s: { id: string; name: string }) => {
  if (editingId.value === s.id) return;
  const now = Date.now();
  const gap = now - lastClickTs;
  if (lastClickId === s.id && gap >= RENAME_MIN && gap <= RENAME_MAX) {
    lastClickId = null;
    startEdit(s);
  } else {
    lastClickId = s.id;
    lastClickTs = now;
    session.selectSession(s.id);
  }
};
const commitEdit = (s: { id: string }) => {
  session.renameSession(s.id, editingName.value);
  editingId.value = null;
};
const cancelEdit = () => {
  editingId.value = null;
};


// --- 新建主机（弹窗）：Phase 1 仅前端生成，默认已连接并自动产生会话；Phase 4 接入 Rust 真实连接 ---
// 分组可填可选：填已有分组名则归入，填新名则新建分组
const groupOpen = ref(false);
const hostName = ref("");
const hostGroupName = ref("");
const hostAddress = ref("");
const hostUser = ref("");
const hostPassword = ref("");
const hostPort = ref(22);
const openHostDialog = () => {
  session.editingHostId = null; // 确保是「新建」而非「编辑」残留态
  hostGroupName.value = session.hostGroups[0]?.name ?? "";
  hostName.value = "";
  hostAddress.value = "";
  hostUser.value = "";
  hostPassword.value = "";
  hostPort.value = 22;
  session.showNewHostDialog = true;
};
const confirmHost = () => {
  if (!hostGroupName.value.trim()) return;
  const payload = {
    name: hostName.value,
    groupName: hostGroupName.value,
    address: hostAddress.value,
    user: hostUser.value,
    password: hostPassword.value,
    port: Number(hostPort.value) || 22,
  };
  if (session.editingHostId) {
    session.updateHost(session.editingHostId, payload);
    session.editingHostId = null;
  } else {
    session.createHost(payload);
  }
  session.showNewHostDialog = false;
};
const cancelHost = () => {
  session.editingHostId = null;
  session.showNewHostDialog = false;
};
// 编辑模式：store 置 editingHostId 后，从树中拉出主机预填表单并弹窗（密码不回显，留空=保留原密码）
watch(
  () => session.editingHostId,
  (id) => {
    if (!id) return;
    const h = session.findHostById(id);
    if (!h) {
      session.editingHostId = null;
      return;
    }
    hostName.value = h.name ?? "";
    hostGroupName.value = session.hostCurrentPath(id).join("/") || (session.hostGroups[0]?.name ?? "");
    hostAddress.value = h.address ?? "";
    hostUser.value = h.user ?? "";
    hostPassword.value = "";
    hostPort.value = h.port ?? 22;
    session.showNewHostDialog = true;
  },
);


// --- 新建分组（弹窗）：Phase 1 仅前端生成顶层分组；Phase 4 可对接真实分组同步 ---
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
    collapsed.connected &&
    collapsed.sessions &&
    session.areAllGroupsCollapsed(),
);
const toggleAll = () => {
  if (allCollapsed.value) {
    collapsed.groups = false;
    collapsed.connected = false;
    collapsed.sessions = false;
    session.expandAllGroups();
  } else {
    collapsed.groups = true;
    collapsed.connected = true;
    collapsed.sessions = true;
    session.collapseAllGroups();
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
    <!-- 第一段：主机分组 -->
    <section class="sp-section">
      <div class="sp-head" @click="toggle('groups')">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.groups }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">主机分组</span>
        <div class="sp-tools">
          <button class="sp-tool" title="新建连接" @click.stop="openHostDialog">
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
      <!-- 树空白区也允许放置：拖到根级空白 = 提到最外层（分组→根级末尾；主机→顶层祖先分组） -->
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

    <!-- 第二段：已连接主机 -->
    <section class="sp-section">
      <div class="sp-head" @click="toggle('connected')">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.connected }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">已连接主机</span>
      </div>
      <div v-show="!collapsed.connected" class="sp-list">
        <div
          v-for="h in session.connectedHostList"
          :key="h.id"
          class="sp-item"
          :class="{ sel: session.selectedHostId === h.id }"
          @click="session.selectHost(h.id)"
        >
          <span class="sp-dot on" />
          <span class="sp-name">{{ h.name }}</span>
          <!-- 会话数 badge：来自 Rust SessionManager session_count，显示该主机当前已开终端数 -->
          <span v-if="h.sessionCount" class="sp-badge">{{ h.sessionCount }}</span>
        </div>
        <div v-if="!session.connectedHostList.length" class="sp-empty">无已连接主机</div>
      </div>
    </section>

    <!-- 第三段：选中主机的会话（二级选项） -->
    <section class="sp-section">
      <div class="sp-head" @click="toggle('sessions')">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.sessions }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">连接</span>
      </div>
      <div v-show="!collapsed.sessions" class="sp-list">
        <div
          v-for="s in session.selectedHostSessions"
          :key="s.id"
          class="sp-item"
          :class="{ sel: session.selectedSessionId === s.id }"
          @click="onSessionClick(s)"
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
        </div>
        <div v-if="!session.selectedHostSessions.length" class="sp-empty">
          该主机暂无会话
        </div>
      </div>
    </section>
  </div>

  <!-- 新建主机弹窗 -->
  <Teleport to="body">
    <div v-if="session.showNewHostDialog" class="modal-mask" @click.self="cancelHost">
      <div class="modal">
        <div class="modal-title">{{ session.editingHostId ? '编辑连接' : '新建连接' }}</div>
        <div class="modal-body">
          <p class="modal-desc">
            配置新主机的 SSH 连接信息。通常只需 IP、用户名与密码即可登录；主机名仅用于侧栏显示。
          </p>
          <label class="modal-row">
            <span>IP</span>
            <input v-model="hostAddress" placeholder="host 或 ip" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>用户</span>
            <input v-model="hostUser" placeholder="如 root" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>密码</span>
            <input v-model="hostPassword" type="password" :placeholder="session.editingHostId ? '留空则保留原密码' : '登录密码'" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>端口</span>
            <input v-model="hostPort" type="number" placeholder="22" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>分组</span>
            <div class="group-combo">
              <input
                v-model="hostGroupName"
                placeholder="选择或输入新分组（可用 / 多级，如 环境/区域）"
                @focus="groupOpen = true"
                @blur="groupOpen = false"
                @keyup.enter="confirmHost"
              />
              <div v-show="groupOpen" class="group-pop">
                <div
                  v-for="g in session.hostGroups"
                  :key="g.id"
                  @mousedown.prevent="hostGroupName = g.name; groupOpen = false"
                >
                  {{ g.name }}
                </div>
              </div>
            </div>
          </label>
          <label class="modal-row">
            <span>主机名</span>
            <input v-model="hostName" placeholder="如 prod-web-01（可空）" @keyup.enter="confirmHost" />
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="cancelHost">取消</button>
          <button class="btn ok" @click="confirmHost">确定</button>
        </div>
      </div>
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
.session-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow-y: auto;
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
  box-shadow: inset 0 0 0 1px #89b4fa;
  border-radius: 4px;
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
.sp-group-title:hover .sp-caret {
  color: #cdd6f4;
}

/* 群发目标勾选框：独立于行选中的自定义复选框 */
.sp-check {
  width: 14px;
  height: 14px;
  flex-shrink: 0;
  border: 1px solid #585b70;
  border-radius: 3px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.12s ease, border-color 0.12s ease;
}
.sp-check:hover {
  border-color: #89b4fa;
}
.sp-check.on {
  background: #89b4fa;
  border-color: #89b4fa;
}
.sp-check svg {
  width: 10px;
  height: 10px;
  fill: none;
  stroke: #11111b;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.sp-rename-input {
  flex: 0 1 auto;
  min-width: 60px;
  width: auto;
  background: #11111b;
  border: 1px solid #89b4fa;
  border-radius: 4px;
  color: #cdd6f4;
  font-size: 11px;
  padding: 1px 4px;
  outline: none;
}
</style>
