<script setup lang="ts">
/**
 * SessionPanel —— 会话管理三段式面板（类 VSCode 资源管理器）
 *
 * 第一段：主机分组（按环境组织，像文件夹分组，可折叠）
 * 第二段：已连接主机列表（点击选中 → 决定第三段）
 * 第三段：选中主机的会话列表（二级选项，点击 → 主窗体切到该会话）
 */
import { computed, reactive, ref } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import GroupTree from "./GroupTree.vue";

const session = useSessionStore();
// 三段折叠状态（false=展开，true=折叠），类 VSCode 资源管理器分区
const collapsed = reactive({ groups: false, connected: false, sessions: false });
const toggle = (key: "groups" | "connected" | "sessions") => {
  collapsed[key] = !collapsed[key];
};


// --- 新建主机（弹窗）：Phase 1 仅前端生成，默认已连接并自动产生会话；Phase 4 接入 Rust 真实连接 ---
// 分组可填可选：填已有分组名则归入，填新名则新建分组
const showHostDialog = ref(false);
const groupOpen = ref(false);
const hostName = ref("");
const hostGroupName = ref("");
const hostAddress = ref("");
const hostUser = ref("");
const hostPassword = ref("");
const hostPort = ref(22);
const openHostDialog = () => {
  hostGroupName.value = session.hostGroups[0]?.name ?? "";
  hostName.value = "";
  hostAddress.value = "";
  hostUser.value = "";
  hostPassword.value = "";
  hostPort.value = 22;
  showHostDialog.value = true;
};
const confirmCreateHost = () => {
  if (!hostGroupName.value.trim()) return;
  session.createHost({
    name: hostName.value,
    groupName: hostGroupName.value,
    address: hostAddress.value,
    user: hostUser.value,
    password: hostPassword.value,
    port: Number(hostPort.value) || 22,
  });
  showHostDialog.value = false;
};
const cancelCreateHost = () => {
  showHostDialog.value = false;
};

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
          <button class="sp-tool" title="新建主机" @click.stop="openHostDialog">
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
      <div v-show="!collapsed.groups" class="sp-list">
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
          v-for="h in session.connectedHosts"
          :key="h.id"
          class="sp-item"
          :class="{ sel: session.selectedHostId === h.id }"
          @click="session.selectHost(h.id)"
        >
          <span class="sp-dot on" />
          <span class="sp-name">{{ h.name }}</span>
        </div>
        <div v-if="!session.connectedHosts.length" class="sp-empty">无已连接主机</div>
      </div>
    </section>

    <!-- 第三段：选中主机的会话（二级选项） -->
    <section class="sp-section">
      <div class="sp-head" @click="toggle('sessions')">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsed.sessions }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">会话</span>
      </div>
      <div v-show="!collapsed.sessions" class="sp-list">
        <div
          v-for="s in session.selectedHostSessions"
          :key="s.id"
          class="sp-item"
          :class="{ sel: session.selectedSessionId === s.id }"
          @click="session.selectSession(s.id)"
        >
          <span class="sp-name">{{ s.name }}</span>
        </div>
        <div v-if="!session.selectedHostSessions.length" class="sp-empty">
          该主机暂无会话
        </div>
      </div>
    </section>
  </div>

  <!-- 新建主机弹窗 -->
  <Teleport to="body">
    <div v-if="showHostDialog" class="modal-mask" @click.self="cancelCreateHost">
      <div class="modal">
        <div class="modal-title">新建主机</div>
        <div class="modal-body">
          <p class="modal-desc">
            配置新主机的 SSH 连接信息。通常只需 IP、用户名与密码即可登录；主机名仅用于侧栏显示。
          </p>
          <label class="modal-row">
            <span>IP</span>
            <input v-model="hostAddress" placeholder="host 或 ip" @keyup.enter="confirmCreateHost" />
          </label>
          <label class="modal-row">
            <span>用户</span>
            <input v-model="hostUser" placeholder="如 root" @keyup.enter="confirmCreateHost" />
          </label>
          <label class="modal-row">
            <span>密码</span>
            <input v-model="hostPassword" type="password" placeholder="登录密码" @keyup.enter="confirmCreateHost" />
          </label>
          <label class="modal-row">
            <span>端口</span>
            <input v-model="hostPort" type="number" placeholder="22" @keyup.enter="confirmCreateHost" />
          </label>
          <label class="modal-row">
            <span>分组</span>
            <div class="group-combo">
              <input
                v-model="hostGroupName"
                placeholder="选择或输入新分组（可用 / 多级，如 环境/区域）"
                @focus="groupOpen = true"
                @blur="groupOpen = false"
                @keyup.enter="confirmCreateHost"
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
            <input v-model="hostName" placeholder="如 prod-web-01（可空）" @keyup.enter="confirmCreateHost" />
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="cancelCreateHost">取消</button>
          <button class="btn ok" @click="confirmCreateHost">确定</button>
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

<style scoped>
.session-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow-y: auto;
}

.sp-section {
  border-bottom: 1px solid #313244;
  flex-shrink: 0;
}

.sp-head {
  display: flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 12px;
  cursor: pointer;
  user-select: none;
}

.sp-caret {
  width: 16px;
  height: 16px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: #6c7086;
  transition: color 0.12s ease;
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

.sp-head:hover .sp-caret {
  color: #cdd6f4;
}

.sp-head-title {
  font-size: 11px;
  text-transform: uppercase;
  letter-spacing: 0.06em;
  color: #a6adc8;
  font-weight: 600;
}

.sp-list {
  padding: 2px 0 6px;
}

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
.sp-group-title:hover .sp-caret {
  color: #cdd6f4;
}

.sp-item {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 26px;
  padding: 0 12px;
  cursor: pointer;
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

.sp-empty {
  padding: 4px 12px;
  font-size: 12px;
  color: #6c7086;
  font-style: italic;
}

/* 主机分组标题右侧工具按钮组：常驻显示（hover 仅作高亮反馈） */
.sp-tools {
  margin-left: auto;
  display: flex;
  align-items: center;
  gap: 2px;
}
.sp-tool {
  width: 20px;
  height: 20px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: #a6adc8;
  border-radius: 4px;
  cursor: pointer;
  transition: background 0.12s ease, color 0.12s ease;
}
.sp-tool:hover {
  background: #45475a;
  color: #cdd6f4;
}
.sp-tool svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
  stroke-linejoin: round;
}

/* 新建主机弹窗 */
.modal-mask {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  display: flex;
  align-items: center;
  justify-content: center;
  z-index: 1000;
}
.modal {
  width: 320px;
  background: #1e1e2e;
  border: 1px solid #45475a;
  border-radius: 8px;
  box-shadow: 0 12px 40px rgba(0, 0, 0, 0.55);
  color: #cdd6f4;
  font-size: 13px;
}
.modal-title {
  padding: 10px 14px;
  font-weight: 600;
  border-bottom: 1px solid #313244;
}
.modal-body {
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.modal-desc {
  margin: 0 0 2px;
  font-size: 12px;
  line-height: 1.5;
  color: #a6adc8;
}
.modal-desc code {
  padding: 1px 5px;
  background: #11111b;
  border: 1px solid #45475a;
  border-radius: 3px;
  color: #cdd6f4;
  font-size: 11px;
}
.modal-row {
  display: flex;
  align-items: center;
  gap: 10px;
}
.modal-row > span {
  width: 44px;
  flex-shrink: 0;
  color: #a6adc8;
  font-size: 12px;
}
.modal-row input,
.modal-row select {
  flex: 1;
  min-width: 0;
  background: #11111b;
  border: 1px solid #45475a;
  color: #cdd6f4;
  border-radius: 4px;
  font-size: 12px;
  padding: 5px 8px;
  outline: none;
}
.modal-row input:focus,
.modal-row select:focus {
  border-color: #89b4fa;
}
/* 端口等数字框不显示上下增减按钮（spinner） */
.modal-row input[type="number"] {
  -moz-appearance: textfield;
  appearance: textfield;
}
.modal-row input[type="number"]::-webkit-outer-spin-button,
.modal-row input[type="number"]::-webkit-inner-spin-button {
  -webkit-appearance: none;
  margin: 0;
}
.modal-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  padding: 10px 14px;
  border-top: 1px solid #313244;
}
.modal-actions .btn {
  padding: 5px 14px;
  border: 1px solid #45475a;
  background: #313244;
  color: #cdd6f4;
  border-radius: 4px;
  cursor: pointer;
  font-size: 12px;
}
.modal-actions .btn:hover {
  background: #45475a;
}
.modal-actions .btn.ok {
  background: #89b4fa;
  border-color: #89b4fa;
  color: #11111b;
}
.modal-actions .btn.ok:hover {
  background: #74a0f0;
}
/* 分组可填可选自定义下拉（替换原生 datalist，统一深色风格） */
.group-combo {
  position: relative;
  flex: 1;
  min-width: 0;
}
.group-combo input {
  width: 100%;
}
.group-pop {
  position: absolute;
  top: calc(100% + 4px);
  left: 0;
  right: 0;
  z-index: 10;
  background: #1e1e2e;
  border: 1px solid #45475a;
  border-radius: 4px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  max-height: 160px;
  overflow-y: auto;
  padding: 2px;
}
.group-pop div {
  padding: 5px 8px;
  font-size: 12px;
  color: #cdd6f4;
  border-radius: 3px;
  cursor: pointer;
}
.group-pop div:hover {
  background: #45475a;
}
</style>
