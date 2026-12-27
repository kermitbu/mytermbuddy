/**
 * 中文文案分片：终端核心（TerminalCanvas / PaneView / 会话注册表）
 * 由 i18n.ts 合并进主字典；中文是源语言，英文分片必须与之一一对应。
 */
export const zhTerminal: Record<string, string> = {
  // ===== PaneView：标签栏 / 空态 =====
  "term.tabbar.scrollLeft": "向左滚动",
  "term.tabbar.scrollRight": "向右滚动",
  "term.tab.newSubTab": "新建子标签页",
  "term.tab.newSubTabDisabled": "群发视图不支持新建标签页",
  "term.tab.close": "关闭",
  "term.tab.disconnected": "连接已断开 · 重新激活此标签页时自动重连",
  "term.pane.empty": "无标签页 · 拖入 tab 或从左侧「连接管理」打开",
  "term.swatch.recent": "最近使用",

  // ===== PaneView：标签右键菜单 =====
  "term.ctx.rename": "重命名",
  "term.ctx.tagColor": "标签颜色",
  "term.ctx.tagColorAria": "标签颜色：{label}",
  "term.ctx.customColor": "自定义颜色",
  "term.ctx.clearColor": "清除颜色",
  "term.ctx.duplicate": "复制标签页",
  "term.ctx.duplicateTitle": "以相同的 shell / 目录 / SSH 参数再开一个会话",
  "term.ctx.close": "关闭标签页",
  "term.ctx.closeOthers": "关闭其他标签页",
  "term.ctx.closeRight": "关闭右侧标签页",
  "term.ctx.splitRight": "向右拆分",
  "term.ctx.splitDown": "向下拆分",

  // ===== TerminalCanvas：右键菜单 =====
  "term.ctxMenu.copy": "复制",
  "term.ctxMenu.paste": "粘贴",
  "term.ctxMenu.clear": "清屏",
  "term.ctxMenu.search": "搜索",
  "term.ctxMenu.webSearch": "用 <{engine}> 搜索",
  "term.ctxMenu.webSearchGeneric": "用搜索引擎搜索",
  "term.ctxMenu.foldCurrent": "折叠当前命令",
  "term.ctxMenu.unfoldCurrent": "展开当前命令",
  "term.ctxMenu.foldAll": "折叠所有命令",
  "term.ctxMenu.unfoldAll": "展开所有命令",
  "term.fold.bar": "已折叠 {n} 行",
  "term.ctxMenu.lineNumbers": "显示行号",
  "term.ctxMenu.timestamps": "显示时间",
  "term.ctxMenu.shellEnhance": "启用 Shell 增强",
  "term.ctxMenu.markCursor": "标记光标异常（诊断）",
  "term.ctxMenu.dumpTrace": "导出光标诊断日志",
  "term.ctxMenu.exportText": "导出会话文字…",
  "term.ctxMenu.exportTextSaved": "已导出 {lines} 行到 {path}",
  "term.ctxMenu.exportTextFailed": "导出失败：{msg}",

  // ===== TerminalCanvas：字符高亮 =====
  "term.highlight.title": "字符高亮",
  "term.highlight.useColor": "用{label}高亮选中字符",
  "term.highlight.needSelection": "先选中字符再高亮",
  "term.highlight.aria": "高亮：{label}",
  "term.highlight.clearSection": "清除某色",
  "term.highlight.clearColor": "清除{label}高亮",
  "term.highlight.clearAll": "清除全部高亮",
  "term.highlight.fallbackLabel": "高亮",

  // ===== TerminalCanvas：SSH 断开遮罩 =====
  "term.dead.title": "连接已断开",
  "term.dead.sub": "远程主机关闭了连接，或网络不可达",
  "term.dead.reconnect": "重连",
  "term.dead.hint": "重新激活此标签页时也会自动重连",

  // ===== TerminalCanvas：启动/连接提示遮罩 =====
  "term.starting.wsl": "正在启动 WSL 子系统…",
  "term.starting.ssh": "正在连接远程主机…",
  "term.starting.local": "正在启动 shell…",
  "term.starting.wslSub": "首次启动需要几秒钟，请稍候",
  "term.starting.sshSub": "建立连接中，请稍候",
  "term.starting.slowSub":
    "启动较慢：可能是 shell 配置文件（~/.bashrc / ~/.zshrc）中的初始化脚本（如 conda、nvm）耗时较长",
  "term.starting.promptSub": "等待首个提示符…",

  // ===== TerminalCanvas：命令历史提示 =====
  "term.suggest.history": "{shell} 历史",
  "term.suggest.itemTitle": "{command}（Alt+{n} 直接执行）",
  "term.suggest.hotkeyTitle": "按 Alt+{n} 直接采用并执行这条命令",
  "term.suggest.deleteTitle": "从历史中删除这条提示",
  "term.suggest.keys": "Tab 补全/采用 · →/Alt+L 采用 · ↑↓/Alt+K·J 选择 · Alt+H/Esc 关闭 · Del 删除",
  "term.suggest.keysTitle":
    "候选可见时 Tab 先补全公共前缀，已是单候选或公共前缀已补全则采用选中项；无候选时 Tab 仍透传给 shell 原生补全。→/Alt+L 只采用当前候选（补到输入行，不执行）；↑↓ 或 Alt+K（上）/Alt+J（下）移动选中；Alt+Enter 采用并立即执行选中候选；Alt+H 或 Esc 关闭列表；Del 从历史上删除这条",
  "term.suggest.loading": "正在获取候选…",
  "term.suggest.empty": "无匹配项",
  "term.suggest.fallback": "远端超时，先显示历史记录",
  "term.suggest.kindDir": "目录",
  "term.suggest.kindPath": "路径",

  // ===== TerminalCanvas：密码提示候选（后端 password-prompt 事件） =====
  "term.password.title": "已保存密码",
  "term.password.keys": "↑↓/Alt+K·J 选择 · Enter/Alt+L 填入 · Alt+1..9 直选 · Esc 关闭",
  "term.password.itemTitle": "{id}（由后端直接写入，前端不接触明文）",

  // ===== TerminalCanvas：cd 模糊跳转的并列候选 =====
  "term.cdChoice.title": "选择一个目录",
  "term.cdChoice.keys": "↑↓/Alt+K·J 选择 · Enter/Alt+L 进入 · Alt+1..9 直选 · Esc 按原文执行",
  "term.cdChoice.keysTitle":
    "回车时模糊匹配出现多个同分目录：↑↓ 或 Alt+K（上）/Alt+J（下）移动选中；Enter 或 Alt+L 进入选中目录；Alt+数字直接进入对应目录；Esc 或 Alt+H 关闭候选，按你输入的原文照常执行这条命令",
  "term.cdChoice.itemTitle": "进入 {name}（Alt+{n} 直接进入）",
  "term.cdChoice.hotkeyTitle": "按 Alt+{n} 直接进入这个目录",

  // ===== TerminalCanvas：AI 模式（Canvas 内绘制） =====
  "term.ai.thinking": "AI 思考中 {secs}s",
  "term.ai.commandsReady": "已生成 {n} 条候选命令",
  "term.ai.noCommands": "没有可执行的命令",
  "term.ai.runRange": "1-{n} 直接执行",
  "term.ai.runFirst": "1 直接执行",
  "term.ai.hintRun": "{pick} · Enter 执行选中 · Tab 插入 · Esc 取消",
  "term.ai.hintAsk": "Enter 继续提问 · Esc 退出 AI 模式",
  "term.ai.hintCancel": "Esc 取消",
  "term.ai.placeholder": "描述需求，Enter 发送 · Esc 退出 AI 模式",
  "term.ai.multiline": "多行命令请直接执行，避免逐行提交",
  "term.ai.writeFailed": "写入终端失败：{msg}",
};
