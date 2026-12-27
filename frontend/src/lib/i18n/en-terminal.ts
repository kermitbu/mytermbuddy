/**
 * 英文文案分片：终端核心（TerminalCanvas / PaneView / session registry）
 * 键必须与 zh-terminal.ts 完全一致。
 */
export const enTerminal: Record<string, string> = {
  // ===== PaneView: tab bar / empty state =====
  "term.tabbar.scrollLeft": "Scroll left",
  "term.tabbar.scrollRight": "Scroll right",
  "term.tab.newSubTab": "New sub-tab",
  "term.tab.newSubTabDisabled": "Broadcast view does not support new tabs",
  "term.tab.close": "Close",
  "term.tab.disconnected": "Connection lost · reactivating this tab reconnects automatically",
  "term.pane.empty": "No tabs · drag a tab here or open one from Connections on the left",
  "term.swatch.recent": "Recently used",

  // ===== PaneView: tab context menu =====
  "term.ctx.rename": "Rename",
  "term.ctx.tagColor": "Tab color",
  "term.ctx.tagColorAria": "Tab color: {label}",
  "term.ctx.customColor": "Custom color",
  "term.ctx.clearColor": "Clear color",
  "term.ctx.duplicate": "Duplicate tab",
  "term.ctx.duplicateTitle": "Open another session with the same shell / directory / SSH settings",
  "term.ctx.close": "Close tab",
  "term.ctx.closeOthers": "Close other tabs",
  "term.ctx.closeRight": "Close tabs to the right",
  "term.ctx.splitRight": "Split right",
  "term.ctx.splitDown": "Split down",

  // ===== TerminalCanvas: context menu =====
  "term.ctxMenu.copy": "Copy",
  "term.ctxMenu.paste": "Paste",
  "term.ctxMenu.clear": "Clear screen",
  "term.ctxMenu.search": "Search",
  "term.ctxMenu.webSearch": "Search with <{engine}>",
  "term.ctxMenu.webSearchGeneric": "Search the web",
  "term.ctxMenu.foldCurrent": "Fold current command",
  "term.ctxMenu.unfoldCurrent": "Expand current command",
  "term.ctxMenu.foldAll": "Fold all commands",
  "term.ctxMenu.unfoldAll": "Expand all commands",
  "term.fold.bar": "{n} lines folded",
  "term.ctxMenu.lineNumbers": "Show line numbers",
  "term.ctxMenu.timestamps": "Show timestamps",
  "term.ctxMenu.shellEnhance": "Enable shell enhancement",
  "term.ctxMenu.markCursor": "Mark cursor issue (diagnostics)",
  "term.ctxMenu.dumpTrace": "Export cursor diagnostics",
  "term.ctxMenu.exportText": "Export session text…",
  "term.ctxMenu.exportTextSaved": "Exported {lines} lines to {path}",
  "term.ctxMenu.exportTextFailed": "Export failed: {msg}",

  // ===== TerminalCanvas: character highlight =====
  "term.highlight.title": "Character highlight",
  "term.highlight.useColor": "Highlight the selection in {label}",
  "term.highlight.needSelection": "Select characters first",
  "term.highlight.aria": "Highlight: {label}",
  "term.highlight.clearSection": "Clear one color",
  "term.highlight.clearColor": "Clear {label} highlight",
  "term.highlight.clearAll": "Clear all highlights",
  "term.highlight.fallbackLabel": "Highlight",

  // ===== TerminalCanvas: SSH disconnect overlay =====
  "term.dead.title": "Connection lost",
  "term.dead.sub": "The remote host closed the connection, or the network is unreachable",
  "term.dead.reconnect": "Reconnect",
  "term.dead.hint": "Reactivating this tab also reconnects automatically",

  // ===== TerminalCanvas: starting / connecting overlay =====
  "term.starting.wsl": "Starting the WSL subsystem…",
  "term.starting.ssh": "Connecting to the remote host…",
  "term.starting.local": "Starting the shell…",
  "term.starting.wslSub": "The first start takes a few seconds, please wait",
  "term.starting.sshSub": "Establishing the connection, please wait",
  "term.starting.slowSub":
    "Slow start: init scripts in the shell profile (~/.bashrc / ~/.zshrc), such as conda or nvm, may be taking a while",
  "term.starting.promptSub": "Waiting for the first prompt…",

  // ===== TerminalCanvas: command history hints =====
  "term.suggest.history": "{shell} history",
  "term.suggest.itemTitle": "{command} (Alt+{n} runs it directly)",
  "term.suggest.hotkeyTitle": "Press Alt+{n} to accept and run this command",
  "term.suggest.deleteTitle": "Delete this suggestion from history",
  "term.suggest.keys": "Tab complete/accept · →/Alt+L accept · ↑↓/Alt+K·J select · Alt+H/Esc close · Del delete",
  "term.suggest.keysTitle":
    "When candidates are visible, Tab first completes the common prefix, then accepts the selection once a single candidate remains or the prefix is complete; with no candidates Tab still passes through to native shell completion. →/Alt+L only accepts the current candidate (inserted into the input line, not run); ↑↓ or Alt+K (up) / Alt+J (down) moves the selection; Alt+Enter accepts and runs the selected candidate at once; Alt+H or Esc closes the list; Del removes this entry from history",
  "term.suggest.loading": "Loading candidates…",
  "term.suggest.empty": "No matches",
  "term.suggest.fallback": "Remote timed out; showing history",
  "term.suggest.kindDir": "Directories",
  "term.suggest.kindPath": "Paths",

  // ===== TerminalCanvas: password prompt candidates (backend password-prompt event) =====
  "term.password.title": "Saved passwords",
  "term.password.keys": "↑↓/Alt+K·J select · Enter/Alt+L fill · Alt+1..9 pick · Esc close",
  "term.password.itemTitle": "{id} (written by the backend; the frontend never sees the plaintext)",

  // ===== TerminalCanvas: tied candidates of fuzzy cd =====
  "term.cdChoice.title": "Pick a directory",
  "term.cdChoice.keys": "↑↓/Alt+K·J select · Enter/Alt+L enter · Alt+1..9 pick · Esc run as typed",
  "term.cdChoice.keysTitle":
    "Fuzzy matching found several equally good directories when you pressed Enter: ↑↓ or Alt+K (up) / Alt+J (down) moves the selection; Enter or Alt+L enters the selected directory; Alt+digit enters that directory directly; Esc or Alt+H closes the list and runs the command exactly as typed",
  "term.cdChoice.itemTitle": "Enter {name} (Alt+{n} enters it directly)",
  "term.cdChoice.hotkeyTitle": "Press Alt+{n} to enter this directory",

  // ===== TerminalCanvas: AI mode (drawn on canvas) =====
  "term.ai.thinking": "AI thinking {secs}s",
  "term.ai.commandsReady": "Generated {n} command suggestions",
  "term.ai.noCommands": "No runnable command",
  "term.ai.runRange": "1-{n} run directly",
  "term.ai.runFirst": "1 run directly",
  "term.ai.hintRun": "{pick} · Enter runs the selection · Tab inserts · Esc cancels",
  "term.ai.hintAsk": "Enter asks again · Esc exits AI mode",
  "term.ai.hintCancel": "Esc cancels",
  "term.ai.placeholder": "Describe what you need, Enter to send · Esc to exit AI mode",
  "term.ai.multiline": "Run multi-line commands directly instead of submitting them line by line",
  "term.ai.writeFailed": "Failed to write to the terminal: {msg}",
};
