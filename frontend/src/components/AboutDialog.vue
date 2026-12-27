<!-- 组件职责：关于 MyTermBuddy 弹窗（全局挂载，展示版本与运行环境，可复制诊断信息） -->
<script setup lang="ts">
/**
 * AboutDialog —— 「关于 MyTermBuddy」弹窗（点击标题栏左上角 logo 打开）。
 *
 * 显隐由 panelStore.showAboutDialog 控制，在 App.vue 全局挂载一次并 Teleport 到 body，
 * 因此与侧栏显隐、当前活动面板、是否有终端会话都无关。
 * 关闭方式：遮罩点击 / Esc / 「关闭」按钮；Esc 在 window 捕获阶段拦截，
 * 避免事件继续到达终端 IME 承载层而把 ESC 字节发给 PTY。
 *
 * 数据来源：
 * - 应用名 / 应用版本 / Tauri 版本：@tauri-apps/api/app 的只读 IPC（core:default 已授予）；
 * - 浏览器 vite 预览（无 __TAURI_INTERNALS__）不调 IPC，版本退回 frontend/package.json 的 version；
 * - 平台 / 渲染内核：navigator 信息，用于反馈问题时定位环境。
 * 「复制版本信息」在 Tauri 下走 Rust 的 write_clipboard_text（避开 WebView 剪贴板权限弹窗），
 * 浏览器预览下退回 navigator.clipboard。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getName, getVersion, getTauriVersion } from "@tauri-apps/api/app";
import { version as pkgVersion } from "../../package.json";
import { usePanelStore } from "../stores/panelStore";
import { t } from "../lib/i18n";

const store = usePanelStore();

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const appName = ref("MyTermBuddy");
const appVersion = ref(pkgVersion);
const tauriVersion = ref("—");

/** 运行平台：navigator.platform 在 WebView2 与浏览器里都可用（如 Win32） */
const platform = computed(() =>
  typeof navigator !== "undefined" ? navigator.platform || t("dialog.about.unknown") : t("dialog.about.unknown"),
);

/** WebView2 / Chromium 内核版本：UA 形如 `Chrome/140.0.0.0 ... Edg/140.0.0.0` */
const webviewKernel = computed(() => {
  if (typeof navigator === "undefined") return t("dialog.about.unknown");
  const hit = /Chrome\/([\d.]+)/.exec(navigator.userAgent);
  return hit ? `Chromium ${hit[1]}` : t("dialog.about.unknown");
});

/** 预览环境没有 Rust 侧版本信息，标注来源避免与安装包版本混淆 */
const versionLabel = computed(() =>
  isTauri ? appVersion.value : t("dialog.about.browserPreview", { version: appVersion.value }),
);

const TECH_STACK = "Tauri 2 · Rust · Vue 3 · Canvas 2D";
const infoRows = computed(() => [
  { label: "Tauri", value: tauriVersion.value },
  { label: t("dialog.about.platform"), value: platform.value },
  { label: t("dialog.about.kernel"), value: webviewKernel.value },
  { label: t("dialog.about.techStack"), value: TECH_STACK },
]);

/** 复制内容比界面多带一行完整 UA，便于排查 WebView 兼容问题 */
const copyText = computed(() =>
  [
    `${appName.value} ${versionLabel.value}`,
    ...infoRows.value.map((r) => `${r.label}: ${r.value}`),
    `User-Agent: ${typeof navigator !== "undefined" ? navigator.userAgent : t("dialog.about.unknown")}`,
  ].join("\n"),
);

type CopyState = "idle" | "ok" | "fail";
const copyState = ref<CopyState>("idle");
/** 复制结果提示：空闲时不显示文案（已有独立的反馈页，无需再在关于里提示用途） */
const copyHint = computed(() =>
  copyState.value === "ok"
    ? t("dialog.about.copyOk")
    : copyState.value === "fail"
      ? t("dialog.about.copyFail")
      : "",
);
/** 复制反馈 1.8s 后复位；卸载时清理定时器，避免组件销毁后仍写响应式状态 */
let copyTimer: ReturnType<typeof setTimeout> | null = null;
const scheduleCopyReset = () => {
  if (copyTimer) clearTimeout(copyTimer);
  copyTimer = setTimeout(() => (copyState.value = "idle"), 1800);
};

const copyInfo = async () => {
  const text = copyText.value;
  try {
    if (isTauri) {
      // 走 Rust 剪贴板 command：WebView 的 navigator.clipboard 会触发网页式权限弹窗
      await invoke("write_clipboard_text", { text });
    } else {
      await navigator.clipboard.writeText(text);
    }
    copyState.value = "ok";
  } catch (err) {
    console.warn("copy about info failed:", err);
    copyState.value = "fail";
  }
  scheduleCopyReset();
};

const close = () => (store.showAboutDialog = false);

/** 弹窗打开时 Esc 在捕获阶段关闭，并阻止事件到达终端 IME 层 */
const onGlobalKeydown = (e: KeyboardEvent) => {
  if (!store.showAboutDialog || e.key !== "Escape") return;
  e.preventDefault();
  e.stopPropagation();
  close();
};

/** 关闭按钮 DOM：弹窗打开后把焦点移过来，Enter 即可关闭 */
const closeBtnEl = ref<HTMLButtonElement | null>(null);
watch(
  () => store.showAboutDialog,
  (open) => {
    if (!open) {
      copyState.value = "idle";
      return;
    }
    void nextTick(() => closeBtnEl.value?.focus());
  },
);

onMounted(() => {
  window.addEventListener("keydown", onGlobalKeydown, true);
  if (!isTauri) return;
  // allSettled：某个只读 IPC 不可用时只影响对应字段，其余信息仍可显示（浏览器预览不走这里）
  void Promise.allSettled([getName(), getVersion(), getTauriVersion()]).then(
    ([name, version, tauri]) => {
      if (name.status === "fulfilled") appName.value = name.value;
      if (version.status === "fulfilled") appVersion.value = version.value;
      if (tauri.status === "fulfilled") tauriVersion.value = tauri.value;
    },
  );
});
onUnmounted(() => {
  window.removeEventListener("keydown", onGlobalKeydown, true);
  if (copyTimer) clearTimeout(copyTimer);
});
</script>

<template>
  <Teleport to="body">
    <div v-if="store.showAboutDialog" class="modal-mask" @click.self="close">
      <div class="modal about-dialog" role="dialog" aria-modal="true" :aria-label="t('dialog.about.aria')">
        <div class="modal-body about-body">
          <div class="about-hero">
            <div class="about-logo-wrap">
              <img class="about-logo" src="/app-icon.png" :alt="appName" />
            </div>
            <div class="about-name">{{ appName }}</div>
            <span class="about-version">{{ t("dialog.about.version", { version: versionLabel }) }}</span>
            <div class="about-tagline">{{ t("dialog.about.tagline") }}</div>
          </div>
          <p class="about-desc">{{ t("dialog.about.desc") }}</p>
          <div class="about-grid">
            <div v-for="row in infoRows" :key="row.label" class="about-item">
              <span class="about-item-label">{{ row.label }}</span>
              <code class="about-item-value">{{ row.value }}</code>
            </div>
          </div>
          <div class="about-foot">
            <span>© 2026 MyTermBuddy Team</span><span>{{ t("dialog.about.escClose") }}</span>
          </div>
        </div>
        <div class="modal-actions">
          <span class="about-copy-hint" :class="copyState">{{ copyHint }}</span>
          <button class="btn" @click="copyInfo">{{ t("dialog.about.copy") }}</button>
          <button ref="closeBtnEl" class="btn ok" @click="close">{{ t("dialog.about.close") }}</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>
<style scoped>
.about-dialog {
  width: 460px;
  max-width: 92vw;
  overflow: hidden;
}
.about-body {
  padding: 24px 24px 16px;
  gap: 16px;
}

/* 品牌区：logo 居中，名称/版本/标语纵向排列 */
.about-hero {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
}
.about-logo-wrap {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 76px;
  height: 76px;
  border-radius: 20px;
  background: var(--accent-soft);
  border: 1px solid var(--border-strong);
}
.about-logo {
  width: 56px;
  height: 56px;
  object-fit: contain;
}
.about-name {
  margin-top: 12px;
  font-size: calc(var(--ui-font-size) + 6px);
  font-weight: 600;
  letter-spacing: 0.2px;
}
.about-version {
  margin-top: 6px;
  padding: 2px 9px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: calc(var(--ui-font-size) - 2px);
  font-variant-numeric: tabular-nums;
}
.about-tagline {
  margin-top: 8px;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
}
.about-desc {
  margin: 0;
  text-align: center;
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.6;
  user-select: text;
}

/* 环境信息：2×2 卡片，标签在上、值在下，长值可换行 */
.about-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.about-item {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--bg-base);
  user-select: text;
}
.about-item-label {
  color: var(--fg-muted);
  font-size: calc(var(--ui-font-size) - 2px);
}
.about-item-value {
  color: var(--fg);
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.45;
  word-break: break-all;
}
.about-foot {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  padding-top: 12px;
  border-top: 1px solid var(--border);
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
.about-copy-hint {
  margin-right: auto;
  align-self: center;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
}
.about-copy-hint.ok {
  color: var(--success);
}
.about-copy-hint.fail {
  color: var(--danger);
}
</style>
