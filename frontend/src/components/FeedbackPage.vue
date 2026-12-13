<template>
  <div class="feedback-page">
    <div ref="scrollRef" class="fb-scroll">
      <div class="fb-inner">
        <!-- 主体：左表单 / 右本机记录 -->
        <div class="fb-grid">
          <section class="fb-card fb-form">
            <div class="fb-segmented" role="tablist">
              <button
                role="tab"
                :aria-selected="mode === 'bug'"
                :class="{ on: mode === 'bug' }"
                @click="mode = 'bug'"
              >
                {{ t("feedback.mode.bug") }}
              </button>
              <button
                role="tab"
                :aria-selected="mode === 'feature'"
                :class="{ on: mode === 'feature' }"
                @click="mode = 'feature'"
              >
                {{ t("feedback.mode.feature") }}
              </button>
            </div>
            <p class="fb-mode-hint">
              {{ mode === "bug" ? t("feedback.mode.bugHint") : t("feedback.mode.featureHint") }}
            </p>

            <label class="fb-field">
              <span>{{ t("feedback.field.title") }}</span>
              <input
                v-model="title"
                maxlength="120"
                :placeholder="t('feedback.field.titlePlaceholder')"
              />
            </label>

            <label class="fb-field">
              <span>{{ t("feedback.field.desc") }}</span>
              <textarea
                v-model="desc"
                rows="9"
                :placeholder="
                  mode === 'bug'
                    ? t('feedback.field.descPlaceholderBug')
                    : t('feedback.field.descPlaceholderFeature')
                "
              />
            </label>

            <!-- 截图：仅缺陷反馈 -->
            <div v-if="mode === 'bug'" class="fb-field">
              <span>{{ t("feedback.field.screenshot") }}</span>
              <div class="fb-shot-box">
                <template v-if="shot">
                  <img class="fb-shot-img" :src="`data:image/png;base64,${shot}`" alt="screenshot" />
                  <div class="fb-shot-actions">
                    <button class="fb-btn fb-btn-quiet" :disabled="capturing" @click="capture">
                      {{ capturing ? t("feedback.captureBusy") : t("feedback.capture") }}
                    </button>
                    <button class="fb-btn fb-btn-quiet" @click="shot = ''">
                      {{ t("feedback.captureRemove") }}
                    </button>
                  </div>
                </template>
                <div v-else class="fb-shot-empty">
                  <button class="fb-btn" :disabled="capturing" @click="capture">
                    {{ capturing ? t("feedback.captureBusy") : t("feedback.capture") }}
                  </button>
                  <span class="fb-hint">{{ t("feedback.captureHint") }}</span>
                </div>
              </div>
              <p v-if="captureErr" class="fb-err">{{ captureErr }}</p>
            </div>

            <label class="fb-checkbox">
              <input v-model="withEnv" type="checkbox" />
              <span>{{ t("feedback.env") }}</span>
            </label>

            <div class="fb-submit-row">
              <span v-if="submitMsg" class="fb-ok">{{ submitMsg }}</span>
              <button v-if="submitUrl" class="fb-link" @click="openExternal(submitUrl)">
                {{ t("feedback.submitOpen") }}
              </button>
              <span v-if="submitErr" class="fb-err">{{ submitErr }}</span>
              <button
                class="fb-btn fb-btn-primary fb-submit"
                :disabled="submitting"
                @click="submit"
              >
                {{ submitting ? t("feedback.submitting") : t("feedback.submit") }}
              </button>
            </div>
          </section>

          <aside class="fb-card fb-recent">
            <header class="fb-card-head">
              <h3>{{ t("feedback.recent.title") }}</h3>
            </header>
            <p v-if="recordsErr" class="fb-err">{{ recordsErr }}</p>
            <p v-else-if="!records.length" class="fb-empty">{{ t("feedback.recent.empty") }}</p>
            <ul v-else class="fb-record-list">
              <li v-for="r in records" :key="r.id">
                <button class="fb-record" :title="t('feedback.recent.open')" @click="openExternal(r.url)">
                  <span class="fb-tag" :class="r.kind">{{ tagLabel(r.kind) }}</span>
                  <span class="fb-record-title">{{ r.title }}</span>
                  <span class="fb-record-meta">
                    <span v-if="r.number">#{{ r.number }}</span>
                    <span>{{ formatTime(r.createdAt) }}</span>
                  </span>
                </button>
              </li>
            </ul>
          </aside>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * FeedbackPage —— 反馈与建议（主区标签页，与设置页同级）
 *
 * - 缺陷 → AtomGit Issue（自动打 bug 标签，可自动截当前窗口）
 * - 需求 → AtomGit 项目讨论（固定分类）
 * - 仓库坐标与令牌全部固化在构建产物里（src/feedback.rs + build.rs），页面不提供配置入口
 * - 右下「我的反馈」只读本机提交记录（myterm.db feedback_records），不做远端缓存
 */
import { onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useConfigStore } from "../stores/configStore";
import { useSessionStore } from "../stores/sessionStore";
import { locale, t } from "../lib/i18n";

interface FeedbackRecord {
  id: number;
  kind: string;
  title: string;
  number: number;
  url: string;
  createdAt: number;
}

const cfgStore = useConfigStore();
const session = useSessionStore();

const scrollRef = ref<HTMLElement | null>(null);

const mode = ref<"bug" | "feature">("bug");
const title = ref("");
const desc = ref("");
const shot = ref("");
const capturing = ref(false);
const captureErr = ref("");
const withEnv = ref(true);
const submitting = ref(false);
const submitMsg = ref("");
const submitErr = ref("");
const submitUrl = ref("");

const records = ref<FeedbackRecord[]>([]);
const recordsErr = ref("");

const loadRecords = async () => {
  recordsErr.value = "";
  try {
    records.value = await invoke<FeedbackRecord[]>("feedback_records");
  } catch (err) {
    recordsErr.value = `${t("feedback.recent.loadFailed")}: ${String(err)}`;
  }
};

/** 自动截图：后端抓取当前窗口并返回 base64 PNG */
const capture = async () => {
  if (capturing.value) return;
  capturing.value = true;
  captureErr.value = "";
  try {
    shot.value = await invoke<string>("feedback_capture");
  } catch (err) {
    captureErr.value = t("feedback.captureFailed", { msg: String(err) });
  } finally {
    capturing.value = false;
  }
};

const detectOs = (): string => {
  const ua = navigator.userAgent;
  if (/Windows NT 10\.0/.test(ua)) return "Windows 10/11";
  if (/Windows/.test(ua)) return "Windows";
  if (/Macintosh|Mac OS X/.test(ua)) return "macOS";
  if (/Linux/.test(ua)) return "Linux";
  return navigator.platform || "unknown";
};

/** 环境信息：系统 + 默认 Shell（版本与架构由后端统一附加） */
const envText = (): string => {
  const shellId = cfgStore.config.defaultShell;
  const shellName =
    session.localShells.find((s) => s.id === shellId)?.name ?? (shellId || "unknown");
  return `${t("feedback.envLine.os")}: ${detectOs()}\n${t("feedback.envLine.shell")}: ${shellName}`;
};

const submit = async () => {
  if (submitting.value) return;
  submitMsg.value = "";
  submitErr.value = "";
  submitUrl.value = "";
  if (!title.value.trim()) {
    submitErr.value = t("feedback.needTitle");
    return;
  }
  if (!desc.value.trim()) {
    submitErr.value = t("feedback.needDesc");
    return;
  }
  submitting.value = true;
  try {
    const res = await invoke<{ number: number; url: string }>("feedback_submit", {
      kind: mode.value,
      title: title.value.trim(),
      description: desc.value.trim(),
      screenshot: mode.value === "bug" && shot.value ? shot.value : null,
      env: withEnv.value ? envText() : null,
    });
    submitMsg.value = t("feedback.submitOk", { number: res.number || "?" });
    submitUrl.value = res.url;
    title.value = "";
    desc.value = "";
    shot.value = "";
    await loadRecords();
  } catch (err) {
    submitErr.value = String(err);
  } finally {
    submitting.value = false;
  }
};

const openExternal = (url: string) => {
  if (!url) return;
  void openUrl(url).catch(() => window.open(url, "_blank"));
};

const tagLabel = (kind: string): string =>
  kind === "feature" ? t("feedback.recent.typeFeature") : t("feedback.recent.typeBug");

const formatTime = (ms: number): string =>
  new Date(ms).toLocaleString(locale.value === "en-US" ? "en-US" : "zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });

onMounted(() => {
  void loadRecords();
});
</script>

<style scoped>
.feedback-page {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: var(--bg-panel);
  color: var(--fg);
  font-size: var(--ui-font-size);
}

/* ---------- 滚动区 ---------- */
.fb-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
}
.fb-inner {
  max-width: 1180px;
  margin: 0 auto;
  padding: 20px 24px 32px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}
.fb-scroll::-webkit-scrollbar {
  width: 12px;
}
.fb-scroll::-webkit-scrollbar-thumb {
  background: var(--border-strong);
  border-radius: 6px;
  border: 3px solid transparent;
  background-clip: padding-box;
}

/* ---------- 卡片 ---------- */
.fb-card {
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--bg-base);
  padding: 16px 18px;
}
.fb-card-head h3 {
  margin: 0;
  font-size: calc(var(--ui-font-size) + 1px);
  font-weight: 600;
}
.fb-card-head p {
  margin: 4px 0 0;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}

/* ---------- 表单 ---------- */
.fb-grid {
  display: grid;
  /* 左：我的反馈（窄），右：提交表单 */
  grid-template-columns: 320px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}
@media (max-width: 900px) {
  .fb-grid {
    grid-template-columns: minmax(0, 1fr);
  }
  /* 窄屏恢复「表单在上、记录在下」 */
  .fb-form {
    grid-column: auto;
    grid-row: auto;
    order: 1;
  }
  .fb-recent {
    grid-column: auto;
    grid-row: auto;
    order: 2;
  }
}
.fb-form {
  grid-column: 2;
  grid-row: 1;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.fb-segmented {
  display: inline-flex;
  padding: 3px;
  gap: 2px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--bg-elevated);
  align-self: flex-start;
}
.fb-segmented button {
  border: 0;
  background: transparent;
  color: var(--fg-muted);
  padding: 5px 18px;
  border-radius: 6px;
  cursor: pointer;
  font: inherit;
}
.fb-segmented button.on {
  background: var(--accent);
  color: #fff;
}
.fb-mode-hint {
  margin: -4px 0 0;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}

.fb-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}
.fb-field > span {
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
}
.fb-field input,
.fb-field textarea {
  width: 100%;
  box-sizing: border-box;
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  background: var(--bg-base);
  color: var(--fg);
  padding: 7px 10px;
  font: inherit;
  outline: none;
}
.fb-field textarea {
  resize: vertical;
  min-height: 120px;
  line-height: 1.55;
  font-family: var(--ui-font-family, inherit);
}
.fb-field input:focus,
.fb-field textarea:focus {
  border-color: var(--accent);
  box-shadow: 0 0 0 1px var(--accent) inset;
}

/* ---------- 截图 ---------- */
.fb-shot-box {
  border: 1px dashed var(--border-strong);
  border-radius: 8px;
  padding: 10px;
  background: var(--bg-elevated);
}
.fb-shot-empty {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.fb-shot-img {
  display: block;
  max-width: 100%;
  max-height: 260px;
  border-radius: 6px;
  border: 1px solid var(--border);
}
.fb-shot-actions {
  display: flex;
  gap: 8px;
  margin-top: 8px;
}

/* ---------- 提交 ---------- */
.fb-checkbox {
  display: flex;
  align-items: center;
  gap: 7px;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  cursor: pointer;
}
.fb-submit-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
  padding-top: 4px;
}
.fb-submit {
  min-width: 132px;
  justify-content: center;
  /* 确认按钮靠右，与各弹窗「取消 / 确定」的右边对齐风格一致 */
  margin-left: auto;
}

/* ---------- 按钮 ---------- */
.fb-btn {
  border: 1px solid var(--border-strong);
  background: var(--bg-elevated);
  color: var(--fg-muted);
  border-radius: 6px;
  padding: 6px 14px;
  font: inherit;
  cursor: pointer;
  white-space: nowrap;
}
.fb-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--fg);
}
.fb-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
.fb-btn-primary {
  background: var(--accent);
  border-color: var(--accent);
  color: #fff;
}
.fb-btn-primary:hover:not(:disabled) {
  color: #fff;
  filter: brightness(1.08);
}
.fb-btn-quiet {
  background: transparent;
  padding: 4px 10px;
}
.fb-link {
  border: 0;
  background: transparent;
  color: var(--accent);
  cursor: pointer;
  font: inherit;
  padding: 0;
  text-decoration: underline;
}

/* ---------- 状态文案 ---------- */
.fb-hint {
  margin: 8px 0 0;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
.fb-ok {
  color: var(--accent);
  font-size: calc(var(--ui-font-size) - 1px);
}
.fb-err {
  color: var(--danger);
  font-size: calc(var(--ui-font-size) - 1px);
  white-space: pre-wrap;
  word-break: break-word;
}

/* ---------- 我的反馈 ---------- */
.fb-recent {
  grid-column: 1;
  grid-row: 1;
  display: flex;
  flex-direction: column;
  gap: 10px;
  max-height: calc(100vh - 220px);
  overflow: hidden;
}
.fb-empty {
  margin: 0;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
.fb-record-list {
  list-style: none;
  margin: 0;
  padding: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.fb-record {
  width: 100%;
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: 4px 8px;
  align-items: center;
  text-align: left;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  padding: 7px 8px;
  cursor: pointer;
  font: inherit;
  color: var(--fg);
}
.fb-record:hover {
  background: var(--bg-elevated);
  border-color: var(--border);
}
.fb-tag {
  font-size: calc(var(--ui-font-size) - 3px);
  padding: 1px 7px;
  border-radius: 999px;
  border: 1px solid var(--border-strong);
  color: var(--fg-muted);
}
.fb-tag.bug {
  color: var(--danger);
  border-color: var(--danger);
}
.fb-tag.feature {
  color: var(--accent);
  border-color: var(--accent);
}
.fb-record-title {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.fb-record-meta {
  grid-column: 2;
  display: flex;
  gap: 8px;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
</style>
