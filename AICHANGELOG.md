# AI 变更记录

本文件只保留最近 30 条记录（新条目置顶）。更早的记录按月归档在 `docs/changelog/`，内容零损失；需要查历史决策时先用下方「归档索引」定位月份，再只读那一个文件，不要整文件读取本文件。

## 2026-12-20 AICHANGELOG 改为「主文件最近 30 条 + 按月归档」
- 背景/动机：主文件已累积 642 条 / 6256 行 / 1.03 MB。正常流程只需读顶部条目，但一旦被整文件读取就是 30 万 token 量级，会直接挤爆上下文；问题不在内容多少，而在「单文件没有边界」。
- 关键改动点：新增 `docs/changelog/YYYY-MM.md`（2026-10 / 2026-11 / 2026-12 三个归档，613 条原文搬迁，零删改）；`AICHANGELOG.md` 只保留最近 30 条并在末尾维护「归档索引」（月份、条目数、相对路径）；`AGENTS.md` 硬约束 6 与目录导航、`.agents/knowledge/development-workflow.md` 同步写入「超出 30 条按月归档、查历史按索引只读对应月份文件」的规则。
- 约束与权衡：有损的是边界、无损的是内容——归档条目原文不动，仍可 grep 检索；不引入生成脚本，超过阈值时按同一命名搬迁即可；`git log` 仍是最终兜底。token 收益：主文件从 1.03 MB 降到约 80 KB，整文件读取从 30 万 token 量级降到 2 万量级，日常只需读顶部一两条。
- 知识同步：`.agents/knowledge/development-workflow.md` 补充归档位置与「不要整文件读取」的约定。
- 验证：条目总数核对为 30（主）+ 174 + 288 + 151（归档）= 643，与新增记录一致；纯文档改动，无需构建验证。

## 2026-12-20 更新弹窗发现新版本时给出「参与开发」入口
- 背景/动机：应用只在发版时被打开一次更新弹窗，用户看到新版本说明后除了下载没有别的动作可做；希望在这一次触点上告诉用户项目是开源的、问题与需求可以直接提、代码也可以一起改。
- 关键改动点：
  - `frontend/src/components/UpdateDialog.vue`：发布说明下方新增 `.update-contrib` 区块，仅在 `info.hasUpdate` 为真时渲染（已是最新、检查中、检查失败都不占位）；文案 + 两个入口——「反馈问题或提需求」调用 `paneStore.openFeedbackTab()`（先关弹窗，避免遮住反馈页），「参与开发」用 `openUrl` 打开 `https://atomgit.com/kermit-buxk/myterm`（README 内含参与开发说明）；新增 `REPO_URL` 常量并注明与 `src/update.rs` 的 `OWNER` / `REPO` 保持一致。
  - `frontend/src/lib/i18n/zh-dialogs.ts`、`en-dialogs.ts`：新增 `update.contribText` / `update.contribFeedback` / `update.contribRepo`。
  - 样式：虚线描边 + 弱化文字，颜色与正文区分，不与「下载更新 / 关闭」抢视觉权重。
- 约束与权衡：不做贡献者列表、不弹二次提醒、不改更新检查链路与后端；入口只在「发现新版本」这一路径出现，避免每次手动检查更新都被打断；仓库地址是前端常量，改仓库坐标时需同步 `src/update.rs` 与 `src/feedback.rs`。
- 知识同步：`.agents/knowledge/frontend-map.md` 的对话框条目补充更新弹窗的参与开发入口。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）。需实机确认：①发现新版本时弹窗底部出现提示与两个入口，已是最新 / 检查失败时不显示；②点「反馈问题或提需求」弹窗关闭并打开应用内反馈页（已存在时直接激活）；③点「参与开发」用系统浏览器打开仓库页；④深浅色主题下文案与链接对比度正常，长文案换行不撑破弹窗。

## 2026-12-20 文件穿梭关闭最后一个子标签时连主标签一起关闭
- 背景/动机：文件穿梭的子标签 × 在只剩一个时点了没有反应。旧实现把「关掉最后一个子标签」处理成「补一个空白标签」，页面始终留着一个子标签，用户看到的就是按钮失效，只能靠关掉整个主标签才退出。
- 关键改动点：
  - `frontend/src/stores/dirCompareStore.ts`：`closeTab` 返回「被关的是否为最后一个」（`closedLast`），仍补空白标签以维持「至少一个子标签」的不变量（`activeTab` computed 等多处依赖该前提），再次打开面板即是可用的空白标签。
  - `frontend/src/components/DirComparePanel.vue`：新增 `emit("close-panel")`，`closeTab` 在 `store.closeTab(id)` 返回 `true` 时抛出；组件头注释同步改为「关掉最后一个子标签时连主标签一起关闭」。
  - `frontend/src/components/PaneView.vue`：`<DirComparePanel>` 监听 `close-panel` 并复用 `closeTabAndSession(t)`，与会话标签的 × 走同一条关闭路径（窗格无其他标签时按既有规则收缩并补欢迎标签）。
- 约束与权衡：只改「最后一个子标签」的关闭语义，其余子标签关闭行为、连接回收（`releaseTab`）与页面卸载时的 `disposeAll` 均不变；面板内子标签仍不写布局与数据库，重开面板是一个新的空白子标签。未改后端、未新增依赖、快捷键与文案。
- 知识同步：`.agents/knowledge/frontend-map.md` 的 `DirComparePanel.vue` 条目补充「关掉最后一个子标签时 emit `close-panel`，由 `PaneView` 关闭主标签」；缺陷已登记为 `.agents/knowledge/defects.md` 的 DEF-14 并标注修复。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）。需实机确认：①只剩一个子标签时点 ×，文件穿梭主标签关闭、窗格回退到其他标签或欢迎页；②多个子标签时点 × 仍只关当前子标签、连接正常回收；③关闭后再次打开文件穿梭，显示空白子标签且左右端点未复用旧连接。

## 2026-12-20 快速命令支持 {{参数}} 占位符，发送前弹表单填写
- 背景/动机：同一条快速命令经常只差一个参数（分支名、端口、关键字），过去只能为每种参数各存一条，或者发送后再手动改命令行。目标是把可变部分写成占位符，执行前一次性问清。
- 关键改动点：
  - `frontend/src/stores/quickCommandStore.ts`：新增 `parsePlaceholders` / `fillPlaceholders` 与 `{{参数}}`、`{{参数:默认值}}` 语法解析（同名占位符按首次出现去重，一次输入替换所有位置）；`sendCommand(id, values?)` 命中占位符且没拿到填写值时置位 `pendingPrompt` 并返回 `needInput`，命令不发送；新增 `cancelPrompt`（什么都不发）与 `submitPrompt`（填值后走同一条发送流程并广播 `quick-command-triggered`）。
  - 新增 `frontend/src/components/QuickCommandArgsDialog.vue`：全局挂载的参数填写弹窗（`App.vue` 中与 `AboutDialog` 并列，`Teleport` 到 body）。默认值预填、打开即聚焦首个输入框、回车提交、Esc / 点遮罩 / 取消均不发送。
  - `frontend/src/components/QuickCommandsPanel.vue`：▶ 收到 `needInput` 时不再弹「未发送」提示；命令编辑弹窗在命令输入行下方新增占位符语法说明。
  - `frontend/src/lib/i18n/*`：新增 `dialog.qcArgs.*` 与 `quickCmd.placeholderHint`（中英）。
- 约束与权衡：不做类型校验、不保存填写历史、不自动转义（原样替换，引用与转义仍由用户负责）；占位符只在发送链路（▶ 与全局快捷键）生效，编辑、预览仍是原文；`{{` `}}` 是唯一语法，普通命令里若确实需要这两个花括号字符需自行规避。未改 IPC / 存储 / 键位，未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）。需实机确认：①命令含 `{{branch}}` 时 ▶ 与全局快捷键都会弹表单且默认值预填；②同名占位符只出现一行、填一次全部替换；③取消 / Esc 不发送任何内容；④无占位符的命令行为与改动前一致（原样发送）；⑤表单里回车直接发送、首个输入框自动获得焦点。

## 2026-12-20 参数级历史补全：第二词起按前缀提示
- 背景/动机：原有的历史补全以「整条命令」为单位做前缀匹配，`git st` 只有在你曾经完整敲过一条以 `git st` 开头的命令时才有候选，`git status` 单独敲过并不管用；`docker run ng` 这类参数位置更是完全无提示。目标是把补全下沉到参数级：只要首词命令出现过，后续参数就能按前缀提示。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`，无 IPC / 存储变更）：
  - 新增 `parseArgCtx`：识别「正在输入第二词及以后」——末段非空且至少两段；末尾是空格（准备输入新参数）或只有首词时返回 null，不弹。
  - 新增 `buildArgSuggestions`：遍历历史条目，按「首词命令等于当前首词」筛选，收集其后所有以当前参数前缀开头、且未完全输入的同名参数，按「累计使用次数 → 最近使用时间」排序取前 `SUGGEST_MAX` 条；沿用整条命令补全的 shell 类别隔离与「AI 提示词不参与」口径。
  - 候选项的 `command` 以当前 `lineBuf` 为前缀构造（保留原文与引号，只替换末尾正在输入的一段），因此采纳、幽灵文字、Esc 收起等既有逻辑无需改动。
  - `refreshSuggest` 在 cd 类命令之外优先走参数级补全；`cd` 的实参仍走路径补全。
- 约束与权衡：只做历史统计，不做白名单语义（不区分 `git` 的子命令 / 分支 / 文件），也不解释 `--help`；参数按空白切分，含引号的参数按原文切段，前缀判断仍是纯字符串比较；统计范围是已加载的历史条目（≤500 条），每次按键成本是一次线性扫描，不会因历史总量增长而变慢。未新增依赖、未改键位。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）。需实机确认：①历史里有 `git status` 时，输入 `git st` 出现 `status` 候选且按频次→最近使用排序；②`git `（末尾空格）不弹；③采纳候选只补后半段、不执行；④`cd <片段>` 仍走目录补全与并列候选浮层。

## 2026-12-20 文件面板右键 / 拖拽把路径插入命令行
- 背景/动机：在命令行里引用某个文件或目录，过去只能手敲或复制路径，碰上含空格的中文目录还得自己补引号；文件面板与终端分处两侧，来回切换成本高。目标是一步把面板里的路径放到命令行光标处，且按当前 shell 的引号规则自动转义。
- 关键改动点：
  - `frontend/src/stores/termRegistry.ts`：新增前端事件 `PATH_INSERT_EVENT`（`PathInsertDetail { sessionId, paths }`）与私有拖拽 MIME `PATH_DRAG_MIME`。引号规则依赖 shell 种类，故统一由终端组件实现，面板只负责给「插哪些路径」。
  - `frontend/src/components/SftpPanel.vue`：右键菜单新增「插入路径到终端」（条目取其路径，空白处取当前目录，本地与 SSH 远端同入口）；文件行改为可拖拽，`dragstart` 写入私有 MIME 并同步选中该行。
  - `frontend/src/components/TerminalCanvas.vue`：监听 `PATH_INSERT_EVENT`（只受理本会话）；新增 `quotePath`（bash/zsh/WSL/SSH 单引号 + 内部 `'` 转 `'\''`；PowerShell 单引号 + 内部 `'` 转 `''`；CMD 双引号并把 `/` 换成 `\`）与 `insertPaths`（多路径空格拼接、只写文本不发回车，走 `beginInput` + `rememberTypedText` 与粘贴同一条输入跟踪路径）；`.term-body` 增加 `dragover` / `drop`，只受理私有 MIME。
  - `frontend/src/lib/i18n/zh-panels.ts`、`en-panels.ts`：新增 `sftp.insertPath` / `sftp.insertPathTitle`。
- 约束与权衡：只插入不执行（回到用户确认的「插入并执行」非目标）；不新增快捷键；拖拽用私有 MIME，普通文本与外部文件拖放保持原行为，不会被当成路径；插入位置由 shell 行编辑器决定，因此前台有程序运行（vim 等）时等同键入。需求卡里的「多选空格拼接」本次未覆盖——文件面板当前只有单选，插入函数已按多路径实现，面板支持多选后可直接复用（已与用户确认按单选交付）。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）；本次无 IPC / 存储变更，Rust 侧未改动。需实机确认：①本地 bash 右键文件插入得到 `'…'`，含空格路径仍是一个参数；②CMD 得到 `"C:\…"`、PowerShell 得到 `'…'`；③SSH 会话插入的是远端路径；④插入后不执行，回车才执行；⑤把文件从面板拖到终端插入同一路径；⑥把外部文本拖到终端仍按原行为。

## 2026-12-20 模糊 cd 的最高分并列改为弹层让用户选目录
- 背景/动机：`cd R` 同时命中 `RustWork` 与 `Resources` 这类同分目录时，旧实现判定「无法分辨意图」直接按原文回车，用户只能看到 `cd: 没有那个文件或目录`，还得手动补全重敲。目标是把「猜不准」变成「让用户选一下」，唯一最佳时行为完全不变。
- 关键改动点：
  - `src/local_fs.rs`：从 `pick_fuzzy_dir` 拆出 `rank_fuzzy_dirs`（返回最高分并列组，按名字排序，上限 `FUZZY_CD_MAX_CANDIDATES = 9`）；新增 IPC `fuzzy_cd_candidates(query, names) -> Vec<String>` 取代 `fuzzy_cd_pick`；`pick_fuzzy_dir` 收为单测断言入口（四级匹配规则原样保留）。
  - `src/main.rs`：注册 `fuzzy_cd_candidates`，移除 `fuzzy_cd_pick`。
  - `frontend/src/components/TerminalCanvas.vue`：`planFuzzyCd` 返回 `FuzzyCdResult`（`rewrite` / `choose`）；并列时这一次回车不发送，弹 `term-suggest term-cd` 浮层，键位复用现有候选（↑↓/Alt+K·J、Enter/Alt+L、Alt+1..9、Esc/Alt+H，不新增快捷键）；选中后一次写入「退格 + 空格 + 目录名 + 回车」；Esc/Alt+H 收起并按原文发回车；Shell 增强（ble.sh）会话不弹层，按原文执行；其他按键先收起浮层再按终端语义处理，原文仍在 shell 输入行上可继续编辑。
  - 命令粗体段与历史改为「模糊解析出结果后再登记」：并列候选期间用户敲的片段从未提交，历史与粗体都按最终执行的 `cd <目录>` 落地，不再留下一条没执行过的 `cd R`。因此删除失效的 `replaceSubmittedCommandMark` 与 `dispatchCdCwd`（`rememberHistoryLine(target)` 已覆盖同样的 cwd 事件派发）。
  - `frontend/src/lib/i18n/zh-terminal.ts`、`en-terminal.ts`：新增 `term.cdChoice.*` 四项文案。
- 约束与权衡：只在「最高分并列」时弹层；候选安全性（仅字母数字/`_`/`-`/`.`、非隐藏目录）、同名目录不改写、四级逐级放宽等规则全部留在后端，前端不重复判定。并列上限 9 条对齐 Alt+1..9。浮层只在实时底部、非 alt-screen、无密码候选时出现；300ms 内拿不到解析结果仍按原文回车，不吞键。未新增依赖、未改键位、未改存储。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零 warning；`cargo test --bin myterm local_fs` 14 passed（新增 `fuzzy_cd_candidates_separates_unique_and_tied`、`fuzzy_cd_candidates_caps_tied_group`）；`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）。需实机确认：①存在两个同分目录时 `cd <片段>` 回车弹候选，Alt+1..9 与 ↑↓+Enter 都能进入正确目录；②Esc / Alt+H 收起后原命令照常执行；③唯一命中时静默改写、不弹层；④开启 Shell 增强的 bash / Git Bash 会话不弹层；⑤候选期间按其他字符会收起浮层并可继续编辑同一行。

## 2026-12-20 Shell 增强会话关闭应用侧候选浮层，并在设置项写明
- 背景/动机：设置里已没有候选提示开关；开启 Shell 增强后 ble.sh 在 shell 侧已提供补全与行内提示，应用侧再叠一层命令历史 / 目录候选浮层会出现两套提示。要求开启 ble 时关闭候选浮层，并在增强设置上补说明。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：新增 `bleCompletes`（`shellEnhancement` 开启且会话为本地 Git Bash / bash，判定与 `ctxOnEnhance`、后端 `enhancement_applicable` 一致）；`refreshSuggest` 命中时直接收起候选浮层并返回；`watch(bleCompletes)` 让开关切换即时生效（开→收起，关→按当前输入恢复）。密码候选走独立分支，不受影响；模糊 cd 与其它输入逻辑不变。
  - `frontend/src/lib/i18n.ts`（中英）、`src/config.rs` 模板注释、`frontend/src/stores/configStore.ts` 注释：Shell 增强说明补充「这些会话的补全由 ble.sh 提供，应用侧命令历史 / 目录候选浮层关闭，密码候选不受影响」。
- 约束与权衡：只对会真正挂载 ble 的会话让位——SSH 会话不注入 ble，候选浮层保持；Linux 上 shell id 为 bash 而 `$SHELL` 指向 zsh 这类标签与实际不一致的极端情况，按标签判定会多收起一层提示（不影响命令执行）。未新增配置项、未改快捷键、未动后端逻辑。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）；`cargo clippy --all-targets --all-features -- -D warnings` 零 warning。需实机确认：①本地 bash / Git Bash 开启 Shell 增强后输入命令不再出现应用侧候选列表与幽灵文字，ble 的补全提示正常；②关闭开关后候选提示恢复；③zsh / SSH 会话候选提示不受影响。

## 2026-12-20 设置与注释文案去除对比软件表述，改为规则客观描述
- 背景/动机：用户要求模糊跳转的说明只从规则上描述、不要提及 ble，其它描述同样不提对比软件，只客观说明功能本身。
- 关键改动点：
  - `frontend/src/lib/i18n.ts`（中英）：`settings.cdFuzzy.desc` 去掉「ble.sh 模糊补全规则」/「ble.sh style fuzzy matching」，改为四级逐级放宽的顺序描述（前缀 → 子串 → 首字符相同的子序列 → 任意子序列，某一级命中即停止）；`settings.ai.note` 去掉「参考 opencode 的终端助手风格」，改为「围绕自然语言描述 → 可直接执行的命令定制」。
  - `src/config.rs`：`cd_fuzzy_match` 字段注释与 `config.yaml` 模板注释同步改为规则描述。
  - `src/local_fs.rs`：模糊匹配模块头、`fuzzy_stage_score`、`fuzzy_cd_pick` 注释改为规则化表述；测试 `fuzzy_cd_matches_substring_like_blesh_ambiguous` 更名为 `fuzzy_cd_matches_substring_level`。
  - `frontend/src/stores/configStore.ts`、`frontend/src/components/TerminalCanvas.vue`：相关注释同步改为规则描述。
- 约束与权衡：只改文案与注释，不改任何匹配/改写逻辑与原测试用例；Shell 增强项的 `ble.sh` 字样保留——那里指的是随应用内置并真实 source 的脚本资源，不是功能对比。`AICHANGELOG.md` 与 `resources/blesh/README.txt` 的历史/来源记录保持原样。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）；`cargo clippy --all-targets --all-features -- -D warnings` 零 warning。文案为纯展示内容，需实机确认设置页「cd 模糊跳转」「AI 助手」两处说明文字显示正常。

## 2026-12-20 修复 Linux 本地 bash 模糊 cd 基准目录失准（DEF-13）
- 背景/动机：用户新开本地标签、`cd Workspace` 后输入 `cd R`，回车报 `bash: cd: R: 没有那个文件或目录`，没有命中 `RustWork`。排查发现模糊匹配算法本身正常（大小写不敏感、前缀优先），失败点是「基准目录」用了错误的推算值。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：新增 `IS_WIN`；`resolveCdBase` 的真实 cwd 查询从「仅 CMD / PowerShell」放宽为「所有本地会话」（Linux 读 `/proc/<pid>/cwd`），取不到再回退按键推算。Windows 的 Git Bash / WSL 仍按 shell 类型限定——PEB 返回的是 Windows 路径，与 bash 看到的目录不一致。
- 约束与权衡：旧实现中 bash 完全依赖 `advanceCdBase` 推算，而 `~` 按「会话起始目录」展开（shell 的 `~` 是 HOME）、`cd -` 固定回起始目录、起始基准取 `props.cwd || local_cwd()` 未必等于 shell 实际起始目录，任一偏差都会让 `local_list` 列错目录，进而无命中、发原文回车。改后每次 Enter 多一次 `session_cwd` IPC（原 cmd / powershell 已如此，Linux 读 `/proc` 开销极小）。SSH 远端 shell 无法同步查询 cwd，仍走推算，属残留限制。未改后端、未新增依赖、未动快捷键。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error、vite 构建成功）通过。需实机确认：①新标签 `cd Workspace` 后 `cd R` 进入 RustWork；②`cd ~/Workspace` 后 `cd R` 同样命中；③在 myterm 目录 `cd R` 进入 resources；④Windows CMD / PowerShell 与 Git Bash 模糊 cd 不回归。缺陷已在 `.agents/knowledge/defects.md` 登记为 DEF-13 并标注修复。

## 2026-12-20 终端密码提示识别 + 「已保存密码」候选快速填入
- 背景/动机：本地 `sudo`、`ssh` 登录、`git` 拉取等场景都要手输密码，秘钥库里已有凭据对却只能人工复制；且密码属于敏感输入，不适合让前端持有明文。目标是在终端停下等密码时，按提示行自动弹出已保存密码候选，选中后由后端直接写入并回车。
- 关键改动点：
  - 新增 `src/password_prompt.rs`：`PromptMatcher` 把内置规则（`password…:`、`passphrase…:`、中文「密码 / 口令：」）与用户自定义正则统一按大小写不敏感编译；自定义规则非法只告警并跳过。`PasswordPrompt { session_id, prompt }` 为事件载荷，`prompt` 为空串表示提示结束。
  - `src/terminal/mod.rs`：新增 `TermState::cursor_line_text_into`（复用调用方缓冲取光标行可见文本）与 `is_alt_screen`；`screen_row_text` 抽出 `row_text_into` 共用，不重复实现。
  - `src/session/local.rs`、`src/session/ssh.rs`：仅在「本 tick 有新输出」时取一次光标行，alt-screen 跳过；命中状态或提示文本变化才 `emit("password-prompt")`，普通输出不产生事件。`bc_` 前缀的群发专用会话不参与检测。
  - `src/config.rs`：新增 `passwordPromptRules: Vec<String>`（默认空 = 仅内置规则），`sanitize` 去空行、单条 ≤256 字符、最多 32 条，YAML 模板输出块列表；`ConfigState::password_prompt_rules()` 供会话启动时读取一次。
  - `src/session/mod.rs` + `src/main.rs`：新增 `credential_fill_password(sessionId, credentialId)`，后端解密凭据并把 `密码 + \r` 写入会话 stdin，返回值与事件都不含明文。
  - `Cargo.toml`：声明 `regex = "1"`（已由 tauri 间接引入并锁定版本，不新增 lock 包）。
  - `frontend/src/components/TerminalCanvas.vue`：订阅 `password-prompt`，复用历史候选的画布浮层与键位（↑↓/Alt+K·J、Enter/Alt+L、Alt+1..9、Esc/Alt+H，不新增快捷键）；候选只显示用户名 / 短 id；用户在该提示下手输过字符后 Enter 交还终端，避免把手输密码替换成凭据密码；同一提示被 Esc 关闭后要等提示行内容变化才再弹。
  - `frontend/src/stores/configStore.ts`、`SettingsPage.vue`、`src/lib/i18n.ts`（中英）与 `zh-terminal.ts` / `en-terminal.ts`：设置中心终端分组新增多行规则编辑，非法正则标红提示但不阻断保存。
- 约束与权衡：识别只认「行尾是冒号」的光标行，避免 `grep password` 之类输出误弹；alt-screen（vim / less）跳过，TUI 内嵌套的 sudo 提示需手输；规则在会话启动时读取，设置页修改后对新开终端生效；候选只在实时底部展示，翻历史时收起；秘钥库无含密码条目时不弹层。不改凭据库存储结构、不自动填充、不新增手动唤出入口与快捷键。
- 知识同步：`architecture.md`（新增 `password_prompt.rs`、local/ssh 职责）、`ipc-and-events.md`（`credential_fill_password` 与 `password-prompt` 事件）、`frontend-map.md`（TerminalCanvas 密码候选）、`data-and-storage.md`（`passwordPromptRules` 字段）已同步。
- 验证：`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings` 零 warning；新增单测覆盖内置规则命中/不命中、自定义规则与非法规则忽略、光标行文本与 alt-screen 判定；`npm --prefix ./frontend run build` 结果见交付汇报。需实机确认：①本地 `sudo -k; sudo ls` 弹出候选且条目数等于秘钥库含密码条目数；②Enter 填入后命令继续执行，前端事件/DOM 无明文；③Alt+2 直选生效，Esc 关闭后同一提示不再弹、新提示恢复；④SSH 会话远端 `sudo` 与 `ssh` 登录提示同样触发；⑤手输 2 个字符后 Enter 不插入凭据密码；⑥秘钥库为空时不弹层无报错；⑦自定义规则命中、非法正则标红且被忽略；⑧`echo "password: ok"` 等普通输出不弹层。

## 2026-12-19 移除「主机子标签栏」设置项，子标签模式固定开启
- 背景/动机：「主机子标签栏」开关关闭时，分屏窗格的标签栏会列出该窗格内多个主机的全部标签，与标题栏按主机分组的表达重复且难以分辨当前在看哪台机器。该行为固定为「标签栏只列当前主机（活动标签所属主机）的会话」，设置项失去存在意义，直接移除。
- 关键改动点：
  - `frontend/src/components/SettingsPage.vue`：删除「主机子标签栏」设置行；`frontend/src/lib/i18n.ts` 删除中英 `settings.hostSubTabs.*` 三条文案。
  - `frontend/src/stores/configStore.ts`：`Config` 类型与默认值移除 `hostSubTabs`。
  - `frontend/src/components/PaneView.vue`：`barTabs` 去掉「关闭子标签模式」分支，始终按活动标签所属主机过滤；`subTabTitle` 去掉该开关判断，群发视图与自定义改名仍保持原标题。
  - `frontend/src/stores/sessionStore.ts`：`sessionTabLabel` 删除 `hostSubTabs` 参数，自动标题恒定改写为「会话 N / 连接 N」；`SessionPanel.vue`、`PaneView.vue` 两处调用同步去掉实参。
  - `src/config.rs`：删除 `host_sub_tabs` 字段、默认值、YAML 模板行与序列化变量。
- 约束与权衡：行为取「开启」分支，功能无回退入口；旧 `config.yaml` 里残留的 `hostSubTabs` 在反序列化时被忽略（结构体未声明 `deny_unknown_fields`），下次写回配置时消失，无需迁移。未新增依赖、快捷键或配置字段。
- 知识同步：`.agents/knowledge/data-and-storage.md` 配置字段表移除 `hostSubTabs` 已同步；`frontend-map.md` 未描述该项，无变更。
- 验证：`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings` 零 warning；`vue-tsc` 零 error、`vite build` 通过。需实机确认：①设置中心终端分组不再有「主机子标签栏」；②分屏窗格标签栏只列活动标签所属主机的会话，切换主机标签后子标签随之切换；③子标签与连接列表会话名显示「会话 N / 连接 N」，自定义改名保持原样；④旧配置含 `hostSubTabs: false` 时启动正常，保存后该行从 `config.yaml` 消失。

## 2026-12-19 Windows 卸载时清理资源管理器右键集成注册项
- 背景/动机：资源管理器右键集成由应用写入 `HKCU\Software\Classes\Directory\shell\MyTerm` 与 `HKCU\Software\Classes\Directory\Background\shell\MyTerm`，但 Tauri 的 NSIS 卸载流程只清自己的安装目录、开始菜单与卸载项，卸载后这两个键仍指向已删除的 exe，资源管理器里留下点了没反应的失效菜单项。
- 关键改动点：
  - 新增 `installer/nsis-hooks.nsh`：只定义 `NSIS_HOOK_POSTUNINSTALL` 宏，`DeleteRegKey` 递归删除上述两个 HKCU 键（含 `command` 子键、菜单文字与图标）。
  - `tauri.conf.json` 的 `bundle.windows.nsis.installerHooks` 指向该文件，由 Tauri 在生成安装脚本时通过 `!ifmacrodef` 插入；不定义其余三个钩子，避免升级安装时误清用户已启用的集成。
- 约束与权衡：键不存在时 `DeleteRegKey` 不报错，从未启用过集成的用户卸载同样安全；只删这两个键，不动 `HKCU\Software\Classes` 下其它内容、不改应用内注册逻辑与键名。MSI 安装包无法注入卸载动作、绿色免安装版没有卸载器，两者仍会残留失效项（本次不在范围）。未新增依赖、配置字段或快捷键。
- 知识同步：`.agents/knowledge/architecture.md`（`shell_integration.rs` 条目补卸载清理由谁负责）、`.agents/knowledge/development-workflow.md`（打包一行补 installerHooks 与钩子文件）已同步。
- 验证：`cargo check` 通过（`tauri.conf.json` 经 tauri-build 反序列化，字段名与路径合法）；已确认本机 Tauri CLI 的 NSIS 模板用 `!ifmacrodef NSIS_HOOK_POSTUNINSTALL` 插入宏，只定义该宏可正常生效。需实机确认（Windows）：①以 setup.exe 安装并在设置中启用右键集成，卸载后 `HKCU\Software\Classes\Directory\shell\MyTerm` 与 `...\Directory\Background\shell\MyTerm` 消失、资源管理器菜单项不再出现；②未启用过集成时卸载不报错；③覆盖升级后右键菜单项仍可用；④MSI 与绿色版卸载/删目录后仍会残留（已知，需按发布说明手动清理）。

## 2026-12-19 展开折叠时同串高亮跟随，不必等下一条输出
- 背景/动机：字符高亮会把单行选区登记成「追踪串」，之后靠 `syncWatchedMarks` 在滚动 / 新输出把同样文字带进视口时补标；但该函数只在 `session-output` 事件里调用。折叠态下取色时被隐藏的行不参与扫描，展开折叠又不会触发补标，于是新露出的同样文字一直没有底色，用户必须等下一条命令输出才「长」出高亮。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue` 的 `applyFoldMutation`（折叠/展开的唯一入口，含右键菜单四项与点击折叠条）：布局重算并标脏后，若当前有会话与快照，清空 `lastWatchSig` 再调一次 `syncWatchedMarks`，让新进入视口的行按已登记追踪串补标。
  - 清空 `lastWatchSig` 是针对「折叠 → 取色 → 展开」后视口首末行又回到折叠前同一签名的场景；不强制重扫会被签名短路跳过，正好漏掉用户最常走的那条路径。
- 约束与权衡：补标只在用户点击折叠/展开时执行一次（冷路径），不进 draw 与输出热路径；不新增状态、不改标记表结构与颜色清除逻辑。按色清除 / 清除全部高亮本来就整表删除并连带清掉追踪串，因此清掉后即使再折叠展开也不会重新长回来，无需额外改动。只做同串跟随，不做「选区跨折叠条时隐藏行整行跟随」；无 IPC/存储/配置/快捷键变更。
- 知识同步：`.agents/knowledge/frontend-map.md` 对 `TerminalCanvas.vue` 的描述仍准确，无变更。
- 验证：`vue-tsc` 零 error、`vite build` 通过。需实机确认：①折叠一条命令后在可见区选中文字取色，展开折叠后隐藏区内含同样文字的行立即出现同色；②重复「折叠 → 取色 → 展开」多次仍能补标（签名相同不被跳过）；③清除某色后再折叠展开，隐藏区不再出现该色；④未取过色时折叠/展开无额外标记、无卡顿；⑤折叠块超出当前快照窗口（较早的历史命令）时展开，取回行后才见高亮的行需再确认是否跟随。

## 2026-12-19 终端右键菜单折叠/展开项不可用时隐藏，不再置灰占位
- 背景/动机：右键菜单里「折叠当前命令 / 展开当前命令 / 折叠所有命令 / 展开所有命令」四项始终渲染，只在不可用时置灰。新会话没有任何可折叠命令、或没有任何折叠内容时，用户看到的是四个灰项占位，既不能点也不传达有用信息，反而不如不显示。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：新增 `ctxHasFoldItems` computed，判定四个可用态（`ctxCanFoldCurrent` / `ctxCanUnfoldCurrent` / `ctxCanFoldAll` / `ctxCanUnfoldAll`）是否有任一为真。
  - 菜单模板：四个折叠/展开按钮由 `:disabled` 改为各自的 `v-if`，只渲染当前可执行的项；折叠组上方的分隔线随 `ctxHasFoldItems` 一起隐藏，避免整组消失后与下方分隔线连成双线；下方分隔线保留，保证「清屏」与复选项之间始终只有一条分隔线。
- 约束与权衡：只调整折叠组，复制/粘贴仍保持置灰——这两项的不可用原因（无选区 / 剪贴板为空）靠位置稳定更易理解，且不在本次需求范围。可用态仍在右键打开时一次性冻结，仅渲染条件变化，不新增状态、不改折叠算法、菜单打开后的 nextTick 边界收敛逻辑无需变动；无 IPC/存储/配置/快捷键变更。
- 知识同步：`.agents/knowledge/frontend-map.md` 对 `TerminalCanvas.vue`「右键菜单（含折叠/展开当前与全部命令）」的描述仍成立，无变更。
- 验证：`vue-tsc` 零 error、`vite build` 通过（`frontend/` 下用 `./node_modules/.bin/vue-tsc && ./node_modules/.bin/vite build`）。需实机确认：①新会话右键点在普通输出区，菜单不出现任何折叠/展开项，且「清屏」下方只有一条分隔线；②右键点在一条已结束的可折叠命令行，「折叠当前命令」「折叠所有命令」出现；③折叠一条命令后右键点在折叠条上，「展开当前命令」「展开所有命令」出现；④同时存在可折叠命令与已折叠命令时四项同时出现，菜单高度与点击边界收敛正常。

## 2026-12-19 修复开发态启动报错与 Linux/macOS 原生 bash 的 cd 目录补全
- 背景/动机：`npm run tauri dev` 启动后页面被 Vite 错误遮罩覆盖：`[plugin:vite:vue] Cannot read properties of undefined (reading 'scoped')`，指向 `frontend/src/components/tab-bar-shared.css`。原因是上一轮把子标签条样式抽成共享文件后，`PaneView.vue` 与 `DirComparePanel.vue` 都用 `<style scoped src="./tab-bar-shared.css">` 引入同一份 `.css`；开发态下 `@vitejs/plugin-vue` 会把带 `?vue&type=style` 的 CSS 请求当 SFC 样式块处理，却拿不到组件 descriptor，于是读 `descriptor.scoped` 崩溃（生产构建不走该路径，故 `vite build` 正常）。
- 关键改动点：
  - `frontend/src/main.ts`：全局引入一次 `./components/tab-bar-shared.css`（与 `nerd-font.css` 同层），不再由组件以 `<style scoped src>` 引入共享 CSS。
  - `frontend/src/components/PaneView.vue`、`frontend/src/components/DirComparePanel.vue`：删除 `<style scoped src="./tab-bar-shared.css">` 整块，仅保留注释指向共享文件；组件内 scoped 状态样式（拖放目标、断线红点、重命名输入框等）不变，选择器优先级仍高于全局基础样式。
  - `tab-bar-shared.css` 文件头注释同步为「由 main.ts 全局引入一次，类名仅这两个组件使用」。
  - `src/local_fs.rs` 的 `cd_list_path`：Git Bash 路径映射只在 Windows 上对裸 `bash` 生效（`cfg!(windows) && lower == "bash"`）。此前把 Linux/macOS 的原生 `bash` 也当 Git Bash，去探测 `git-bash.exe` 必然失败，`cd_dir_names` 返回 Err，终端里表现为 `cd ` / `cd /tmp/` 完全没有目录补全。
  - 新增 Unix 单测 `cd_list_path_keeps_posix_paths_for_native_bash`：`bash` / `zsh` / `sh` 的 POSIX 路径原样直通。
- 约束与权衡：共享样式从 scoped 变为全局，依据是这些类名（`tabbar-wrap` / `pane-tabbar` / `t-tab` / `tab-new` / `tab-arrow` 等）只被这两个组件使用（`HostTabs.vue` 用 `ht-` 前缀不会冲突）；换取开发态不再崩溃、样式仍只有一份。`cd_list_path` 只调整 shell 分类，不改路径折叠与护栏逻辑；未新增依赖、配置或快捷键。
- 知识同步：`.agents/knowledge/frontend-map.md` 对 `tab-bar-shared.css` 的「样式取自共享文件」描述仍成立，无变更。
- 验证：`vite dev` 启动后请求 `PaneView.vue` / `DirComparePanel.vue` 均返回 200，控制台不再出现 plugin-vue `scoped` 报错，日志无错误；`vue-tsc --noEmit` 与 `vite build` 通过；`cargo test local_fs::` 12 项通过；`cargo clippy --all-targets --all-features -- -D warnings` 零 warning。需实机确认：①`npm run tauri dev` 启动不再弹 Vite 错误遮罩；②会话子标签与文件穿梭子标签的外观（高度、圆角、选中/悬停配色、新建与关闭按钮、溢出箭头）与修改前一致；③Linux/macOS 下输入 `cd ` 幽灵提示当前目录最匹配的子目录、输入 `cd /tmp/` 幽灵提示 `/tmp` 下子目录；④Windows Git Bash 的 `/c/Users` 一类路径补全仍正常。

## 2026-12-19 终端命令提示：幽灵 + 列表同时展示，移除「提示方式」设置与 AI 提示
- 背景/动机：命令提示方式做成设置项（列表 / 幽灵 / AI / 无）让用户先要在设置里选一种才能用；实际需求是「输入时既看到最匹配的一条续写，也能从历史列表里挑」。同时 cd 参数阶段的路径补全此前混进候选列表，列表把当前目录内容与历史混排，反而不像「历史记录」。按需求固定为「幽灵提示最匹配一条 + 列表只列历史」，并整体移除提示方式设置与 AI 提示链路。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：删除 `hintMode` computed 与全部 AI 提示子系统（`AI_HINT_*` 常量、`aiHint` / `recentAiCommands` / 定时器与版本号、`resetAiHint`、`snapshotTailText`、`requestAiHint`、`refreshAiSuggest`、`watch(hintMode)`）；新增 `ghostItem` 作为幽灵提示的唯一来源，`ghostText` 由 `ghostItem.command.slice(lineBuf.length)` 计算。
  - 提示逻辑：`refreshSuggest()` 固定按历史刷新列表（前缀至少 2 字符），排序规则不变（当前会话 → 近 24h → 使用次数 → 最近时间），列表只放历史、上限 `SUGGEST_MAX` 条；普通阶段的幽灵取 `hits[0]`。`scheduleCdDirSuggest()` 不再把目录项并入列表、也不再过滤历史，cd 参数阶段（命令后已敲空白，如 `cd ` / `cd /tmp/`）的幽灵只取「当前输入路径下最匹配的子目录」（`dirItems[0]`，没有匹配项就不提示，绝不回退历史）；只敲了 `cd`、还没敲空格时既不提示路径补全也不提示历史幽灵（此时凭空补空格会让 `cd` 与内容粘在一起），列表仍照常列历史。`filterCdHints`、`checkPathExists`、`resolveCdAbsolutePath`、路径存在性缓存等只服务「过滤 cd 历史」的代码一并删除。
  - 交互：`acceptSuggest` 拆出可接受任意条目的 `acceptItem`；→ / Alt+L 采用幽灵条目，Alt+Enter 未指定下标时执行幽灵条目，Alt+1..9 仍严格采用对应列表条目；↑↓ / Alt+J/K 切换列表选中时幽灵同步跟随，Delete 删除选中历史；列表与幽灵任一存在即接管提示键位。模板改为列表与幽灵各自独立 `v-if` 同时渲染。
  - 幽灵位置：`updateHintPos()` 中幽灵左边界由「光标右侧一格」改为光标所在格（`cursorX`）。该格本来就没有内容（光标停在这里等输入），幽灵文字直接落在这一格上，与已输入字符紧贴，视觉上是连续续写，不再空出一格。同时把 `.term-ghost` 的基线补偿从 `0.14em` 降到 `0.07em`，修正幽灵文字比画布文字偏下的观感。
  - 设置与后端：删除 `historyHintMode`（`configStore.ts` 类型与默认值、`config.rs` 字段/默认值/`sanitize` 白名单/YAML 模板与测试）；`SettingsPage.vue` 删除「命令历史提示方式」设置行，`i18n.ts` 删除中英文 `settings.historyHint.*`；删除后端 `ai_hint` 命令、`HINT_SYSTEM_PROMPT`、`AiHintRequest`、`sanitize_hint` 与对应测试，`main.rs` 移除命令注册。
- 约束与权衡：AI 智能提示与「无提示」选项随设置项一起移除（AI 聊天、git commit AI 辅助不受影响）；旧 `config.yaml` 里的 `historyHintMode` 字段在反序列化时被忽略（结构体未声明 `deny_unknown_fields`），下次写回配置时消失，无需迁移。cd 路径补全只出现在幽灵层，列表保持纯历史，因此同名路径不会在列表里重复出现；未新增依赖、快捷键或配置字段。
- 知识同步：`.agents/knowledge/data-and-storage.md`（配置字段表移除 `historyHintMode`）、`.agents/knowledge/ipc-and-events.md`（命令表移除 `ai_hint`）、`docs/KEYMAP.md`（提示键位改为幽灵 + 列表同时展示、去除「无提示」设置说明）、`README.md`（补全特性描述）已同步；`frontend-map.md` 中幽灵文字位移描述仍准确，无变更。
- 验证：`vue-tsc --noEmit` 与 `vite build` 通过；`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings` 零 warning；`cargo test config::` 12 项通过。需实机确认：①设置中心「终端」分组不再有「命令历史提示方式」，无 AI 智能提示 / 无提示选项；②输入超过 2 个字符即出现幽灵续写与历史列表，两者可同时可见；③只敲 `cd` 时不出现幽灵提示（列表仍列历史），敲下空格后幽灵提示当前目录最匹配的子目录，输入 `cd /tmp/` 时幽灵提示 `/tmp` 下最匹配的子目录，列表只列历史 `cd …` 命令且不出现当前目录内容；④→ / Alt+L 采用幽灵条目，Alt+Enter 执行幽灵条目，Alt+1..9 执行对应列表条目；⑤↑↓ / Alt+J/K 切换选中时幽灵文字跟随变化，Delete 删除选中历史；⑥cd 路径不存在或没有匹配子目录时幽灵不显示、不报错，候选列表仍列历史；⑦旧配置含 `historyHintMode` 时启动正常，保存后该字段从 `config.yaml` 消失；⑧输入 `cd W` 时幽灵 `orkspace` 紧贴 `W`、中间无空格，且与已输入文字同一基线、不下沉，缩放字号与开启行号/时间戳后仍对齐。

## 2026-12-19 文件穿梭整合数据摆渡：移除独立摆渡面板，文件穿梭支持多子标签
- 背景/动机：数据摆渡（一个源 → 多个目标）与文件穿梭（成对双向）在交互与代码上高度重叠，保留两套入口让用户难以判断该用哪个。按需求把「成对主机之间传文件」收敛到文件穿梭：每个子标签管理一对主机，移除数据摆渡面板与一对多分发。
- 关键改动点：
  - 后端：删除 `src/ferry.rs`（`ferry_start` / `ferry_cancel`、传输 worker、`ferry-*` 事件与目标进度聚合）；新增 `src/sftp_endpoint.rs`，把仍被文件穿梭依赖的临时连接能力改名为 `sftp_prepare` / `sftp_release`（`ep_` 前缀、20 秒连接超时、凭据对解析、不启用 X11），临时 session id 用「毫秒 + 原子序号」保证同毫秒多子标签连接同一主机也唯一；`main.rs` 更新模块与命令注册；`session/ssh.rs` 的 `ferry_connect` 改名 `connect_sftp_endpoint` 并同步注释；`sftp.rs` 删除只服务摆渡自定义流水线的 `open_sftp_with_config`。
  - 前端：`panelStore` 移除 `data-ferry` 面板、`Alt+Shift+V` 与默认 Dock 项；删除 `DataFerryPanel.vue`、`FerryBrowseDialog.vue`、`ferryStore.ts`；`App.vue`、`SidePanel.vue`、`icons.ts` 移除对应挂载/图标；i18n 删除 ferry 文案并补充子标签文案。
  - `dirCompareStore`：由单实例状态改为「子标签列表 + 激活子标签」；每个子标签独立持有左右主机/路径/条目/勾选/统计/连接/进度/冲突，传输事件按 `transferId` 派发给所属子标签；关闭子标签释放该标签自建的 `ep_` 连接，关闭最后一个自动补空白标签；页面卸载释放全部连接但保留子标签状态。
  - `DirComparePanel.vue`：顶部新增子标签条（标题为「左主机 ⇄ 右主机」、`+` 新建、`×` 关闭），所有读写切到激活子标签；切换子标签时收起右键菜单。
  - 子标签条与会话子标签完全同款：抽取 `frontend/src/components/tab-bar-shared.css`（标签条 / 标签 / 关闭 / 新建 / 溢出滚动箭头）与 `frontend/src/lib/tabBarScroll.ts`（溢出判定、滚轮横滚、激活标签自动滚入可视区），`PaneView.vue` 与 `DirComparePanel.vue` 各自 `<style scoped src>` 引入并调用同一 composable；两端结构、类名、配色、圆角、高度、溢出箭头与双击空白新建行为一致，不再各写一份。
  - 功能按钮统一为 dock 图标风格：`dc-shuttle-btn` 更名为 `dc-icon-btn`，去掉边框与底色块，使用 Nerd Font 字形（`nerdIcons.ts` 新增 `compare` / `anglesLeft` / `anglesRight` / `trash` / `eraser` / `arrowUp` / `checkSquare`，码位按打包字体 cmap 与字形名校对），hover 提亮到正文色并放大 1.12；栏头「上级 / 全选」由文字按钮改为同一套 `.dc-icon-btn.sm`（24px，与 26px 路径输入同高），「清空选择」改为橡皮擦图标；对比按钮在左右两栏都列出文件前禁用（`canCompare` 增加两侧条目非空判断）。
  - 端点选择框与路径输入框改为与文件管理顶部路径输入同款：透明底、仅下边框、无圆角，聚焦时下边框加粗为强调色（`padding-bottom` 补偿 1px 防文字上跳），占位文案弱化，输入框字体改为继承 UI 字体。
  - 修复标题栏文件穿梭主标签图标错误：`HostTabs.vue` 未识别 `DIR_COMPARE_HOST_KEY`，此前落到主机图标兜底；改为 `nf-fa-exchange` 双向箭头 + 强调色，标题文案改为随语言切换取 `panel.dir-compare.title`。
  - 修复中间删除按钮只删左栏：新增 `deleteSelected`，一次确认后删除左右两栏全部已勾选条目（两侧并行执行），按钮在任一侧有选中时即可用；右键菜单仍按点击侧单独删除。
  - 全选按钮状态化：某侧当前列出的条目全部选中后，按钮从勾选方框（`nf-fa-check_square_o`）变为空方框（`nf-fa-square_o`），提示文案改为「清空选择」，点击即取消该侧全选；左右两侧独立判断。
  - 修复文件穿梭点「开始对比」后整窗无响应：①`local_fs::local_list` 改为 async command 内部 `tokio::task::spawn_blocking`，递归对比的上千次列目录不再在主线程执行；②两栏列表改为固定行高虚拟滚动（`.dc-row` 定高 22px，只渲染可视区 ±8 行，外层 spacer 撑出滚动条），避免一次性插入上万行 DOM；子标签切换与条目数量变化时重算可视区并复位滚动。
  - 移除对比功能与「开始对比」按钮：`DirComparePanel.vue` 删除按钮、统计条、状态徽标与状态色条；`dirCompareStore.ts` 删除 `analyze` / `listTree` / `hashOf` / `stats` / `hashedPairs` / `analyzing` 与 `SideEntry.status`；后端删除 `dir_compare_hash` 流式摘要实现及测试；设置中心移除「文件穿梭」对比规则分组与 `compareRule` 配置（`config.rs` 结构体/默认值/清洗/config.yaml 注释同步删除）。
  - 原对比按钮位置新增「同步进入」开关：图标 `nf-fa-link`，选中态用强调色并带 `aria-pressed`，开关状态存于各子标签的 `syncFollow`；开启后任一侧进入**直接子目录**（双击、右键「进入」、路径栏回车）时，若另一侧当前目录下存在同名子目录则跟随进入，没有同名目录则不动作。匹配范围仅限两侧当前目录的直接子目录，「上级」与切换端点不触发跟随，左右两侧独立判断。
- 约束与权衡：一对多分发、逐目标路径与摆渡路径浏览弹窗随面板一起移除；子标签状态只存内存，不写布局/数据库，应用重启回到一个空白标签；关闭子标签会摘除临时连接（在途传输任务持有 handle 的 Arc，不受影响）；允许跨子标签并发传输，冲突决策按 `transferId` 隔离；旧 `ui_layout` 中的 `data-ferry` 记录在加载时按未知面板忽略，无需数据迁移；未新增依赖、快捷键或配置字段。
- 知识同步：`.agents/knowledge/architecture.md`、`frontend-map.md`、`ipc-and-events.md`、`data-and-storage.md`、`docs/KEYMAP.md`、`README.md` 已同步；`development-workflow.md` 无变更。
- 验证：`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings` 零 warning；`npm --prefix ./frontend run build`（vue-tsc 零 error、vite build 成功）通过。AC 摘要：AC1 Dock 无数据摆渡且 `Alt+Shift+V` 无反应、`Alt+Shift+E` 打开文件穿梭；AC2 子标签新建/切换/关闭、关闭最后一个后补空白标签；AC3 子标签间主机/路径/列表/勾选隔离；AC4 对比统计与进度不串标签；AC5 两标签并发传输与冲突决策互不影响；AC6 关闭子标签回收 `ep_` 连接、已打开终端不受影响、重开页面保留子标签状态；AC7 ferry 命令/事件不存在且编译门槛通过。需实机确认：①Dock 与快捷键行为；②子标签增删切与标题；③两对主机交替操作状态不串；④两个子标签同时穿梭各自进度与冲突；⑤关闭子标签后连接回收（无 `sftp_release` 告警）、已打开 SSH 终端不断；⑥关闭文件穿梭标签再打开，子标签与路径仍在；⑦文件穿梭子标签与终端会话子标签外观完全一致（高度、圆角、未选中/选中/悬停配色、图标、关闭与新建按钮），标签溢出时两侧出现同样的滚动箭头，双击标签条空白处新建子标签；⑧左右两栏未列出文件时对比按钮置灰不可点、任一侧为空目录仍禁用，中间五个按钮与栏头「上级 / 全选」均为无底色图标、hover 提亮放大，「清空选择」显示橡皮擦图标；⑨端点选择框与路径输入框与文件管理路径输入观感一致（透明底、下划线、聚焦加粗强调色）；⑩标题栏文件穿梭主标签显示双向箭头图标（强调色），切换界面语言后标题同步变化；⑪仅左栏、仅右栏、双侧勾选后点中间删除键均能删除，确认框数量为两侧合计；⑫某侧点全选后按钮变为空方框、再点即取消该侧全选，另一侧选中状态不受影响；⑬在本机大目录（如 home、项目目录）浏览时窗口保持可操作，滚动两栏到中段/末尾行显示、点击、双击进入、右键菜单均正常；⑭中间按钮列依次为同步开关 / 复制到左 / 复制到右 / 删除 / 清空，对比按钮、统计条与状态徽标已消失，设置中心不再有「文件穿梭」分组；⑮开启同步进入后：一侧双击进入 `a` 目录，另一侧当前目录有 `a` 则跟随进入、没有则停留；路径栏回车进入直接子目录同样跟随；点「上级」与切换端点不跟随；关闭开关后两侧完全独立；开关状态在切换子标签后各自保留。

## 2026-12-19 终端：折叠标记改为「－/＋」方框按钮 + 左侧 2 格层级标记区（竖线）
- 背景/动机：用户反馈折叠命令行前的箭头辨识度一般，希望改成代码块折叠那样的加减号（展开「－」、折叠「＋」，圆角方框描边）；随后又要求「所有输出内容前面加竖线标识」，并选定「全局 2 格标记区」方案：整屏内容统一右移 2 格，命令行画折叠按钮、命令块输出行画层级竖线。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：`commandGroupAtLine` → `commandBlockAtLine`（按命令组二分定位，返回所属组、下标与「命令行 / 输出行」判定）；新增 `contentShiftX` / `contentShiftCells`（整屏右移 2 格，alt-screen 返回 0）；删除只服务折叠命令行的 `commandLineShift`；`FoldRange` 去掉旧箭头用的 `cmdEnd`。
  - 绘制：`drawFoldChevron` → `drawFoldToggle`（2 格标记区内圆角方框 + 「－/＋」，`arcTo` 拼角，`FOLD_MARK_FG` 描边）；新增 `drawBlockSpine`（命令块输出行的整行竖线，与方框同竖轴），收拢行 `drawFoldElbow` 线宽与竖线统一；两套绘制分支（折叠虚拟视图 / 普通快照）都先画标记、文字统一从 `gw + contentShiftX()` 起笔。
  - 交互：`foldChevronAt` → `foldToggleAt`（点「－」折叠、点「＋」展开，按钮区不参与选择）；`cellFromEvent` 扣回留白格数；命令粗体、字符高亮、选区、搜索命中底色、光标与 IME 承载层、补全幽灵文字统一跟随 `contentShiftX`；AI 提示符/状态区同步右移。
  - 输出行竖线只画在该命令「输出区间」内（最后一条命令止于当前输入行之上、当前输入行不画），命令头内容被复用（行号复用/清屏）时整块标记与竖线都不画。
- 约束与权衡：整屏右移 2 格意味着每行少 2 列可用宽度，超宽行右端会被裁掉 2 格（用户已确认接受）；alt-screen（top/vim 等）不缩进、不画标记，TUI 保持整列宽排版，因而进出全屏程序会有 2 格位移；无输出可收起的命令（`cd`/`clear`）只留缩进不给按钮；折叠仍是纯前端虚拟视图，不改后端与命令组登记；每帧对可见命令行/输出行多做一次 `groupHeaderValid` 校验（行数级，与既有粗体逐字校验同量级）。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error、vite build 成功）通过。需实机确认：①整屏内容右移 2 格、左侧标记区不压正文；②执行命令后命令行出现「－」方框，其输出行左侧有连续竖线，竖线与方框对齐；③点「－」收拢为「└ 已折叠 N 行」、按钮变「＋」并接到上方竖线，点「＋」展开；④当前提示符行不画按钮与竖线；⑤`cd`/`clear` 等无输出命令只有缩进无按钮；⑥命令粗体、字符高亮、搜索命中底色、选区、点击列、AI 提示符与补全幽灵文字随留白对齐；⑦top/vim 等 alt-screen 不缩进、不出现标记；⑧右键菜单折叠/展开与折叠全部仍正常。

## 2026-12-18 终端：修复 TUI 按键污染键入缓冲导致后续命令折叠无反应（DEF-12）
- 背景/动机：用户报告「`top` → 退出 → 折叠正常；接着跑 `ss`（大量输出）再折叠，右键菜单可点但画面无变化；启动后直接跑 `ss` 折叠正常」。DEF-11 只收紧了输入起点登记，可打印字符仍无条件累加进 `lineBuf`：top 里按 `q` 让缓冲残留 `q`，随后输入 `ss` 变成 `qss`；Enter 时 `readInputSpan()` 因「画面 `ss` / 缓冲 `qss`」两条策略均失败，最终按 `qss` 登记命令段，折叠时 `groupHeaderValid` 与画面文本对不上 → 该折叠被判失效并 `unfoldGroup`，表现为点了没反应（命令历史也被记成 `qss`）。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：`beginInput` 改为返回「本次按键是否属于 shell 命令行输入」；可打印字符分支只有 `beginInput()` 成立（已有输入起点或刚在提示符行建立起点）才写 `bufferStale` / `lineBuf` / `refreshSuggest`。顶层 TUI（top/less 等）里的按键不再进入键入缓冲，后续命令按画面原文登记，折叠头校验通过。
- 约束与权衡：只收紧键入缓冲的写入条件，不改提示符判定规则、折叠区间计算、命令段登记与历史入库逻辑；提示符启发式沿用 DEF-11 的 `atPromptLine()`（`$ # > % ❯ λ :` 结尾），不新增依赖/IPC/配置项。副作用：提示符不以上述字符结尾的自定义提示符不再逐字累积 `lineBuf`（与 DEF-11 已存在的输入起点限制同源）。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error、vite build 成功）通过。需实机确认：①`top` → `q` 退出 → 折叠 top 正常 → 跑 `ss` 后折叠 ss 立即收拢为「└ 已折叠 N 行」；②启动后直接跑 `ss` 折叠仍正常；③top 里按 `q` 后执行历史记录，命令为 `ss` 而不是 `qss`；④在 top/less 里按键期间不出现命令候选幽灵文字；⑤普通输入、Tab 补全、方向键召回历史的粗体与入库不回归。
- 缺陷登记：`.agents/knowledge/defects.md` 新增 DEF-12 并标注已修复。

## 2026-12-18 终端：修复 TUI 按键污染输入起点导致折叠末行漏折（DEF-11）
- 背景/动机：用户报告在非全屏形态的 `top` 里按 `q` 退出后折叠该命令，`已折叠 N 行` 下方残留 top 输出的最后一行。截图与代码链路确认：`q` 走可打印字符分支触发 `beginInput()`，把光标所在的 top 输出末行登记成输入起点，`foldTailEndLine` 用它保护当前输入行，折叠收尾被截到末行之前。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：`beginInput` 增加 `snap.is_alt` 与 `atPromptLine()` 判定，只有光标停在提示符行才登记输入起点，top/less 等非全屏 TUI 里的按键不再污染跟踪；`handleSnapshotFoldTransitions` 在 alt-screen 进出时 `resetInputTracking()`，避免次屏行号（`history_size=0`）串到主屏。
- 约束与权衡：只收紧输入起点登记条件，不改折叠区间计算、命令粗体登记与 `foldTailEndLine` 的保护语义；提示符判定沿用既有 `atPromptLine()` 启发式（`$ # > % ❯ λ :` 结尾），不新增依赖/IPC/配置项。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error、vite build 成功）通过。需实机确认：①非全屏 `top` 按 `q` 退出后直接折叠，提示符上方无残留输出行；②输入自动折行的长命令后折叠上一条命令，当前输入首行不被吞；③alt-screen TUI 按键退出后折叠正常；④普通命令粗体/候选/历史召回与折叠展开回归正常。
- 缺陷登记：`.agents/knowledge/defects.md` 新增 DEF-11 并标注已修复。

## 2026-12-18 终端：折叠视觉改为树形（朝右箭头 + `└ 已折叠 N 行`）
- 背景/动机：原折叠条是整行浅底色 + `▸ 已折叠 N 行输出`，与终端内容割裂；用户要求改成 tree 风格：被折叠的命令行前带箭头、隐藏输出收成一行 `└ 已折叠 N 行`，箭头与侧栏主机列表同款，且不给终端永久占宽。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：`FoldRange` 增加 `cmdEnd`；新增 `foldOfCommandLine` / `foldLineShift`（按命令行范围二分 O(log F)，供文字与叠加层共用）与 `foldChevronAt` 命中判断；折叠命令行（含自动折行续行）整体右移 `FOLD_INDENT_CELLS`=2 格，首行缩进区用 ctx 描边画朝右 chevron（fgDim、圆角、线宽/尺寸按行高换算，与侧栏 14px 箭头观感一致）；隐藏区间替换成一行「描边 `└` 折线 + 弱化文字 `已折叠 N 行`」，删除整行底色与 `FOLD_BAR_BG`，新增 `FOLD_MARK_FG`。
  - 叠加层与命中：命令粗体、字符高亮、选区、搜索命中底色统一按 `foldLineShift` 右移；`cellFromEvent` 按行扣回缩进格数，保证拖选/双击选词命中与文字对齐；点击收拢行或命令行左侧箭头都展开该命令。
  - `frontend/src/lib/i18n/zh-terminal.ts` / `en-terminal.ts`：折叠文案改为「已折叠 {n} 行」/「{n} lines folded」。
  - `.agents/knowledge/frontend-map.md`、`architecture.md`：同步 tree 折叠视觉、缩进/叠加层映射与收拢行交互。
- 约束与权衡：仅绘制层改动，折叠区间计算、虚拟滚动、右键菜单、快捷键、持久化均不变；未折叠行坐标与显示不变；缩进只在折叠命令行生效，宽度接近整行的长命令右侧最多被裁 2 格；16ms 绘制路径零 clone，行偏移复用折叠布局缓存做二分查询，不新增 IPC/依赖/配置项。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error、vite build 成功）通过。需实机确认：①折叠命令首行左侧显示朝右描边箭头，命令文字与自动折行续行整体右移 2 格；②隐藏输出只剩一行「└ 已折叠 N 行」、无整行底色，继续输出时 N 实时增长且底部提示符/输入行保留；③点击收拢行或箭头均展开，展开后缩进/箭头/折线全部消失；④折叠命令行上拖选、双击选词、字符高亮、搜索命中高亮、命令粗体与文字对齐；⑤开启行号/时间戳后 gutter 正常、缩进叠加在其右侧；⑥切换主题后箭头/折线与提示文字颜色跟随；⑦未折叠命令与输出行显示、滚动与搜索定位行为不变。

## 2026-12-18 终端：命令输出折叠（纯前端虚拟视图 + 按行号补取行）
- 背景/动机：终端长输出会把历史命令与上下文顶出视野，需要在不改变终端缓冲区的前提下折叠命令输出：保留命令行（含自动折行）与底部提示符/输入行，折叠后显示可点击折叠条，右键菜单可折叠/展开当前与全部命令；折叠期间新输出实时计入折叠区，搜索、选区、复制、高亮、命令粗体等既有行为不受破坏。
- 关键改动点：
  - `src/terminal/mod.rs`：抽取 `row_runs` 供 `snapshot()` 与新增 `fetch_lines()` 共用（保证文本/颜色逐格一致）；新增 `FetchedLine` / `TermLines` 与只读 grid 的 `TermState::fetch_lines`（按 1-based 绝对行号取回，越界行忽略，动态回填时间戳，不改滚动/脏状态）；新增单测 `fetch_lines_matches_snapshot_and_ignores_out_of_range`。
  - `src/session/mod.rs` / `src/main.rs`：新增 `TERM_FETCH_LINES_MAX = 4096`、`SessionRegistry::fetch_lines`（短锁只读、超限报错）与 `term_fetch_lines` command 并注册。
  - `frontend/src/stores/termRegistry.ts`：`addCommandSpans` 同步生成按 `startLine` 升序的命令组 `CommandGroup`（重叠去重、上限 2048），`removeCommandSpans` / `clearCommandSpans` 同步维护；新增按会话隔离且不持久化的 `foldedGroups` 与 `getCommandGroups` / `getFoldedGroups` / `hasAnyFold` / `isGroupFolded` / `foldGroup` / `foldGroups` / `unfoldGroup` / `unfoldAllGroups`；新增前端可取消事件 `SEARCH_LOCATE_EVENT`（`SearchLocateDetail { sessionId, lineNo }`）。
  - `frontend/src/components/TerminalCanvas.vue`：
    - 折叠虚拟视图：按命令组计算隐藏区间（下一条命令首行之前；最后一条命令用 `foldTailEndLine` 隐藏到光标行之上，并用 `inputStartLineNo` 保护正在编辑的自动折行输入），新输出持续并入最后一条折叠区并实时更新条上 `N`；`FoldLayout` / `FoldRange` 缓存（脏标记驱动），折叠条/隐藏区按虚拟索引二分 `O(log F)` 定位，绘制折叠条与主题色；视口外历史行经 `term_fetch_lines` 批量取回并缓存（上限 2048 行、单批 4096 行、在途合并、越界/失败保留防重时间戳）。
    - 视口与交互：折叠态后端保持 `display_offset=0`，滚轮 / 滚动条 / 翻页 / 拖拽自动滚屏 / 搜索定位全部在本地虚拟坐标（`foldViewTop` / `foldPinnedBottom`）运作；折叠条点击展开并保持顶行锚点；切换折叠模式与本地复位清理 `pendingScroll` 防跨模式滚动串扰；离开底部收起候选与 AI 浮层。
    - 右键菜单：新增折叠当前命令 / 展开当前命令 / 折叠所有命令 / 展开所有命令四项；打开时按右键位置所属命令行、输出区或折叠条冻结启用状态，无法归属时置灰；动作后焦点还给 IME 承载层。
    - 既有能力适配：选区 / 复制 / 全选 / 选词 / 字符高亮 / 搜索高亮 / 命令粗体 / 提示定位 / gutter 均按可见行或绝对行号映射；复制只包含可见行；输入跟踪改按快照 grid 行（`lineAtSnapshotRow`）取值，方向键分支先 `scrollToPrompt()` 再 `beginInput()`；`syncWatchedMarks` 折叠态签名扫描零数组分配。
    - 失效与清理：清屏、进入 alt-screen、resize / 几何变化、SSH 断线或激活、重绑新会话、历史缩短、ring buffer 轮转（行号复用：命令头内容指纹校验 + 快照首行指纹变化）自动取消折叠并清取行缓存；无折叠路径不增加布局/取行/IPC 开销；卸载时复位本地折叠视图。
  - `frontend/src/components/SearchPanel.vue`：点击搜索结果先派发可取消的 `SEARCH_LOCATE_EVENT`；画布受理（命中折叠区时自动展开所属命令并在虚拟视口居中，或折叠态下直接定位）则不再调用 `term_scroll_to`，无折叠时仍走原后端滚动。
  - `frontend/src/lib/i18n/zh-terminal.ts` / `en-terminal.ts`：新增折叠菜单四项与折叠条文案（`term.ctxMenu.foldCurrent` 等、`term.fold.bar`）。
  - `.agents/knowledge/`：`architecture.md`、`ipc-and-events.md`、`frontend-map.md` 同步折叠数据流、`term_fetch_lines` 契约与职责。
- 约束与权衡：折叠只影响显示、不修改后端缓冲区；不新增依赖、不新增或修改快捷键、不折叠 alt-screen/TUI、不持久化折叠状态、按会话隔离。折叠态通过本地虚拟滚动避免后端滚动 IPC；无折叠时布局走 `ensureFoldLayout` 缓存 O(1)，16ms 快照推送路径不增加 clone/IPC。折叠布局失效点覆盖命令提交/改写、快照变化、展开全部、清屏与失效条件；取行请求失败或后端忽略越界行时不立即清防重标记，避免每帧重发。
- 验证：`cargo check`、`cargo clippy --target-dir target/check --all-targets --all-features -- -D warnings`（零 warning）、`cargo test --target-dir target/check --bin myterm fetch_lines`（1 passed）、`npm --prefix ./frontend run build`（vue-tsc 零 error、vite build 成功）均通过；`rustfmt` 已格式化本次改动的 Rust 文件。需实机确认：①终端执行输出后右键菜单四项启用/置灰正确，点击折叠/展开当前与全部命令生效；②折叠条显示 `▸ 已折叠 N 行输出` 且点击展开，最后一条命令折叠保留底部提示符与输入行，新输出期间 N 实时增长；③折叠态滚轮、滚动条拖拽、Shift+PageUp/PageDown、拖拽选区自动滚屏正常，选区/复制/全选只作用于可见行；④搜索命中折叠区并点击后自动展开对应命令并定位高亮；⑤长命令自动折行时折叠当前命令不吞掉正在输入的行；⑥清屏、进入 vim/top 等 alt-screen、resize、SSH 断线重连后折叠自动取消；⑦不同会话折叠状态互不影响，重启应用不保留折叠；⑧切换主题后折叠条配色跟随，行号/时间 gutter、命令粗体与高亮渲染正常。

## 2026-12-18 终端：cd 输入按路径实时提示真实子目录（覆盖 CMD/PowerShell/Git Bash/WSL/SSH）
- 背景/动机：用户希望在现有历史匹配 / 幽灵提示基础上，`cd` 命令按当前已输入的路径实时列出真实子目录：`cd ` 列当前目录，`cd /tmp/` 列 `/tmp` 下的 a/b/c，并把最匹配项排在最前。要求覆盖本地各 shell 与 SSH；WSL 取 UNC 直读（仅 WSL2 可靠）。
- 关键改动点：
  - `src/local_fs.rs`：新增 `cd_dir_names(shell, path)`，返回目标目录的子目录名；纯函数 `cd_list_path` 集中做路径翻译——Git Bash `/c`→`C:`、`/home`/`/usr`→Git 安装根；WSL `/mnt/c`→`C:`、POSIX 路径→`\\wsl$\<发行版>\...`；UNC 直通；空路径按 shell 回退 home。复用既有 `list_dir` / `checked_path`，新增 6 个单测。
  - `src/session/local.rs`：`find_git_bash_path` 改 `pub(crate)`，供路径翻译复用，行为不变。
  - `src/main.rs`：注册 `cd_dir_names`。
  - `frontend/src/components/TerminalCanvas.vue`：候选项加 `kind: "dir"` 来源标记；新增解析目录目标、抓取（80ms 防抖 + 5s TTL 缓存 + 并发去重）、前缀/子串排序、与历史候选合并去重（目录项置顶）的流水线；版本号守卫防止过期结果与关闭后回弹；目录项隐藏删除入口且不写历史；采纳 / 幽灵文字沿用既有后缀计算；卸载时清理定时器。
  - `.agents/knowledge/ipc-and-events.md`：命令表补 `cd_dir_names`。
- 约束与权衡：不新增依赖、不改键位（复用 Alt+1..5 / J/K / L / Enter / H / Esc）；SSH 复用 `sftp_list`，不让 `local_fs` 反向依赖 SSH 句柄；列目录只在 cd 参数阶段触发、不进绘制热路径；WSL1 无 UNC 时静默无候选；目录项 id 用独立负区段避免与历史乐观 id 冲突。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test local_fs`（12 passed）、`npm --prefix ./frontend run build`（vue-tsc 零 error）均通过。需实机确认：①本地 cwd 有 alpha/beta，`cd ` 后出现对应候选；②`/tmp` 有 a/b/c，`cd /tmp/` 出现三条，续输 `cd /tmp/a` 只剩 a 开头且置顶；③目录项与历史项同列表且 Alt+1..5/J/K/L/Enter 行为一致，Delete 不删目录项、历史面板无该条；④Git Bash `cd /c/` 列 C:\、`cd /home/` 列 Git 根 home；⑤WSL2 `cd /home/` 列发行版 home 子目录、`cd /mnt/c/` 列 C:\；⑥SSH `cd ` 列远端 home 子目录；⑦`historyHintMode=off`、alt-screen、回看、断开时无目录提示；⑧快速连打只展示最新结果不闪烁。

## 2026-12-18 终端：修复 Alt+L 采用候选后回车丢失命令粗体（改写类 cd 命令按最终回显登记）
- 背景/动机：用户报告输入 `cd ` 弹出历史候选，`Alt+L` 采用后整行显示粗体，按回车执行后粗体消失。2026-12-16 跨平台路径改写曾把「改写后回显文本变化导致粗体不匹配」记为已知外观取舍，本次按缺陷修复。
- 根因：输入阶段当前行粗体用 `lineBuf`（候选全文）+ 前缀匹配（partial）绘制，所以采用后可见粗体；Enter 时 `markSubmittedCommand()` 按改写前的原文登记 `CommandSpan`，随后 `planPathAdapt`（跨平台路径改写）或 `cdFuzzyMatch`（模糊 cd，异步）用退格改写参数，终端最终回显文本与登记原文不同，`drawCommandBold` 绘制前的严格相等校验失败 → 整段不画，表现为回车后粗体消失。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：
    - `PathAdaptPlan` / `FuzzyCdPlan` 增加 `finalText`（原命令前缀 + 空格 + 写入 PTY 的新参数，含 CMD `/d` 与引号规则），与最终回显逐字一致。
    - Enter 分支把 `markSubmittedCommand` 移到 `pathPlan` / `fuzzyPlan` 计算之后：路径改写同步按 `pathPlan.finalText` 登记；模糊 cd 先按原文登记，解析命中后由 `replaceSubmittedCommandMark` 覆盖为最终文本。
    - `markSubmittedCommand` 返回定位信息（行号、起始列、列宽、已登记文本）；`parseFuzzyCdArg` 返回命令前缀。
  - `frontend/src/stores/termRegistry.ts`：新增 `removeCommandSpans(sessionId, lineNos)`，改写覆盖前按旧原文算出占用行号并清除，避免旧折行残段残留。
  - `.agents/knowledge/defects.md`：登记 DEF-10 并标注已修复。
- 约束与权衡：不动 Rust 快照内容，保持热路径零 clone；`drawBoldRange` 严格校验保留（行号复用或内容被改时仍不贴错）；只在确定性改写（路径改写同步 `finalText`、模糊 cd 命中后覆盖）时更新登记，模糊 cd 解析失败/超时仍按原文，不改变 Enter 语义。
- 验证：`npm.cmd --prefix ./frontend run build`（vue-tsc 零 error、vite 构建成功）通过。需实机确认：①Git Bash 输入 `cd ` 出现候选，Alt+L 采用一条带 Windows 路径的 `cd E:\...` 候选后回车，执行后该命令行仍为粗体；②CMD/PowerShell 采用 `/c/...` 候选回车同理；③开启 `cdFuzzyMatch` 手敲 `cd <目录片段>` 回车，目录被改写进入后命令行仍为粗体；④无改写的普通候选（如 `cd project`）Alt+L + Enter、手输命令、历史上下键召回仍正常加粗。

## 2026-12-18 文件穿梭：对比按钮移入中间按钮列并改为圆角图标样式
- 背景/动机：对比按钮此前是两栏中间顶部的一个文字按钮（`dc-btn primary`），与中部垂直居中的穿梭按钮列分离，视觉重心分裂；用户要求与复制按钮一致——放到中间、圆角矩形、内部用问号类图标。
- 关键改动点（`frontend/src/components/DirComparePanel.vue`）：
  - 对比按钮从 `dc-center` 顶部移除，改为 `dc-shuttle` 按钮列顶部第一个按钮，复用 `dc-shuttle-btn` 样式（34×34、圆角 6px、hover 描边 accent），内容为 `?`；与既有 `«` / `»` / `×` 字形按钮同字体同风格。
  - 交互语义不变：无选前置条件、`analyzing` 时禁用；`title` 动态显示「开始对比 / 对比中…」，补 `aria-label`（图标按钮的可访问性标注）；对比进度反馈仍由顶部 `dc-toolbar` 的已哈希计数承担。
  - 清理随之失效的 `.dc-btn.primary` 与 `.dc-compare-btn` 两条 scoped 样式；组件头注释的位置描述同步更新。
- 约束与权衡：按钮列整体垂直居中（`margin: auto`）不变，对比加入列首符合「对比 → 复制 → 删除 → 清空」的操作顺序；未保留 primary 强调色以完全对齐复制按钮观感，标签信息由 tooltip 与 `aria-label` 承载；i18n 复用现有 `dirCompare.compare` / `dirCompare.analyzing` 键，无新增键位。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；需实机确认：中间按钮列垂直居中且对比按钮为圆角 `?` 图标、悬停显示「开始对比」、对比进行中按钮置灰且顶部出现已哈希计数。

## 2026-12-18 修复 DEF-09：新建子标签「沿用当前目录」取值不稳
- 背景/动机：用户报告加号新建子标签偶发不跳 / 跳错——取不到目录就静默回家、`cd X && cmd` 复合写法不跟踪、opencode 类 TUI 与嵌套 SSH 场景识别失败。按缺陷文件四子项逐一处理。
- 关键改动点：
  - `frontend/src/stores/termRegistry.ts`：`sessionCwd` 改存 `{ path, at }`，新增 `getSessionCwdInfo` / `clearSessionCwd`。
  - `frontend/src/stores/paneStore.ts`：`resolveLiveCwd` 末行改回退 `tab.cwd`（不再静默回家）；PEB 类仅在跟踪值陈旧（>2s、`CWD_TRACK_STALE_MS`）时才用 `session_cwd` 更正。
  - `frontend/src/components/TerminalCanvas.vue`：`extractCdTarget` 按 `&&`/`;` 取首段识别 cd（管道/重定向/反引号仍放弃）；`readInputSpan` / `rememberHistoryLine` 在 `snapshot.is_alt` 时直接返回；提交 `ssh <host>` 时 `clearSessionCwd`，避免外层目录沿用到内层。
  - `.agents/knowledge/defects.md` DEF-09 标注已修复并逐子项记录。
- 约束与权衡：TUI 内部自行切目录无法从画面跟踪（需 OSC 7 shell 集成，另行立项），残留限制；嵌套 SSH 前端无法可靠解析目标主机，按缺陷文件允许退化为「明确回退到源 tab 创建时目录、不报错」；双击空白 / 右键复制的既有语义由 `duplicateTab` 的 `cwdOverride` 分支保持不变。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC4 需实机确认——`cd /tmp && echo ok` 后点「+」落 `/tmp`；没敲过 cd 的会话点「+」落提示符目录不回家；TUI 期间输入不进历史；本地→SSH A→SSH B 后点「+」明确回退到 A 目录。AC5：双击空白家目录、右键复制沿用创建时 cwd。

## 2026-12-18 修复 DEF-06：回看历史时 resize 二次抬升视口
- 背景/动机：已登记 DEF-06（P2）含三子项。子项2 标注「待探针确认、复现前不进入修复」——回看历史时窗口变高，alacritty `grow_lines` 已下调 `display_offset`，而 `TermState::resize()` 的 SU 回推再 `+pulled`，二次抬升 offset、把错误行推入历史。本项先写探针复现再修；子项1/3 由 DEF-01/02/03 重构部分缓解。
- 关键改动点：
  - `src/terminal/mod.rs`：新增探针兼回归单测 `resize_while_scrolled_does_not_double_advance_offset`，先在未修代码上复现（offset=6 拉高后仍为 6，应为 2）；`resize()` 把 `pulled` 计算限制为仅 `display_offset==0`（实时底部）时生效，offset>0 时为 0。
  - `.agents/knowledge/defects.md`：DEF-06 标注已修复，逐子项记录根因、落点与残留限制。
- 约束与权衡：子项1（reflow 合并行的时间戳对齐）受 alacritty 公开 API 限制，无法追踪「哪一行内容存活」，DEF-01/02/03 重构已让 `line_times` 按 `total` 差整体滑移、与 `line_no` 语义一致，但合并行的邻近时间戳偏差降级为已知 P3 边缘失真；子项3（变宽钳回视口）由 DEF-01 的留白行不画 gutter 修复消除视觉错乱，alacritty 的 offset 钳制予以保留。
- 验证：探针先复现失败、修复后 `cargo test terminal::probe` 20 passed（含该探针），`cargo clippy --all-targets --all-features -- -D warnings` 零 warning。需实机确认：回看历史时拖拽 / 最大化窗口，视口不跳到错误行、顶部不冒空白历史行；resize 后历史行号/时间无整片错位。

## 2026-12-18 修复 DEF-07：SSH resize 与字节解析时序与本地相反
- 背景/动机：已登记 DEF-07（P2）——SSH 会话 `resize_rx` 分支不排空 `pty_out` 就 `st.resize()`，tick 内又先 resize 再 drain，与本地「先解析旧尺寸字节、再 resize」铁律相反；在途旧尺寸输出按新尺寸解析导致折行/光标错位，表现为高频输出中拖拽窗口后光标漂移、多余提示符行。
- 关键改动点：
  - `src/session/ssh.rs`：新增 `apply_buffered_and_resize`（先 feed 全部缓冲、后 resize），主循环与单测共用；`resize_rx` 分支只发 `window_change` + 登记 `pending_resize`，不再立即 `st.resize()`；tick 内 drain 两批（resize 前二次排空覆盖 window_change 后到达的旧尺寸字节）后统一应用 resize；OSC 扫描与钩子回显剔除共用同一闭包，root 身份上报不变。
  - `mod tests` 新增 `ssh_output_is_fed_before_resize`（AC2）；`.agents/knowledge/defects.md` DEF-07 标注已修复。
- 约束与权衡：resize 前二次排空保证尽量多的旧尺寸字节被按旧尺寸解析，但无法完全消除 window_change 之后迟到的旧字节竞态（本地靠 ConPTY 重绘兜底，SSH 无此兜底）；两次 drain 各收集一次 Vec 容器，字节本身 move 无 clone。`window_change` 仍在 resize_rx 分支 await，与本地 master.resize 时机同构。
- 验证：`cargo test session::ssh::tests` 13 passed（含 AC2）、`cargo clippy --all-targets --all-features -- -D warnings` 零 warning。AC1 需实机确认——SSH 高频输出（如 `cat` 大文件）中连续拖拽窗口 / 开关侧栏，无光标漂移与多余提示符行。

## 2026-12-18 修复 DEF-05：滚动多入口竞态与近底不吸附
- 背景/动机：已登记 DEF-05（P2）——滚轮合并、滚动条拖拽、打字回底三个入口均为 fire-and-forget invoke 并发抢 `term.lock()`，`scroll_to(0)` 可被在途相对滚动覆盖；滚动条落点近底无吸附、无历史仍发 IPC、极矮窗口轨道为负，使视口残留 offset 放大 DEF-01。
- 关键改动点：
  - `src/session/mod.rs`：新增 `ScrollRequest`（Delta/To）与 `SessionHandle::scroll_tx`；`term_scroll` / `term_scroll_to` 改为向同一 FIFO 通道投递，不再直接抢 `term.lock()`。
  - `src/session/local.rs`、`src/session/ssh.rs`：各建 `scroll_rx`，主循环 select! 新增分支按提交序逐个应用到 TermState；两个 SSH 装配函数按既有惯例加 `#[allow(clippy::too_many_arguments)]`。
  - `frontend/src/components/TerminalCanvas.vue`：`onWheel` 无历史/已到底短路；`scrollToPrompt` 回底前清 `pendingScroll`；`scrollToTrackY` 近底吸附（`ratio≥0.995 → 0`）与 `trackH` clamp；`scrollbarThumb` 轨道长度 clamp 非负。
  - `mod tests` 新增 `scroll_requests_execute_in_submission_order`（AC3）；`.agents/knowledge/defects.md` DEF-05 标注已修复。
- 约束与权衡：滚动请求走容量 64 的 mpsc 通道，满时 `try_send` 由前端 warn（极端高频滚轮可能丢一次请求但无竞态）；滚动仍置 dirty 由 tick 统一推快照；前后端本次同改，需一起验证。
- 验证：`cargo test session::tests` 3 passed（含 AC3）、`cargo clippy --all-targets --all-features -- -D warnings` 零 warning、`npm --prefix ./frontend run build` 通过。AC1/AC2 需实机确认——滚动条拖到底 `SNAP off=0`；回看历史中直接打字视口回底且不被在途滚动拉回。

## 归档索引

| 月份 | 条目数 | 文件 |
| --- | --- | --- |
| 2026-12 | 151 | [docs/changelog/2026-12.md](docs/changelog/2026-12.md) |
| 2026-11 | 288 | [docs/changelog/2026-11.md](docs/changelog/2026-11.md) |
| 2026-10 | 174 | [docs/changelog/2026-10.md](docs/changelog/2026-10.md) |

> 归档文件按月份包含该月较早的条目；主文件里同一月份仍可能有较新的条目。
