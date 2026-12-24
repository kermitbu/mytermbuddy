# AI 变更记录

本文件只保留最近 30 条记录（新条目置顶）。更早的记录按月归档在 `docs/changelog/`，内容零损失；需要查历史决策时先用下方「归档索引」定位月份，再只读那一个文件，不要整文件读取本文件。

## 2026-12-24 长行右侧留白并显示不可复制的换行标识
- 需求要点：长行内容最右侧顶到滚动条后面，需在右侧留出空隙并显示换行标识；用户补充要求选择复制时自动折行处不插换行、复制结果仍为一行，标识本身也不进入文本。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：`fitCanvas` 计算 `cols` 时扣除左侧 2 格标记区 + 右侧 10px 滚动条 + 1 格换行标识 + 两侧间隙，正文不再溢出到右缘；`draw()` 新增 `drawWrapMark`，仅对 `line.wrapped` 且非 alt-screen 的行在右侧空隙绘制弱化 `↪`（纯 Canvas 叠加、滚动条宽度抽为 `SCROLLBAR_W` 共用）；`copySelection` 相邻自动折行行以空串拼接、真实换行仍用 `\n`，折行首段保留行内空格以免词间空格丢失。
- 约束与权衡：不改后端 VT 折行判定与选区/复制范围规则（`cellFromEvent` 仍按 `snapshot.cols` 封顶，拖过空隙只选到行末列）；`cols` 收缩会触发一次 resize/reflow，属预期；标识绘制仅一次 `fillText`，热路径零 clone；不新增 IPC / 快捷键 / 配置 / 依赖。
- 知识同步：`.agents/knowledge/frontend-map.md` 补右侧留白、`↪` 标识与折行复制口径；其余知识篇目与 `docs/KEYMAP.md` 无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 长行最右列与滚动条间有可见空隙；AC2 仅自动折行行显示弱化 `↪`（未折行行与 alt-screen 不显示）；AC3 跨自动折行行拖选复制为一行、不含 `↪` 与折行 `\n`，真实换行仍保留 `\n`，词间空格不丢失；AC4 行号/时间、折叠、命令粗体、字符高亮、搜索高亮与文字对齐，标识不被覆盖或遮挡。

## 2026-12-24 密码提示候选显示凭据名称，「标识 ID」改称「名称」
- 需求要点：会话提示输入密码时，候选名显示凭据 id 而非可能重复的用户名；同时把「标识 ID」统一改称「名称」/「Name」。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：密码候选 `sug-cmd` 与 tooltip 改用 `c.id`（唯一名称），采用仍按 id 调 `credential_fill_password`。
  - `frontend/src/lib/i18n/zh-terminal.ts`、`en-terminal.ts`：`term.password.itemTitle` 占位符改为 `{id}`。
  - `frontend/src/lib/i18n/zh-panels.ts`、`en-panels.ts`：`sshKeys.idLabel` 由「标识 ID」/「ID」改为「名称」/「Name」（生成密钥 / 导入密钥 / 新建与编辑密码弹窗共用）。
- 约束与权衡：仅改显示文案与 tooltip，不改候选筛选、顺序、数量上限与后端注入逻辑；不新增 IPC / 快捷键 / 依赖；前端仍不接触明文密码。
- 知识同步：`.agents/knowledge/frontend-map.md` 同步密码候选显示名称与「名称」文案；其余知识篇目与 `docs/KEYMAP.md` 无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 两个同用户名不同名称的凭据在密码提示浮层中显示各自 id 且可分别选中填入正确密码；AC2 生成密钥 / 导入密钥 / 新建与编辑密码弹窗标签显示「名称」（英文 Name），无「标识 ID」字样。

## 2026-12-24 已保存密码支持二次编辑
- 需求要点：密码库条目此前只能删除，增加编辑入口以修改用户名与密码；名称（id）保持只读以免主机引用失效，编辑时回填当前明文。
- 关键改动点：
  - `src/secrets.rs`：`credential_create` 按 id 覆盖已存在凭据时保留既有 `bindings` 与 `created_at`，避免二次编辑密码导致绑定或创建时间丢失。
  - `frontend/src/stores/sshKeysStore.ts`：新增 `updateCredential`（复用 `credential_create`）。
  - `frontend/src/components/SshKeysPanel.vue`：密码库条目 hover 新增编辑按钮；`openCredEdit` 经 `credential_get` 临时取回明文回填，复用凭据弹窗（名称只读、编辑态标题区分），`confirmCred` 按态走新建或覆盖，`closeCredModal` 统一清空临时明文。
  - `frontend/src/lib/i18n/zh-panels.ts`、`en-panels.ts`：新增 `sshKeys.editCred`「编辑已保存密码」/「Edit saved password」。
- 约束与权衡：明文仅驻留编辑弹窗临时内存，关闭即清空、不落盘；不新增独立 update IPC 命令（复用 `credential_create` 覆盖语义），不改 SSH 密钥与主机绑定逻辑；不新增快捷键 / 依赖。
- 知识同步：`.agents/knowledge/ipc-and-events.md` 补 `credential_create` 覆盖保留绑定与创建时间、`credential_get` 用途；`.agents/knowledge/frontend-map.md` 补 `SshKeysPanel.vue` 二次编辑；其余知识篇目与 `docs/KEYMAP.md` 无变更。
- 验证：`rustfmt --check src/secrets.rs`、`cargo check`、`cargo clippy --target-dir target/check --all-targets --all-features -- -D warnings`（零 warning）、`cargo test --no-default-features --target-dir target/check`（160 passed / 0 failed / 3 ignored）、`npm --prefix ./frontend run build`（vue-tsc 零 error）均通过。需实机确认：AC1 密码条目 hover 出现编辑按钮，弹窗回填名称（只读）、用户名与当前密码明文；AC2 修改用户名/密码保存后列表与后续密码提示使用新值、名称与绑定不变，取消不修改；AC3 编辑弹窗取消/Esc 后明文不残留。

## 2026-12-24 子标签右键菜单新增「关闭其他标签页」「关闭右侧标签页」
- 需求要点：用户要求在子标签右键菜单增加批量关闭能力；经确认范围为当前可见子标签栏（`barTabs`，同主机可见标签），无对应可关目标时隐藏该项，不跨 pane、不关其他主机隐藏会话。
- 关键改动点：
  - `frontend/src/components/PaneView.vue`：新增 `menuTabBarIndex` / `menuOtherClosable` / `menuRightClosable` 与 `closeTabsFromMenu("others" | "right")`，在「关闭标签页」后按条件渲染两项；批量关闭基于 `barTabs` 快照逐个复用 `closeTabAndSession`（终端 tab 同步 `close_session` + `store.closeTab`），最后收起菜单。
  - `frontend/src/lib/i18n/zh-terminal.ts`、`en-terminal.ts`：补 `term.ctx.closeOthers` / `term.ctx.closeRight` 中英文案。
- 约束与权衡：不新增 IPC / command / event / 配置 / 快捷键 / 依赖，不改 paneStore 签名与终端热路径；逐个调用 `store.closeTab` 的 O(n²) 在子标签数量级（个位数）下可忽略，换来不扩散修改 store；隐藏主机标签不参与批量关闭，避免误关其他主机会话。
- 知识同步：`.agents/knowledge/frontend-map.md` 补 `PaneView.vue` 子标签右键批量关闭；`architecture.md` / `ipc-and-events.md` / `data-and-storage.md` / `development-workflow.md` / `docs/KEYMAP.md` 无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 多个同主机子标签时右键菜单在「关闭标签页」后显示「关闭其他标签页」「关闭右侧标签页」（英文 Close other tabs / Close tabs to the right）；AC2 点「关闭其他标签页」仅留右键目标标签、其余同主机标签及后端会话均关闭且其他主机隐藏标签与其他 pane 不受影响；AC3 点「关闭右侧标签页」保留目标及其左侧、右侧及会话关闭；AC4 仅 1 个可见标签时两项均隐藏，右键最右侧标签时「关闭右侧标签页」隐藏。

## 2026-12-24 终端右键菜单新增「搜索」入口
- 需求要点：用户要求在终端窗体右键菜单中增加搜索入口；经确认采用「打开侧栏搜索面板并聚焦输入框（不自动带入选中文字）」且菜单项始终显示（含 alt-screen）。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：新增 `ctxSearch()`，复用 `panelStore` 面板激活判据（已打开且可见时不调用 `selectPanel`，避免 toggle 收起）与 `requestPanelFocus("search")`，把焦点交给搜索输入框；右键菜单在「复制 / 粘贴 / 清屏」之后新增「搜索」按钮。
  - `frontend/src/lib/i18n/zh-terminal.ts`、`en-terminal.ts`：补 `term.ctxMenu.search` 中英文案「搜索」/「Search」。
- 约束与权衡：不新增 IPC / command / event / 配置 / 快捷键 / 依赖，不改后端搜索逻辑与面板交互，不触碰终端热路径；菜单多一项略增高度；焦点交给搜索框后不抢回终端 IME 承载层。
- 知识同步：`.agents/knowledge/frontend-map.md` 补右键菜单「搜索」入口及聚焦链路；`architecture.md` / `ipc-and-events.md` / `data-and-storage.md` / `development-workflow.md` / `docs/KEYMAP.md` 无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 终端右键菜单中英文均显示「搜索」/「Search」；AC2 点击后侧栏搜索面板展开且输入框聚焦可直接键入关键词搜索；AC3 搜索面板已展开时点击「搜索」保持展开并重新聚焦、不收起；AC4 alt-screen（top/vim）中右键菜单仍可见可点且面板正常打开。

## 2026-12-24 修复输入 `clear`/`cls` 后左侧竖线未重绘（DEF-22）
- 背景/动机：用户反馈在 shell 里输入 `clear` 或 `cls` 时，终端内容已清空，但左侧树形命令输出竖线没有重绘，出现贯穿清屏区到新提示符的长竖线，或清屏后第一条命令的竖线长度不对；UI 清屏快捷键无此问题。
- 根因：命令粗体段与命令组按绝对 `line_no` 登记在 `termRegistry.ts`，只有 UI `clearScreen()` 会清理这些登记；shell 的 `clear`/`cls` 走 PTY 输出，`handleSnapshotFoldTransitions` 仅在 `historyShrank` 时取消折叠、不删命令组。清屏帧未被后端 `is_clear_redraw` 识别时（SSH 远端 `clear`、分包到达、无逐行刷屏变体），`line_no` 继续增长，旧命令组仍校验通过且输出区间终点 `foldTailEndLine(cursorLn)` 随新光标延伸，把刷屏区画成长竖线；即便行号归零，残留旧组也会截断新命令的输出竖线。
- 关键改动点：
  - `src/terminal/mod.rs`：`TermState` 新增 `clear_seq: u32`，`reset_after_clear()` 自增并由 `TermSnapshot` 透出作为清屏权威信号；新增单测 `clear_seq_advances_only_on_clear`（普通输出不递增、清屏重绘帧与 UI 清屏递增）。
  - `frontend/src/components/TerminalCanvas.vue`：`TermSnapshot` 补 `clear_seq`；抽 `clearRegistrationsForClear(sid)` 统一清 `lineBuf`、输入跟踪、字符高亮、命令组/粗体段、折叠视图与取行缓存，由 `clearScreen()` 复用；`session-output` 监听按 `clear_seq` 变化触发；`markSubmittedCommand` 用 `isClearCommand`（首词 `clear`/`cls`，排除 `-x` 保留回滚的变体）在提交时提前清理，覆盖 SSH 与分包清屏帧等后端未识别的场景；会话换绑时复位 `lastClearSeq`。
- 约束与权衡：不改后端 ED2/ED3 降级与回滚历史策略，不新增 IPC/命令/配置/依赖/快捷键；`clear`/`cls` 提交即撤销旧登记，若命令本身执行失败（如未安装 `clear`），旧命令竖线与折叠会提前消失，需下一条命令重新登记，属不影响终端内容的轻微观感代价。
- 知识同步：`.agents/knowledge/defects.md` 登记 DEF-22 并回填根因、改动落点与验证；`ipc-and-events.md` 补 `session-output` 的 `clear_seq` 字段；`frontend-map.md` 补清屏登记清理链路；其余知识篇目无结构/接口变化。
- 验证：`rustfmt --check src/terminal/mod.rs`、`cargo check`、`cargo clippy --target-dir target/check --all-targets --all-features -- -D warnings`（零 warning）、`cargo test --no-default-features --target-dir target/check`（160 passed / 0 failed / 3 ignored，含新增单测）、`npm --prefix ./frontend run build`（vue-tsc 零 error）均通过。需实机确认：① 本地 Git Bash / CMD / PowerShell 执行 `clear`/`cls` 后新提示符区无残留竖线，随后执行 `ls` 竖线从命令行下画到输出末行不截断；② SSH 执行 `clear` 后同样无长竖线；③ 开启折叠与字符高亮后清屏，旧状态不贴错行；④ `clear -x` 保留旧命令竖线，UI 清屏快捷键不回归。

## 2026-12-24 修复 SSH 连接后提示符处泄漏注入的 `__mt_uid()` 钩子命令原文（DEF-21）
- 背景/动机：root 预警开启时，SSH 连接远端红帽主机成功后，提示符后显示出一整段 `__mt_uid(){ ... }` 注入命令原文，影响连接体验并暴露内部脚本。
- 根因：远端 readline 回显超过终端列宽的长命令时，会在折行处插入 `\r` 并在新行重印该行末字符（本地 `bash` + `script` 复现捕获形如 `...printf\rf ... fi\ri\r\n`），`HookEchoFilter` 按连续原始字节精确匹配而失配，把已缓冲前缀与折行噪声原样放行；列宽足够时不折行则可正常命中。
- 关键改动点：
  - `src/session/ssh.rs`：`HookEchoFilter` 新增 `pending: Vec<u8>` 保存候选回显原始字节、`after_cr` 标记折行、`after_match_cr`/`dup_swallowed` 处理完整命中后的收尾折行；匹配期间遇到 `\r` 及紧随其后等于已匹配末字符的重印字符时跳过且不推进匹配，失配或窗口过期时把 `pending` 原样回放，完整命中后吞掉行尾与一次收尾重印字符。
  - 新增单测：`hook_echo_filter_drops_readline_wrapped_echo`（整包与 5 字节跨包、含收尾重印）、`hook_echo_filter_readline_wrap_on_repeated_char`（折行点落在 `;;` 连续同字符间）、`hook_echo_filter_restores_wrap_noise_on_mismatch`（失配原样回放折行噪声）。
- 约束与权衡：保留 `MAX_ECHOES = 4` 与 3s 匹配窗口，不改变下发命令与远端 `PROMPT_COMMAND` 逻辑；过滤纯在客户端，失败只退化为显示原文、不影响会话；失配/过期补回原始 `pending` 保证普通输出不被误吞；不新增依赖、不动前端/配置/IPC。
- 知识同步：`.agents/knowledge/defects.md` 登记 DEF-21 并回填根因、改动落点、验证与实机检查点；其余知识篇目未描述该过滤器内部细节，无需改动。
- 验证：`cargo fmt --all -- --check` 通过；`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo test --no-default-features` 159 passed / 0 failed / 3 ignored（`session::ssh` 18 项含新增 3 项）；`npm.cmd --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① root 预警开启，SSH 连接红帽等 Linux 主机后提示符处不再出现 `__mt_uid` 函数内容；② 缩窄终端宽度重连，折行回显仍不泄漏；③ 连接后正常输出、输入命令、按空格及回车正常；④ 关闭 root 预警时不注入、无异常。

## 2026-12-24 新增命令提示方式配置（幽灵提示 / 列表提示 / 关闭）
- 背景/动机：幽灵提示与候选列表同时展示时，两者候选不一致会让用户无法判断当前 Alt+Enter / Alt+L 会采用哪一条，交互认知负担大。改为配置项三选一，并保留各模式原有能力。
- 关键改动点：
  - `src/config.rs` / `frontend/src/stores/configStore.ts`：新增 `suggestMode`（`ghost` 默认 / `list` / `off`），后端 sanitize 与前端 normalize 均对未知值回落 `ghost`；带注释 YAML 模板写入该字段并补充单测（非法值回落、旧配置缺字段补默认、YAML 可往返）。
  - `frontend/src/components/SettingsPage.vue` / `frontend/src/lib/i18n.ts`：设置页「终端」分组新增「命令提示方式」下拉与中英文文案。
  - `frontend/src/components/TerminalCanvas.vue`：`ghost` 模式只渲染行内幽灵文字并保留 ↑↓/Alt+J·K 多候选循环切换；`list` 模式只渲染候选列表并按当前高亮项采用，Alt+1..9 与 Delete 仅在列表模式开放，cd 参数阶段的目录候选并入列表（去重并限制 5 条）；`off` 模式不展示历史/目录/参数提示且不拦截相关按键，密码候选与 cd 并列目录选择不受影响；切换设置即时收起旧提示并按当前输入重建；模式间采用逻辑统一走 `activeSuggestItem`，避免隐藏幽灵项与高亮列表项混用。
- 约束与权衡：不改变候选排序、历史库、密码候选和 cd 并列选择逻辑、不新增依赖、不新增或改动快捷键绑定；`suggestMode` 旧配置缺字段回落 `ghost` 保持向后兼容；列表模式去掉了行内幽灵，幽灵模式不显示列表与 Alt+N 编号，消除「两套提示不一致」歧义。
- 知识同步：`docs/KEYMAP.md` 更新命令提示章节与各键作用范围；`README.md` 更新功能描述；`.agents/knowledge/data-and-storage.md` 补充 `suggestMode` 字段；`.agents/knowledge/frontend-map.md` 同步 `TerminalCanvas.vue` 提示模式说明；其余知识篇目无影响。
- 验证：`cargo fmt --all -- --check` 通过；`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo test --no-default-features` 156 passed / 0 failed / 3 ignored（含 `suggestMode` 默认值、非法值回落与 YAML 模板往返断言）；`npm.cmd --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：① 设置页切换三种模式立即生效且重启后保持；② 幽灵模式只显示行内提示、↑↓/Alt+J·K 循环更新幽灵文字、Alt+L/→/Alt+Enter 采用可见项；③ 列表模式无行内幽灵、高亮项即采用目标、Alt+1..9 执行与 Del 删除正常、cd 参数阶段目录候选出现在列表；④ 关闭模式输入命令不出现任何提示且不拦截按键，密码候选与 cd 并列目录选择仍正常弹出；⑤ 开启 ble.sh 增强时仍整体让位。

## 2026-12-24 修复多行提示符下最后一条命令输出竖线长度异常（DEF-20）
- 背景/动机：用户反馈终端树形折叠风格的左侧输出竖线长度异常（附 Git Bash 截图）。截图显示双行提示符首行被画进了上一条 `ls` 命令的输出竖线区间；排查确认是最后一格命令输出区间终点 `foldTailEndLine(cursorLn)` 只排除了光标行，未排除当前提示符首行，折叠最后一条命令时也会把提示符首行一起隐藏。本机 `~/.myterm/cursor-trace.log` 为旧日志且该问题为纯前端绘制/区间计算，不走 resize/光标诊断事件。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：新增 `looksLikePromptHeader`（识别 `user@host` + 环境/路径、`PS C:\...`、`[user@host ...]` 等多行提示符首行）与 `promptHeaderStartAbove`（在提示符输入行或输入起点上方按 `wrapped` 链向上拼接后判定，兼容提示符首行自动折行）；`foldTailEndLine` 在既有输入起点保护之外再排除提示符首行，使输出竖线与折叠隐藏区间都止于真实输出最后一行，单行提示符行为不变。
- 约束与权衡：仅修正最后一条命令输出区间终点，不改命令组登记、竖线绘制样式与已有单行提示符逻辑；提示符首行判定采用严格结构特征，避免把普通输出误判为提示符导致少画竖线；未新增依赖、配置或 IPC。
- 知识同步：`.agents/knowledge/defects.md` 登记 DEF-20 并回填根因与修复记录；其他知识篇目无结构/接口变化。
- 验证：`npm --prefix ./frontend run build`（`vue-tsc` 零 error）通过。需实机确认：① Git Bash 双行提示符执行 `ls` 后竖线止于输出最后一行、不画到新提示符首行；② 折叠最后一条命令不吞提示符首行；③ PowerShell/CMD/单行 bash 的提示符与命令块竖线长度正常；④ 长提示符/长命令自动折行时竖线与折叠区间正确。

## 2026-12-24 修复多子 tab 切换后光标停在最后提示符上方 3~4 行（DEF-19）
- 背景/动机：同一窗格多个子 tab 各自操作后切回 tab 1，光标块停在最后提示符上方约 3~4 行（错乱）。切回时隐藏期间过期的几何触发的 resize/SIGWINCH 会让 ConPTY 与 readline 重画提示符，而后端既有 `heal_cursor_desync` 只认单字符提示符尾且窗口内只判定一次，完整 Git Bash / PowerShell / CMD 提示符无法自愈；前端非折叠 `display_offset` 坐标符号也与快照约定相反。
- 关键改动点：
  - `src/terminal/mod.rs`：新增 `prompt_tail_char` / `looks_like_windows_path` / `is_prompt_line`，识别单字符提示符尾及完整 Git Bash、PowerShell、CMD 提示符行，同时拒绝以 `$`/`>` 结尾的普通输出；`heal_resize_remnant` 场景 2 按同尾字符匹配旧提示符残影，场景 3 `heal_cursor_desync` 支持完整提示符、同尾字符兼容、按显示列定位末尾（兼容宽字符），并在自愈入口统一跳过回看历史与 alt-screen；收到新输出复位 `heal_checked`，使窗口内晚到的重绘帧静默后仍能由 `take_dirty` 强制再推一帧重试；校正 `TermSnapshot` 光标屏上行 `cursor_y + display_offset` 注释；新增 6 个单测覆盖提示符识别、Git Bash/PowerShell/CMD 自愈、晚到输出重试、场景 2 残影清理以及真实输出/过期/回看/alt-screen/超距护栏。
  - `frontend/src/components/TerminalCanvas.vue`：将非折叠光标与输入跟踪所有 `cursor_y - display_offset` 校正为 `cursor_y + display_offset`（`cursorScreenRow`、`draw`、`beginInput`、`markSubmittedCommand`、`readInputSpan`、`syncLineBufFromGrid`、`updateHintPos`、Enter 分支及字段注释），与 `snapshot.lines` 行号窗口映射同源；明确隐藏 tab 只同步字号度量、不测量零尺寸、不提前发 resize，切回激活时由本地 cols/rows 与真实几何做一次净比较（几何未变不产生 `RESIZE_SCHEDULE`/`resize_session`），并修正 `FIT changed` 诊断日志旧值输出。
- 约束与权衡：自愈只在 resize 后 800ms 窗口、输出静默 ≥48ms、实时底部且非 alt-screen 时生效，且要求提示符同尾字符与中间空行结构，避免误删真实输出；未新增依赖、配置项、IPC 或快捷键；不改 DEF-01/06/07/04 既有逻辑，保留工作区原有未提交改动。
- 知识同步：`.agents/knowledge/defects.md` 回填 DEF-19 状态、根因确认、改动落点与验证结果；`frontend-map.md` / `ipc-and-events.md` / `architecture.md` / `data-and-storage.md` 无结构或接口变化，无需修改。
- 验证：`cargo fmt --all -- --check` 通过；`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo test --no-default-features` 156 passed / 3 ignored（含新增 6 项自愈单测）；`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 同一 pane 开 2~3 个子 tab，在其他 tab 正常操作后切回 tab 1 并连续往返 5 次，光标始终停在最后提示符末尾；AC2 在 tab 2 活动期间改变窗口尺寸/侧栏/分屏/字号/行号开关再切回，光标与提示符对齐或自愈回提示符末尾；AC3 几何未变时切 tab 的 `cursor-trace.log` 不再出现 `RESIZE_CMD`/`RESIZE_GRID`，出现 resize 时终态对齐；AC4 本地 Git Bash / CMD / PowerShell 与 SSH 会话均不出现该现象且不回归 DEF-01/06/07；AC5 折叠视图切回实时底部光标准确、非实时底部不绘制错位光标。

## 2026-12-21 自动折行链上的链接整行识别、整体悬停与完整目标跳转
- 背景/动机：上一轮把自动折行的长路径 / URL 按整条逻辑行拼接用于内容着色，但 Ctrl+悬停 / Ctrl+左键链接识别仍按单个物理行缓存与匹配：长路径或 URL 折行后，续行上没有盘符 / 协议 / 斜杠起点，悬停不命中；即使命中续行局部片段，原逻辑按当前行文本取目标，也只能拿到半截路径。用户反馈链接交互同样需要按整条逻辑行处理；后续实机又指出悬停只高亮指针所在行片段，折行链接应视为一个整体、整条链接各折行片段同时出现下划线。
- 关键改动点：
  - `frontend/src/lib/contentHighlight.ts`：抽出 `matchLinkText` 供单行与折行链共用；新增 `getWrappedTerminalLinks`（整条折行链无分隔拼接匹配一次后按各行列宽裁剪并缓存链上所有行，负整数键与单行非负键隔离，沿用 2048 条配额与 `dropTerminalLinkCache` 清理）；新增 `getWrappedTerminalLinkSpan`（从链级缓存的全局链接表取命中链接在整条逻辑行上的全局显示列跨度 `[g0,g1,kind]`，悬停热路径零正则、零分配）；新增 `getWrappedTerminalLinkTarget`（仅点击时按整条链重识别，找到覆盖命中全局列的完整链接再按显示列映射回逻辑行文本，跨行返回完整 URL / 路径）。
  - `frontend/src/components/TerminalCanvas.vue`：抽出 `collectWrapChain` 复用缓冲收集折行链，内容着色与链接查询共用（普通行保持单行快路径）；`findLinkAtPoint` 按链取链接片段表及完整链接全局跨度；悬停状态改按「折行链起始行号 + 行数 + 全局列区间」记录整条链接，绘制时把同一链接在折行各物理行的片段一起画主题色下划线（在折行片段间移动不重绘/抖动），手型光标与选区拦截规则不变；`openTerminalLink` 对折行链取完整目标，单行仍走 `rowSubText`。
- 约束与权衡：悬停热路径仍为行内容指纹 + Map 缓存（零正则、零分配）；完整目标提取只在 Ctrl+左键时执行，不影响悬停；链接识别仍独立于内容高亮开关与自定义规则，不改 IPC / 配置 / 依赖 / 快捷键，alt-screen、鼠标上报、选区 / 滚动条拖拽不拦截；相邻行暂缺时按可得片段安全退化，折行跨宽字符仍按显示列裁剪；链级全局链接表用 `rowIndex=-1` 专用键与各物理行键隔离，避免相邻同类型链接误合并。
- 知识同步：`.agents/knowledge/frontend-map.md` 补充链接折行链缓存、整体悬停下划线与跨折行目标提取说明。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；Node 转译脚本验证 Windows 盘符路径 / http URL / Unix 路径跨折行（含 CJK 前缀、尾随句读裁剪、缓存重复命中）每行均命中，悬停任意片段得到同一全局跨度并覆盖整条链接全部折行片段，相邻同类型链接不合并，各折行片段点击目标为同一完整链接。需实机确认：①长路径 / URL 自动折行后 Ctrl+悬停任意首行或续行，整条链接所有折行片段同时显示主题色下划线与手型光标；②Ctrl+左键点击首行或任意续行均打开相同的完整 URL / 正确本机路径；③普通单行链接、关闭内容高亮、选区 / 拖拽 / alt-screen / 鼠标上报交互不变。

## 2026-12-21 终端自动折行的长路径整段内容着色
- 背景/动机：内容智能配色此前按物理行独立匹配，长路径 / URL 超过终端行宽自动折行后，续行开头缺少 `/`、盘符等结构，单行正则不再命中，表现为第二行未跟随整段路径改色；终端自动折行在语义上仍是同一条逻辑行，需要整行识别后按物理行裁剪着色。
- 关键改动点：
  - `src/terminal/mod.rs`、`src/session/local.rs`：`LineSnapshot` / `FetchedLine` 新增只读字段 `wrapped`（优先取 alacritty 行末 cell 的 `Flags::WRAPLINE`；Windows 本机会话由 ConPTY 自行折行并输出显式 CRLF，grid 行末无 WRAPLINE，故额外开启满行推断：末列有实际字符/宽字符占位则补标 wrapped；`snapshot` 与 `fetch_lines` 同源）；新增 `wrapped_flag_follows_alacritty_line_wrap`、`conpty_wrap_fallback_marks_only_occupied_full_row` 单测覆盖自动折行、写满后 CRLF 不误标、ConPTY 满行推断、空白行不误标与取行透传。
  - `frontend/src/lib/contentHighlight.ts`：抽出 `matchText` 供单行与折行链共用；新增 `getWrappedContentSegments`，把折行链文本无分隔拼接后只匹配一次，再按各物理行显示列宽裁剪并缓存链上每一行（负整数缓存键与单行非负键隔离，共用单会话 2048 上限，规则变更 / 会话清理同步作废）；命中路径零正则、零分配。
  - `frontend/src/components/TerminalCanvas.vue`、`frontend/src/stores/termRegistry.ts`：`SnapLine` / `LineSnapshot` / `RowLine` 与 `term_fetch_lines` 折叠行缓存透传 `wrapped`；画布在绘制行与命令粗体重绘时通过复用缓冲收集连续折行链，普通单行仍走原缓存，相邻行暂缺（滚动截断 / 折叠取行未回）时按可得片段安全退化。
- 约束与权衡：不改 ANSI 显式颜色、选区 / 复制 / 搜索文本与 alt-screen 规则，不新增 IPC、配置项、依赖或快捷键；折行链匹配上限仍为整条逻辑行 256 段，裁剪后各物理行共享同一路径槽位；相邻行不在快照窗口内（如回看时折行首行滚出视口）只按可见后缀识别，不额外发 IPC 取行。ConPTY 满行推断仅 Windows 本机会话开启，原始 PTY / SSH 仍只认 WRAPLINE；ConPTY 输出字节已丢失软折行语义，真实输出恰好写满整行后紧跟换行的极少数边界会被并入下一逻辑行。
- 知识同步：`.agents/knowledge/frontend-map.md` 补充折行链着色与 `wrapped` 字段；`.agents/knowledge/ipc-and-events.md` 补充快照 / `term_fetch_lines` 返回行含 `wrapped`。
- 验证：`cargo fmt --all -- --check` 通过；`cargo test terminal::` 33 项通过（含新增折行标记单测）；`cargo clippy --all-targets --all-features -- -D warnings` 零告警；`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）。需实机确认：①输出超行宽的长路径 / URL / 数字在折行后的续行与首行同色，续行不因缺少前缀恢复默认色；②原始 PTY / SSH 下写满整行后换行的下一行不被误并入上一逻辑行（Windows 本地 ConPTY 会话该边界按满行推断并入，属输出字节丢语义后的已知权衡）；③折行跨宽字符（CJK）与深/浅主题切换下着色列对齐；④折叠视图中长命令 / 输出被折叠或滚动后取回的折行行仍正确着色，相邻行缺失时无错误、无闪烁回归；⑤普通单行日志配色、关闭内容高亮、alt-screen、选区 / 复制 / 搜索 / 链接交互不变。

## 2026-12-21 终端内容 Ctrl+悬停 / Ctrl+左键跳转 URL 与本机路径
- 背景/动机：终端输出的 URL 与本机绝对路径此前只能手动复制到浏览器 / 资源管理器；需要在保留普通选区、右键、滚轮、鼠标上报与 alt-screen TUI 语义的前提下，提供 Ctrl+悬停反馈与 Ctrl+左键打开，且不改后端快照与 IPC 热路径。
- 关键改动点：
  - `frontend/src/lib/contentHighlight.ts`：新增独立链接识别与缓存 `getTerminalLinks` / `dropTerminalLinkCache`（按 `(sessionId, 行内容 FNV 指纹 + 长度)` 缓存，单会话上限 2048 行）：识别 `http/https` URL、Windows 盘符路径与 Unix / `~/` 绝对路径，尾部句读标点裁剪；链接表 `[c0,c1,kind]` 与高亮片段分开存储，不受内容高亮总开关与自定义规则影响。
  - `frontend/src/components/TerminalCanvas.vue`：窗口级捕获 Ctrl 键与鼠标跟踪悬停状态（查询复用行内容缓存与共享 scratch），Ctrl+悬停命中时主题强调色下划线 + `pointer` 光标，松开 Ctrl / 移出画布 / 失焦 / 滚动 / 折叠 / 快照刷新 / 卸载时清理；`onMouseDown` 在鼠标上报与滚动条分支之后处理 Ctrl+左键：命中链接直接 `openUrl`（URL）或 `invoke("local_open")`（路径），不启动选区拖拽且不弹阻塞错误框，失败仅控制台记录；alt-screen、鼠标上报、AI 模式、拖拽/选区期间不拦截；卸载 / 会话换绑清理链接缓存与监听。
  - `src/local_fs.rs`：`local_open` 支持 `~` / `~/...` 展开到 `default_shell_cwd()`，展开后仍校验 NUL、`..` 组件及 `~` 后拼入的根/盘符路径；新增 `resolve_local_open_path` 单测覆盖展开与护栏。
  - `docs/KEYMAP.md`：说明 `Ctrl+左键` 鼠标组合不占键盘快捷键及作用范围。
- 约束与权衡：链接识别与着色解耦，关闭高亮或修改自定义规则仍可跳转；不做 SSH 远端 / SFTP 打开，路径按语法识别并由本机 `local_open` 校验存在性，不存在时仅控制台记录；`~` 展开只在 `local_open` 内处理，不改变其它本地文件命令要求真实绝对路径的契约；未新增 IPC、配置项、依赖与快捷键。
- 知识同步：`.agents/knowledge/frontend-map.md` 补充 `contentHighlight.ts` 链接表与 `TerminalCanvas.vue` 链接交互；`.agents/knowledge/ipc-and-events.md` 补充 `local_open` 的 `~` 展开语义；`docs/KEYMAP.md` 补充 `Ctrl+左键` 交互说明。
- 验证：`cargo fmt --all -- --check` 通过；`cargo test local_fs::tests::` 16 项通过；`cargo clippy --all-targets --all-features -- -D warnings` 零告警；`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）。需实机确认：①Ctrl+悬停 URL / `/...` / `~/...` / `C:\...` 显示主题色下划线与手型，松开 Ctrl 或移开恢复；②Ctrl+左键 URL 用默认浏览器打开，存在的文件 / 目录按系统默认方式打开，`~/` 展开正确，不存在的路径仅控制台记录且不弹阻塞框；③关闭「内容高亮」或配置自定义规则后链接悬停与跳转仍生效；④alt-screen（vim/htop）与鼠标上报模式不拦截 Ctrl+左键，退出后恢复；⑤普通选区 / 拖拽 / 双击 / 三击 / 右键 / 滚轮 / 复制行为不变，Ctrl+左键命中链接不产生新选区；⑥折叠视图、滚动、宽字符（CJK）与深/浅主题切换下下划线与点击列对齐；⑦URL 尾随中英文标点不会带进目标地址。

## 2026-12-21 终端内容智能配色：日志级别 / 数字 / 时间戳 / IP / 路径与自定义规则
- 背景/动机：终端日志整屏同色时很难扫读定位关键内容；对标 WindTerm 实现语义着色，同时不能破坏 ls --color、git diff 等已有 ANSI 配色，也不改后端快照与 IPC 热路径。
- 关键改动点：
  - `src/config.rs`：`AppConfig` 新增 `content_highlight`（默认 true）与 `content_highlight_rules: Vec<ContentHighlightRule>`（`pattern` + `color`，最多 32 条、正则 ≤256 字符）；`sanitize` 去空白、颜色转小写并校验为色板名或 `#rrggbb`；YAML 模板输出注释与块列表。
  - `frontend/src/lib/contentHighlight.ts`（新增）：内置模式按优先级抢占（自定义规则 > 时间戳 > IPv4 > URL / Windows / Unix 路径 > 日志级别整词（排除 `error.log` 这类带扩展名的文件名）> 数字 / 十六进制 / 百分比），输出 `[c0,c1,slot]` 显示列片段表；按 `(sessionId, 行文本 FNV 指纹 + 长度)` 缓存，单会话最多 2048 行，规则变更或 tab 卸载时清理；非法正则编译为 null 永不命中。
  - `frontend/src/components/TerminalCanvas.vue`：`drawLineText` / `drawPieceSplit` 只把片段颜色作用在「前景与背景均为默认色」的 run 上，已有 ANSI 显式颜色的单元格保持原色；alt-screen 与总开关关闭时跳过着色；命令粗体重绘同步跟随片段颜色；内置类别色取主题语义色 / 终端色板，自定义色板名按主题明暗解析，切换主题即时刷新；选区 / 搜索 / 标记叠加层与复制文本不受影响。
  - `frontend/src/theme/theme.ts`：新增 `RULE_SWATCHES` 色板与 `resolveRuleColor`（色板名按 dark/light 取可读变体，`#rrggbb` 原样返回）。
  - `frontend/src/stores/configStore.ts`：`AppConfig` / `DEFAULT_CONFIG` / `normalize` 增加两个字段；监听规则变化调用 `setContentHighlightRules` 重编译并清缓存。
  - `frontend/src/components/SettingsPage.vue` + `frontend/src/lib/i18n.ts`：「终端」分组新增「内容高亮」总开关与自定义规则编辑器（正则输入、色点、色板下拉、删除、最多 32 条），非法正则标红并提示行号但不阻断保存；中英文案补齐。
- 约束与权衡：着色只作用于默认前景/背景的单元格，代价是 logback 等自带颜色的日志框架中关键字不会被重复染色，换来 ls / git diff / 彩色框架输出不被破坏（AC5）；逐行指纹缓存避免每帧跑正则，终端热路径无 clone、无新增依赖、无新快捷键。
- 知识同步：`.agents/knowledge/data-and-storage.md` 补充 `contentHighlight` / `contentHighlightRules` 字段与颜色约束；`.agents/knowledge/frontend-map.md` 补充 `contentHighlight.ts`、`TerminalCanvas.vue` 着色说明与 `theme.ts` 色板。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零告警、`cargo test config::` 14 项通过（含新增 sanitize 与 YAML 往返测试）、`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）。需实机确认：①设置页开关关闭后新旧输出立即恢复原色；②ERROR/WARN/INFO 行整词着色且 `errorbar` 不被误染；③数字 / 百分比 / 0x 十六进制为统一弱对比色，时间戳 / IPv4 / 路径 / URL 各自区分；④ls --color、git diff 与 vim/htop 行为不受影响；⑤自定义正则命中着色、非法正则标红提示且被忽略；⑥选区 / 搜索高亮 / 手动标记 / 命令粗体叠加正常、复制文本不变；⑦cat 大日志滚动流畅、切换深浅主题着色即时跟随。

## 2026-12-20 发版脚本补上两个 npm lock 的版本同步
- 背景/动机：发版脚本的 MyTerm 预设只同步 6 个版本文件，`package-lock.json` 与 `frontend/package-lock.json` 一直没被改过——发版时前者根版本还停在 `0.8.3`、后者停在 `0.9.5`，与 `package.json` 的 `0.10.2` 不一致。根因是 lock 顶部的 `version` 由 npm 在安装时按 `package.json` 回填，而构建阶段 `node_modules` 已存在、跳过 `npm install`，npm 始终没机会写回；手工改文本又容易波及依赖自身的版本号。
- 关键改动点：
  - `.agents/skills/release-workflow/scripts/bump_version.py`：预设新增两个 lock 文件条目，`count: 2` 只替换前两处 `"version"`（顶层字段与 `packages[""].version`，都排在依赖清单之前）；`main` 里 `re.subn` 支持条目级 `count`，缺省仍为「全部替换」。
  - `.agents/skills/release-workflow/SKILL.md`：版本文件清单改为 8 个、步骤 4 的 `replacements` 预期区分普通文件（1）与 lock（2）、步骤 6 的 `git add` 补上两个 lock。
  - `.agents/skills/release-workflow/references/project-config.md`：版本文件表格列出替换次数与 lock 的取数依据，自定义配置示例补充可选的 `count` 字段。
- 约束与权衡：只改 lock 的根版本元数据，不触碰依赖树，也不引入 npm 命令（避免在构建期间动 `node_modules`）；`count` 依赖 lock 的字段顺序，若将来 npm 调整 lock 结构（例如把 `packages` 提前），需要复核替换位置而不是盲目沿用。
- 知识同步：`development-workflow.md` 与 `data-and-storage.md` 描述的是数据目录与发版步骤，未涉及版本文件清单，本次无需改动。
- 验证：`bump_version.py 0.10.2 --dry-run` 与落盘各执行一次，两个 lock 均报 `replacements: 2`、其余文件为 1；`git diff` 显示两个 lock 各只有顶层与 `packages[""]` 两处版本字段变化，依赖条目未受影响；版本号属文本元数据，不影响已在进行的 `tauri build` 产物。

## 2026-12-20 AICHANGELOG 改为「主文件最近 30 条 + 按月归档」
- 背景/动机：主文件已累积 642 条 / 6256 行 / 1.03 MB。正常流程只需读顶部条目，但一旦被整文件读取就是 30 万 token 量级，会直接挤爆上下文；问题不在内容多少，而在「单文件没有边界」。
- 关键改动点：新增 `docs/changelog/YYYY-MM.md`（2026-10 / 2026-11 / 2026-12 三个归档，613 条原文搬迁，零删改）；`AICHANGELOG.md` 只保留最近 30 条并在末尾维护「归档索引」（月份、条目数、相对路径）；`AGENTS.md` 硬约束 6 与目录导航、`.agents/knowledge/development-workflow.md` 同步写入「超出 30 条按月归档、查历史按索引只读对应月份文件」的规则。
- 约束与权衡：有损的是边界、无损的是内容——归档条目原文不动，仍可 grep 检索；不引入生成脚本，超过阈值时按同一命名搬迁即可；`git log` 仍是最终兜底。token 收益：主文件从 1.03 MB 降到约 80 KB，整文件读取从 30 万 token 量级降到 2 万量级，日常只需读顶部一两条。
- 知识同步：`.agents/knowledge/development-workflow.md` 补充归档位置与「不要整文件读取」的约定。
- 验证：条目总数核对为 30（主）+ 174 + 288 + 151（归档）= 643，与新增记录一致；纯文档改动，无需构建验证。

## 2026-12-20 SSH 模糊 cd 基准确认只认 POSIX 绝对路径，并补诊断埋点
- 背景/动机：SSH 会话里 `cd R` / `cd Ru` / `cd Py` 都按原命令执行、shell 报「没有那个文件或目录」，本地 Git Bash 同样操作能命中。本地会通过 `session_cwd` 取进程真实 cwd（绝对路径），SSH 没有这个来源，基准来自「tab 上的 cwd → 会话起始 home → 逐条 cd 推算」。若 tab 的 cwd 不是 POSIX 绝对路径，基准会变成相对路径或本地盘符，`sftp_list` 直接失败 → 候选为空 → 模糊跳转静默退化为原命令。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue`
  - `ensureCdHome`：SSH 会话只在 tab 的 cwd 以 `/` 开头时才采用，否则退回 `sftp_cwd` 的会话 home；
  - `resolveCdBase`：SSH 会话丢弃非 POSIX 绝对的跟踪结果（`getSessionCwd`），避免污染基准；
  - `planFuzzyCd` 与回车超时分支增加 `ct()` 诊断埋点（`FUZZY_CD base=… names=… hits=…`、`FUZZY_CD_TIMEOUT`），开启 `enableDiagnostics` 后可从 `cursor-trace.log` 直接看出基准、候选数与是否解析超时。
- 约束与权衡：只改变「什么时候信任 cwd 来源」，不做路径猜测；诊断日志受 `enableDiagnostics` 开关门控，关闭时零开销。
- 知识同步：无结构变化；排查方法沿用 `defects.md` 里的诊断工具约定。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①SSH 会话在 `~/Workspace` 下 `cd Ru` 能改写为 `cd RustWork`；②若仍不生效，开启诊断后复现一次，日志里 `FUZZY_CD base=` 应显示为 `/home/...` 绝对路径。

## 2026-12-20 SSH 钩子回显过滤器挂起末尾空格，导致按空格光标不前进（DEF-18）
- 背景/动机：SSH 会话里输入 `cd` 再敲空格，画布光标停在 `d` 后面不动，而提示层补画的光标已经落在空格之后，同屏出现两枚光标（一闪烁一常亮）；幽灵提示也因此看起来「粘在 cd 上」。本地会话正常，仅 SSH 复现。
- 根因：默认开启 root 预警时会给远端注入 shell 钩子，注入串 `ROOT_HOOK_CMD` 以空格开头。`HookEchoFilter::feed` 在未进入匹配状态时，遇到与 `target[0]` 相同的字节（任何空格）就置 `matched = 1` 且不输出，等下一个字节到达判失配才把空格补回。用户敲空格时远端只回显这一个空格、随后通道空闲，字节永远等不到「下一个字节」→ 终端状态与快照的光标都不前进（空格不可见，表现为「按空格光标没动」）。
- 关键改动点：`src/session/ssh.rs`
  - `HookEchoFilter` 新增 `until: Instant` 字段与 `WINDOW = 3s`：钩子在连接后约 120ms 注入、回显紧随其后，窗口内保留跨包匹配能力，过期后不再匹配用户输入；
  - `feed` 入口在窗口过期时先把 `matched` 滞留的前缀原样补回输出（过滤失败只退化成显示原文，不静默丢字节），再置 `remaining = 0` 直通；
  - 新增单测 `hook_echo_filter_passes_trailing_space_after_window`、`hook_echo_filter_flushes_pending_on_expiry`。
- 约束与权衡：窗口 3s 足以覆盖慢链路下的回显，又远短于用户开始输入的时间；极端情况下回显晚于 3s 到达会退化成显示注入命令原文（与既有「失败只退化成显示原文」策略一致，仅一次连接瞬间的观感问题）。
- 知识同步：`.agents/knowledge/defects.md` 登记 DEF-18（含根因、改动落点、验收与验证）。
- 验证：`cargo test session::ssh` 15 项通过（含 2 项新增）；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo fmt --check` 通过；`npm --prefix ./frontend run build` 通过。需实机确认：①root 预警开启的 SSH 会话按空格后光标立即右移一格、只出现一枚光标；②连接瞬间不出现注入钩子的命令原文；③继续输入 `cd Mu` 等字符回显正常、幽灵提示逐格右移。

## 2026-12-20 幽灵提示锚点改用「已输入内容末尾」，回显落后时不再粘住已输入文字
- 背景/动机：SSH 会话里输入 `cd` 再敲空格后，幽灵提示与它的补画光标仍紧贴 `d` 后面（`cd|Music`），看不到空格占位，观感像「空格没让光标前移、提示粘在 cd 上」。根因是 `updateHintPos` 以快照光标做锚点：`snapshot.cursor_x` 来自远端回显，按键（含空格）先于回显进入前端，锚点就落在最后一个已回显的字符之后，正好是空格所在的格。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue`
  - 新增 `typedEndCol()`：在光标所在行用画面文本定位 `lineBuf`（缓存最近 24 个前缀，兼容只有尾部未回显的情况），返回「已回显部分 + 未回显尾部」的结束列；行编辑态（方向键/Home 等）、alt-screen、命令已折行时返回 -1，交由快照光标兜底。
  - `updateHintPos` 的横向锚点改为 `max(typedEndCol, snapshot.cursor_x)`：回显落后时按缓冲推算出空格之后那一格；shell 侧补全让行内容更长时仍以光标为准；回显追上后锚点不回跳。
- 约束与权衡：只改提示层（幽灵文字与候选浮层共用的锚点）的横向位置，不动光标绘制、不动后端快照；`typedEndCol` 仅在提示可见时调用，单次开销为一行文本扫描 + 最多 24 次子串查找，不进 16ms 绘制热路径。
- 知识同步：无结构变化，`.agents/knowledge/frontend-map.md` 的既有说明（幽灵文字随提示层右移）仍然成立。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①SSH 会话输入 `cd` 再敲空格，幽灵显示为 `cd Music`（`cd` 与 `Music` 之间留出空格位）；②继续输入 `cd Mu`、`cd Mus` 时幽灵位置逐格右移、不重叠；③按下 ←/Home 等行编辑键后提示位置随光标而非按缓冲推算；④本地 Git Bash / PowerShell 会话行为与之前一致。

## 2026-12-20 幽灵提示保留续写空格并在提示层补画光标
- 背景/动机：输入 `cd` 后提示 `cd Music`，续写部分是「 Music」；幽灵文字按 DOM 文本渲染时开头的空格被折叠，显示成 `cdMusic`，与本机一致的行内间距对不上。用户敲下空格后，幽灵的首个可见字符仍停在原列（空格被建议文本吸收），加上幽灵文字盖住了画布光标，看起来像「空格没有让光标前移」。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue`
  - 空格被 IME 守卫吞掉：部分输入法（微软拼音等）在无组字状态下也会给空格带上 `isComposing` / `keyCode 229`，原逻辑一律丢弃，导致命令行里敲不出空格（表现为「按空格光标不前进」）。改为以组件自己的 `composing` 标记为组字权威，未组字时空格按普通字符下发；组字中仍被拦截；
  - `syncLineBufFromGrid` 不再 `trim` 回显文本，命令行末尾的空格（`cd `）能同步进按键缓冲，幽灵提示与光标位置不再少算一格；`resolveSubmittedText` 在解析前统一裁掉行尾空格，避免尾随空格被当成参数；
  - `.term-ghost-text` 增加 `white-space: pre`，保留续写文本开头的空格；
  - 新增 `ghostCaretStyle()` 与 `.term-ghost-caret`：提示可见时在幽灵起点（即光标格）按设置里的光标样式（bar / underline / block，块状用半透明避免盖住首字）与主题光标色补画一枚光标，输入任何字符（含空格）都能看到光标前进一格。
- 约束与权衡：只在该 pane 处于激活态时补画，群发分块等未激活 pane 不显示；补画的光标不参与画布闪烁（提示显示期间光标为常亮），避免与画布光标同时闪烁出现两枚光标；提示层的纵向基线补偿（`translateY(0.07em)`）同样作用于这枚光标。
- 知识同步：`.agents/knowledge/frontend-map.md` 的 `TerminalCanvas.vue` 条目补充「提示浮层补画光标」。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①输入 `cd` 时幽灵显示为 `cd Music`（与已输入内容之间有一个空格）；②敲空格后光标可见地右移一格，幽灵文字位置不再显得「粘住」；③bar / underline / block 三种光标样式下补画的光标外观与设置一致。

## 2026-12-20 SSH 会话的幽灵提示 / cd 路径补全 / 模糊跳转对齐本机体验
- 需求要点：SSH 会话里幽灵提示不出现或明显滞后、cd 模糊跳转不生效或跳错目录、浮层与幽灵文字定位和本机不一致；要求在不注入远端 shell 的前提下对齐到本机体验（用户确认：不改远端环境，只把可推断信息做到最好；远端默认 bash）。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue`
  - 模糊 cd 的目录清单改为复用 cd 补全缓存 `fetchCdDirNames`（只含目录、已按 shell 翻译路径），不再每次回车都新开 SFTP 通道 `sftp_list`；SSH 解析等待上限由 300ms 放宽到 `FUZZY_CD_TIMEOUT_SSH_MS`（800ms），本机仍是 300ms；
  - 回车改写的判定不再要求「画面文本 === 按键缓冲」：改用 `resolveSubmittedText` 合成「画面为权威 + 按键缓冲补齐回显尾部」的完整命令，SSH 回显滞后时模糊跳转与跨平台路径改写不再静默失效；新增 `tabSinceInput`，回显滞后期间按过 Tab（shell 可能已改写输入行）时保守放弃改写，避免退格数算错删坏命令；
  - 基准目录未知（SSH 首帧 `sftp_cwd` 失败等）时不再把相对路径拼成根目录：`parseCdListPath` 空参数回退「交给后端取 home」、带子路径放弃列举，`advanceCdBase` 保持基准为空等下次重试；`fetchCdDirNames` 失败结果不再写缓存，下一次输入即可重试；
  - `updateHintPos` 在回显落后于按键时（光标仍停在输入起点行、画面文本短于缓冲）按「输入起点 + 缓冲显示宽度」推算幽灵文字与浮层锚点，命令行折行时回退光标位置，消除 SSH 下「先画在旧位置再跳一格」。
- 约束与权衡：不注入 OSC 7 / PROMPT_COMMAND，SSH 远端 cwd 仍靠会话起始目录 + `cd` 推算（复合命令已支持），shell 内的别名 / 函数 / 子 shell 改目录无法感知，属残留限制；SSH 解析上限放宽后，最坏情况下回车被推迟最多 0.8s，且只在模糊解析确实在途时发生；目录清单只含目录（旧实现本机侧会把文件也送去匹配），`cd` 结果只会是目录。
- 知识同步：`.agents/knowledge/frontend-map.md` 的 `TerminalCanvas.vue` 条目补充模糊 cd 的基准目录退化、缓存复用、SSH 等待上限与改写判定口径；`ipc-and-events.md` 无 command / event 变化，无需改动。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认（AC）：①SSH `cd ` 出现远端当前目录下的子目录幽灵提示，与本机一致；②SSH `cd /tmp && ls` 后再 `cd ` 列出 `/tmp` 子目录；③SSH 单独命中时直接进入目标目录、并列时弹「选一个目录」，慢链路下仍生效；④SSH 快速输入后立即回车（回显未追上）仍命中模糊跳转；⑤打字时幽灵/浮层始终贴合已输入内容末尾；⑥远端 SFTP 不可用时不做改写、回车正常执行原命令。

## 2026-12-20 文件穿梭复制过程中实时刷新目标侧
- 背景/动机：复制大目录（node_modules 量级）要跑数分钟，而目标栏只在「下发任务瞬间」与「整批结束」各刷新一次；下发瞬间的刷新往往早于后端建目录，于是用户看到的是「进度已 65%、右边还是复制前的旧内容」，误以为没有复制过去。
- 关键改动点：`frontend/src/stores/dirCompareStore.ts`
  - `browse` 新增 `silent` 选项：静默刷新不动 path / loading、不清空旧条目、失败不弹提示，避免复制过程中目标栏反复闪 loading；
  - 新增 `scheduleTargetRefresh` / `refreshTargetQuietly` / `stopLiveRefresh`：每条进度事件排队一次静默刷新，按 `LIVE_REFRESH_INTERVAL_MS`（800ms）节流，计时器在途时复用；
  - 触发点改为 `shuttle` 启动后与 `onProgress` 中调用，`onDone` / `onError` / `releaseTab` / `unbindEvents` 统一停止计时；`shuttle` 里原来的「启动瞬间全量刷新」由静默刷新替代。
- 约束与权衡：刷新只针对「当前仍停在落点目录、且该侧没有列目录在途」的目标栏——用户复制期间主动进入别的目录时不会被拽回落点；远端目标每 800ms 一次 READDIR 是单层目录，开销可控，不至于拖慢传输；结束时的 `refreshAfterTransfer` 仍做一次全量刷新补齐收尾条目。
- 知识同步：`.agents/knowledge/frontend-map.md` 的 `dirCompareStore.ts` 条目补充目标侧刷新策略；`architecture.md` / `ipc-and-events.md` 无行为变化，无需改动。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①复制大目录过程中目标栏每约 0.8s 出现新目录/文件，且不闪 loading、不丢滚动位置；②复制结束目标栏条目完整；③复制中在目标栏进入其它目录不会被拽回；④取消或失败后不再刷新且提示保留。

## 2026-12-20 文件穿梭开始复制时立即刷新目标侧
- 背景/动机：点复制后目标栏毫无变化，要等整批结束才刷新一次，用户会怀疑操作没生效、也看不到新目录当场出现。
- 关键改动点：`frontend/src/stores/dirCompareStore.ts` 的 `shuttle` 在 `dir_compare_transfer_start` 成功后立即 `browse` 一次目标侧（`keepNotice: true`，且不动 `transferTarget`），结束后 `onDone` 仍按原逻辑再刷一次补齐剩余条目；启动失败时直接返回，不做多余刷新。
- 约束与权衡：只做「开始 + 结束」两次刷新，不在复制过程中轮询——远端每轮都是整目录 READDIR，高频刷新会拖慢传输并干扰用户在目标栏的滚动与勾选；`browse` 会短暂清空该栏条目并重新加载（有 loading 提示），但保留该侧选择集。
- 知识同步：`frontend-map.md` 的 `DirComparePanel.vue` 条目未涉及刷新时机，无需改动。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①点复制后目标栏立即进入加载并刷新出内容；②复制结束时再刷一次，新文件齐全；③启动失败（如目标未连接）不触发刷新且提示错误。

## 2026-12-20 修复「取消复制」只停界面、后端仍在跑
- 背景/动机：点取消后底栏已停，但 russh 日志持续刷 SFTP 小包。根因是取消检查点太粗：`select!` 的取消分支带 `if` 守卫，进入等待时守卫为假就让分支不参与竞争，只能等当前 256KB 块传完；列目录（`list_dir_entries`）在超大目录上要多次 READDIR 往返且完全不看取消信号；冲突等待同样带守卫，卡在冲突弹窗时取消无法生效。
- 关键改动点：`src/dir_compare.rs`
  - `copy_content` 的 `cancel_rx.changed()` / `abort_rx.changed()` 分支去掉守卫，改为进入分支后再判断值，取消可立即打断正在等待的一块读写；
  - `wait_decision` 同样去守卫，冲突弹窗期间点取消能马上返回 `Cancel`；
  - `list_dir_entries` 增加取消参数与返回值 `Option`：远端用 `select!` 让 `read_dir` 与取消竞争，本地每遍历一项检查一次，取消即返回 `None`，生产者随之结束并让已投递的条目自然收尾；
  - `produce_items` 适配 `None` 分支，不再等整棵目录列完。
- 约束与权衡：取消语义仍是「下一个检查点停下、已写文件保留」，不删已复制内容；在途 SFTP 请求由随后的 `close_sftp_pair` 一并终止；本地目录遍历每项多一次原子读，代价可忽略。
- 知识同步：`architecture.md` 中 `dir_compare.rs` 描述已含「边展开边传输」，无需再改；其余篇目无影响。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo test dir_compare` 6 项通过；`rustfmt --check` 通过。需实机确认：①复制大目录（含 node_modules 量级）中点取消，日志在数秒内停止且底栏显示「复制已取消」；②冲突弹窗待处理时点取消立即结束；③取消后目标侧已复制的文件保留；④再次复制同一目录结果正确。

## 2026-12-20 修复文件穿梭底栏把「单条目完成」当成整批完成
- 背景/动机：截图显示底栏进度条恒为 100%、统计变成「N 项 · 耗时」，第二行却还是某个 `.test.ts` 文件路径。原因是后端单条目完成事件也用 `phase: "done"`，与前端表示「整批任务结束」的 `done` 撞名，导致每完成一个文件就把整体进度画满、并覆盖完成态文案。
- 关键改动点：`src/dir_compare.rs` 单条目完成事件的 phase 改为 `"copied"`（建链成功与内容复制完成各一处），`done` 仅保留给前端在 done 事件后的任务终态；`frontend/src/stores/dirCompareStore.ts` 的 `onProgress` 在校验到当前已是 `done`/`cancelled`/`error` 时直接丢弃后续进度事件，防止迟到事件覆盖终态。
- 约束与权衡：进度条继续按「已完成条目 / 已发现条目」计算（用户确认按文件个数算更方便），不改用字节；改 phase 取值属于事件契约微调，前端已同步判断，无其它消费方。
- 知识同步：`ipc-and-events.md` 补充 progress 事件 `phase` 的取值语义。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo test dir_compare` 6 项通过；`npm --prefix ./frontend run build` 通过。需实机确认：①复制多文件过程中进度条按条目推进，不再每完成一个文件就满格；②复制结束后进度条 100%、第二行显示「复制完成 · N 项 · 耗时 · 速度」，不再残留文件名。

## 2026-12-20 文件穿梭增加「取消复制」按钮
- 背景/动机：后端早已提供 `dir_compare_transfer_cancel`，但界面上没有入口，用户开始复制大目录后无法中止，只能等它跑完或关掉面板。
- 关键改动点：`frontend/src/stores/dirCompareStore.ts` 新增并导出 `cancelTransfer(tab)`（仅发取消信号，界面收尾仍由 done 事件驱动，避免前后端状态不一致）；`frontend/src/components/DirComparePanel.vue` 底栏第一行在 `tab.transferring` 时显示「取消复制」按钮，点击经 `window.confirm` 二次确认后调用；i18n 新增 `cancelCopy` / `confirmCancelCopy` / `cancelFailed`。
- 约束与权衡：确认文案明确「已复制完成的文件会保留、不回滚不删除」，与后端语义（下一个块边界停下）一致；冲突弹窗挂起期间同样可取消——后端 `wait_decision` 已在 select 中监听 cancel，会立即退出等待；请求发出到 done 事件到达之间按钮仍可点，后端 `send_replace(true)` 幂等。
- 知识同步：`frontend-map.md` 的 `DirComparePanel.vue` 条目补充取消按钮。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①复制中出现「取消复制」，点按弹确认框，取消则继续；②确认后进度停在当前位置并显示「复制已取消」、目标侧已复制的文件保留；③无传输时按钮不出现；④冲突弹窗待处理时点取消能立即结束任务。

## 2026-12-20 文件穿梭底栏改为两行：总体进度条 + 正在复制的文件
- 背景/动机：进度条原来按「当前文件已传字节 / 当前文件大小」计算，多文件时每个文件都从 0 跳到 100，看不出整批任务的进展；当前文件路径与统计挤在同一行，窄面板下都被截断。
- 关键改动点：`frontend/src/components/DirComparePanel.vue` 底栏改为两行 `dc-progress-line`：第一行「总体进度条 + 百分比」，第二行左侧当前文件相对路径（`flex:1` + 单行省略，完整路径放 `title`）、右侧实时统计。`progressPercent()` 改为「已完成条目（files+links）/ 已发现条目（totalFiles）」，完成态固定 100%，取消/失败保留实际比例；删除 `.dc-progress-path` 的 `max-width: 45%`。
- 约束与权衡：边展开边传时分母会随展开增长，百分比可能短暂回落（例如新发现一批文件），这是诚实的完成率而非抖动；未改用「总字节」是因为流式展开无法预知总大小（远端逐个 stat 的代价过高）；完成态不算 skipped，跳过项仍只在提示里说明。
- 知识同步：`.agents/knowledge/frontend-map.md` 更新 `DirComparePanel.vue` 底栏两行结构与进度口径。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①多文件复制时进度条按条目推进而不是每个文件都从 0 开始；②百分比在复制过程中单调前进（除展开发现新文件时短暂回落）；③第二行左侧显示当前文件、右侧显示已完成/进行中/耗时/速度且不互相挤压；④完成后进度条满格、第二行显示「复制完成」；⑤中途取消时进度条停留实际比例。

## 2026-12-20 文件穿梭栏头按钮按可用性置灰
- 背景/动机：未选择主机或列表还没内容时，「上级 / 全选 / 显示隐藏」仍可点击，点了没有任何反应，容易误以为功能失效。
- 关键改动点：`frontend/src/components/DirComparePanel.vue` 新增 `canGoUp` / `canSelectAll` / `canToggleHidden`，左右两栏三个图标按钮加 `:disabled`（复用既有 `.dc-icon-btn:disabled` 降透明度样式）：上级要求已选主机且 `parentPath(current) !== current`（根 `/` 与盘符列表没有更上层）；全选要求已连接、不在加载中且本侧有条目；显示隐藏只要求已连接且不在加载中。
- 约束与权衡：显示隐藏**不**依赖条目数——若依赖，当目录里只有隐藏项、列表为空时按钮会一直禁用，用户反而永远打不开开关；路径输入框不置灰（未选主机时回车由 `openSidePath` 自行拦截）。
- 知识同步：`frontend-map.md` 已描述的栏头行为不含禁用条件，无需改动；其余篇目无影响。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①新建子标签时两侧三个按钮均为灰色不可点；②选中主机并列出根目录后「全选」可用；③进入子目录后「上级」可用，停在盘符列表/根目录时不可用；④空目录里「显示隐藏」仍可点击并能切换。

## 2026-12-20 文件穿梭改为边展开边传输，去掉条目数上限
- 背景/动机：复制大目录时报「目录展开条目数超过上限 20000」而整批失败，且展开期间没有任何进度，用户会长时间看到「转圈」。原实现把整棵树的相对路径清单攒在内存里再开始传，上限本意是护栏，但它并不能真正约束内存（4 个 worker 与内存无关，清单才是），却挡住了正常的大目录。
- 关键改动点：
  - `src/dir_compare.rs`：删除 `ExpandedPaths`/`MAX_EXPANDED_ENTRIES` 与一次性展开，改为「生产者 + 有界队列 + 4 worker」：`produce_items` 边遍历边把 `TransferItem::Dir/File` 投进 `mpsc::channel(4096)`，队列满即背压，内存不随目录规模增长；`TransferShared` 用 `queue` 替代 `rel_paths`+`next`，`total_files` 改为原子计数（已发现条目数，随展开增长）；目录也走队列，空目录不丢；`produce_items` 通过 `ProduceCtx`（端点/源/根路径/计数）与 `TransferShared` 解耦以便单测；新增 `send_item`/`wait_stop` 在队列满时同时监听取消与中止；worker 取任务时也监听取消/中止，取消时补记 `cancelled`。
  - 失败与取消：展开阶段的读目录错误改走 `record_error`（首个错误 + 广播 abort），与传输阶段共用同一收尾；取消/中止时生产者停止投递、关闭队列，worker 处理完手头条目后退出。
  - `frontend/src/components/DirComparePanel.vue` + store：失败时底栏显示「已中止」而非「复制完成」（`progressLabel()` 按 `phase` 区分 done/cancelled/error），取消文案由「同步已取消」改为「复制已取消」，新增 `copying`/`stopped` 文案。
- 约束与权衡：`skipped` 计数改由生产者直接累加，与传输阶段共用同一原子；`total_files` 语义从「固定总数」变为「已发现数」，前端进度分母会随展开增长（完成后为最终值）；`seen` 去重集合仍随遍历规模增长（这是「选中项重叠不重复复制」的必要信息），但队列与 worker 内存恒定；未引入新的流式依赖。
- 知识同步：`architecture.md` 更新 `dir_compare.rs` 描述；`ipc-and-events.md` 更新 progress 事件 `totalFiles` 语义；`frontend-map.md` 已在前序条目更新底栏统计。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo test dir_compare` 6 项通过（含「隐项始终复制」的展开用例）；`npm --prefix ./frontend run build` 通过。需实机确认：①复制超过 2 万条的目录不再报上限错误、传输随即开始；②展开超大目录时底栏「已完成 x/y」的分母逐步增长；③中途取消/出错立即停止且显示对应状态；④空目录仍被创建；⑤软链在两种模式下行为不变。

## 2026-12-20 文件穿梭底栏实时统计：完成数 / 进行中 / 耗时 / 速度
- 背景/动机：用户要求把「数据同步完成」改称「数据复制完成」，并在多文件复制时实时看到完成的文件个数、正在复制的文件个数与耗时等信息。
- 关键改动点：
  - `src/dir_compare.rs`：新增 `TransferShared::progress()` 统一推送进度事件（替代原自由函数 `emit_progress`），事件增加 `links`、`active`（并行 worker 活跃条目数，worker 领取任务时 +1 / 处理完 -1）、`total_files`（展开后条目总数）、`moved`（累计已写字节，每 256KB 块累加，用于折算速度）；`bytes`/`total` 仍只描述当前文件；完成事件与跳过分支的计数口径不变。
  - `frontend/src/stores/dirCompareStore.ts`：`CompareProgress` 扩展 `links`/`active`/`totalFiles`/`moved`/`elapsedMs`；新增 `startElapsed` / `stopElapsed`（500ms 定时器刷新已用时长，完成、失败、关闭子标签、注销监听时停表）；`onProgress` 只覆盖后端字段、保留前端耗时；`onDone` 写入总条目数、总耗时与平均速度（`moved = done.bytes`）。
  - `frontend/src/components/DirComparePanel.vue`：底栏统计行改为 `progressStat()`（传输中「已完成 x/总数 · 进行中 n · 已用 mm:ss · x MB/s」，总数未知时省略分母；完成态「N 项 · 耗时 · 速度」），新增 `formatDuration` / `formatSpeed`。
  - `i18n`（中/英）：`dirCompare.done` 由「同步完成」改为「复制完成」；新增 `dirCompare.progressStat`、`progressStatNoTotal`、`doneStat`；删除不再使用的 `dirCompare.filesDone`。
- 约束与权衡：速度用「累计已写字节 / 前端计时」折算，属于近似平均速度，不单独引入后端计时以保持事件轻量；`active` 计数覆盖整个条目处理过程（stat/冲突/复制/建链），与「已完成」互补；进度事件仍按 1MB 或 100ms 节流，新增字段不增加事件频率；`moved` 只在每块写入后做一次原子加，未进入字节级热路径。
- 知识同步：`.agents/knowledge/ipc-and-events.md` 补充 progress 事件字段；`.agents/knowledge/frontend-map.md` 更新 `DirComparePanel.vue` 底栏统计描述。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo test dir_compare` 7 项通过；`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①多文件穿梭时底栏「已完成 x/y」「进行中 n」随复制变化；②耗时持续走表、完成后固定为总耗时；③速度非 0 并与实际吞吐量级相符；④完成后左侧显示「复制完成」、右侧显示条目数与平均速度；⑤取消/失败/关闭子标签后计时器停止（不再有后台刷新）。

## 2026-12-20 文件穿梭底栏提示补充「经本机中转」
- 背景/动机：用户希望一进入文件穿梭面板就能知道两侧主机**不需要网络互通**——穿梭由本机中转完成，避免误以为必须两端直连才能用。
- 关键改动点：
  - `frontend/src/components/DirComparePanel.vue`：底栏无进度时的提示改为两行，第二行（`dc-hint-relay`，弱化色 + 双向箭头图标）单独说明「两端主机无需网络互通：文件先读回本机、再写给对端（A → 本机 → B），两个远端之间不必能互相访问」；新增 `.dc-hint-relay`、`.dc-relay-glyph` 样式，图标单独用 Nerd 字体，避免整行中文跟着换字体。
  - `i18n`（中/英）：新增 `dirCompare.hintRelay`。
- 约束与权衡：只改文案与呈现，传输链路未变——后端本来就是两侧各自 SFTP/本机 IO 读写、字节流经本机内存转发，从不要求两端互通；文案按真实链路描述（先读回本机再写给对端），不夸大也不承诺额外能力。
- 知识同步：`.agents/knowledge/frontend-map.md` 的 `DirComparePanel.vue` 条目补充底栏中转说明。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①进入面板即看到两行提示，第二行前有双向箭头图标；②面板变窄时提示换行不溢出、不遮挡左侧提示文字。

## 2026-12-20 文件穿梭栏头：主机下拉加占位提示、隐藏文件开关改为图标按钮
- 背景/动机：用户反馈两点——主机下拉初始为空、看不出要选什么；「显示隐藏文件」带文字标签占掉栏头宽度，和相邻的纯图标按钮风格不一致。
- 关键改动点：
  - `frontend/src/components/DirComparePanel.vue`：左右两栏主机 `<select>` 增加 `value=""` 的 `disabled` 占位项「请选择主机」，未选端点时加 `is-placeholder` 类把文字弱化为 `--fg-muted`；「显示隐藏文件」由「勾选框 + 文字」改为 `dc-icon-btn sm` 图标按钮（开启显示眼睛、关闭显示划线眼睛，选中态复用既有 `is-on` 强调色，`title`/`aria-label`/`aria-pressed` 保留可访问性）；删除不再使用的 `.dc-hidden-toggle` 样式。
  - `frontend/src/theme/nerdIcons.ts`：新增 `eye`（nf-fa-eye, 0xf06e）与 `eyeSlash`（nf-fa-eye_slash, 0xf070），与文件图标同属打包字体的 fa 段。
  - `i18n`（中/英）：新增 `dirCompare.selectHost`。
- 约束与权衡：只动栏头呈现与图标，不改隐藏开关的过滤/刷新/清空选择逻辑（`toggleShowHidden` 未变）；`onEndpointChange` 对空 key 已有 `!endpoint` 早退，占位项被选中也不会触发连接；图标按钮宽度从文字标签收敛到 24px，为路径输入让出空间。
- 知识同步：`.agents/knowledge/frontend-map.md` 更新 `DirComparePanel.vue` 条目；其余篇目无影响。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：①新开子标签时两侧下拉显示灰色「请选择主机」；②选中任一机器后文字恢复正常色并列出根目录；③眼睛按钮点击切换隐藏文件显示、选中态高亮、hover 有 tooltip；④左右两侧开关仍互相独立且重启后保留。

## 2026-12-20 文件穿梭原样复制隐藏项与软链
- 背景/动机：穿梭目录时隐藏文件被「显示隐藏文件」开关连带丢弃、软链一律跳过，用户要求「隐藏文件或软链接的文件需要原样复制过去」，跨平台（Linux ↔ Windows）时「最差也得复制过去一个链接指向的实体文件」。
- 关键改动点：
  - `src/dir_compare.rs`：新增 `LinkMode`（`Preserve` / `Follow`）、`LinkSpec`、`TransferEntry`（普通文件 / 软链）；`link_mode_for` 只在「两端同类且目标端探测通过」时保留链接，本机↔远端一律实体化；`probe_link_support` 一次性探测目标端建链能力（远端建临时链接后删除、Windows 实测 `symlink_file`、本机 Unix 恒支持），探测失败整批实体化；`read_link_spec` 读目标字符串与「指向目录」标记（悬空链接返回 `None`）；`resolve_link_path` + `normalize_path_components` 字符串级消解相对目标的 `.` / `..`；`expand_dirs` 改为按 LSTAT 统一分类 `rel_paths` / `dir_paths`，隐藏项无条件收集，`Follow` 模式下指向目录的链接把目标当子树继续展开（`MAX_LINK_DEPTH = 16` 打断成环，超深/成环/目标不可读计入跳过）；新增 `create_link` / `create_local_link`（Windows 区分文件链与目录链）、`remove_existing`、`path_exists`、`confirm_overwrite`（从 `transfer_one` 抽出的冲突决策）、`copy_content`（原内容复制分支）、`transfer_link`（建链失败时文件链回退复制实体内容、目录链计跳过）；`DirCompareTransferDone` 增加 `links`，`DirCompareTransferParams` 删除 `include_hidden`。
  - `frontend/src/stores/dirCompareStore.ts`：`shuttle` 不再下发 `includeHidden`；`TransferDonePayload` 增加 `links`；`onDone` 改用 `transferDoneMessage` 的四种模板（仅文件 / 文件+软链 / 文件+跳过 / 文件+软链+跳过），不再出现「跳过 0 个」这类从句。
  - `i18n`（中/英）：新增 `dirCompare.shuttleDoneLinks`、`dirCompare.shuttleDoneLinksSkipped`；`shuttleDoneSkipped` 的括号说明由「隐藏项、同名冲突或非普通文件」改为「悬空/成环链接或同名冲突」。
  - 单测：`link_mode_needs_same_endpoint_kind_and_probe_success`、`resolve_link_path_handles_relative_and_absolute_targets`、`expand_dirs_handles_symlinks_per_mode`（`#[cfg(unix)]`，覆盖保留/实体化两种模式与悬空链接）；`expand_dirs_collects_nested_local_files` 改为断言隐藏项始终被收集。
- 约束与权衡：SFTP 的 `symlink` 参数顺序按 russh-sftp 与 OpenSSH 的实际语义调用（`symlink(目标, 链接路径)`），已在函数注释中标明；探测在目标根目录建一条临时链接后立即删除，只读目录会让探测失败并按实体化处理（这是有意的降级）；本机建链走 `spawn_blocking`，不占用 async worker；不保留权限位/时间戳/硬链接，不改 SFTP 文件面板行为；展开上限与深度上限沿用/新增，防止病态目录树与环状链接耗尽内存。
- 知识同步：`.agents/knowledge/ipc-and-events.md` 补充 `dir-compare-transfer-done` 载荷字段（`files` / `links` / `skipped` 分开统计）；`.agents/knowledge/frontend-map.md` 更新 `dirCompareStore.ts` 条目（隐藏开关只影响展示、软链与目录由后端按目标端能力处理）；`.agents/knowledge/defects.md` 登记 DEF-17 并给 DEF-15 加后续变更说明。
- 验证：`cargo test dir_compare` 7 项通过；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`npm --prefix ./frontend run build` 通过。需实机确认：AC1 关闭「显示隐藏文件」后穿梭含 `.env` 的目录目标侧仍有该文件；AC2 本机→本机软链落地为链接且指向一致；AC3 本机 Windows↔Linux 主机软链落地为实体内容（目录链复制整棵目录）；AC4 目标端不支持建链（只读目录/服务端拒绝）时整批实体化；AC5 `loop -> .` 与悬空链接计跳过、任务不卡死；AC6 四种完成提示组合分别出现。

## 2026-12-20 文件穿梭支持递归删除目录
- 背景/动机：文件穿梭面板里选中含内容的目录点删除，提示「删除目录失败（目录需为空）」，无法删除非空目录；面板的删除语义应与确认弹窗一致——目录连同其中内容一起删掉。
- 关键改动点：
  - `src/local_fs.rs`：`local_remove` 改为 async 并增加 `recursive: Option<bool>`，删除逻辑抽成 `remove_path` 放入 `spawn_blocking`（递归删除大目录不占用 async runtime）；`recursive=true` 用 `fs::remove_dir_all`，缺省保持「空目录才可删」（文件管理面板沿用）；软链按非目录处理，只删链接本身。
  - `src/sftp.rs`：`sftp_remove` 同样增加 `recursive` 参数；新增 `remove_remote_tree` 递归删除（`read_dir` → 子目录递归 / 文件 `remove_file` → `remove_dir`），不跟随软链。
  - `frontend/src/stores/dirCompareStore.ts`：删除本机/远端条目时传 `recursive: true`。
  - `i18n`（中/英）：确认删除文案补充「目录会连同其中的所有内容一起删除」。
  - 单测：`local_remove_recursive_deletes_non_empty_directory`（非递归失败、递归后目录不存在）。
- 约束与权衡：递归删除只对文件穿梭面板开放，文件管理面板（SFTP 面板）行为不变；远端递归逐项串行删除，实现简单、错误信息具体，删除超大目录会比并行慢；不跟随软链避免误删链接目标。
- 验证：`cargo test local_fs` 15 项、`cargo test dir_compare` 6 项通过；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`npm --prefix ./frontend run build` 通过；需实机确认非空目录在两侧的删除与软链处理，检查点见 `.agents/knowledge/defects.md` DEF-16。

## 2026-12-20 修复文件穿梭复制后目标侧列表不刷新
- 背景/动机：用户反馈选中一个文件夹穿梭到右侧后提示「已复制 N 个文件」，但右侧列表没有更新，手动进入目录还发现内容与提示对不上。定位到前端完成/失败事件只更新进度与提示，从未重新列目标侧目录，用户点开的往往是刷新前快照里的旧同名目录。
- 关键改动点：
  - `frontend/src/stores/dirCompareStore.ts`：`TabRuntime` 新增 `transferTarget`（目标侧 / 端点 / 目标路径），`shuttle` 发起时记录；`onDone` / `onError` 通过 `refreshAfterTransfer` 静默刷新目标侧列表；`browse` 增加 `keepNotice` 选项，后台刷新不会清掉「已复制 N 个文件」提示；存在跳过项时提示同时给出跳过数量。
  - `frontend/src/lib/i18n/zh-panels.ts`、`en-panels.ts`：新增 `dirCompare.shuttleDoneSkipped`（已复制 N 个文件，跳过 M 个），让隐藏项、同名冲突与非普通文件的跳过可见。
  - `src/dir_compare.rs`：递归展开阶段跳过的软链/隐藏项计入 `ExpandedPaths.skipped` 并并入完成事件的 `skipped`，完成提示因此能解释「目录里还有文件却没复制」；补 `expand_dirs_collects_nested_local_files` 单测（临时目录覆盖顶层文件、子目录、隐藏文件与隐藏目录，分别验证隐藏开关开/关的收集结果与跳过计数）。
- 约束与权衡：只刷新目标侧（源侧内容未变），保留该侧选择集与路径；刷新复用既有 `browse` 与 `prepareEndpoint`，不新增 IPC 与事件；后端只把「跳过项计入 skipped」补齐到展开阶段，复制与跳过行为本身不变。
- 验证：`cargo test dir_compare` 6 项通过；`npm --prefix ./frontend run build` 通过；AC1-AC4 需实机确认，检查点见 `.agents/knowledge/defects.md` DEF-15。

## 2026-12-20 文件穿梭支持目录递归复制
- 背景/动机：勾选目录后点穿梭按钮无反应——`dirCompareStore.ts` 的 `shuttle` 把目录条目全部过滤掉，后端 `dir_compare.rs` 也只按单文件 stat，目录会被跳过。用户要求选中目录即复制整棵目录树（含空目录），并保持既有冲突决策与取消语义。
- 关键改动点：
  - `frontend/src/stores/dirCompareStore.ts`：`shuttle` 不再过滤目录，把选中条目拆成 `relPaths`（文件）与 `dirPaths`（目录）下发；`includeHidden` 取源侧「显示隐藏文件」开关，保证递归时隐藏项与该侧列表一致。
  - `src/dir_compare.rs`：新增 `dir_paths` / `include_hidden` 入参并在 handler 内校验相对路径；新增 `expand_dirs` 在后端栈式前序递归选中目录，分别收集文件与目录相对路径，跳过软链项避免成环与越界，按源侧开关跳过隐藏项，展开总数上限 20000；`ensure_parent` 拆出 `ensure_dir`，先建目标整棵目录树（含空目录），再把文件交给原有 4 路并行传输；取消/错误在展开与建目录阶段也关闭 SFTP 并只推一次 done/error。
  - 单测补 `entry_is_hidden`、展开去重与超上限；知识文档同步两处描述。
- 约束与权衡：递归清单与文件字节全程留在后端，前端只传用户选中的少量路径，不回传逐层文件清单；软链一律跳过（不跟随、不复制），避免环路与越界读取；展开上限防止病态目录树耗尽内存，超限按任务错误处理。隐藏项是否复制由源侧开关显式决定，不假设「目录内全量复制」；删除操作仍不支持非空目录，本次不改。无新依赖、无事件契约变更。
- 知识同步：`.agents/knowledge/architecture.md`、`.agents/knowledge/frontend-map.md` 更新目录穿梭描述；`.agents/knowledge/ipc-and-events.md` 只列命令名、无参数表，无需改动。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`（无豁免）、`cargo test dir_compare`、`npm --prefix ./frontend run build` 均通过。需实机确认：AC1 选中含子目录的目录穿梭后目标结构与相对路径一致；AC2 空目录被创建；AC3 同名文件冲突弹窗与「全部覆盖/全部跳过」仍正确；AC4 取消在块边界停止且已复制文件保留；AC5 源侧隐藏开关关闭时目录内隐藏文件不复制、开启时复制；AC6 软链不进入目标且无死循环。

## 归档索引

| 月份 | 条目数 | 文件 |
| --- | --- | --- |
| 2026-12 | 190 | [docs/changelog/2026-12.md](docs/changelog/2026-12.md) |
| 2026-11 | 288 | [docs/changelog/2026-11.md](docs/changelog/2026-11.md) |
| 2026-10 | 174 | [docs/changelog/2026-10.md](docs/changelog/2026-10.md) |

> 归档文件按月份包含该月较早的条目；主文件里同一月份仍可能有较新的条目。
