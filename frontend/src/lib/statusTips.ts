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

export interface StatusTip {
  /** 键帽文本，如 `Ctrl+A` / `Ctrl+B / Ctrl+F` / `!!` */
  keys: string;
  /** 精简说明（窄窗口降级用，也是 tooltip 的基础文案） */
  text: string;
  /** 展开后的完整说明：优先展示，按输入框宽度自适应 */
  long?: string;
  /**
   * 提供方：作为胶囊前导词显示，标明该键由谁提供。
   * - "MyTerm"：工具自身快捷键，胶囊内不显示前导词；
   * - 其余为具体 shell 名（Bash / Zsh / PowerShell / CMD），说明这是该 shell 的键位。
   */
  provider: string;
  /** 细分场景，放进 title 供悬停查看 */
  scene: string;
  /** 完整说明 / 注意事项，放进 title */
  detail?: string;
}

/** 提示文本里出现的所有组合键（用于与应用快捷键比对）；`!!`、`^old^new` 等返回空 */
const tipCombos = (keys: string): string[] =>
  (keys.match(/(?:Ctrl|Alt|Shift|Meta)\+[^\s/]+/g) ?? []).map((c) =>
    normalizeCombo(c).toLowerCase(),
  );

/** 应用当前占用的全部组合键（归一化、小写；空串 = 禁用，不计入） */
const occupiedCombos = (shortcuts: ShortcutConfig): Set<string> => {
  const set = new Set<string>();
  for (const value of Object.values(shortcuts)) {
    for (const part of String(value).split(",")) {
      const combo = normalizeCombo(part.trim()).toLowerCase();
      if (combo) set.add(combo);
    }
  }
  return set;
};

/** Bash / Readline 提示（按用户整理的清单分组；long 尽量占满胶囊，text 为窄窗口降级） */
const BASH_SEEDS: Array<Omit<StatusTip, "provider">> = [
  // 光标移动
  { keys: "Ctrl+A", text: "移到行首", long: "移到行首，已输入的命令不会丢，方便改开头", scene: "光标移动" },
  { keys: "Ctrl+E", text: "移到行尾", long: "移到行尾，接着往后补参数或重定向最顺手", scene: "光标移动" },
  { keys: "Ctrl+B / Ctrl+F", text: "左 / 右移一字符（同方向键）", long: "左右逐字符移动，等同方向键，不必抬手去够", scene: "光标移动" },
  { keys: "Alt+B / Alt+F", text: "左 / 右移一单词", long: "按单词左右跳，改长路径和长参数时省事", scene: "光标移动" },
  { keys: "Ctrl+X Ctrl+X", text: "在行首与当前光标位置间跳转", long: "在行首与当前光标位置之间来回跳转", scene: "光标移动" },
  // 删除 / 剪切 / 粘贴
  { keys: "Ctrl+U", text: "删光标到行首", long: "删到行首，Bash 如此；Zsh 默认删整行", scene: "删除与粘贴", detail: "Bash 删到行首；Zsh 默认删整行" },
  { keys: "Ctrl+K", text: "删光标到行尾", long: "删到行尾，删掉的内容可用 Ctrl+Y 粘回", scene: "删除与粘贴" },
  { keys: "Ctrl+W", text: "删光标前一词", long: "删光标前一个单词，注意 MyTerm 默认用它关标签", scene: "删除与粘贴", detail: "MyTerm 默认把 Ctrl+W 用作关闭标签，未被占用时才生效" },
  { keys: "Alt+D", text: "删光标后一词", long: "删光标后一个单词，配合 Alt+B 改词很快", scene: "删除与粘贴" },
  { keys: "Ctrl+Y", text: "粘贴最近删除的内容（yank）", long: "粘贴最近一次删除的内容，也就是 yank", scene: "删除与粘贴" },
  { keys: "Ctrl+_ / Ctrl+X Ctrl+U", text: "撤销上一次编辑", long: "撤销上一次行编辑，改错了可以退回来", scene: "删除与粘贴" },
  { keys: "Ctrl+T", text: "交换光标前两个字符", long: "交换光标前两个字符，修打字颠倒很方便", scene: "删除与粘贴" },
  { keys: "Alt+T", text: "交换光标前两个单词", long: "交换光标前两个单词，调整参数顺序用得上", scene: "删除与粘贴" },
  // 历史搜索与复用
  { keys: "Ctrl+R", text: "反向增量搜索历史（再按继续往前）", long: "反向增量搜索历史，再按一次继续往前找", scene: "历史搜索" },
  { keys: "Ctrl+S", text: "正向搜索历史", long: "正向搜索历史，需先 stty -ixon 关掉流控", scene: "历史搜索", detail: "需先 stty -ixon 关掉流控，否则会冻屏" },
  { keys: "Ctrl+G", text: "退出搜索，恢复原行", long: "退出历史搜索，恢复原本正在输入的那一行", scene: "历史搜索" },
  { keys: "Ctrl+P / Ctrl+N", text: "上一条 / 下一条历史（同上下方向键）", long: "翻上一条 / 下一条历史，效果同上下方向键", scene: "历史搜索" },
  { keys: "Alt+. / Esc .", text: "插入上条命令最后一个参数（可重复按取更老的）", long: "插入上条命令最后一个参数，重复按取更老的", scene: "历史搜索" },
  { keys: "Ctrl+O", text: "执行当前历史项并调出下一条", long: "执行当前历史项，并自动调出下一条历史", scene: "历史搜索" },
  // 历史扩展（输入即展开，不是行内编辑）
  { keys: "!!", text: "上一条完整命令（sudo !!）", long: "重复上一条完整命令，经典 sudo !! 就这么来", scene: "历史扩展", detail: "输入即展开，不是行内编辑" },
  { keys: "!$", text: "上条命令最后一个参数", long: "取上条命令的最后一个参数，接在新命令后面", scene: "历史扩展" },
  { keys: "!*", text: "上条命令全部参数", long: "取上条命令的全部参数，不包含命令名本身", scene: "历史扩展" },
  { keys: "!git", text: "最近一条以 git 开头的命令", long: "执行最近一条以 git 开头的命令，输入即展开", scene: "历史扩展" },
  { keys: "!git:p", text: "只打印不执行", long: "只打印匹配到的历史命令而不执行，先确认再跑", scene: "历史扩展" },
  { keys: "^old^new", text: "把上条命令里的 old 换成 new 再跑", long: "把上条命令里的 old 换成 new 再执行一次", scene: "历史扩展" },
  // 进程 / 终端控制
  { keys: "Ctrl+C", text: "中断前台进程（SIGINT）", long: "给前台进程发 SIGINT 中断，当前输入行会保留", scene: "进程与终端" },
  { keys: "Ctrl+Z", text: "挂起前台进程，fg / bg 恢复或后台跑", long: "挂起前台进程，用 fg 回前台或 bg 放后台跑", scene: "进程与终端" },
  { keys: "Ctrl+D", text: "删除光标下字符；空行时退出 shell（EOF）", long: "删除光标下字符；空行时是 EOF，会退出 shell", scene: "进程与终端" },
  { keys: "Ctrl+L", text: "清屏（保留当前输入行）", long: "清屏并保留当前输入行，MyTerm 会连带清历史", scene: "进程与终端", detail: "MyTerm 默认把 Ctrl+L 用作清屏，并会清空回滚历史" },
  { keys: "Ctrl+S / Ctrl+Q", text: "暂停 / 恢复终端输出（XON/XOFF）", long: "暂停 / 恢复终端输出，也就是 XON/XOFF 流控", scene: "进程与终端" },
  // 补全与杂项
  { keys: "Tab", text: "补全；双击列出候选", long: "补全命令或路径，连按两次可列出所有候选", scene: "补全与杂项" },
  { keys: "Alt+?", text: "列出补全候选", long: "列出当前可用的补全候选，不用反复试 Tab", scene: "补全与杂项" },
  { keys: "Ctrl+V", text: "原样输入下一个特殊键（如真的 Tab、回车）", long: "原样输入下一个特殊键，比如真的 Tab 或回车", scene: "补全与杂项" },
  { keys: "Ctrl+X Ctrl+E", text: "用 $EDITOR 编辑当前命令", long: "用 $EDITOR 打开编辑器写命令，长命令很好用", scene: "补全与杂项" },
];

const BASH_TIPS: StatusTip[] = BASH_SEEDS.map((t) => ({ ...t, provider: "Bash" as const }));

/** Zsh（zsh line editor，zle）专属键位：zsh 默认 emacs 模式与 bash 兼容，这里只列行为不同的项 */
const ZSH_TIPS: StatusTip[] = [
  { keys: "Ctrl+U", text: "删整行（zsh 默认）", long: "zsh 里 Ctrl+U 删整行，而 bash 只删到行首，两个 shell 行为不同", provider: "Zsh", scene: "删除与粘贴", detail: "bash 中 Ctrl+U 只删到行首；zsh 默认删整行" },
  { keys: "Alt+Q", text: "暂存当前行", long: "把正在输入的行压栈，先去跑别的命令，结束再弹回来继续写", provider: "Zsh", scene: "编辑", detail: "zsh 特有，bash 无此绑定" },
  { keys: "Ctrl+X Ctrl+E", text: "用编辑器写命令", long: "zsh 用 fc 调出 $EDITOR 写长命令，比一行敲省事", provider: "Zsh", scene: "补全与杂项", detail: "bash 同概念但直接走 $EDITOR" },
  { keys: "Esc", text: "进入 vi 命令模式", long: "若开了 vi keymap，Esc 后可用 h/j/k/l 移动与修改", provider: "Zsh", scene: "编辑", detail: "需 bindkey -v 开启 vi 模式" },
];

/** PowerShell（PSReadLine）专属键位：仅在 PowerShell 会话下出现，前导词标 PowerShell */
const POWERSHELL_TIPS: StatusTip[] = [
  { keys: "Tab / Ctrl+Space", text: "补全菜单", long: "补全弹出候选菜单，PSReadLine 默认窗口式，连按展开更多", provider: "PowerShell", scene: "补全" },
  { keys: "F2", text: "复制上条命令到光标", long: "把上一条命令复制到当前光标处，方便改几个字再跑", provider: "PowerShell", scene: "历史" },
  { keys: "F3", text: "重跑上一条命令", long: "直接再执行一次上一条命令，不用翻历史", provider: "PowerShell", scene: "历史" },
  { keys: "F7", text: "打开命令历史列表", long: "弹出可视化历史列表，方向键选一条回车就执行", provider: "PowerShell", scene: "历史" },
  { keys: "F8", text: "历史循环补全", long: "按已输入的前缀在历史里循环找匹配命令", provider: "PowerShell", scene: "历史" },
  { keys: "Alt+F7", text: "清空命令历史", long: "清掉当前会话的命令历史（只清内存，不影响磁盘）", provider: "PowerShell", scene: "历史" },
];

/** CMD（DOSKEY / Windows 控制台）专属键位：仅在 CMD 会话下出现，前导词标 CMD */
const CMD_TIPS: StatusTip[] = [
  { keys: "F7", text: "命令历史弹窗", long: "弹出历史列表，上下键选一条回车执行，由 DOSKEY 提供", provider: "CMD", scene: "历史" },
  { keys: "F8", text: "前缀历史补全", long: "按已输入的内容在历史里循环找匹配命令", provider: "CMD", scene: "历史" },
  { keys: "F3", text: "重跑上一条命令", long: "把上一条命令原样再执行一次", provider: "CMD", scene: "历史" },
  { keys: "F2", text: "复制到指定字符", long: "把上一条命令复制到输入某个字符为止，再接着改", provider: "CMD", scene: "历史" },
  { keys: "F1", text: "逐字符回放上条", long: "一个字符一个字符地回放上一条命令，方便局部修改", provider: "CMD", scene: "历史" },
  { keys: "Esc", text: "清空当前行", long: "丢弃当前还没执行的这一行输入", provider: "CMD", scene: "编辑" },
  { keys: "Alt+F7", text: "清空命令历史", long: "清空 DOSKEY 历史记录", provider: "CMD", scene: "历史" },
];

/** 所有 shell 提示集合，按 provider 与当前会话 shell 匹配后进入提示池 */
const ALL_SHELL_TIPS: StatusTip[] = [
  ...BASH_TIPS,
  ...ZSH_TIPS,
  ...POWERSHELL_TIPS,
  ...CMD_TIPS,
];

/** MyTerm 快捷键：键名 / 精简说明 / 展开说明 */
export const APP_TIP_LABELS: ReadonlyArray<[keyof ShortcutConfig, string, string]> = [
  ["commandPalette", "呼出命令中心", "呼出命令中心（搜索命令 / 主机 / 会话 / 历史），快捷键可在设置里改"],
  ["search", "搜索终端内容", "打开搜索面板，查找终端里的输出内容"],
  ["newTerminal", "新建终端", "新建一个终端标签，按默认 shell 启动"],
  ["copy", "复制终端选区", "复制终端里选中的文本，不改剪贴板格式"],
  ["paste", "粘贴到终端", "把剪贴板内容粘贴到当前活动终端"],
  ["clearScreen", "清屏（清空回滚历史）", "清屏并清空回滚历史，不只是重绘视口"],
  ["closeTab", "关闭当前标签", "关闭当前终端标签，其它标签不受影响"],
  ["nextTab", "切换到下一个标签", "切换到下一个终端标签，分屏时也适用"],
  ["prevTab", "切换到上一个标签", "切换到上一个终端标签，分屏时也适用"],
  ["selectAll", "全选终端内容", "全选当前终端里的可见文本内容"],
  ["openSettings", "打开设置", "打开设置页，可改主题、快捷键与终端选项"],
];

/** 单个组合归一化并美化显示：组合内的键逗号 "Comma" 还原为 ","，与用户直觉一致 */
const displayCombo = (c: string): string =>
  normalizeCombo(c).replace(/\bComma\b/g, ",");

/** 从配置生成 MyTerm 提示：多组合只展示首个，其余放 detail；禁用（空串）跳过 */
const buildAppTips = (shortcuts: ShortcutConfig): StatusTip[] => {
  const tips: StatusTip[] = [];
  for (const [key, label, long] of APP_TIP_LABELS) {
    const raw = shortcuts[key] ?? "";
    const parts = splitCombos(raw);
    const first = displayCombo(parts[0] ?? "");
    if (!first) continue;
    const others = parts.slice(1).map(displayCombo).filter(Boolean);
    tips.push({
      keys: first,
      text: label,
      long,
      provider: "MyTerm",
      scene: "MyTerm 快捷键",
      detail: others.length ? `也可用：${others.join(" / ")}` : undefined,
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
    (t) =>
      t.provider === want &&
      tipCombos(t.keys).every((combo) => !occupied.has(combo)),
  );
  return [...shellTips, ...appTips];
};

/** 文案候选按长度降序：命令中心挑「能完整放下的最长一条」，最短的 text 兜底 */
export const tipTextCandidates = (t: StatusTip): string[] => {
  const out: string[] = [];
  if (t.long) out.push(t.long);
  if (t.detail) out.push(`${t.text}，${t.detail}`);
  out.push(t.text);
  return out.filter((s, i) => !!s && out.indexOf(s) === i);
};

/**
 * 提示出现权重：Bash / Zsh 行编辑键位与 MyTerm 自定义快捷键为主（用户日常高频）；
 * PowerShell / CMD 的专属键位弱化、降低出现频率。权重只在「当前会话的提示池」内起作用，
 * 不会把 bash 键位误显示到 PowerShell 会话里（避免给出错误提示）。
 */
export const tipWeight = (t: StatusTip): number => {
  if (t.provider === "MyTerm") return 3;
  if (t.provider === "Bash" || t.provider === "Zsh") return 2;
  return 1; // PowerShell / CMD
};

/** 次要提示（PowerShell / CMD）：UI 上进一步弱化显示 */
export const isSecondaryTip = (t: StatusTip): boolean =>
  t.provider === "PowerShell" || t.provider === "CMD";

/**
 * 按权重构造播放队列：权重高的提示一轮内出现多次，播完再重建，兼顾分散与频次。
 * 例：bash 会话中 bash×2、MyTerm×3；PowerShell 会话中 MyTerm×3、PowerShell×1，
 * 从而使 cmd / powershell 键位明显少于 bash 与工具自定义提示。
 * 洗牌后做一次相邻去重，避免同一条连续出现；全程只处理引用，不复制大对象。
 */
export const buildTipQueue = (items: StatusTip[]): StatusTip[] => {
  const weighted: StatusTip[] = [];
  for (const t of items) {
    const n = tipWeight(t);
    for (let i = 0; i < n; i++) weighted.push(t);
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
