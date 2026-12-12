/**
 * shortcuts.ts —— 键盘组合键归一化与匹配（App / TitleBar 等共用）
 *
 * 统一格式：`Ctrl+Shift+P`（修饰键按 Ctrl/Alt/Shift/Meta 顺序，主键用可读名）。
 * 配置里允许大小写、空格随意书写，比较前统一归一化，避免用户手写不一致导致快捷键失效。
 */

/** 主键名归一化：字母转大写，空格/方向键等转可读名 */
const KEY_NAMES: Record<string, string> = {
  " ": "Space",
  Escape: "Esc",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  PageUp: "PageUp",
  PageDown: "PageDown",
  // 常见简写：用户手写 Ctrl+PgDn / Ctrl+PgUp 时也能命中（事件侧归一化为 PageDown/PageUp）
  PgDn: "PageDown",
  PgUp: "PageUp",
  ",": "Comma",
};

/** 单个键名归一化（用于主键） */
const normalizeKey = (key: string): string => {
  if (KEY_NAMES[key]) return KEY_NAMES[key];
  return key.length === 1 ? key.toUpperCase() : key;
};

/** 把任意书写的组合键字符串归一化（"ctrl + shift + p" → "Ctrl+Shift+P"） */
export const normalizeCombo = (combo: string): string => {
  const parts = combo
    .split("+")
    .map((p) => p.trim())
    .filter(Boolean);
  if (!parts.length) return "";
  const mods: string[] = [];
  let key = "";
  for (const p of parts) {
    const low = p.toLowerCase();
    if (low === "ctrl" || low === "control") mods.push("Ctrl");
    else if (low === "alt") mods.push("Alt");
    else if (low === "shift") mods.push("Shift");
    else if (low === "meta" || low === "win" || low === "cmd") mods.push("Meta");
    else key = normalizeKey(p);
  }
  // 修饰键固定顺序，保证 "Shift+Ctrl+P" 与 "Ctrl+Shift+P" 等价
  const ordered = ["Ctrl", "Alt", "Shift", "Meta"].filter((m) => mods.includes(m));
  return [...ordered, key].filter(Boolean).join("+");
};

/** 键盘事件 → 归一化组合键（忽略纯修饰键按下） */
export const eventCombo = (e: KeyboardEvent): string => {
  const key = normalizeKey(e.key);
  if (["Ctrl", "Alt", "Shift", "Meta"].includes(key)) return "";
  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Meta");
  return [...mods, key].join("+");
};

/** 拆成单个组合数组；先把「组合内的键逗号」（如 "Ctrl+,"）临时改写为 "+Comma"，
 *  避免被当成多组合之间的分隔逗号（如 "Ctrl+Shift+T,Alt+N"）误切。 */
export const splitCombos = (combo: string): string[] =>
  combo.replace(/\+,/g, "+Comma").split(",");

/** 判断事件是否命中配置中的组合键（支持逗号分隔多个，任一命中即返回 true；配置为空表示禁用） */
export const comboMatches = (e: KeyboardEvent, combo: string): boolean => {
  if (!combo) return false;
  const want = eventCombo(e);
  if (!want) return false;
  return splitCombos(combo)
    .map((s) => normalizeCombo(s.trim()))
    .some((c) => c !== "" && c === want);
};

/**
 * 输入类元素上不触发全局快捷键；终端 IME 承载层（.term-ime）例外：
 * 终端聚焦时快捷键仍需可用（该 textarea 只是隐藏的键盘入口，不是用户输入框）。
 * 捕获阶段监听（App.vue / CommandCenter.vue）必须调用它，否则标题栏命令中心的
 * 输入框里按 Ctrl+B / Ctrl+Shift+F 会被全局快捷键抢走。
 */
export const isTypingTarget = (target: EventTarget | null): boolean => {
  const el = target as HTMLElement | null;
  if (!el) return false;
  if (el.classList?.contains("term-ime")) return false;
  return (
    el.tagName === "INPUT" ||
    el.tagName === "SELECT" ||
    el.tagName === "TEXTAREA" ||
    el.isContentEditable === true
  );
};
