/**
 * commands.ts —— 命令中心（标题栏搜索框，Ctrl+Shift+P 也可呼出）使用的命令集合（原命令面板已合并入此）
 *
 * run() 直接调用 store / invoke，与任何 UI 状态（过滤、高亮、浮层）解耦；
 * 两个入口各自实现自己的过滤与键盘导航，避免命令定义出现两份。
 */
import { computed, type ComputedRef } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePanelStore, type PanelId } from "../stores/panelStore";
import { usePaneStore } from "../stores/paneStore";
import { useConfigStore } from "../stores/configStore";
import { THEMES, themeLabel } from "../theme/theme";
import { requestPanelFocus } from "./panelFocus";
import { clearAllCharMarks } from "../stores/termRegistry";

export interface CommandItem {
  id: string;
  /** 文案键：由调用处用 t() 取值，保证切换语言后文案跟着刷新 */
  labelKey: string;
  /** labelKey 的占位参数（如主题名） */
  labelParams?: Record<string, string>;
  /** 分组文案键（同上，调用处取值） */
  groupKey: string;
  /** 可选提示（如快捷键） */
  hint?: string;
  run: () => void;
}

/** 在组件 setup 中调用，返回随主题列表与配置动态生成的命令列表 */
export const useCommandItems = (): ComputedRef<CommandItem[]> => {
  const panel = usePanelStore();
  const pane = usePaneStore();
  const cfg = useConfigStore();

  /** 确保侧栏面板处于「打开」状态（selectPanel 是 toggle，已打开时不能重复调用） */
  const ensurePanel = (id: PanelId) => {
    const p = panel.getPanel(id);
    const sideVisible =
      p?.dockSide === "left" ? panel.showLeftSidebar : panel.showRightSidebar;
    if (!p?.active || !sideVisible) panel.selectPanel(id);
  };

  /** 清屏：与终端快捷键/右键一致——本地清可见区 + 回滚历史，再发 Ctrl+L 让 shell 重绘提示符。
   *  本地清不写 PTY，shell 不知情就不会输出新提示符，故必须补一段 Ctrl+L（不清输入行）。
   *  顺序：await 本地清完成再发，避免重绘被随后的本地清抹掉。 */
  const clearActiveScreen = async () => {
    const sid = pane.activeSessionId;
    if (!sid) return;
    // 行号重排前清掉该会话字符高亮，避免旧标记贴到无关新行
    clearAllCharMarks(sid);
    try {
      await invoke("clear_session", { sessionId: sid });
      await invoke("write_session", { sessionId: sid, text: "\u000c" });
    } catch (err) {
      console.warn("clear_screen failed:", err);
    }
  };

  /** 关闭活动 tab：从 sessionId 反查 pane + tab；与 × 按钮 / Alt+Q 一样同步关后端会话 */
  const closeActiveTab = () => {
    const sid = pane.activeSessionId;
    if (!sid) return;
    const hit = pane.collectTabs().find((x) => x.tab.sessionId === sid);
    if (!hit) return;
    pane.closeTab(hit.paneId, hit.tab.id);
    if (hit.tab.kind !== "broadcast" && hit.tab.sessionId) {
      invoke("close_session", {
        sessionId: hit.tab.sessionId,
        hostId: hit.tab.hostId,
      }).catch((err) => console.warn("close_session failed:", err));
    }
  };

  /** 打开搜索面板并聚焦输入框（面板可能是异步挂载，聚焦请求带缓冲） */
  const openSearch = () => {
    ensurePanel("search");
    requestPanelFocus("search");
  };

  /** 打开命令历史面板并聚焦搜索框 */
  const openHistory = () => {
    ensurePanel("command-history");
    requestPanelFocus("command-history");
  };

  return computed<CommandItem[]>(() => [
    { id: "new-terminal", labelKey: "palette.newTerminal", groupKey: "palette.groupTerminal", hint: cfg.config.shortcuts.newTerminal, run: () => pane.openDefaultTerminal() },
    { id: "close-tab", labelKey: "palette.closeTab", groupKey: "palette.groupTerminal", run: closeActiveTab },
    { id: "clear-screen", labelKey: "palette.clearScreen", groupKey: "palette.groupTerminal", hint: cfg.config.shortcuts.clearScreen, run: clearActiveScreen },
    { id: "search", labelKey: "palette.search", groupKey: "palette.groupNav", hint: cfg.config.shortcuts.search, run: openSearch },
    { id: "history", labelKey: "palette.openHistory", groupKey: "palette.groupNav", run: openHistory },
    { id: "settings", labelKey: "palette.openSettings", groupKey: "palette.groupNav", run: () => panel.selectPanel("settings") },
    ...THEMES.map<CommandItem>((theme) => ({
      id: `theme-${theme.id}`,
      labelKey: "palette.themeSwitch",
      labelParams: { name: themeLabel(theme) },
      groupKey: "palette.groupTheme",
      run: () => {
        cfg.config.theme = theme.id;
      },
    })),
    {
      id: "toggle-line-numbers",
      labelKey: cfg.config.showLineNumbers ? "palette.hideLineNumbers" : "palette.showLineNumbers",
      groupKey: "palette.groupView",
      run: () => {
        cfg.config.showLineNumbers = !cfg.config.showLineNumbers;
      },
    },
    {
      id: "toggle-timestamps",
      labelKey: cfg.config.showTimestamps ? "palette.hideTimestamps" : "palette.showTimestamps",
      groupKey: "palette.groupView",
      run: () => {
        cfg.config.showTimestamps = !cfg.config.showTimestamps;
      },
    },
    { id: "reset-config", labelKey: "palette.resetConfig", groupKey: "palette.groupSettings", run: () => void cfg.reset() },
  ]);
};
