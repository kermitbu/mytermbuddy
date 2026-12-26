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
import { useSessionStore, groupDisplayName, HOST_REMARK_MAX } from "../stores/sessionStore";
import { useSshKeysStore } from "../stores/sshKeysStore";
import { usePanelStore } from "../stores/panelStore";
import { hostGlyphHexColor, LINUX_ICONS, nf } from "../theme/nerdIcons";
import { t } from "../lib/i18n";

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

/** 「恢复默认色」使用的固定色：取色板里的高饱和蓝，深浅主题下都清晰 */
const DEFAULT_HOST_COLOR = "#40a9ff";

/** 从预设色板随机取一个颜色，作为添加主机的默认图标色（每次打开对话框重新随机） */
const randomColor = (): string =>
  COLOR_SWATCHES[Math.floor(Math.random() * COLOR_SWATCHES.length)];

const session = useSessionStore();
const ks = useSshKeysStore();
const panel = usePanelStore();

const groupOpen = ref(false);
const hostName = ref("");
/** 主机备注：悬停主机项时以 tooltip 展示，可空，上限 255 字符 */
const hostRemark = ref("");
const hostGroupName = ref("");
const hostAddress = ref("");
const hostUser = ref("");
const hostPassword = ref("");
/** 密码明文切换：自定义眼睛按钮，避免依赖浏览器原生按钮的焦点态 */
const showHostPassword = ref(false);
const hostPort = ref(22);
/** 为主机挑选的图标 codepoint（nf-linux-* 系列）。默认选第一个「Linux (Tux)」企鹅 */
const hostIcon = ref(0xf31a);
/** 为主机图标挑选的颜色（十六进制）。始终为有效色值，避免原生取色器显示成黑色 */
const hostColor = ref(DEFAULT_HOST_COLOR);

// 认证方式（password=密码（手动输入或引用已存密码）/ key=引用密钥库密钥 / key_inline=内联私钥；
// credential 为内部态：密码行选中已存密码或勾选软盘保存后写入，界面上不单独暴露）
const authMethod = ref<"password" | "credential" | "key" | "key_inline">("password");

/** 左侧认证方式下拉：历史 key_inline 统一显示为「密钥」，切换时才改写 authMethod */
const authMode = computed<"password" | "key">({
  get: () => (authMethod.value === "key" || authMethod.value === "key_inline" ? "key" : "password"),
  set: (v) => {
    authMethod.value = v;
  },
});

/** 引用的已存密码（秘钥库 credentials）id；选中后密码行显示只读凭据条，× 可改回手动输入 */
const selectedCredentialId = ref("");
/** 已存密码下拉展开态（分组下拉同款交互：mousedown.pick 防止失焦先行关闭） */
const pwMenuOpen = ref(false);
/** 选中凭据的用户名（凭据条展示 + 自动回填主机用户名） */
const selectedCredentialUser = computed(
  () => ks.credentials.find((c) => c.id === selectedCredentialId.value)?.username ?? "",
);
/** 手动输入密码：解除已存凭据引用并切回手动密码模式，避免编辑后仍解析旧凭据密码 */
const onPasswordInput = () => {
  if (!selectedCredentialId.value && authMethod.value !== "credential") return;
  selectedCredentialId.value = "";
  authMethod.value = "password";
  savePasswordAsCredential.value = false;
};

/** 点 × 清除凭据标签：同步切回手动密码模式 */
const clearCredentialRef = () => {
  selectedCredentialId.value = "";
  if (authMethod.value === "credential") authMethod.value = "password";
};

/** 已存凭据异步取回序号：快速重选或弹窗切换时丢弃旧响应 */
let credentialPickSeq = 0;

/** 下拉选中已存密码：取回明文回显到输入框（可二次编辑），回填用户名（已填不覆盖），软盘默认开=保存时同步回写 */
const pickCredential = async (id: string) => {
  const seq = ++credentialPickSeq;
  selectedCredentialId.value = id;
  pwMenuOpen.value = false;
  savePasswordAsCredential.value = true;
  try {
    const c = await ks.getCredential(id);
    if (
      seq !== credentialPickSeq ||
      !session.showNewHostDialog ||
      selectedCredentialId.value !== id
    )
      return;
    hostPassword.value = c.password;
    if (c.username && !hostUser.value.trim()) hostUser.value = c.username;
  } catch {
    if (seq !== credentialPickSeq || selectedCredentialId.value !== id) return;
    selectedCredentialId.value = "";
    savePasswordAsCredential.value = false;
  }
};

/** 下拉里的「添加新私钥」哨兵值：选中时打开右侧粘贴面板，不写入 selectedKeyId */
const ADD_KEY_OPTION = "__add_key__";
const selectedKeyId = ref("");
const showKeyImport = ref(false);
const newKeyId = ref("");
const newKeyData = ref("");
const newKeyPassphrase = ref("");
const keyImportError = ref("");

/** 密钥下拉变更：选中哨兵项则打开粘贴面板，否则切到密钥认证 */
const onKeySelectChange = () => {
  if (selectedKeyId.value === ADD_KEY_OPTION) {
    selectedKeyId.value = "";
    keyImportError.value = "";
    showKeyImport.value = true;
    return;
  }
  authMethod.value = "key";
};

/** 关闭粘贴面板并清空敏感内容 */
const cancelKeyImport = () => {
  showKeyImport.value = false;
  keyImportError.value = "";
  newKeyId.value = "";
  newKeyData.value = "";
  newKeyPassphrase.value = "";
};

/** 导入粘贴的新私钥并直接选中它 */
const confirmImportKey = async () => {
  const id = newKeyId.value.trim();
  if (!id) {
    keyImportError.value = t("dialog.host.errorKeyName");
    return;
  }
  if (!newKeyData.value.trim()) {
    keyImportError.value = t("dialog.host.errorKeyData");
    return;
  }
  keyImportError.value = "";
  try {
    await ks.importKey(id, newKeyData.value, newKeyPassphrase.value || null, "");
    selectedKeyId.value = id;
    authMethod.value = "key";
    cancelKeyImport();
  } catch (e) {
    keyImportError.value = String(e);
  }
};

/** X11 转发依赖 Windows 下的 VcXsrv，其他平台不展示该配置 */
const IS_WINDOWS = /win/i.test(navigator.platform);
// SSH X11 转发：仅对 SSH 主机有意义；DISPLAY 仅允许回环（后端强制校验）
const x11Forwarding = ref(false);
/** SSH 连接成功后自动进入的远端路径（仅 SSH 主机使用） */
const defaultPath = ref("");
/** 本地 X Server DISPLAY，如 127.0.0.1:0.0 或 127.0.0.1:6000 */
const x11Display = ref("");
/** X11 认证 cookie（敏感，不回填明文；留空适配禁用访问控制的 X Server） */
const x11Cookie = ref("");

// 弹窗打开（新建或编辑）时预填表单；同时监听显隐与编辑目标，任一变化都重算
watch(
  () => [session.showNewHostDialog, session.editingHostId] as const,
  ([open]) => {
    credentialPickSeq++; // 弹窗开关或切换编辑目标时作废旧凭据异步请求
    if (!open) return;
    // 每次打开都清空上一轮私钥粘贴面板，避免私钥残留在内存/界面
    cancelKeyImport();
    showHostPassword.value = false;
    savePasswordAsCredential.value = false;
    void ks.loadKeys();
    void ks.loadCredentials();
    if (session.editingHostId) {
      const h = session.findHostById(session.editingHostId);
      if (!h) {
        session.editingHostId = null;
        return;
      }
      hostName.value = h.name ?? "";
      hostRemark.value = h.remark ?? "";
      hostGroupName.value = session.hostCurrentPath(h.id).join("/") || (session.hostGroups[0]?.name ?? "");
      hostAddress.value = h.address ?? "";
      hostUser.value = h.user ?? "";
      hostPassword.value = "";
      hostPort.value = h.port ?? 22;
      hostIcon.value = typeof h.icon === "number" ? h.icon : 0xf31a;
      // 无显式颜色（或旧版默认蓝）时，取列表实际展示的品牌色，保证预览与列表一致
      hostColor.value = h.iconColor && h.iconColor.toLowerCase() !== "#89b4fa" ? h.iconColor : hostGlyphHexColor(h);
      authMethod.value = h.authMethod || "password";
      selectedKeyId.value = h.keyId ?? "";
      selectedCredentialId.value = h.credentialId ?? "";
      defaultPath.value = h.defaultPath ?? "";
      x11Forwarding.value = h.x11Forwarding ?? false;
      x11Display.value = h.x11Display ?? "";
      x11Cookie.value = ""; // cookie 敏感，不回填明文；留空表示沿用原值或禁用访问控制
    } else {
      // 分组不预填：输入框只显示灰色提示，聚焦后可选择已有分组或直接输入新路径
      hostGroupName.value = "";
      hostName.value = "";
      hostRemark.value = "";
      hostAddress.value = "";
      hostUser.value = "";
      hostPassword.value = "";
      hostPort.value = 22;
      hostIcon.value = 0xf31a;
      hostColor.value = randomColor();
      authMethod.value = "password";
      selectedKeyId.value = "";
      selectedCredentialId.value = "";
      defaultPath.value = "";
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
  // 密码行：选中已存密码或手动输入密码任一即可；密钥行需选中密钥
  if (authMode.value === "key") return !!selectedKeyId.value;
  return !!selectedCredentialId.value || hostPassword.value.length > 0;
});

/** 密码保存按钮（软盘）：只在手动输入了密码、且没有引用已管理密码时出现，位置在输入框左侧 */
const showSaveCredToggle = computed(
  () => !selectedCredentialId.value && hostPassword.value.length > 0,
);

/** 密码模式下勾选：把输入的密码存为凭据对，主机改为引用凭据（改密码只需改秘钥库一处） */
const savePasswordAsCredential = ref(false);
/** 自动生成的凭据对 id：用户@地址（用户名留空退回地址），与秘钥面板展示一致 */
const credentialAutoId = computed(() => {
  const u = hostUser.value.trim();
  const a = hostAddress.value.trim();
  return u ? `${u}@${a}` : a;
});
/** 软盘按钮提示：未选已存密码=新建凭据对；已选=把当前输入同步回写该密码 */
const credToggleTitle = computed(() => {
  if (savePasswordAsCredential.value) {
    return selectedCredentialId.value
      ? t("dialog.host.saveCredKeep", { id: selectedCredentialId.value })
      : t("dialog.host.saveCredOff");
  }
  return selectedCredentialId.value
    ? t("dialog.host.saveCredUpdate", { id: selectedCredentialId.value })
    : t("dialog.host.saveCredCreate", { name: credentialAutoId.value });
});

/** 保存主机；connect=true 时保存后立即连接（新建）或继续连接（编辑补全凭据） */
const saveHost = (connect: boolean) => {
  if (!canConfirm.value) return;
  const targetAddress = hostAddress.value.trim();
  // 名称可空时用地址兜底，避免分组树里出现空白行；补全凭据场景始终继续连接
  const connectAfter = session.connectAfterHostEdit || connect;
  const editingId = session.editingHostId;
  // 密码行生效逻辑优先级：已选已存密码（软盘开=编辑内容同步回写该密码）> 软盘新建 > 手动输入。
  // credential 引用模式下明文只落加密 KV、不进主机表
  let effectiveAuthMethod = authMethod.value;
  let effectiveCredentialId: string | undefined;
  if (authMethod.value === "password" || authMethod.value === "credential") {
    if (selectedCredentialId.value) {
      effectiveAuthMethod = "credential";
      effectiveCredentialId = selectedCredentialId.value;
      if (savePasswordAsCredential.value && hostPassword.value.length > 0) {
        void ks.createCredential(effectiveCredentialId, hostUser.value.trim(), hostPassword.value);
      }
    } else if (savePasswordAsCredential.value && hostPassword.value.length > 0) {
      effectiveAuthMethod = "credential";
      effectiveCredentialId = credentialAutoId.value;
      void ks.createCredential(effectiveCredentialId, hostUser.value.trim(), hostPassword.value);
    }
  }
  const payload = {
    // 名称留空时默认用「用户@IP」；未填用户则退回 IP，避免分组树出现空白行
    name: hostName.value.trim() || (hostUser.value.trim() ? `${hostUser.value.trim()}@${targetAddress}` : targetAddress),
    // 备注归一化（去空白 + 255 字符截断）统一交给 store；这里始终传字符串，空串表示清空已有备注
    remark: hostRemark.value,
    groupName: hostGroupName.value.trim(),
    address: targetAddress, // 去首尾空格，避免 "192.168.100.137 " 之类被原样传后端导致解析失败 (os error 11001)
    user: hostUser.value.trim(),
    password: hostPassword.value, // 密码不 trim（可能含有意空格）
    port: Number(hostPort.value) || 22,
    icon: hostIcon.value,
    iconColor: hostColor.value,
    authMethod: effectiveAuthMethod,
    // key/inline 才写 keyId；credential 写 credentialId（密码明文仅存后端加密 KV，host.password 留空）
    keyId: effectiveAuthMethod === "key" || effectiveAuthMethod === "key_inline" ? selectedKeyId.value : undefined,
    // 显式传空串：编辑主机切回手动密码/密钥模式时清除旧 credentialId
    credentialId: effectiveAuthMethod === "credential" ? effectiveCredentialId : "",
    defaultPath: defaultPath.value.trim(),
    x11Forwarding: x11Forwarding.value,
    x11Display: x11Display.value.trim(),
    x11Cookie: x11Cookie.value || undefined,
  };
  if (editingId) {
    session.updateHost(editingId, payload);
    session.editingHostId = null;
  } else {
    session.createHost(payload, connectAfter);
  }
  session.showNewHostDialog = false;
  session.connectAfterHostEdit = false;
  // 编辑场景的连接（如补全凭据）在保存后继续发起
  if (connectAfter && editingId) {
    const host = session.findHostById(editingId);
    if (host) session.openHostNewTab(host);
  }
};
/** 仅添加 / 保存，不自动连接（新建主机默认行为） */
const confirmHost = () => saveHost(false);
/** 添加并立即连接 */
const confirmAndConnect = () => saveHost(true);
const cancelHost = () => {
  session.editingHostId = null;
  session.connectAfterHostEdit = false;
  session.showNewHostDialog = false;
};
/** 关闭最上层：右侧私钥面板是独立一层，先关面板；面板已关时才关闭主机弹窗 */
const closeTopLayer = () => {
  if (showKeyImport.value) {
    cancelKeyImport();
    return;
  }
  cancelHost();
};
/** 引导配置 VcXsrv：关闭主机弹窗并跳到设置页（未保存输入会丢弃，属主动跳转） */
const gotoX11Settings = () => {
  cancelHost();
  panel.selectPanel("settings");
};
</script>

<template>
  <Teleport to="body">
    <div v-if="session.showNewHostDialog" class="modal-mask" @click.self="closeTopLayer" v-esc-close="closeTopLayer">
      <div class="modal">
        <div class="modal-title">{{ session.connectAfterHostEdit ? t("dialog.host.title.credential") : session.editingHostId ? t("dialog.host.title.edit") : t("dialog.host.title.add") }}</div>
        <div class="modal-body host-form">
          <p v-if="session.connectAfterHostEdit" class="modal-desc">{{ t("dialog.host.descCredential") }}</p>
          <!-- 两列紧凑排布：IP+端口、用户名+主机名、分组+备注并排，减少纵向行数 -->
          <label class="modal-row">
            <span>IP</span>
            <input v-model="hostAddress" :placeholder="t('dialog.host.addressPlaceholder')" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>{{ t("dialog.host.portLabel") }}</span>
            <input v-model="hostPort" type="number" placeholder="22" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>{{ t("dialog.host.userLabel") }}</span>
            <input v-model="hostUser" :placeholder="t('dialog.host.userPlaceholder')" @keyup.enter="confirmHost" />
          </label>
          <label class="modal-row">
            <span>{{ t("dialog.host.nameLabel") }}</span>
            <input v-model="hostName" :placeholder="t('dialog.host.namePlaceholder')" @keyup.enter="confirmHost" />
          </label>
          <!-- 认证方式与凭据同一行：左侧选密码 / 密钥；密码行可手动输入，也可下拉选已保存密码 -->
          <label class="modal-row form-full">
            <span>{{ t("dialog.host.authLabel") }}</span>
            <select v-model="authMode" class="auth-mode-select">
              <option value="password">{{ t("dialog.host.authPassword") }}</option>
              <option value="key">{{ t("dialog.host.authKey") }}</option>
            </select>
            <div v-if="authMode === 'password'" class="pw-field" @focusout="pwMenuOpen = false">
              <!-- 已存密码以输入框内左侧小标签提示，输入框始终可编辑：开始输入即自动切回手动模式 -->
              <span v-if="selectedCredentialId" class="pw-cred-tag" :title="t('dialog.host.credTagTitle', { id: selectedCredentialId, user: selectedCredentialUser })">
                <svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <rect x="3.5" y="7" width="9" height="6.5" rx="1.2" />
                  <path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" />
                </svg>
                <span class="pw-cred-tag-text">{{ selectedCredentialId }}</span>
                <button type="button" class="pw-cred-clear" :title="t('dialog.host.credClearTitle')" @click="clearCredentialRef">
                  <svg width="10" height="10" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true">
                    <path d="M4 4l8 8M12 4l-8 8" />
                  </svg>
                </button>
              </span>
              <!-- 保存密码按钮：贴输入框左内侧，只有手动输入了密码时才出现 -->
              <button
                v-if="showSaveCredToggle"
                type="button"
                class="pw-cred-toggle"
                :class="{ active: savePasswordAsCredential }"
                :title="credToggleTitle"
                @click="savePasswordAsCredential = !savePasswordAsCredential"
              >
                <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M3.5 2.5h7.5l2 2v9h-9.5z" />
                  <path d="M6 2.5v3h4v-3" />
                  <path d="M5.5 13v-4h5v4" />
                </svg>
              </button>
              <input
                v-model="hostPassword"
                :class="{ 'has-tag': !!selectedCredentialId, 'has-save': showSaveCredToggle }"
                :type="showHostPassword ? 'text' : 'password'"
                :placeholder="session.editingHostId ? t('dialog.host.passwordPlaceholderEdit') : t('dialog.host.passwordPlaceholder')"
                @input="onPasswordInput"
                @keyup.enter="confirmHost"
              />
              <button
                v-if="!selectedCredentialId && hostPassword.length"
                type="button"
                class="pw-toggle"
                :title="showHostPassword ? t('dialog.host.hidePassword') : t('dialog.host.showPassword')"
                @click="showHostPassword = !showHostPassword"
              >
                <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M1.5 8S4 3.8 8 3.8 14.5 8 14.5 8 12 12.2 8 12.2 1.5 8 1.5 8z" />
                  <circle cx="8" cy="8" r="2.1" />
                  <path v-if="showHostPassword" d="M2.6 2.6l10.8 10.8" />
                </svg>
              </button>
              <!-- 已存密码下拉（分组下拉同款交互） -->
              <button
                type="button"
                class="pw-caret"
                :title="t('dialog.host.pickCredential')"
                @mousedown.prevent="pwMenuOpen = !pwMenuOpen"
              >
                <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M4 6l4 4 4-4" />
                </svg>
              </button>
              <div v-show="pwMenuOpen" class="group-pop pw-pop">
                <div v-if="!ks.credentials.length" class="pw-pop-empty">{{ t("dialog.host.credEmpty") }}</div>
                <div v-for="c in ks.credentials" :key="c.id" @mousedown.prevent="pickCredential(c.id)">
                  {{ c.id }}（{{ c.username }}）
                </div>
              </div>
            </div>
            <div v-else class="auth-key-body">
              <select v-model="selectedKeyId" class="auth-key-select" @change="onKeySelectChange">
                <option value="">{{ t("dialog.host.keyPlaceholder") }}</option>
                <option v-for="k in ks.keys" :key="k.id" :value="k.id">{{ k.id }}（{{ k.algorithm }}）</option>
                <option :value="ADD_KEY_OPTION">{{ t("dialog.host.addNewKeyOption") }}</option>
              </select>
              <span v-if="authMethod === 'key_inline'" class="auth-key-empty">{{ t("dialog.host.keyInlineHint") }}</span>
            </div>
          </label>
          <!-- 分组 / 备注属于展示与归类信息，放在连接参数之后 -->
          <label class="modal-row">
            <span>{{ t("dialog.host.groupLabel") }}</span>
            <div class="group-combo">
              <input
                v-model="hostGroupName"
                :placeholder="t('dialog.host.groupPlaceholder')"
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
                  {{ groupDisplayName(g.name) }}
                </div>
              </div>
            </div>
          </label>
          <!-- 备注：仅展示用，悬停主机项时以 tooltip 显示；255 字符上限与后端校验一致 -->
          <label class="modal-row">
            <span>{{ t("dialog.host.remarkLabel") }}</span>
            <input
              v-model="hostRemark"
              :maxlength="HOST_REMARK_MAX"
              :placeholder="t('dialog.host.remarkPlaceholder')"
              @keyup.enter="confirmHost"
            />
          </label>
          <!-- SSH 默认进入路径：仅 SSH 主机展示，本地预设主机编辑时不显示 -->
          <label v-if="!session.editingHostId || hostAddress.trim() || defaultPath" class="modal-row form-full">
            <span>{{ t("dialog.host.defaultPathLabel") }}</span>
            <input
              v-model="defaultPath"
              :placeholder="t('dialog.host.defaultPathPlaceholder')"
              @keyup.enter="confirmHost"
            />
          </label>
          <!-- SSH X11 转发（仅 Windows）：远端 GUI 程序经此连接显示到本地 X Server（仅回环地址） -->
          <div v-if="IS_WINDOWS" class="x11-block">
            <label class="modal-row x11-toggle">
              <span>{{ t("dialog.host.x11Label") }}</span>
              <input v-model="x11Forwarding" type="checkbox" />
              <small>
                {{ t("dialog.host.x11HintPrefix") }}<button type="button" class="x11-settings-link" @click.stop.prevent="gotoX11Settings">{{ t("dialog.host.x11HintLink") }}</button>{{ t("dialog.host.x11HintSuffix") }}
              </small>
            </label>
            <div class="x11-details" :class="{ open: x11Forwarding }">
              <div class="x11-details-inner">
                <label class="modal-row">
                  <span>DISPLAY</span>
                  <input v-model="x11Display" :disabled="!x11Forwarding" :placeholder="t('dialog.host.displayPlaceholder')" @keyup.enter="confirmHost" />
                </label>
                <label class="modal-row">
                  <span>Cookie</span>
                  <input v-model="x11Cookie" type="password" :disabled="!x11Forwarding" :placeholder="session.editingHostId ? t('dialog.host.cookiePlaceholderEdit') : t('dialog.host.cookiePlaceholder')" @keyup.enter="confirmHost" />
                </label>
              </div>
            </div>
          </div>
          <label class="modal-row icon-row form-full">
            <span>{{ t("dialog.host.iconLabel") }}</span>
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
              ><span class="icon-glyph">{{ nf(ic.cp) }}</span></button>
            </div>
          </label>
          <label class="modal-row color-row form-full">
            <span>{{ t("dialog.host.colorLabel") }}</span>
            <div class="color-row-body">
              <input
                class="color-input"
                type="color"
                v-model="hostColor"
                :title="t('dialog.host.customColorTitle')"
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
                  v-if="hostColor.toLowerCase() !== DEFAULT_HOST_COLOR"
                  type="button"
                  class="swatch clear"
                  :title="t('dialog.host.resetColorTitle')"
                  @click="hostColor = DEFAULT_HOST_COLOR"
                >×</button>
              </div>
            </div>
          </label>
        </div>
        <div class="modal-actions">
          <button class="btn" @click="cancelHost">{{ t("dialog.host.cancel") }}</button>
          <template v-if="session.editingHostId">
            <button class="btn ok" :disabled="!canConfirm" @click="confirmHost">
              {{ session.connectAfterHostEdit ? t("dialog.host.saveAndConnect") : t("dialog.host.save") }}
            </button>
          </template>
          <template v-else>
            <button class="btn" :disabled="!canConfirm" @click="confirmAndConnect">{{ t("dialog.host.addAndConnect") }}</button>
            <button class="btn ok" :disabled="!canConfirm" @click="confirmHost">{{ t("dialog.host.add") }}</button>
          </template>
        </div>
        <!-- 从密钥下拉的「添加新私钥…」展开：贴在弹窗右侧，导入后自动选中 -->
        <div v-if="showKeyImport" class="key-import-panel">
          <div class="modal-title">{{ t("dialog.host.keyPanelTitle") }}</div>
          <div class="modal-body">
            <label class="modal-row">
              <span>{{ t("dialog.host.keyNameLabel") }}</span>
              <input v-model="newKeyId" :placeholder="t('dialog.host.keyNamePlaceholder')" />
            </label>
            <label class="modal-row">
              <span>{{ t("dialog.host.keyDataLabel") }}</span>
              <textarea v-model="newKeyData" rows="7" class="kip-area" :placeholder="t('dialog.host.keyDataPlaceholder')"></textarea>
            </label>
            <label class="modal-row">
              <span>{{ t("dialog.host.keyPassLabel") }}</span>
              <input v-model="newKeyPassphrase" type="password" :placeholder="t('dialog.host.keyPassPlaceholder')" />
            </label>
            <p v-if="keyImportError" class="kip-error">{{ keyImportError }}</p>
          </div>
          <div class="modal-actions">
            <button class="btn" @click="cancelKeyImport">{{ t("dialog.host.cancel") }}</button>
            <button class="btn ok" :disabled="ks.busy" @click="confirmImportKey">{{ ks.busy ? t("dialog.host.importing") : t("dialog.host.import") }}</button>
          </div>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>

<style scoped>
/* 弹窗加宽以承载两列紧凑排布（字段仍一眼可见，纵向行数明显减少） */
.modal {
  width: 620px;
  max-width: calc(100vw - 48px);
  /* 右侧私钥粘贴面板以此为定位基准 */
  position: relative;
}
/* 两列网格：相邻字段并排；认证 / 默认路径 / X11 / 图标 / 颜色占满整行 */
.host-form {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  column-gap: 12px;
  row-gap: 10px;
}
.host-form > .modal-desc,
.host-form > .form-full,
.host-form > .x11-block {
  grid-column: 1 / -1;
}
.host-form .modal-row {
  min-width: 0;
}
/* 「添加新私钥」侧挂面板：贴在弹窗右侧，样式与弹窗保持一致 */
.key-import-panel {
  position: absolute;
  top: 0;
  left: calc(100% + 10px);
  width: 300px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 8px;
  box-shadow: 0 12px 40px rgba(0, 0, 0, 0.55);
}
.kip-area {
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
.kip-error {
  margin: 0;
  color: var(--danger);
  font-size: calc(var(--ui-font-size) - 2px);
}
/* X11 转发配置块：与常规字段留一条分隔线，提示文字弱化 */
.x11-block {
  border-top: 1px solid var(--border);
  padding-top: 8px;
  margin-top: 2px;
}
/* X11 明细：用 grid 行高 0fr↔1fr 过渡，展开/收起时弹窗高度平滑变化，不再瞬间跳变 */
.x11-details {
  display: grid;
  grid-template-rows: 0fr;
  transition: grid-template-rows 0.18s ease;
}
.x11-details.open {
  grid-template-rows: 1fr;
}
.x11-details-inner {
  min-height: 0;
  overflow: hidden;
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
  padding-top: 10px;
}
.x11-details-inner .modal-row {
  min-width: 0;
}
/* 表单标签列随字号缩放：默认 44px 放不下 DISPLAY 等较长标签，会压到输入框上 */
.host-form .modal-row > span {
  width: 4.8em;
  text-align: right;
}
/* 勾选框恢复原生尺寸：避免继承 .modal-row input 的 flex:1 与内边距，导致左边缘比输入框偏右 */
.x11-toggle input[type="checkbox"] {
  flex: 0 0 auto;
  width: 14px;
  height: 14px;
  margin: 0;
  padding: 0;
}
.x11-toggle small {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.3;
  white-space: nowrap;
}
/* 指引链接：跳转设置页配置 VcXsrv 路径 */
.x11-settings-link {
  padding: 0;
  border: none;
  background: none;
  color: var(--accent);
  font: inherit;
  font-size: inherit;
  text-decoration: underline;
  cursor: default;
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
/* Nerd Font 图标的左右 bearing 不对称，flex 居中后视觉上会偏右；统一向左补偿 1px */
.icon-glyph {
  display: inline-block;
  transform: translateX(-1px);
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
/* 认证方式左下拉：固定宽度，右侧留给密码框 / 密钥下拉 */
.modal-row .auth-mode-select {
  flex: 0 0 92px;
}
/* 原生 select 在 WebKit 下自带很高的内边距，明显比输入框高；若是强行压到输入框高度，
   又会把文字上下裁掉。这里认证行的下拉改成自绘外观：高度与同行输入框一致，
   箭头用跟随主题前景色的渐变绘制 */
.host-form .modal-row .auth-mode-select,
.host-form .modal-row .auth-key-select,
.host-form .modal-row .pw-field input {
  height: calc(var(--ui-font-size) + 13px);
  box-sizing: border-box;
}
.host-form .modal-row .auth-mode-select,
.host-form .modal-row .auth-key-select {
  padding: 5px 24px 5px 8px;
  /* 行盒高度必须落在内容盒内：否则列向 flex 的自动最小高度会把下拉顶高（26px→29px），
     切换密码/密钥时弹窗跟着变高 */
  line-height: calc(var(--ui-font-size) + 1px);
  -webkit-appearance: none;
  appearance: none;
  background-image:
    linear-gradient(45deg, transparent 50%, var(--fg-muted) 50%),
    linear-gradient(135deg, var(--fg-muted) 50%, transparent 50%);
  background-position:
    calc(100% - 14px) calc(50% - 2px),
    calc(100% - 9px) calc(50% - 2px);
  background-size: 5px 5px;
  background-repeat: no-repeat;
  text-overflow: ellipsis;
}
/* 密码框 + 常驻显示/隐藏按钮（不依赖原生按钮的焦点态） */
.pw-field {
  position: relative;
  flex: 1;
  min-width: 0;
  display: flex;
}
.modal-row .pw-field input {
  flex: 1;
  min-width: 0;
  /* 右侧两个小按钮（明文切换 / 已存密码下拉）、左侧一个保存按钮，分别预留空间 */
  padding-right: 52px;
}
/* 左侧出现保存按钮时让出位置，避免图标压住输入内容 */
.modal-row .pw-field input.has-save {
  padding-left: 30px;
}
.pw-field input::-ms-reveal {
  display: none;
}
/* 密码行右侧按钮自右向左排布：下拉箭头最右，明文切换居中，软盘保存最左 */
.pw-caret {
  position: absolute;
  right: 3px;
  top: 50%;
  transform: translateY(-50%);
  width: 22px;
  height: 22px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: var(--fg-dim);
  cursor: pointer;
  border-radius: 4px;
}
.pw-caret:hover {
  color: var(--fg);
}
/* 已存密码下拉：复用 .group-pop 基础样式，铺满整个输入框宽度 */
.pw-pop {
  min-width: 100%;
}
.pw-pop-empty {
  color: var(--fg-dim);
  cursor: default !important;
}
/* 输入框内左侧的已存密码标签：小锁 + id（截断）+ ×；开始输入即消失 */
.pw-cred-tag {
  position: absolute;
  left: 5px;
  top: 50%;
  transform: translateY(-50%);
  z-index: 1;
  max-width: 45%;
  display: flex;
  align-items: center;
  gap: 4px;
  height: 20px;
  padding: 0 2px 0 6px;
  border: 1px solid var(--border-strong);
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1;
}
.pw-cred-tag-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.modal-row .pw-field input.has-tag {
  padding-left: 8px;
}
.pw-cred-clear {
  flex: none;
  width: 20px;
  height: 20px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: none;
  color: var(--fg-dim);
  cursor: pointer;
  border-radius: 4px;
}
.pw-cred-clear:hover {
  color: var(--fg);
  background: var(--border-strong);
}
.pw-toggle {
  position: absolute;
  right: 27px;
  top: 50%;
  transform: translateY(-50%);
  width: 22px;
  height: 22px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: var(--fg-dim);
  cursor: default;
}
.pw-toggle:hover {
  color: var(--fg);
}
/* 保存为凭据对的开关：贴输入框左内侧，随「有密码输入且未引用已管理密码」显隐 */
.pw-cred-toggle {
  position: absolute;
  left: 3px;
  top: 50%;
  transform: translateY(-50%);
  width: 22px;
  height: 22px;
  padding: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: none;
  color: var(--fg-muted);
  cursor: pointer;
  border-radius: 4px;
}
.pw-cred-toggle:hover {
  color: var(--fg);
}
.pw-cred-toggle.active {
  color: var(--accent);
}
.pw-toggle:hover {
  color: var(--fg);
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
  /* 这里是列向 flex 容器：flex:1 会作用在主轴上把下拉撑高，宽度交给 stretch 铺满即可 */
  min-width: 0;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  background: var(--bg-base);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
}
</style>
