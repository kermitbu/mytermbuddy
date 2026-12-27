/**
 * i18n.ts —— 轻量界面文案字典（不引入第三方依赖）
 *
 * 设计：
 * - 两张扁平字典（`zhCN` 为源语言，`enUS` 与之一一对应），键为点分字符串，缺键时回退中文再回退键名；
 * - `locale` 是 ref，`t()` 在渲染期读取它，因此模板里的 `{{ t("…") }}` 会随语言切换自动重渲染；
 * - `setLocale()` 由 configStore.apply() 在启动 hydrate 与用户改动时调用，保证「设置页切换即时生效」；
 * - 支持 `{name}` 占位替换，用于带变量的文案。
 *
 * 覆盖范围：主界面外壳（状态栏 / 标题栏 / 活动栏 / 侧栏标题 / 欢迎页）、设置页，
 * 以及功能面板、对话框、命令中心、状态栏轮播提示、终端右键菜单与 AI 模式、store 内用户可见提示。
 * 分片字典在 `lib/i18n/` 下按区域拆分（panels / dialogs / terminal / stores），由本文件合并。
 * 终端输出本身与后端 Rust 返回的消息不随界面语言变化，仍按原样展示。
 */
import { ref } from "vue";
import { zhPanels } from "./i18n/zh-panels";
import { enPanels } from "./i18n/en-panels";
import { zhDialogs } from "./i18n/zh-dialogs";
import { enDialogs } from "./i18n/en-dialogs";
import { zhTerminal } from "./i18n/zh-terminal";
import { enTerminal } from "./i18n/en-terminal";
import { zhStores } from "./i18n/zh-stores";
import { enStores } from "./i18n/en-stores";

/** 支持的语言标识（与 config.yaml 的 language 字段一致） */
export type Locale = "zh-CN" | "en-US";

/** 中文（源语言）文案：主界面外壳与设置页 */
const baseZh: Record<string, string> = {
  // ===== 状态栏 =====
  "statusBar.encoding": "编码",
  "statusBar.encodingTip": "点击切换当前终端内容的显示编码（切换后整屏按新编码重新渲染）",
  "statusBar.encodingDisabled": "当前没有可切换编码的终端会话",
  "statusBar.encodingMenuTitle": "显示编码",
  "statusBar.encodingMenuHint": "编码按会话独立；切换后整屏按新编码重新解码并重绘（保留最近的内容）",
  "statusBar.language": "语言",
  "statusBar.localeName": "简体中文",
  "statusBar.languageTip": "点击切换界面语言",
  "statusBar.languageMenuTitle": "界面语言",
  "statusBar.activeSession": "活动会话",
  "statusBar.broadcast": "群发",
  "statusBar.broadcastOn": "进行中",
  "statusBar.broadcastOff": "未启用",
  "statusBar.broadcastTip": "开始群发：选择一个或多个目标会话，输入的命令会同时写入所有目标",
  "statusBar.broadcastTipOn": "群发中（{count} 个目标），点击切换到群发视图",
  "statusBar.aiMode": "AI 模式",
  "statusBar.aiModeOn": "AI 模式 · 已开启",
  "statusBar.aiModeTip": "进入 / 退出 AI 模式：在当前终端用自然语言生成命令（快捷键可自定义）",
  "statusBar.aiModeDisabled": "当前没有可用的终端会话，请先打开一个终端",
  "statusBar.connectedHosts": "已连接主机",
  "statusBar.none": "无",

  // ===== 标题栏 =====
  "titleBar.about": "关于 MyTermBuddy",
  "titleBar.menu": "应用菜单",
  "titleBar.menu.commandPalette": "命令中心",
  "titleBar.menu.settings": "设置",
  "titleBar.menu.checkUpdate": "检查更新",
  "titleBar.menu.quit": "退出 MyTermBuddy",
  "titleBar.showActivityBar": "显示活动栏",
  "titleBar.hideActivityBar": "隐藏活动栏",
  "titleBar.showLeftSidebar": "显示主侧栏",
  "titleBar.hideLeftSidebar": "隐藏主侧栏",
  "titleBar.showRightSidebar": "显示辅助侧栏",
  "titleBar.hideRightSidebar": "隐藏辅助侧栏",
  "titleBar.minimize": "最小化",
  "titleBar.maximize": "最大化",
  "titleBar.restore": "向下还原",
  "titleBar.close": "关闭",

  // ===== 面板标题（活动栏 tooltip / 侧栏标题 / 拖拽 ghost 共用） =====
  "panel.sessions.title": "连接管理",
  "panel.file-tree.title": "文件管理",
  "panel.quick-commands.title": "快速命令",
  "panel.search.title": "搜索",
  "panel.command-history.title": "命令历史",
  "panel.settings.title": "设置",
  "panel.feedback.title": "反馈与建议",
  "panel.ssh-keys.title": "SSH 密钥",
  "panel.resource-monitor.title": "资源监控",
  "panel.dir-compare.title": "文件穿梭",
  "activityBar.tooltip": "{name}（{shortcut}）",
  "activityBar.needTerminal": "请先打开一个终端会话",
  "activityBar.needTerminalFromSettings": "当前显示设置标签页，请先回到终端",
  "activityBar.needTerminalForMonitor": "资源监控跟随活动终端，请先打开本地或 SSH 终端",
  "activityBar.dock.title": "Dock 位置",
  "activityBar.dock.left": "靠左停靠",
  "activityBar.dock.right": "靠右停靠",

  // ===== 侧栏 =====
  "sidePanel.newCommand": "新建命令",
  "sidePanel.newGroup": "新建分组",
  "sidePanel.collapseAll": "折叠所有",
  "sidePanel.expandAll": "展开所有",
  "sidePanel.unknown": "未知面板",

  // ===== 欢迎页（主区空态） =====
  "welcome.desc": "连接远程主机，或新建一个本地终端开始使用",
  "welcome.tabTitle": "欢迎",
  "welcome.addHost": "添加主机（SSH）",
  "welcome.newTerminal": "新建本地终端",
  "welcome.item.newTerminal": "新建会话",
  "welcome.item.commandPalette": "命令中心",
  "welcome.item.search": "搜索内容",
  "welcome.item.settings": "打开设置",
  "welcome.item.aiMode": "AI 模式",
  "welcome.item.toggleSidebar": "切换主侧栏",
  "welcome.item.toggleSidebarTitle": "Ctrl+B：显示 / 隐藏主侧栏",
  "welcome.combos": "可用组合：{list}",
  "welcome.foot": "快捷键可在「设置」中修改（Ctrl+B 为固定键位）",

  // ===== 设置页：框架 =====
  "settings.title": "设置",
  "settings.navAria": "设置分类",
  "settings.reset": "恢复默认设置",
  "settings.saveError": "保存失败：{msg}",
  "settings.saveHint": "配置自动保存到 ~/.mytermbuddy/config.yaml",
  "settings.section.appearance": "外观",
  "settings.section.theme": "主题",
  "settings.section.terminal": "终端",
  "settings.section.search": "外部搜索",
  "settings.section.connection": "连接",
  "settings.section.x11": "X11 转发",
  "settings.section.shortcuts": "快捷键",
  "settings.section.ai": "AI 助手",
  "settings.section.system": "系统集成",

  // ===== 设置页：外观 =====
  "settings.language.name": "界面语言",
  "settings.language.desc": "界面文案语言，切换后立即生效并保存到 config.yaml；终端输出与后端信息不受影响。",
  "settings.language.zh": "简体中文",
  "settings.language.en": "English",
  "settings.uiFont.name": "界面字号（px）",
  "settings.uiFont.desc": "侧栏、标签页等界面文字大小，范围 10-24；终端字号在下一项单独设置。",
  "settings.termFont.name": "终端字号（px）",
  "settings.termFont.desc": "终端字符大小，修改后 grid 自动重测并通知 PTY resize（会话内即时生效）。",
  "settings.cursorStyle.name": "光标样式",
  "settings.cursorStyle.desc": "终端光标外观：块状 / 竖线 / 下划线。",
  "settings.cursorStyle.block": "块状",
  "settings.cursorStyle.bar": "竖线",
  "settings.cursorStyle.underline": "下划线",
  "settings.cursorBlink.name": "光标闪烁",
  "settings.cursorBlink.desc": "实时区光标按 530ms 周期闪烁；关闭后保持常亮。",
  "settings.cursorBlink.toggle": "切换光标闪烁",
  "settings.lineNumbers.name": "显示行号",
  "settings.lineNumbers.desc": "终端左侧显示绝对行号（含历史行），占用少量横向空间。",
  "settings.lineNumbers.toggle": "切换行号显示",
  "settings.timestamps.name": "显示时间戳",
  "settings.timestamps.desc": "每行左侧显示该行内容到达的时间，便于排查长时间任务。",
  "settings.timestamps.toggle": "切换时间戳显示",

  // ===== 设置页：主题 =====
  "settings.theme.note": "配色风格立即应用到界面与终端，保存在 config.yaml 中，重启后保持。",
  "settings.theme.use": "使用 {name}",
  "settings.theme.previewText": "终端",

  // ===== 设置页：终端 =====
  "settings.tabDoubleClick.name": "双击 tab / 会话节点行为",
  "settings.tabDoubleClick.desc":
    "双击主区 tab 标题或连接树里的会话条目时执行什么操作。重命名入口始终保留在右键菜单，不受此项影响。",
  "settings.tabDoubleClick.duplicate": "复制会话（默认）",
  "settings.tabDoubleClick.rename": "重命名会话",
  "settings.tabDoubleClick.none": "无动作",
  "settings.newTabInheritCwd.name": "新建子标签沿用当前目录",
  "settings.newTabInheritCwd.desc":
    "默认开启：新建会话时（点「+」、双击标签栏空白、双击 tab、双击主机、Alt+N、命令面板「新建终端」等），新终端进入当前标签/该主机上次所在的目录；SSH 主机无记录时回退到主机配置的「默认进入路径」。关闭后沿用标签创建时记录的目录。",
  "settings.newTabInheritCwd.toggle": "切换新建子标签是否沿用当前目录",
  "settings.scrollback.name": "回滚行数",
  "settings.scrollback.desc":
    "每个会话保留的历史行数（1000 ~ 100000），超出后丢弃最旧的行。对已打开会话不生效，新会话才使用新值。",
  "settings.followCwd.name": "文件管理跟随终端目录",
  "settings.followCwd.desc":
    "终端执行 cd / Set-Location 后，文件管理自动切到新目录（目录可访问才切换）。仅识别单条目录命令，不跟随脚本内部切换；WSL 的 /mnt 路径暂不支持。",
  "settings.cdFuzzy.name": "cd 模糊跳转",
  "settings.cdFuzzy.desc":
    "开启后输入 `cd action` 回车，若当前目录没有名为 action 的子目录，会按四级逐级放宽的规则匹配最接近的子目录并进入：前缀 → 子串 → 首字符相同的子序列 → 任意子序列，某一级命中候选就不再放宽，例如 action 匹配到 dev_action。只处理单条 cd / Set-Location 的单段相对目录名，多个候选同等匹配时不改写；关闭时终端保持原生 cd 语义。",
  "settings.suggestMode.name": "命令提示方式",
  "settings.suggestMode.desc":
    "输入命令时如何提示历史与目录候选：幽灵提示在光标后补全最佳候选项，同时在光标下方列出候选菜单（↑↓ / Alt+J·K 循环切换，Tab 接受选中项，→ 接受最佳候选）；列表提示仅显示候选列表；关闭后不再显示命令历史 / 目录 / 参数建议。密码候选与 cd 并列目录选择不受此项影响。",
  "settings.suggestMode.ghost": "幽灵提示 + 候选菜单（默认）",
  "settings.suggestMode.list": "列表提示",
  "settings.suggestMode.off": "关闭",
  "settings.shellEnhancement.name": "Shell 增强 (ble.sh)",
  "settings.shellEnhancement.desc":
    "为新建的 bash 会话（Windows 的 Git Bash、Linux / macOS 的 bash）自动 source ble.sh，提供语法高亮、补全增强等体验；zsh / fish 等其它 shell 不支持。开启后这些会话的补全与行内提示由 ble.sh 提供，MyTermBuddy 自带的命令历史 / 目录候选浮层会关闭，避免两套提示重叠；密码候选不受影响。需将 blesh 放到内置资源 resources/blesh 或 ~/.local/share/blesh 等常见路径。",
  "settings.diagnostics.name": "诊断日志（黑匣子）",
  "settings.diagnostics.desc":
    "开启后才记录诊断事件（前端光标/缩放/快照 + 后端窗口缩放、终端数据流等埋点），用于排查光标错位、换屏渲染等问题；默认关闭，零开销。开启后终端右键菜单才会出现「标记光标异常 / 导出光标诊断日志」两项，复现问题后点「标记光标异常」即可拿到文件。",
  "settings.autoCheckUpdate.name": "自动检查更新",
  "settings.autoCheckUpdate.desc":
    "应用启动后在后台检查 AtomGit 上的最新版本，发现新版本时弹窗提醒；检查失败只写日志，不打扰使用。关闭后仍可在应用菜单中手动「检查更新」。",
  "settings.copyTrim.name": "复制时去掉行尾空白",
  "settings.copyTrim.desc": "复制选中文本时裁剪每行行尾空格，避免粘贴后带出多余空白。",
  "settings.copyOnSelect.name": "选择即复制",
  "settings.copyOnSelect.desc": "在终端中用鼠标选中文本后自动复制到剪贴板；关闭后仍可通过右键菜单「复制」或复制快捷键手动复制。",
  "settings.confirmClose.name": "关闭运行中会话时确认",
  "settings.confirmClose.desc": "关闭仍在运行命令的终端 tab 时弹出确认，防止误关导致任务中断。",
  "settings.warnRoot.name": "root 权限预警",
  "settings.warnRoot.desc":
    "SSH 会话处于 root 时主界面四周显示红色光晕。可可靠识别「以 root 登录」；会话内 su - / sudo -i 因环境重置无法可靠感知。关闭后不探测、不注入钩子，光晕也不显示（仅影响新连接）。",
  "settings.passwordPromptRules.name": "密码提示自定义规则",
  "settings.passwordPromptRules.desc":
    "终端出现密码提示时光标行会弹出「已保存密码」候选，选中后由后端直接写入。内置规则已覆盖 sudo / su / ssh / git 与中文「密码 / 口令」提示，这里每行补一条正则（大小写不敏感）；留空只用内置规则，非法正则会标红并被忽略。修改后对新开终端生效。",
  "settings.passwordPromptRules.placeholder": "每行一条正则，例如 ^请输入动态码：",
  "settings.passwordPromptRules.invalid": "第 {lines} 行正则无效，将被忽略",
  "settings.contentHighlight.name": "内容高亮",
  "settings.contentHighlight.desc":
    "对终端输出做语义着色：日志级别（error/warn/info/debug）、数字与十六进制、时间戳、IPv4、路径与 URL 与普通文字区分，便于扫读定位。只染没有 ANSI 显式颜色的文字，ls / git diff 等彩色输出保持原色；vim / top 等全屏程序不生效。关闭后立即恢复原色。",
  "settings.contentHighlight.toggle": "开启 / 关闭内容高亮",
  "settings.contentHighlightRules.name": "内容高亮自定义规则",
  "settings.contentHighlightRules.desc":
    "每条「正则 + 颜色」，命中片段按所选颜色显示，优先级高于内置类别。正则按大小写不敏感匹配，在界面线程逐行执行，请避免 (a+)+ 这类易回溯爆炸的写法；非法正则会标红并被忽略。颜色按当前主题明暗自动取可读变体。",
  "settings.contentHighlightRules.patternPlaceholder": "正则，例如 kube.*failed",
  "settings.contentHighlightRules.patternLabel": "规则正则",
  "settings.contentHighlightRules.colorLabel": "规则颜色",
  "settings.contentHighlightRules.remove": "删除该规则",
  "settings.contentHighlightRules.add": "添加规则",
  "settings.contentHighlightRules.invalid": "第 {lines} 条正则无效，将被忽略",
  "settings.defaultShell.name": "默认 Shell",
  "settings.defaultShell.desc":
    "新建本地终端时使用的 shell，只列本机已安装项（资源管理器右键打开时同样使用）。",

  // ===== 设置页：外部搜索 =====
  "settings.externalSearch.note":
    "终端选中文本后，右键菜单会多出一项「用 xxx 搜索」，在系统浏览器里打开搜索结果页。这里配置用哪个搜索引擎；与侧栏「搜索」面板（应用内按行搜索终端内容）互不影响。",
  "settings.externalSearch.engine.name": "搜索引擎",
  "settings.externalSearch.engine.desc":
    "选常用引擎会自动填入下方的网址模板；也可以直接改写网址实现自定义。",
  "settings.externalSearch.engine.baidu": "百度",
  "settings.externalSearch.engine.google": "Google",
  "settings.externalSearch.engine.bing": "Bing",
  "settings.externalSearch.engine.sogou": "搜狗",
  "settings.externalSearch.engine.so360": "360 搜索",
  "settings.externalSearch.engine.duckduckgo": "DuckDuckGo",
  "settings.externalSearch.engine.custom": "自定义",
  "settings.externalSearch.url.name": "搜索网址",
  "settings.externalSearch.url.desc":
    "{q} 会被替换为选中的文本（多行压成一行，超过 1000 字符截断）。必须是以 http:// 或 https:// 开头且包含 {q} 的地址；不合法时终端右键不会显示该项。",
  "settings.externalSearch.url.placeholder": "https://www.baidu.com/s?wd={q}",
  "settings.externalSearch.url.invalid":
    "网址无效：需以 http:// 或 https:// 开头并包含 {q}，否则终端右键不会显示外部搜索项",
  "settings.externalSearch.preview": "右键菜单将显示「用 <{name}> 搜索」",

  // ===== 设置页：连接 =====
  "settings.timeout.name": "连接超时（秒）",
  "settings.timeout.desc": "建立 SSH 连接的最长等待时间，超时视为连接失败（当前版本暂未生效，预留给后续接入）。",
  "settings.keepalive.name": "保活间隔（秒）",
  "settings.keepalive.desc":
    "0 = 不主动保活，连接是否断开由服务器的空闲策略决定；-1 = 永久保持（客户端定期发心跳，永不主动断开）；正数 = 每隔多少秒发一次心跳，连续 3 次无响应才判定连接失效。范围 -1~3600，默认 0；对新建连接生效，已连接的会话需重连。",

  // ===== 设置页：X11 转发 =====
  "settings.x11.notePrefix": "MyTermBuddy 不内置 X Server（GPL，需自行下载安装：",
  "settings.x11.download": "下载 VcXsrv 21.1.16.1（noadmin）",
  "settings.x11.noteSuffix": "）。填入 vcxsrv.exe 路径后即可使用 X11 转发。",
  "settings.x11.path.name": "X Server 路径（vcxsrv.exe）",
  "settings.x11.path.desc": "本机 VcXsrv 可执行文件的完整路径，也可点「浏览…」选择。",
  "settings.x11.placeholder": "如 C:\\Program Files\\VcXsrv\\vcxsrv.exe",
  "settings.x11.browse": "浏览…",
  "settings.x11.exeFilter": "可执行文件",

  // ===== 设置页：快捷键 =====
  "settings.shortcuts.noteFormat":
    "格式为修饰键 + 主键，如 <code>Ctrl+Shift+P</code>；留空表示禁用该快捷键。",
  "settings.shortcuts.noteFixed":
    "左侧 Dock 图标固定快捷键（不可配置）：<code>Alt+Shift+S</code> 连接管理、<code>Alt+Shift+F</code> 文件管理、<code>Alt+Shift+Q</code> 搜索、<code>Alt+Shift+D</code> SSH 密钥、<code>Alt+Shift+C</code> 快速命令、<code>Alt+Shift+H</code> 命令历史、<code>Alt+Shift+M</code> 资源监控、<code>Alt+Shift+E</code> 文件穿梭；「打开设置」在下方单独配置（默认 <code>Alt+,</code>）。",
  "settings.shortcuts.noteShell":
    "终端保留的 shell 控制键（如 <code>Ctrl+C</code> 中断、<code>Ctrl+D</code> EOF、<code>Ctrl+Z</code> 挂起、<code>Ctrl+R</code> 反向搜索）若被设为应用快捷键，对应控制字节将永不送达 shell，设置页会标红提示。",
  "settings.shortcut.commandPalette.name": "命令中心",
  "settings.shortcut.commandPalette.desc":
    "呼出命令中心（搜索命令 / 主机 / 会话 / 历史命令；默认 Ctrl+Shift+P，也可点击标题栏搜索框）。",
  "settings.shortcut.openSettings.name": "打开设置",
  "settings.shortcut.openSettings.desc": "打开本设置页。默认键位是 Alt 加逗号（Ctrl+, 在 Windows 上常被输入法抢占）；自定义时主键为逗号也按此格式写。",
  "settings.shortcut.search.name": "搜索",
  "settings.shortcut.search.desc": "打开搜索面板并聚焦搜索框；无终端时面板显示占位提示。",
  "settings.shortcut.newTerminal.name": "新建会话",
  "settings.shortcut.newTerminal.desc": "在当前主机下新建一个会话；没有活动主机时新建本地终端。",
  "settings.shortcut.copy.name": "复制",
  "settings.shortcut.copy.desc": "复制终端选区（终端内 Ctrl+C 是中断信号，故默认 Ctrl+Shift+C）。",
  "settings.shortcut.paste.name": "粘贴",
  "settings.shortcut.paste.desc": "粘贴剪贴板内容到终端（多行粘贴按行发送）。",
  "settings.shortcut.clearScreen.name": "清屏",
  "settings.shortcut.clearScreen.desc": "清空当前终端的可见区与回滚历史，并向 shell 发送 Ctrl+L 重绘提示符。",
  "settings.shortcut.closeTab.name": "关闭当前 tab",
  "settings.shortcut.closeTab.desc": "关闭终端 tab 并清理对应会话（默认 Ctrl+W、Alt+Q）。",
  "settings.shortcut.nextMainTab.name": "下一个主标签",
  "settings.shortcut.nextMainTab.desc":
    "切换到标题栏的下一个主机标签（同一主机的会话归为一个主标签）。",
  "settings.shortcut.prevMainTab.name": "上一个主标签",
  "settings.shortcut.prevMainTab.desc": "切换到标题栏的上一个主机标签。",
  "settings.shortcut.nextTab.name": "下一个子标签",
  "settings.shortcut.nextTab.desc":
    "在当前主机内切换到下一个会话标签（分屏时同主机的标签也计入）。",
  "settings.shortcut.prevTab.name": "上一个子标签",
  "settings.shortcut.prevTab.desc": "在当前主机内切换到上一个会话标签。",
  "settings.shortcut.selectAll.name": "全选",
  "settings.shortcut.selectAll.desc": "选中当前终端可见区域的全部内容（不含回滚历史）。",
  "settings.shortcut.conflict": "{combo} 已被「{others}」占用",
  "settings.shortcut.conflictOthersSep": "、",
  "settings.shortcut.conflictSummary": "检测到 {count} 处快捷键冲突：{list}",
  "settings.shortcut.conflictNote":
    "同一组合键被多个动作占用时只有先匹配的那个生效；被系统或其他软件占用的组合键不会传到本应用，无法自动检测，若按下没有反应请在此改键。",

  // ===== 快捷键冲突提示（固定项名称 + 启动气泡） =====
  "shortcut.fixed.leftSidebar": "主侧栏",
  "shortcut.fixed.rightSidebar": "辅助侧栏",
  "shortcut.fixed.activityBar": "活动栏",
  "shortcut.fixed.layout": "三栏布局切换",
  "shortcut.fixed.timestamps": "时间戳",
  "shortcut.fixed.shellKeys": "终端 shell 控制键",
  "shortcut.toast.title": "检测到 {count} 处快捷键冲突",
  "shortcut.toast.desc": "与终端保留控制键或应用内其他动作冲突，可能无法生效：{list}。可在设置 → 快捷键中改键。",
  "shortcut.toast.action": "去设置",
  "shortcut.toast.close": "关闭提示",

  // ===== 设置页：AI 助手 =====
  "settings.ai.title": "AI 助手（OpenAI 兼容）",
  "settings.ai.note":
    "在终端中按唤起快捷键进入 AI 模式：当前提示符行显示机器人图标，输入内容直接发送给大模型，返回的命令需确认后才会写入终端。内置提示词围绕「自然语言描述 → 可直接执行的命令」定制，只输出命令本身与必要说明。",
  "settings.ai.baseUrl.name": "接口地址",
  "settings.ai.baseUrl.desc":
    "必填，留空则 AI 功能不可用。填到 <code>/v1</code> 即可，调用时会自动追加 <code>/chat/completions</code>。例如 OpenAI：<code>https://api.openai.com/v1</code>；Ollama：<code>http://127.0.0.1:11434/v1</code>。",
  "settings.ai.model.name": "模型",
  "settings.ai.model.desc":
    "必填，留空则 AI 功能不可用。模型名需与服务端一致，如 <code>gpt-4o-mini</code>、<code>qwen2.5-coder</code>。",
  "settings.ai.apiKey.name": "API Key",
  "settings.ai.apiKey.desc": "加密保存在本机，不写入 <code>config.yaml</code>；本地无鉴权服务可留空。",
  "settings.ai.apiKey.empty": "未设置（本地服务可留空）",
  "settings.ai.apiKey.loading": "读取中…",
  "settings.ai.apiKey.save": "保存密钥",
  "settings.ai.apiKey.saved": "已保存到本机加密存储",
  "settings.ai.apiKey.cleared": "已清除密钥（本地服务通常无需鉴权）",
  "settings.ai.apiKey.loadFailed": "读取密钥失败：{msg}",
  "settings.ai.apiKey.saveFailed": "保存失败：{msg}",
  "settings.ai.temperature.name": "采样温度",
  "settings.ai.temperature.desc": "0-2，越低越稳定；生成命令建议 0-0.3。",
  "settings.ai.maxTokens.name": "最大输出 token",
  "settings.ai.maxTokens.desc": "0 表示不传该字段；部分本地服务要求必填。",
  "settings.ai.commitFormat.name": "提交信息格式",
  "settings.ai.commitFormat.desc":
    "git AI 生成提交信息后按此模板拼装：<code>{msg}</code>=AI 生成的信息，<code>{id}</code>=功能号。例：<code>{msg} [{id}]</code>；留空等同 <code>{msg}</code>；省略 <code>{msg}</code> 时 AI 信息追加在末尾。",
  "settings.ai.commitIssue.name": "默认功能号",
  "settings.ai.commitIssue.desc":
    "提交气泡里预填的功能号（工单号），当次可改；留空时模板中的 <code>{id}</code> 与空括号一起省略。",
  "settings.ai.commitIssue.placeholder": "例如 ABC-123",
  "settings.ai.test.name": "连接测试",
  "settings.ai.test.desc": "发送一条极短请求，验证地址、密钥与模型是否可用。",
  "settings.ai.test.run": "测试连接",
  "settings.ai.test.running": "测试中…",
  "settings.ai.shortcut.name": "AI 模式快捷键",
  "settings.ai.shortcut.desc":
    "在终端中按下该组合键，会在当前提示符行进入 AI 模式；输入内容发给大模型而非 shell。返回命令后 <code>Enter</code> 执行、<code>Tab</code> 插入到命令行、<code>Esc</code> 取消。",

  // ===== 设置页：系统集成 =====
  "settings.system.rightMenu.name": "资源管理器右键菜单",
  "settings.system.rightMenu.desc":
    "在文件夹或其空白处右键显示「在此目录打开 MyTermBuddy」；点击后在当前窗口新建终端 tab，并直接以该目录为起始工作目录。",
  "settings.system.rightMenu.toggle": "启用/禁用右键菜单",
  // 数据目录：配置、数据库与加密机密的位置
  "settings.system.dataDir.name": "数据目录",
  "settings.system.dataDir.desc":
    "配置文件、数据库与加密凭据的存放位置。修改后重启应用生效；原目录数据不会自动搬移，需要时请手动复制。",
  "settings.system.dataDir.portable":
    "当前为绿色版，数据固定存放在可执行文件旁的 .config 目录，随程序一起搬移。",
  "settings.system.dataDir.pick": "选择数据目录",
  "settings.system.dataDir.browse": "浏览",
  "settings.system.dataDir.save": "保存",
  "settings.system.dataDir.saved": "已保存，重启应用后生效",
};

/** 英文文案：键与中文一一对应（缺键时回退中文） */
const baseEn: Record<string, string> = {
  // ===== Status bar =====
  "statusBar.encoding": "Encoding",
  "statusBar.encodingTip":
    "Click to switch how the current terminal output is decoded (the screen is re-rendered with the new charset)",
  "statusBar.encodingDisabled": "No terminal session to switch encoding for",
  "statusBar.encodingMenuTitle": "Display encoding",
  "statusBar.encodingMenuHint":
    "Encoding is per session; switching re-decodes and re-renders the recent screen with the chosen charset",
  "statusBar.language": "Language",
  "statusBar.localeName": "English",
  "statusBar.languageTip": "Click to switch the interface language",
  "statusBar.languageMenuTitle": "Language",
  "statusBar.activeSession": "Active session",
  "statusBar.broadcast": "Broadcast",
  "statusBar.broadcastOn": "On",
  "statusBar.broadcastOff": "Off",
  "statusBar.broadcastTip":
    "Start broadcasting: pick one or more target sessions; typed commands are written to all of them",
  "statusBar.broadcastTipOn": "Broadcasting to {count} target(s) — click to open the broadcast view",
  "statusBar.aiMode": "AI mode",
  "statusBar.aiModeOn": "AI mode · on",
  "statusBar.aiModeTip":
    "Enter / leave AI mode: describe a command in natural language in the current terminal (shortcut is configurable)",
  "statusBar.aiModeDisabled": "No terminal session available — open a terminal first",
  "statusBar.connectedHosts": "Connected hosts",
  "statusBar.none": "None",

  // ===== Title bar =====
  "titleBar.about": "About MyTermBuddy",
  "titleBar.menu": "Application menu",
  "titleBar.menu.commandPalette": "Command center",
  "titleBar.menu.settings": "Settings",
  "titleBar.menu.checkUpdate": "Check for Updates",
  "titleBar.menu.quit": "Quit MyTermBuddy",
  "titleBar.showActivityBar": "Show activity bar",
  "titleBar.hideActivityBar": "Hide activity bar",
  "titleBar.showLeftSidebar": "Show primary sidebar",
  "titleBar.hideLeftSidebar": "Hide primary sidebar",
  "titleBar.showRightSidebar": "Show secondary sidebar",
  "titleBar.hideRightSidebar": "Hide secondary sidebar",
  "titleBar.minimize": "Minimize",
  "titleBar.maximize": "Maximize",
  "titleBar.restore": "Restore",
  "titleBar.close": "Close",

  // ===== Panel titles =====
  "panel.sessions.title": "Connections",
  "panel.file-tree.title": "File Manager",
  "panel.quick-commands.title": "Quick Commands",
  "panel.search.title": "Search",
  "panel.command-history.title": "Command History",
  "panel.settings.title": "Settings",
  "panel.feedback.title": "Feedback",
  "panel.ssh-keys.title": "SSH Keys",
  "panel.resource-monitor.title": "Resource Monitor",
  "panel.dir-compare.title": "File Shuttle",
  "activityBar.tooltip": "{name} ({shortcut})",
  "activityBar.needTerminal": "Open a terminal session first",
  "activityBar.needTerminalFromSettings": "The settings tab is active — return to the terminal first",
  "activityBar.needTerminalForMonitor":
    "The resource monitor follows the active terminal — open a local or SSH terminal first",
  "activityBar.dock.title": "Dock position",
  "activityBar.dock.left": "Dock on the left",
  "activityBar.dock.right": "Dock on the right",

  // ===== Side panel =====
  "sidePanel.newCommand": "New command",
  "sidePanel.newGroup": "New group",
  "sidePanel.collapseAll": "Collapse all",
  "sidePanel.expandAll": "Expand all",
  "sidePanel.unknown": "Unknown panel",

  // ===== Welcome page =====
  "welcome.desc": "Connect to a remote host, or open a local terminal to get started",
  "welcome.tabTitle": "Welcome",
  "welcome.addHost": "Add host (SSH)",
  "welcome.newTerminal": "New local terminal",
  "welcome.item.newTerminal": "New session",
  "welcome.item.commandPalette": "Command palette",
  "welcome.item.search": "Search content",
  "welcome.item.settings": "Open settings",
  "welcome.item.aiMode": "AI mode",
  "welcome.item.toggleSidebar": "Toggle primary sidebar",
  "welcome.item.toggleSidebarTitle": "Ctrl+B: show/hide the primary sidebar",
  "welcome.combos": "Available combos: {list}",
  "welcome.foot": "Shortcuts can be changed in Settings (Ctrl+B is fixed)",

  // ===== Settings: shell =====
  "settings.title": "Settings",
  "settings.navAria": "Settings categories",
  "settings.reset": "Restore defaults",
  "settings.saveError": "Save failed: {msg}",
  "settings.saveHint": "Settings are saved automatically to ~/.mytermbuddy/config.yaml",
  "settings.section.appearance": "Appearance",
  "settings.section.theme": "Themes",
  "settings.section.terminal": "Terminal",
  "settings.section.search": "Web Search",
  "settings.section.connection": "Connection",
  "settings.section.x11": "X11 Forwarding",
  "settings.section.shortcuts": "Shortcuts",
  "settings.section.ai": "AI Assistant",
  "settings.section.system": "System Integration",

  // ===== Settings: appearance =====
  "settings.language.name": "Interface language",
  "settings.language.desc":
    "Language of the interface text. Applies immediately and is saved to config.yaml; terminal output and backend messages are unaffected.",
  "settings.language.zh": "Simplified Chinese",
  "settings.language.en": "English",
  "settings.uiFont.name": "UI font size (px)",
  "settings.uiFont.desc":
    "Text size for the sidebar, tabs and other UI chrome, 10-24. The terminal font size is set separately below.",
  "settings.termFont.name": "Terminal font size (px)",
  "settings.termFont.desc":
    "Character size in the terminal. The grid is re-measured and the PTY is resized immediately, even inside a running session.",
  "settings.cursorStyle.name": "Cursor style",
  "settings.cursorStyle.desc": "Terminal cursor shape: block, bar or underline.",
  "settings.cursorStyle.block": "Block",
  "settings.cursorStyle.bar": "Bar",
  "settings.cursorStyle.underline": "Underline",
  "settings.cursorBlink.name": "Blinking cursor",
  "settings.cursorBlink.desc":
    "The cursor in the live area blinks every 530 ms; disable to keep it solid.",
  "settings.cursorBlink.toggle": "Toggle cursor blinking",
  "settings.lineNumbers.name": "Line numbers",
  "settings.lineNumbers.desc":
    "Show absolute line numbers (including scrollback) on the left of the terminal; uses a little horizontal space.",
  "settings.lineNumbers.toggle": "Toggle line numbers",
  "settings.timestamps.name": "Timestamps",
  "settings.timestamps.desc":
    "Show when each line arrived on its left, useful for long-running tasks.",
  "settings.timestamps.toggle": "Toggle timestamps",

  // ===== Settings: theme =====
  "settings.theme.note":
    "The color scheme is applied to the UI and the terminal immediately and saved to config.yaml, so it persists across restarts.",
  "settings.theme.use": "Use {name}",
  "settings.theme.previewText": "Term",

  // ===== Settings: terminal =====
  "settings.tabDoubleClick.name": "Double-click on tab / session",
  "settings.tabDoubleClick.desc":
    "What happens when you double-click a tab in the main area or a session in the connection tree. Rename stays available in the context menu regardless of this setting.",
  "settings.tabDoubleClick.duplicate": "Duplicate session (default)",
  "settings.tabDoubleClick.rename": "Rename session",
  "settings.tabDoubleClick.none": "Do nothing",
  "settings.newTabInheritCwd.name": "New tab inherits current directory",
  "settings.newTabInheritCwd.desc":
    "Enabled by default: when opening a new session (\"+\", double-clicking empty tab-bar space, double-clicking a tab, double-clicking a host, Alt+N, the command palette, etc.), the new terminal starts in the current tab's or that host's last known directory; SSH hosts without a record fall back to the host's default start path. Disable to keep the directory recorded when the tab was created.",
  "settings.newTabInheritCwd.toggle": "Toggle new tab inheriting current directory",
  "settings.scrollback.name": "Scrollback lines",
  "settings.scrollback.desc":
    "History lines kept per session (1000-100000); the oldest lines are dropped beyond that. Only new sessions pick up the change.",
  "settings.followCwd.name": "File manager follows terminal directory",
  "settings.followCwd.desc":
    "After cd / Set-Location in the terminal, the file manager switches to the new directory (only when it is accessible). Only single directory commands are detected and script-internal changes are ignored; WSL /mnt paths are not supported yet.",
  "settings.cdFuzzy.name": "Fuzzy cd",
  "settings.cdFuzzy.desc":
    "When enabled, `cd action` matches the closest child directory by four progressively relaxed rules if no directory named action exists: prefix, then substring, then subsequence sharing the same first character, then any subsequence. Matching stops at the first rule that yields candidates, e.g. action resolves to dev_action. Only single-segment relative names in a single cd / Set-Location are handled and ambiguous matches are left untouched. When disabled, the terminal keeps native cd semantics.",
  "settings.suggestMode.name": "Command hint style",
  "settings.suggestMode.desc":
    "How command history and directory candidates are shown while typing: Ghost appends the best match inline after the cursor and also shows the candidate menu below (↑↓ / Alt+J·K cycle, Tab accepts the selection, → accepts the best match); List shows the candidate menu only; Off disables command history / directory / argument suggestions. Password candidates and tied cd directory choices are unaffected.",
  "settings.suggestMode.ghost": "Ghost + candidate menu (default)",
  "settings.suggestMode.list": "List hint",
  "settings.suggestMode.off": "Off",
  "settings.shellEnhancement.name": "Shell enhancement (ble.sh)",
  "settings.shellEnhancement.desc":
    "Automatically source ble.sh for new bash sessions (Git Bash on Windows, bash on Linux / macOS) to get syntax highlighting and enhanced completion. Other shells such as zsh / fish are not supported. While enabled, completion and inline hints for these sessions come from ble.sh, so MyTermBuddy's own command history / directory candidate overlay is turned off to avoid duplicate hints; password candidates are unaffected. Requires blesh in a common location such as the bundled resources/blesh or ~/.local/share/blesh.",
  "settings.diagnostics.name": "Diagnostics log (black box)",
  "settings.diagnostics.desc":
    "Records diagnostic events (frontend cursor/zoom/snapshot and backend window resize, terminal data flow) to investigate cursor misalignment and screen rendering issues. Off by default and zero-cost. The terminal context menu shows \"Mark cursor issue\" and \"Export cursor diagnostics\" only while this is on; after reproducing a problem, use \"Mark cursor issue\" to get the file.",
  "settings.autoCheckUpdate.name": "Check for updates automatically",
  "settings.autoCheckUpdate.desc":
    "Checks AtomGit for a newer release in the background after startup and shows a dialog when one is found; failures are only logged. When disabled, you can still use \"Check for updates\" from the app menu.",
  "settings.copyTrim.name": "Trim trailing whitespace on copy",
  "settings.copyTrim.desc":
    "Trim trailing spaces on each copied line so pasted text carries no extra whitespace.",
  "settings.copyOnSelect.name": "Copy on select",
  "settings.copyOnSelect.desc":
    "Automatically copy text to the clipboard once you select it in the terminal. When disabled, you can still copy manually via the context menu or the copy shortcut.",
  "settings.confirmClose.name": "Confirm closing running sessions",
  "settings.confirmClose.desc":
    "Ask before closing a terminal tab that is still running a command, so a task is not interrupted by accident.",
  "settings.warnRoot.name": "Root privilege warning",
  "settings.warnRoot.desc":
    "Shows a red glow around the main window when an SSH session runs as root. Logging in as root is detected reliably; su - / sudo -i inside a session cannot be detected because the environment is reset. When disabled, nothing is probed or injected and no glow is shown (new connections only).",
  "settings.passwordPromptRules.name": "Custom password prompt rules",
  "settings.passwordPromptRules.desc":
    "When a password prompt appears, a list of saved credentials pops up at the cursor; picking one writes it from the backend directly. Built-in rules already cover sudo / su / ssh / git and Chinese prompts. Add one case-insensitive regex per line, or leave empty to use built-in rules only. Invalid regexes are highlighted and ignored. Changes apply to new terminals.",
  "settings.passwordPromptRules.placeholder": "One regex per line, e.g. ^Enter OTP:",
  "settings.passwordPromptRules.invalid": "Line {lines}: invalid regex, will be ignored",
  "settings.contentHighlight.name": "Content highlighting",
  "settings.contentHighlight.desc":
    "Colors terminal output by meaning: log levels (error/warn/info/debug), numbers and hex, timestamps, IPv4, paths and URLs stand out from plain text for faster log scanning. Only text without an explicit ANSI color is recolored, so colored output such as ls / git diff keeps its own colors; full-screen programs such as vim / top are not affected. Turning it off restores the original colors immediately.",
  "settings.contentHighlight.toggle": "Turn content highlighting on / off",
  "settings.contentHighlightRules.name": "Custom content highlight rules",
  "settings.contentHighlightRules.desc":
    "Each rule is a regex plus a color; matches are drawn in that color and take precedence over built-in categories. Regexes are case-insensitive and run line by line on the UI thread, so avoid backtracking-heavy patterns such as (a+)+. Invalid regexes are highlighted and ignored. Colors follow the current theme for readability.",
  "settings.contentHighlightRules.patternPlaceholder": "Regex, e.g. kube.*failed",
  "settings.contentHighlightRules.patternLabel": "Rule regex",
  "settings.contentHighlightRules.colorLabel": "Rule color",
  "settings.contentHighlightRules.remove": "Remove this rule",
  "settings.contentHighlightRules.add": "Add rule",
  "settings.contentHighlightRules.invalid": "Rule {lines}: invalid regex, will be ignored",
  "settings.defaultShell.name": "Default shell",
  "settings.defaultShell.desc":
    "Shell used for new local terminals; only installed shells are listed (also used when opening from the Explorer context menu).",

  // ===== Settings: external search =====
  "settings.externalSearch.note":
    "After selecting text in the terminal, the context menu gains a \"Search with ...\" entry that opens the results page in your system browser. Pick the search engine here; this is independent of the sidebar Search panel (in-app, line-by-line terminal search).",
  "settings.externalSearch.engine.name": "Search engine",
  "settings.externalSearch.engine.desc":
    "Choosing a common engine fills in the URL template below; you can also edit the URL directly to use a custom engine.",
  "settings.externalSearch.engine.baidu": "Baidu",
  "settings.externalSearch.engine.google": "Google",
  "settings.externalSearch.engine.bing": "Bing",
  "settings.externalSearch.engine.sogou": "Sogou",
  "settings.externalSearch.engine.so360": "360 Search",
  "settings.externalSearch.engine.duckduckgo": "DuckDuckGo",
  "settings.externalSearch.engine.custom": "Custom",
  "settings.externalSearch.url.name": "Search URL",
  "settings.externalSearch.url.desc":
    "{q} is replaced with the selected text (multiple lines are joined into one, truncated beyond 1000 characters). The address must start with http:// or https:// and contain {q}; otherwise the terminal context menu hides the entry.",
  "settings.externalSearch.url.placeholder": "https://www.baidu.com/s?wd={q}",
  "settings.externalSearch.url.invalid":
    "Invalid URL: it must start with http:// or https:// and contain {q}, otherwise the terminal context menu hides the web search entry",
  "settings.externalSearch.preview": "The context menu will show \"Search with <{name}>\"",

  // ===== Settings: connection =====
  "settings.timeout.name": "Connection timeout (s)",
  "settings.timeout.desc":
    "Maximum time to establish an SSH connection before it counts as failed (not applied yet; reserved for a later integration).",
  "settings.keepalive.name": "Keepalive interval (s)",
  "settings.keepalive.desc":
    "0 = no client keepalive; the server's idle policy decides whether the connection is dropped. -1 = keep alive forever (the client sends heartbeats and never disconnects on its own). A positive value = send a heartbeat every N seconds; the connection is closed only after 3 unanswered heartbeats. Range -1..3600, default 0; applies to new connections, reconnect existing sessions to take effect.",

  // ===== Settings: X11 forwarding =====
  "settings.x11.notePrefix": "MyTermBuddy does not bundle an X server (GPL — install it yourself: ",
  "settings.x11.download": "Download VcXsrv 21.1.16.1 (noadmin)",
  "settings.x11.noteSuffix": "). Fill in the vcxsrv.exe path to enable X11 forwarding.",
  "settings.x11.path.name": "X server path (vcxsrv.exe)",
  "settings.x11.path.desc":
    "Full path to the local VcXsrv executable, or pick it with \"Browse…\".",
  "settings.x11.placeholder": "e.g. C:\\Program Files\\VcXsrv\\vcxsrv.exe",
  "settings.x11.browse": "Browse…",
  "settings.x11.exeFilter": "Executables",

  // ===== Settings: shortcuts =====
  "settings.shortcuts.noteFormat":
    "Format is modifiers + key, e.g. <code>Ctrl+Shift+P</code>; leave empty to disable the shortcut.",
  "settings.shortcuts.noteFixed":
    "Fixed shortcuts of the left dock icons (not configurable): <code>Alt+Shift+S</code> Connections, <code>Alt+Shift+F</code> File Manager, <code>Alt+Shift+Q</code> Search, <code>Alt+Shift+D</code> SSH Keys, <code>Alt+Shift+C</code> Quick Commands, <code>Alt+Shift+H</code> Command History, <code>Alt+Shift+M</code> Resource Monitor, <code>Alt+Shift+E</code> File Shuttle. \"Open settings\" is configured separately below (default <code>Alt+,</code>).",
  "settings.shortcuts.noteShell":
    "Shell control keys reserved by the terminal (e.g. <code>Ctrl+C</code> interrupt, <code>Ctrl+D</code> EOF, <code>Ctrl+Z</code> suspend, <code>Ctrl+R</code> reverse search) never reach the shell if bound to an app action; such bindings are highlighted in red.",
  "settings.shortcut.commandPalette.name": "Command palette",
  "settings.shortcut.commandPalette.desc":
    "Open the command palette (commands / hosts / sessions / command history; default Ctrl+Shift+P, or click the search box in the title bar).",
  "settings.shortcut.openSettings.name": "Open settings",
  "settings.shortcut.openSettings.desc":
    "Open this settings page. The default is Alt plus comma (Ctrl+, is often stolen by Windows IMEs); write a comma key as shown here.",
  "settings.shortcut.search.name": "Search",
  "settings.shortcut.search.desc":
    "Open the search panel and focus its input; without a terminal the panel shows a placeholder.",
  "settings.shortcut.newTerminal.name": "New session",
  "settings.shortcut.newTerminal.desc":
    "Open a new session on the current host; falls back to a local terminal when no host is active.",
  "settings.shortcut.copy.name": "Copy",
  "settings.shortcut.copy.desc":
    "Copy the terminal selection (Ctrl+C is the interrupt signal in a terminal, hence Ctrl+Shift+C).",
  "settings.shortcut.paste.name": "Paste",
  "settings.shortcut.paste.desc":
    "Paste clipboard content into the terminal (multi-line text is sent line by line).",
  "settings.shortcut.clearScreen.name": "Clear screen",
  "settings.shortcut.clearScreen.desc":
    "Clear the visible screen and scrollback of the terminal, then send Ctrl+L so the shell repaints the prompt.",
  "settings.shortcut.closeTab.name": "Close current tab",
  "settings.shortcut.closeTab.desc":
    "Close the terminal tab and clean up its session (default Ctrl+W, Alt+Q).",
  "settings.shortcut.nextMainTab.name": "Next main tab",
  "settings.shortcut.nextMainTab.desc":
    "Switch to the next host tab in the title bar (sessions of one host share a main tab).",
  "settings.shortcut.prevMainTab.name": "Previous main tab",
  "settings.shortcut.prevMainTab.desc": "Switch to the previous host tab in the title bar.",
  "settings.shortcut.nextTab.name": "Next sub tab",
  "settings.shortcut.nextTab.desc":
    "Switch to the next session tab of the current host (split panes of the same host count too).",
  "settings.shortcut.prevTab.name": "Previous sub tab",
  "settings.shortcut.prevTab.desc": "Switch to the previous session tab of the current host.",
  "settings.shortcut.selectAll.name": "Select all",
  "settings.shortcut.selectAll.desc":
    "Select everything in the visible terminal area (scrollback not included).",
  "settings.shortcut.conflict": "{combo} is already used by {others}",
  "settings.shortcut.conflictOthersSep": ", ",
  "settings.shortcut.conflictSummary": "Found {count} shortcut conflict(s): {list}",
  "settings.shortcut.conflictNote":
    "When a combo is bound to several actions only the first match fires; combos grabbed by the OS or other apps never reach this app, so they cannot be detected automatically — rebind them here if a key does nothing.",

  // ===== Shortcut conflict hints (fixed names + startup toast) =====
  "shortcut.fixed.leftSidebar": "Primary sidebar",
  "shortcut.fixed.rightSidebar": "Secondary sidebar",
  "shortcut.fixed.activityBar": "Activity bar",
  "shortcut.fixed.layout": "Three-column layout",
  "shortcut.fixed.timestamps": "Timestamps",
  "shortcut.fixed.shellKeys": "terminal shell control keys",
  "shortcut.toast.title": "{count} shortcut conflict(s) detected",
  "shortcut.toast.desc": "These combos conflict with reserved shell keys or other actions and may not work: {list}. Rebind them in Settings → Shortcuts.",
  "shortcut.toast.action": "Open settings",
  "shortcut.toast.close": "Dismiss",

  // ===== Settings: AI assistant =====
  "settings.ai.title": "AI assistant (OpenAI compatible)",
  "settings.ai.note":
    "Press the AI shortcut in a terminal to enter AI mode: the prompt line shows a robot icon, your input goes straight to the model, and returned commands are only written to the terminal after you confirm. The built-in prompt is tailored to turn a natural-language description into a runnable command and outputs only the command with the necessary notes.",
  "settings.ai.baseUrl.name": "Endpoint",
  "settings.ai.baseUrl.desc":
    "Required; AI is unavailable while empty. Fill in up to <code>/v1</code>; <code>/chat/completions</code> is appended automatically. For example OpenAI: <code>https://api.openai.com/v1</code>, Ollama: <code>http://127.0.0.1:11434/v1</code>.",
  "settings.ai.model.name": "Model",
  "settings.ai.model.desc":
    "Required; AI is unavailable while empty. The model name must match the server, e.g. <code>gpt-4o-mini</code> or <code>qwen2.5-coder</code>.",
  "settings.ai.apiKey.name": "API key",
  "settings.ai.apiKey.desc":
    "Encrypted on this machine and never written to <code>config.yaml</code>; leave empty for local services without auth.",
  "settings.ai.apiKey.empty": "Not set (optional for local services)",
  "settings.ai.apiKey.loading": "Loading…",
  "settings.ai.apiKey.save": "Save key",
  "settings.ai.apiKey.saved": "Saved to the local encrypted store",
  "settings.ai.apiKey.cleared": "Key cleared (local services usually need no auth)",
  "settings.ai.apiKey.loadFailed": "Failed to load the key: {msg}",
  "settings.ai.apiKey.saveFailed": "Failed to save: {msg}",
  "settings.ai.temperature.name": "Temperature",
  "settings.ai.temperature.desc":
    "0-2; lower is more deterministic. 0-0.3 is recommended for command generation.",
  "settings.ai.maxTokens.name": "Max output tokens",
  "settings.ai.maxTokens.desc": "0 omits this field; some local services require it.",
  "settings.ai.commitFormat.name": "Commit message format",
  "settings.ai.commitFormat.desc":
    "Template applied to the AI commit message: <code>{msg}</code>=AI text, <code>{id}</code>=issue id. e.g. <code>{msg} [{id}]</code>; empty means <code>{msg}</code>; without <code>{msg}</code> the AI text is appended at the end.",
  "settings.ai.commitIssue.name": "Default issue id",
  "settings.ai.commitIssue.desc":
    "Prefilled issue id (ticket) in the commit bubble; editable per commit. When empty, <code>{id}</code> and its empty brackets are dropped.",
  "settings.ai.commitIssue.placeholder": "e.g. ABC-123",
  "settings.ai.test.name": "Connection test",
  "settings.ai.test.desc":
    "Send a very short request to verify the endpoint, key and model.",
  "settings.ai.test.run": "Test connection",
  "settings.ai.test.running": "Testing…",
  "settings.ai.shortcut.name": "AI mode shortcut",
  "settings.ai.shortcut.desc":
    "Pressing this shortcut in a terminal enters AI mode on the current prompt line, sending input to the model instead of the shell. After a command is returned, <code>Enter</code> runs it, <code>Tab</code> inserts it into the command line and <code>Esc</code> cancels.",

  // ===== Settings: system integration =====
  "settings.system.rightMenu.name": "Explorer context menu",
  "settings.system.rightMenu.desc":
    "Right-click a folder or its background to see \"Open MyTermBuddy here\"; clicking it creates a terminal tab in the current window starting in that directory.",
  "settings.system.rightMenu.toggle": "Enable/disable the context menu",
  // Data directory: where config, database and encrypted secrets live
  "settings.system.dataDir.name": "Data directory",
  "settings.system.dataDir.desc":
    "Where the config file, database and encrypted credentials are stored. Changes take effect after restart; existing data is not moved automatically, copy it manually if needed.",
  "settings.system.dataDir.portable":
    "Portable build: data stays in the .config folder next to the executable and moves with the program.",
  "settings.system.dataDir.pick": "Choose data directory",
  "settings.system.dataDir.browse": "Browse",
  "settings.system.dataDir.save": "Save",
  "settings.system.dataDir.saved": "Saved. Restart the app to apply.",
};

/** 中文总表：外壳/设置页 + 各区域分片 */
const zhCN: Record<string, string> = {
  ...baseZh,
  ...zhPanels,
  ...zhDialogs,
  ...zhTerminal,
  ...zhStores,
};

/** 英文总表：外壳/设置页 + 各区域分片 */
const enUS: Record<string, string> = {
  ...baseEn,
  ...enPanels,
  ...enDialogs,
  ...enTerminal,
  ...enStores,
};

/** 语言缓存键：config.yaml 是权威来源，但首帧 IPC 不可用，这里同步读上次的语言避免中文闪一下 */
const LOCALE_CACHE_KEY = "mytermbuddy:locale";

/**
 * 上次使用的界面语言（同步读 localStorage）。
 * configStore 用它作为首帧的初始值——此时 get_config 还没返回，否则英文界面会先闪一帧中文。
 */
export const readCachedLocale = (): Locale => {
  try {
    return localStorage.getItem(LOCALE_CACHE_KEY) === "en-US" ? "en-US" : "zh-CN";
  } catch {
    return "zh-CN";
  }
};

/** 当前界面语言（响应式；由 setLocale 写入） */
export const locale = ref<Locale>(readCachedLocale());

/**
 * 切换界面语言。非法值按中文处理（config.yaml 里可能出现旧值 / 手写值）。
 * 同时同步 <html lang>（字体回退与无障碍读屏）与 localStorage 缓存（下次启动首帧即为该语言）。
 */
export const setLocale = (lang: string) => {
  locale.value = lang === "en-US" ? "en-US" : "zh-CN";
  if (typeof document !== "undefined") document.documentElement.lang = locale.value;
  try {
    localStorage.setItem(LOCALE_CACHE_KEY, locale.value);
  } catch {
    // WebView 禁用存储时静默降级：只是首帧可能按中文渲染，功能不受影响
  }
};

/**
 * 取文案：读 `locale.value` 建立响应式依赖（在 computed / 模板里调用会随语言切换刷新）。
 * 缺键时先回退中文（保证不出现空文案），再回退键名本身（便于发现漏配的键）。
 * `params` 用于替换文案里的 `{name}` 占位符。
 */
export function t(key: string, params?: Record<string, string | number>): string {
  const table = locale.value === "en-US" ? enUS : zhCN;
  let text = table[key] ?? zhCN[key] ?? key;
  if (params) {
    for (const name of Object.keys(params)) {
      text = text.split(`{${name}}`).join(String(params[name]));
    }
  }
  return text;
}
