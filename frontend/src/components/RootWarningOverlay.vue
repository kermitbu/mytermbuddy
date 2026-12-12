<!-- 组件职责：当前活动 SSH 会话处于 root 时的静态红色光晕预警（全局挂载，监听后端事件） -->
<script setup lang="ts">
/**
 * RootWarningOverlay —— 后端 emit「root-alert」时在界面四周显示静态红色光晕。
 *
 * 状态来源：后端按 session_id 追踪 root 状态，仅在翻转时发事件。本组件维护一张
 * session_id → is_root 的表，只在「当前活动会话」为 root 且设置开关开启时显示光晕。
 * 切到普通会话、关闭会话或用户关闭开关即隐藏。光晕为纯装饰层（pointer-events:none），
 * 不拦截任何键鼠输入，也不带任何动画，符合用户对「静态红色光晕」的要求。
 *
 * 注意：该预警只是 UI 提示，不是安全边界——shell 钩子上报的 OSC 序列可被伪造；
 * 会话内 su - / sudo -i 因重置环境无法可靠感知（见设置页说明）。
 */
import { computed, onMounted, onUnmounted, ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { usePaneStore } from "../stores/paneStore";
import { useConfigStore } from "../stores/configStore";

/** 后端 root-alert 事件载荷（与 Rust RootAlert 字段一致，snake_case） */
interface RootAlertPayload {
  session_id: string;
  is_root: boolean;
}

const pane = usePaneStore();
const cfg = useConfigStore();

/** 每个会话的 root 状态；Vue3 的 ref(Map) 会被 reactive 代理，set/delete 可触发更新 */
const rootSessions = ref(new Map<string, boolean>());

/** 仅当开关开启、存在活动会话、且该会话被判定为 root 时显示 */
const show = computed(() => {
  if (!cfg.config.warnRoot) return false;
  const id = pane.activeSessionId;
  return !!id && rootSessions.value.get(id) === true;
});

let unlistenAlert: UnlistenFn | null = null;
let unlistenEnded: UnlistenFn | null = null;

onMounted(() => {
  void listen<RootAlertPayload>("root-alert", (e) => {
    const { session_id, is_root } = e.payload;
    if (is_root) rootSessions.value.set(session_id, true);
    else rootSessions.value.delete(session_id);
  }).then((fn) => {
    unlistenAlert = fn;
  });
  // 会话结束清状态，防止 id 复用或断线后光晕卡住
  void listen<string>("session-ended", (e) => {
    rootSessions.value.delete(e.payload);
  }).then((fn) => {
    unlistenEnded = fn;
  });
});

onUnmounted(() => {
  unlistenAlert?.();
  unlistenEnded?.();
});
</script>

<template>
  <Teleport to="body">
    <div v-if="show" class="root-glow" aria-hidden="true" />
  </Teleport>
</template>

<style scoped>
/* 静态红色光晕：覆盖全窗口四边，不拦截输入、无动画；z-index 低于弹窗(1000) */
.root-glow {
  position: fixed;
  inset: 0;
  z-index: 900;
  pointer-events: none;
  box-shadow: inset 0 0 70px 8px var(--danger);
  opacity: 0.55;
}
</style>
