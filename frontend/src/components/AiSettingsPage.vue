<script setup lang="ts">
/**
 * AiSettingsPage —— 主区「AI 设置」页面（由 dock 的机器人图标或 Alt+Shift+A 打开）
 *
 * - 模型服务：Base URL / 模型 / 温度 / 最大 token 直连 configStore（config.yaml）；
 * - API Key：单独调用 secrets 的加密存储（命名空间 ai），不写入 config.yaml；
 * - 测试连接：先落盘当前配置与密钥，再调用后端 ai_test 发一条极短请求。
 *
 * 关闭方式：右上角 ×、Esc、再次点击 dock 的 AI 图标。
 */
import { onMounted, onUnmounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePanelStore } from "../stores/panelStore";
import { useConfigStore } from "../stores/configStore";
import { getPanelIconSvg } from "./icons";

const panel = usePanelStore();
const cfg = useConfigStore();
const robotIcon = getPanelIconSvg("ai");

/** AES 加密存储中的命名空间 / 键（与后端 ai.rs 保持一致） */
const SECRET_NS = "ai";
const SECRET_KEY = "apiKey";

const apiKey = ref("");
const keyLoaded = ref(false);
const savingKey = ref(false);
const keyStatus = ref("");

const testing = ref(false);
const testStatus = ref("");
const testError = ref("");

/** 读取已保存的 API Key（password 输入框，用户可修改后重新保存） */
const loadKey = async () => {
  try {
    const value = await invoke<string | null>("secret_kv_get", {
      ns: SECRET_NS,
      k: SECRET_KEY,
    });
    apiKey.value = value ?? "";
    keyLoaded.value = true;
  } catch (err) {
    keyStatus.value = `读取密钥失败：${String(err)}`;
  }
};

/** 保存密钥：留空时删除，避免加密存储里残留空串 */
const saveKey = async () => {
  const key = apiKey.value.trim();
  try {
    if (key) {
      await invoke("secret_kv_set", { ns: SECRET_NS, k: SECRET_KEY, v: key });
      keyStatus.value = "已保存到本机加密存储";
    } else {
      await invoke("secret_kv_remove", { ns: SECRET_NS, k: SECRET_KEY });
      keyStatus.value = "已清除密钥（本地服务通常无需鉴权）";
    }
    apiKey.value = key;
  } catch (err) {
    keyStatus.value = `保存失败：${String(err)}`;
  }
};

/** baseUrl / model 由 configStore 防抖落盘；测试前先同步写一次，保证后端读到的是最新值 */
const flushConfig = async () => {
  // 数字输入框被清空时 v-model.number 会得到空串，先收敛成合法数值再落盘
  const ai = cfg.config.ai;
  const temperature = Number(ai.temperature);
  const maxTokens = Number(ai.maxTokens);
  ai.temperature = Number.isFinite(temperature) ? Math.min(2, Math.max(0, temperature)) : 0.2;
  ai.maxTokens = Number.isFinite(maxTokens) ? Math.min(32768, Math.max(0, Math.trunc(maxTokens))) : 1024;
  await invoke("set_config", { config: cfg.config });
};

const testConnection = async () => {
  if (testing.value) return;
  testing.value = true;
  testStatus.value = "";
  testError.value = "";
  try {
    await saveKey();
    await flushConfig();
    testStatus.value = await invoke<string>("ai_test");
  } catch (err) {
    testError.value = String(err);
  } finally {
    testing.value = false;
  }
};

/** 关闭页面：复用 selectPanel 的切换语义（已打开 → 关闭并取消图标高亮） */
const close = () => panel.selectPanel("ai");

const onKeydown = (e: KeyboardEvent) => {
  if (e.key === "Escape") close();
};
onMounted(() => {
  window.addEventListener("keydown", onKeydown);
  void loadKey();
});
onUnmounted(() => window.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div class="ai-page">
    <header class="ap-head-row">
      <div class="ap-title-wrap">
        <span class="ap-robot" v-html="robotIcon" />
        <h1 class="page-title">AI 设置</h1>
      </div>
      <button class="close-btn" title="关闭 (Esc)" @click="close">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 3l10 10M13 3L3 13" /></svg>
      </button>
    </header>

    <div class="settings-body">
      <!-- ===== 模型服务 ===== -->
      <section class="settings-group">
        <h2 class="group-title">模型服务（OpenAI 兼容）</h2>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">接口地址</div>
            <div class="setting-desc">
              填到 <code>/v1</code> 即可，调用时会自动追加
              <code>/chat/completions</code>。例如 OpenAI：
              <code>https://api.openai.com/v1</code>；Ollama：
              <code>http://127.0.0.1:11434/v1</code>。
            </div>
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="cfg.config.ai.baseUrl"
              type="text"
              spellcheck="false"
              placeholder="https://api.openai.com/v1"
            />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">模型</div>
            <div class="setting-desc">模型名需与服务端一致，如 <code>gpt-4o-mini</code>、<code>qwen2.5-coder</code>。</div>
          </div>
          <div class="setting-control wide-control">
            <input
              v-model="cfg.config.ai.model"
              type="text"
              spellcheck="false"
              placeholder="gpt-4o-mini"
            />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">API Key</div>
            <div class="setting-desc">
              加密保存在本机，不写入 <code>config.yaml</code>；本地无鉴权服务可留空。
            </div>
          </div>
          <div class="setting-control wide-control key-control">
            <input
              v-model="apiKey"
              type="password"
              autocomplete="new-password"
              spellcheck="false"
              :placeholder="keyLoaded ? '未设置（本地服务可留空）' : '读取中…'"
            />
            <button class="mini-btn" @click="saveKey">保存密钥</button>
          </div>
        </div>
        <div v-if="keyStatus" class="status-line">{{ keyStatus }}</div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">采样温度</div>
            <div class="setting-desc">0-2，越低越稳定；生成命令建议 0-0.3。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.ai.temperature" type="number" min="0" max="2" step="0.1" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">最大输出 token</div>
            <div class="setting-desc">0 表示不传该字段；部分本地服务要求必填。</div>
          </div>
          <div class="setting-control">
            <input v-model.number="cfg.config.ai.maxTokens" type="number" min="0" max="32768" step="128" />
          </div>
        </div>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">连接测试</div>
            <div class="setting-desc">发送一条极短请求，验证地址、密钥与模型是否可用。</div>
          </div>
          <div class="setting-control wide-control">
            <button class="mini-btn" :disabled="testing" @click="testConnection">
              {{ testing ? "测试中…" : "测试连接" }}
            </button>
          </div>
        </div>
        <div v-if="testStatus" class="status-line ok">{{ testStatus }}</div>
        <div v-if="testError" class="status-line error">{{ testError }}</div>
      </section>

      <!-- ===== AI 模式 ===== -->
      <section class="settings-group">
        <h2 class="group-title">AI 模式</h2>

        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">唤起快捷键</div>
            <div class="setting-desc">
              在终端中按下该组合键，会在当前提示符行进入 AI 模式：提示符前显示机器人图标，
              输入内容直接发送给大模型，不再发给 shell。
            </div>
          </div>
          <div class="setting-control">
            <input v-model="cfg.config.shortcuts.aiMode" class="key-input" type="text" spellcheck="false" placeholder="Alt+I" />
          </div>
        </div>

        <p class="group-note">
          使用方式：按 <code>Alt+I</code>（可在上方修改）在当前提示符行进入 AI 模式 → 用自然语言描述需求 →
          <code>Enter</code> 发送 → AI 返回说明和命令 → <code>Enter</code> 执行、<code>Tab</code> 插入到命令行、
          <code>Esc</code> 取消。命令只有在你确认后才会写入终端；点击终端或再次按 <code>Alt+I</code> 退出 AI 模式。
        </p>
        <p class="group-note">
          dock 入口：左侧 Activity Bar 的机器人图标（<code>Alt+Shift+A</code>）随时打开本页。
          内置提示词参考 opencode 的终端助手风格，要求模型只输出一个可解析的命令块。
        </p>
      </section>
    </div>
  </div>
</template>

<style scoped>
.ai-page {
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.ap-head-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 24px;
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}

.ap-title-wrap {
  display: flex;
  align-items: center;
  gap: 8px;
}

.ap-robot {
  display: inline-flex;
  color: var(--accent);
}
.ap-robot :deep(svg) {
  width: 20px;
  height: 20px;
}

.page-title {
  margin: 0;
  font-size: calc(var(--ui-font-size) + 2px);
  font-weight: 600;
  color: var(--fg);
}

.close-btn {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: var(--fg-muted);
  border-radius: 4px;
  cursor: default;
}
.close-btn:hover {
  background: var(--border-strong);
  color: var(--fg);
}
.close-btn svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
}

.settings-body {
  flex: 1;
  overflow-y: auto;
  padding: 8px 24px 24px;
}

.settings-group {
  max-width: 760px;
  margin: 0 auto;
}

.group-title {
  margin: 16px 0 4px;
  font-size: calc(var(--ui-font-size) - 1px);
  font-weight: 600;
  color: var(--accent);
  border-bottom: 1px solid var(--border);
  padding-bottom: 6px;
}

.group-note {
  margin: 8px 0 0;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.6;
  color: var(--fg-dim);
}

.group-note code,
.setting-desc code {
  padding: 1px 4px;
  border-radius: 3px;
  background: var(--bg-elevated);
  color: var(--fg-muted);
}

.setting-row {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 10px 0;
  border-bottom: 1px solid var(--border);
}

.setting-info {
  flex: 1;
  min-width: 0;
}

.setting-name {
  font-size: var(--ui-font-size);
  color: var(--fg);
}

.setting-desc {
  margin-top: 3px;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.5;
  color: var(--fg-dim);
}

.setting-control {
  flex-shrink: 0;
  width: 150px;
}

.wide-control {
  width: 320px;
  display: flex;
  gap: 6px;
}

.wide-control input {
  flex: 1;
  min-width: 0;
}

.key-control {
  width: 360px;
}

.setting-control input {
  width: 100%;
  background: var(--bg-base);
  border: 1px solid var(--border-strong);
  color: var(--fg);
  border-radius: 4px;
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 5px 8px;
  outline: none;
}

.setting-control input:focus {
  border-color: var(--accent);
}

.key-input {
  font-family: var(--nerd-font);
}

.setting-control input[type="number"] {
  -moz-appearance: textfield;
  appearance: textfield;
}
.setting-control input[type="number"]::-webkit-outer-spin-button,
.setting-control input[type="number"]::-webkit-inner-spin-button {
  -webkit-appearance: none;
  margin: 0;
}

.mini-btn {
  flex-shrink: 0;
  padding: 5px 10px;
  border-radius: 4px;
  border: 1px solid var(--border-strong);
  background: var(--bg-elevated);
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: pointer;
}
.mini-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--fg);
}
.mini-btn:disabled {
  opacity: 0.6;
  cursor: default;
}

.status-line {
  margin-top: 6px;
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.5;
  color: var(--fg-dim);
  white-space: pre-wrap;
  word-break: break-word;
}
.status-line.ok {
  color: var(--success);
}
.status-line.error {
  color: var(--danger);
}
</style>
