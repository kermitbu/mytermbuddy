<script setup lang="ts">
/**
 * SshKeysPanel —— SSH 密钥管理 + 已保存密码库
 *
 * 上块：密钥（生成 ed25519·RSA / 导入任意 OpenSSH-PEM / 列表含算法徽标·指纹·绑定数 / 推送公钥 / 删除）。
 * 下块：密码（新建 / 列表脱敏 / 删除）——主机添加/编辑时密码下拉的数据源。
 * 推送公钥复用当前活动会话的 SSH 连接（M1b 暴露的 Handle 开 exec channel，不影响 PTY）。
 *
 * 风格与 QuickCommandsPanel 一致：分区头折叠 + 工具按钮 + 弹窗。
 */
import { onMounted, ref } from "vue";
import { useSshKeysStore } from "../stores/sshKeysStore";
import { usePaneStore } from "../stores/paneStore";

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

// --- 凭据弹窗 ---
const showCred = ref(false);
const credId = ref("");
const credUser = ref("");
const credPw = ref("");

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

const confirmGen = async () => {
  const id = genId.value.trim();
  if (!id) return;
  try {
    await ks.generateKey(id, genType.value, genComment.value.trim());
    showGen.value = false;
    genId.value = "";
    genComment.value = "";
    showTip("密钥已生成（私钥已加密落盘）");
  } catch (e) {
    showTip("生成失败：" + String(e));
  }
};

const confirmImport = async () => {
  const id = impId.value.trim();
  const data = impData.value.trim();
  if (!id || !data) return;
  try {
    await ks.importKey(id, data, impPass.value || null, impComment.value.trim());
    showImport.value = false;
    impId.value = "";
    impData.value = "";
    impPass.value = "";
    impComment.value = "";
    showTip("密钥已导入");
  } catch (e) {
    showTip("导入失败：" + String(e));
  }
};

const confirmCred = async () => {
  const id = credId.value.trim();
  const user = credUser.value.trim();
  if (!id || !user) return;
  try {
    await ks.createCredential(id, user, credPw.value);
    showCred.value = false;
    credId.value = "";
    credUser.value = "";
    credPw.value = "";
    showTip("已保存密码");
  } catch (e) {
    showTip("保存失败：" + String(e));
  }
};

const onDeleteKey = async (id: string) => {
  const k = ks.keys.find((x) => x.id === id);
  const msg =
    k && k.bindings.length
      ? `该密钥已绑定 ${k.bindings.length} 个主机，确定删除？`
      : `确定删除密钥 ${id}？`;
  if (!window.confirm(msg)) return;
  try {
    await ks.deleteKey(id);
    showTip("已删除");
  } catch (e) {
    showTip("删除失败：" + String(e));
  }
};

const onDeleteCred = async (id: string) => {
  if (!window.confirm(`确定删除已保存密码 ${id}？引用它的主机将无法自动取用密码`)) return;
  try {
    await ks.deleteCredential(id);
    showTip("已删除");
  } catch (e) {
    showTip("删除失败：" + String(e));
  }
};

const onPush = async (keyId: string) => {
  const sid = pane.activeSessionId;
  if (!sid) {
    showTip("请先打开一个终端会话，再推送公钥");
    return;
  }
  try {
    const out = await ks.pushKey(sid, keyId);
    showTip("公钥已推送至 " + sid + (out ? "（远端已更新 authorized_keys）" : ""));
  } catch (e) {
    showTip("推送失败：" + String(e));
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
        <span class="sp-head-title">SSH 密钥</span>
        <div class="sp-tools" @click.stop>
          <button class="sp-tool" title="生成密钥" @click="showGen = true">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
          </button>
          <button class="sp-tool" title="导入私钥" @click="showImport = true">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v8M5 8l3 3 3-3M3 13h10" /></svg>
          </button>
        </div>
      </div>
      <div v-show="!collapsedKeys" class="sp-list">
        <div v-for="k in ks.keys" :key="k.id" class="sp-item key-item">
          <span class="key-badge">{{ k.algorithm }}</span>
          <span class="key-name" :title="k.id">{{ k.id }}</span>
          <span class="key-fp" :title="k.fingerprint">{{ shortFp(k.fingerprint) }}</span>
          <span v-if="k.bindings.length" class="key-bind">{{ k.bindings.length }} 绑定</span>
          <span class="key-actions" @click.stop>
            <button class="sp-tool" title="推送公钥到当前会话" @click="onPush(k.id)">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 13V5M5 8l3-3 3 3M3 3h10" /></svg>
            </button>
            <button class="sp-tool" title="删除" @click="onDeleteKey(k.id)">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
            </button>
          </span>
        </div>
        <div v-if="!ks.keys.length" class="sp-empty">暂无密钥，点击 ＋ 生成或 ↓ 导入</div>
      </div>
    </section>

    <!-- 下块：密码（主机添加/编辑的密码下拉数据源） -->
    <section class="sp-section">
      <div class="sp-head" @click="collapsedCreds = !collapsedCreds">
        <span class="sp-caret" :class="{ 'is-collapsed': collapsedCreds }">
          <svg class="chev" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4" /></svg>
        </span>
        <span class="sp-head-title">密码</span>
        <div class="sp-tools" @click.stop>
          <button class="sp-tool" title="新建已保存密码" @click="showCred = true">
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
          </button>
        </div>
      </div>
      <div v-show="!collapsedCreds" class="sp-list">
        <div v-for="c in ks.credentials" :key="c.id" class="sp-item cred-item">
          <span class="cred-name" :title="c.id">{{ c.id }}</span>
          <span class="cred-user">{{ c.username }}</span>
          <span class="cred-pw">{{ c.has_password ? "● 已存" : "○ 无密码" }}</span>
          <span class="key-actions" @click.stop>
            <button class="sp-tool" title="删除" @click="onDeleteCred(c.id)">
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>
            </button>
          </span>
        </div>
        <div v-if="!ks.credentials.length" class="sp-empty">暂无已保存密码，点击 ＋ 新建</div>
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
          <div class="modal-title">生成 SSH 密钥</div>
          <div class="modal-body">
            <label class="modal-row">
              <span>标识 ID</span>
              <input v-model="genId" placeholder="如 my-server-key" @keyup.enter="confirmGen" />
            </label>
            <label class="modal-row">
              <span>类型</span>
              <select v-model="genType">
                <option value="ed25519">ed25519（推荐）</option>
                <option value="rsa">rsa（4096 位，生成较慢）</option>
              </select>
            </label>
            <label class="modal-row">
              <span>注释</span>
              <input v-model="genComment" placeholder="可选" @keyup.enter="confirmGen" />
            </label>
          </div>
          <div class="modal-actions">
            <button class="btn" @click="showGen = false">取消</button>
            <button class="btn ok" :disabled="ks.busy" @click="confirmGen">{{ ks.busy ? '生成中…' : '生成' }}</button>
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
          <div class="modal-title">导入私钥</div>
          <div class="modal-body">
            <label class="modal-row">
              <span>标识 ID</span>
              <input v-model="impId" placeholder="如 imported-key" />
            </label>
            <label class="modal-row">
              <span>私钥</span>
              <textarea v-model="impData" rows="6" placeholder="粘贴 OpenSSH / PEM 私钥内容"></textarea>
            </label>
            <label class="modal-row">
              <span>口令</span>
              <input v-model="impPass" type="password" placeholder="加密私钥的口令（可选）" />
            </label>
            <label class="modal-row">
              <span>注释</span>
              <input v-model="impComment" placeholder="可选" />
            </label>
          </div>
          <div class="modal-actions">
            <button class="btn" @click="showImport = false">取消</button>
            <button class="btn ok" @click="confirmImport">导入</button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- 凭据弹窗 -->
    <Teleport to="body">
      <div
        v-if="showCred"
        class="modal-mask"
        @click.self="showCred = false"
        v-esc-close="() => { if (!ks.busy) showCred = false }"
      >
        <div class="modal">
          <div class="modal-title">新建已保存密码</div>
          <div class="modal-body">
            <label class="modal-row">
              <span>标识 ID</span>
              <input v-model="credId" placeholder="如 user@192.168.1.5" @keyup.enter="confirmCred" />
            </label>
            <label class="modal-row">
              <span>用户名</span>
              <input v-model="credUser" placeholder="如 root" @keyup.enter="confirmCred" />
            </label>
            <label class="modal-row">
              <span>密码</span>
              <input v-model="credPw" type="password" placeholder="登录密码" @keyup.enter="confirmCred" />
            </label>
          </div>
          <div class="modal-actions">
            <button class="btn" @click="showCred = false">取消</button>
            <button class="btn ok" @click="confirmCred">确定</button>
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
</style>
