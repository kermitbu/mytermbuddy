# 前端地图

## 布局模型

- 窗口为三栏：左侧 Activity Bar + 左栏（主侧栏）+ 主区 + 右栏（辅助侧栏）。左右栏宽度可拖拽调整，每栏最多显示一个面板（VSCode 独占模式）。
- `panelStore` 维护 10 个固定面板，每个面板有 `dockSide`（`left` / `right`）、`active`、`openIn`（`sidebar` / `tab`）：
  - 侧栏型（`sidebar`）：`sessions`（连接管理）、`file-tree`（文件管理）、`search`、`quick-commands`、`command-history`、`resource-monitor`、`ssh-keys`。
  - 主区标签型（`tab`）：`settings`、`dir-compare`（文件穿梭）、`feedback`；复用标题栏主机标签区域，显示期间收起两侧栏，不可 dock 到侧栏。
- 面板顺序以 `panelStore.ts` 中 `PANEL_SHORTCUTS` 与面板定义为准；隐藏面板不渲染。
- 主区由 `paneStore` 管理二叉树分屏：叶子 `PaneLeaf` 持有若干 tab（终端会话 tab 或页面型 tab 如设置、文件穿梭），分裂节点 `PaneSplit` 按 `horizontal`（左右）/ `vertical`（上下）与 `ratio` 排布；拆分即把 tab 所在 leaf 替换为 split，关闭清空 leaf 时自动收缩。
- 布局快照（活动栏侧、三栏显隐、左右栏宽度、侧栏面板归属与激活）防抖后经 `set_ui_layout` 写入 `mytermbuddy.db` 的 `ui_layout`，下次启动由 `get_ui_layout` 读回。

## Pinia Store（`frontend/src/stores/`）

| Store | 职责 |
| --- | --- |
| `paneStore.ts` | 主区 pane 树、终端 tab 与页面 tab、活动 pane/tab、分屏拆分与关闭、全局跨 pane 标签切换；`hostTabGroups` 先按 pane 树视觉顺序分组、再按 `hostTabOrder` 覆盖排序，`moveHostTab` / `closeHostGroups` 供标题栏主机标签拖拽与右键批量关闭使用；`resolveLiveCwd` 按平台取当前目录（unix 现查 `/proc` 进程 cwd、Windows 仅 PEB 类 shell 采信），`openDefaultTerminal` 等新建入口按主机取 `getHostCwd` 继承起始目录 |
| `sessionStore.ts` | 主机与会话视图模型：消费 `session-list`，主机分组、状态、当前选中主机与活动会话联动；`openHostNewTab` 为同主机新会话带上该主机上次目录（SSH 仅接受 POSIX 绝对路径）；`exportHostsJson` / `saveHostsExportJson` 封装主机列表 JSON 导出（`host_export_json` / `host_export_save`） |
| `configStore.ts` | 应用配置前端镜像：`load()` 从 `get_config` 读取，变更后 `set_config` 持久化并应用到主题、语言、字号、快捷键 |
| `panelStore.ts` | 固定面板 dock 状态、显隐、宽度、布局快照持久化、`PANEL_SHORTCUTS` 固定映射、更新信息 |
| `termRegistry.ts` | 终端非响应式注册表：当前可见终端的只读文本、字符标记、命令粗体段与命令组、折叠状态（按会话隔离）、cwd 等，供面板与快捷键读取；cwd 分两份：`sessionCwd`（按会话，tab 卸载即清，只由已校验存在的绝对目录写入）与 `hostCwd`（按主机，仅本次运行期、随进程保留），后者供同主机新会话继承起始目录（`getHostCwd`）；`pendingCwdTarget` 暂存面板关闭期间的 cd 目标（同样是绝对目录）；派发前端可取消定位事件 `SEARCH_LOCATE_EVENT`（`detail: { sessionId, lineNo }`，搜索点击时通知折叠画布先展开并定位） |
| `commandHistoryStore.ts` | 命令历史、按 pane 建议与一键重新执行、历史提示前缀匹配 |
| `quickCommandStore.ts` | 快速命令分组与条目（SQLite 读写）、发送到活动终端 |
| `dirCompareStore.ts` | 文件穿梭：页面内多子标签（每个子标签一对主机），子标签内左右独立的端点/路径/条目/选择集/加载状态（各带 generation）、同步进入开关、左右独立的隐藏文件开关（localStorage 持久化，`browse` 只在展示层过滤 `hidden`；穿梭始终复制隐藏项）、传输与冲突处理（`shuttle` 把选中项拆成文件 `relPaths` 与目录 `dirPaths` 下发，目录与软链由后端按目标端能力递归/建链）、目标侧刷新（复制中按 `LIVE_REFRESH_INTERVAL_MS` 节流以 `browse({ silent: true })` 静默重列落点目录，结束后 `refreshAfterTransfer` 再刷一次；目标栏已离开落点或在途列目录时跳过）、完成提示按 `files`/`links`/`skipped` 组合四选一、按 transferId 派发 `dir-compare-transfer-*` |
| `aiStore.ts` | AI 模式：输入栏状态、流式回复（`ai-stream`）、在终端展示与执行建议 |
| `gitAiStore.ts` | `git commit` 时 AI 提交信息气泡状态与动作 |
| `pinnedStore.ts` | 固定连接快照；新窗口启动时按快照自动恢复 |
| `sshKeysStore.ts` | SSH 密钥与凭据对列表、生成/导入/删除/推送、密码库 JSON 导出（`exportJson` / `saveExportJson`） |

## 组件（`frontend/src/components/`）

| 组件 | 职责 |
| --- | --- |
| `App.vue` | 外壳装配、三栏布局、全局快捷键（捕获阶段）、全局事件监听与全局弹窗挂载 |
| `TitleBar.vue` | 无边框标题栏：窗口控制按钮、应用菜单、命令中心入口、主机标签栏、布局开关（`Ctrl+B` 系列）；主机标签（`HostTabs.vue`）可左右拖拽重排（顺序存 `paneStore.hostTabOrder`，仅运行期有效、重启按会话顺序重新推导），右键菜单提供关闭 / 关闭其他 / 关闭左侧 / 关闭右侧并激活被右键标签，首尾与唯一标签时隐藏对应项 |
| `ActivityBar.vue` | 活动栏面板图标、点击切换、拖拽 dock 到另一栏 |
| `SidePanel.vue` | 侧栏容器：标题、面板 dock 切换、宽度拖拽、面板内容插槽 |
| `MainArea.vue` | 主区 pane 树渲染、空态欢迎页、页面型 tab 视图切换 |
| `PaneView.vue` | 单个 pane：子标签栏、终端或页面内容、拖拽分屏、右键菜单与标签颜色色板（色板为标签专用高饱和色值，标签背景按 78%/90%/100% 掺色，前景按标签色相对亮度自动取近黑 / 近白）；子标签右键菜单支持关闭当前 / 关闭其他标签页 / 关闭右侧标签页（后两项按 `barTabs` 可见同主机标签计算、无可关目标时隐藏，逐个复用 `closeTabAndSession` 同步释放后端会话）；「+」新建子标签沿用源会话目录与标签色，但标题取主机默认名重新编号（不复制自定义标题），双击空白与右键「复制标签页」仍沿用原标题；子标签条样式取自 `tab-bar-shared.css`、滚动行为取自 `lib/tabBarScroll.ts` |
| `SplitBar.vue` | 分屏与侧栏宽度分割条 |
| `TerminalCanvas.vue` | 终端 Canvas 2D 渲染（右侧预留滚动条 + 换行标识空隙，仅自动折行行在空隙绘制弱化 `↪` 标识；标识为纯 Canvas 叠加不进选区/复制，且复制时自动折行续行直接拼回同一行、真实换行仍保留 `\n`；含内容智能配色：自动折行链拼成逻辑行统一匹配后按物理行裁剪（raw PTY 认 alacritty WRAPLINE，Windows 本地 ConPTY 以满行推断补标），单行/折行片段都只染默认前景/默认背景的 run，已有 ANSI 颜色保持原色，alt-screen 不生效；片段槽位按当前主题解析，切换主题即时跟随）、键盘/输入法/粘贴处理、选区与滚动（`Alt+左键拖拽` 进入列/矩形块选择，跨行固定显示列区间 `[c0,c1)` 高亮并逐行切片复制，双宽字符边界吸附、折行续行独立输出、折叠条与隐藏行不参与）、右键菜单（含复制/粘贴/清屏/搜索/「用 <引擎> 搜索」（外部搜索：仅在有选区且 `config.externalSearchUrl` 合法时出现，选区多行压单空格、1000 字符截断后经 `openUrl` 交系统浏览器打开，引擎名为预设本地化名称或自定义域名）/导出会话文字（系统保存对话框选路径后由后端 `session_export_text` 把完整缓冲区写成 UTF-8 纯文本，结果用左下角轻提示展示、2.6s 自动消失）/折叠/展开当前与全部命令；「搜索」复用 `panelStore` + `requestPanelFocus("search")` 展开侧栏搜索面板并聚焦输入框，面板已打开时只重新聚焦不收起）、命令输出折叠虚拟视图、命令提示与 AI 提示栏（`suggestMode` 三选一：`ghost` 默认行内幽灵文字 + 下拉候选同时展示（fish 风格），`list` 仅候选列表，`off` 关闭命令历史/目录/参数建议且不影响密码候选与 cd 并列选择；本地与 SSH 远程的 cd / 路径参数补全走 Rust `completion_complete`（150ms 防抖、requestId 竞态过滤），候选带目录/文件图标与颜色区分、加载转圈与空结果态，远程命中缓存先渲染再由 `completion-updated` 事件原地刷新/分片追加；隐藏条目按末段是否以 `.` 开头判定（`cd .co`、`cd ~/config/.` 提示隐藏项，空参不列，无设置开关）；候选可见时 Tab 先补公共前缀再接受选中项，采用目录候选（替换值以 `/` 结尾，本地与 SSH 同一分支）后不收起浮层、按新前缀立刻续接下一层子目录，历史命令与文件候选仍收起，无候选时透传 shell；`suggestHiddenFiles` 控制隐藏条目；幽灵文字保留续写空格，提示可见时在提示层补画一枚与设置一致的光标，避免画布光标被续写文本盖住）、密码提示候选（订阅 `password-prompt`，候选显示唯一名称即凭据 id 而非用户名以避免重名，采用后调 `credential_fill_password` 由后端写入）、候选浮层在 Shell 增强（`shellEnhancement`，本地 bash / Git Bash）会话关闭以免与 ble.sh 重复、模糊 cd（`cdFuzzyMatch`，基准目录优先取进程真实 cwd——Linux `/proc`、Windows CMD/PowerShell PEB，其余回退按键推算；基准未知时不拼根目录、列目录失败不缓存以便重试；候选目录清单复用 cd 补全缓存（只含目录、已按 shell 翻译路径），SSH 解析等待上限放宽到 800ms、回显滞后时用「画面 + 按键缓冲」合成完整命令参与改写判断（按过 Tab 则保守放弃改写）；最高分并列时弹「选一个目录」浮层，Esc 按原文执行）、参数级补全（第二词起按「首词命令 + 参数」历史频次提示，复用同一套候选浮层与键位）、路径插入（订阅 `PATH_INSERT_EVENT` 与 `.term-body` 私有 MIME 拖放，按 shell 引号规则写到光标处、不发回车） |
| `TerminalCanvas.vue` 配套 | `RootWarningOverlay.vue`（root 警告遮罩）、`X11MissingDialog.vue`（X11 缺失提示）、`GitAiToast.vue`（AI 提交气泡）、`BroadcastBar.vue`（群发输入栏） |
| `SessionPanel.vue` / `GroupTree.vue` / `NewHostDialog.vue` | 会话管理双层面板（主机列表 + 会话详情）、主机分组树、新建/编辑主机对话框（两列紧凑网格排布：IP+端口、用户名+主机名、分组+备注并排，认证/默认路径/X11/图标/颜色占整行；含 SSH 默认进入路径字段）；主机列表分区标题栏含「导出」按钮（仅当存在远程 SSH 主机时显示）：预览弹窗展示含明文凭据的 JSON，可复制到剪贴板或保存为默认名 `mytermbuddy-hosts.json`，关闭即清空预览，空列表只提示不弹窗 |
| `SftpPanel.vue` | 文件管理：本地/SFTP 目录树、文件操作、右键「插入路径到终端」与拖拽到终端插入路径（本地与远端路径都走终端侧引号规则）、远程编辑冲突提示；跟随终端 cwd：收到 `SESSION_CWD_EVENT`（detail 为终端侧已校验的绝对目录）列目录成功才切换，打开面板时记住的目录不可访问则回退会话起始目录，「重新定位」按「进程 cwd（本机 shell）→ pending → 跟踪值 → 当前目录」逐级尝试且必重新列目录（DEF-70） |
| `SshKeysPanel.vue` | SSH 密钥与凭据对管理；密码库支持新建与二次编辑（编辑时经 `credential_get` 临时回填明文、名称只读，保存复用 `credential_create` 覆盖并保留绑定与创建时间，关闭弹窗即清空明文）、导出 JSON 格式（按凭据分组含绑定主机全部字段；弹窗二次确认 + 明文预览，支持复制到剪贴板或保存为默认名 `mytermbuddy-passwords.json` 的 `.json` 文件，关闭即清空预览，复制条数按凭据项计数）；「标识 ID」文案统一改称「名称」/「Name」 |
| `SearchPanel.vue` | 终端缓冲区搜索面板；收到带 `query` 的聚焦请求时预填搜索框并触发既有防抖搜索（终端右键「搜索」带入选中文本即走这条路径）；点击命中先派发可取消的 `SEARCH_LOCATE_EVENT`，画布受理（命中在折叠区时自动展开所属命令并定位）则不再发 `term_scroll_to`，否则回退后端滚动 |
| `CommandHistoryPanel.vue` | 命令历史面板 |
| `QuickCommandsPanel.vue` | 快速命令面板（含分组、快捷键、命令编辑弹窗） |
| `ResourceMonitorPanel.vue` | 资源监控面板（绑定活动会话，群发时隐藏） |
| `DirComparePanel.vue` | 文件穿梭面板：顶部子标签条（新建/关闭/切换一对主机，样式与滚动行为与会话子标签共用 `tab-bar-shared.css` / `lib/tabBarScroll.ts`；关掉最后一个子标签时 emit `close-panel`，由 `PaneView` 关闭本面板主标签）、左右双栏浏览（列表虚拟滚动；栏头主机下拉未选时显示「请选择主机」占位；每侧一个眼睛图标按钮切换「显示隐藏文件」，选中态用 `is-on` 强调色，状态存 localStorage）、中间同步/穿梭/删除/清空按钮、右键复制到另一侧；底栏无进度时显示操作提示（含「两端主机无需网络互通、文件经本机中转」）；有进度时两行：第一行总体进度条（已完成条目/已发现条目，完成态 100%）+ 百分比 + 传输中的「取消复制」按钮（二次确认后调 `dir_compare_transfer_cancel`），第二行左侧「正在复制」的相对路径（单行省略）与右侧「已完成 x/总数 · 进行中 n · 已用 · 速度」（耗时由 store 的 500ms 计时器驱动），结束后第二行左侧显示「复制完成 / 复制已取消 / 已中止」 |
| `BroadcastView.vue` / `BroadcastTargetDialog.vue` | 群发主区网格视图与目标选择对话框 |
| `SettingsPage.vue` / `FeedbackPage.vue` | 主区标签型页面：设置中心（含外观、主题、终端、外部搜索、连接、系统集成、AI、快捷键等分组；外部搜索分组为引擎下拉「引擎预设 ←→ 网址模板」双向联动 + 网址就地校验，与侧栏搜索面板无关）、反馈页 |
| `CommandCenter.vue` / `ShortcutConflictToast.vue` / `StatusTips.vue` | 标题栏命令中心、快捷键冲突提示、标题栏提示轮播 |
| `StatusBar.vue` | 状态栏：编码切换、界面语言、活动会话、群发状态、AI 模式入口 |
| `AboutDialog.vue` / `UpdateDialog.vue` / `QuickCommandArgsDialog.vue` | 关于对话框、更新提示对话框（发现新版本时附「参与开发」入口：应用内反馈页 / AtomGit 仓库）、快速命令参数（`{{参数:默认值}}`）填写对话框 |
| `WelcomeView.vue` | 无打开 tab 时的欢迎页 |
| `icons.ts` | 面板与功能 SVG 图标定义 |

## 终端命令输出折叠

- 状态：`termRegistry` 维护 `commandGroups`（按命令 `startLine` 升序）与 `foldedGroups`（`sessionId → Set<startLine>`，每会话隔离、不持久化、不新增快捷键）。折叠隐藏区间按下一命令首行计算；最后一条命令隐藏到光标输入行之上（`foldTailEndLine` 用 `inputStartLineNo` 保护自动折行的当前输入，该起点只在光标停在提示符行时才登记，TUI 按键不会污染；alt-screen 进出会复位跟踪），新输出持续并入隐藏区并实时更新收拢提示行的 `N`。命令段文本由 Enter 时从画面还原并逐字校验（`groupHeaderValid`），因此按键缓冲 `lineBuf` 也只在提示符行写入——TUI 里的按键若混入缓冲，下一条命令会被登记成拼串（如 `qss`），折叠因命令头校验失败被静默取消（DEF-12）。
- 视图：`TerminalCanvas.vue` 在折叠态按 `FoldLayout`（虚拟行索引 + `foldViewTop` / `foldPinnedBottom`）渲染与滚动（滚轮 / 滚动条 / 翻页 / 拖拽自动滚屏 / 搜索定位均在虚拟坐标），行数据由快照窗口 + `foldLineCache`（`term_fetch_lines` 批量取回，上限 2048 行缓存、4096 行/次）提供；无折叠时仍走原快照与后端 `display_offset` 路径。折叠标脏后重算布局。视觉为 tree 风格：整屏内容统一右移 `FOLD_INDENT_CELLS`=2 格作左侧标记区（`contentShiftX`，alt-screen 不缩进以保住 TUI 整列宽），标记区内命令行首行画代码块风格的圆角方框按钮——展开态「－」、折叠态「＋」（fgDim，尺寸/线宽按行高换算），命令块的输出行画同竖轴的层级竖线 `│`，无输出可收起的命令（`cd`/`clear`）只留缩进不画按钮；隐藏区间换成一行「描边折线 `└` + 弱化文字 `已折叠 N 行`」的收拢行（不铺整行底色）。竖线只画在命令的输出区间内（最后一条止于当前输入行之上，当前提示符行不画）。点击收拢行或「＋」展开、点「－」折叠，右键菜单提供折叠/展开当前与全部命令。
- 不变式：折叠只改显示，不改后端缓冲；后端在折叠态保持 `display_offset=0`。清屏、进入 alt-screen、resize 重排、SSH 断线/重绑会话、历史缩短与 ring buffer 行号复用（内容指纹变化）自动取消折叠；折叠切换与本地复位会清空 `pendingScroll`，避免跨滚动模式串扰。清屏（DEF-22）另由 `clearRegistrationsForClear` 统一撤销按绝对行号登记的命令组/粗体段、字符高亮、折叠视图与输入跟踪：触发点为快照 `clear_seq` 递增、提交 `clear`/`cls` 命令（覆盖 SSH / 分包清屏帧等后端未识别的场景）及 UI `clearScreen()`，避免旧输出区间把竖线拖到新提示符或截断新命令竖线。
- 交互映射：选区/复制/高亮/命令粗体/搜索高亮按可见行映射（复制仅含可见行），搜索命中隐藏区时自动展开所属命令并定位；整屏文字与各类叠加层统一按 `contentShiftX`（2 格标记区，alt-screen 为 0）右移，`cellFromEvent` 用 `contentShiftCells` 同步扣回，保证点击列/选区/高亮与文字对齐；光标、IME 承载层、补全幽灵文字与 AI 提示符/状态区同样右移；不折叠 alt-screen/TUI。链接交互：Ctrl+悬停 / Ctrl+左键复用 `contentHighlight.ts` 的独立链接表（URL 与本机绝对路径，单行按行指纹缓存；自动折行链按整条逻辑行拼接匹配后裁剪并缓存链上各行及链级全局链接表，续行同样可命中；悬停状态按折行链坐标记录整条链接，所有折行片段同时画主题色下划线，跨折行点击按整条链取完整目标；不受高亮开关与自定义规则影响），`pointer` 光标；alt-screen、鼠标上报、选区/滚动条拖拽时不拦截，命中链接不启动新选区；URL 走 `openUrl`，本机路径走 `local_open`。

## 工具层（`frontend/src/lib/`）

| 文件 | 职责 |
| --- | --- |
| `commands.ts` | 命令中心命令集合（`useCommandItems`），`run()` 直接调用 store / invoke |
| `contentHighlight.ts` | 终端内容智能配色匹配器：按逻辑行匹配日志级别（error/warn/info/debug 整词）、数字/十六进制/百分比、时间戳、IPv4、路径/URL 与自定义正则规则，返回 `[c0,c1,slot]` 片段表；单行走 `getContentSegments`，自动折行链走 `getWrappedContentSegments`（整行拼接匹配一次后按列宽裁剪并缓存链上各行，负整数键与单行键隔离）；均按 `(sessionId, 行内容 FNV 指纹)` 缓存（命中零正则、零分配），规则变化时重编译并清缓存；只输出颜色槽位，主题色由画布解析。另导出终端链接表 `getTerminalLinks` / `getWrappedTerminalLinks` / `getWrappedTerminalLinkSpan` / `getWrappedTerminalLinkTarget` / `dropTerminalLinkCache`（`[c0,c1,kind]`：URL 或本机绝对路径，尾随句读标点裁剪；单行按 `(sessionId, 行内容指纹)` 缓存，自动折行链拼接整条逻辑行匹配后按列宽裁剪并缓存链上各行（负整数键与单行隔离），链级全局链接表存 `rowIndex=-1` 专用键供悬停取整条链接跨度、各折行片段同时下划线，点击时按整条链提取跨折行完整目标；缓存不受高亮总开关与自定义规则影响） |
| `shortcuts.ts` | 快捷键字符串归一化、组合匹配与环境判断 |
| `shortcutConflicts.ts` | 快捷键冲突检测（与默认键位、shell 键位比对） |
| `statusTips.ts` | 状态栏 / 标题栏提示轮播文案，按 shell 过滤 |
| `panelFocus.ts` | 面板聚焦请求（打开面板后定位输入焦点）；`requestPanelFocus(target, query?)` 可携带预填内容，事件 detail 与 pending 记录两条路径都下发（异步挂载的面板靠 `takePanelFocus` 返回 `{ focus, query? }` 消费） |
| `overlayScrollbar.ts` | 自绘滚动条 |
| `tabBarScroll.ts` | 子标签栏横向滚动（溢出箭头显隐、滚轮横滚、激活标签自动滚入可视区），会话子标签栏与文件穿梭子标签栏共用 |
| `fastTooltip.ts` | 轻量 tooltip |
| `externalSearch.ts` | 外部搜索引擎（系统浏览器）预设与网址模板：`SEARCH_ENGINES` 预设（百度 / Google / Bing / 搜狗 / 360 / DuckDuckGo）+ 自定义模板；`isValidSearchUrl`（须 http(s) 且含 `{q}`）、`matchPreset` / `engineName`（命中预设用本地化名称，自定义取域名去 `www.`）、`normalizeSearchQuery`（多行压单空格、去首尾空白、1000 字符截断）、`buildSearchUrl`（只对关键词 `encodeURIComponent`）。配置只有 `externalSearchUrl` 一项，不额外存引擎 id |
| `escClose.ts` | Esc 关闭浮层工具 |
| `historyTrie.ts` | 历史提示前缀匹配 |
| `completion` 相关类型 | `TerminalCanvas.vue` 内置 `CompletionRequest` / `CompletionResponse` / `CompletionUpdate` / `CompletionCandidate`，与 Rust `completion` 模块 camelCase 字段一一对应 |
| `feedbackShots.ts` | 反馈截图捕获 |
| `cursorTrace.ts` | 前端诊断事件采集，批量推送 `trace_batch` |
| `i18n.ts` + `i18n/{zh,en}-{panels,dialogs,terminal,stores}.ts` | 轻量文案字典：`zhCN` 为源语言，`enUS` 一一对应；`t()` 按当前 locale 取值，缺键回退中文再回退键名；`{name}` 占位替换；设置页与 `configStore.apply()` 切换即时生效 |

## 主题（`frontend/src/theme/`）

- `theme.ts`：主题预设（`ThemePreset`：`ui` 语义色 + `TermTheme` 终端 16 色板 + `mode: "dark" | "light"`）；切换主题只改 `:root` CSS 变量，终端 Canvas 读取结构化色板重绘。另含内容高亮自定义规则的色板 `RULE_SWATCHES` 与 `resolveRuleColor`（色板名按主题明暗解析成 CSS 色，`#rrggbb` 原样返回）。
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
