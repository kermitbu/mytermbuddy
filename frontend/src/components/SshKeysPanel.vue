<script setup lang="ts">
/**
 * SshKeysPanel —— SSH 密钥管理 + 已保存密码库
 *
 * 上块：密钥（生成 ed25519·RSA / 导入任意 OpenSSH-PEM / 列表含算法徽标·指纹·绑定数 / 推送公钥 / 删除）。
 * 下块：密码（新建 / 列表脱敏 / 编辑 / 删除 / 导出 JSON 格式）——主机添加/编辑时密码下拉的数据源。
 * 推送公钥复用当前活动会话的 SSH 连接（M1b 暴露的 Handle 开 exec channel，不影响 PTY）。
 *
 * 风格与 QuickCommandsPanel 一致：分区头折叠 + 工具按钮 + 弹窗。
 */
import { computed, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import { useSshKeysStore } from "../stores/sshKeysStore";
import { usePaneStore } from "../stores/paneStore";
import { t } from "../lib/i18n";

const ks = useSshKeysStore();
const pane = usePaneStore();

const collapsedKeys = ref(false);
const collapsedCreds = ref(false);

// --- 生成弹窗 ---
const showGen = ref(false);
const genId = ref("");
const genType = ref("ed25519");
const genComment = ref("");

// --- 导入弹窗 ---
const showImport = ref(false);
const impId = ref("");
const impData = ref("");
const impPass = ref("");
const impComment = ref("");

// --- 凭据弹窗（新建 / 二次编辑共用；编辑态名称只读，明文仅临时驻留内存） ---
const showCred = ref(false);
const editingCredId = ref<string | null>(null);
const credId = ref("");
const credUser = ref("");
const credPw = ref("");

// --- 密码导出（JSON 格式，明文仅预览弹窗临时持有） ---
const showExport = ref(false);
const exportText = ref("");
const exportBusy = ref(false);
/** 复制提示的条数：按顶层凭据项计数，解析失败退回 0 */
const exportCount = computed(() => {
  if (!exportText.value) return 0;
  try {
    const parsed: unknown = JSON.parse(exportText.value);
    return Array.isArray(parsed) ? parsed.length : 0;
  } catch {
    return 0;
  }
});

const openExport = async () => {
  exportBusy.value = true;
  try {
    const text = await ks.exportJson();
    if (!text) {
      showTip(t("sshKeys.exportEmpty"));
      return;
    }
    exportText.value = text;
    showExport.value = true;
  } catch (e) {
    showTip(t("sshKeys.exportFailed", { msg: String(e) }));
  } finally {
    exportBusy.value = false;
  }
};

const closeExport = () => {
  showExport.value = false;
  exportText.value = ""; // 关闭即清空明文预览，减少驻留
};

/** 写剪贴板走 Rust 原生命令，避开 WebView 剪贴板权限弹窗 */
const copyExport = async () => {
  try {
    await invoke("write_clipboard_text", { text: exportText.value });
    showTip(t("sshKeys.exportCopied", { count: exportCount.value }));
    closeExport();
  } catch (e) {
    showTip(t("sshKeys.exportFailed", { msg: String(e) }));
  }
};

const saveExport = async () => {
  try {
    const path = await saveFileDialog({
      defaultPath: "myterm-passwords.json",
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (!path) return;
    await ks.saveExportJson(path);
    showTip(t("sshKeys.exportSaved", { path }));
    closeExport();
  } catch (e) {
    showTip(t("sshKeys.exportFailed", { msg: String(e) }));
  }
};

// --- 提示 ---
const tip = ref("");
let tipTimer: number | undefined;
const showTip = (m: string) => {
  tip.value = m;
  window.clearTimeout(tipTimer);
  tipTimer = window.setTimeout(() => (tip.value = ""), 3000);
};

const shortFp = (fp: string) => (fp.length > 26 ? fp.slice(0, 26) + "…" : fp);

onMounted(() => {
  void ks.loadKeys();
  void ks.loadCredentials();
});

/** 弹窗提交锁：拦截 Enter 连击与双击确定导致的并发 IPC */
const submitting = ref(false);

const confirmGen = async () => {
  if (submitting.value) return;
  const id = genId.value.trim();
  if (!id) return;
  submitting.value = true;
  try {
    await ks.generateKey(id, genType.value, genComment.value.trim());
    showGen.value = false;
    genId.value = "";
    genComment.value = "";
    showTip(t("sshKeys.generated"));
  } catch (e) {
    showTip(t("sshKeys.generateFailed", { msg: String(e) }));
  } finally {
    submitting.value = false;
  }
};

const confirmImport = async () => {
  if (submitting.value) return;
  const id = impId.value.trim();
  const data = impData.value.trim();
  if (!id || !data) return;
  submitting.value = true;
  try {
    await ks.importKey(id, data, impPass.value || null, impComment.value.trim());
    showImport.value = false;
    impId.value = "";
    impData.value = "";
    impPass.value = "";
    impComment.value = "";
    showTip(t("sshKeys.imported"));
  } catch (e) {
    showTip(t("sshKeys.importFailed", { msg: String(e) }));
  } finally {
    submitting.value = false;
  }
};

/** 二次编辑凭据异步取回序号：连续点不同凭据或切换新建时丢弃旧响应 */
let credEditSeq = 0;

/** 打开新建凭据弹窗：清空编辑态与临时明文 */
const openNewCred = () => {
  credEditSeq++;
  editingCredId.value = null;
  credId.value = "";
  credUser.value = "";
  credPw.value = "";
  showCred.value = true;
};

/** 打开二次编辑弹窗：按需取回明文回填，关闭即清空，不在前端持久化 */
const openCredEdit = async (id: string) => {
  const c = ks.credentials.find((x) => x.id === id);
  if (!c) return;
  const seq = ++credEditSeq;
  try {
    const detail = await ks.getCredential(id);
    if (seq !== credEditSeq) return;
    editingCredId.value = id;
    credId.value = id;
    credUser.value = detail.username;
    credPw.value = detail.password;
    showCred.value = true;
  } catch (e) {
    showTip(t("sshKeys.saveFailed", { msg: String(e) }));
  }
};

/** 关闭凭据弹窗并清空临时明文 */
const closeCredModal = () => {
  credEditSeq++;
  showCred.value = false;
  editingCredId.value = null;
  credId.value = "";
  credUser.value = "";
  credPw.value = "";
};

const confirmCred = async () => {
  if (submitting.value) return;
  const id = credId.value.trim();
  const user = credUser.value.trim();
  if (!id || !user) return;
  submitting.value = true;
  try {
    // 编辑态按原 id 覆盖，后端保留 bindings / created_at；新建态走同一命令创建新条目
    if (editingCredId.value) await ks.updateCredential(id, user, credPw.value);
    else await ks.createCredential(id, user, credPw.value);
    closeCredModal();
    showTip(t("sshKeys.credSaved"));
  } catch (e) {
    showTip(t("sshKeys.saveFailed", { msg: String(e) }));
  } finally {
    submitting.value = false;
  }
};

const onDeleteKey = async (id: string) => {
  const k = ks.keys.find((x) => x.id === id);
  const msg =
    k && k.bindings.length
      ? t("sshKeys.confirmDeleteBound", { count: k.bindings.length })
      : t("sshKeys.confirmDeleteKey", { id });
  if (!window.confirm(msg)) return;
  try {
    await ks.deleteKey(id);
    showTip(t("sshKeys.deleted"));
  } catch (e) {
    showTip(t("sshKeys.deleteFailed", { msg: String(e) }));
  }
};

const onDeleteCred = async (id: string) => {
  if (!window.confirm(t("sshKeys.confirmDeleteCred", { id }))) return;
  try {
    await ks.deleteCredential(id);
    showTip(t("sshKeys.deleted"));
  } catch (e) {
    showTip(t("sshKeys.deleteFailed", { msg: String(e) }));
  }
};

const onPush = async (keyId: string) => {
  const sid = pane.activeSessionId;
  if (!sid) {
    showTip(t("sshKeys.needTerminal"));
    return;
  }
  try {
    const out = await ks.pushKey(sid, keyId);
    showTip(out ? t("sshKeys.pushedUpdated", { target: sid }) : t("sshKeys.pushed", { target: sid }));
  } catch (e) {
    showTip(t("sshKeys.pushFailed", { msg: String(e) }));
  }
};
</script>

<template>
  <div class="sshkeys-panel">
    <!-- 上块：密钥 -->
    <section class="sp-section">
      <div class="sp-head" @click="collapsedKeys = !collapsedKeys">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsedKeys }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">{{ t("sshKeys.keysTitle") }}</span>
        <div class="sp-tools" @click.stop>
          <button class="sp-tool" :title="t('sshKeys.generate')" @click="showGen = true">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
          </button>
          <button class="sp-tool" :title="t('sshKeys.import')" @click="showImport = true">
            <!-- 导入用「文件 + 向下箭头」：与密码区块的「向上箭头」导出图标拉开形状差异，避免两个托盘箭头混淆 -->
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M9 2H5.5A1.5 1.5 0 0 0 4 3.5v9A1.5 1.5 0 0 0 5.5 14h5a1.5 1.5 0 0 0 1.5-1.5V5.5z" />
              <path d="M9 2v3.5h3.5" />
              <path d="M8 7.5v3.6M6.4 9.6L8 11.2l1.6-1.6" />
            </svg>
          </button>
        </div>
      </div>
      <div v-show="!collapsedKeys" class="sp-list">
        <div v-for="k in ks.keys" :key="k.id" class="sp-item key-item">
          <span class="key-badge">{{ k.algorithm }}</span>
          <span class="key-name" :title="k.id">{{ k.id }}</span>
          <span class="key-fp" :title="k.fingerprint">{{ shortFp(k.fingerprint) }}</span>
          <span v-if="k.bindings.length" class="key-bind">{{ t("sshKeys.bindings", { count: k.bindings.length }) }}</span>
          <span class="key-actions" @click.stop>
            <button class="sp-tool" :title="t('sshKeys.pushTitle')" @click="onPush(k.id)">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 13V5M5 8l3-3 3 3M3 3h10" /></svg>
            </button>
            <button class="sp-tool" :title="t('sshKeys.delete')" @click="onDeleteKey(k.id)">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
            </button>
          </span>
        </div>
        <div v-if="!ks.keys.length" class="sp-empty">{{ t("sshKeys.emptyKeys") }}</div>
      </div>
    </section>

    <!-- 下块：密码（主机添加/编辑的密码下拉数据源） -->
    <section class="sp-section">
      <div class="sp-head" @click="collapsedCreds = !collapsedCreds">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsedCreds }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">{{ t("sshKeys.credsTitle") }}</span>
        <div class="sp-tools" @click.stop>
          <button class="sp-tool" :disabled="exportBusy" :title="t('sshKeys.exportCreds')" @click="openExport">
            <!-- 导出用「向上箭头 + 底线」：与密钥区块的「文件 + 向下箭头」形状完全不同，避免两个箭头进/出托盘的图标混淆 -->
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 11V3m0 0L5 6m3-3l3 3" /><path d="M3.5 13h9" /></svg>
          </button>
          <button class="sp-tool" :title="t('sshKeys.newCred')" @click="openNewCred">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
          </button>
        </div>
      </div>
      <div v-show="!collapsedCreds" class="sp-list">
        <div v-for="c in ks.credentials" :key="c.id" class="sp-item cred-item">
          <span class="cred-name" :title="c.id">{{ c.id }}</span>
          <span class="cred-user">{{ c.username }}</span>
          <span class="cred-pw">{{ c.has_password ? t("sshKeys.hasPassword") : t("sshKeys.noPassword") }}</span>
          <span class="key-actions" @click.stop>
            <button class="sp-tool" :title="t('sshKeys.editCred')" @click="openCredEdit(c.id)">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M11.5 2.5l2 2M3 13l.6-2.6L10.9 3.1a1.4 1.4 0 0 1 2 2L5.6 12.4 3 13z" /></svg>
            </button>
            <button class="sp-tool" :title="t('sshKeys.delete')" @click="onDeleteCred(c.id)">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
            </button>
          </span>
        </div>
        <div v-if="!ks.credentials.length" class="sp-empty">{{ t("sshKeys.emptyCreds") }}</div>
      </div>
    </section>

    <div v-if="ks.error" class="sk-error">⚠ {{ ks.error }}</div>
    <div v-if="tip" class="sk-tip">{{ tip }}</div>

    <!-- 生成弹窗 -->
    <Teleport to="body">
      <div
        v-if="showGen"
        class="modal-mask"
        @click.self="showGen = false"
        v-esc-close="() => { if (!ks.busy) showGen = false }"
      >
        <div class="modal">
          <div class="modal-title">{{ t("sshKeys.genTitle") }}</div>
          <div class="modal-body">
            <label class="modal-row">
              <span>{{ t("sshKeys.idLabel") }}</span>
              <input v-model="genId" :placeholder="t('sshKeys.idPlaceholder')" @keyup.enter="confirmGen" />
            </label>
            <label class="modal-row">
              <span>{{ t("sshKeys.type") }}</span>
              <select v-model="genType">
                <option value="ed25519">{{ t("sshKeys.typeEd25519") }}</option>
                <option value="rsa">{{ t("sshKeys.typeRsa") }}</option>
              </select>
            </label>
            <label class="modal-row">
              <span>{{ t("sshKeys.comment") }}</span>
              <input v-model="genComment" :placeholder="t('sshKeys.optional')" @keyup.enter="confirmGen" />
            </label>
          </div>
          <div class="modal-actions">
            <button class="btn" @click="showGen = false">{{ t("sshKeys.cancel") }}</button>
            <button class="btn ok" :disabled="ks.busy || submitting" @click="confirmGen">{{ ks.busy ? t("sshKeys.generating") : t("sshKeys.generateBtn") }}</button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- 导入弹窗 -->
    <Teleport to="body">
      <div
        v-if="showImport"
        class="modal-mask"
        @click.self="showImport = false"
        v-esc-close="() => { if (!ks.busy) showImport = false }"
      >
        <div class="modal">
          <div class="modal-title">{{ t("sshKeys.import") }}</div>
          <div class="modal-body">
            <label class="modal-row">
              <span>{{ t("sshKeys.idLabel") }}</span>
              <input v-model="impId" :placeholder="t('sshKeys.importIdPlaceholder')" />
            </label>
            <label class="modal-row">
              <span>{{ t("sshKeys.privateKey") }}</span>
              <textarea v-model="impData" rows="6" :placeholder="t('sshKeys.privateKeyPlaceholder')"></textarea>
            </label>
            <label class="modal-row">
              <span>{{ t("sshKeys.passphrase") }}</span>
              <input v-model="impPass" type="password" :placeholder="t('sshKeys.passphrasePlaceholder')" />
            </label>
            <label class="modal-row">
              <span>{{ t("sshKeys.comment") }}</span>
              <input v-model="impComment" :placeholder="t('sshKeys.optional')" />
            </label>
          </div>
          <div class="modal-actions">
            <button class="btn" @click="showImport = false">{{ t("sshKeys.cancel") }}</button>
            <button class="btn ok" :disabled="submitting" @click="confirmImport">{{ t("sshKeys.importBtn") }}</button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- 凭据弹窗（新建 / 二次编辑共用） -->
    <Teleport to="body">
      <div
        v-if="showCred"
        class="modal-mask"
        @click.self="closeCredModal"
        v-esc-close="() => { if (!ks.busy) closeCredModal() }"
      >
        <div class="modal">
          <div class="modal-title">{{ editingCredId ? t("sshKeys.editCred") : t("sshKeys.newCred") }}</div>
          <div class="modal-body">
            <label class="modal-row">
              <span>{{ t("sshKeys.idLabel") }}</span>
              <input
                v-model="credId"
                :readonly="!!editingCredId"
                :placeholder="t('sshKeys.credIdPlaceholder')"
                @keyup.enter="confirmCred"
              />
            </label>
            <label class="modal-row">
              <span>{{ t("sshKeys.username") }}</span>
              <input v-model="credUser" :placeholder="t('sshKeys.usernamePlaceholder')" @keyup.enter="confirmCred" />
            </label>
            <label class="modal-row">
              <span>{{ t("sshKeys.password") }}</span>
              <input v-model="credPw" type="password" :placeholder="t('sshKeys.passwordPlaceholder')" @keyup.enter="confirmCred" />
            </label>
          </div>
          <div class="modal-actions">
            <button class="btn" @click="closeCredModal">{{ t("sshKeys.cancel") }}</button>
            <button class="btn ok" :disabled="submitting" @click="confirmCred">{{ t("sshKeys.ok") }}</button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- 密码导出弹窗：明文预览 + 二次确认，关闭时清空 -->
    <Teleport to="body">
      <div v-if="showExport" class="modal-mask" @click.self="closeExport" v-esc-close="closeExport">
        <div class="modal export-modal">
          <div class="modal-title">{{ t("sshKeys.exportTitle") }}</div>
          <div class="modal-body">
            <p class="modal-desc export-warn">{{ t("sshKeys.exportWarning") }}</p>
            <textarea class="export-preview" :value="exportText" readonly rows="10" spellcheck="false"></textarea>
          </div>
          <div class="modal-actions">
            <button class="btn" @click="closeExport">{{ t("sshKeys.cancel") }}</button>
            <button class="btn" @click="saveExport">{{ t("sshKeys.exportSave") }}</button>
            <button class="btn ok" @click="copyExport">{{ t("sshKeys.exportCopy") }}</button>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>

<style scoped src="./side-panel-shared.css"></style>

<style scoped>
.sshkeys-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  overflow-y: auto;
}

/* 列表项：算法徽标 + 名称 + 指纹截断 + 绑定数 + 操作 */
.key-item,
.cred-item {
  display: flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 8px;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
  cursor: default;
  user-select: none;
}
.key-item:hover,
.cred-item:hover {
  background: var(--hover);
}
.key-item:hover .key-actions,
.cred-item:hover .key-actions {
  display: inline-flex;
}

.key-badge {
  flex-shrink: 0;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--accent);
  background: var(--bg-base);
  border: 1px solid var(--fg-subtle);
  border-radius: 3px;
  padding: 0 4px;
  line-height: 14px;
}

.key-name,
.cred-name {
  flex-shrink: 0;
  max-width: 38%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.key-fp {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--fg-dim);
}

.key-bind {
  flex-shrink: 0;
  font-size: calc(var(--ui-font-size) - 3px);
  color: var(--warning);
}

.cred-user {
  flex-shrink: 0;
  color: var(--fg-muted);
}

.cred-pw {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-dim);
}

.key-actions {
  display: none;
  flex-shrink: 0;
  align-items: center;
  gap: 2px;
}

.sk-error {
  padding: 0 12px 8px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--danger);
  white-space: pre-wrap;
  word-break: break-all;
}

.sk-tip {
  padding: 0 12px 8px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--success);
}

/* 编辑态名称只读：弱化显示但仍可选中复制，避免误改主机引用的凭据 id */
.modal-row input[readonly] {
  opacity: 0.65;
  cursor: default;
}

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
