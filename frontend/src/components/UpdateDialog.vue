<!-- 组件职责：检查更新弹窗（全局挂载，拉取 AtomGit 最新 Release 并与当前版本比较） -->
<script setup lang="ts">
/**
 * UpdateDialog —— 「检查更新」弹窗（标题栏应用菜单触发）。
 *
 * 显隐由 panelStore.showUpdateDialog 控制，在 App.vue 全局挂载一次并 Teleport 到 body。
 * 打开时自动检查一次，也可点「重新检查」重试；只展示信息、不自动下载或安装，
 * 用户点「前往发布页」用系统浏览器打开对应 Release。
 * 启动自动检查命中新版本时，后端会 emit update-available，App.vue 写入 store.autoUpdateInfo
 * 并打开本弹窗——此时直接展示该结果，不再重复发一次请求。
 * 关闭方式：遮罩点击 / Esc / 「关闭」按钮；Esc 在 window 捕获阶段拦截。
 *
 * 数据来源：最新版本由后端 check_update command（AtomGit OpenAPI GET releases 列表）拉取；
 * 当前版本用 @tauri-apps/api/app 的 getVersion() 独立读取，不依赖检查结果——
 * 这样即使检查失败或浏览器预览（无 Rust 后端，回退 package.json），当前版本始终可见。
 * 发布说明是 Markdown：用 marked 渲染后经 DOMPurify 净化再 v-html 展示，链接走系统浏览器。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { openUrl } from "@tauri-apps/plugin-opener";
import { marked } from "marked";
import DOMPurify from "dompurify";
import { version as pkgVersion } from "../../package.json";
import { usePanelStore, type UpdateInfo } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import { t } from "../lib/i18n";

const store = usePanelStore();
const pane = usePaneStore();

/** 仓库地址：与后端 `src/update.rs` 的 OWNER / REPO 保持一致，README 内含「参与开发」说明 */
const REPO_URL = "https://atomgit.com/kermit-buxk/mytermbuddy";

type CheckState = "idle" | "checking" | "ok" | "failed";
const state = ref<CheckState>("idle");
const info = ref<UpdateInfo | null>(null);
const errText = ref("");
/** 当前版本：独立于检查结果，打开即读取，避免检查失败时显示成横杠 */
const currentVersion = ref<string>(pkgVersion);

const statusText = computed(() => {
  switch (state.value) {
    case "checking":
      // 检查中不在头部徽章显示，改在「最新版本」值处提示（见模板）
      return "";
    case "ok":
      return info.value?.hasUpdate ? t("update.statusAvailable") : t("update.statusLatest");
    case "failed":
      // 失败标志也放进「最新版本」框（见 latestValue），头部徽章不重复显示
      return "";
    default:
      return t("update.statusIdle");
  }
});
const statusClass = computed(() => {
  if (state.value === "ok") return info.value?.hasUpdate ? "available" : "latest";
  return "idle";
});
/** 「最新版本」框的值：检查中/失败时显示状态标志，成功时显示版本号 */
const latestValue = computed(() => {
  if (state.value === "checking") return t("update.statusChecking");
  if (state.value === "failed") return t("update.statusFailed");
  return info.value?.latest || "—";
});
/** 发布时间只取日期部分（ISO 字符串），避免时区时间串过长 */
const publishedDate = computed(() => info.value?.publishedAt?.slice(0, 10) || "—");

/** 发布说明原文是 Markdown：渲染为 HTML 并用 DOMPurify 净化，避免远端内容注入脚本 */
const notesHtml = computed(() => {
  const md = info.value?.notes?.trim();
  if (!md) return "";
  return DOMPurify.sanitize(marked.parse(md, { gfm: true, async: false }) as string);
});

/** 说明里的链接统一交给系统浏览器打开，避免 WebView 被远端内容带离应用 */
const onNotesClick = (e: MouseEvent) => {
  const href = (e.target as Element | null)?.closest?.("a")?.getAttribute("href");
  if (!href) return;
  e.preventDefault();
  if (/^https?:\/\//i.test(href)) void openUrl(href);
};

/** 是否在 Tauri 运行时内：浏览器预览无 IPC，直接给明确提示，不调用 invoke */
const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
/** 前端兜底超时：需大于后端 reqwest 的 15s 超时，否则会抢先报笼统超时、盖住后端真实错误 */
const CHECK_TIMEOUT_MS = 35000;

/** 检查请求序号：弹窗关闭重开并发检查时只接受最近一次结果 */
let checkSeq = 0;

const check = async () => {
  const seq = ++checkSeq;
  if (!isTauri) {
    errText.value = "浏览器预览不支持检查更新，请在 MyTermBuddy 应用内使用。";
    state.value = "failed";
    return;
  }
  state.value = "checking";
  errText.value = "";
  info.value = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  try {
    const timeout = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error("检查超时，请稍后重试")), CHECK_TIMEOUT_MS);
    });
    const result = await Promise.race([invoke<UpdateInfo>("check_update"), timeout]);
    if (seq !== checkSeq) return;
    info.value = result;
    state.value = "ok";
  } catch (err) {
    if (seq !== checkSeq) return;
    errText.value = String(err);
    state.value = "failed";
  } finally {
    if (timer) clearTimeout(timer);
  }
};

/** 下载更新：直接打开安装包直链，由系统浏览器接管下载（不经过 WebView） */
const downloadUpdate = () => {
  if (!info.value?.downloadUrl) return;
  void openUrl(info.value.downloadUrl);
};

/** 前往发布页：AtomGit 的发布详情在 /tags/{tag} 路由下，用于查看完整说明或手动挑其他产物 */
const openRelease = () => {
  if (!info.value?.url) return;
  void openUrl(info.value.url);
};

const close = () => {
  checkSeq++; // 关闭弹窗时丢弃在途检查响应
  store.showUpdateDialog = false;
};

/** 参与开发入口一：打开应用内「反馈与建议」页（与 Alt+Shift+I 同一入口，先关弹窗避免遮挡） */
const openFeedback = () => {
  close();
  pane.openFeedbackTab();
};

/** 参与开发入口二：用系统浏览器打开仓库首页，README 里有「参与开发」说明 */
const openRepo = () => void openUrl(REPO_URL);

/** Esc 在捕获阶段关闭，避免事件继续到达终端 IME 承载层 */
const onGlobalKeydown = (e: KeyboardEvent) => {
  if (!store.showUpdateDialog || e.key !== "Escape") return;
  e.preventDefault();
  e.stopPropagation();
  close();
};

const closeBtnEl = ref<HTMLButtonElement | null>(null);
watch(
  () => store.showUpdateDialog,
  (open) => {
    if (!open) return;
    if (store.autoUpdateInfo) {
      // 启动自动检查已带回结果：直接展示，避免打开弹窗再发一次同样的请求
      info.value = store.autoUpdateInfo;
      store.autoUpdateInfo = null;
      errText.value = "";
      state.value = "ok";
    } else {
      void check();
    }
    void nextTick(() => closeBtnEl.value?.focus());
  },
);

onMounted(() => {
  window.addEventListener("keydown", onGlobalKeydown, true);
  // 浏览器预览无 IPC，保留 package.json 的版本；Tauri 下用真实应用版本
  void getVersion()
    .then((v) => (currentVersion.value = v))
    .catch(() => {});
});
onUnmounted(() => window.removeEventListener("keydown", onGlobalKeydown, true));
</script>

<template>
  <Teleport to="body">
    <div v-if="store.showUpdateDialog" class="modal-mask" @click.self="close">
      <div class="modal update-dialog" role="dialog" aria-modal="true" :aria-label="t('update.aria')">
        <div class="modal-body update-body">
          <div class="update-head">
            <span class="update-title">{{ t("update.title") }}</span>
            <span v-if="statusText" class="update-status" :class="statusClass">{{ statusText }}</span>
          </div>

          <div class="update-grid">
            <div class="update-item">
              <span class="update-item-label">{{ t("update.current") }}</span>
              <code class="update-item-value">{{ currentVersion }}</code>
            </div>
            <div class="update-item">
              <span class="update-item-label">{{ t("update.latest") }}</span>
              <code class="update-item-value" :class="{ 'is-checking': state === 'checking', 'is-failed': state === 'failed' }">{{ latestValue }}</code>
            </div>
            <div class="update-item">
              <span class="update-item-label">{{ t("update.published") }}</span>
              <code class="update-item-value">{{ publishedDate }}</code>
            </div>
          </div>

          <div v-if="state === 'failed'" class="update-error">{{ errText }}</div>
          <template v-else-if="state === 'ok' && info">
            <div class="update-notes-label">{{ t("update.notes") }}</div>
            <!-- 已净化的 Markdown HTML；链接点击拦截后交给系统浏览器 -->
            <div v-if="notesHtml" class="update-notes" @click="onNotesClick" v-html="notesHtml"></div>
            <div v-else class="update-notes is-empty">{{ t("update.notesEmpty") }}</div>
          </template>
          <!-- 参与开发引导：只在发现新版本时出现，入口分别为应用内反馈页与仓库说明 -->
          <div v-if="info?.hasUpdate" class="update-contrib">
            <span class="update-contrib-text">{{ t("update.contribText") }}</span>
            <div class="update-contrib-actions">
              <button type="button" class="update-contrib-link" @click="openFeedback">
                {{ t("update.contribFeedback") }}
              </button>
              <span class="update-contrib-sep">·</span>
              <button type="button" class="update-contrib-link" @click="openRepo">
                {{ t("update.contribRepo") }}
              </button>
            </div>
          </div>
        </div>
        <div class="modal-actions">
          <button class="btn" :disabled="!info?.url" @click="openRelease">
            {{ t("update.openRelease") }}
          </button>
          <button
            v-if="info?.hasUpdate"
            class="btn ok"
            :disabled="!info?.downloadUrl"
            @click="downloadUpdate"
          >
            {{ t("update.download") }}
          </button>
          <button ref="closeBtnEl" class="btn" @click="close">{{ t("update.close") }}</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>
<style scoped>
.update-dialog {
  width: 520px;
  max-width: 92vw;
  overflow: hidden;
}
.update-body {
  padding: 22px 24px 16px;
  gap: 14px;
}
.update-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
.update-title {
  font-size: calc(var(--ui-font-size) + 4px);
  font-weight: 600;
}
.update-status {
  padding: 2px 10px;
  border-radius: 999px;
  font-size: calc(var(--ui-font-size) - 2px);
  background: var(--bg-base);
  border: 1px solid var(--border);
  color: var(--fg-muted);
}
.update-status.latest {
  color: var(--success);
  border-color: var(--success);
}
.update-status.available {
  color: var(--accent);
  border-color: var(--accent);
}
.update-status.failed {
  color: var(--danger);
  border-color: var(--danger);
}
.update-desc {
  margin: 0;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.6;
}
.update-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
}
.update-item {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--bg-base);
}
.update-item-label {
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.update-item-value {
  color: var(--fg);
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 1px);
  word-break: break-all;
}
.update-item-value.is-checking {
  color: var(--fg-muted);
}
.update-item-value.is-failed {
  color: var(--danger);
}
.update-notes-label {
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.update-notes {
  margin: 0;
  /* 发布说明可能很长：给足阅读高度并内部滚动（滚动条悬停才显现，避免误以为内容到此结束） */
  max-height: min(45vh, 420px);
  overflow: auto;
  padding: 12px 14px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--bg-base);
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.6;
  word-break: break-word;
  user-select: text;
}
.update-notes.is-empty {
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
/* Markdown 由 v-html 注入，不带 scoped 标记，必须用 :deep 才能命中 */
.update-notes :deep(h1),
.update-notes :deep(h2),
.update-notes :deep(h3),
.update-notes :deep(h4) {
  margin: 14px 0 8px;
  font-weight: 600;
  line-height: 1.35;
}
.update-notes :deep(h1) {
  font-size: calc(var(--ui-font-size) + 4px);
}
.update-notes :deep(h2) {
  font-size: calc(var(--ui-font-size) + 2px);
}
.update-notes :deep(h3),
.update-notes :deep(h4) {
  font-size: calc(var(--ui-font-size) + 1px);
}
.update-notes :deep(p) {
  margin: 8px 0;
}
.update-notes :deep(ul),
.update-notes :deep(ol) {
  margin: 8px 0;
  padding-left: 22px;
}
.update-notes :deep(li) {
  margin: 3px 0;
}
.update-notes :deep(code) {
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--bg-elevated);
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 2px);
}
.update-notes :deep(pre) {
  margin: 10px 0;
  padding: 10px 12px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--bg-elevated);
  overflow: auto;
}
.update-notes :deep(pre code) {
  padding: 0;
  background: transparent;
}
.update-notes :deep(table) {
  width: 100%;
  margin: 10px 0;
  border-collapse: collapse;
  font-size: calc(var(--ui-font-size) - 2px);
}
.update-notes :deep(th),
.update-notes :deep(td) {
  padding: 5px 8px;
  border: 1px solid var(--border);
  text-align: left;
  vertical-align: top;
}
.update-notes :deep(th) {
  background: var(--bg-elevated);
  font-weight: 600;
}
.update-notes :deep(a) {
  color: var(--accent);
  text-decoration: none;
}
.update-notes :deep(a:hover) {
  text-decoration: underline;
}
.update-notes :deep(blockquote) {
  margin: 10px 0;
  padding: 6px 12px;
  border-left: 3px solid var(--border-strong);
  color: var(--fg-muted);
}
.update-notes :deep(hr) {
  margin: 14px 0;
  border: none;
  border-top: 1px solid var(--border);
}
.update-notes :deep(img) {
  max-width: 100%;
}
.update-error {
  padding: 10px 12px;
  border: 1px solid var(--danger);
  border-radius: 8px;
  color: var(--danger);
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.5;
  word-break: break-word;
  user-select: text;
}
/* 参与开发引导：新版本时在发布说明下方给一条轻量提示与两个入口，不与操作按钮抢视觉权重 */
.update-contrib {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 12px;
  border: 1px dashed var(--border-strong);
  border-radius: 8px;
  background: var(--bg-base);
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.6;
}
.update-contrib-text {
  color: var(--fg-muted);
}
.update-contrib-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}
.update-contrib-link {
  padding: 0;
  border: none;
  background: none;
  color: var(--accent);
  font-size: inherit;
  cursor: pointer;
}
.update-contrib-link:hover {
  text-decoration: underline;
}
.update-contrib-sep {
  color: var(--fg-muted);
}
</style>
