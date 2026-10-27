/**
 * sshKeysStore —— SSH 密钥 / 凭据对管理（Phase 6 M2 + M3）
 *
 * 后端命令（Rust）：key_list / key_generate / key_import / key_delete / key_push、
 * credential_list / credential_create / credential_delete。
 * 凭据对明文密码仅后端内存使用（连接时），列表脱敏只暴露 has_password。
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

  async function deleteCredential(id: string): Promise<void> {
    await invoke("credential_delete", { id });
    await loadCredentials();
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
    deleteCredential,
  };
});
