<!-- 组件职责：X11 转发缺少本机 X Server 时的安装指引弹窗（全局挂载，监听后端事件） -->
<script setup lang="ts">
/**
 * X11MissingDialog —— 后端 emit「x11-server-missing」时弹出。
 *
 * 触发条件：SSH 会话启用了 X11 转发，但本地 X Server 未监听、且未找到/拉起 VcXsrv。
 * 此时 SSH shell 本身仍可用，只是 X11 转发不可用；本弹窗告知用户如何安装与配置，
 * 避免后端只写日志而用户无从得知。全局挂载一次，Teleport 到 body，
 * 与侧栏显隐、当前面板无关。
 */
import { onMounted, onUnmounted, ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { usePanelStore } from "../stores/panelStore";
import { t } from "../lib/i18n";

/** VcXsrv 官方 21.1.16.1 noadmin 安装包直链（免管理员权限，GPL，用户自行获取）。
 *  用 opener 插件交系统浏览器打开，Webview 里 a[target=_blank] 会被拦截。 */
const RELEASE_URL = "https://github.com/marchaesen/vcxsrv/releases/download/21.1.16.1/vcxsrv-64.21.1.16.1.installer.noadmin.exe";

const store = usePanelStore();
const open = ref(false);
/** 触发缺失时的本地 DISPLAY（如 127.0.0.1:6000），仅用于说明，不含敏感信息 */
const display = ref("");

let unlisten: UnlistenFn | null = null;
let escHandler: ((e: KeyboardEvent) => void) | null = null;

const close = () => {
  open.value = false;
};

/** 关闭弹窗并跳到设置页（X11 分组在设置页内，用户往下即可看到） */
const gotoSettings = () => {
  close();
  store.selectPanel("settings");
};

/** 用系统默认浏览器打开下载页；浏览器预览（无 Tauri）退回 window.open */
const openRelease = () => {
  void openUrl(RELEASE_URL).catch(() => window.open(RELEASE_URL, "_blank"));
};

onMounted(() => {
  // 安装指引只针对 Windows 的 VcXsrv；其他平台即便收到事件也不弹窗
  if (!/win/i.test(navigator.platform)) return;
  void listen<string>("x11-server-missing", (e) => {
    display.value = e.payload || "";
    open.value = true;
  }).then((fn) => {
    unlisten = fn;
  });
  // Esc 在捕获阶段拦截，避免事件继续到达终端 IME 承载层把 ESC 发给 PTY
  escHandler = (e: KeyboardEvent) => {
    if (e.key === "Escape" && open.value) {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  };
  window.addEventListener("keydown", escHandler, true);
});

onUnmounted(() => {
  unlisten?.();
  if (escHandler) window.removeEventListener("keydown", escHandler, true);
});
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="modal-mask" @click.self="close">
      <div class="modal x11-dialog" role="dialog" aria-modal="true" :aria-label="t('dialog.x11.aria')">
        <div class="modal-title">{{ t("dialog.x11.title") }}</div>
        <div class="modal-body">
          <p class="modal-desc">
            {{ t("dialog.x11.desc") }}
          </p>
          <p v-if="display" class="x11-detail">{{ t("dialog.x11.expected") }}<code>{{ display }}</code></p>
          <ol class="x11-steps">
            <li>
              {{ t("dialog.x11.step1") }}
              <button type="button" class="x11-link" @click="openRelease">{{ t("dialog.x11.download") }}</button>
            </li>
            <li>
              {{ t("dialog.x11.step2Prefix") }} <strong>{{ t("dialog.x11.step2Label") }}</strong>{{ t("dialog.x11.step2Mid") }} <code>vcxsrv.exe</code>{{ t("dialog.x11.step2Suffix") }}
            </li>
            <li>{{ t("dialog.x11.step3") }}</li>
          </ol>
        </div>
        <div class="modal-actions">
          <button class="btn ok" @click="gotoSettings">{{ t("dialog.x11.openSettings") }}</button>
          <button class="btn" @click="close">{{ t("dialog.x11.gotIt") }}</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>
<style scoped>
.x11-dialog {
  width: 480px;
  max-width: 92vw;
}
.modal-desc {
  line-height: 1.6;
}
.x11-detail {
  margin: 8px 0;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
.x11-detail code,
.x11-steps code {
  color: var(--fg);
  background: var(--bg-base);
  padding: 1px 4px;
  border-radius: 3px;
}
.x11-steps {
  margin: 10px 0;
  padding-left: 20px;
  line-height: 1.7;
  font-size: calc(var(--ui-font-size) - 1px);
}
.x11-link {
  border: none;
  background: none;
  padding: 0;
  color: var(--accent);
  font: inherit;
  font-size: calc(var(--ui-font-size) - 1px);
  text-decoration: underline;
  cursor: default;
}
</style>
