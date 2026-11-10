/**
 * statusTips.ts —— 底部状态栏「快捷键弱提示」的数据源
 *
 * 两类提示：
 * - Bash / Readline 的行编辑、历史扩展、进程控制、补全（仅在 bash 类会话下出现）；
 * - MyTerm 自身快捷键，实时取自 `configStore.config.shortcuts`，用户改键后提示跟着变。
 *
 * 准确性约定：应用已占用的组合键（默认如 Ctrl+W 关闭标签、Ctrl+L 清屏）会被
 * 动态过滤，避免状态栏提示了一个实际被 MyTerm 拦截、根本送不到 shell 的按键。
 */
import { normalizeCombo } from "./shortcuts";
import type { ShortcutConfig } from "./stores/configStore";

export interface StatusTip {
  /** 键帽文本，如 `Ctrl+A` / `Ctrl+B / Ctrl+F` / `!!` */
  keys: string;
  /** 一行内可显示完的精简说明 */
  text: string;
  /** 来源标签，状态栏以弱色前缀显示，避免 Bash 与 MyTerm 快捷键混淆 */
  source: "Bash" | "MyTerm";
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

/** Bash / Readline 提示（按用户整理的清单分组；text 精简，细节放 detail） */
const BASH_SEEDS: Array<Omit<StatusTip, "source">> = [
  // 光标移动
  { keys: "Ctrl+A", text: "移到行首", scene: "光标移动" },
  { keys: "Ctrl+E", text: "移到行尾", scene: "光标移动" },
  { keys: "Ctrl+B / Ctrl+F", text: "左 / 右移一字符（同方向键）", scene: "光标移动" },
  { keys: "Alt+B / Alt+F", text: "左 / 右移一单词", scene: "光标移动" },
  { keys: "Ctrl+X Ctrl+X", text: "在行首与当前光标位置间跳转", scene: "光标移动" },
  // 删除 / 剪切 / 粘贴
  { keys: "Ctrl+U", text: "删光标到行首", scene: "删除与粘贴", detail: "Bash 删到行首；Zsh 默认删整行" },
  { keys: "Ctrl+K", text: "删光标到行尾", scene: "删除与粘贴" },
  { keys: "Ctrl+W", text: "删光标前一词", scene: "删除与粘贴", detail: "MyTerm 默认把 Ctrl+W 用作关闭标签，未被占用时才生效" },
  { keys: "Alt+D", text: "删光标后一词", scene: "删除与粘贴" },
  { keys: "Ctrl+Y", text: "粘贴最近删除的内容（yank）", scene: "删除与粘贴" },
  { keys: "Ctrl+_ / Ctrl+X Ctrl+U", text: "撤销上一次编辑", scene: "删除与粘贴" },
  { keys: "Ctrl+T", text: "交换光标前两个字符", scene: "删除与粘贴" },
  { keys: "Alt+T", text: "交换光标前两个单词", scene: "删除与粘贴" },
  // 历史搜索与复用
  { keys: "Ctrl+R", text: "反向增量搜索历史（再按继续往前）", scene: "历史搜索" },
  { keys: "Ctrl+S", text: "正向搜索历史", scene: "历史搜索", detail: "需先 stty -ixon 关掉流控，否则会冻屏" },
  { keys: "Ctrl+G", text: "退出搜索，恢复原行", scene: "历史搜索" },
  { keys: "Ctrl+P / Ctrl+N", text: "上一条 / 下一条历史（同上下方向键）", scene: "历史搜索" },
  { keys: "Alt+. / Esc .", text: "插入上条命令最后一个参数（可重复按取更老的）", scene: "历史搜索" },
  { keys: "Ctrl+O", text: "执行当前历史项并调出下一条", scene: "历史搜索" },
  // 历史扩展（输入即展开，不是行内编辑）
  { keys: "!!", text: "上一条完整命令（sudo !!）", scene: "历史扩展", detail: "输入即展开，不是行内编辑" },
  { keys: "!$", text: "上条命令最后一个参数", scene: "历史扩展" },
  { keys: "!*", text: "上条命令全部参数", scene: "历史扩展" },
  { keys: "!git", text: "最近一条以 git 开头的命令", scene: "历史扩展" },
  { keys: "!git:p", text: "只打印不执行", scene: "历史扩展" },
  { keys: "^old^new", text: "把上条命令里的 old 换成 new 再跑", scene: "历史扩展" },
  // 进程 / 终端控制
  { keys: "Ctrl+C", text: "中断前台进程（SIGINT）", scene: "进程与终端" },
  { keys: "Ctrl+Z", text: "挂起前台进程，fg / bg 恢复或后台跑", scene: "进程与终端" },
  { keys: "Ctrl+D", text: "删除光标下字符；空行时退出 shell（EOF）", scene: "进程与终端" },
  { keys: "Ctrl+L", text: "清屏（保留当前输入行）", scene: "进程与终端", detail: "MyTerm 默认把 Ctrl+L 用作清屏，并会清空回滚历史" },
  { keys: "Ctrl+S / Ctrl+Q", text: "暂停 / 恢复终端输出（XON/XOFF）", scene: "进程与终端" },
  // 补全与杂项
  { keys: "Tab", text: "补全；双击列出候选", scene: "补全与杂项" },
  { keys: "Alt+?", text: "列出补全候选", scene: "补全与杂项" },
  { keys: "Ctrl+V", text: "原样输入下一个特殊键（如真的 Tab、回车）", scene: "补全与杂项" },
  { keys: "Ctrl+X Ctrl+E", text: "用 $EDITOR 编辑当前命令", scene: "补全与杂项" },
];

const BASH_TIPS: StatusTip[] = BASH_SEEDS.map((t) => ({ ...t, source: "Bash" as const }));

/** MyTerm 快捷键的中文说明（与设置页一致，补齐未列在设置页的 5 项） */
export const APP_TIP_LABELS: ReadonlyArray<[keyof ShortcutConfig, string]> = [
  ["commandPalette", "呼出命令面板"],
  ["search", "搜索终端内容"],
  ["newTerminal", "新建终端"],
  ["copy", "复制终端选区"],
  ["paste", "粘贴到终端"],
  ["clearScreen", "清屏（清空回滚历史）"],
  ["closeTab", "关闭当前标签"],
  ["nextTab", "切换到下一个标签"],
  ["prevTab", "切换到上一个标签"],
  ["selectAll", "全选终端内容"],
  ["openSettings", "打开设置"],
];

/** 从配置生成 MyTerm 提示：多组合只展示首个，其余放 detail；禁用（空串）跳过 */
const buildAppTips = (shortcuts: ShortcutConfig): StatusTip[] => {
  const tips: StatusTip[] = [];
  for (const [key, label] of APP_TIP_LABELS) {
    const raw = shortcuts[key] ?? "";
    const first = normalizeCombo((raw.split(",")[0] ?? "").trim());
    if (!first) continue;
    const others = raw
      .split(",")
      .slice(1)
      .map((s) => normalizeCombo(s.trim()))
      .filter(Boolean);
    tips.push({
      keys: first,
      text: label,
      source: "MyTerm",
      scene: "MyTerm 快捷键",
      detail: others.length ? `也可用：${others.join(" / ")}` : undefined,
    });
  }
  return tips;
};

/**
 * 生成当前提示池。`bashFriendly=false`（CMD / PowerShell / 尚未打开终端）时
 * 只显示 MyTerm 快捷键，避免把 readline 提示用在非 bash 会话上。
 */
export const buildStatusTips = (
  shortcuts: ShortcutConfig,
  bashFriendly: boolean,
): StatusTip[] => {
  const appTips = buildAppTips(shortcuts);
  if (!bashFriendly) return appTips;
  const occupied = occupiedCombos(shortcuts);
  const bashTips = BASH_TIPS.filter((t) =>
    tipCombos(t.keys).every((combo) => !occupied.has(combo)),
  );
  return [...bashTips, ...appTips];
};

/** Fisher–Yates 洗牌：一轮内每条恰好出现一次，播完再洗，避免随机导致连续重复或长期漏看 */
export const shuffleTips = (items: StatusTip[]): StatusTip[] => {
  const out = items.slice();
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    const tmp = out[i]!;
    out[i] = out[j]!;
    out[j] = tmp;
  }
  return out;
};
