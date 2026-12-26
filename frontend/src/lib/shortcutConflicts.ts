/**
 * shortcutConflicts.ts —— 快捷键冲突检测（设置页行内标记 + 启动气泡共用）
 *
 * 检测范围：
 * - 同一组合键被两个及以上动作占用时，全局 keydown 只会命中先匹配的那个，后面的永远不生效；
 * - 可配置快捷键占用终端保留的 shell 控制键（如 Ctrl+C / Ctrl+D）时，对应控制字节永不写入 PTY（DEF-68）；
 * - 被操作系统 / 其他软件抢占的组合键根本不会传进 WebView，应用无法静态感知，只能靠文案说明。
 *
 * 参与检测的条目：
 * - 可配置项（config.shortcuts.*）：设置页可直接改键
 * - 固定项（布局开关 Ctrl+B 系列、Alt+F1 / Alt+T、Dock 图标 Alt+Shift+字母）：只读参与
 * - 终端保留的 shell 控制键：仅作为冲突对方附加到可配置/固定项上，不单独批报固定项之间的冲突
 */
import { normalizeCombo, splitCombos } from "./shortcuts";
import { PANEL_SHORTCUTS, type PanelId } from "../stores/panelStore";
import { t } from "./i18n";
import type { ShortcutConfig } from "../stores/configStore";

/** 可配置快捷键的固定顺序（设置页渲染顺序 + 冲突提示的稳定顺序） */
export const SHORTCUT_KEYS: readonly (keyof ShortcutConfig)[] = [
  "commandPalette",
  "openSettings",
  "search",
  "newTerminal",
  "copy",
  "paste",
  "clearScreen",
  "closeTab",
  "nextMainTab",
  "prevMainTab",
  "nextTab",
  "prevTab",
  "selectAll",
  "aiMode",
];

/** 各可配置项的名称文案键（aiMode 的设置在 AI 分区，名称键与其他项不同） */
const NAME_KEYS: Record<keyof ShortcutConfig, string> = {
  commandPalette: "settings.shortcut.commandPalette.name",
  search: "settings.shortcut.search.name",
  newTerminal: "settings.shortcut.newTerminal.name",
  copy: "settings.shortcut.copy.name",
  paste: "settings.shortcut.paste.name",
  clearScreen: "settings.shortcut.clearScreen.name",
  closeTab: "settings.shortcut.closeTab.name",
  nextMainTab: "settings.shortcut.nextMainTab.name",
  prevMainTab: "settings.shortcut.prevMainTab.name",
  nextTab: "settings.shortcut.nextTab.name",
  prevTab: "settings.shortcut.prevTab.name",
  selectAll: "settings.shortcut.selectAll.name",
  openSettings: "settings.shortcut.openSettings.name",
  aiMode: "settings.ai.shortcut.name",
};

/** 一条快捷键条目（可配置项或固定项） */
export interface ShortcutEntry {
  /** 唯一 id：可配置项 = ShortcutConfig 字段名；固定项以 "fixed:" 开头 */
  id: string;
  /** 展示名（已按当前语言翻译），用于冲突提示 */
  name: string;
  /** 组合键字符串（支持逗号分隔多个，空串 = 禁用 / 无绑定） */
  combos: string;
  /** 是否可在设置页改键（固定项只参与检测） */
  configurable: boolean;
}

/** 一处冲突：某个组合键被多个动作同时占用 */
export interface ShortcutConflict {
  /** 归一化后的组合键，如 `Ctrl+W` */
  combo: string;
  /** 占用该组合键的条目 id（≥2，按条目顺序） */
  ids: string[];
}

/** 终端保留的 shell 控制键（避免应用快捷键吞掉 SIGINT / EOF 等控制字节，DEF-68） */
export const SHELL_RESERVED_ID = "fixed:shellKeys";
/** 去掉默认配置已占用的 Ctrl+L（clearScreen 自身会发 \u000c）与 Ctrl+W（closeTab） */
export const SHELL_RESERVED_COMBOS: readonly string[] = [
  "Ctrl+A", "Ctrl+C", "Ctrl+D", "Ctrl+E", "Ctrl+F", "Ctrl+G", "Ctrl+H", "Ctrl+I",
  "Ctrl+J", "Ctrl+K", "Ctrl+M", "Ctrl+N", "Ctrl+O", "Ctrl+P", "Ctrl+R", "Ctrl+S",
  "Ctrl+T", "Ctrl+U", "Ctrl+X", "Ctrl+Y", "Ctrl+Z", "Ctrl+_",
];

/** 固定快捷键（硬编码在 App.vue / TitleBar.vue，不可配置）：布局开关 + Dock 图标 */
const fixedEntries = (): ShortcutEntry[] => {
  const layout = [
    { id: "fixed:leftSidebar", name: t("shortcut.fixed.leftSidebar"), combos: "Ctrl+B" },
    { id: "fixed:rightSidebar", name: t("shortcut.fixed.rightSidebar"), combos: "Ctrl+Alt+B" },
    { id: "fixed:activityBar", name: t("shortcut.fixed.activityBar"), combos: "Ctrl+Shift+B" },
    { id: "fixed:layout", name: t("shortcut.fixed.layout"), combos: "Alt+F1" },
    { id: "fixed:timestamps", name: t("shortcut.fixed.timestamps"), combos: "Alt+T" },
  ];
  const panels = (Object.keys(PANEL_SHORTCUTS) as PanelId[]).map((id) => ({
    id: `fixed:panel:${id}`,
    name: t(`panel.${id}.title`),
    combos: PANEL_SHORTCUTS[id] ?? "",
  }));
  return [...layout, ...panels].map((e) => ({ ...e, configurable: false }));
};

/** 汇总参与冲突检测的全部条目（可配置项 + 固定项 + shell 保留键） */
export const buildShortcutEntries = (shortcuts: ShortcutConfig): ShortcutEntry[] => [
  ...SHORTCUT_KEYS.map((key) => ({
    id: key,
    name: t(NAME_KEYS[key]),
    combos: shortcuts[key] ?? "",
    configurable: true,
  })),
  ...fixedEntries(),
  {
    id: SHELL_RESERVED_ID,
    name: t("shortcut.fixed.shellKeys"),
    combos: SHELL_RESERVED_COMBOS.join(", "),
    configurable: false,
  },
];

/**
 * 冲突检测：把每个条目的「逗号分隔多组合键」逐个归一化后登记，
 * 同一组合键被两个及以上不同条目占用即视为冲突（同一条目内重复书写不算）。
 * shell 保留键只附加到实际占用它的条目上，不单独制造固定项之间的冲突。
 * 返回顺序按组合键首次出现的顺序，保证界面提示稳定。
 */
export const detectShortcutConflicts = (shortcuts: ShortcutConfig): ShortcutConflict[] => {
  const shellReserved = new Set(SHELL_RESERVED_COMBOS.map((c) => normalizeCombo(c)));
  const byCombo = new Map<string, string[]>();
  for (const entry of buildShortcutEntries(shortcuts)) {
    if (entry.id === SHELL_RESERVED_ID) continue;
    const seen = new Set<string>();
    for (const raw of splitCombos(entry.combos)) {
      const combo = normalizeCombo(raw.trim());
      if (!combo || seen.has(combo)) continue;
      seen.add(combo);
      const ids = byCombo.get(combo);
      if (!ids) byCombo.set(combo, [entry.id]);
      else if (!ids.includes(entry.id)) ids.push(entry.id);
    }
  }
  // 仅当某个已配置/固定动作命中 shell 保留键时，才把保留键作为冲突对方加入
  for (const [combo, ids] of byCombo) {
    if (shellReserved.has(combo) && !ids.includes(SHELL_RESERVED_ID)) {
      ids.push(SHELL_RESERVED_ID);
    }
  }
  return [...byCombo.entries()]
    .filter(([, ids]) => ids.length > 1)
    .map(([combo, ids]) => ({ combo, ids }));
};
