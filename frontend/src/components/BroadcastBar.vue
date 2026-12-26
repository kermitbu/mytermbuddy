<script setup lang="ts">
/**
 * BroadcastBar —— 命令群发输入栏（位于主窗口底部，替代原先左侧会话面板的群发分区）。
 *
 * 仅在勾选了群发目标（broadcastTargetCount > 0）时出现；回车或点 ▶ 群发。
 * 关闭「群发」视图 tab 会清空目标勾选（clearBroadcastTargets），本栏随之隐藏。
 */
import { ref, nextTick, onUnmounted } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import { t } from "../lib/i18n";

const session = useSessionStore();
const broadcastInput = ref("");
const broadcastTip = ref("");
const sending = ref(false);
const taRef = ref<HTMLTextAreaElement | null>(null);
let tipTimer: number | undefined;

/** 内容变化时按 scrollHeight 自适应高度（上限封顶，超出则内部滚动） */
const autoResize = () => {
  const el = taRef.value;
  if (!el) return;
  el.style.height = "auto";
  el.style.height = Math.min(el.scrollHeight, 120) + "px";
};

/** 回车发送：IME 组字确认与其它组合键交给输入法/浏览器，保持原 exact 回车语义 */
const onEnter = (e: KeyboardEvent) => {
  if (e.isComposing || e.keyCode === 229) return;
  if (e.shiftKey || e.ctrlKey || e.altKey || e.metaKey) return;
  e.preventDefault();
  void sendBroadcast();
};

const showSendTip = (msg: string) => {
  broadcastTip.value = msg;
  window.clearTimeout(tipTimer);
  tipTimer = window.setTimeout(() => (broadcastTip.value = ""), 2500);
};

const sendBroadcast = async () => {
  // 在途时禁止重复发送；发送前快照并清空本次输入，保留等待期间用户新键入的内容
  if (sending.value) return;
  const input = broadcastInput.value.trim();
  if (!input || !session.broadcastTargetCount) return;
  broadcastInput.value = "";
  nextTick(autoResize);
  sending.value = true;
  try {
    // 真实群发：后端把命令写入各目标主机的群发会话 PTY，返回实际送达数
    const count = await session.broadcastCommand(input);
    if (count > 0) {
      const total = session.broadcastTargetCount;
      showSendTip(
        count === total
          ? t("broadcast.sentAll", { count })
          : t("broadcast.sentPartial", { count, total }),
      );
    }
  } catch (err) {
    showSendTip(t("broadcast.sendFailed", { msg: String(err) }));
  } finally {
    sending.value = false;
  }
};
onUnmounted(() => window.clearTimeout(tipTimer));
</script>

<template>
  <div class="broadcast-bar">
    <div class="bb-info">
      <span class="bb-dot" />
      {{ t("broadcast.toCount", { count: session.broadcastTargetCount }) }}
    </div>
    <div class="bb-row">
      <textarea
        ref="taRef"
        v-model="broadcastInput"
        class="bb-input"
        rows="1"
        wrap="soft"
        :placeholder="t('broadcast.placeholder')"
        @input="autoResize"
        @keydown.enter="onEnter"
      ></textarea>
      <button class="bb-send" :disabled="sending" :title="t('broadcast.sendTitle')" @click="sendBroadcast">▶ {{ t("broadcast.send") }}</button>
    </div>
    <!-- 提示行始终占位：v-if 会改变整栏高度→主区高度变化→所有终端画布 ResizeObserver
         触发 resize_session，后端 reflow 重排内容（用户看到"执行后整屏刷新"）。改为常驻元素，
         仅切换 visibility，布局高度恒定。 -->
    <div class="bb-tip" :class="{ hidden: !broadcastTip }">{{ broadcastTip }}</div>
  </div>
</template>

<style scoped>
/* 主窗口底部群发栏：吸底、顶部描边，与主区等宽 */
.broadcast-bar {
  flex-shrink: 0;
  border-top: 1px solid var(--border);
  background: var(--bg-elevated);
  padding: 8px 12px 10px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.bb-info {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: calc(var(--ui-font-size) - 2px);
  color: var(--fg-muted);
}

.bb-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--accent);
  flex-shrink: 0;
}

.bb-row {
  display: flex;
  align-items: flex-end;
  gap: 6px;
}

/* textarea 自动换行，高度随内容自适应（autoResize 封顶 120px），超出内部滚动 */
.bb-input {
  flex: 1;
  min-width: 0;
  resize: none;
  background: var(--bg-base);
  border: 1px solid var(--border-strong);
  color: var(--fg);
  border-radius: 4px;
  font-size: calc(var(--ui-font-size) - 1px);
  font-family: inherit;
  line-height: 1.5;
  padding: 5px 8px;
  outline: none;
  white-space: pre-wrap;
  word-break: break-all;
  overflow-y: auto;
}

.bb-input:focus {
  border-color: var(--accent);
}

.bb-send {
  flex-shrink: 0;
  border: none;
  border-radius: 4px;
  background: var(--accent);
  color: var(--bg-base);
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 0 12px;
  cursor: default;
  transition: background 0.12s ease;
}

.bb-send:hover {
  background: #74a0f0;
}

.bb-send:disabled {
  opacity: 0.45;
}

.bb-send:disabled:hover {
  background: var(--accent);
}

.bb-tip {
  font-size: calc(var(--ui-font-size) - 2px);
  line-height: 1.5;
  color: var(--success);
  /* 常驻一行高度：无提示时用 visibility 隐藏文本但保留高度，避免主区反复 resize */
  min-height: 1.5em;
}
.bb-tip.hidden {
  visibility: hidden;
}
</style>
