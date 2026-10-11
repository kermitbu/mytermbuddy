<script setup lang="ts">
/**
 * NewHostDialog —— 新建/编辑连接弹窗（全局挂载，独立于侧栏显隐）。
 *
 * 受 session.showNewHostDialog 控制显隐；session.editingHostId 非空时为「编辑连接」模式。
 * 标题栏「新建连接」菜单项与侧栏「连接管理」分区头的「新建连接」按钮共用本弹窗，
 * 二者都只调 session.requestCreateHost()（不再联动侧栏开关），所以即使左侧侧栏关闭也能弹窗。
 * 新建确认后连接会出现在分组树中，用户打开侧栏即可看到。
 */
import { ref, watch } from "vue";
import { useSessionStore } from "../stores/sessionStore";

const session = useSessionStore();

const groupOpen = ref(false);
const hostName = ref("");
const hostGroupName = ref("");
const hostAddress = ref("");
const hostUser = ref("");
const hostPassword = ref("");
const hostPort = ref(22);

// 弹窗打开（新建或编辑）时预填表单；同时监听显隐与编辑目标，任一变化都重算
watch(
  () => [session.showNewHostDialog, session.editingHostId] as const,
  ([open]) => {
    if (!open) return;
    if (session.editingHostId) {
      const h = session.findHostById(session.editingHostId);
      if (!h) {
        session.editingHostId = null;
        return;
      }
      hostName.value = h.name ?? "";
      hostGroupName.value = session.hostCurrentPath(h.id).join("/") || (session.hostGroups[0]?.name ?? "");
      hostAddress.value = h.address ?? "";
      hostUser.value = h.user ?? "";
      hostPassword.value = "";
      hostPort.value = h.port ?? 22;
    } else {
      hostGroupName.value = session.hostGroups[0]?.name ?? "";
      hostName.value = "";
      hostAddress.value = "";
      hostUser.value = "";
      hostPassword.value = "";
      hostPort.value = 22;
    }
  },
);

const confirmHost = () => {
  if (!hostGroupName.value.trim()) return;
  const payload = {
    name: hostName.value.trim(),
    groupName: hostGroupName.value.trim(),
    address: hostAddress.value.trim(), // 去首尾空格，避免 "192.168.100.138 " 之类被原样传后端导致解析失败 (os error 11001)
    user: hostUser.value.trim(),
    password: hostPassword.value, // 密码不 trim（可能含有意空格）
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
</script>

<template>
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
</template>

<style scoped src="./side-panel-shared.css"></style>
