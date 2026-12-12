/**
 * statusTips.ts —— 底部状态栏「快捷键轮换提示」的数据源
 *
 * 两类提示：
 * - Bash / Readline 的行编辑、历史扩展、进程控制、补全（仅在 bash 类会话下出现）；
 * - MyTerm 自身快捷键，实时取自 `configStore.config.shortcuts`，用户改键后提示跟着变。
 *
 * 准确性约定：应用已占用的组合键（默认如 Ctrl+W 关闭标签、Ctrl+L 清屏）会被
 * 动态过滤，避免提示了一个实际被 MyTerm 拦截、根本送不到 shell 的按键。
 *
 * 每条提示带三级文案（long / text，detail 用于 tooltip）；状态栏按实际
 * 可用宽度挑「能完整放下的最长一条」，让文字尽量占满又不溢出/被截断。
 */
import { normalizeCombo, splitCombos } from "./shortcuts";
import type { ShortcutConfig } from "../stores/configStore";
import { t } from "./i18n";

/** 当前会话的 shell 种类；"none" = 无会话（只显示 MyTerm 提示） */
export type ShellKind = "bash" | "zsh" | "powershell" | "cmd" | "fish" | "none";

/** 把 host 的 shell 字段 / hostId 后缀归一化为 ShellKind；未识别（如远端 SSH）按 bash 处理 */
export const normalizeShell = (raw: string): ShellKind => {
  const r = (raw || "").toLowerCase();
  if (/pwsh|powershell/.test(r)) return "powershell";
  if (r === "cmd") return "cmd";
  if (/gitbash|bash|wsl/.test(r)) return "bash";
  if (r === "zsh") return "zsh";
  if (r === "fish") return "fish";
  return "bash";
};

/**
 * 一条提示（存文案键，不存已翻译的字符串）：
 * 文案在渲染期由 `resolveTip()` 调 `t()` 取值，因此切换界面语言后会立即刷新。
 */
export interface StatusTip {
  /** 键帽文本，如 `Ctrl+A` / `Ctrl+B / Ctrl+F` / `!!` */
  keys: string;
  /** 精简说明的文案键（窄窗口降级用，也是 tooltip 的基础文案） */
  textKey: string;
  /** 展开后的完整说明的文案键：优先展示，按输入框宽度自适应 */
  longKey?: string;
  /**
   * 提供方：作为胶囊前导词显示，标明该键由谁提供。
   * - "MyTerm"：工具自身快捷键，胶囊内不显示前导词；
   * - 其余为具体 shell 名（Bash / Zsh / PowerShell / CMD），说明这是该 shell 的键位。
   */
  provider: string;
  /** 细分场景的文案键，放进 title 供悬停查看 */
  sceneKey: string;
  /** 完整说明 / 注意事项的文案键，放进 title */
  detailKey?: string;
  /** detailKey 的占位参数 */
  detailParams?: Record<string, string | number>;
}

/** 已经换成当前语言文案的提示（渲染与宽度测量都用它） */
export interface ResolvedStatusTip {
  keys: string;
  text: string;
  long?: string;
  provider: string;
  scene: string;
  detail?: string;
}

/** 把存键的提示解析成当前语言文案；在 computed / 模板里调用可随语言切换刷新 */
export const resolveTip = (tip: StatusTip): ResolvedStatusTip => ({
  keys: tip.keys,
  text: t(tip.textKey),
  long: tip.longKey ? t(tip.longKey) : undefined,
  provider: tip.provider,
  scene: t(tip.sceneKey),
  detail: tip.detailKey ? t(tip.detailKey, tip.detailParams) : undefined,
});

/** 提示文本里出现的所有组合键（用于与应用快捷键比对）；`!!`、`^old^new` 等返回空 */
const tipCombos = (keys: string): string[] =>
  (keys.match(/(?:Ctrl|Alt|Shift|Meta)\+[^\s/]+/g) ?? []).map((c) =>
    normalizeCombo(c).toLowerCase(),
  );

/** 应用当前占用的全部组合键（归一化、小写；空串 = 禁用，不计入） */
const occupiedCombos = (shortcuts: ShortcutConfig): Set<string> => {
  const set = new Set<string>();
  for (const value of Object.values(shortcuts)) {
    // 用 splitCombos 而非 split(",")：主键本身可能是逗号（如 openSettings 默认 "Alt+,"）
    for (const part of splitCombos(String(value))) {
      const combo = normalizeCombo(part.trim()).toLowerCase();
      if (combo) set.add(combo);
    }
  }
  return set;
};

/** Bash / Readline 提示（按用户整理的清单分组；long 尽量占满胶囊，text 为窄窗口降级） */
const BASH_SEEDS: Array<Omit<StatusTip, "provider">> = [
  // 光标移动
  { keys: "Ctrl+A", textKey: "tips.bash.lineStart.text", longKey: "tips.bash.lineStart.long", sceneKey: "tips.scene.cursorMove" },
  { keys: "Ctrl+E", textKey: "tips.bash.lineEnd.text", longKey: "tips.bash.lineEnd.long", sceneKey: "tips.scene.cursorMove" },
  { keys: "Ctrl+B / Ctrl+F", textKey: "tips.bash.charMove.text", longKey: "tips.bash.charMove.long", sceneKey: "tips.scene.cursorMove" },
  { keys: "Alt+B / Alt+F", textKey: "tips.bash.wordMove.text", longKey: "tips.bash.wordMove.long", sceneKey: "tips.scene.cursorMove" },
  { keys: "Ctrl+X Ctrl+X", textKey: "tips.bash.posJump.text", longKey: "tips.bash.posJump.long", sceneKey: "tips.scene.cursorMove" },
  // 删除 / 剪切 / 粘贴
  { keys: "Ctrl+U", textKey: "tips.bash.killToStart.text", longKey: "tips.bash.killToStart.long", sceneKey: "tips.scene.deletePaste", detailKey: "tips.bash.killToStart.detail" },
  { keys: "Ctrl+K", textKey: "tips.bash.killToEnd.text", longKey: "tips.bash.killToEnd.long", sceneKey: "tips.scene.deletePaste" },
  { keys: "Ctrl+W", textKey: "tips.bash.killWordBack.text", longKey: "tips.bash.killWordBack.long", sceneKey: "tips.scene.deletePaste", detailKey: "tips.bash.killWordBack.detail" },
  { keys: "Alt+D", textKey: "tips.bash.killWordForward.text", longKey: "tips.bash.killWordForward.long", sceneKey: "tips.scene.deletePaste" },
  { keys: "Ctrl+Y", textKey: "tips.bash.yank.text", longKey: "tips.bash.yank.long", sceneKey: "tips.scene.deletePaste" },
  { keys: "Ctrl+_ / Ctrl+X Ctrl+U", textKey: "tips.bash.undo.text", longKey: "tips.bash.undo.long", sceneKey: "tips.scene.deletePaste" },
  { keys: "Ctrl+T", textKey: "tips.bash.transposeChars.text", longKey: "tips.bash.transposeChars.long", sceneKey: "tips.scene.deletePaste" },
  { keys: "Alt+T", textKey: "tips.bash.transposeWords.text", longKey: "tips.bash.transposeWords.long", sceneKey: "tips.scene.deletePaste" },
  // 历史搜索与复用
  { keys: "Ctrl+R", textKey: "tips.bash.historySearchBack.text", longKey: "tips.bash.historySearchBack.long", sceneKey: "tips.scene.historySearch" },
  { keys: "Ctrl+S", textKey: "tips.bash.historySearchForward.text", longKey: "tips.bash.historySearchForward.long", sceneKey: "tips.scene.historySearch", detailKey: "tips.bash.historySearchForward.detail" },
  { keys: "Ctrl+G", textKey: "tips.bash.historySearchAbort.text", longKey: "tips.bash.historySearchAbort.long", sceneKey: "tips.scene.historySearch" },
  { keys: "Ctrl+P / Ctrl+N", textKey: "tips.bash.historyPrevNext.text", longKey: "tips.bash.historyPrevNext.long", sceneKey: "tips.scene.historySearch" },
  { keys: "Alt+. / Esc .", textKey: "tips.bash.lastArg.text", longKey: "tips.bash.lastArg.long", sceneKey: "tips.scene.historySearch" },
  { keys: "Ctrl+O", textKey: "tips.bash.historyRun.text", longKey: "tips.bash.historyRun.long", sceneKey: "tips.scene.historySearch" },
  // 历史扩展（输入即展开，不是行内编辑）
  { keys: "!!", textKey: "tips.bash.repeat.text", longKey: "tips.bash.repeat.long", sceneKey: "tips.scene.historyExpand", detailKey: "tips.bash.repeat.detail" },
  { keys: "!$", textKey: "tips.bash.lastArgBang.text", longKey: "tips.bash.lastArgBang.long", sceneKey: "tips.scene.historyExpand" },
  { keys: "!*", textKey: "tips.bash.allArgs.text", longKey: "tips.bash.allArgs.long", sceneKey: "tips.scene.historyExpand" },
  { keys: "!git", textKey: "tips.bash.prefixCommand.text", longKey: "tips.bash.prefixCommand.long", sceneKey: "tips.scene.historyExpand" },
  { keys: "!git:p", textKey: "tips.bash.printOnly.text", longKey: "tips.bash.printOnly.long", sceneKey: "tips.scene.historyExpand" },
  { keys: "^old^new", textKey: "tips.bash.substitute.text", longKey: "tips.bash.substitute.long", sceneKey: "tips.scene.historyExpand" },
  // 进程 / 终端控制
  { keys: "Ctrl+C", textKey: "tips.bash.interrupt.text", longKey: "tips.bash.interrupt.long", sceneKey: "tips.scene.process" },
  { keys: "Ctrl+Z", textKey: "tips.bash.suspend.text", longKey: "tips.bash.suspend.long", sceneKey: "tips.scene.process" },
  { keys: "Ctrl+D", textKey: "tips.bash.eof.text", longKey: "tips.bash.eof.long", sceneKey: "tips.scene.process" },
  { keys: "Ctrl+L", textKey: "tips.bash.clear.text", longKey: "tips.bash.clear.long", sceneKey: "tips.scene.process", detailKey: "tips.bash.clear.detail" },
  { keys: "Ctrl+S / Ctrl+Q", textKey: "tips.bash.flow.text", longKey: "tips.bash.flow.long", sceneKey: "tips.scene.process" },
  // 补全与杂项
  { keys: "Tab", textKey: "tips.bash.complete.text", longKey: "tips.bash.complete.long", sceneKey: "tips.scene.completionMisc" },
  { keys: "Alt+?", textKey: "tips.bash.listCandidates.text", longKey: "tips.bash.listCandidates.long", sceneKey: "tips.scene.completionMisc" },
  { keys: "Ctrl+V", textKey: "tips.bash.quote.text", longKey: "tips.bash.quote.long", sceneKey: "tips.scene.completionMisc" },
  { keys: "Ctrl+X Ctrl+E", textKey: "tips.bash.editor.text", longKey: "tips.bash.editor.long", sceneKey: "tips.scene.completionMisc" },
];

const BASH_TIPS: StatusTip[] = BASH_SEEDS.map((seed) => ({ ...seed, provider: "Bash" as const }));

/** Zsh（zsh line editor，zle）专属键位：zsh 默认 emacs 模式与 bash 兼容，这里只列行为不同的项 */
const ZSH_TIPS: StatusTip[] = [
  { keys: "Ctrl+U", textKey: "tips.zsh.killWholeLine.text", longKey: "tips.zsh.killWholeLine.long", provider: "Zsh", sceneKey: "tips.scene.deletePaste", detailKey: "tips.zsh.killWholeLine.detail" },
  { keys: "Alt+Q", textKey: "tips.zsh.pushLine.text", longKey: "tips.zsh.pushLine.long", provider: "Zsh", sceneKey: "tips.scene.edit", detailKey: "tips.zsh.pushLine.detail" },
  { keys: "Ctrl+X Ctrl+E", textKey: "tips.zsh.editorLine.text", longKey: "tips.zsh.editorLine.long", provider: "Zsh", sceneKey: "tips.scene.completionMisc", detailKey: "tips.zsh.editorLine.detail" },
  { keys: "Esc", textKey: "tips.zsh.viMode.text", longKey: "tips.zsh.viMode.long", provider: "Zsh", sceneKey: "tips.scene.edit", detailKey: "tips.zsh.viMode.detail" },
];

/** PowerShell（PSReadLine）专属键位：仅在 PowerShell 会话下出现，前导词标 PowerShell */
const POWERSHELL_TIPS: StatusTip[] = [
  { keys: "Tab / Ctrl+Space", textKey: "tips.pwsh.completion.text", longKey: "tips.pwsh.completion.long", provider: "PowerShell", sceneKey: "tips.scene.completion" },
  { keys: "F2", textKey: "tips.pwsh.copyPrev.text", longKey: "tips.pwsh.copyPrev.long", provider: "PowerShell", sceneKey: "tips.scene.history" },
  { keys: "F3", textKey: "tips.pwsh.rerun.text", longKey: "tips.pwsh.rerun.long", provider: "PowerShell", sceneKey: "tips.scene.history" },
  { keys: "F7", textKey: "tips.pwsh.list.text", longKey: "tips.pwsh.list.long", provider: "PowerShell", sceneKey: "tips.scene.history" },
  { keys: "F8", textKey: "tips.pwsh.cycle.text", longKey: "tips.pwsh.cycle.long", provider: "PowerShell", sceneKey: "tips.scene.history" },
  { keys: "Alt+F7", textKey: "tips.pwsh.clear.text", longKey: "tips.pwsh.clear.long", provider: "PowerShell", sceneKey: "tips.scene.history" },
];

/** CMD（DOSKEY / Windows 控制台）专属键位：仅在 CMD 会话下出现，前导词标 CMD */
const CMD_TIPS: StatusTip[] = [
  { keys: "F7", textKey: "tips.cmd.historyPopup.text", longKey: "tips.cmd.historyPopup.long", provider: "CMD", sceneKey: "tips.scene.history" },
  { keys: "F8", textKey: "tips.cmd.prefixCycle.text", longKey: "tips.cmd.prefixCycle.long", provider: "CMD", sceneKey: "tips.scene.history" },
  { keys: "F3", textKey: "tips.cmd.rerun.text", longKey: "tips.cmd.rerun.long", provider: "CMD", sceneKey: "tips.scene.history" },
  { keys: "F2", textKey: "tips.cmd.copyToChar.text", longKey: "tips.cmd.copyToChar.long", provider: "CMD", sceneKey: "tips.scene.history" },
  { keys: "F1", textKey: "tips.cmd.replay.text", longKey: "tips.cmd.replay.long", provider: "CMD", sceneKey: "tips.scene.history" },
  { keys: "Esc", textKey: "tips.cmd.clearLine.text", longKey: "tips.cmd.clearLine.long", provider: "CMD", sceneKey: "tips.scene.edit" },
  { keys: "Alt+F7", textKey: "tips.cmd.clearHistory.text", longKey: "tips.cmd.clearHistory.long", provider: "CMD", sceneKey: "tips.scene.history" },
];

/** 所有 shell 提示集合，按 provider 与当前会话 shell 匹配后进入提示池 */
const ALL_SHELL_TIPS: StatusTip[] = [
  ...BASH_TIPS,
  ...ZSH_TIPS,
  ...POWERSHELL_TIPS,
  ...CMD_TIPS,
];

/** MyTerm 快捷键：键名 / 精简说明文案键 / 展开说明文案键 */
export const APP_TIP_LABELS: ReadonlyArray<[keyof ShortcutConfig, string, string]> = [
  ["commandPalette", "tips.app.commandPalette.text", "tips.app.commandPalette.long"],
  ["search", "tips.app.search.text", "tips.app.search.long"],
  ["newTerminal", "tips.app.newTerminal.text", "tips.app.newTerminal.long"],
  ["copy", "tips.app.copy.text", "tips.app.copy.long"],
  ["paste", "tips.app.paste.text", "tips.app.paste.long"],
  ["clearScreen", "tips.app.clearScreen.text", "tips.app.clearScreen.long"],
  ["closeTab", "tips.app.closeTab.text", "tips.app.closeTab.long"],
  ["nextMainTab", "tips.app.nextMainTab.text", "tips.app.nextMainTab.long"],
  ["prevMainTab", "tips.app.prevMainTab.text", "tips.app.prevMainTab.long"],
  ["nextTab", "tips.app.nextTab.text", "tips.app.nextTab.long"],
  ["prevTab", "tips.app.prevTab.text", "tips.app.prevTab.long"],
  ["selectAll", "tips.app.selectAll.text", "tips.app.selectAll.long"],
  ["openSettings", "tips.app.openSettings.text", "tips.app.openSettings.long"],
];

/** 单个组合归一化并美化显示：组合内的键逗号 "Comma" 还原为 ","，与用户直觉一致 */
const displayCombo = (c: string): string =>
  normalizeCombo(c).replace(/\bComma\b/g, ",");

/** 从配置生成 MyTerm 提示：多组合只展示首个，其余放 detail；禁用（空串）跳过 */
const buildAppTips = (shortcuts: ShortcutConfig): StatusTip[] => {
  const tips: StatusTip[] = [];
  for (const [key, textKey, longKey] of APP_TIP_LABELS) {
    const raw = shortcuts[key] ?? "";
    const parts = splitCombos(raw);
    const first = displayCombo(parts[0] ?? "");
    if (!first) continue;
    const others = parts.slice(1).map(displayCombo).filter(Boolean);
    tips.push({
      keys: first,
      textKey,
      longKey,
      provider: "MyTerm",
      sceneKey: "tips.app.scene",
      detailKey: others.length ? "tips.app.alsoAvailable" : undefined,
      detailParams: others.length ? { list: others.join(" / ") } : undefined,
    });
  }
  return tips;
};

/** ShellKind → 胶囊前导词（空串表示不显示 shell 提示，仅 MyTerm） */
const providerOf = (kind: ShellKind): string => {
  switch (kind) {
    case "powershell": return "PowerShell";
    case "cmd": return "CMD";
    case "zsh": return "Zsh";
    case "bash": return "Bash";
    default: return "";
  }
};

/**
 * 生成当前提示池：始终含 MyTerm 快捷键；shell 提示按当前会话的 shell 种类
 * 只保留对应 provider 的条目（bash 会话只看 Bash 提示、PowerShell 会话只看
 * PowerShell 提示……），避免把某 shell 的键位用在错误的环境上；无会话时只显示 MyTerm。
 * 与应用快捷键冲突的组合（被 MyTerm 拦截、送不到 shell）会被动态过滤。
 */
export const buildStatusTips = (
  shortcuts: ShortcutConfig,
  shellKind: ShellKind,
): StatusTip[] => {
  const appTips = buildAppTips(shortcuts);
  const want = providerOf(shellKind);
  if (!want) return appTips;
  const occupied = occupiedCombos(shortcuts);
  const shellTips = ALL_SHELL_TIPS.filter(
    (tip) =>
      tip.provider === want &&
      tipCombos(tip.keys).every((combo) => !occupied.has(combo)),
  );
  return [...shellTips, ...appTips];
};

/** 文案候选按长度降序：命令中心挑「能完整放下的最长一条」，最短的 text 兜底 */
export const tipTextCandidates = (tip: ResolvedStatusTip): string[] => {
  const out: string[] = [];
  if (tip.long) out.push(tip.long);
  if (tip.detail) out.push(t("tips.textWithDetail", { text: tip.text, detail: tip.detail }));
  out.push(tip.text);
  return out.filter((s, i) => !!s && out.indexOf(s) === i);
};

/**
 * 提示出现权重：Bash / Zsh 行编辑键位与 MyTerm 自定义快捷键为主（用户日常高频）；
 * PowerShell / CMD 的专属键位弱化、降低出现频率。权重只在「当前会话的提示池」内起作用，
 * 不会把 bash 键位误显示到 PowerShell 会话里（避免给出错误提示）。
 */
export const tipWeight = (tip: { provider: string }): number => {
  if (tip.provider === "MyTerm") return 3;
  if (tip.provider === "Bash" || tip.provider === "Zsh") return 2;
  return 1; // PowerShell / CMD
};

/** 次要提示（PowerShell / CMD）：UI 上进一步弱化显示 */
export const isSecondaryTip = (tip: { provider: string }): boolean =>
  tip.provider === "PowerShell" || tip.provider === "CMD";

/**
 * 按权重构造播放队列：权重高的提示一轮内出现多次，播完再重建，兼顾分散与频次。
 * 例：bash 会话中 bash×2、MyTerm×3；PowerShell 会话中 MyTerm×3、PowerShell×1，
 * 从而使 cmd / powershell 键位明显少于 bash 与工具自定义提示。
 * 洗牌后做一次相邻去重，避免同一条连续出现；全程只处理引用，不复制大对象。
 */
export const buildTipQueue = (items: StatusTip[]): StatusTip[] => {
  const weighted: StatusTip[] = [];
  for (const tip of items) {
    const n = tipWeight(tip);
    for (let i = 0; i < n; i++) weighted.push(tip);
  }
  // Fisher–Yates 洗牌
  for (let i = weighted.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    const tmp = weighted[i]!;
    weighted[i] = weighted[j]!;
    weighted[j] = tmp;
  }
  // 相邻去重：若与上一条同引用，向后找第一条不同的交换，避免同一提示连着播
  for (let i = 1; i < weighted.length; i++) {
    if (weighted[i] === weighted[i - 1]) {
      let k = i + 1;
      while (k < weighted.length && weighted[k] === weighted[i - 1]) k++;
      if (k < weighted.length) {
        const tmp = weighted[i]!;
        weighted[i] = weighted[k]!;
        weighted[k] = tmp;
      }
    }
  }
  return weighted;
};
