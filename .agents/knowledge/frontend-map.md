# 前端地图

## 布局模型

- 窗口为三栏：左侧 Activity Bar + 左栏（主侧栏）+ 主区 + 右栏（辅助侧栏）。左右栏宽度可拖拽调整，每栏最多显示一个面板（VSCode 独占模式）。
- `panelStore` 维护 11 个固定面板，每个面板有 `dockSide`（`left` / `right`）、`active`、`openIn`（`sidebar` / `tab`）：
  - 侧栏型（`sidebar`）：`sessions`（连接管理）、`file-tree`（文件管理）、`search`、`quick-commands`、`command-history`、`resource-monitor`、`data-ferry`、`ssh-keys`。
  - 主区标签型（`tab`）：`settings`、`dir-compare`（文件穿梭）、`feedback`；复用标题栏主机标签区域，显示期间收起两侧栏，不可 dock 到侧栏。
- 面板顺序以 `panelStore.ts` 中 `PANEL_SHORTCUTS` 与面板定义为准；隐藏面板不渲染。
- 主区由 `paneStore` 管理二叉树分屏：叶子 `PaneLeaf` 持有若干 tab（终端会话 tab 或页面型 tab 如设置、文件穿梭），分裂节点 `PaneSplit` 按 `horizontal`（左右）/ `vertical`（上下）与 `ratio` 排布；拆分即把 tab 所在 leaf 替换为 split，关闭清空 leaf 时自动收缩。
- 布局快照（活动栏侧、三栏显隐、左右栏宽度、侧栏面板归属与激活）防抖后经 `set_ui_layout` 写入 `myterm.db` 的 `ui_layout`，下次启动由 `get_ui_layout` 读回。

## Pinia Store（`frontend/src/stores/`）

| Store | 职责 |
| --- | --- |
| `paneStore.ts` | 主区 pane 树、终端 tab 与页面 tab、活动 pane/tab、分屏拆分与关闭、全局跨 pane 标签切换 |
| `sessionStore.ts` | 主机与会话视图模型：消费 `session-list`，主机分组、状态、当前选中主机与活动会话联动 |
| `configStore.ts` | 应用配置前端镜像：`load()` 从 `get_config` 读取，变更后 `set_config` 持久化并应用到主题、语言、字号、快捷键 |
| `panelStore.ts` | 固定面板 dock 状态、显隐、宽度、布局快照持久化、`PANEL_SHORTCUTS` 固定映射、更新信息 |
| `termRegistry.ts` | 终端非响应式注册表：当前可见终端的只读文本、字符标记、cwd 等，供面板与快捷键读取 |
| `commandHistoryStore.ts` | 命令历史、按 pane 建议与一键重新执行、历史提示前缀匹配 |
| `quickCommandStore.ts` | 快速命令分组与条目（SQLite 读写）、发送到活动终端 |
| `dirCompareStore.ts` | 文件穿梭：左右独立的端点/路径/条目/加载状态（各带 generation）、递归对比结果、传输与冲突处理、`dir-compare-transfer-*` 订阅 |
| `ferryStore.ts` | 数据摆渡：源与多目标准备、开始/取消/释放、`ferry-*` 事件订阅与进度聚合 |
| `aiStore.ts` | AI 模式：输入栏状态、流式回复（`ai-stream`）、在终端展示与执行建议 |
| `gitAiStore.ts` | `git commit` 时 AI 提交信息气泡状态与动作 |
| `pinnedStore.ts` | 固定连接快照；新窗口启动时按快照自动恢复 |
| `sshKeysStore.ts` | SSH 密钥与凭据对列表、生成/导入/删除/推送 |

## 组件（`frontend/src/components/`）

| 组件 | 职责 |
| --- | --- |
| `App.vue` | 外壳装配、三栏布局、全局快捷键（捕获阶段）、全局事件监听与全局弹窗挂载 |
| `TitleBar.vue` | 无边框标题栏：窗口控制按钮、应用菜单、命令中心入口、主机标签栏、布局开关（`Ctrl+B` 系列） |
| `ActivityBar.vue` | 活动栏面板图标、点击切换、拖拽 dock 到另一栏 |
| `SidePanel.vue` | 侧栏容器：标题、面板 dock 切换、宽度拖拽、面板内容插槽 |
| `MainArea.vue` | 主区 pane 树渲染、空态欢迎页、页面型 tab 视图切换 |
| `PaneView.vue` | 单个 pane：子标签栏、终端或页面内容、拖拽分屏、右键菜单与标签颜色色板 |
| `SplitBar.vue` | 分屏与侧栏宽度分割条 |
| `TerminalCanvas.vue` | 终端 Canvas 2D 渲染、键盘/输入法/粘贴处理、选区与滚动、右键菜单、命令提示与 AI 提示栏 |
| `TerminalCanvas.vue` 配套 | `RootWarningOverlay.vue`（root 警告遮罩）、`X11MissingDialog.vue`（X11 缺失提示）、`GitAiToast.vue`（AI 提交气泡）、`BroadcastBar.vue`（群发输入栏） |
| `SessionPanel.vue` / `GroupTree.vue` / `NewHostDialog.vue` | 会话管理双层面板（主机列表 + 会话详情）、主机分组树、新建主机对话框 |
| `SftpPanel.vue` | 文件管理：本地/SFTP 目录树、文件操作、远程编辑冲突提示 |
| `SshKeysPanel.vue` | SSH 密钥与凭据对管理 |
| `SearchPanel.vue` | 终端缓冲区搜索面板 |
| `CommandHistoryPanel.vue` | 命令历史面板 |
| `QuickCommandsPanel.vue` | 快速命令面板 |
| `ResourceMonitorPanel.vue` | 资源监控面板（绑定活动会话，群发时隐藏） |
| `DataFerryPanel.vue` / `FerryBrowseDialog.vue` | 数据摆渡面板与路径浏览对话框 |
| `DirComparePanel.vue` | 文件穿梭面板：左右双栏浏览与对比、中间对比/穿梭按钮、右键复制到另一侧 |
| `BroadcastView.vue` / `BroadcastTargetDialog.vue` | 群发主区网格视图与目标选择对话框 |
| `SettingsPage.vue` / `FeedbackPage.vue` | 主区标签型页面：设置中心（含外观、终端、快捷键、文件穿梭等分组）、反馈页 |
| `CommandCenter.vue` / `ShortcutConflictToast.vue` / `StatusTips.vue` | 标题栏命令中心、快捷键冲突提示、标题栏提示轮播 |
| `StatusBar.vue` | 状态栏：编码切换、界面语言、活动会话、群发状态、AI 模式入口 |
| `AboutDialog.vue` / `UpdateDialog.vue` | 关于对话框、更新提示对话框 |
| `WelcomeView.vue` | 无打开 tab 时的欢迎页 |
| `icons.ts` | 面板与功能 SVG 图标定义 |

## 工具层（`frontend/src/lib/`）

| 文件 | 职责 |
| --- | --- |
| `commands.ts` | 命令中心命令集合（`useCommandItems`），`run()` 直接调用 store / invoke |
| `shortcuts.ts` | 快捷键字符串归一化、组合匹配与环境判断 |
| `shortcutConflicts.ts` | 快捷键冲突检测（与默认键位、shell 键位比对） |
| `statusTips.ts` | 状态栏 / 标题栏提示轮播文案，按 shell 过滤 |
| `panelFocus.ts` | 面板聚焦请求（打开面板后定位输入焦点） |
| `overlayScrollbar.ts` | 自绘滚动条 |
| `fastTooltip.ts` | 轻量 tooltip |
| `escClose.ts` | Esc 关闭浮层工具 |
| `historyTrie.ts` | 历史提示前缀匹配 |
| `feedbackShots.ts` | 反馈截图捕获 |
| `cursorTrace.ts` | 前端诊断事件采集，批量推送 `trace_batch` |
| `i18n.ts` + `i18n/{zh,en}-{panels,dialogs,terminal,stores}.ts` | 轻量文案字典：`zhCN` 为源语言，`enUS` 一一对应；`t()` 按当前 locale 取值，缺键回退中文再回退键名；`{name}` 占位替换；设置页与 `configStore.apply()` 切换即时生效 |

## 主题（`frontend/src/theme/`）

- `theme.ts`：主题预设（`ThemePreset`：`ui` 语义色 + `TermTheme` 终端 16 色板 + `mode: "dark" | "light"`）；切换主题只改 `:root` CSS 变量，终端 Canvas 读取结构化色板重绘。
- `bootTheme.ts`：启动底色预写入，避免浅色主题启动闪深色。
- `nerdIcons.ts` / `nerd-font.css`：文件类型 Nerd Font 图标映射与字体声明（字体文件在 `frontend/src/assets/fonts/`）。

## 快捷键机制

| 类别 | 实现位置 | 说明 |
| --- | --- | --- |
| 可配置 | `configStore.shortcuts`（Rust `ShortcutConfig`，默认值见 `src/config.rs`） | 设置页「快捷键」分组可改，存 `config.yaml`；空字符串表示禁用 |
| 固定面板切换 | `panelStore.ts` 的 `PANEL_SHORTCUTS` | `Alt+Shift+字母` 映射到侧栏/标签型面板 |
| 硬编全局 | `App.vue` 捕获阶段（如 `Alt+T` 时间戳、`Alt+F1` 三栏、`Alt+1..8` 命令提示）与 `TitleBar.vue`（`Ctrl+B` 系列布局开关） | 不可在设置页修改，改动需同步 `docs/KEYMAP.md` |
| 提示型 | `statusTips.ts` | shell 自身默认键位，只在提示栏展示，应用不拦截 |

任何快捷键新增、修改、删除前先读 `docs/KEYMAP.md` 核对现有键位与 shell 默认键位；有冲突先与用户确认。
