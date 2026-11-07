<script setup lang="ts">
/**
 * SettingsPage —— 主区设置页面（VSCode 风格独立 Tab 页）
 *
 * 全宽展示设置项：每项含名称 + 控件 + 一行说明文字，分组呈现。
 * Phase 1 值仅存组件内 reactive（纯 UI 占位），Phase 7 接真实配置持久化。
 * 关闭方式：右上角 × 按钮、Esc 键、再次点击活动栏设置图标（store.selectPanel 切换）。
 */
import { onMounted, onUnmounted, reactive, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePanelStore } from "../stores/panelStore";

const panel = usePanelStore();

/** 资源管理器右键菜单是否已注册（从后端注册表读取） */
const shellIntegration = ref(false);
/** 写入注册表期间的忙碌标志，避免连点重复写 */
const shellBusy = ref(false);

const loadShellIntegration = async () => {
  try {
    shellIntegration.value = await invoke<boolean>("shell_integration_status");
  } catch (err) {
    console.warn("shell_integration_status failed:", err);
  }
};

/** 切换右键菜单：先写后端再更新 UI，失败时回滚显示，保证 UI 与注册表一致 */
const toggleShellIntegration = async () => {
  if (shellBusy.value) return;
  shellBusy.value = true;
  const next = !shellIntegration.value;
  try {
    await invoke("set_shell_integration", { enabled: next });
    shellIntegration.value = next;
  } catch (err) {
    console.error("set_shell_integration failed:", err);
    shellIntegration.value = !next;
  } finally {
    shellBusy.value = false;
  }
};

/** 关闭设置页：复用 selectPanel 的切换语义（当前已开 → 关闭并取消图标高亮） */
const close = () => panel.selectPanel("settings");

// Esc 键关闭（挂载期间监听，卸载时移除）
const onKeydown = (e: KeyboardEvent) => {
  if (e.key === "Escape") close();
};
onMounted(() => {
  window.addEventListener("keydown", onKeydown);
  void loadShellIntegration();
});
onUnmounted(() => window.removeEventListener("keydown", onKeydown));

/** Phase 1 占位设置值（Phase 7 接真实配置） */
const settings = reactive({
  theme: "dark",
  uiFontSize: 13,
  cursorStyle: "block",
  scrollbackLines: 1000,
  connectTimeout: 10,
  keepaliveInterval: 30,
});

/** 设置项分组结构：名称 / 说明 / 控件类型与选项 */
interface SettingItem {
  key: keyof typeof settings;
  name: string;
  desc: string;
  control: "select" | "number";
  options?: { value: string; label: string }[];
}

const GROUPS: { title: string; items: SettingItem[] }[] = [
  {
    title: "外观",
    items: [
      {
        key: "theme",
        name: "主题",
        desc: "界面配色方案。Phase 1 仅支持深色（Catppuccin Mocha），浅色主题后续版本提供。",
        control: "select",
        options: [{ value: "dark", label: "深色" }],
      },
      {
        key: "uiFontSize",
        name: "界面字号",
        desc: "侧栏、标签页等界面文字的大小（像素），终端字体大小在终端设置中单独调整。",
        control: "number",
      },
    ],
  },
  {
    title: "终端",
    items: [
      {
        key: "cursorStyle",
        name: "光标样式",
        desc: "终端中光标的外观形状，会话内即时生效。",
        control: "select",
        options: [
          { value: "block", label: "块状" },
          { value: "bar", label: "竖线" },
          { value: "underline", label: "下划线" },
        ],
      },
      {
        key: "scrollbackLines",
        name: "回滚行数",
        desc: "每个终端会话可向上回滚查看的历史行数，越大占用内存越多。",
        control: "number",
      },
    ],
  },
  {
    title: "连接",
    items: [
      {
        key: "connectTimeout",
        name: "连接超时（秒）",
        desc: "建立 SSH 连接的最长等待时间，超时视为连接失败。",
        control: "number",
      },
      {
        key: "keepaliveInterval",
        name: "保活间隔（秒）",
        desc: "定期发送心跳包防止空闲连接被服务器或中间设备断开，0 表示禁用。",
        control: "number",
      },
    ],
  },
];
</script>

<template>
  <div class="settings-page">
    <header class="sp-head-row">
      <h1 class="page-title">设置</h1>
      <button class="close-btn" title="关闭 (Esc)" @click="close">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 3l10 10M13 3L3 13" /></svg>
      </button>
    </header>

    <div class="settings-body">
      <section v-for="group in GROUPS" :key="group.title" class="settings-group">
        <h2 class="group-title">{{ group.title }}</h2>
        <div v-for="item in group.items" :key="item.key" class="setting-row">
          <div class="setting-info">
            <div class="setting-name">{{ item.name }}</div>
            <div class="setting-desc">{{ item.desc }}</div>
          </div>
          <div class="setting-control">
            <select v-if="item.control === 'select'" v-model="settings[item.key]">
              <option v-for="opt in item.options" :key="opt.value" :value="opt.value">
                {{ opt.label }}
              </option>
            </select>
            <input
              v-else
              v-model.number="settings[item.key]"
              type="number"
            />
          </div>
        </div>
      </section>
      <!-- 系统集成：真实生效的设置（写当前用户注册表），与上方占位项区分 -->
      <section class="settings-group">
        <h2 class="group-title">系统集成</h2>
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-name">资源管理器右键菜单</div>
            <div class="setting-desc">
              在文件夹或其空白处右键显示「用 MyTerm 打开」；点击后在当前窗口新建终端 tab，
              并直接以该目录为起始工作目录。
            </div>
          </div>
          <div class="setting-control">
            <label class="sp-switch" title="启用/禁用右键菜单">
              <input
                type="checkbox"
                :checked="shellIntegration"
                :disabled="shellBusy"
                @change="toggleShellIntegration"
              />
              <span class="sp-switch-track" />
            </label>
          </div>
        </div>
      </section>
      <p class="placeholder-note">以上设置项为 Phase 1 占位，Phase 7 接入真实配置读写与持久化。</p>
    </div>
  </div>
</template>

<style scoped>
.settings-page {
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 标题行：左侧页面标题，右侧关闭按钮 */
.sp-head-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 24px;
  border-bottom: 1px solid #313244;
  flex-shrink: 0;
}

.page-title {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: #cdd6f4;
}

.close-btn {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: transparent;
  color: #a6adc8;
  border-radius: 4px;
  cursor: default;
  transition: background 0.12s ease, color 0.12s ease;
}
.close-btn:hover {
  background: #45475a;
  color: #cdd6f4;
}
.close-btn svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.4;
  stroke-linecap: round;
}

/* 设置列表主体：限宽居中，可滚动 */
.settings-body {
  flex: 1;
  overflow-y: auto;
  padding: 8px 24px 24px;
}

.settings-group {
  max-width: 720px;
  margin: 0 auto;
}

.group-title {
  margin: 16px 0 4px;
  font-size: 12px;
  font-weight: 600;
  color: #89b4fa;
  border-bottom: 1px solid #313244;
  padding-bottom: 6px;
}

/* 单条设置项：左信息（名称+说明），右控件 */
.setting-row {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 10px 0;
  border-bottom: 1px solid rgba(49, 50, 68, 0.5);
}

.setting-info {
  flex: 1;
  min-width: 0;
}

.setting-name {
  font-size: 13px;
  color: #cdd6f4;
}

.setting-desc {
  margin-top: 3px;
  font-size: 12px;
  line-height: 1.5;
  color: #6c7086;
}

.setting-control {
  flex-shrink: 0;
  width: 140px;
}

.setting-control select,
.setting-control input {
  width: 100%;
  background: #11111b;
  border: 1px solid #45475a;
  color: #cdd6f4;
  border-radius: 4px;
  font-size: 12px;
  padding: 5px 8px;
  outline: none;
}

.setting-control select:focus,
.setting-control input:focus {
  border-color: #89b4fa;
}

/* 数字输入框隐藏 spinner，与弹窗风格一致 */
.setting-control input[type="number"] {
  -moz-appearance: textfield;
  appearance: textfield;
}
.setting-control input[type="number"]::-webkit-outer-spin-button,
.setting-control input[type="number"]::-webkit-inner-spin-button {
  -webkit-appearance: none;
  margin: 0;
}

/* ===== 开关控件（系统集成项）：VSCode 风格小巧滑块 ===== */
.sp-switch {
  position: relative;
  display: inline-block;
  width: 36px;
  height: 18px;
  cursor: pointer;
}
/* 隐藏原生 checkbox（绝对定位覆盖，不受通用 input 样式影响） */
.sp-switch input {
  position: absolute;
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 0;
  opacity: 0;
  cursor: pointer;
}
.sp-switch-track {
  position: absolute;
  inset: 0;
  border-radius: 9px;
  background: #313244;
  border: 1px solid #45475a;
  transition: background 0.15s, border-color 0.15s;
  pointer-events: none;
}
.sp-switch-track::after {
  content: "";
  position: absolute;
  left: 2px;
  top: 2px;
  width: 12px;
  height: 12px;
  border-radius: 50%;
  background: #a6adc8;
  transition: transform 0.15s, background 0.15s;
}
.sp-switch input:checked + .sp-switch-track {
  background: rgba(137, 180, 250, 0.28);
  border-color: #89b4fa;
}
.sp-switch input:checked + .sp-switch-track::after {
  transform: translateX(18px);
  background: #89b4fa;
}
.sp-switch input:disabled + .sp-switch-track {
  opacity: 0.5;
  cursor: default;
}

.placeholder-note {
  max-width: 720px;
  margin: 20px auto 0;
  font-size: 12px;
  font-style: italic;
  color: #6c7086;
}
</style>
