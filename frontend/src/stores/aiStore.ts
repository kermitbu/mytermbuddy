/**
 * aiStore —— AI 模式状态（终端提示符行内的 AI 输入）
 *
 * 交互流程（原生终端式，参考 docker buildx 的实时进度区）：
 * 1. 快捷键（默认 Alt+I）在当前终端提示符行进入 AI 模式，提示符前显示机器人图标；
 * 2. 用户像敲普通命令一样输入自然语言 → 收集当前 shell / cwd / 最近输出 → invoke("ai_chat")；
 * 3. 后端以 SSE 流式解析，思考过程与正文增量通过 `ai-stream` 事件推回，由 TerminalCanvas
 *    画在提示符上方的固定区域（只保留最近几行，像构建日志）；
 * 4. 完成后解析出最多 3 条候选命令，画成 `1) … 2) … 3) …`，数字键直接执行，
 *    ↑↓ 选择，Enter 执行 / Tab 插入 / Esc 取消。
 *
 * 设计取舍：
 * - AI 输入不发给 shell，键盘事件由 TerminalCanvas 在 AI 模式下整体接管（不写 PTY）；
 * - 输入行与状态区全部用 Canvas 2D 绘制，没有 HTML 输入框 / 浮层，视觉与终端网格一致；
 * - 用户提示词写入命令历史（ai 标记），面板显示机器人图标，但不进入 shell 补全；
 * - 不自动执行模型给出的命令，必须由用户确认，避免误删/误改；
 * - 请求 id + requestSeq 双重校验，丢弃关闭后迟到的流式增量与最终结果。
 */
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { usePaneStore } from "./paneStore";
import { useCommandHistoryStore } from "./commandHistoryStore";
import { t } from "../lib/i18n";

/** 一条候选命令 */
export interface AiCommandOption {
  command: string;
  language: string;
}

/** 后端 ai_chat 的返回结构 */
export interface AiReply {
  /** 完整回复文本（含命令块） */
  content: string;
  /** 去掉全部命令块后的说明文字 */
  explanation: string;
  /** 解析出的候选命令（最多 3 条，按推荐顺序） */
  commands: AiCommandOption[];
}

/** 后端 ai-stream 事件载荷 */
interface AiStreamEvent {
  requestId: string;
  kind: "reasoning" | "content";
  text: string;
}

interface AiMessage {
  role: "user" | "assistant";
  content: string;
}

/** term_search_buffer 的返回（只取用到的字段） */
interface TermBuffer {
  lines: { line_no: number; abs_line: number; text: string }[];
}

/** 发送给后端的终端上下文上限（后端还会再限一次） */
const MAX_CONTEXT_CHARS = 6_000;
/** 取最近多少行终端输出作为上下文 */
const CONTEXT_LINES = 60;
/** 最多保留多少条历史消息（约 5 轮） */
const MAX_HISTORY = 10;

export const useAiStore = defineStore("ai", () => {
  const pane = usePaneStore();
  const commandHistory = useCommandHistoryStore();

  /** AI 模式是否开启 */
  const visible = ref(false);
  /** AI 模式绑定的会话 id：只有该会话的 TerminalCanvas 渲染提示符覆盖层 */
  const targetSessionId = ref<string | null>(null);
  /** 用户输入（自然语言） */
  const input = ref("");
  /** 请求进行中（含流式阶段） */
  const loading = ref(false);
  /** 是否已收到流式增量（思考区据此从「等待」切到内容） */
  const streaming = ref(false);
  /** 思考过程（reasoning_content，可能为空） */
  const reasoning = ref("");
  /** 流式正文（完成后清空，改由 explanation + commands 展示） */
  const streamContent = ref("");
  /** 错误提示（接口失败 / 无会话 / 执行失败） */
  const error = ref("");
  /** 当前待确认的 AI 回复 */
  const reply = ref<AiReply | null>(null);
  /** 候选命令的选中下标 */
  const selectedIndex = ref(0);

  /** 最近几轮对话（仅内存，切换会话重置） */
  const history = ref<AiMessage[]>([]);
  /** 历史所属会话 id：切换会话后清空，避免把上一个终端的上下文带给新会话 */
  let historySessionId = "";
  /** 请求序号：关闭 AI 模式 / 新请求时递增，用于丢弃迟到响应 */
  let requestSeq = 0;
  /** 当前请求 id：流式事件按此过滤 */
  let currentRequestId = "";
  /** ai-stream 事件解绑函数（store 生命周期内只订阅一次） */
  let unlistenStream: UnlistenFn | null = null;

  /** 订阅后端流式增量；重复调用幂等 */
  const bindStream = async () => {
    if (unlistenStream) return;
    unlistenStream = await listen<AiStreamEvent>("ai-stream", (event) => {
      const payload = event.payload;
      if (!payload || payload.requestId !== currentRequestId) return;
      if (!payload.text) return;
      streaming.value = true;
      if (payload.kind === "reasoning") reasoning.value += payload.text;
      else if (payload.kind === "content") streamContent.value += payload.text;
    });
  };

  const unbindStream = () => {
    unlistenStream?.();
    unlistenStream = null;
  };

  /** 选中命令（没有候选时为 null） */
  const selectedCommand = computed(() => {
    const list = reply.value?.commands ?? [];
    return list[selectedIndex.value]?.command ?? null;
  });

  /** 清空一次请求的临时状态（流式文本 / 回复 / 选中项 / 请求 id） */
  const resetTurn = () => {
    currentRequestId = "";
    reasoning.value = "";
    streamContent.value = "";
    streaming.value = false;
    reply.value = null;
    selectedIndex.value = 0;
    loading.value = false;
    requestSeq += 1;
  };

  const open = (sessionId?: string) => {
    const sid = sessionId ?? pane.activeSessionId;
    if (!sid) return;
    targetSessionId.value = sid;
    visible.value = true;
    input.value = "";
    error.value = "";
    resetTurn();
  };

  const close = () => {
    visible.value = false;
    targetSessionId.value = null;
    input.value = "";
    error.value = "";
    resetTurn();
  };

  /** 同一会话内再次触发 = 退出；在另一个会话触发 = 切到该会话的 AI 模式 */
  const toggle = (sessionId?: string) => {
    const sid = sessionId ?? pane.activeSessionId;
    if (!sid) return;
    if (visible.value && targetSessionId.value === sid) close();
    else open(sid);
  };

  /** 用户开始输入时清掉旧错误 */
  const clearError = () => {
    if (error.value) error.value = "";
  };

  /** 终端侧执行/插入失败时回填错误（AI 模式保持开启，方便重试） */
  const setError = (message: string) => {
    error.value = message;
  };

  /** 解析目标会话的 tab（shell / cwd / ssh 信息） */
  const targetTab = () => {
    const sid = targetSessionId.value;
    if (!sid) return null;
    return pane.collectTabs().find((item) => item.tab.sessionId === sid)?.tab ?? null;
  };

  /** 收集目标终端最近输出 + cwd，作为模型上下文 */
  const collectContext = async (sessionId: string, isSsh: boolean) => {
    let context = "";
    try {
      const buf = await invoke<TermBuffer>("term_search_buffer", { sessionId });
      const lines = buf.lines
        .map((line) => line.text)
        .filter((text) => text.trim().length > 0);
      context = lines.slice(-CONTEXT_LINES).join("\n");
      if (context.length > MAX_CONTEXT_CHARS) context = context.slice(-MAX_CONTEXT_CHARS);
    } catch {
      // 无缓冲区（刚打开的会话）时忽略，仍可只凭需求提问
    }

    let cwd = "";
    if (!isSsh) {
      try {
        cwd = (await invoke<string | null>("session_cwd", { sessionId })) ?? "";
      } catch {
        // 读取失败时留空，不影响 AI 请求
      }
    }
    return { context, cwd };
  };

  /** 发送自然语言需求 */
  const submit = async () => {
    if (loading.value) return;
    const prompt = input.value.trim();
    if (!prompt) return;
    const sessionId = targetSessionId.value;
    if (!sessionId) {
      error.value = t("ai.needSession");
      return;
    }
    const tab = targetTab();
    if (!tab) {
      error.value = t("ai.sessionClosed");
      return;
    }
    if (historySessionId !== sessionId) {
      history.value = [];
      historySessionId = sessionId;
    }

    error.value = "";
    reply.value = null;
    reasoning.value = "";
    streamContent.value = "";
    streaming.value = false;
    selectedIndex.value = 0;
    loading.value = true;
    input.value = "";
    const seq = ++requestSeq;
    const requestId = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
    currentRequestId = requestId;
    // 提示词进历史（ai 标记）：面板里能看到刚才问过什么，且不会污染 shell 补全
    commandHistory.add(prompt, sessionId, tab.shell, true);

    try {
      const { context, cwd } = await collectContext(sessionId, !!tab.ssh);
      if (seq !== requestSeq) return;
      const result = await invoke<AiReply>("ai_chat", {
        request: {
          prompt,
          shell: tab.shell ?? "",
          cwd: cwd || tab.cwd || "",
          context,
          history: history.value.slice(-MAX_HISTORY),
          requestId,
        },
      });
      if (seq !== requestSeq) return;
      reply.value = {
        content: result.content,
        explanation: result.explanation,
        commands: result.commands ?? [],
      };
      selectedIndex.value = 0;
      // 正文已解析成说明 + 候选，清掉流式缓存避免重复展示
      streamContent.value = "";
      currentRequestId = "";
      history.value = [
        ...history.value,
        { role: "user", content: prompt },
        { role: "assistant", content: result.content },
      ].slice(-MAX_HISTORY) as AiMessage[];
    } catch (err) {
      if (seq !== requestSeq) return;
      error.value = String(err);
      currentRequestId = "";
      // 失败时恢复输入，用户可直接重试
      input.value = prompt;
    } finally {
      if (seq === requestSeq) loading.value = false;
    }
  };

  /** 候选命令上移/下移（循环） */
  const selectDelta = (step: number) => {
    const list = reply.value?.commands ?? [];
    if (!list.length) return;
    const next = (selectedIndex.value + step + list.length) % list.length;
    selectedIndex.value = next;
  };

  /** 直接选中某条候选 */
  const select = (index: number) => {
    const list = reply.value?.commands ?? [];
    if (index >= 0 && index < list.length) selectedIndex.value = index;
  };

  /** 丢弃当前回复，回到输入状态（保留对话历史） */
  const dismissReply = () => {
    reply.value = null;
    error.value = "";
    reasoning.value = "";
    streamContent.value = "";
    selectedIndex.value = 0;
  };

  return {
    visible,
    targetSessionId,
    input,
    loading,
    streaming,
    reasoning,
    streamContent,
    error,
    reply,
    selectedIndex,
    selectedCommand,
    bindStream,
    unbindStream,
    open,
    close,
    toggle,
    clearError,
    setError,
    submit,
    select,
    selectDelta,
    dismissReply,
  };
});
