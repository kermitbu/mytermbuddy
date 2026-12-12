/**
 * gitAiStore —— 「git commit 时 AI 辅助」气泡的状态与动作
 *
 * 流程：
 * 1. TerminalCanvas 在用户敲下 `git commit` 回车时调用 `shouldPrompt()`：
 *    未用过该功能、AI 已配置、命令本身没有携带提交信息 → 拦截这次回车；
 * 2. `prompt()` 记住会话/命令/目录并弹出右下角气泡，用户可选择：
 *    - 「AI 生成提交信息」→ invoke("ai_git_commit_message") 读取暂存区 diff 生成信息，
 *      再按设置里的提交信息格式（`ai.commitFormat`：`{msg}`=AI 信息、`{id}`=功能号）
 *      拼装，用 Ctrl+C 清掉 shell 当前行、写入 `git commit -m '...'` 并回车；
 *    - 「直接执行」/ 关闭 → 只补发一次回车，让原本的 `git commit` 照常执行。
 * 3. 成功用过一次后写入 `config.gitAiHintSeen`，此后不再自动提示（用户仍可用 AI 模式）。
 *
 * 设计取舍：
 * - 回车被拦截后必须由气泡给出结局，否则用户会感觉终端「卡住」；
 * - 写回 AI 命令前先发 Ctrl+C 清行，避免用户期间改动输入行导致退格数对不上；
 * - 气泡不自动消失：自动消失再补发回车可能在用户离开时意外触发提交。
 */
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useConfigStore } from "./configStore";
import { useCommandHistoryStore, shellClass } from "./commandHistoryStore";

/** 一次拦截的上下文 */
export interface GitAiPending {
  sessionId: string;
  /** 用户敲下的完整命令行（已 trim） */
  command: string;
  /** 会话 shell 标识（决定引号规则） */
  shell: string;
}

/** 命令尾部是否为一次不带提交信息的 git commit */
const GIT_COMMIT_RE = /\bgit\s+commit(?=\s|$)/;

/** 是否已经自带提交信息/文件来源，无需 AI 再生成 */
const HAS_MESSAGE_RE =
  /(^|\s)(-[a-zA-Z]*m[a-zA-Z]*|-[a-zA-Z]*F[a-zA-Z]*|--message\b|--file\b|--no-edit\b|--reuse-message\b|--fixup\b|--squash\b)(?![\w-])/;

/** 命令带 `-a/--all`：改动还没进暂存区，后端改读 `git diff HEAD` */
const ALL_FLAG_RE = /(^|\s)(-[a-zA-Z]*a[a-zA-Z]*|--all\b)(?![\w-])/;

/**
 * 判断命令行是否值得拦截：
 * - 行尾是 `git commit`（允许前面有 `cd x &&` 之类的串联）；
 * - commit 之后不能再跟 `&&` / `;` / `|` 等其他命令（否则无法安全追加 `-m`）；
 * - 不能已经带 `-m` / `-F` / `--no-edit` 等信息来源。
 */
export const isGitCommitCommand = (command: string): boolean => {
  const text = command.trim();
  if (!text) return false;
  const m = GIT_COMMIT_RE.exec(text);
  if (!m) return false;
  const tail = text.slice(m.index);
  if (/[;&|]/.test(tail)) return false;
  if (HAS_MESSAGE_RE.test(tail)) return false;
  return true;
};

/** 本地服务通常无需 API Key（Ollama / LM Studio 等） */
const isLocalEndpoint = (url: string): boolean =>
  /^https?:\/\/(localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/i.test(
    url.trim(),
  );

/** 按 shell 规则把提交信息包成单个参数（信息里通常不含引号，仍做转义兜底） */
const quoteArg = (message: string, shell: string): string => {
  const cls = shellClass(shell);
  if (cls === "cmd") return `"${message.replace(/"/g, '""')}"`;
  if (cls === "powershell") return `'${message.replace(/'/g, "''")}'`;
  // bash / zsh / fish / git bash / wsl / ssh 都是 POSIX 单引号规则
  return `'${message.replace(/'/g, "'\\''")}'`;
};

/** 空括号对：功能号没填时把 `{id}` 占位留下的 `[]` / `【】` 等一起清掉，避免出现 "fix bug []" */
const EMPTY_BRACKETS_RE = /\[\s*\]|【\s*】|\(\s*\)|<\s*>|\{\s*\}/g;

/**
 * 按用户模板拼提交信息（纯函数，与 store 状态无关）：
 * - `{msg}` = AI 生成的信息，`{id}` = 功能号；
 * - 模板留空按 `{msg}` 处理；模板里没有 `{msg}` 时视为前缀，AI 信息追加在其后；
 * - 功能号为空：清掉占位残留的空括号并压缩多余空格（`{msg} [{id}]` → `{msg}`）。
 */
export const formatCommitMessage = (message: string, format: string, issue: string): string => {
  const msg = message.trim();
  const id = issue.trim();
  const tpl = format.trim() || "{msg}";
  const fill = (text: string) => text.replace(/\{msg\}/g, msg).replace(/\{id\}/g, id);
  if (!tpl.includes("{msg}")) {
    // 用户可能只写了 `[{id}]` 这类前缀：保证 AI 信息一定出现在结果里
    const prefix = fill(tpl).replace(EMPTY_BRACKETS_RE, "").trim();
    return [prefix, msg].filter(Boolean).join(" ");
  }
  let out = fill(tpl);
  if (!id) out = out.replace(EMPTY_BRACKETS_RE, "");
  return out.replace(/[ \t]{2,}/g, " ").trim();
};

export const useGitAiStore = defineStore("gitAi", () => {
  const cfg = useConfigStore();
  const history = useCommandHistoryStore();

  /** 待处理的拦截（null = 气泡不显示） */
  const pending = ref<GitAiPending | null>(null);
  /** 拦截时解析出的会话目录（异步补齐，生成时读取） */
  const cwd = ref("");
  /** 是否正在请求 AI */
  const loading = ref(false);
  /** 请求 / 写回失败信息 */
  const error = ref("");
  /** 本次提交的功能号（工单号）：气泡里可改，初始取设置里的默认值 */
  const issue = ref("");

  /** 回车被拦截后的收尾动作（由 TerminalCanvas 注册，用于清空行缓冲等本地状态） */
  let onSettled: (() => void) | null = null;

  /** API Key 是否存在：null=尚未读取；读取失败按「有」处理，避免误伤云端用户 */
  const keyPresent = ref<boolean | null>(null);
  let keyProbe: Promise<void> | null = null;
  const probeKey = () => {
    if (keyPresent.value !== null || keyProbe) return;
    keyProbe = invoke<string | null>("secret_kv_get", { ns: "ai", k: "apiKey" })
      .then((value) => {
        keyPresent.value = !!value && value.trim().length > 0;
      })
      .catch(() => {
        keyPresent.value = true;
      });
  };
  // 启动即探测一次：拦截判定是同步的，不能等到用户第一次提交时才发 IPC
  probeKey();

  const visible = computed(() => pending.value !== null);
  /** 当前格式模板是否用到 `{id}`：用到才在气泡里显示功能号输入框 */
  const needsIssue = computed(() => (cfg.config.ai.commitFormat || "{msg}").includes("{id}"));
  /** 当前气泡是否属于该会话（TerminalCanvas 判断第二次回车是否直接放过） */
  const sessionId = computed(() => pending.value?.sessionId ?? null);

  /** AI 是否可用：本地服务允许无 Key，云端服务要求已配置 Key */
  const aiReady = (): boolean => {
    const ai = cfg.config.ai;
    if (!ai.baseUrl.trim() || !ai.model.trim()) return false;
    if (keyPresent.value === null) return false;
    return keyPresent.value || isLocalEndpoint(ai.baseUrl);
  };

  /**
   * 是否拦截本次回车：已经用过（gitAiHintSeen）、AI 未配置、正在显示气泡、
   * 或命令不是裸 `git commit` 时都返回 false，让终端按原样执行。
   */
  const shouldPrompt = (command: string): boolean => {
    if (cfg.config.gitAiHintSeen) return false;
    if (pending.value) return false;
    if (!isGitCommitCommand(command)) return false;
    return aiReady();
  };

  /** 弹出气泡（调用方已完成 shouldPrompt 判定） */
  const prompt = (info: GitAiPending, settled?: () => void) => {
    pending.value = { ...info, command: info.command.trim() };
    cwd.value = "";
    loading.value = false;
    error.value = "";
    // 功能号每次从设置默认值起步（用户上次改的值不跨提交沿用，避免带错工单号）
    issue.value = cfg.config.ai.commitIssue;
    onSettled = settled ?? null;
  };

  /** 补齐会话当前目录（TerminalCanvas 的 cd 基准解析是异步的） */
  const setCwd = (dir: string) => {
    if (pending.value) cwd.value = dir;
  };

  /** 结束本次拦截：复位状态并通知调用方清理行缓冲 */
  const settle = () => {
    pending.value = null;
    cwd.value = "";
    loading.value = false;
    error.value = "";
    issue.value = "";
    const fn = onSettled;
    onSettled = null;
    fn?.();
  };

  /** 直接执行原命令：只补发回车（用户可能又编辑了输入行，按屏幕上的内容执行） */
  const runOriginal = () => {
    const p = pending.value;
    if (!p) return;
    history.add(p.command, p.sessionId, p.shell);
    void invoke("handle_input", {
      sessionId: p.sessionId,
      key: "Enter",
      ctrl: false,
      alt: false,
      shift: false,
    }).catch(() => {});
    settle();
  };

  /** 读取暂存区 diff → AI 生成提交信息 → 写回终端执行 */
  const generate = async () => {
    const p = pending.value;
    if (!p || loading.value) return;
    loading.value = true;
    error.value = "";
    try {
      const raw = await invoke<string>("ai_git_commit_message", {
        sessionId: p.sessionId,
        cwd: cwd.value,
        all: ALL_FLAG_RE.test(p.command),
      });
      if (pending.value !== p) return; // 气泡已关闭：丢弃迟到结果
      // 按用户模板拼装（默认 `{msg}` 不改变 AI 原文），再把结果整串交给 -m
      const message = formatCommitMessage(raw, cfg.config.ai.commitFormat, issue.value);
      const command = `${p.command} -m ${quoteArg(message, p.shell)}`;
      // Ctrl+C 清掉 shell 当前行（用户期间可能改过），再写入完整命令，避免退格数错位
      await invoke("write_session", {
        sessionId: p.sessionId,
        text: `\x03${command}\r`,
      });
      history.add(command, p.sessionId, p.shell);
      // 用过一次后不再自动提醒（用户仍可通过 AI 模式生成提交信息）
      cfg.config.gitAiHintSeen = true;
      settle();
    } catch (err) {
      if (pending.value !== p) return;
      error.value = String(err);
      loading.value = false;
    }
  };

  return {
    visible,
    sessionId,
    needsIssue,
    issue,
    loading,
    error,
    shouldPrompt,
    prompt,
    setCwd,
    runOriginal,
    generate,
  };
});
