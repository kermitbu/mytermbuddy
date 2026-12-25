/**
 * sshKeysStore —— SSH 密钥 / 凭据对管理
 *
 * 后端命令（Rust）：key_list / key_generate / key_import / key_delete / key_push、
 * credential_list / credential_create / credential_delete / credential_export_xterminal /
 * credential_export_save。
 * 凭据对明文密码仅后端内存使用（连接时），列表脱敏只暴露 has_password；
 * 导出时明文仅短暂驻留预览弹窗内存，关闭即清空。
 */
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { defineStore } from "pinia";

export interface KeyMeta {
  id: string;
  algorithm: string;
  fingerprint: string;
  comment: string;
  bindings: string[];
  created_at: number;
}

export interface KeyDetail {
  id: string;
  algorithm: string;
  fingerprint: string;
  comment: string;
  public_key: string;
  private_key: string;
  bindings: string[];
  created_at: number;
}

export interface CredentialMeta {
  id: string;
  username: string;
  has_password: boolean;
  bindings: string[];
  created_at: number;
}

export const useSshKeysStore = defineStore("ssh-keys", () => {
  const keys = ref<KeyMeta[]>([]);
  const credentials = ref<CredentialMeta[]>([]);
  const busy = ref(false);
  const error = ref<string | null>(null);

  async function loadKeys() {
    try {
      const res = await invoke<KeyMeta[]>("key_list");
      keys.value = res ?? [];
    } catch (e) {
      error.value = String(e);
    }
  }

  async function loadCredentials() {
    try {
      const res = await invoke<CredentialMeta[]>("credential_list");
      credentials.value = res ?? [];
    } catch (e) {
      error.value = String(e);
    }
  }

  async function generateKey(id: string, keyType: string, comment: string): Promise<void> {
    busy.value = true;
    error.value = null;
    try {
      await invoke("key_generate", { id, key_type: keyType, comment });
      await loadKeys();
    } catch (e) {
      error.value = String(e);
      throw e;
    } finally {
      busy.value = false;
    }
  }

  async function importKey(
    id: string,
    privateKeyData: string,
    passphrase: string | null,
    comment: string,
  ): Promise<void> {
    busy.value = true;
    error.value = null;
    try {
      await invoke("key_import", {
        id,
        private_key_data: privateKeyData,
        passphrase,
        comment,
      });
      await loadKeys();
    } catch (e) {
      error.value = String(e);
      throw e;
    } finally {
      busy.value = false;
    }
  }

  async function deleteKey(id: string): Promise<void> {
    await invoke("key_delete", { id });
    await loadKeys();
  }

  async function pushKey(sessionId: string, keyId: string): Promise<string> {
    const out = await invoke<string>("key_push", { session_id: sessionId, key_id: keyId });
    return out ?? "";
  }

  async function createCredential(
    id: string,
    username: string,
    password: string,
  ): Promise<void> {
    await invoke("credential_create", { id, username, password });
    await loadCredentials();
  }

  /** 二次编辑已存凭据：复用 credential_create 按 id 覆盖，后端保留 bindings / created_at */
  async function updateCredential(
    id: string,
    username: string,
    password: string,
  ): Promise<void> {
    await createCredential(id, username, password);
  }

  /** 取已保存密码的明文（主机弹窗回显 / 二次编辑用；仅前端临时内存，不落盘） */
  async function getCredential(id: string): Promise<{ username: string; password: string }> {
    const v = await invoke<Record<string, unknown>>("credential_get", { id });
    return { username: String(v.username ?? ""), password: String(v.password ?? "") };
  }

  async function deleteCredential(id: string): Promise<void> {
    await invoke("credential_delete", { id });
    await loadCredentials();
  }

  /** 生成 XTerminal 格式的密码导出文本（含明文密码，仅预览 / 复制瞬间持有） */
  async function exportXTerminal(): Promise<string> {
    return (await invoke<string>("credential_export_xterminal")) ?? "";
  }

  /** 把 XTerminal 格式的导出文本写到用户选定的文件 */
  async function saveExportXTerminal(path: string): Promise<void> {
    await invoke("credential_export_save", { path });
  }

  return {
    keys,
    credentials,
    busy,
    error,
    loadKeys,
    loadCredentials,
    generateKey,
    importKey,
    deleteKey,
    pushKey,
    createCredential,
    updateCredential,
    getCredential,
    deleteCredential,
    exportXTerminal,
    saveExportXTerminal,
  };
});
