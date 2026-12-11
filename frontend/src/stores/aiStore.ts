/**
 * aiStore —— AI 模式状态（内嵌在终端提示符行的 AI 输入）
 *
 * 交互流程（类似 opencode 的 TUI）：
 * 1. 快捷键（默认 Alt+I）在当前终端提示符行进入 AI 模式，提示符前显示机器人图标；
 * 2. 用户输入自然语言 → 收集当前 shell / cwd / 最近输出 → invoke("ai_chat")；
 * 3. 后端返回说明 + 可选命令块，浮层中确认；Enter 执行 / Tab 插入 / Esc 取消。
 *
 * 设计取舍：
 * - AI 输入不发给 shell，由 TerminalCanvas 的提示符行覆盖层接管；
 * - 不自动执行模型给出的命令，必须由用户确认，避免误删/误改；
 * - 历史只保留最近几轮，切换会话时重置，避免上下文串台；
 * - 网络请求期间退出 AI 模式用 requestSeq 作废旧响应，防止迟到结果覆盖新状态。
 */
import { defineStore } from "pinia";
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore } from "./paneStore";

/** 后端 ai_chat 的返回结构 */
export interface AiReply {
  /** 完整回复文本（含命令块） */
  content: string;
  /** 去掉命令块后的说明文字 */
  explanation: string;
  /** 解析出的命令（没有则为 null） */
  command: string | null;
  /** 命令块语言（bash / powershell / …） */
  language: string;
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

  /** AI 模式是否开启 */
  const visible = ref(false);
  /** AI 模式绑定的会话 id：只有该会话的 TerminalCanvas 渲染提示符覆盖层 */
  const targetSessionId = ref<string | null>(null);
  /** 用户输入（自然语言） */
  const input = ref("");
  /** 请求进行中 */
  const loading = ref(false);
  /** 错误提示（接口失败 / 无会话 / 执行失败） */
  const error = ref("");
  /** 当前待确认的 AI 回复 */
  const reply = ref<AiReply | null>(null);

  /** 最近几轮对话（仅内存，切换会话重置） */
  const history = ref<AiMessage[]>([]);
  /** 历史所属会话 id：切换会话后清空，避免把上一个终端的上下文带给新会话 */
  let historySessionId = "";
  /** 请求序号：关闭 AI 模式 / 新请求时递增，用于丢弃迟到响应 */
  let requestSeq = 0;

  const open = (sessionId?: string) => {
    const sid = sessionId ?? pane.activeSessionId;
    if (!sid) return;
    targetSessionId.value = sid;
    visible.value = true;
    input.value = "";
    reply.value = null;
    error.value = "";
    loading.value = false;
    // 丢弃可能仍在途的旧请求
    requestSeq += 1;
  };

  const close = () => {
    visible.value = false;
    targetSessionId.value = null;
    input.value = "";
    reply.value = null;
    error.value = "";
    requestSeq += 1;
    loading.value = false;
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
      error.value = "请先打开一个终端会话";
      return;
    }
    const tab = targetTab();
    if (!tab) {
      error.value = "会话已关闭，请重新打开终端后再试";
      return;
    }
    if (historySessionId !== sessionId) {
      history.value = [];
      historySessionId = sessionId;
    }

    error.value = "";
    reply.value = null;
    loading.value = true;
    input.value = "";
    const seq = ++requestSeq;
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
        },
      });
      if (seq !== requestSeq) return;
      reply.value = result;
      history.value = [
        ...history.value,
        { role: "user", content: prompt },
        { role: "assistant", content: result.content },
      ].slice(-MAX_HISTORY) as AiMessage[];
    } catch (err) {
      if (seq !== requestSeq) return;
      error.value = String(err);
      // 失败时恢复输入，用户可直接重试
      input.value = prompt;
    } finally {
      if (seq === requestSeq) loading.value = false;
    }
  };

  /** 丢弃当前回复，回到输入状态 */
  const dismissReply = () => {
    reply.value = null;
    error.value = "";
  };

  return {
    visible,
    targetSessionId,
    input,
    loading,
    error,
    reply,
    open,
    close,
    toggle,
    clearError,
    setError,
    submit,
    dismissReply,
  };
});
