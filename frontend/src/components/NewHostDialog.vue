<script setup lang="ts">
/**
 * NewHostDialog —— 添加/编辑主机弹窗（全局挂载，独立于侧栏显隐）。
 *
 * 受 session.showNewHostDialog 控制显隐；session.editingHostId 非空为「编辑主机」。
 * 标题栏「添加主机」菜单项与侧栏「主机列表」分区头的「添加主机」按钮共用本弹窗，
 * 二者都只调 session.requestCreateHost()（不再联动侧栏开关），所以即使左侧侧栏关闭也能弹窗。
 * 添加确认后连接会出现在分组树中，用户打开侧栏即可看到。
 */
import { ref, watch, computed } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import { useSshKeysStore } from "../stores/sshKeysStore";
import { LINUX_ICONS, nf } from "../nerdIcons";

/** 主机图标颜色预设：改用高饱和色，保证在深/浅主题下都醒目；
 *  有意与终端 tab 的柔和强调色板分开，避免随机默认色发灰看不清 */
const COLOR_SWATCHES = [
  "#ff4d4f", // 红
  "#ff7a45", // 橙
  "#ffc53d", // 黄
  "#52c41a", // 绿
  "#13c2c2", // 青
  "#40a9ff", // 蓝
  "#9254de", // 紫
  "#f759ab", // 粉
] as const;

/** 从预设色板随机取一个颜色，作为添加主机的默认图标色（每次打开对话框重新随机） */
const randomColor = (): string =>
  COLOR_SWATCHES[Math.floor(Math.random() * COLOR_SWATCHES.length)];

const session = useSessionStore();
const ks = useSshKeysStore();

const groupOpen = ref(false);
const hostName = ref("");
const hostGroupName = ref("");
const hostAddress = ref("");
const hostUser = ref("");
const hostPassword = ref("");
const hostPort = ref(22);
/** 为主机挑选的图标 codepoint（nf-linux-* 系列）。默认选第一个「Linux (Tux)」企鹅 */
const hostIcon = ref(0xf31a);
/** 为主机图标挑选的颜色（十六进制）。新建时随机选一个；编辑时取已有色或回退列表文字色 */
const hostColor = ref("#cdd6f4");

// 认证方式（password=密码 / key=引用密钥库密钥 / key_inline=内联私钥）
const authMethod = ref<"password" | "key" | "key_inline">("password");

/** 切到「密钥」认证：默认用密钥库来源；已在密钥认证下则保持当前来源 */
const selectKeyAuth = () => {
  if (authMethod.value === "password") authMethod.value = "key";
};
const selectedKeyId = ref("");
const inlineKeyData = ref("");
const keyPassphrase = ref("");

// SSH X11 转发：仅对 SSH 主机有意义；DISPLAY 仅允许回环（后端强制校验）
const x11Forwarding = ref(false);
/** 本地 X Server DISPLAY，如 127.0.0.1:0.0 或 127.0.0.1:6000 */
const x11Display = ref("");
/** X11 认证 cookie（敏感，不回填明文；留空适配禁用访问控制的 X Server） */
const x11Cookie = ref("");

// 弹窗打开（新建或编辑）时预填表单；同时监听显隐与编辑目标，任一变化都重算
watch(
  () => [session.showNewHostDialog, session.editingHostId] as const,
  ([open]) => {
    if (!open) return;
    void ks.loadKeys();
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
      hostIcon.value = typeof h.icon === "number" ? h.icon : 0xf31a;
      hostColor.value = h.iconColor ?? "#cdd6f4";
      authMethod.value = h.authMethod || "password";
      selectedKeyId.value = h.keyId ?? "";
      inlineKeyData.value = ""; // 不回填内联私钥明文
      keyPassphrase.value = h.keyPassphrase ?? "";
      x11Forwarding.value = h.x11Forwarding ?? false;
      x11Display.value = h.x11Display ?? "";
      x11Cookie.value = ""; // cookie 敏感，不回填明文；留空表示沿用原值或禁用访问控制
    } else {
      hostGroupName.value = session.hostGroups[0]?.name ?? "";
      hostName.value = "";
      hostAddress.value = "";
      hostUser.value = "";
      hostPassword.value = "";
      hostPort.value = 22;
      hostIcon.value = 0xf31a;
      hostColor.value = randomColor();
      authMethod.value = "password";
      selectedKeyId.value = "";
      inlineKeyData.value = "";
      keyPassphrase.value = "";
      x11Forwarding.value = false;
      x11Display.value = "";
      x11Cookie.value = "";
    }
  },
);

/** 分组下拉只列真实分组，排除无分组容器（空名） */
const groupOptions = computed(() => session.hostGroups.filter((g) => !!g.name));

/** 保存门槛：只要求填主机地址（IP/域名），用户名与凭据可留空、连接时再补；
 *  由「连接缺凭据」触发的补全流程例外：必须补齐对应凭据才能继续连接。 */
const canConfirm = computed(() => {
  const addr = hostAddress.value.trim();
  if (!addr) return false;
  if (!session.connectAfterHostEdit) return true;
  if (authMethod.value === "key") return !!selectedKeyId.value;
  if (authMethod.value === "key_inline") return inlineKeyData.value.trim().length > 0;
  return hostPassword.value.length > 0;
});

const confirmHost = () => {
  if (!canConfirm.value) return;
  const targetAddress = hostAddress.value.trim();
  // 名称可空时用地址兜底，避免分组树里出现空白行
  const connectAfter = session.connectAfterHostEdit;
  const editingId = session.editingHostId;
  const payload = {
    name: hostName.value.trim() || targetAddress,
    groupName: hostGroupName.value.trim(),
    address: targetAddress, // 去首尾空格，避免 "192.168.100.137 " 之类被原样传后端导致解析失败 (os error 11001)
    user: hostUser.value.trim(),
    password: hostPassword.value, // 密码不 trim（可能含有意空格）
    port: Number(hostPort.value) || 22,
    icon: hostIcon.value,
    iconColor: hostColor.value,
    authMethod: authMethod.value,
    keyId: authMethod.value === "key" ? selectedKeyId.value : undefined,
    keyData: authMethod.value === "key_inline" ? inlineKeyData.value : undefined,
    keyPassphrase: keyPassphrase.value || undefined,
    x11Forwarding: x11Forwarding.value,
    x11Display: x11Display.value.trim(),
    x11Cookie: x11Cookie.value || undefined,
  };
  if (editingId) {
    session.updateHost(editingId, payload);
    session.editingHostId = null;
  } else {
    session.createHost(payload);
  }
  session.showNewHostDialog = false;
  session.connectAfterHostEdit = false;
  // 连接时补全凭据：保存成功后用最新主机配置继续连接
  if (connectAfter && editingId) {
    const host = session.findHostById(editingId);
    if (host) session.openHostNewTab(host);
  }
};
const cancelHost = () => {
  session.editingHostId = null;
  session.connectAfterHostEdit = false;
  session.showNewHostDialog = false;
};
</script>

<template>
  <Teleport to="body">
    <div v-if="session.showNewHostDialog" class="modal-mask" @click.self="cancelHost" v-esc-close="cancelHost">
      <div class="modal">
        <div class="modal-title">{{ session.connectAfterHostEdit ? '补全登录凭据' : session.editingHostId ? '编辑主机' : '添加主机' }}</div>
        <div class="modal-body">
          <p v-if="session.connectAfterHostEdit" class="modal-desc">该主机缺少登录凭据，补全后将自动连接。</p>
          <label class="modal-row">
            <span>IP</span>
            <input v-model="hostAddress" placeholder="主机 IP 或域名（必填）" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>用户</span>
            <input v-model="hostUser" placeholder="登录用户名（必填，如 root）" @keyup.enter="confirmHost" />
          </label>
          <!-- 认证方式收敛为「密码 / 密钥」；密钥下再切换私钥来源，后端仍区分 key / key_inline -->
          <label class="modal-row">
            <span>认证</span>
            <div class="auth-seg">
              <button type="button" :class="{ sel: authMethod === 'password' }" @click="authMethod = 'password'">密码</button>
              <button type="button" :class="{ sel: authMethod !== 'password' }" @click="selectKeyAuth">密钥</button>
            </div>
          </label>
          <label class="modal-row" v-if="authMethod === 'password'">
            <span>密码</span>
            <input v-model="hostPassword" type="password" :placeholder="session.editingHostId ? '留空则保留原密码' : '登录密码（必填）'" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row" v-else>
            <span>来源</span>
            <div class="auth-seg">
              <button type="button" :class="{ sel: authMethod === 'key' }" @click="authMethod = 'key'">密钥库</button>
              <button type="button" :class="{ sel: authMethod === 'key_inline' }" @click="authMethod = 'key_inline'">粘贴私钥</button>
            </div>
          </label>
          <label class="modal-row" v-if="authMethod === 'key'">
            <span>密钥</span>
            <div class="auth-key-body">
              <select v-model="selectedKeyId" class="auth-key-select">
                <option value="">选择已保存密钥…</option>
                <option v-for="k in ks.keys" :key="k.id" :value="k.id">{{ k.id }}（{{ k.algorithm }}）</option>
              </select>
              <span v-if="!ks.keys.length" class="auth-key-empty">暂无密钥，请先在 SSH 密钥面板导入</span>
            </div>
          </label>
          <label class="modal-row" v-if="authMethod === 'key_inline'">
            <span>私钥</span>
            <textarea v-model="inlineKeyData" rows="5" placeholder="粘贴 OpenSSH / PEM 私钥内容" class="auth-key-area"></textarea>
          </label>
          <label class="modal-row" v-if="authMethod !== 'password'">
            <span>口令</span>
            <input v-model="keyPassphrase" type="password" placeholder="私钥口令（可选）" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>端口</span>
            <input v-model="hostPort" type="number" placeholder="22" @keyup.enter="confirmHost" />
          </label>
          <!-- 主机名 / 分组属于展示与归类信息，放在连接参数之后 -->
          <label class="modal-row">
            <span>主机名</span>
            <input v-model="hostName" placeholder="如 prod-web-01（可空）" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>分组</span>
            <div class="group-combo">
              <input
                v-model="hostGroupName"
                placeholder="分组（可选，留空放在最外层；可 / 多级，如 环境/区域）"
                @focus="groupOpen = true"
                @blur="groupOpen = false"
                @keyup.enter="confirmHost"
              />
              <div v-show="groupOpen" class="group-pop">
                <div
                  v-for="g in groupOptions"
                  :key="g.id"
                  @mousedown.prevent="hostGroupName = g.name; groupOpen = false"
                >
                  {{ g.name }}
                </div>
              </div>
            </div>
          </label>
          <!-- SSH X11 转发：远端 GUI 程序经此连接显示到本地 X Server（仅回环地址） -->
          <div class="x11-block">
            <label class="modal-row x11-toggle">
              <span>X11 转发</span>
              <input v-model="x11Forwarding" type="checkbox" />
              <small>在本机运行 X Server（如 VcXsrv）时可转发远端图形程序</small>
            </label>
            <template v-if="x11Forwarding">
              <label class="modal-row">
                <span>DISPLAY</span>
                <input v-model="x11Display" placeholder="127.0.0.1:0.0（仅回环，可留空）" @keyup.enter="confirmHost" />
              </label>
              <label class="modal-row">
                <span>Cookie</span>
                <input v-model="x11Cookie" type="password" :placeholder="session.editingHostId ? '留空则沿用原值 / 禁用访问控制' : 'X11 认证 cookie（可留空）'" @keyup.enter="confirmHost" />
              </label>
              <div class="x11-guide">
                <p>
                  MyTerm 不内置 X Server。本机 VcXsrv 路径请在
                  <strong>设置 → X11 转发</strong>中配置。
                </p>
              </div>
            </template>
          </div>
          <label class="modal-row icon-row">
            <span>图标</span>
            <div class="icon-grid">
              <button
                v-for="ic in LINUX_ICONS"
                :key="ic.cp"
                type="button"
                class="icon-cell"
                :class="{ sel: hostIcon === ic.cp }"
                :style="{ color: hostColor || 'var(--fg)' }"
                :title="ic.label"
                @click="hostIcon = ic.cp"
              >{{ nf(ic.cp) }}</button>
            </div>
          </label>
          <label class="modal-row color-row">
            <span>颜色</span>
            <div class="color-row-body">
              <input
                class="color-input"
                type="color"
                v-model="hostColor"
                title="自定义图标颜色"
              />
              <div class="swatches">
                <button
                  v-for="c in COLOR_SWATCHES"
                  :key="c"
                  type="button"
                  class="swatch"
                  :class="{ sel: hostColor.toLowerCase() === c }"
                  :style="{ background: c }"
                  :title="c"
                  @click="hostColor = c"
                ></button>
                <button
                  v-if="hostColor"
                  type="button"
                  class="swatch clear"
                  title="恢复默认色"
                  @click="hostColor = ''"
                >×</button>
              </div>
            </div>
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="cancelHost">取消</button>
          <button class="btn ok" :disabled="!canConfirm" @click="confirmHost">确定</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>

<style scoped>
/* 弹窗加宽（添加/编辑主机内容较多：图标网格 + 颜色 + 多字段） */
.modal {
  width: 440px;
}
/* X11 转发配置块：与常规字段留一条分隔线，提示文字弱化 */
.x11-block {
  border-top: 1px solid var(--border);
  padding-top: 8px;
  margin-top: 2px;
}
.x11-toggle small {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.3;
}
/* X11 路径指引：弱化文字，指向设置页 */
.x11-guide {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.4;
  padding: 4px 0 2px;
}
.x11-guide p {
  margin: 2px 0;
}
/* 图标选择：一行自动换行的 Nerd Font 字形网格（nf-linux-* 系列） */
.icon-row {
  align-items: flex-start;
}
.icon-row > span {
  padding-top: 6px;
}
.icon-grid {
  flex: 1;
  min-width: 0;
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(30px, 1fr));
  gap: 4px;
}
.icon-cell {
  width: 30px;
  height: 30px;
  display: flex;
  align-items: center;
  justify-content: center;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) + 2px);
  line-height: 1;
  cursor: default;
  padding: 0;
}
/* hover 不做任何变色（仅指针手势），避免鼠标划过让图标看起来像被选中；
   只有真正 `.sel` 的那一个保持蓝色高亮 */
.icon-cell:hover {
  cursor: default;
}
.icon-cell.sel {
  border-color: var(--accent);
  background: var(--accent-soft);
}
/* 图标颜色行 */
.color-row {
  align-items: center;
}
.color-row-body {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 10px;
}
.color-input {
  width: 34px;
  height: 26px;
  padding: 0;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  cursor: default;
}
.color-input::-webkit-color-swatch-wrapper {
  padding: 2px;
}
.color-input::-webkit-color-swatch {
  border: none;
  border-radius: 2px;
}
.swatches {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px;
}
.swatch {
  width: 20px;
  height: 20px;
  padding: 0;
  border: 1px solid var(--border-strong);
  border-radius: 3px;
  /* 内描一圈暗边：亮色块在浅色主题下也能与背景区分 */
  box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.25);
  cursor: default;
}
.swatch.sel {
  border-color: var(--fg);
  box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.25), 0 0 0 2px var(--fg);
}
.swatch.clear {
  background: var(--bg-base);
  color: var(--fg-muted);
  font-size: var(--ui-font-size);
  line-height: 1;
  display: flex;
  align-items: center;
  justify-content: center;
}
/* M4 认证方式分段选择 + 密钥下拉 / 私钥文本域 */
.auth-seg {
  display: flex;
  gap: 4px;
}
.auth-seg button {
  flex: 1;
  height: 28px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: default;
}
.auth-seg button.sel {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}
.auth-key-body {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.auth-key-empty {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
.auth-key-select {
  flex: 1;
  min-width: 0;
  height: 28px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
}
.auth-key-area {
  flex: 1;
  min-width: 0;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.4;
  resize: vertical;
}
</style>
