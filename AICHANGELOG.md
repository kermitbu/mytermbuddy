# AI 变更记录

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

## 2026-12-20 文件穿梭增加「显示隐藏文件」勾选框
- 背景/动机：文件穿梭面板此前没有隐藏文件开关，后端 `local_list` / `sftp_list` 虽已返回 `hidden` 字段，但前端 `RawEntry` / `SideEntry` 未接收，`.` 开头与 Windows 隐藏属性文件始终不显示也无法切换。
- 关键改动点：
  - `frontend/src/stores/dirCompareStore.ts`：`RawEntry` / `SideEntry` 增加 `hidden` 字段并透传；`DirCompareTab` 增加左右独立的 `showHiddenLeft` / `showHiddenRight`（新建时从 localStorage 读取）；`browse` 在构造条目时按该侧开关过滤 `hidden`，使全选/穿梭/删除与显示一致；新增 `setShowHidden`（更新状态 + 持久化）。
  - `frontend/src/components/DirComparePanel.vue`：左右栏头全选按钮旁各加一个「显示隐藏文件」勾选框，切换时只刷新本侧当前目录、不触发同步跟随，并清空该侧旧选择；新增 `.dc-hidden-toggle` 样式。
  - i18n 中英文案 `dirCompare.showHidden`；知识文档同步两处条目。
- 约束与权衡：过滤放在 `browse` 源头而非渲染层，保证全选/穿梭/删除与显示完全一致；开关状态每子标签、每侧独立并持久化到 localStorage；隐藏文件关闭时不进入选择集，避免误穿梭。无后端/IPC 变更、无新依赖。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 `.` 开头文件默认不显示、勾选后显示；AC2 Windows 隐藏属性文件同理；AC3 勾选框状态重启后保留、左右独立；AC4 关闭开关后全选/穿梭不含隐藏文件。

## 2026-12-20 文件穿梭端点只列已管理主机
- 背景/动机：端点下拉此前混入「已打开的 SSH 会话」，用户希望只按已管理主机选择——已连接但未保存为主机的会话不应作为穿梭端点，避免连接状态与主机管理两套来源混杂。
- 关键改动点：
  - `frontend/src/components/DirComparePanel.vue`：`endpoints` 计算属性删除遍历 `pane.root` 收集已打开 SSH 会话的整段，只保留「本机 + `sessionStore.allHosts` 中已管理 SSH 主机」；移除不再使用的 `usePaneStore` / `PaneNode` import 与 `pane` 变量；组件头注释同步。
- 约束与权衡：选中已管理主机统一走 `sftp_prepare`——已有 handle 则复用、否则新建 `ep_` 临时连接，对用户透明（方案 A：不显示连接状态标记）；已打开但未纳入主机管理的会话需先保存到主机管理才能穿梭。无 IPC / 存储 / 后端改动，`dirCompareStore.ts` 的类型与 `sftp_prepare` 逻辑不变。
- 知识同步：`.agents/knowledge/frontend-map.md` 的 `DirComparePanel.vue` 条目未描述端点来源，无需改动；其余篇目无影响。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 打开一个未保存到主机管理的 SSH 会话后，文件穿梭下拉不出现该会话；AC2 本机仍在首位、已保存 SSH 主机全部可选；AC3 选中已管理主机后左右栏可列目录、穿梭与删除正常。

## 2026-12-20 规范固化：每次改动后编译告警必须清零
- 背景/动机：多次用 `-A clippy::needless_range_loop` 绕过基线告警，与「零 warning」门槛冲突。用户要求把「编译警告每次修改后必须清零」写入 skill，作为硬约束固化。
- 关键改动点：
  - `.agents/skills/myterm-coding-standard/SKILL.md`：交付门槛下新增「每次改动后告警清零」强约束——每次修改重跑 check + clippy，禁止 `-A` / `#[allow]` 豁免现存告警，基线告警也须修，工具链新增 lint 同样修。
  - `.agents/skills/myterm-coding-standard/references/rust-standard.md`：总则第 1 条、第 17 节 clippy、第 20 节自检清单同步该规则，自检清单加「未用豁免绕过」一项。
  - `AGENTS.md`：交付门槛表格的 Rust 行同步「每次改动后零 error/零 warning、禁止豁免、基线告警须修」。
- 约束与权衡：只改规范文档，不动代码；与已清零的基线告警（`1296f4a`）配套，规则现在可执行。前端 warning 政策保持不变（仅 error 为硬门槛）。
- 验证：纯文档改动，全文核对引用路径与措辞一致；当前工作树 `cargo clippy --all-targets --all-features -- -D warnings` 不带豁免零告警通过。

## 2026-12-20 清零基线编译告警（不再用 -A 豁免）
- 背景/动机：此前多次用 `cargo clippy ... -A clippy::needless_range_loop` 绕过基线告警，违背「改后零 warning」门槛。用户要求编译警告每次修改后清零，先把现存两条清掉。
- 关键改动点：
  - `src/terminal/mod.rs`：`probe_cursor_rows` 的按索引区间循环改为 `iter().enumerate()` + `take/skip`，保留当前行标记逻辑，消除 `needless_range_loop`。
  - `Cargo.toml` / `Cargo.lock`：删除未使用的 `sha2 = "0.10"` 直接依赖（`src/` 无 `use sha2`，`HashAlg::Sha256` 属 russh），消除 `unused dependency` 告警；sha2 包条目因 tauri-codegen 间接依赖仍留在 lock。
- 约束与权衡：只改告警涉及的两处，不扩散重构；删除依赖后若将来恢复内容哈希须重新声明。全程未用 `#[allow]` 或 `-A` 豁免。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`（不带任何 `-A`）均零告警通过；`cargo test` 138 passed / 0 failed。

## 2026-12-20 数据清理只在主版本变化时触发
- 背景/动机：原规则把次版本（y）变化也当作不兼容，每次升 minor 都清空业务数据，用户主机、命令历史、快速命令全部丢失。项目已具备向后兼容能力——各表 `ensure_schema` 对旧库 `ALTER TABLE ADD COLUMN`，`config.yaml` 有 keepalive 与快捷键键迁移——次版本沿用数据是安全的。用户明确要求只有主版本 x 变化才算不兼容。
- 关键改动点：
  - `src/config.rs`：`data_version_compatible` 从 `major && minor` 相同放宽为仅 `major` 相同；同步 `reset_data_if_outdated` 文档、普通/兼容分支注释与日志文案；单测 `data_version_compatible_only_keeps_same_major_minor` 改名 `_only_keeps_same_major` 并覆盖「0.10.1→0.11.0 沿用、0.9.0→1.0.0 清空」。
- 约束与权衡：无标记 / 无法解析版本仍按不兼容处理，首启清一次；清理范围、备份策略、便携模式名单、机密保留均不变。跨次版本沿用依赖增量迁移覆盖所有 schema 变化——今后新增字段必须继续写 `ALTER TABLE ADD COLUMN`（或 JSON 字段如 `ui_layout` 那样无需迁移），不可只改结构体。
- 知识同步：`.agents/knowledge/data-and-storage.md`、`.agents/knowledge/development-workflow.md` 的规则描述同步为「仅主版本变化触发」。
- 验证：`cargo test config` 与 `cargo clippy`（仅豁免基线既有告警）通过。需实机确认：以 `data.version=0.10.1` 的旧数据目录启动当前构建，业务数据保留且标记刷新；手动把标记改成 `1.0.0` 再启动，业务数据移入 `backup/` 且机密保留。

## 2026-12-20 文件穿梭性能 5/5：缓冲区跨文件复用 + 分块增大到 256KB
- 背景/动机：原 `transfer_one` 每个文件都 `vec![0u8; COPY_CHUNK]` 重新分配；且 64KB 读块与优化 1 的 256KB 写包大小错配，russh-sftp 还要把一次读再拆成多个 WRITE。
- 关键改动点：
  - `src/dir_compare.rs`：`COPY_CHUNK` 64KB → 256KB，与传输写包对齐，一次读满即一个 SFTP WRITE；`transfer_one` 改为接收 `buf: &mut [u8]`，删除内部逐文件分配；`transfer_worker` 每 worker 分配一次缓冲，跨文件循环复用。
- 约束与权衡：缓冲从「每文件 64KB」变为「每 worker 256KB」，4 路并行总缓冲约 1MB，仍与文件大小无关；复用靠同一 worker 顺序处理多个文件实现，worker 间缓冲互不共享（无锁、无交叉写入）；取消在块边界生效的语义不变（块变大后单次取消粒度到 256KB）。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings -A clippy::needless_range_loop`、`cargo test dir_compare` 均通过。需实机确认：吞吐较此前提升、取消响应在可接受范围、大文件（>25MB）穿梭进度连续。

## 2026-12-20 文件穿梭性能 4/5：合并单文件内独立往返
- 背景/动机：`transfer_one` 里源 stat、目标 stat、建目标父目录互不依赖却顺序执行，每个文件串行承受三次远端往返；本机中转两端都是 SFTP 时尤其明显。
- 关键改动点：
  - `src/dir_compare.rs`：三者改用 `tokio::join!` 并发，每文件省 1~2 个 RTT；显式维持原语义——源不存在 / 冲突跳过时忽略并发建目录的结果（不误报错），只有确认要复制时才让 `parent_result?` 生效。
- 约束与权衡：并发建目录可能让「被跳过的文件」也留下一个空父目录，但建目录幂等、缓存后几乎零成本、空目录无可观察副作用，且目录结构本就是同步目标；三个错误的展开顺序固定（源 → 目标 → 父目录），上报稳定。无协议/事件变更。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings -A clippy::needless_range_loop`、`cargo test dir_compare` 均通过。需实机确认：批量穿梭吞吐提升、跳过文件的目标目录无异常残留、冲突决策仍正确。

## 2026-12-20 文件穿梭性能 3/5：缓存远端已确认父目录
- 背景/动机：并行化后 `ensure_parent` 对每个文件的每一级远端路径都做一次 `metadata`；同一目录下批量复制几十上百个文件时，这些往返完全重复，是本机中转延迟的主要来源之一。
- 关键改动点：
  - `src/dir_compare.rs`：`ensure_parent` 增加 `known_dirs: &StdMutex<HashSet<String>>` 参数，命中缓存直接跳过 `metadata`，逐级确认后把该级目录写入集合；`TransferShared` 新增 `known_dirs` 并在 `transfer_one` 传入。
  - `HashSet` 只用路径字符串作键：单次传输只有一个目标端点，路径唯一标识目录；锁仅覆盖查询与插入，不跨越 await；并行 worker 同时建同一目录仍是幂等（create_dir 失败后复查 metadata）。
- 约束与权衡：缓存为 transfer 级生命周期，任务结束随 `TransferShared` 一起释放；只缓存「已确认存在」的目录，不缓存失败状态，避免一次失败污染后续文件；本机端点沿用 `create_dir_all`，无需缓存。内存开销与目录层级数成正比，远小于文件字节缓冲。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings -A clippy::needless_range_loop`、`cargo test dir_compare` 均通过。需实机确认：同一远端目录下批量穿梭的进度连续、无「目录已存在」类错误、目标目录结构正确。

## 2026-12-20 文件穿梭性能 2/5：批量文件有界并行传输
- 背景/动机：原 `run_transfer` 逐文件串行，每个文件的 stat / open / close 都是一次远端往返，批量小文件时延迟线性累加；本机中转两端都走 SFTP，往返成本尤其明显。
- 关键改动点：
  - `src/dir_compare.rs`：新增 `TransferShared`（原子任务下标 `next`、完成/字节/跳过计数器、取消标记、首错槽、`decision` 锁）与 `transfer_worker`；`run_transfer` 起 4 个 worker 从共享下标领取文件，冲突决策经 `tokio::Mutex<DecisionState>` 串行化（覆盖 sticky 读写与弹窗等待），取消 / 错误经 `abort` watch 广播，worker 在下一个块边界停下；单文件逻辑抽为 `transfer_one`。
  - 远端建父目录在 `create_dir` 失败后复查 metadata，容忍并行 worker 同时创建同一目录；进度 `files` 字段保持「已完成文件数」语义，由原子计数器统计。
  - `cancelled` 用独立 `AtomicBool`，与错误中止区分：用户/冲突取消发 `done(cancelled=true)`，致命错误发 `error`，不再混淆。
- 约束与权衡：并行度固定 4，换取小文件批量吞吐，代价是同一连接上多文件句柄并发（russh-sftp 内部 DashMap 管理请求 ID，线程安全）；冲突仍一次只弹一个窗、sticky 决策对所有 worker 立即生效；取消在块边界生效、已写入文件不回滚；事件契约与前端字段不变，前端无需改动。worker panic 通过 JoinHandle 兜底上报 error。
- 知识同步：`.agents/knowledge/architecture.md` 的 `dir_compare.rs` 条目补充「批量有界并行、冲突决策串行化」。
- 验证：`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings -A clippy::needless_range_loop` 通过（仅豁免基线既有 `terminal/mod.rs` 告警），`cargo test dir_compare` 2 项通过。需实机确认：批量穿梭进度连续、冲突弹窗一次一个且 sticky 生效、取消在块边界停下、无重复 error 事件。

## 2026-12-20 文件穿梭性能 1/5：SFTP 传输写包 32KB → 256KB
- 背景/动机：russh-sftp 默认首选写包 32KB，一个 64KB 块被拆成两个 WRITE，高延迟链路下往返次数翻倍，拖慢本机中转的远端写入侧。
- 关键改动点：
  - `src/sftp.rs`：新增 `open_sftp_for_transfer`，用 `SftpSession::new_with_config` 把 `max_write_packet_len` 提到 256KB；`max_packet_len` 沿用库默认（已 256KB），不抬高读包上限；既有 `open_sftp` 不变。
  - `src/dir_compare.rs`：`sftp_for` 改用新构造器，穿梭两端的 SFTP 会话都放大写包。
- 约束与权衡：只改传输专用连接，文件管理器等低频 SFTP 操作不受影响；服务端若经 `limits@openssh.com` 声明更小的 `write_len`，russh-sftp 会按服务端上限收敛，不会越界发包，因此实际收益取决于服务端支持。无新依赖、无协议变更。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo fmt --all --check` 通过；需实机确认：高延迟 SSH 链路上远端↔远端/远端→本机穿梭吞吐较此前提升，且不出现 `write_len` 相关的服务端拒绝。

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

## 2026-12-18 修复 DEF-08：编码切换重放改写行时间戳
- 背景/动机：已登记 DEF-08（P3）——切换输出编码时用原始字节缓冲重放重建 grid，若重放序列含真清屏帧会再次命中 `reset_after_clear()` 清空 `line_times` / `prev_max`，导致清屏点之后各行的到达时间被改写为「切换编码那一刻」，丢失原时间分布。
- 关键改动点：
  - `src/terminal/mod.rs`：复用 DEF-01/02/03 重构引入的 `replaying` 标志（`set_encoding()` 重放期间置位）；`reset_after_clear()` 在重放期间保留 `line_times` / `prev_max`（`clear_history()` 仍照常执行以保证画面按新编码重绘正确）；`apply_bytes()` 重放期间不累加 `pending_newlines`，避免误触发满回滚补偿。
  - `mod probe` 新增 `encoding_switch_keeps_timestamps_across_clear_frame`：含真清屏帧的输出流切 GBK 前后逐行 `timestamp` 一致、标记行 timestamp 不变。
  - `.agents/knowledge/defects.md`：DEF-08 标注已修复并记录根因、落点、验证。
- 约束与权衡：重放只为按新编码重绘字符，不改变行到达时间语义；重放后由 `snapshot()` 按 `total` 长度差对齐行数，超出 2MiB 截断部分仍按既有「截断丢弃」语义处理，不额外补时。
- 验证：`cargo test terminal::probe` 19 passed（含 1 条新增）；纯后端改动无实机项。

## 2026-12-18 修复 DEF-04：启动空白历史清理不彻底
- 背景/动机：已登记 DEF-04（P2）——ConPTY 启动帧 `ESC[2J` 与 shell 首段提示符同包到达时，`discard_startup_blank_history` 的「整屏全空」前置条件永不成立，1 行启动空白历史残留、滚动条一启动就出现，构成 DEF-01 的最易触发面。
- 关键改动点：
  - `src/terminal/mod.rs`：`TermState` 新增 `seen_real_output` 与阈值 `STARTUP_REAL_OUTPUT_TEXT`（200 字节）；`apply_bytes` 以 `visible_text_len(stream)` 区分启动提示符与真实命令输出并置位（清屏帧/重放不计）；`discard_startup_blank_history` 放宽为 `hist ≤ 2`、历史行纯默认空白、`offset==0` 且未收到真实输出，去掉「可见区全空」条件。
  - `mod probe` 新增 `startup_blank_history_cleared_with_prompt_in_same_frame`（AC1）与 `startup_cleanup_window_closes_after_real_output`（护栏）。
  - `.agents/knowledge/defects.md`：DEF-04 标注已修复并记录根因、落点、权衡与验证。
- 约束与权衡：以可见文本量 200 字节区分启动提示符与命令输出，极长多行提示符可能误判为真实输出而错过一次清理（仅多留一行空白历史）；启动阶段清理令行号前移，但此时行号尚未被命令粗体/搜索引用，且 `snapshot()` 按 `total` 长度差同步收敛 `line_times`/`prev_max`，不留时间戳错位。
- 验证：`cargo test terminal::probe` 18 passed（含 2 条新增）；需实机确认——新建 PowerShell / CMD / Git Bash tab 不输入任何内容，滚动条不出现、上滚无空白历史露出（DEF-01 修复后该面亦应无时间冒出）。

## 2026-12-18 重构终端行时间戳同步模型，修复 DEF-01/02/03 三个 P1
- 背景/动机：已登记缺陷中 DEF-01（未满屏回滚留白冒时间）为 P1 主缺陷，DEF-02（满回滚后新行时间冻结）与 DEF-03（进 alt-screen 清空主屏历史时间）同源——均源于 `TermState::snapshot()` 以 `total = history_size + rows` 维护 `line_times` 的同步模型，叠加前端把 `display_offset > 0` 无条件等同「视口内全是内容行」。按缺陷文件建议一次重构统一解决三者。
- 关键改动点：
  - `src/terminal/mod.rs`：`TermState` 新增 `pending_newlines`（`apply_bytes` 统计本批 `\n`，清屏帧与重放不计）与 `replaying`（编码重放期间暂停同步）；`snapshot()` 第二阶段重构为三分支——`is_alt` 整体跳过同步（可见行时间戳 0）；常规推进把打标上界从 `history_size + rows` 收窄为 `history_size + cursor_y + 1`（光标行 line_no）；满回滚（`offset==0 && history_size>=上限`）按换行数 k 左移 `line_times`、末 k 行打当前时间。`reset_after_clear` 同步清 `pending_newlines`；`set_encoding` 重放期间置 `replaying`。
  - `frontend/src/components/TerminalCanvas.vue` `draw()`：`inputRow` 由 `display_offset > 0 ? rows-1 : cursor_y` 改为 `Math.min(rows-1, cursor_y + display_offset)`，按 `snapshot()` 的 `window_top` 坐标约定统一实底/回看，注释同步校正。
  - `mod probe` 新增三条 AC 单测：`blank_lines_below_cursor_have_no_timestamp`、`full_scrollback_new_lines_get_fresh_timestamps`、`alt_screen_keeps_primary_history_timestamps`。
  - `.agents/knowledge/defects.md`：DEF-01/02/03 标注已修复，记录根因确认、改动落点、权衡与逐条验证结果。
- 约束与权衡：alacritty ring buffer 的 rotate 行数无公开 API（满回滚后 `history_size` 恒定），以换行数作推进量近似——实时底部每个 `\n` 基本对应一行滚动，常规准确；自动换行（无 `\n`）的极少数行可能少打一行时间。alt-screen 期间可见行时间戳一律 0（前端本就不画 gutter），主屏 `line_times` 原样保留；同一 tick 多行共用批次时间，避免逐行取系统时间。DEF-08 的编码重放改写由 `replaying` 暂停补偿，完整保存/恢复另项处理。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`npm --prefix ./frontend run build`（vue-tsc 零 error）均通过；`cargo test terminal::probe` 16 passed（含 3 条新增 AC）。需实机确认：①开「显示时间」后 `clear` + 1~2 条短命令，上滚时提示符下方留白无时间/行号；②满屏 `ls -l` 后上滚任意偏移，行号/时间整屏正常、不回归「仅顶部一段」；③满回滚会话静置数分钟后执行命令，新行显示当前到达时间。

## 2026-12-18 登记终端时间戳/行号 gutter 滚动错乱等 8 项缺陷
- 背景/动机：用户报告「左侧显示时间偶发错乱，屏幕提示符下面一直到底端都显示出时间，滚动的时候触发，偶发」。经全链路代码审读（TerminalCanvas.vue 渲染与滚动状态机、src/terminal/mod.rs 快照与 line_times 同步、src/session/{local,ssh,mod}.rs、alacritty_terminal 0.24.2 grid 源码）定位主缺陷与 7 项关联漏洞；本次只登记不修复，为后续修复提供唯一事实源。
- 关键改动点：
  - 新增 `.agents/knowledge/defects.md`：维护规则（修复时直接在原条目上标注状态/根因确认/修复落点/验证结果，条目保留不删除、不另开文档）、条目模板、索引表与 8 条详情——DEF-01 未满屏回滚时提示符下方留白整片显示时间/行号（主缺陷，前后端耦合：后端 line_times 把光标下方留白行提前打标 + 前端 `display_offset > 0` 无条件放开 gutter 下界）；DEF-02 满回滚后新输出行时间戳永久冻结；DEF-03 进 alt-screen 清空主屏历史时间戳；DEF-04 启动空白历史清理不彻底（DEF-01 放大面）；DEF-05 滚动多入口竞态与滚动条近底不吸附；DEF-06 resize/reflow 错位时间戳、回看历史时 resize 扰动视口（子项置信度分级）；DEF-07 SSH resize 与字节解析时序与本地相反；DEF-08 编码切换重放后时间戳被改写。
  - `AGENTS.md`：任务路由新增「修复已登记缺陷、登记/排查新缺陷 → defects.md」；硬约束新增第 10 条「缺陷标注」（修复后在原条目上标注、条目保留、按模板追加新缺陷）；目录导航 knowledge 说明补「缺陷登记」。
  - `.agents/knowledge/README.md`：文档索引补 `defects.md` 行。
- 约束与权衡：缺陷登记放 `.agents/knowledge/`（与架构/IPC 同级，AI 修复时按任务路由天然会读到），不引入外部 issue 追踪；每条含「修复记录」占位段，标注就地完成，避免修复结论与缺陷原文分离；DEF-06 子项 2 标注「待探针确认」、验收标准在修复立项时补充，避免把未复现推断当结论；行号以 2026-12-18 dev 工作区为基线，漂移后按函数名定位。坐标约定以 `snapshot()` 的 `window_top` 推导为准（光标屏上行 = `cursor_y + display_offset`），已注明 `TerminalCanvas.vue` 内相反符号的表达式均在 offset==0 分支消费、未显性出错。
- 验证：纯文档改动，全文扫描核对 `AGENTS.md`、`.agents/knowledge/README.md` 与 `defects.md` 三处路由与路径一致；未跑构建命令。

## 2026-12-17 新增 feature-delivery 技能：需求碰撞 → 设计 → 编码测试 → 收口
- 背景/动机：既有流程从「读规范、改代码」开始，缺需求澄清环节：用户给出模糊诉求时容易直接进实现，做偏了才发现；验收标准从未被显式写出，交付时只能靠临场判断；knowledge 同步依赖事后回忆。需要把「先想清楚再动手」固化成可执行流程，并让知识库同步成为设计阶段的硬性产出而非收口时的补充。
- 关键改动点：
  - 新增 `.agents/skills/feature-delivery/SKILL.md`：五阶段流程——①碰撞需求（复述目标、每轮 1-3 个选项式提问、主动给不同方案与风险，产出含目标/用户可见行为/非目标/AC 编号/约束的需求卡）②确认门（唯一停顿点，确认后连续做完；仅当验收标准口径需变时回来单独确认那一条）③设计（改动落点、IPC 与存储契约、**预计影响的 knowledge 篇目**、风险取舍、验证方案对应 AC、修改清单）④编码与测试（按 myterm-coding-standard，跑交付门槛，实机项列检查点）⑤收口（AC 对照表、knowledge 逐条核对、AICHANGELOG、汇报）。附「常见走偏」纠正表与适用范围（Bug 修复、纯文档微调直接做并说明理由）。
  - `AGENTS.md`：任务路由表首行加「用户提出新需求、新功能想法」→ 本技能；硬约束新增第 1 条「需求先行」与第 7 条「知识同步」，原 1-7 条顺延为 2-9；目录导航的 skills 清单补 `feature-delivery`。
  - `.agents/README.md`：目录结构表加本技能行；Windows junction 与 Linux/macOS 符号链接命令补 `feature-delivery`（克隆后需重建链接，已建过旧链接的也要补这一条）。
  - `.agents/knowledge/development-workflow.md`：「验证与交付」首条改为新需求先走本技能，并新增收口时核对 knowledge 影响清单一条。
  - `.agents/knowledge/README.md`：「与其他文档的关系」补本技能定位。
- 约束与权衡：需求卡与设计不落盘，只在对话内产出，最终把需求要点与验收标准摘要压进 AICHANGELOG，避免仓库多出一类需要维护的文档；确认门只设一次，用「确认后连续做完 + 验收标准变更单独回确认」替代逐阶段打断，减少交互成本又不至于擅自改口径；knowledge 同步改为设计阶段先列清单、收口逐条勾，判定标准沿用「写错会跑不对 → knowledge；写错会 Review 打回 → skills」。
- 验证：纯文档与技能改动，无代码变更，未跑构建命令；已核对 AGENTS.md 路由表、两个 knowledge 文档、`.agents/README.md` 内新增路径均与 `.agents/skills/feature-delivery/SKILL.md` 实际存在一致；技能需在重建 IDE 链接后由 ZCode / Codex / Claude / Trae / Cursor 侧实际触发一次确认可被识别。

## 2026-12-17 收尾 AI 辅助文件整理：目录定名 .agents 与规范文档校正
- 背景/动机：上一轮整理新增了 `AGENTS.md` 与知识库，但目录仍叫 `.agent/`，不是 Agent Skills 的跨工具标准位置；同时 `rust-standard.md` 里的事件命名示例与实现矛盾——第 1.4 节写 `{domain}.{action}`，而 Tauri 2 的 `EventName` 校验不接受点号，照示例写事件名会让后端 emit 被拒、前端 listen 失败（上一轮 `sftp.edit` 永不送达即由此而来）。本轮统一目录定名，并按代码现状校正架构原则各节的过期示例。
- 关键改动点：
  - 目录 `.agent/` → `.agents/`（`README.md`、`skills/`、`knowledge/` 全部随迁）；`AGENTS.md`、`.gitignore`、根 `README.md` 同步新路径，`.gitignore` 补 `.cursor/`（与 `.claude/`、`.trae/` 同为本地链接、不入库）。
  - `.agents/README.md`：说明 `.agents/skills/` 是 ZCode / Codex 等原生扫描位置；Windows 用目录 junction、Linux / macOS 用符号链接指向它。
  - `rust-standard.md`：1.1 由「`Session` trait + `Vec<Box<dyn Session>>`」改为代码实际的 `SessionHandle` / `SessionRegistry` / `SessionManager` 句柄注册模型；1.2 `CanvasRenderer::snapshot` 改为 `TermState::snapshot()`；1.4 事件命名由点号 `{domain}.{action}` 改为 kebab-case，补 Tauri v2 EventName 字符集限制与点号失败链路，示例换成真实事件名并指向 `ipc-and-events.md` 为权威清单；1.5 `backend/` 改为 `src/session/`；1.6 示例 command 换成真实存在的 `sftp_list` / `local_list` / `monitor_snapshot` / `key_list`；1.7 `config.json` 改为 `config.yaml` 并写明路径优先级。
  - `frontend-standard.md`：开头「`CODING_STANDARD.md` 的前端专属补充」改为「`rust-standard.md`」，被引文件早已删除。
  - 同日两条已有条目的 `.agent/` 路径同步为 `.agents/`，避免活引用指向不存在目录。
- 约束与权衡：只改文档不动代码；规范中的 Phase 措辞（测试计划、提交模板里的阶段用语）保留，属流程表述而非事实错误，全量改写会掩盖规范演进脉络；知识库仍只记当前实现事实，不重复规范全文。
- 验证：文档改动，逐条对照 `src/session/mod.rs`（`SessionHandle` / `SessionRegistry` / `SessionManager`）、`src/terminal/mod.rs`（`TermState::snapshot`）、`src/config.rs`（`config.yaml` 路径优先级）、`src/main.rs`（command 注册名）核对新表述，改动涉及的路径均存在；无代码改动，未跑构建命令。

## 2026-12-17 终端：修复 F5 触发 WebView 刷新导致所有 tab 关闭
- 背景/动机：同时打开多个 SSH / 本地 Git Bash 会话后按 F5，所有 tab 全部关闭，左侧会话列表仍显示数字但没有具体会话。从 Web 项目沿用的「浏览器保留键放行」策略在 Tauri 桌面终端里不成立。
- 根因：`frontend/src/components/TerminalCanvas.vue` 的 `RESERVED` 把 F5 列为浏览器保留键，命中即 `return` 且未 `preventDefault`；WebView2（Chromium 内核）据此执行页面刷新，前端 Pinia 的 pane/tab 状态被重置为初始态（仅剩 welcome tab），而 Rust 后端会话注册表仍存活，于是表现为「tab 全关、会话列表有数字却无具体终端」。
- 关键改动点：
  - `frontend/src/components/TerminalCanvas.vue`：`RESERVED` 移除 F5，终端聚焦时 F5 走正常 keydown 链路、作为功能键（CSI 序列）转发给 shell；注释写明 WebView2 刷新根因。
  - `frontend/src/App.vue`：`onGlobalShortcut` 在 `isTypingTarget` 之前全局拦截 F5 默认行为（`preventDefault`、不 `stopPropagation`），覆盖焦点不在终端的场景，同时保留终端对 F5 的功能键转发。
- 约束与权衡：只针对 F5，不动 F11/F12（用户未报告，避免扩散）；全局拦截放在捕获阶段且先于输入框判断，确保任何焦点下都不刷新；不 `stopPropagation` 是刻意设计，否则终端收不到 F5 无法转发。F5 不占应用快捷键、不与 Bash/Zsh/PowerShell/CMD 默认键位冲突，无需键位二次确认。
- 验证：`npm run build`（vue-tsc 零 error）；需实机按 F5 确认 tab/会话不再丢失，且终端内 F5 作为功能键发送。

## 2026-12-17 修复远程编辑 sftp.edit 事件名非法导致同步事件永不送达
- 背景/动机：整理 AI 辅助文档时核对事件清单发现，`sftp.rs` 的远程编辑同步事件名 `sftp.edit` 带点号，而 Tauri 2.12 `EventName` 校验只允许字母数字与 `-` `/` `:` `_`（`src/event/event_name.rs`）。后端 `app.emit("sftp.edit", …)` 返回 `Err(IllegalEventName)` 被调用处 `let _ =` 静默吞掉，前端 `listen("sftp.edit")` 在 `plugin:event|listen` 命令侧反序列化失败——`synced` / `conflict` / `remote_changed` / `error` / `stopped` 五类事件从未送达 `SftpPanel.vue`，远程编辑的冲突确认与同步提示整体失效。
- 关键改动点：
  - `src/sftp.rs`：`EditEvent` 文档注释与 `emit` 事件名改为 `sftp-edit`，并注明点号名会被 emit 拒绝且前端 listen 失败的原因；载荷结构不变。
  - `frontend/src/components/SftpPanel.vue`：`onMounted` 的订阅事件名与接口注释同步改为 `sftp-edit`。
  - `.agents/knowledge/ipc-and-events.md`：事件清单行同步改名。
- 约束与权衡：沿用「单一事件 + `kind` 字段区分」的既有设计，只修命名不拆事件；命名风格对齐 `ssh-connect-error` 等连字符事件。该命名风格源自 rust-standard.md 第 1.4 节错误的 `{domain}.{action}` 点号示例，该节已在同日「收尾 AI 辅助文件整理」条目中修正。
- 验证：`cargo check`、`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；需实机确认远程编辑保存后出现「已同步」提示、外部修改时弹出冲突确认框。

## 2026-12-17 整理 AI 辅助文件：AGENTS.md 入口与 .agents/knowledge 知识库
- 背景/动机：AI 辅助资料此前分散在 `.agents/skills/`、`docs/PROMPT_TEMPLATE.md` 与 `AICHANGELOG.md`，仓库没有统一的 AI 入口文件；`PROMPT_TEMPLATE.md` 的 Phase 路线图与部分架构描述（如 bincode、8 个面板）已与现状不符，`rust-standard.md` 引用的 `.agents/conventions.md` 已在 1f29230 删除形成断链。需要统一入口、沉淀当前实现的知识库并清理过期文档。
- 关键改动点：
  - 新增 `AGENTS.md`：AI 统一入口，含任务路由表、交付门槛命令、七条硬约束摘要、目录导航。
  - 新增 `.agents/README.md`：说明 `.agents` 目录结构，以及 `.claude/skills`、`.trae/skills` 本地 junction / 符号链接创建命令。
  - 新增 `.agents/knowledge/`：`README.md` 索引 + `architecture.md`（线程模型、终端数据流、Rust 模块职责、前端分层）、`data-and-storage.md`（数据目录优先级、文件清单、数据版本升级与备份、SQLite 表、AES-256-GCM 机密存储、`config.yaml` 字段分组）、`ipc-and-events.md`（command 分组、事件清单与订阅方、新增 IPC 检查清单）、`frontend-map.md`（布局模型、Pinia store、组件、lib 工具、主题、快捷键机制）、`development-workflow.md`（环境、常用命令、验证、文档同步、发版入口、工程陷阱、Git 工作流）。
  - 删除 `docs/PROMPT_TEMPLATE.md`：有效内容提炼进上述知识文档，已完成的 Phase 路线图与过时架构描述不再保留；历史版本可从 git 与 `AICHANGELOG.md` 查阅。
  - `.agents/skills/myterm-coding-standard/references/rust-standard.md`：第 0 节第 14 条断链路径改为仓库根 `docs/KEYMAP.md` 与 `AGENTS.md`，`ask_followup_question` 改为通用「与用户二次确认」。
  - `README.md`：参与开发一节增加 AI 协作入口 `AGENTS.md` 的指引。
- 约束与权衡：技能仍以 `.agents/skills/` 为唯一源头，知识库只记录当前实现事实不复制规范全文；`docs/` 只保留人读的 `KEYMAP.md`；`.claude/`、`.trae/` 维持本地 junction 不入库；`.codebuddy/` 为空目录按既往约定保留。
- 验证：文档改动，已核对 `AGENTS.md` 与知识库内交叉引用路径均存在、`PROMPT_TEMPLATE` 无遗留活引用（`AICHANGELOG.md` 历史条目除外）；无代码改动，未重跑构建命令。

## 2026-12-17 文件穿梭：规则移入设置中心、左右独立浏览与 Windows 盘符根
- 背景/动机：文件穿梭原先把对比规则放在面板工具栏，且必须左右都选好端点后点「开始对比」才看到内容；用户希望规则在设置中心统一配置、对比按钮放到两栏中间上方，左右两栏各自选择机器后自动列出目录内容且互不干扰，Windows 本机根目录显示「我的电脑」全部盘符。
- 关键改动点：
  - `src/local_fs.rs` / `src/main.rs`：新增并注册 `local_drives` command——Windows 按 A-Z 探测存在的盘符返回 `C:`/`C:/` 条目，其它平台返回 `/`，纯文件系统调用零进程创建。
  - `frontend/src/stores/dirCompareStore.ts`：状态拆成左右独立两份（`leftEntries`/`rightEntries`、`leftLoading`/`rightLoading`、各自 generation）；新增 `browse`/`selectEndpoint`/`openPath` 只刷新指定一侧，Windows 本机空路径列盘符（虚拟「我的电脑」），其余列当前目录直接子项；任一侧开始浏览只取消在途对比、不触碰另一侧条目；`analyze` 仍做递归配对对比，结果分别写回左右条目；穿梭/删除按侧读取选中条目，虚拟根路径拒绝对比/穿梭/删除并提示先选具体目录。
  - `frontend/src/components/DirComparePanel.vue`：移除工具栏里的规则下拉，对比按钮移到左右栏中间顶部（穿梭按钮居中）；选择机器/输入路径回车/上级/双击或右键「进入」均只更新本侧并清空本侧选择；左右选择集拆成 `selectedLeft`/`selectedRight`，同名条目互不串联；右键「复制到另一侧」方向与文案对齐（原实现参数颠倒）；Windows 虚拟根路径占位显示「我的电脑」。
  - `frontend/src/components/SettingsPage.vue` / `frontend/src/lib/i18n.ts`：设置中心新增「文件穿梭」分组配置 `compareRule`（中英文案同步）；`zh-panels.ts`/`en-panels.ts` 更新占位、空态、提示文案并新增 `dirCompare.thisPc`/`loading`/`needPath`。
  - `src/config.rs`：配置注释补充设置页入口说明。
- 约束与权衡：普通浏览显示当前目录直接子项（含隐藏条目，保持与对比列表同源），只有点击「开始对比」才递归展开并标记差异；任一侧切换目录会清空对比统计，但另一侧已显示的对比徽标保留到其自身刷新，避免跨侧改动；Windows 盘符枚举仅按 `Path::exists()` 探测，不区分本地盘与映射网络盘。
- 验证：`cargo check`、`cargo clippy -- -D warnings`、`npm run build`（vue-tsc 零 error）通过；需实机确认左右分别选本机/SSH 自动列目录互不影响、Windows 本机显示盘符并可进入、对比规则在设置中心生效、对比按钮位于中间顶部。

## 2026-12-16 终端：修复历史召回等 shell 侧命令行不加粗
- 背景/动机：上箭头召回历史命令（及方向键编辑、Ctrl+R 等 shell 侧行编辑生成的命令行）不加粗。命令粗体链路完全依赖前端 `lineBuf` + `inputStart` 跟踪画面命令行，而这些命令由 shell 直接回显、不经过逐字 keydown。
- 根因：上/下箭头走方向键分支，只置 `bufferStale=true`，不调 `beginInput()`、不更新 `lineBuf`，故 `inputStartRow` 保持 -1、`lineBuf` 为空。`session-output` 的 `syncLineBufFromGrid` 因 `inputStartRow<0` 直接 return，画面命令永远同步不进缓冲；Enter 提交 `markSubmittedCommand` 里 `readInputSpan` 锚点（空 lineBuf）失效返回 null、`resolveSubmittedText` 得空串，`if (!text.trim()) return` 直接跳过登记——这类命令始终没有粗体段。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：
  - 方向键/行编辑分支在 `bufferStale=true` 后调 `beginInput()`。按下方向键的瞬间光标仍停在空提示符后（命令起点），据此建立输入起点；`beginInput` 幂等（手输首字符已建起点则不重复）。
  - 诊断日志证实第一次召回可同步，但**连续多次上/下箭头切换历史命令**时仍失败：`syncLineBufFromGrid` 的「只追加」策略（`text.startsWith(lineBuf)`）在历史命令互不为前缀时不成立，lineBuf 卡在第一条（`SYNC_BOLD ok=false`、`BOLD_SUBMIT` 登记旧命令 → 绘制严格校验失败 → 不画）。据此扩展 `syncLineBufFromGrid`：`bufferStale`（行编辑态）时以画面文本**整体替换** lineBuf 而非追加，并保持该态直到提交/重新手输，确保每次切换都整体同步；单字符输入分支复位 `bufferStale` 回到逐字累加模式，避免整体替换冲掉手敲字符。
- 约束与权衡：`beginInput` 要求 `display_offset===0`（实时底部），历史上方按方向键不建起点（该场景召回后回车原本也不在粗体语义内）；整体替换仅限 `bufferStale` 行编辑态，正常手输/补全仍走追加策略；不改后端快照与命令原文，仍走既有「行号+原文」严格校验，贴错行/content 改写时照旧不画。
- 验证：`npm.cmd run build`（vue-tsc 零 error）通过；诊断日志（`ARROW_*`/`SYNC_BOLD`/`BOLD_SUBMIT`）已坐实并清理；待实机确认连续切换历史命令后回车，命令在输入时与提交后均加粗。

## 2026-12-16 终端：右键菜单「复制 / 粘贴」按可用性置灰，文案简化
- 背景/动机：右键菜单的「复制选区」与「粘贴」此前恒定可点，无选区时点复制无内容可复制、剪贴板为空时点粘贴无意义；且「复制选区」措辞冗余（复制即指选区，用户默认理解）。
- 关键改动点：
  - `frontend/src/lib/i18n/zh-terminal.ts` / `en-terminal.ts`：`term.ctxMenu.copy` 由「复制选区 / Copy selection」改为「复制 / Copy」。
  - `frontend/src/components/TerminalCanvas.vue`：新增 `ctxCanCopy` / `ctxCanPaste` 两个 ref；`onContextMenu` 打开菜单时快照 `normSelection() !== null` 定「复制」可用性（不复用 `ctxCanHighlight`——后者额外要求非 alt-screen，而 alt-screen 下选区仍可复制），并异步 `invoke("read_clipboard_text")` 探测剪贴板是否非空定「粘贴」可用性（读取失败按不可用处理并 console.warn）；模板两个按钮加 `:disabled`。
- 约束与权衡：剪贴板探测为右键打开时的一次异步 IPC（冷路径），与粘贴动作同走 Rust 原生 command 绕开网页剪贴板权限弹窗；沿用既有 `.ctx-item:disabled` 样式（opacity + not-allowed），无新增样式。
- 验证：`npm.cmd run build`（vue-tsc 零 error）通过；待实机确认无选区/有选区、剪贴板空/非空四种组合下按钮置灰与可点状态正确。

## 2026-12-16 终端：修复右键菜单粘贴后回车丢失（焦点未还给 IME 承载层）
- 背景/动机：上一轮修复跨平台路径改写后仍报「粘贴 cd 路径后卡住」。新诊断日志证实这是另一个独立问题：`DIAG_CTX_PASTE active=false`（右键点粘贴时焦点已不在 IME textarea）、`DIAG_GLOBAL_KEYDOWN active=false target=BODY`（回车事件目标是 BODY），而 `onKeydown` 绑在 IME 承载层 `<textarea>` 上，根本收不到这次回车——命令停在提示符，表现为「回车没反应/卡住」。
- 根因：终端右键菜单项是 `<button>`，点击「粘贴」时浏览器把焦点给该按钮；`ctxPaste()` 调 `pasteFromClipboard()` + `closeCtxMenu()` 后，菜单 `v-if` 移除带焦点的按钮，焦点回落到 `BODY`。后续键盘事件（回车、继续输入）目标是 BODY，textarea 上的 `onKeydown` 收不到。此前 `onContextMenu` 弹菜单时的 `imeEl.focus()` 不足以覆盖「点击菜单项」这一次的焦点转移。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：
  - `ctxPaste()` 在粘贴并关闭菜单后，把焦点还给 IME 承载层：同步 `imeEl.focus()` 立即抢回焦点，`nextTick` 再补一次防止菜单 DOM 移除导致焦点回落。
- 约束与权衡：仅修改右键「粘贴」菜单项，不影响 Ctrl+V 快捷键路径（该路径焦点本就在 textarea）与其他菜单项；焦点恢复用 `preventScroll` 避免视图跳动。
- 验证：`npm.cmd run build`（vue-tsc 零 error）通过；诊断日志已全部移除；待实机确认右键粘贴后回车正常执行、跨平台路径被改写为 `/e/...`。

## 2026-12-16 终端：修复 cd 路径跨平台改写被候选采纳吞掉
- 背景/动机：上一轮 `7251b87` 加了「cd 路径跨平台格式自动适配」（Git Bash 里 `cd E:\...` 自动改写成 `cd /e/...`），但实测粘贴该路径后回车仍失效、命令原样发给 bash，`\` 被当转义符导致路径错乱卡住。诊断日志（`PATH_ADAPT_DIAG`）证实：`shell=gitbash win=true eq=true gridlen=buflen=44 plan=null`，唯一拦路变量是 `afterWrite=true`。
- 根因：`TerminalCanvas.vue` 的 `rewritable` 首个条件是 `!afterWrite`。粘贴路径触发了命令历史候选采纳（`acceptSuggest` 设置 `pendingAcceptWrite`），Enter 时 `afterWrite` 非空 → `rewritable=false` → `pathPlan=null`，跨平台改写被整体跳过。路径改写其实自带「整行退格 + 新参数 + 回车」，与候选后缀写入互斥但不受其影响，不该被 `afterWrite` 否决。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：
  - `rewritable` 去掉 `!afterWrite`，使 `pathPlan` 在伴随候选采纳时仍能计算；`cd 模糊跳转`（基于输入片段、需避免与 suffix 写入并存）仍保留 `!afterWrite` 门槛。
  - 历史入库改为 `pathPlan` 优先：命中改写时一律 `commitHistoryLine(pathPlan.target)`，不再因 `afterWrite` 走「只记原命令」分支，避免基准目录算错。
  - `pathPlan` 发送分支：若 `afterWrite` 在飞行，先等其 `write_session(suffix)` 落盘（带 `ENTER_WRITE_TIMEOUT_MS` 超时兜底）再发改写字节，避免退格数按「画面完整命令」算出却先于 suffix 到达而删错内容；`afterWrite` 的原发送分支因 `else if` 互斥不会再触发。
  - 移除临时排查用的 `PATH_ADAPT_DIAG` 日志。
- 约束与权衡：改写仍要求 `gridLine === lineBuf`（画面命令与按键缓冲逐字一致）、视口在实时底部、非 alt 屏；等待 suffix 落盘最多引入一次 IPC 往返，IPC 挂起由超时兜底，不会吞掉回车。
- 验证：`npm.cmd run build`（vue-tsc 零 error）通过；待实机确认「粘贴 Windows 路径 + 回车」在 Git Bash 下自动改写为 `/e/...`。

## 2026-12-16 数据摆渡：移除冲突弹窗、改用内置冲突策略（修复半截重构不可编译）
- 背景/动机：上一轮把数据摆渡改成文件池并行传输时，删除了冲突弹窗相关的类型定义与 Tauri command（`ferry_resolve`），但 `copy_file` / `worker_loop` 内的引用和前端调用未同步清理，导致 `cargo check` 出现 28 处错误无法编译。本次按「同名冲突不再弹窗、由后端内置策略处理」的既定设计把残留清干净，保留并行文件池与提速目标。
- 关键改动点：
  - `src/ferry.rs`：`worker_loop` / `copy_file` 去掉 `decision_rx`、`conflict_gate`、`sticky` 三个参数及调用点对应实参；删除等待用户决策的整段逻辑，改为内置策略——目标不存在或为空则从头写，`0 < 目标大小 < 源大小` 则从目标末尾续传，目标大小 ≥ 源大小（含源大小未知）则跳过并保留目标，绝不静默覆盖用户已有数据；删除 `read_sticky` / `write_sticky` 与不再使用的 `AtomicU32` 导入。
  - `src/main.rs`：`invoke_handler` 移除已删除的 `ferry::ferry_resolve` 注册。
  - 前端：删除 `FerryConflictDialog.vue` 组件与 `App.vue` 中的异步 import / 挂载；`ferryStore.ts` 移除 `FerryConflictPayload` / `FerryPendingConflict` / `FerryDecision` 类型、`showConflictDialog` / `pendingConflict` 状态、`resolveConflict` / `onConflict` 与 `ferry-conflict` 监听及相关导出；en/zh 的 `panels`/`stores` i18n 删除 `dialog.ferryConflict.*` 与 `ferryStore.resolveFailed` 文案。
- 约束与权衡：并行模型不变——每个目标一个文件池、4 个 worker 各持一对 SFTP 通道，目标之间仍串行；冲突判定只比文件大小、不校验内容，续传正确性依赖「源文件自上次中断后未变」这一前提。内置策略在目标 ≥ 源时选择跳过而非覆盖，牺牲自动续传的激进度换取用户数据安全。
- 验证：`cargo fmt --all`、`cargo check`、`cargo clippy -- -D warnings`、`npm --prefix ./frontend run build`（vue-tsc 零 error）全部通过；需实机确认同名文件冲突时按内置策略跳过/续传、取消仍正常、并行速率不受影响。

## 2026-12-16 数据摆渡：文件池并行传输（生产者 + N 个 worker）
- 背景/动机：调参后单通道已达「每块一次往返」的理论上限，但要继续提速只能让服务端并行干活。按用户指定模型落地「文件池」：生产者把遍历到的文件投进有界队列，多个 worker 各自从池里取文件并行发送，而不是把整棵树按文件数切成固定份额。
- 关键改动点：
  - `src/ferry.rs`：新增 `FileJob`（源/目标/源大小）、`CopyOutcome`（`Done`/`Skipped`，取代 `u64::MAX` 跳过哨兵）、`TargetProgress`（`done_bytes`/`files`/`skipped`/`active` + 每 worker 在途槽位原子量、`total`、最近路径、推送节流门）、常量 `FILE_WORKERS = 4`、`JOB_QUEUE = 256`、`WORKER_PIPELINE = 8`，以及 `worker_sftp_config()`（写包仍 256KB，读写并发按 worker 摊分）。
  - `transfer_tree` 改为生产者-消费者：控制通道（源/目标各一条）只做 `metadata` / `read_dir` / `create_dir`；生产者 BFS 遍历、先建目标目录再把文件投进 `mpsc` 池；队列满时 `send().await` 形成天然背压，内存与目录规模无关。`FILE_WORKERS` 个 worker 各自独立打开源/目标 SFTP 通道（服务端由多个 `sftp-server` 进程并行处理，而不是在同一条通道里排队）；单文件源只起 1 个 worker，避免为一个文件多建 8 条通道。
  - `copy_file`：冲突确认改为「全局 `AsyncMutex` 门 + 门内重读粘性决策」，多个 worker 同时撞到同名文件时只会串行弹一个框，其余在门后重读「全部覆盖 / 全部跳过 / 全部续传」后继续；进度不再自己发事件，只写本 worker 的在途原子量，文件结束由 `worker_loop` 累加 `done_bytes` / `files` / `skipped`。
  - 进度协议：`FerryProgress` 新增 `files` / `skipped` / `active`，`bytes` 语义改为「该目标的累计值（已完成文件 + 各 worker 在途）」；`TargetProgress::emit` 统一节流（100ms 或增量 1MB，数值未变不推），目标收尾强制推一次最终快照。前端因此不再自增，直接整条替换后端快照。
  - 错误与取消：目标内 fail-fast——任一 worker 出现真实错误就把目标级 `abort` 置位，其余 worker 在当前块/取任务处退出，最终以第一个错误作为该目标结果，「已取消」不广播；取任务、读数据块、等待冲突决策三处都可被取消中断；生产者阻塞在满队列 `send` 上时依赖「接收端已关闭」退出，故作用域内的队列 `Arc` 必须提前 `drop`（否则全体 worker 退出后生产者会永久挂起）。
  - `frontend/src/stores/ferryStore.ts`：`FerryProgressPayload` 补 `files`/`skipped`/`active`，`onProgress` 改为保存后端累计快照；`globalTransferredBytes()` 直接对各目标 `bytes` 求和（不再「已完成 + 在途」分项相加），速率采样口径不变。
  - `frontend/src/components/DataFerryPanel.vue`：进度条改为按目标进度（`done` 为 100%；目录源不预扫描、总量未知时显示脉动不确定态），累计字节直接展示后端值，在途文件数 > 1 时显示「并行 N 个」；移除已废弃的 `accumulatedBytes`/`currentPct` 与 `ferry.skippedPath`，新增中英文 `ferry.parallel`。
- 约束与权衡：目标之间仍串行——多个目标共用同一条源链路，并发只会互相争抢带宽、总时长不变且更难定位瓶颈；并行只发生在目标内部。4 个 worker 合计流水线深度与调参后的单 worker 持平（8×4 ≈ 32），在途内存不随并行数线性膨胀，代价是单文件大流量上传的并发窗口略窄（下一轮可做成按文件大小自适应）。冲突弹窗刻意串行，避免 4 个框同时弹出把用户淹没。
- 验证：`cargo check --all-targets`、`cargo clippy --all-targets --all-features -- -D warnings`、`npm.cmd run build`（vue-tsc 零 error）通过；需实机确认海量小文件目录明显提速、单大文件速率不回落、并行下的冲突确认 / 续传 / 取消 / 多目标互不影响四项行为与改造前一致。

## 2026-12-16 数据摆渡：SFTP 流水线调参 + 面板实时速率
- 背景/动机：用户实测 380GB 约 1 小时（≈105MB/s），想知道瓶颈在哪、能否并行。复核链路后确认当前实现是「单目标串行 + 单文件串行 + 每块一次往返」，且沿用 russh-sftp 的交互式默认参数（写包 32KB、读写并发各 16），在高 RTT 链路上把上传方向限死在 512KB 在途。
- 关键改动点：
  - `src/ferry.rs`：新增 `ferry_sftp_config()`，摆渡两端 SFTP 通道改用 `max_packet_len = 256KB`、`max_write_packet_len = 256KB`（默认 32KB）、读写并发各 32（默认 16）、请求超时 60 秒；服务端 `limits@openssh.com` 声明更小读写长度时由 russh-sftp 自动钳制。
  - `src/ferry.rs`：`COPY_CHUNK` 64KB → 256KB，与包上限/写包尺寸对齐，每块只有一次往返等待；内存仍与文件大小无关（每文件一块缓冲）。
  - `src/sftp.rs`：`open_sftp` 拆分出 `open_sftp_inner(handle, cfg)`，新增 `open_sftp_with_config()` 供摆渡传参；文件管理面板仍走默认配置，行为不变。
  - `src/session/ssh.rs`：`client_config()` 的通道接收窗口 `window_size` 2MB → 8MB（russh 默认 2MB，100ms RTT 下下载方向约 20MB/s 封顶）；窗口只是流控计数器，实际内存随在途数据增长。
  - `frontend/src/stores/ferryStore.ts`：新增 `speedBps`，按各目标累计字节（`doneBytes + 在途字节`）每 600ms 差分并做 0.5 指数平滑；停滞超过 1.5 秒或任务结束/报错时归零。
  - `frontend/src/components/DataFerryPanel.vue`：进度区标题右侧显示实时速率（`formatSpeed`，等宽数字），中英文新增 `ferry.speed`。
- 约束与权衡：本轮只做「调参 + 可观测」，未改并发模型——多目标仍是串行、单目标内仍是单文件串行；海量小文件场景的每文件 4 个往返（metadata/open/write/close）仍需后续文件级并发池解决。速率是全局聚合值（多目标时是各目标之和），不做逐目标速率，避免高频事件下多套采样器。
- 验证：`cargo check --all-targets`、`npm.cmd run build`（vue-tsc 零 error）通过；需实机确认摆渡速率读数、跨公网链路吞吐提升与小文件目录仍能正常完成。

## 2026-12-16 终端：cd 路径跨平台格式自动适配（cygpath / wslpath 等价换算）
- 背景/动机：Windows 上 Git Bash 用 `/c/abc`、WSL 用 `/mnt/c/abc`，CMD / PowerShell 用 `C:\abc`，各 shell 互不认对方的绝对路径；用户在 Git Bash 里敲 `cd c:\abc`、或在 CMD / PowerShell 里敲 `cd /d/def` 都会失败，希望在应用层自动中转。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：
  - 新增 `planPathAdapt()`：Enter 提交时识别单条 cd 类命令（`cd`/`chdir`/`pushd`/`set-location`/`sl`），参数是「另一种平台的绝对路径」时改写成本 shell 的写法；换算规则按 shell 分别对齐 Git Bash 的 `cygpath -u|-d` 与 WSL 的 `wslpath -u|-w`（WSL 不认 cygpath：盘符挂在 `/mnt/<盘符>`），按字面消 `.`/`..`，不访问文件系统、不起子进程。
  - WSL 专属形式：`\\wsl$\<发行版>\home`、`\\wsl.localhost\<发行版>\home` 按 `wslpath -u` 还原成 `/home`；反向 `posixPathToWin()` 先把 `/mnt/<盘符>/...` 按 `wslpath -w` 还原成盘符路径，避免被当成 `M:\nt\...` 这种错误路径。
  - 改写方式与既有 cd 模糊跳转一致：一次 `write_session` 写入「逐字退格 + 空格 + 新参数 + 回车」，字节顺序天然正确，不需要 shell 集成。
  - 示例：Git Bash 里 `cd c:\abc` → `cd /c/abc`；WSL 里 `cd c:\abc` → `cd /mnt/c/abc`；CMD 里 `cd /d/def` → `cd /d D:\def`（`/d` 同时切换盘符与目录）；PowerShell 里 → `cd D:\def`（Set-Location 自带换盘）；CMD / PowerShell 里 `cd /mnt/d/def` → `cd /d D:\def` / `cd D:\def`。
  - 保守触发：仅当画面命令与按键缓冲完全一致（光标在行尾、无 shell 补全、视口在实时底部）、参数以普通空格起头、且不含复合命令 / 管道 / 重定向字符时改写；相对路径、`~`、选项、SSH 会话（远端系统未知）、非 Windows 平台一律不动。CMD 里单独一个 `/d`（开关本身）不改写；WSL 下普通 UNC 共享无法映射进 `/mnt`，保持原样。
  - 改写同时把新目录写入 `advanceCdBase()` 与 cwd 事件（`dispatchFuzzyCwd` 更名为通用的 `dispatchCdCwd`），文件面板与固定快照跟随的是实际进入的目录。
- 约束与权衡：仅在 Enter 时中转，输入过程中不预改写；命令历史仍记录用户原始输入（下次在同 shell 里重打同样路径仍会被自动换算）；候选直选（Alt+Enter）走既有整条命令写入路径，不参与本次改写。改写后终端回显的「命令粗体段」因文本变化不再匹配，可能不显示粗体，属已知外观取舍。
- 验证：`npm.cmd run build`（vue-tsc 零 error）通过；需实机确认 Git Bash / CMD / PowerShell / WSL 四种 shell 下方向相反的路径写法、带空格（引号）路径与 UNC 路径。

## 2026-12-16 终端选区：改用绝对内容行号锚定，持续输出滚屏时高亮跟随内容
- 背景/动机：鼠标划选后，如果是程序持续输出（如 mvn 构建）把内容顶上去，选区高亮停在原屏幕行不动，与上移的文字错位；手动滚轮时反而是正常的。
- 根因：选区端点此前记录 `line_id = 屏上行 - display_offset`。手动滚动时屏上行随 offset 同步变化、差值恒定；而程序输出是在 `display_offset=0` 时让内容整体上移，屏上行变小、offset 不变，`line_id` 随内容漂移，高亮便贴到了错误的行。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：
  - `selection.sr/er` 改为绝对内容行号 `line_no`（后端快照已提供，1-based、自会话开始按内容顺序递增），输出滚动与手动滚动都稳定。
  - 绘制、复制、字符高亮（`buildMarkInputs`）、双击选词、单击/拖拽、三击整行、全选统一按 `line_no` 定位；鼠标坐标先由屏上行查出对应行再取 `line_no`。
  - 拖拽出画布自动滚屏时，焦点不再预测 `line_id`，而是每帧取当前视口边界行（顶/底）的 `line_no`，随滚动逐帧校准；向上越界对齐边界行行首、向下越界对齐行尾。
  - 全选改为可见区域首/末行的 `line_no`，修正回看历史时旧实现 `0..rows-1` 与负 `line_id` 不匹配、只能选中下半屏的问题。
- 约束与权衡：`line_no` 在 scrollback 达到上限并丢弃头部行时会整体前移（与行号/搜索同源），此时旧选区可能偏移一行以上，属既有行号语义；常规持续输出与手动滚动不再漂移。alt-screen 下选区仍按原逻辑跟随可见内容。
- 验证：`npm.cmd run build`（vue-tsc 零 error）通过；需实机确认程序持续输出时选区高亮随内容上移、复制内容与高亮一致、拖拽出画布自动滚屏扩展选区。

## 2026-12-16 主机备注：255 字符备注 + 悬停主机项提示
- 背景/动机：主机数量多时只靠名称与分组不易分辨用途，用户希望为每台主机写一段备注，并在鼠标悬停主机项时直接看到。
- 关键改动点：
  - `src/hosts.rs`：`HostRecord` 新增 `remark`（serde 默认空串，与前端 camelCase 对齐）；`hosts` 表新增 `remark TEXT NOT NULL DEFAULT ''`，旧库由 `migrate_columns`（原 `migrate_x11_columns`，现在同时补 `credential_id` 与 `remark`）幂等补列；`list_records`/`upsert_record` 同步读写；`validate` 按字符数限制 ≤255（另限 1024 字节防异常载荷）。
  - `frontend/src/stores/sessionStore.ts`：`Host`/`HostRecord` 新增 `remark`；`toRecord`/`fromRecord`/`createHost`/`updateHost` 与「复制主机」全链路透传；新增 `HOST_REMARK_MAX` 与 `clampHostRemark()`（去首尾空白、按 Unicode 码点截断 255，避免拆开代理对产生孤立半字符）。
  - `frontend/src/components/NewHostDialog.vue`：主机名/分组之后新增「备注」输入行（`maxlength=255`），编辑时回填、新建时清空，保存随主机落库。
  - `GroupTree.vue`（主机列表）与 `SessionPanel.vue`（连接树主机节点）的主机行加 `title`，有备注时悬停显示；无备注不渲染空 tooltip。
  - `zh-dialogs.ts`/`en-dialogs.ts` 新增备注标签与占位文案。
- 约束与权衡：备注只存 `hosts` 表，不涉及加密 KV 与连接参数；tooltip 复用原生 `title`（与侧栏既有提示一致），不引入第三方浮层；255 上限由前端 `maxlength`/截断与后端字符校验双重约束，中文按字符而非字节计数。
- 验证：`npm.cmd run build`、`cargo test hosts`、`cargo clippy --all-targets --all-features -- -D warnings` 通过；需实机确认中英文备注回填/编辑/悬停提示与超长截断。

## 2026-12-16 文件穿梭：文件类型图标 + 目录右键「进入」
- 背景/动机：文件穿梭列表原先用 `[+]` 文本标记目录、文件没有类型图标，与文件管理面板体验不一致；同时目录只能双击进入，用户希望右键菜单也能「进入」。
- 关键改动点：
  - `frontend/src/components/DirComparePanel.vue`：行内新增 `.dc-ico`（Nerd Font 字形 + `fileGlyphColor` 主题色），复用 `theme/nerdIcons` 的 `fileGlyph`/`fileGlyphColor`，目录/符号链接/扩展名与文件管理面板一致；移除 `[+] ` 文本前缀。
  - 右键菜单新增「进入」（仅目录条目显示，`dirCompare.enter` 中英文案），行为与双击一致；`enterDir` 改用 `relPath` 拼接目标路径，修正列表把子目录内容扁平展开时进入嵌套目录会落到错误层级的问题。
  - `frontend/src/stores/dirCompareStore.ts`：`ListedFile`/`CompareEntry` 增加 `isSymlink`（来自 `local_list`/`sftp_list` 的 `is_symlink`），供图标区分符号链接。
- 约束与权衡：图标只做展示，不改变对比/穿梭数据；右键菜单仍复用同一 `selected` 集合，进入目录会清空选择并重新对比。列表仍是递归扁平结构，未改为逐层展开。
- 验证：`npm run build`（vue-tsc 零 error）通过；需实机确认本机/SSH 两侧图标与浅色主题配色、嵌套目录右键进入路径正确。

## 2026-12-16 改名：目录对比 → 文件穿梭
- 背景/动机：该功能实际是「双栏目录差异对比 + 跨端复制/删除」，只叫「目录对比」容易被理解为纯只读比较；按用户要求改名为「文件穿梭」。
- 关键改动点：
  - `frontend/src/lib/i18n.ts`：中文 `panel.dir-compare.title` → 「文件穿梭」，设置页固定快捷键说明同步；英文 `Directory Compare` → `File Shuttle`。
  - `docs/KEYMAP.md` 面板清单、`zh-panels.ts`/`en-panels.ts` 分区注释，以及 `panelStore`/`paneStore`/`PaneView`/`ActivityBar`/`App.vue`/`DirComparePanel`/`icons.ts`/`configStore`/`config.rs`/`dir_compare.rs`/`main.rs`/`Cargo.toml` 中描述该功能的注释统一为新名称。
- 约束与权衡：只改用户可见名称与注释，内部标识保持原样——`PanelId` `dir-compare`（已持久化在 `ui_layout`，改名会让旧布局失效）、`dirCompare` store/i18n 前缀、`dir_compare_*` command 与 `dir-compare-transfer-*` 事件、`compareRule` 配置键、`DirComparePanel.vue`/`dirCompareStore.ts` 文件名均不变。面板内「对比规则 / 开始对比」等操作文案描述的是比较动作，保留。
- 验证：`npm run build`（vue-tsc 零 error）通过；需实机确认 dock tooltip、标签页标题、设置页说明显示为「文件穿梭」。

## 2026-12-16 交互：dock 图标增加激活态（圆角方框 + 强调色）
- 背景/动机：用户希望 dock 图标在激活状态能明显区分，参考 VSCode 的圆角方框底色或图标变色做法；此前该栏刻意去掉了持久选中态，导致无法看出当前侧栏显示的是哪个面板。
- 关键改动点：
  - `frontend/src/components/ActivityBar.vue`：新增 `isPanelActive(panel)` —— 侧栏面板要求 `active`、未被 `hiddenIds` 隐藏且所在栏可见（页面型标签占满主区时两侧栏收起，此时不高亮）；设置/反馈/目录对比三个主区标签页面板以 `pane.activeTabKind` 判定。模板 `:class` 增加 `active`。
  - 视觉：新增 `::before` 32×32、8px 圆角的方框底色（`--accent-soft`）；图标激活态 `--accent`、非激活态 `--fg-dim`、hover 提亮到 `--fg`。
- 约束与权衡：方框底色画在伪元素上，hover 放大与点击脉冲只作用于 `.icon-emoji`，不会带着方框一起缩放；`.icon-emoji` 提升为 `position: relative; z-index: 1` 保证压在底色之上。高亮严格跟随「栏可见 + 面板 active」/「主区当前 tab」，栏收起即取消高亮，避免图标亮着但面板不可见。
- 验证：`npm run build`（vue-tsc 零 error）通过；需实机确认深色/浅色主题下对比度，以及页面型标签切换时高亮跟随。

## 2026-12-15 目录对比（前端）：切换到后端流式穿梭事件
- 背景/动机：后端已把穿梭改成统一流式传输，前端不再需要读写文件字节，改为只接收进度/冲突/完成事件。
- 关键改动点：
  - `frontend/src/stores/dirCompareStore.ts`：删除 `readBytes`/`writeBytes`/`ensureDir`/`transferViaFerry` 与 ferry 事件绑定；`shuttle` 只发一次 `dir_compare_transfer_start`（含 source/target 端点、两侧根目录、选中文件的相对路径列表），进度/冲突/完成/错误由 `dir-compare-transfer-*` 事件驱动；冲突决策走 `dir_compare_transfer_resolve`。
  - `App.vue`：事件监听注释同步更新为后端传输事件。
- 约束与权衡：前端不再持有任何文件字节，也没有 25MB 前置检查；删除仍复用既有 `local_remove`/`sftp_remove`（保留「目录需为空」语义）。
- 验证：`npm run build`（vue-tsc 零 error）通过；需实机验证 >25MB 文件穿梭进度与冲突决策。

## 2026-12-15 目录对比：穿梭传输改为后端统一流式，移除 25MB 限制
- 背景/动机：首版涉及本机的穿梭复用了文件管理器的 `local_read`/`local_write`/`sftp_read`/`sftp_write`，这些命令把整个文件作为 `Vec<u8>` 经 Tauri IPC 序列化成 JSON 传回前端，既慢又继承了 25MB 上限。用户指出字节不该经过前端——前端只需展示进度。
- 关键改动点：
  - `src/dir_compare.rs` 新增统一流式传输：`TransferReader`/`TransferWriter` 枚举包住本机 `tokio::fs::File` 与远端 SFTP `File`（远端变体 Box 化以满足 clippy），64KB 分块、每块检查取消；命令 `dir_compare_transfer_start`（sync，spawn 后台任务）/`dir_compare_transfer_cancel`/`dir_compare_transfer_resolve`，`DirCompareRegistry` 登记表持有 watch channel 下发取消与冲突决策。
  - 目标父目录自动创建（本机 `create_dir_all`，远端逐级 `metadata`+`create_dir`）；同名冲突支持 覆盖/跳过/全部覆盖/全部跳过/取消 且「应用到全部」只对冲突文件生效；进度按 1MB/100ms 节流，事件 `dir-compare-transfer-progress/conflict/done/error`。
  - 路径护栏：`join_transfer_path` 拒绝绝对路径、`..`、反斜杠与 NUL；本机沿用 `checked_local_path`。
  - `src/main.rs` 注入 `DirCompareRegistry` 并注册三个 command；单测覆盖路径护栏与决策解析。
- 约束与权衡：四种端点组合（本机↔本机、本机↔远端、远端↔本机、远端↔远端）统一走这条后端流式路径，远端↔远端不再转 ferry；字节全程不经过前端 IPC，因此 25MB 上限不再适用。取消在下一个 64KB 块边界生效，已写入文件不回滚（与 ferry 同语义）。无断点续传：按大小判定冲突后只提供覆盖/跳过。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings` 通过（零 warning），`cargo test dir_compare` 5 项通过；需实机验证大文件（>25MB）本机↔远端穿梭与远端冲突决策。

## 2026-12-15 目录对比：新增双栏对比/穿梭同步主区标签页
- 背景/动机：用户需要类似 FreeCommander 的工具，对比两台机器（本机/SSH）目录内文件的多少与内容一致性，左右穿梭复制、右键删除，并展示同步进度。侧栏仅 280~320px 放不下双栏+穿梭按钮，因此做成主区独立标签页，由 dock 图标/Alt+Shift+E 打开。
- 关键改动点：
  - 新增 `frontend/src/stores/dirCompareStore.ts`：左右端点准备（复用 `ferry_prepare`/`ferry_release`）、递归列目录（本机 `local_list` / 远端 `sftp_list`）、按相对路径配对并按 `count`/`content` 规则判定差异；content 规则只对同尺寸文件并发 4 路调 `dir_compare_hash`，generation 计数丢弃过期结果；穿梭按端点组合分派（涉及本机走 `local_read`/`local_write` 或 `sftp_read`/`sftp_write`，远端↔远端转 `ferry_start`）；绑定 ferry 进度/完成/错误事件，对称注销。
  - 新增 `frontend/src/components/DirComparePanel.vue`：左右双栏（端点下拉/路径输入/上级/双击进目录）、差异状态着色与勾选、中间穿梭按钮、右键菜单（复制到另一侧/删除）、规则选择、底部进度条；大列表由 store 的 `shallowRef` 持有，右键菜单 Teleport + 全局监听对称清理。
  - 面板接线：`panelStore` 新增 `dir-compare` 面板/快捷键/ALWAYS_AVAILABLE/页面型标签分支；`paneStore` 新增 `kind`、固定 tab id、`openDirCompareTab` 与标题栏分组哨兵；`PaneView` 异步组件与渲染分支；`icons.ts` 图标；`App.vue` 事件 bind/unbind；i18n 中英文案与 `docs/KEYMAP.md`（顺带补漏列的 feedback 键位）。
  - 配置：`config.rs` 与 `configStore.ts` 新增 `compareRule`（默认 `count`，sanitize 白名单 count|content，写入带注释的 config.yaml），规则切换后重新对比即生效。
- 约束与权衡：首版只做本机中转，服务器 A→B 真直连（需在 A 上执行 scp/rsync 并把 B 凭据放到 A，安全与运维风险高）留作后续；涉及本机的单文件穿梭沿用既有 25MB 上限并在 UI 明确提示，远端↔远端走 ferry 无此限制；删除要求二次确认，目录删除沿用「需为空」语义。
- 验证：`npm run build`（vue-tsc 零 error）通过；需实机验证本机↔本机对比/穿梭/删除、content 规则同尺寸不同内容识别、远端↔远端 ferry 进度、标签页切换与重开无监听泄漏。

## 2026-12-15 目录对比：新增流式 SHA-256 内容摘要后端
- 背景/动机：新增类 FreeCommander 的双栏目录对比/同步面板，需要一个能判断两侧同名文件内容是否一致的后端能力。直接把文件字节读进内存或经 IPC 传给前端都会撑爆内存，因此必须在后端按有界分块计算摘要；同时要尽量少做哈希，只有两侧文件大小相同时才需要算。
- 关键改动点：
  - 新增 `src/dir_compare.rs`：`DirCompareEndpoint`（`kind` 仅接受 `local`/`remote`）与 async command `dir_compare_hash`。本机侧用 `tokio::fs::File`、远端侧复用 `SessionRegistry::get_ssh_handle` + `sftp::open_sftp`，两侧都按 64KB 分块喂给 `Sha256`，缓冲区一次性分配后循环复用，内存与文件大小无关；远端 SFTP 请求超时沿用 ferry 的 60 秒口径。本机路径拒绝 NUL 与 `..` 组件，远端校验 sessionId 与路径长度。
  - `Cargo.toml`：新增直接依赖 `sha2 = "0.10"`（0.10.9 已由 tauri-codegen 间接引入且 Cargo.lock 有条目，不新增 lock 包）；`cargo tree -d` 确认引入前已有 sha2 0.10/0.11 并存，本模块复用 0.10 不制造新的重复。
  - `src/main.rs`：声明 `mod dir_compare` 并在 `generate_handler!` 注册 `dir_compare::dir_compare_hash`。
  - 单测覆盖已知字节的 SHA-256、hex 格式与 `..` 路径拒绝。
- 约束与权衡：本模块只做内容摘要，目录列举/穿梭传输/删除分别复用 `local_fs`/`sftp`/`ferry` 的既有 command，不复制既有流式传输代码；首版仅走本机中转，服务器 A→B 真直连（需在 A 上执行 scp/rsync 并把 B 的凭据放到 A，存在安全与运维风险）留作后续迭代。涉及本机的单文件穿梭受既有 25MB 上限约束，远端↔远端走 ferry 无此限制。
- 验证：`cargo check`、`cargo clippy -- -D warnings` 通过（零 warning），`cargo test` 覆盖摘要正确性。

## 2026-12-15 保活间隔改为秒为单位
- 背景/动机：保活间隔以分钟为单位时最小正值是 1 分钟，无法配置 30 秒这类更短的周期；验证保活效果和应对 NAT 回收更激进的链路都需要秒级粒度。
- 关键改动点：
  - `src/config.rs`：`keepalive_minutes: i64` 改为 `keepalive_secs: i64`（yaml 键 `keepaliveSecs`），语义为 0 = 不主动保活、-1 = 永久保持、正数 = 心跳间隔秒数；`sanitize` 上限由 60 分钟改为 3600 秒；`ConfigState` 访问器改名 `keepalive_secs()`。新增 `parse_config_yaml` / `migrate_legacy_keepalive`：加载时把旧键 `keepaliveMinutes` 按 ×60 换算为新键（`-1` 哨兵原样保留，新键已存在时不覆盖），迁移后立即回写 config.yaml。
  - `src/session/ssh.rs`：`client_config` 直接按秒构造 `keepalive_interval`，去掉原先的 `× 60`。
  - `frontend/src/stores/configStore.ts`、`SettingsPage.vue`：字段改名 `keepaliveSecs`，输入范围 -1~3600、步长 1。
  - `frontend/src/lib/i18n.ts`：中英文「保活间隔」单位改为秒，范围与说明同步更新。
- 约束与权衡：上限 3600 秒等价于原先的 60 分钟，避免填入过大的值让心跳失去「短于 NAT 回收时间」的意义；`-1` 永久保持仍固定 60 秒心跳，与配置值无关；旧键迁移只在「旧键存在且新键缺失」时触发，新键优先，不会覆盖用户手改的值。
- 验证：`cargo check`、`cargo clippy -- -D warnings`、`cargo test config`、`npm run build` 通过。实机需验证：把间隔设为 30 秒并重连，切走 10 分钟以上回来仍可输入；旧配置 `keepaliveMinutes: 2` 升级后按 120 秒生效。

## 2026-12-15 会话保活：终端连接不再因空闲被回收
- 背景/动机：会话切走一段时间再回来就提示「连接已断开」。服务器与中间设备（NAT / 防火墙 / 云负载均衡）对空闲 TCP 普遍有回收超时，终端无输入输出时链路上没有任何包，连接会被中间设备悄悄回收，回来时只剩断开遮罩。设置页的「保活间隔」此前只是占位项（文案标注「当前版本暂未生效」），后端从未读取。
- 关键改动点：
  - `src/config.rs`：`keepalive_secs: u64` 改为 `keepalive_minutes: i64`（yaml 键 `keepaliveMinutes`），语义为 0 = 不主动保活（由服务器空闲策略决定）、-1 = 永久保持、正数 = 心跳间隔分钟数；`sanitize` 收敛到 -1~60，默认 0；`ConfigState` 访问器改名 `keepalive_minutes()`。旧键 `keepaliveSecs` 从未生效，改名后由 serde 忽略，不迁移旧值。
  - `src/session/ssh.rs`：新增 `client_config(app)` 做语义换算——`0` 保持 russh 默认（`keepalive_interval = None`，不发心跳）；`-1` 固定 60 秒心跳并设 `keepalive_max = 0`（永不因心跳无回应而主动断开）；`>0` 按 `N*60` 秒发心跳，沿用默认 3 次无回应判定失效。`connect_and_run`（终端会话）与 `ferry_connect`（摆渡连接）都改用它，取代原先的 `Config::default()`。
  - `frontend/src/stores/configStore.ts`、`SettingsPage.vue`：字段改名 `keepaliveMinutes`，输入范围改为 -1~60、步长 1。
  - `frontend/src/lib/i18n.ts`：中英文「保活间隔」改名为「保活间隔（分钟）」，说明三种取值的含义、范围与生效条件。
- 约束与权衡：保活间隔只在建连时读取一次，修改设置不会热更新到已存在的会话——这是为了避免运行中重建连接带来更不可控的中断，文案已写明。`-1` 用固定 60 秒心跳而非用户配置值，因为「永久保持」关心的是短于 NAT 回收时间，不需要也不应该让用户再调一个隐藏参数；代价是服务器真正死亡时客户端不会主动放弃，只能等链路层报错或用户手动关闭。`0` 完全保持旧行为，默认不改变任何连接语义。连接超时设置仍为占位项，未在本轮接入。
- 验证：`cargo check`、`cargo clippy --all-targets -- -D warnings`、`npm run build` 通过。实机需验证：`-1` 下切走 10 分钟以上回来仍可输入；正值（如 1）下空闲超过 1 分钟仍保持且不误断；`0` 与旧版行为一致。
- 验证：`cargo check`、`cargo clippy -- -D warnings`、`npm run build` 通过。实机需验证：把间隔设为 30 秒并重连，切走 10 分钟以上再回来，tab 应保持连接、可直接输入；`0` 时行为与旧版一致。

## 2026-12-15 数据摆渡：断点续传
- 背景/动机：380G 级单文件中断后只能从头重传，代价极高。目标端上一次中断留下的半截文件应当可以从断点继续写。
- 关键改动点：
  - `src/ferry.rs`：`FerryDecisionKind` 新增 `Resume` / `ResumeAll`（`ferry_resolve` 接受 `resume` / `resume_all`）；`FerryConflict` 事件新增 `src_size` / `dst_size`；`copy_file` 先读目标 `metadata` 拿已有大小，满足 `0 < 目标大小 < 源大小` 时可选续传——源端 `seek` 到断点、目标端用 `open_with_flags(WRITE)` 不截断并 `seek` 到同一偏移，进度与累计从断点继续；目标大小已等于源大小按完成跳过（「全部续传」下自动），目标反而更大一律跳过，不静默覆盖。
  - 前端：`FerryDecision` 增加 `resume` / `resume_all`，冲突 payload 增加 `srcSize` / `dstSize`；`FerryConflictDialog` 在可续传时展示「目标已有 X，源文件 Y」与续传说明，并新增「续传」「全部续传」按钮；面板与弹窗的字节格式化补 GB 档。
  - i18n 中英分片新增 `dialog.ferryConflict.sizeInfo` / `resume` / `resumeAll` / `resumeHint`。
- 约束与权衡：续传只按大小判定、不做内容校验（前提是源文件自中断后未被修改，弹窗已注明）；不引入跨进程的续传记录，断点就是目标端文件当前大小，因此也能续传其他工具写了一半的文件（由用户确认）；「全部续传」遇到目标大小已一致或更大一律跳过，绝不静默覆盖；放弃续传只能选「覆盖」（重新截断从头写），「跳过」则保留目标现状。续传仍走 64KB 分块、取消与冲突机制，内存占用与文件大小无关。
- 验证：`cargo check`、`cargo clippy -- -D warnings`、`npm run build` 通过；实机需用中断过的大文件验证续传后目标大小与源一致、进度从断点百分比继续。

## 2026-12-15 数据摆渡：停滞可见性与大文件长跑加固
- 背景/动机：摆渡一个 380G 单文件时进度停在 32% 很久、界面没有任何提示，之后又自行恢复。排查出三类问题：① 失败/结束时不清进度区，错误提示 5 秒自动消失，看起来就像卡死；② 后端 SFTP 沿用 russh-sftp 默认 10 秒请求超时，且计时从「请求入队」开始，慢链路会把队尾请求误判超时（长跑大文件尤其容易）；③ ferry 建连用 `Config::default()`，保活关闭，且任务 panic 后 JoinHandle 被丢弃，前端收不到任何事件。
- 关键改动点：
  - `frontend/src/stores/ferryStore.ts`：新增 `stalledSeconds` 与停滞看门狗——传输中每秒比对「最近一次进度事件时间」，≥30 秒才写入计数，收到任何进度事件立即清零；`setNotice` 增加 `sticky` 参数，失败提示不再 5 秒后消失；`start`/`onDone`/`onError` 启停看门狗，`unbindEvents` 统一清计时器。
  - `frontend/src/components/DataFerryPanel.vue`：非传输态隐藏进度条与「当前 x%」，避免失败后停在 32% 仍像在跑；传输中停滞时显示「已 N 秒没有进度…」并新增 `.ferry-stall` 样式。
  - `src/ferry.rs`：源/目标 SFTP 会话开好后调用 `set_timeout(60)`，慢链路不再被 10 秒默认值误杀；`ferry_start` 增加监督任务等待 JoinHandle，任务 panic 时补发 `ferry-error` 并摘除任务登记。
  - `src/session/ssh.rs`：`ferry_connect` 按配置 `keepaliveSecs` 设置 `keepalive_interval`（0 表示禁用）。
  - `src/config.rs`：新增 `ConfigState::keepalive_secs()` 访问器。
  - i18n 中英分片新增 `ferry.stalled`。
- 约束与权衡：只给 ferry 建连启用保活，主会话连接路径未动，设置页「当前版本暂未生效」的说明仍成立；停滞只做提示不主动中断，避免把还能自愈的慢链路直接判死；60 秒请求超时仍能在连接真死时给出错误；本轮不做断点续传，中断后重传仍需从头开始。
- 验证：`cargo check`、`cargo clippy -- -D warnings`、`npm run build` 通过；`cargo fmt --all` 因仓库存在其他未格式化文件会扩散无关改动，本次只按规范排版了自己改动的行。实机需用户确认：长跑时停滞提示出现且进度恢复后自动消失、失败时提示常驻。

## 2026-12-15 修复数据摆渡进度区累计字节长时间显示 0
- 背景/动机：摆渡过程中进度区「累计 X」在同步期间一直是 0 B。根因是后端 `done` 进度事件只在该文件 `close()` 落盘确认后才推送，前端 `doneBytes` 只累加已完成文件；传单个大文件（或目录里的第一个大文件）时整个过程都没有「已完成文件」，展示值必然恒为 0。原实现把「当前文件已传字节」单独放在 `bytes` 里，只用于算当前文件百分比。
- 关键改动点：
  - `frontend/src/components/DataFerryPanel.vue`：新增 `accumulatedBytes()`，累计展示值 = `doneBytes + (phase === "file" ? bytes : 0)`，模板改用该函数。
  - `frontend/src/stores/ferryStore.ts`：`doneBytes` 字段注释补明「不含在途文件，面板展示时另加当前文件已传部分」。
- 约束与权衡：不改后端事件协议与 1MB/100ms 节流，不改 `doneBytes` 语义（保持「已完成文件」口径，与 `files` 计数一致），只在展示层合成。`done` 阶段的同一份字节已计入 `doneBytes`，故不再相加，累计值单调不减；`skip` 阶段不计入。若传输被取消，当前文件已写入部分按后端语义本就可能不完整，展示值随之停在中断处。
- 验证：`npm run build`（vue-tsc + vite）通过；实机需用户确认传大文件时累计字节随进度增长、文件完成后不再跳变。

## 2026-12-15 选择即复制加开关控制
- 背景/动机：终端当前在鼠标释放完成选区时已无条件把选中文本复制到剪贴板（`TerminalCanvas.vue` 的 `onMouseUp` → `copySelection()`），这是经典终端的「选择即复制」行为，但用户无法关闭。需求是让该行为可由设置页开关控制：开启时选中即自动复制，关闭时不自动复制。
- 关键改动点：
  - `src/config.rs`：新增布尔配置 `copy_on_select`（默认 true），同步落到 struct / Default / `config.yaml` 注释模板 / 序列化 format 参数；结构体级 `#[serde(default)]` 让缺键的旧配置自动补默认值。
  - `frontend/src/stores/configStore.ts`：`AppConfig` 接口与 `DEFAULT_CONFIG` 同步新增 `copyOnSelect: true`；`normalize` 用默认值展开兼容旧配置，v-model 改动由 store watch 防抖落盘。
  - `TerminalCanvas.vue`：`onMouseUp` 的复制调用改为 `if (cfg.config.copyOnSelect) copySelection()`，零宽选区清空逻辑不变。
  - `SettingsPage.vue`：终端分组在「复制时去掉行尾空白」后新增「选择即复制」开关；`i18n.ts` 补中英文案。
- 约束与权衡：默认 true 保持既有行为，升级后不突变；关闭只停止自动复制，选区高亮、右键菜单「复制」、复制快捷键均不变，手动复制仍可用。仅复制链路与配置字段改动，无新依赖、无新文件，不触碰热路径/渲染。
- 验证：`cargo check` 与 `cargo clippy -- -D warnings` 通过；`npm run build`（vue-tsc + vite）通过。

## 2026-12-14 修复 Git Bash 删除中文变半个字
- 背景/动机：Win10 1809 等中文 Windows 上，Git Bash 会话里删除已上屏的中文时，命令行文字被删掉半截、后续整体错位。中文通过 IME 上屏走 `write_session` 写入完整 UTF-8 字节、终端按 UTF-8 解码，所以显示正常；但退格走 `handle_input` → `0x7f` → bash readline，在 C/GBK locale 下 readline 按字节删除——一次只删 1/3 个字节、只回退 1 列（中文宽 2 列），于是残留半个字并逐步错乱。
- 关键改动点：
  - `src/session/local.rs`：`spawn_local_session` 对 `ShellKind::GitBash` 会话注入 `LANG=C.UTF-8` / `LC_ALL=C.UTF-8`，让 bash readline 以 UTF-8 处理多字节字符，退格按完整字符删除并按宽字符回退列数。注入放在 spawn 处（而非 `shell_command`），使自定义 `exec_path`（非标 Git Bash 路径走 `resolve_command` 的 override 分支、不经过 `shell_command`）也能覆盖。
- 约束与权衡：只影响 Git Bash 会话的 locale 环境变量，不改 PTY 字节流、键位映射或前端渲染；与 CMD 的 `chcp 65001`、WSL 的 `WSL_UTF8=1` 属同类启动期编码统一处理。C.UTF-8 在 Git for Windows / MSYS2 普遍可用；用户若在 `~/.bashrc` 里覆盖 locale 仍以其为准（环境变量只是启动基线）。
- 验证：`cargo check` 与 `cargo clippy -- -D warnings` 通过；实机需用户确认 Win10 1809 Git Bash 中 `echo $LANG` 为 C.UTF-8、连续退格能整字删除中文且后续不错位。

## 2026-12-14 新建子标签按入口决定起始目录
- 背景/动机：加号与双击 tabbar 空白共用一个处理器，新会话都沿用 tab 创建时记录的 cwd。用户在会话里 `cd` 到别的目录后点「+」开新会话，仍回到旧目录，与「在当前目录再开一个会话」的直觉不符；而双击空白更希望直接回家目录。后端 `create_session` / `create_ssh_session` 早已支持指定起始目录，缺的只是前端取值、入口拆分与一个开关。
- 关键改动点：
  - `PaneView.vue`：原 `onNewSubTab` 拆成「加号」与「双击空白」两个入口，抽 `prepareNewSubTab` 复用空 pane / 群发 / 视图校验；加号在配置开启时先 `await store.resolveLiveCwd(源 tab)` 再复制，关闭时省略覆写参数；双击空白直接传 `cwdOverride=null`（家目录）。用实例级 `newSubTabPending` 把异步解析与建 tab 串成临界区，防快速连点重复建 tab；源标签在 await 前捕获，复制点击那一刻的活动会话。
  - `paneStore.ts`：新增 `resolveLiveCwd(tab)`——PEB 类本地 shell（cmd/powershell/pwsh）现查 `session_cwd`，SSH / Git Bash / WSL 用前端 cd 跟踪值 `getSessionCwd`，取不到返回空串（家目录，**不回退**到创建时 cwd）；invoke 失败只 console.warn 不打断新建。`duplicateTab` 增加可选第三参 `cwdOverride`（省略＝沿用源 cwd、字符串＝覆写、null/空串＝家目录），同步签名不变。
  - `termRegistry.ts` / `pinnedStore.ts`：`PEB_CWD_SHELLS` 常量从 pinnedStore 平移到 termRegistry 共享，消除两处 shell 分类漂移；pinnedStore 的 resolveCwd / liveCwdCache / sweep 逻辑未动。
  - 配置：新增布尔开关 `newTabInheritCwd`（默认 true，加号是否沿用当前激活会话目录），同步落到 `config.rs`（struct / Default / config.yaml 模板 / 序列化）与前端 `configStore.ts`；`SettingsPage.vue` 加开关行，中英文案见 `i18n.ts`。
- 约束与权衡：只改前端取值与配置字段，不动 Rust 会话 / 终端逻辑；live cwd 属尽力而为，取不到一律回家目录（不回退旧目录）；关配置＝保持原行为（沿用创建时 cwd）。右键「复制」、双击 tab 标题（`openHostNewTab`）、`canNewSubTab`、多 pane 落点、空 pane 行为均不变；无新增文件。双击空白无论配置如何都回家目录。
- 验证：`cargo check` 与 `cargo clippy -- -D warnings` 通过；`npm run build`（vue-tsc + vite）通过。

## 2026-12-14 修复启动空白行误删导致行号错位
- 背景/动机：`discard_startup_blank_history()` 原安全条件是「处于实时底部 + 历史恰好 1 行 + 该行全空白」即清空历史。但 Git Bash 的提示符以换行开头，首屏第 1 行是空白，直到输出滚动时才进入历史——此时 `hist==1` 且该行同样全空，照删会把其后所有行的 `line_no` 整体前移一行，前端按行号记录的命令粗体、搜索行号、行时间戳全部错位。
- 关键改动点：
  - `src/terminal/mod.rs`：`discard_startup_blank_history()` 增加「可见区全空」判据——额外取 `grid.screen_lines()`，除历史末行空白外，还要求可见区所有行所有列均为空格才 `clear_history()`；并把原提前 return 改写为 `screen_blank` 布尔，注释补充 Git Bash 场景说明。
- 约束与权衡：只收紧清空条件，不改 `clear_viewport` 语义；启动时空屏仍清理那 1 行历史，保留原去空白效果。新增一次可见区全空扫描（`rows × cols`），仅在启动清空判定路径执行，非热路径。
- 验证：`cargo check` 与 `cargo clippy -- -D warnings` 通过；清理了被中断的 dev 命令遗留的 `myterm.exe` / `cargo` 进程以解除构建产物文件锁。

## 2026-12-14 修复回看历史时按方向键视口不回光标
- 背景/动机：向上滚动回看历史输出后按上箭头（方向键 / Home / End 等行编辑键），画面仍停在历史行，看不到 shell 翻出的历史命令或光标移动，表现为「按键没反应」。字符、退格、回车分支早已通过 `onActualInput()` 回到底部，唯独方向键分支漏掉。真实终端（xterm/alacritty/Xshell）在 scrollback 中按任何发给 shell 的交互键都会先把视口带回光标处。
- 关键改动点：
  - `TerminalCanvas.vue`：方向键 / Home / End / Delete / Insert / Ctrl·Alt 编辑键分支在 `bufferStale = true` 后调用 `scrollToPrompt()`；视口已在底部（`display_offset=0` 且光标未越界）时该函数为空操作，不重复发 IPC。同步修正键盘段注释中「方向键不搬动视口」的旧描述。
- 约束与权衡：只滚视口、不清选区（选区按内容行记录，滚回后自然不可见），与字符输入的 `onActualInput()` 行为保持最小差异；历史提示 / AI 模式下 ArrowUp 早被各自的候选切换分支拦截并 return，不受本次改动影响；未改键盘映射或 Rust 侧。
- 验证：`npm run build`（vue-tsc + vite）通过。

## 2026-12-14 修复命令粗体偶发丢失
- 背景/动机：命令粗体在多数情况下正常，但偶发整条命令不加粗，滚出可见区后回看也找不到。定位到提交时用「首字符落下那一刻记录的行/列」定位命令段：如果那个快照还是上一条命令的旧画面（新提示符尚未回显就开始敲下一行），起点会记到上一行或上一个光标列，粗体段与真实回显对不上，绘制前的原文校验便整段放弃。
- 关键改动点：
  - `TerminalCanvas.vue`：新增 `readInputSpan()`，提交时从「光标处的当前快照」反推命令原文与起始行/列（输入起点列落在光标之后视为失效，改用按键缓冲锚点），不再依赖易受回显时序影响的输入起点；提交文本在画面只是命令前缀时用按键缓冲补全，历史入库与 `git` 助手共用 `resolveSubmittedText()`。
  - `TerminalCanvas.vue`：新增 `bufferStale`，方向键 / Home / End / 删除 / Ctrl·Alt 编辑键交给 shell 后缓冲不再逐字对应命令行，仅在缓冲未被行编辑改动时才用于补全；Tab 补全等「画面追加」同步成功后恢复可信。
- 约束与权衡：按键缓冲仍只做前缀补全（画面文本必须是缓冲前缀），不做反向覆盖；命令原文的最终依据仍是终端画面。`line_no` 在 scrollback 写满后本来就是槽位号（既有行为），本次未改动后端行号语义。
- 验证：`cargo test --bin myterm`（114 passed）与 `npm run build`（vue-tsc + vite）通过；后端探针确认命令行从提交、仍在屏幕内到滚入历史再回看，`line_no` 始终稳定。

## 2026-12-14 状态栏快捷键提示改为按活动会话等频轮换
- 背景/动机：提示池本就按当前活动会话的 shell 过滤，但仍用权重区分出现频率（MyTerm×3、Bash/Zsh×2、PowerShell/CMD×1），并在提示前加 shell 类型前缀标签。既然只会出现与当前会话匹配的键位，前缀是重复信息，频率差异也让部分提示长期轮不到。
- 关键改动点：
  - `statusTips.ts`：删除 `tipWeight` / `isSecondaryTip`；`buildTipQueue` 改为池内每条各出现一次（等频），保留洗牌与相邻去重，播完重建。
  - `StatusTips.vue`：移除胶囊前的 provider 前缀标签与 `.sb-tip-provider` 样式，去掉次要提示的 `is-secondary` 降色阶/降透明度；工具提示仍保留 provider 作为悬停说明。
  - `README.md`：同步为「状态栏中间轮换展示与当前活动会话匹配的快捷键提示」（原描述仍写标题栏）。
- 约束与权衡：仍按活动会话过滤（Bash 会话不会出现 PowerShell 键位）；等频后每轮会轮到池内所有条目，原本被权重压低的长尾提示（如 CMD / PowerShell 专属键）出现频次提高。
- 验证：`npm run build`（vue-tsc + vite）通过。

## 2026-12-14 用户输入的命令以粗体显示
- 背景/动机：终端输出与命令回显字重相同，滚动回看长历史时很难快速找到自己敲过的命令。希望命令加粗、输出保持常规字重。
- 关键改动点：
  - `termRegistry.ts`：新增 `CommandSpan` 与按 `line_no` 索引的命令段登记表（`addCommandSpans` / `getCommandSpans` / `clearCommandSpans`），单会话上限 4096 段；每段保存命令原文用于绘制前校验，`dropSnapshot` 时一并清理。
  - `TerminalCanvas.vue`：输入起点新增 `inputStartLineNo`（内容行号，输出滚动后仍稳定）；Enter（含 Alt+Enter 采用候选）提交时按终端列宽把命令折行切成多段登记；`draw()` 在终端文字之上、字符高亮/选区之下按段叠加伪粗体重绘，当前输入行按按键缓冲实时加粗（回显未到齐时只加粗已显示前缀）；清屏、切换会话、卸载时清理登记。
  - `README.md`：终端特性补充说明。
- 约束与权衡：只改前端绘制层，不动 Rust 快照与终端内容本身；字体仅打包 Regular，粗体由浏览器合成，字宽推进不变、不影响网格对齐。标记按「行号 + 原文」校验，文本被改写或行号被回滚复用时不加粗，避免贴错行；多行粘贴不做粗体跟踪（行号无法按单一起点推算）。
- 验证：`npm run build`（vue-tsc + vite）通过。

## 2026-12-13 启动默认欢迎标签（类浏览器新标签页）
- 背景/动机：启动后主区是空白占位，缺少入口；希望默认有一个欢迎标签，打开连接时复用它，有固定会话时直接显示会话。
- 关键改动点：
  - `paneStore.ts`：`TermTab.kind` 新增 `welcome`；新增 `ensureWelcomeTab()`（无任何真实 tab 时建欢迎标签）与 `hasRealTabs()`；`putTab` 在插入新 tab 前移除同 pane 的欢迎标签（等效复用主标签）；`closeTab` 把 welcome 排除在固定快照清理之外。
  - `App.vue`：`onMounted` 起始调用 `pane.ensureWelcomeTab()`；固定会话恢复走 `openTerminalForHost → putTab`，会自动顶替欢迎标签，因此有 pinned 时不会出现欢迎页。
  - `PaneView.vue`：welcome tab 的图标/标题/内容渲染；模板内 `t` 被 v-for 变量遮蔽，文案改由脚本常量提供。
  - 欢迎内容抽成 `WelcomeView.vue`（应用介绍 + 添加主机/新建终端 + 快捷键速查 + 底部说明），MainArea 空态与欢迎标签共用，保证两处完全一致。
  - 欢迎标签不占子标签语义：`canNewSubTab` 对 welcome 返回 false（不显示「+ 新建子标签」），`subTabTitle` 返回「欢迎」；关闭最后一个 tab 导致树空时由 `closeTab` 自动补一个欢迎标签（`if (!root.value) ensureWelcomeTab()`）。
  - `i18n.ts`：新增 `welcome.tabTitle`（欢迎 / Welcome）。
- 验证：`npm --prefix frontend run build` 通过；所有建 tab 入口均经 `putTab` 或空树 `makeLeaf`，复用时欢迎标签被移除。

## 2026-12-13 修复 SSH 被动断开后画面被「正在连接」覆盖
- 背景/动机：远端执行 `shutdown` 主动断开连接后，当前可见的 SSH 标签立刻变成「正在连接」，原终端画面消失，且连不上时会一直转。
- 关键改动点：`TerminalCanvas.vue` 的 `watch([active, disconnected])` 原先在断开瞬间（tab 仍处于激活）就调用 `reconnect()`；改为记录上一次激活态，只有「非激活 -> 激活」这一跳且处于断开态才自动重连。断开瞬间仅收起候选与「正在启动」提示，保留冻结画面与断开遮罩，由用户点击遮罩或切回标签触发重连。
- 验证：`npm --prefix frontend run build` 通过；断开态下 `becameActive=false`，不再触发 `showStartingNow()`。

## 2026-12-13 启动耗时优化：埋点、后台清理、共享 SQLite 连接、依赖分包
- 背景/动机：消除构建警告后继续优化冷启动，先建立可观测性再动手，避免凭感觉改。
- 关键改动点：
  - `src/main.rs`：setup 增加分阶段耗时埋点（`trace-init` / `cleanup-scheduled` / `data-reset` / `config-load` / `db-open` / `db-schemas` / `shell-seed` / `setup-done`），dev 走 `log::debug`，开启诊断时同写 cursor-trace.log；`sftp::cleanup_edit_copies` 从主线程移入 `spawn_blocking`。
  - `src/db.rs`（新增）：全应用共享一个 `myterm.db` 连接，统一 `busy_timeout`；`history` / `hosts` / `quick_commands` / `layout` 四个 State 由各自 `Connection::open` 改为共用该连接，启动只打开一次文件、建表一次；内存降级路径保留。
  - `frontend/vite.config.ts`：`manualChunks` 增加 `vendor`（vue + pinia），主包由 402.7 KiB 降至 319.4 KiB。
  - `App.vue`：启动埋点 `mounted` / `config` / `listeners` / `pins-restored` / `first-paint`（dev 控制台 `[boot]` 前缀）。
- 验证：`cargo clippy -D warnings` 通过；debug 实机启动 setup 全链路 21ms（trace-init 3ms、db-open 13ms、四个 schema 建表 3ms、shell seed 4ms）；前端构建无体积警告。

## 2026-12-13 前端构建分包，消除 chunk 体积警告
- 背景/动机：`npm run build` 提示主 chunk 超过 500 kB。实测主包 492.5 KiB（按 1000 进制约 504 kB），主要来自发布说明渲染依赖 marked 与 DOMPurify。
- 关键改动点：`frontend/vite.config.ts` 增加 `build.rollupOptions.output.manualChunks`，把 `marked`、`dompurify` 单独拆成 `markdown` 分包；两者只在检查更新弹窗使用，拆分后首屏主包不必携带。
- 验证：重新构建无体积警告，主包 402.7 KiB，`markdown` 分包 88.9 KiB，其余页面级分包不变。

## 2026-12-13 支持免安装（绿色）版与自定义数据目录
- 背景/动机：用户希望提供免安装版本，并要求绿色版的配置与数据库放在 exe 同级 `.config`，同时允许软件设置配置文件存放路径。
- 关键改动点：
  - `src/config.rs`：`resolve_data_dir` 改为三级判定——exe 同级 `.config`（便携）> 设置里记录的自定义目录（`app_config_dir/data-dir.txt`）> 默认 `~/.myterm`；新增 `is_portable_mode`、`get_data_dir` / `set_data_dir` 命令（只写记录，重启生效，绿色版拒绝修改）；数据版本清理时的便携判定改用 `portable_data_dir`。
  - `src/secrets.rs`：加密存储改为跟随数据目录 `<data_dir>/secrets`，迁移来源扩展为「当前标识配置目录」与「旧标识 `com.myterm.app`」两处，迁完清理来源；便携/自定义目录下机密随包搬移。
  - `src/main.rs`：注册 `get_data_dir` / `set_data_dir`。
  - `SettingsPage.vue` + `i18n.ts`：系统集成区新增「数据目录」项（显示路径、浏览选择、保存提示重启；绿色版禁用并说明固定在 `.config`）。
  - 发版技能：构建步骤新增打包 `MyTerm_<version>_x64_portable.zip`（exe + `.config/.keep`），附件与安装包清单同步；README 增加免安装版说明。
- 验证：`cargo check --bins --features tauri/custom-protocol` 与 `npm --prefix frontend run build` 通过。

## 2026-12-13 检查更新弹窗按钮调整（下载更新 / 前往发布页）
- 背景/动机：用户点击「前往发布页」打开 AtomGit 页面显示「页面找不到」。核对该站发布详情实际路由是 `/tags/{tag}`，`/releases/tag/{tag}` 会 404。用户随后要求：原「前往发布页」改为直接下载更新，原「重新检查」改为「前往发布页」。
- 关键改动点：
  - `src/update.rs`：新增 `pick_download_url`，从 Release `assets` 的 `browser_download_url` 中优先取 `*-setup.exe`、其次 `.msi`；`UpdateInfo` 保留修正路由的 `url`（`/tags/{tag}`），新增 `download_url`。
  - `UpdateDialog.vue`：原「重新检查」按钮换成「前往发布页」（`openRelease`）；原「前往发布页」换成「下载更新」（`downloadUpdate`，经 `openUrl` 交给系统浏览器下载）；无链接时对应按钮禁用。重新检查改由打开弹窗时自动触发，`check` 逻辑保留。
  - `panelStore.ts`、`zh-dialogs.ts`、`en-dialogs.ts`：`UpdateInfo` 增加 `downloadUrl`；文案新增 `update.download`，恢复 `update.openRelease`，移除不再使用的 `update.recheck`。
  - 技能文档修正：`release-workflow/SKILL.md` 与 `references/project-config.md` 的发布页链接改为 `/tags/vX.Y.Z` 并注明 `/releases/tag/...` 会 404。
  - 发布说明规范：`assets/RELEASE.template.md` 精简为「本次更新 + 版本号说明 + 升级与安装」，去掉功能全景、技术栈、平台支持与构建章节；安装包改为 `{{INSTALLERS}}` 占位，要求按 Windows / Linux / macOS 分组列出实际产物、未构建的平台明确写「未提供」；`SKILL.md` 明确只写本版本相对上一版的变化，涉及升级影响必须写清用户动作。
- 验证：`cargo check` 与前端 `vue-tsc` 构建通过；核对 v0.9.2 Release 的 assets 字段名与直链，`MyTerm_0.9.2_x64-setup.exe` 命中优先规则且下载返回 200。

## 2026-12-13 修复升级后旧凭据丢失导致的 SSH 无法连接（发布 v0.9.2）
- 背景/动机：用户反馈「连接 deepin 服务器一直显示正在连接」，同机 0.9.0 可正常连接。定位为应用标识由 `com.myterm.app` 改为 `com.myterm.terminal` 后 `app_config_dir` 变化，加密存储 `secrets/secrets.bin`（凭据对 / 私钥 / known_hosts）未随升级迁移，`create_ssh_session` 在 `resolve_credential_password` 阶段直接返回「凭据不存在」，SSH 会话未发起；该错误只进控制台，界面停在「正在连接」且主机状态残留 connecting。
- 关键改动点：
  - `src/secrets.rs`：新增 `migrate_legacy_secrets`，在新目录尚无 `secrets.bin` 时成对复制旧标识目录的 `master.key` + `secrets.bin`（已有密文不覆盖）；随后 `cleanup_legacy` 删除旧 `secrets/`、0 字节 `config.json`，目录为空则一并删除。
  - `src/session/ssh.rs`：TCP/握手 20s、认证 20s、开通道与申请 PTY / 启动 shell 各 10s、`id -u` 身份探测 5s 超时；失败统一 emit `ssh-connect-error` 后再清理会话。
  - 前端：`App.vue` 监听 `ssh-connect-error` → `paneStore.setSshError`；`TerminalCanvas.vue` 断开遮罩展示原因，并在 `create_ssh_session` 命令级失败时调用 `markSessionDisconnected` + `sessionStore.markHostConnectFailed` 收敛主机状态。
- 约束与权衡：迁移只发生在「新目录无密文」时，避免覆盖新版数据；清理失败（旧版本占用文件）只记日志不阻断。清理后回退旧版需重新输入密码。诊断阶段用临时 example 验证过服务器链路（TCP+KEX 101ms、认证 738ms、PTY/首包正常），确认问题在凭据而非网络/服务器，example 已删除。
- 验证：`cargo check --bins --features tauri/custom-protocol` 与 `npm --prefix frontend run build` 通过；解密旧 `secrets.bin` 确认含 `credentials: kermit@192.168.100.137`，新目录无 `secrets.bin`。

## 2026-12-13 新增「检查更新」功能（应用菜单入口）
- 背景/动机：用户需要在应用内查看 AtomGit 上的最新发布状态，不必手动去网页查看。
- 关键改动点：
  - 新增 `src/update.rs`：`check_update` command 拉取 AtomGit 发布列表，按语义版本取最大者与当前版本比较，返回 `UpdateInfo`（current / latest / hasUpdate / url / publishedAt / notes）；含 5 项单测（含"列表首项非最新"的回归）。
  - `src/main.rs`：注册模块与命令。
  - 前端：`frontend/src/components/UpdateDialog.vue` 全局检查更新弹窗（打开自动检查、可重试、显示发布说明摘要、可打开发布页）；`TitleBar.vue` 应用菜单加入口；`panelStore.ts` 加 `showUpdateDialog`；`App.vue` 挂载弹窗；i18n（zh/en）补全菜单与弹窗文案。
- 约束与权衡：只读检查、不下载不自动升级，不引入 tauri-plugin-updater；用 `releases` 列表而非 `/releases/latest`——实测后者返回旧 tag（0.7.0）与网页 Latest（0.9.0）不一致，故按版本号取最大；令牌编译期注入、可选（公开仓库匿名可读）。网络失败仅提示、不影响应用其它功能。
- 验证：`cargo check` 无警告；`cargo test --bin myterm update::tests` 5 项通过；`vue-tsc --noEmit` 通过；`npm run build` 通过；实测 AtomGit 端点匿名 200 且字段（tag_name / created_at / body）与解析一致。

## 2026-12-13 应用标识改为 com.myterm.terminal
- 背景/动机：统一应用标识命名，从 `com.myterm.app` 调整为 `com.myterm.terminal`。
- 关键改动点：
  - `tauri.conf.json`：`bundle.identifier`（顶层 `identifier`）改为 `com.myterm.terminal`；
  - `README.md` / `RELEASE.md`：项目概览表中的「应用标识」同步更新；
  - `.agent/skills/release-workflow/`：`references/project-config.md` 的项目配置表、`SKILL.md` 步骤 1 的项目识别条件同步更新（否则发版 skill 按旧标识判定会识别失败）。
- 约束与权衡：用户数据目录固定在 `~/.myterm/`（见 `config.rs::resolve_data_dir`），不随标识变化，已有配置/数据库/凭据不受影响；Windows 下安装注册表项、卸载信息、AppData 厂商路径由标识派生，会按新标识生成——旧版按 `com.myterm.app` 安装的实例与新版视为不同应用，可能出现两个入口，需手动卸载旧版。历史变更记录中出现的旧路径为当时事实，保留不改。
- 验证：仓库内 `com.myterm.app` 仅剩 AICHANGELOG 历史记录中的旧路径（当时事实，保留）；配置文件为合法 JSON。

## 2026-12-13 清理编译与 clippy 告警
- 背景/动机：`npm run tauri build` 在 Linux 下报 `fill_x11_xserver_path` 未被使用的 dead_code 告警（该方法只在 Windows 的 VcXsrv 探测分支调用）；同时新版 clippy 对既有代码新增了 5 条告警，需要清零以保持 `-D warnings` 门禁通过。
- 关键改动点：
  - `src/config.rs`：`fill_x11_xserver_path` 加 `#[cfg(target_os = "windows")]`，非 Windows 平台不再编译该方法；
  - `src/monitor.rs`：为 `CPU_PREV` / `DISK_PREV` 的元组定义 `CpuTicks` / `DiskSample` 类型别名，消除 `type_complexity`；
  - `src/ai.rs`：`trim_start_matches` 的字符判据改为字符数组 `['$', '>', '#', '❯', 'λ']`；
  - `src/skills.rs`：`sort_by` + 两次 `to_lowercase` 改为 `sort_by_key`；
  - `src/main.rs`：图标像素遍历由 `chunks_exact(4)` 改为 `as_chunks::<4>()`。
- 约束与权衡：均为等价改写，不改变运行时行为；Windows 分支的方法保留原实现，仅在其它平台不参与编译。
- 验证：`cargo check --bins --features tauri/custom-protocol` 无告警；`cargo clippy --bins --features tauri/custom-protocol -- -D warnings` 通过；`cargo test --bins --features tauri/custom-protocol monitor::` 3 项通过。

## 2026-12-12 快捷键展示与配置一致性审计
- 背景/动机：默认键位连续调整（`openSettings` 改 `Alt+,`、`nextTab` 改 `Ctrl+Right` 等）后，需要确认界面里展示的快捷键都来自配置而非残留字面量，并且展示值与实际生效组合一致。
- 关键改动点：
  - `ActivityBar.vue`：面板 tooltip 的快捷键改为经 `splitCombos` + `normalizeCombo` 取**首个**组合、并把 `Comma` 还原成 `,`，避免多组合配置（如 `Alt+,,Ctrl+,`）时 tooltip 把整串原样吐出来；
  - `statusTips.ts`：`occupiedCombos` 原用 `String(value).split(",")` 拆分，会把 `Alt+,` 拆成 `["Alt+", ""]`、登记成无意义的 `Alt`，导致「被应用占用的组合」判断对逗号键失效；改用 `splitCombos`；
  - `i18n.ts`：设置页「命令中心」说明里的 `Ctrl+Shift+P` 是默认值却写成当前值，补「默认」措辞（中英）；
  - 文档：`README.md`、`docs/KEYMAP.md` 的 Dock 键位行仍写着已移除的 `Alt+Shift+T`（主题面板）且漏了 `Alt+Shift+V`（数据摆渡），改为 `S/F/Q/D/C/H/M/V`；
  - 注释同步：`panelStore.ts`、`quickCommandStore.ts`、`MainArea.vue` 里旧默认 `Ctrl+,` 的举例改为 `Alt+,`。
- 已核对且无需改动：设置页各可配置项均为 input 直接双向绑 `config.shortcuts`；空态速查读配置（`Alt+N` / `Alt+I` 只是「优先展示」偏好，值仍来自配置）；状态栏轮播由配置生成并按 `occupiedCombos` 过滤被 MyTerm 拦截的组合；冲突检测的固定项与 `App.vue` / `TitleBar.vue` 实际处理一致（`Ctrl+B` / `Ctrl+Alt+B` / `Ctrl+Shift+B` / `Alt+F1` / `Alt+T` + `PANEL_SHORTCUTS` 的 S/F/Q/D/C/H/M/V）。剩余 `Ctrl+Shift+P`、`Ctrl+W` 字面量均只出现在代码注释中，不是 UI 展示。
- 约束与权衡：终端内 AI 候选操作键（`Alt+J/K/L/H`、`Alt+Enter`、`Alt+1..9`）和 suggest 覆盖层属于固定内部键位（不进 `ShortcutConfig`、设置页也不展示），本次未纳入配置化，避免把「一键采纳候选」变成可改项后与 `newTerminal` 的 `Alt+N` 之类产生新的静默冲突。
- 验证：三组 i18n 分片键集合仍严格对齐（panels 305/305、dialogs 294/294、terminal 62/62）；修改文件花括号平衡；环境无 node/npm，未跑 `vue-tsc`，需实机确认 ActivityBar 悬停提示与状态栏轮播展示的键位随改键即时变化。

## 2026-12-12 移除搜索面板右下角多余的「…」按钮
- 背景/动机：搜索面板里 `…`（右下角）与搜索框左侧 `›` 箭头绑定的是同一个 `showOpts`，点哪个都只是展开/收起下方的「范围 / 结果上限」选项区，属于重复入口；而且 `…` 放在结果计数右侧，容易被误读成「更多结果」。
- 关键改动点：`SearchPanel.vue` 删除 `.meta-row` 里的 `…` 按钮及其 `.more` 样式（含 hover/open 态），`.meta-row` 去掉 `justify-content: space-between` 让计数左对齐；脚本里 `showOpts` 的注释改为「由左侧 › 箭头统一控制」；中英 i18n 删除不再使用的 `search.moreOptions`。
- 约束与权衡：只删入口，`showOpts` 状态、选项区内容、按会话保存/恢复 `showOpts` 的逻辑都不变；左侧箭头保留 `search.toggleOptions` 的 title 作为唯一入口提示。
- 验证：`SearchPanel.vue` 样式块花括号平衡（35/35），全局无 `search.moreOptions` / `.more` 残留引用；`zh-panels.ts` 与 `en-panels.ts` 键集合仍一致（305/305）。环境无 node/npm，未跑 `vue-tsc`。

## 2026-12-12 「打开设置」默认快捷键由 Ctrl+, 改为 Alt+,
- 背景/动机：用户反馈 Windows 上 `Ctrl+,` 被输入法抢走（微软拼音 / 搜狗等把 `Ctrl+,`、`Ctrl+.` 用作中英标点切换一类的热键），按不出设置页。`Alt+,` 在系统层与应用内都没有既有绑定，是本应用 Alt 系快捷键（Alt+C/F/N/Q/I/V）的自然延续。
- 关键改动点：
  - `src/config.rs`：`ShortcutConfig::default().open_settings` 改 `"Alt+,"`；新增 `LEGACY_OPEN_SETTINGS = "Ctrl+,"`，`sanitize()` 里整串命中才迁移（用户自定义过的组合保留）；`ConfigState::load()` 的 `shortcuts_migrated` 判定加入 `open_settings`，命中后立即回写 config.yaml，避免每次启动重复迁移；结构体字段注释与 YAML 模板注释说明原因。
  - `frontend/src/stores/configStore.ts`：`DEFAULT_CONFIG.shortcuts.openSettings` 同步为 `"Alt+,"`（`mergeShortcuts` 的注释示例一并更新）。
  - `frontend/src/components/TitleBar.vue`：菜单里的 `Ctrl+,` / `Ctrl+Shift+P` 提示原来是硬编码，改为读 `config.shortcuts` 实际值（取首个组合，并把 `splitCombos` 产出的 `+Comma` 还原成 `+,`），避免以后默认值再变时提示过期。
  - 文档与文案：`settings.shortcuts.noteFixed`、`settings.shortcut.openSettings.desc`（中英）、`README.md` 键位表、`docs/KEYMAP.md` 第 4 条与键位表同步为 `Alt+,`。
  - 新增单元测试 `sanitize_migrates_legacy_open_settings`：旧默认整串命中 → 迁移；自定义组合（`Ctrl+,,Ctrl+Shift+,`）原样保留。
- 约束与权衡：没有把 `Alt+,` 写成 `Alt+,,Ctrl+,` 的双组合——`Ctrl+,` 紧邻逗号分隔符可读性差且容易踩解析坑，而在 Windows 上它本来就被输入法吃掉；同时标题栏本地监听仍然保留固定的 `Ctrl+,` 兜底，所以 Linux/macOS（以及没被输入法占用的 Windows）用户按 `Ctrl+,` 一样能打开设置。冲突评估：Windows 的 Alt 访问键只针对原生菜单（本应用是 WebView 自绘菜单，且 Alt+N/Alt+Q 已在用），无系统级占用。
- 验证：`cargo test config::` 11 项通过（新增用例 + `commented_yaml_is_parseable`）；当前环境无 node/npm，未跑 `vue-tsc`，需实机确认 Windows 下 `Alt+,` 能唤出设置页、菜单提示显示为 `Alt+,`。

## 2026-12-12 搜索面板样式对齐文件管理面板
- 背景/动机：搜索侧栏与文件管理侧栏同处右侧卡片，但视觉语言不同——搜索用方正描边输入框（30px / 6px 圆角 / `--bg-panel` 底）+ 带分隔线的结果行 + 灰色 hover；文件管理用底横线输入框（26px）+ 无分隔线列表 + `--border` hover + accent 弱填充选中，切换两个面板时观感割裂。
- 关键改动点（仅动 `SearchPanel.vue` 的 scoped 样式，模板与逻辑不变）：
  - `.search-bar` 内边距 `8px 12px` → `4px 8px 4px 10px`，与 `.sftp-toolbar` 同留白；
  - `.q` 改为 `.sftp-path-input` 同款底横线风格：高 26px、透明底、`border-bottom: 1px var(--border)`、聚焦 2px accent 并补偿 `padding-bottom` 防文字上跳、禁用态虚线；展开箭头高度同步 30→26；
  - `.tg`（Aa / ab / .*）与 `.more`（…）由 22px 收到 20px，对齐共享的 `.sp-tool` 尺寸，字号取 `-2px`；
  - 结果行去掉 `border-bottom` 分隔线，padding `6px 12px` → `4px 12px`，hover 由 `var(--hover)` 改为 `var(--border)`；选中态由「warning 左条 + accent-soft」改为 `.sp-item.sel` 同款「accent 14% 填充 + 2px accent 左条」；
  - 空态 / 引导文案对齐 `.sp-empty`（`4px 12px`、`--fg-dim`、`-1px` 斜体）；
  - 结果计数与行号等次要信息降到 `-2px`，与文件列表的 size / mtime 列口径一致。
- 约束与权衡：只做视觉对齐，不改搜索的交互结构（VSCode 式的展开箭头、框内 Aa/ab/.* 开关、底部 … 选项区都保留）；选中态从 warning 改为 accent 是有意取舍——牺牲「与画布高亮同色」的暗示，换取与所有侧栏列表统一的选中语义（画布命中仍由终端内高亮承担）。
- 验证：样式块花括号平衡（37/37），无残留 `var(--hover)` 与 `border-radius: 6px`；当前环境无 node/npm，未跑 `vue-tsc` 与构建，需实机确认两个面板切换时的观感一致性与窄宽度下的输入框布局。

## 2026-12-12 校正设置页 / 开始界面与实际行为不符的描述
- 背景/动机：Alt+N 文案已改为「新建会话」，顺带把周边用户可见文案与实现逐条对照，发现四处描述与代码行为不一致或过时。
- 关键改动点：
  - `settings.shortcut.selectAll.desc`：原文「选中当前终端的全部回滚内容」，实际 `TerminalCanvas` 的全选只把选区设成 `{0,0}~{rows-1,cols-1}`（仅可见区、不含回滚），改为「可见区域的全部内容（不含回滚历史）」，与 `tips.app.selectAll.long` 已有的「可见文本内容」口径统一。
  - `settings.shortcut.clearScreen.desc`：原文只说「发送 Ctrl+L」，实际先 `clear_session` 清可见区与回滚、再发 Ctrl+L 重绘提示符，描述补全为两段式行为。
  - `settings.timeout.desc` / `settings.keepalive.desc`：URL 里原写「接入 russh 待后续微调」「待后续接入」，但 russh 早已接入（`ssh.rs` 用 `Config::default()`），且这两个配置项在 backend 无任何读取点（grep 仅命中 config 定义），改成「当前版本暂未生效，预留给后续接入」。
  - `welcome.foot`：原文「快捷键可在「设置」中修改」，但同一列表里的 Ctrl+B（主侧栏）是固定键位，补注「（Ctrl+B 为固定键位）」。
  - `src/config.rs` 的 `clear_screen` / `select_all` 字段注释与 YAML 模板注释同步同一口径。
- 约束与权衡：只改文案与注释，不动实现；「全选是否应包含回滚」这类行为问题不在此次范围，按现状（可见区）描述；keepalive / timeout 未接线属既有功能缺口，本次只在描述上如实标注，未擅自实现。
- 验证：四个 i18n 分片中英键集合仍完全对齐（294/306/62/23）；`cargo test config::` 10 项通过（含 `commented_yaml_is_parseable`）；环境无 node/npm，未跑 `vue-tsc`。

## 2026-12-12 Alt+N 文案由「新建本地终端」改为「新建会话」
- 背景/动机：`newTerminalSmart` 的实际行为是「有活动主机就在该主机下再开一个会话（本地或 SSH），没有主机才开默认本地终端」，但欢迎页快捷键表、设置页快捷键区、状态栏跑马灯提示都写作「新建本地终端」，与实际行为不符。
- 关键改动点：`i18n.ts` 中 `welcome.item.newTerminal` 中文改「新建会话」、英文 `New session`；`settings.shortcut.newTerminal.name` 同步改名、`desc` 改为「在当前主机下新建一个会话；没有活动主机时新建本地终端」；`zh-dialogs.ts` / `en-dialogs.ts` 的 `tips.app.newTerminal.text` 与 `.long` 同步；命令中心新增 `palette.newSession`（中英）并把 Alt+N 提示挂到新条目上，原「新建终端」条目保留（仍走 `openDefaultTerminal`，只是不再标 Alt+N，避免提示与实际按键行为不一致）；`config.rs` 模板里 `newTerminal` 的注释、`README.md` 键位表同步。
- 约束与权衡：`welcome.newTerminal`（空态按钮）与设置项 `settings.defaultShell.desc` 里的「本地终端」保留——那两处说的确实是本地终端；只改「Alt+N 对应的动作」的称呼，快捷键配置键名 `newTerminal` 不变，用户已自定义的按键不受影响。
- 验证：四个 i18n 分片中英键集合逐一对齐（294/306/62/23 全部一致，无单边键）；`cargo test config::` 10 项通过（含 `commented_yaml_is_parseable`）；当前环境无 node/npm，未跑 `vue-tsc`。

## 2026-12-12 开始界面去掉大应用图标
- 背景/动机：主区空态欢迎页左侧放了一张 72px 的 `app-icon.png`，与右侧标题组成横排「logo + 文案」，用户反馈这个图标摆在起始页不好看。
- 关键改动点：`MainArea.vue` 欢迎页删掉 `<img class="welcome-logo">` 与 `.welcome-intro` 包裹层，标题 `MyTerm` 与引导语直接作为 `.welcome-head` 的子元素并改为居中排版；同步移除 `.welcome-logo` / `.welcome-intro` 样式，`.welcome-head` 简化为 `text-align: center`，标题与描述选择器改挂 `.welcome-head` 下。
- 约束与权衡：「添加主机」按钮里的 `+` 线性图标保留（主操作标识），只去掉大 logo；`public/app-icon.png` 不删除——「关于」弹窗仍在用。
- 验证：改动仅涉及模板与 scoped 样式，无残留 `.welcome-logo` / `.welcome-intro` 引用；当前环境无 node/npm，未跑 `vue-tsc`，需实机确认空态页在无标签页时的居中排版。

## 2026-12-12 Shell 增强（ble.sh）放开到 Linux/macOS 的 bash
- 背景/动机：用户反馈开启「Shell 增强 (ble.sh)」后在 Linux 上看不到任何变化。排查发现该功能被硬编码为 Git Bash 专属：`spawn_local_session` 只在 `shell == ShellKind::GitBash` 时注入 `source ble.sh`，前端右键菜单也只在 `sessionId.includes("gitbash")` 时才调用 `enable_shell_enhancement`。而 Linux 走的是 `UnixShell` 分支（读 `$SHELL`），两道门禁都不命中，开关形同无效（`resources/blesh` 本来就随包分发，ble.sh 本身在 Linux 的 bash 上完全可用）。
- 关键改动点：`src/session/local.rs` 新增 `enhancement_applicable` / `unix_shell_program` / `is_bash_program`——Git Bash 恒可，`UnixShell` 按「exec 覆盖 > `$SHELL` > `/bin/bash`」解析出真正启动的 shell，只有 bash 才注入；非 bash 时打一条 debug 日志后跳过。`enable_shell_enhancement` 在非 Windows 平台先校验 `$SHELL` 是 bash，否则直接返回错误，避免把 ble.sh 灌进 zsh / fish 造成满屏报错。`TerminalCanvas.vue` 的 `ctxOnEnhance` 改为按 `props.shell`（`gitbash` / `bash`）判断即时 source，顺带修掉原先用 `sessionId.includes("gitbash")` 匹配不到（会话 id 实际是 `term-N`）导致右键开启后从不即时生效的旧问题。
- 约束与权衡：ble.sh 只支持 bash，zsh / fish / sh / cmd / powershell 一律不注入，保持原生体验；不改变 `UnixShell` 用 `$SHELL` 启动的既有语义（「Zsh」标签实际跑 `$SHELL` 是历史行为，本次不触碰），因此判定跟着「实际启动的 shell」而不是标签名走；设置项描述与 `config.rs` 模板注释同步说明支持范围。
- 验证：`cargo test` 新增 `bash_program_detection_covers_common_forms`、`enhancement_applicable_only_for_bash` 两个用例通过；`cargo clippy --all-targets` 仅剩既有的 `chunks_exact` 与 `encoding_name` 未使用两条警告，无新增；当前环境无 node/npm，未跑 `vue-tsc`，前端改动仅为 `ctxOnEnhance` 判断条件，`props.shell` 为已有 prop。

## 2026-12-12 字符高亮跟随滚动：新出现的同样字符自动补标
- 背景/动机：高亮只在取色那一刻的可见行上落库，用户向上回看历史、或新输出把同样的行滚进视口时，那些位置没有底色；而高亮本来就是用来「扫一眼找出全部出现位置」的。
- 关键改动点：`termRegistry.ts` 新增追踪表 `markTexts`（sessionId → 颜色 hex → 文本集合）及 `addMarkText` / `getMarkTexts` / `clearMarkTexts`、`isRangeCovered`；`TerminalCanvas.vue` 取色时把单行选区展开的那串文本登记为追踪串，`session-output` 回调新增 `syncWatchedMarks`——可见窗口签名（`display_offset` + 首末行号 + 末行时间戳）变化时按追踪串在当前可见行重新查找，只对还没被任何颜色覆盖的位置 `addCharMarks`；`clearCharMarkColor` / `clearAllCharMarks` / `dropSnapshot` 同步清理追踪串（否则清掉后一滚动又会自己长回来）。
- 约束与权衡：不做事后全量补标——前端只持有当前可见快照，回滚历史在后端，补标只能随「行进入视口」增量进行（滚到哪标到哪，标过的行滚走再滚回仍在）；alt-screen（top/vim 等）行号不稳定，跳过补标；同一串再用另一色高亮时新出现的行沿用先登记的颜色（已覆盖位置不再叠第二层），换色仍需先按色清除。
- 验证：`vue-tsc --noEmit` 除 TerminalCanvas.vue 既有的 6 条外无新增报错；签名未变时不重扫、已覆盖位置不进 `addCharMarks`，避免每次输出整屏查找与无谓重绘。

## 2026-12-12 右键菜单去掉「(ble.sh)」+ 高亮色板补齐到 10 色
- 背景/动机：(1) 终端右键菜单项「启用 Shell 增强 (ble.sh)」里的括号是给实现方看的，对使用者是噪声；(2) 高亮色板只有 8 色，按 5 列排布时第二行留 3 个空位，且黄→绿、蓝→紫之间色相跨度偏大。
- 关键改动点：`zh-terminal.ts` / `en-terminal.ts` 的 `term.ctxMenu.shellEnhance` 改为「启用 Shell 增强」/`Enable shell enhancement`（设置页的「Shell 增强 (ble.sh)」保持不变，那里括号是说明实现来源）；`theme/theme.ts` 的 `HIGHLIGHT_SWATCHES` 新增「青柠 `#a3e635`」与「靛蓝 `#7a5cff`」，按色相顺序插在黄/绿、蓝/紫之间，共 10 色。
- 约束与权衡：只往色板里加色，不调整已有 8 个 hex 与叠加透明度（0.38），已打过标记的颜色不受影响；10 色正好排满 5×2，无需改 `grid-template-columns`。
- 验证：`vue-tsc --noEmit` 除 TerminalCanvas.vue 既有的 6 条外无新增报错；新色仅新增条目，`MARK_FILL`、`markLabel` 均按 hex 动态查表，已用色芯片/清除逻辑自动覆盖新颜色。

## 2026-12-12 字符高亮不重复上色（同处只保留一层底色）
- 背景/动机：对已高亮的文字再取一次色，会叠加第二次半透明填充——同色叠画变深、异色叠画发灰像「混色」，与「一处文字一种底色」的预期不符。
- 关键改动点：`termRegistry.ts` 新增 `uncoveredRanges`，`addCharMarks` 在落库前先把待标区间扣掉「已被任意颜色覆盖」的部分（内容身份指纹 + 时间戳一致才算有效覆盖），只写入剩余未覆盖的子区间；已高亮部分保持原色不重涂，局部重叠的选区也不会被整段跳过。
- 约束与权衡：不做「换色」——同一段文字再次取色不会改色，要改色需先按色清除（右键菜单的已用色芯片 / 全部清除）；因此两色叠加、同色重复叠画都不会再出现。
- 验证：`vue-tsc --noEmit` 除 TerminalCanvas.vue 既有的 6 条外无新增报错；区间扣减按「相交则切分子段」实现，批次内先写入的标记也会参与后续扣减。

## 2026-12-12 终端字符高亮：选中即高亮全部同串 + 专用高饱和色板
- 背景/动机：(1) 选中一段文本取色后只标了选中处，同屏其它相同内容没有一起标，找关键字仍要逐处看；(2) 预置色板沿用 Catppuccin 中间调（灰蓝/灰绿/米黄），半透明叠在深色底上偏灰，辨识度差。
- 关键改动点：`TerminalCanvas.vue` 新增 `buildSameTextInputs`，`buildMarkInputs` 在单行选区时把选中文本（去首尾空白、≥2 字符）在整个缓冲区内逐行查找，换算成显示列（宽字符占 2 列）并附内容身份一起提交，点击任一色块即标出全部同串；多行选区保持只标自身。`theme/theme.ts` 新增终端高亮专用色板 `HIGHLIGHT_SWATCHES`（红/橙/黄/绿/青/蓝/紫/粉，高饱和纯色，去掉原来的白色），`MARK_FILL` 与色板按钮改用它，叠加透明度 0.32 → 0.38。
- 约束与权衡：`ACCENT_SWATCHES`（连接图标色 / tab 标签色）保持不变，只给终端高亮换色，避免牵动图标与标签配色；同串匹配按字符精确匹配（区分大小写），单字符不展开以免整屏刷满；匹配覆盖整个回滚缓冲区，滚动上去同样可见。
- 验证：`vue-tsc --noEmit` 除 TerminalCanvas.vue 既有的 6 条外无新增报错；同串展开逻辑经代码走查（去重键为 `行号:起列:止列`，宽字符列宽按 `charIndexToCol` 计算）。

## 2026-12-12 侧栏「会话管理」更名「连接管理」，分区「连接列表」更名「会话列表」
- 背景/动机：面板里实际是「主机 → 连接 → 会话」三层，叫「会话管理」只覆盖了最末一层；导致层级与名称错位。定名「连接管理」（Connections），内部下方的会话清单相应改叫「会话列表」，形成「主机列表 / 会话列表」的对称结构。
- 关键改动点：`i18n.ts` 的 `panel.sessions.title` 中文改「连接管理」、英文改 `Connections`；`sessions.connectionList` 中文改「会话列表」、英文改 `Sessions`；引用面板名的文案同步更新——设置页快捷键说明、`term.pane.empty`（无标签页提示）、`ferry.noCandidates`、`sftp.needSession` 的中英文；代码注释里的面板名一并订正为「连接管理」（历史变更记录保持原样不追改）。
- 约束与权衡：只改显示名，i18n key（`panel.sessions.title` / `sessions.connectionList`）与 store 字段（`collapsed.connections`）保持原样，避免为文案改动牵动调用点；历史 AICHANGELOG 中 2026-10-11「会话管理→连接管理」与 2026-11-08 反向改名两条记录保留，用于追溯本次为再次改名。
- 验证：`vue-tsc --noEmit` 除 TerminalCanvas.vue 既有的 6 条外无新增报错；`grep 会话管理` 在 `frontend/src` 已无残留（仅 README 中描述后端 `session/` 模块的那行保留，语义不同）。

## 2026-12-12 快速命令取消预置数据
- 背景/动机：用户不需要内置示例命令，首次打开面板应是一片空白，由自己新建。
- 关键改动点：`quickCommandStore.ts` 删除 `seedGroups` / `seedCommands`；首次启动（`initialized=false`）只写入空快照并置位，不再注入；读取到旧版本预置项（id 以 `qc-seed-` / `qg-seed-` 开头）时清理掉，原本挂在预置分组下的用户命令改为未分组，避免因分组消失而被隐藏；同步删除 `quickCmdStore.seed*` 中英文案与不再使用的 `t` 导入，并修正 `src/quick_commands.rs` 中关于「写入种子」的注释。
- 约束与权衡：`initialized` 标记保留——它仍用来区分「首次启动」与「用户主动清空」，只是首次不再写任何命令；清理按 id 前缀识别，若用户曾把预置命令改名但未改 id，也会被当作预置项移除。
- 验证：`vue-tsc --noEmit` 除 TerminalCanvas.vue 既有的 6 条外无新增报错；查本机 `~/.myterm/myterm.db` 的 `quick_commands` 为空、`quick_command_meta.initialized=1`，即当前库无需迁移，新装环境首次启动即为空列表。

## 2026-12-12 设置页「双击 tab / 会话节点行为」选项文案改为「重命名会话」
- 背景/动机：下拉选项「进入重命名」是动作描述，和同组的「复制会话（默认）」「无动作」不在一个层级；改为「重命名会话」，与「复制会话」对称，也更直接说明双击后会做什么。
- 关键改动点：`i18n.ts` 中 `settings.tabDoubleClick.rename` 中文改为「重命名会话」，英文改为 `Rename session`；配置值与行为（`tabDoubleClickAction === "rename"` 触发内联改名）不变。
- 验证：仅文案改动，`vue-tsc --noEmit` 无新增报错；该项同时作用于子 tab 与会话节点双击。

## 2026-12-12 子 tab 右键菜单补齐「固定 / 取消固定」
- 背景/动机：侧栏连接右键有「固定」，子 tab 右键却没有；同一会话从两个入口打开菜单时功能不一致，用户要求对齐共有项。
- 关键改动点：`PaneView.vue` 引入 `usePinnedStore`，在 tab 右键菜单首项新增「固定 / 取消固定」（复用 `sessions.pin` / `sessions.unpin` 文案，保证两个入口措辞一致）；会话 id 取 `tab.sessionId || tab.id`，与侧栏连接菜单同一取法；群发 / 设置 tab 无对应会话，菜单项置灰。固定与取消固定都走 `pinnedStore.pinSession` / `unpinSession`，两个入口共享 `sessionPins` 映射，任一处操作另一处即时同步。
- 约束与权衡：只对齐共有项——「标签颜色」「分屏」依赖具体 tab 的色板与分屏位置，留在 tab 菜单；侧栏不加，避免造出侧栏版色板与无意义的分屏入口。
- 验证：`vue-tsc --noEmit` 除 TerminalCanvas.vue 既有的 6 条外无新增报错；菜单项渲染与禁用条件经代码核对（terminal tab 可用，broadcast/settings 置灰）。

## 2026-12-12 会话右键菜单「再开一个连接」改为「再开一个会话」
- 背景/动机：连接列表默认展示的是「会话」，该菜单项实际新建的也是一条会话，叫「连接」与界面其余称谓不统一。
- 关键改动点：i18n `sessions.duplicate` 中文改为「再开一个会话」，英文改为 `Open another session`；该项的行为（用同一主机/分组再开一条会话）保持不变。
- 验证：仅文案改动，`vue-tsc --noEmit` 无新增报错；菜单项在「连接列表」主机节点的右键菜单中渲染。

## 2026-12-12 「钉住」更名为「固定」
- 背景/动机：用户反馈「钉住」一词不够通俗。该功能本质是「保存这条连接的工作状态、下次启动自动恢复」，用更常见的「固定 / 取消固定」表达即可，语义与行为都不变。
- 关键改动点：i18n 中 `sessions.pin` → 「固定」、`sessions.unpin` → 「取消固定」、`sessions.pinTooltip` → 「已固定：保存此连接的目录与名字，下次启动自动恢复；断线不解除，主动关闭标签则清理」；同步把 README、发布模板与前后端注释里的「钉住」统一成「固定」（AICHANGELOG 历史条目保持原样，不追改）。英文仍为 Pin / Unpin。
- 约束与权衡：只改称呼，不动语义——主动关闭标签仍会清理快照，因此没有「收藏夹」式常驻列表；若后续要做真正的收藏夹（关标签不删、需手动移除），再单独设计。
- 验证：全仓 grep 确认除历史变更记录外无「钉住」残留；`cargo check --all-targets` 通过（仅既有的 `encoding_name` 未使用警告）；`vue-tsc --noEmit` 无新增报错。

## 2026-12-12 无连接主机时不再恢复出资源监控等空侧栏
- 背景/动机：界面布局持久化后，若上次退出时资源监控面板是打开状态，重启时即便没有任何终端会话也会把它恢复成 active，右侧出现一条只显示「未连接终端 / 正在采集」的空面板。用户要求没有连接主机时该侧栏不显示。
- 根因：`applyLayout` 恢复快照时无条件写入 `panel.active`；运行期「最后一个会话关闭 → 收起依赖终端的面板」有 watch 兜底，但启动瞬间 `activeSessionId` 一直是 null，watch 不会触发，于是恢复了不可用面板。
- 关键改动点：`panelStore.applyLayout` 恢复每个侧栏面板时改为 `panel.active = !!entry.active && isPanelEnabled(panel.id)`，无终端时资源监控 / 命令历史 / 快速命令 / 文件管理一律不恢复激活；随后既有的「栏展开但没有可显示面板则收起」逻辑会让右栏一起隐藏。
- 约束与权衡：判定依据是「应用布局那一刻是否有活动终端」，若固定会话是稍后才自动重连成功，该面板不会自己回来，需要用户点一次 dock 图标。相比启动就弹出一条空面板，这个取舍更符合预期。
- 验证：`vue-tsc --noEmit` 除 TerminalCanvas.vue 既有 6 条外无新增报错；逻辑上启动无会话时 `activeRightPanel` 为 null → `showRightSidebar` 收为 false，与「关闭最后一个会话」时的行为一致。

## 2026-12-12 状态栏轮换提示改为纯展示并居中
- 背景/动机：底部状态栏中间的快捷键跑马灯原来带 pointer 光标、点击会打开命令中心；用户希望它只做内容展示，并在状态栏中居中。
- 关键改动点：
  1. `StatusTips.vue` 去掉 `@click="openCommandCenter"` 与对应函数（命令中心仍可用 Ctrl+Shift+P 打开），`.sb-tip` 移除 `cursor: pointer`。
  2. `.sb-tip` 增加 `justify-content: center`，文本由 `flex: 1` 改为 `flex: 0 1 auto`，整条提示（提供方标签 + 按键 + 文案）作为一组居中，过长时仍省略。
  3. 文案选长逻辑改为按容器宽度计算可用空间（容器宽 - 其余元素宽 - 间距），替代原先读文本自身 `clientWidth` 的写法——文本不再占满剩余宽度后，旧算法会失去参照并选出过短文案。
- 约束与权衡：居中范围是「左侧会话信息与右侧 AI/群发/连接数之间的剩余空间」，因此视觉上略偏中间而非绝对几何中心；不接收点击后，命令中心只剩快捷键入口。
- 验证：实机截图确认提示居中显示、鼠标为默认箭头；`vue-tsc --noEmit` 仅剩 TerminalCanvas.vue 既有的 6 条报错。

## 2026-12-12 状态栏语言项改为可点击的下拉菜单
- 背景/动机：状态栏的「语言 简体中文」原本是纯文本，切换界面语言只能进设置页；编码项早有点击弹出的选择菜单，两者交互不一致。
- 关键改动点：
  1. `StatusBar.vue` 把编码菜单的定位 / 点外部关闭 / Esc 关闭逻辑抽成 `useStatusMenu(menuWidth)`，编码与语言各持一份实例（`encBtn` / `encMenuEl` / `langBtn` / `langMenuEl` 仍按模板 ref 绑定），去掉原先那段一次性的编码专用实现。
  2. 语言项从 `<span>` 改为与编码项同款的 `.sb-item-btn` 按钮（`@click.stop` 打开，Enter / Space 可达），标题栏 tooltip 为「点击切换界面语言」；新增第二个 Teleport 菜单，标题「界面语言」，列出「简体中文 / English」（本族语言名，任何界面语言下都可读）并对当前项打勾。
  3. 选择语言即写 `cfg.config.language`，由 configStore 的深 watch 触发 `apply()`（`setLocale` 即时生效）与防抖落盘——与设置页「外观 - 语言」下拉走同一条路径，不引入第二套语言状态。
  4. i18n 新增 `statusBar.languageTip`、`statusBar.languageMenuTitle`（中英各一条）。
- 约束与权衡：语言菜单固定两项、按界面语言 id 比较；不提供「跟随系统」，需要时仍走设置页。菜单宽度估算值仅用于右侧夹取，避免贴右边时溢出视口。
- 验证：用浏览器打开 vite 页面实测——点击「语言 简体中文」弹出「界面语言」菜单并勾选当前项；点击 English 后菜单关闭且整页文案切换为英文（状态栏变为 `Language English`）。`vue-tsc --noEmit` 仅剩 TerminalCanvas.vue 既有的 6 条报错。

## 2026-12-12 命令历史里的 AI 提示词图标改为终端提示符同款机器人
- 背景/动机：命令历史列表里 AI 提示词条目用的是系统 emoji 🤖，而终端 AI 提示符行画的是 Nerd Font 的 `nf-md-robot`（`NERD.robot`，随主题 accent 上色），两处图标观感不一致。
- 关键改动点：`CommandHistoryPanel.vue` 中 `entry.ai` 分支由 `🤖` 改为 `{{ nf(NERD.robot) }}`，并沿用非 AI 分支的做法设置 `fontFamily: NERD_FONT_FAMILY`、颜色取 `var(--accent)`（与画布内 `AI_ACCENT` 同源）。`nf` / `NERD` / `NERD_FONT_FAMILY` 该组件此前已导入，无需新增依赖。
- 约束与权衡：图标依赖用户已配置的 Nerd Font；与 shell/host 图标同字号（16px），不改变行高与布局。
- 验证：`vue-tsc --noEmit` 仅剩 TerminalCanvas.vue 既有的 6 条报错；全量搜索确认前端已无 `🤖` 残留。

## 2026-12-12 设置页滚动条改为与侧栏一致的覆盖式渐变滚动条
- 背景/动机：设置页此前直接用 WebKit 原生滚动条（灰色宽轨道 + 上下按钮），与侧栏面板「原生条透明 + 自绘细 thumb 渐隐」的风格明显不一致。
- 关键改动点：
  1. `SettingsPage.vue` 样式：新增 `.settings-page *::-webkit-scrollbar` 系列规则，把分类栏与内容区的原生滚动条全部置透明（仍保留 14px 占位可拖拽、隐藏两端按钮、轨道与角落透明）。
  2. `SettingsPage.vue` 脚本：引入 `attachOverlayScrollbar`，`onMounted` 给 `.settings-body`（宿主传页面根，thumb 贴页面右边界）和分类栏 `.sp-nav`（宿主传新增的 `.sp-nav-wrap`，thumb 贴分隔线）各挂一层自绘滚动条，`onUnmounted` 统一调用清理函数。
  3. 模板/布局：页面根加 `pageEl` ref；分类栏外包一层 `.sp-nav-wrap`（承接原 `.sp-nav` 的 168px 宽度与右分隔线，作为 thumb 宿主），窄窗口（≤880px）隐藏分类栏的媒体查询同步改到 wrapper 上。
- 约束与权衡：thumb 只在滚动或容器悬停时淡入，静态截图看不到滚动条属于预期；原生滚动条仍占 14px 宽度，与侧栏面板保持一致。
- 验证：`vue-tsc --noEmit` 仅剩 TerminalCanvas.vue 既有的 6 条报错；实机打开设置页截图确认左侧分类栏宽度与分隔线位置不变、内容区右边缘不再出现原生粗滚动条。

## 2026-12-12 资源监控：去掉顶部来源信息条，刷新按钮移到侧栏标题栏
- 背景/动机：面板第一块是一个带状态圆点与主机名的矩形信息条（本地主机 / user@host）加一颗刷新按钮，占位明显但信息量低。用户要求去掉这个矩形，刷新入口直接放进侧栏标题。
- 关键改动点：
  1. `ResourceMonitorPanel.vue`：删除 `<header class="m-head">`（来源圆点 / 文案 / 刷新按钮）及对应样式（`.m-head`、`.m-src`、`.m-dot`、`.m-refresh`、`m-spin` 动画），并移除只为它服务的 `activeTab` / `sourceLabel` / `sourceTitle` 计算属性与 `paneStore` 依赖；手动刷新改由 `myterm:monitor-refresh` 事件触发，`manualRefresh` 简化为立即拉一次快照（去掉 350ms 假加载与 `refreshing` 状态）。
  2. `SidePanel.vue`：资源监控面板标题栏右侧新增刷新图标按钮（复用 `.panel-tool` 样式），点击后派发自定义事件通知面板刷新，避免跨组件直接持有面板方法（与快速命令标题栏工具同一套模式）。
  3. i18n：删除已无引用的 `monitor.localHost` / `monitor.sshSession` / `monitor.localTitle` / `monitor.noTerminal`；`monitor.refresh` 继续作为标题栏按钮的 tooltip。
- 约束与权衡：面板顶部不再显示当前跟随的主机名（本地主机 / SSH 主机），只能从「跟随主窗体活动终端」的行为推断；若后续需要，可把主机名以 tooltip 挂在标题栏上。刷新按钮不再有旋转反馈，点击后数据在下一次快照到达时刷新。
- 验证：`vue-tsc --noEmit` 仅剩 TerminalCanvas.vue 既有的 6 条报错；实机（tauri dev）用 Alt+Shift+M 打开资源监控，截图确认标题栏右侧出现刷新图标、面板首屏直接是 CPU/内存环形仪表与趋势图，再无来源信息矩形。

## 2026-12-12 AI 模式下点击终端不再退出 AI 模式
- 背景/动机：`TerminalCanvas.onMouseDown` 开头有一条「AI 模式下点击终端 = 退出 AI 模式」的早退分支，用户只是想点一下终端（聚焦 / 选文本 / 定位光标）就被踢回普通输入，AI 输入行连同已写内容一起丢失。
- 关键改动点：删除该早退分支，`onMouseDown` 在 AI 模式下照常走通用逻辑（鼠标上报、焦点落到 IME 文本域、选区起点），`aiActive` 保持不变；退出仍走 Esc、再次按 Alt+I（或点状态栏 AI 标记）等显式操作。
- 约束与权衡：AI 模式下点击现在会正常开始选区（原先直接退出），若以后想要「点空白处退出」需另加明确热区判断，避免与文本选择冲突。滚轮向上回看历史、画面不在底部时仍会自动退出 AI 模式（提示符行只能在底部绘制），此逻辑未改动。
- 验证：实机（tauri dev）用 Alt+I 进入 AI 模式后点击终端画布，截图确认 AI 提示行与状态栏「AI 模式」标记仍在；vite 返回的编译产物中 `onMouseDown` 已无 `ai.close()`。

## 2026-12-12 会话侧栏分区折叠改为瞬时切换（彻底去掉折叠动画）
- 背景/动机：前几轮为了让折叠「有方向感」先后用了 `grid-template-rows` 高度过渡、`.sp-fold` 位移、连接区 FLIP 补间，结果点击「主机列表」标题时整块分组会跟着上下滑动（展开下坠、收起上提），多轮调整后仍不符合预期。用户最终确认：折叠直接隐藏即可，不要任何动画。
- 关键改动点：
  1. `SessionPanel.vue` 样式：去掉 `.sp-section` 的 `transition: grid-template-rows 0.3s ease` 与对应 `prefers-reduced-motion` 覆盖，收起即由 `1fr` 直接变 `0fr`（瞬间隐藏）；保留收起时清空列表上下内边距的处理。
  2. `SessionPanel.vue` 脚本：删除连接分区的 FLIP 补间（`flipConnections` / `connFlip` / `COLLAPSE_MS` / `connectionsEl`），`toggle` 与 `toggleAll` 改为直接翻转 `collapsed` 状态；模板去掉 `ref="connectionsEl"`，移除不再使用的 `nextTick` 导入。
  3. 上一轮去掉的 `.sp-fold` 包裹层与 transform 规则继续保持移除状态。
- 约束与权衡：折叠/展开没有任何过渡，瞬间切换（含「全部折叠」按钮）；分组树内部展开的旋转箭头等非布局动效不受影响。文件树 / 其它面板的折叠逻辑未改动。
- 验证：`vue-tsc --noEmit` 仅剩 TerminalCanvas.vue 既有的 6 条报错；vite dev 返回的样式模块已无 `grid-template-rows` 过渡、模块内已无 `flipConnections`；在真实 dev 窗口用 xdotool 点击「主机列表」标题，点击后 70ms 抓帧已完全收起（无中间态）。

## 2026-12-12 界面布局（dock 停靠侧 + 侧栏布局）持久化到 myterm.db
- 背景/动机：Activity Bar（dock）的左右停靠、左右侧栏的显隐/宽度、各面板 dock 到哪一侧原先都只是内存态，每次启动都回到默认布局，用户要重新摆一遍。
- 关键改动点：
  1. 新增 `src/layout.rs`：与 command_history / hosts / quick_commands 共用 `myterm.db`，新建 `ui_layout` 表（固定单行 `id = 1`，`data` 存整份布局 JSON）。采用单行 JSON 快照而非逐字段建表，后续新增布局字段无需 ALTER TABLE 迁移。
  2. `layout.rs`：`LayoutSnapshot` = 活动栏停靠侧 + 活动栏/左右侧栏显隐 + 左右栏宽度 + 各 sidebar 面板的 `{id, dockSide, active}`；提供 `get_ui_layout` / `set_ui_layout` 两个 command（upsert 单行，读不到或 JSON 损坏返回 null）。`LayoutState` 在 `main.rs` 启动时 load，磁盘不可用降级内存库。
  3. `panelStore.ts`：新增 `loadLayout()`——启动时读回快照并合并（未知面板 id / 非法侧值忽略，宽度走既有 180~480、200~560 收敛，同侧多激活只留第一个，栏展开但无面板可显示时收起）；应用完成后才挂 `watch`，任一布局变化 300ms 防抖回写 `set_ui_layout`，避免「恢复动作 → 立刻写回默认值」。
  4. `App.vue`：`onMounted` 里 `void store.loadLayout()`，与其他启动初始化并行，失败只回落默认布局、不阻塞启动。
- 约束与权衡：只持久化侧栏布局（不含窗口尺寸/位置与面板内部的滚动位置）；写盘防抖 300ms，改完立刻强杀进程可能丢掉最后一次变更；布局变化频繁（拖拽宽度）时每 300ms 最多写一行 JSON，开销可忽略。
- 验证：`cargo check --all-targets` 通过；`cargo test --bin myterm` 99 项全过（新增 3 项：空库返回 None、保存/回读字段完整且始终单行、脏 JSON 回落 None）；`vue-tsc --noEmit` 对 panelStore / App.vue 无报错（余下为 TerminalCanvas.vue 既有 6 条）；dev 应用重启后 `sqlite3 ~/.myterm/myterm.db ".tables"` 已出现 `ui_layout` 表。

## 2026-12-12 资源监控：负载与磁盘换位 + 磁盘改为按挂载点列出
- 背景/动机：面板里磁盘卡片在负载卡片之上，且磁盘只显示系统盘，其余分区/数据盘看不到，实际参考价值很低；希望顺序对调，并把磁盘改成按挂载点（文件系统）逐条列出。
- 关键改动点：
  1. `src/monitor.rs`：`ResourceSnapshot` 的两个标量字段 `disk_total_bytes` / `disk_used_bytes` 换成 `disks: Vec<DiskUsage>`（`mount` / `fs` / `total_bytes` / `used_bytes`）。
  2. `src/monitor.rs`：远端采集由「只取根分区」改为整表 `df -B1 -P`，用 `DISK_BEGIN` / `DISK_END` 标记包裹后按块解析；列顺序为「文件系统 总字节 已用 可用 使用率 挂载点」，前 5 列之后的剩余内容整体作为挂载点（挂载点含空格不会被截断），表头行因数值解析失败自动跳过。
  3. `src/monitor.rs`：新增 `is_pseudo_disk` / `finalize_disks`——剔除 tmpfs/udev/devtmpfs 等虚拟文件系统、`overlay` 叠加视图（`usr-overlay`、`opt-overlay` 等，本质是同一块盘的重复项）、`/dev/loop*` 与 `/proc`、`/sys`、`/dev`、`/run`、`/snap`、容器数据目录等挂载；再按挂载点排序去重、根分区（Windows 取 `SystemDrive`）置顶，最多展示 8 条。
  4. `src/monitor.rs`：本地采集删除 `local_disk_usage()`，新增 `local_disks()`，对 sysinfo 每个 disk 取挂载点、文件系统（为空退回设备名）、总量与「总量 - 可用」，同样走 `finalize_disks`。
  5. `ResourceMonitorPanel.vue`：模板顺序改为「环形仪表 → CPU 趋势 → 负载 → 磁盘」；磁盘卡片改成列表，每行显示挂载点、百分比、占比条、已用/总量，`title` 里带文件系统名；新增 `diskRows` 计算属性补百分比，空列表给「未获取到挂载点信息」。
  6. `zh-panels.ts` / `en-panels.ts`：删除 `monitor.disk` / `monitor.systemDisk`，新增 `monitor.disks`（磁盘 / Disks）、`monitor.diskCount`（{count} 个挂载点 / {count} mounts）、`monitor.disksEmpty`。
- 约束与权衡：远端仍靠 GNU `df`（当前 Linux 采集路径已依赖 `/proc`，非 GNU 平台的可移植性不在本次范围）；过滤依赖文件系统/设备名匹配，极端命名（自定义 overlay 名称）可能漏网或多剔；最多 8 条，挂载点特别多的机器会只显示排序靠前的部分（根分区始终在内）。
- 验证：`cargo check --all-targets` 干净；`cargo test --bin myterm` 96 项全过（新增 `df_block_parses_mounts_and_drops_virtual_fs`：udev/tmpfs/usr-overlay 被剔除、结果恰为 `/` `/boot` `/persistent` 且首项数值正确；`df_mount_point_with_spaces_is_kept_whole`：`/mnt/my disk` 不被截断）；本机 `df -B1 -P` 实际输出验证过滤后剩 `/`、`/boot`、`/persistent`；`vue-tsc --noEmit` 对该组件与文案分片无报错。

## 2026-12-12 切换编码后按新编码重放原始输出（不再清屏）
- 背景/动机：上一条切换编码的实现是「清屏 + 给 shell 发 Ctrl+L」，切换后旧画面（含可回看的回滚内容）全部丢失，用户要求切换后能把之前的屏幕内容按新编码重新渲染出来。
- 关键改动点：
  1. `terminal/mod.rs`：`TermState` 新增 `raw_out`（`VecDeque<Vec<u8>>`，按 PTY 原始包保存）+ `raw_out_len`，`feed_bytes` 先 `record_raw` 再 `apply_bytes`；上限 `RAW_REPLAY_LIMIT = 2MiB`，超限整包丢弃最旧的（至少保留最新一包）。
  2. `terminal/mod.rs`：`feed_bytes` 拆成 `feed_bytes`（记录 + 应用）与 `apply_bytes`（原有解码→解析器逻辑），重放与实时共用同一条路径，包切分也与实时一致，清屏帧 / ED3 降级等启发式判定不会因重放而走样。
  3. `terminal/mod.rs`：`set_encoding` 改为「换解码器 → 用 `history` 上限重建同尺寸 Term → 按原包顺序重放 `raw_out` → 丢弃重放产生的 PTY 应答（DSR/DA 不能写回 shell）→ 置脏」；行时间戳不重置，重放后行号连续直接沿用。
  4. `session/mod.rs`：`set_session_encoding` 不再 `clear_screen` + 发 Ctrl+L，只切换编码并重放。
  5. `i18n.ts`：编码项 tooltip 与菜单说明由「只影响之后的输出 / 切换后会自动清屏」改为「切换后整屏按新编码重新渲染」，中英同步。
- 约束与权衡：只保留最近 2MiB 原始输出（每会话常驻上限），更早的回滚历史在切换后不会恢复；重放按当前 grid 尺寸进行，若切换前经历过 resize，重排结果按重放字节重新计算；alt-screen 程序若其进入序列已滑出缓冲，重放后可能落回主屏（长驻 TUI 的场景，2MiB 内通常能覆盖）。内存换能力：每会话最多约 2MiB。
- 验证：`cargo test` 94 项全过（新增 `switch_encoding_replays_previous_screen`：GBK 字节按 UTF-8 为乱码，切到 GBK 后重放得到「你好」且保留同行其它内容）；`vue-tsc --noEmit` 无新增错误（余下 6 条为 `TerminalCanvas.vue` 既有问题）。

## 2026-12-12 状态栏编码菜单点击不弹出（失焦首击不派发 pointerdown）
- 背景/动机：用户反馈点击左下角「编码」没有弹出选择菜单。
- 根因：打开菜单绑在 `pointerdown` 上；实测（应用窗口内加事件日志）WebKitGTK 在窗口失焦后的第一次点击只派发 `mousedown → pointerup → click`，**不派发 `pointerdown`**，处理函数未执行，故既不弹菜单也无报错。另 `currentEncodingName` 中 `find((s) => x.id === id)` 的 `x` 未定义，有活动会话时会抛 ReferenceError（Vue 吞掉后返回 undefined），导致菜单里当前编码永远不打勾。
- 关键改动点：
  1. `StatusBar.vue`：菜单打开改为 `@click.stop`（click 在任何情况下都会派发，含失焦首击）。
  2. `StatusBar.vue`：「点外部关闭」的 window 监听延迟到下一轮事件循环再挂，避免同一次点击自身的 pointerdown（WebKitGTK 下顺序不固定）把刚打开的菜单立刻关掉；关闭时同步摘除监听。
  3. `StatusBar.vue`：`x.id` → `s.id`。
- 约束与权衡：不再依赖 pointerdown，也就不会再出现「首击无反应」；键盘 Enter/Space 打开/Esc 关闭保持不变。
- 验证：在真实运行的 dev 应用里用 xdotool 点击 + 截图确认——失焦后单击即弹出菜单、UTF-8 打勾、点项后菜单关闭、再点可重复打开、点终端空白处关闭。

## 2026-12-12 关于弹窗标语改为「面向多主机的终端工作台」
- 背景/动机：关于弹窗标语原为「VSCode 级终端 IDE」，与产品「面向多主机的终端工作台」的实际定位不符，也不再借用其它产品的类比。
- 关键改动点：`i18n/zh-dialogs.ts` / `i18n/en-dialogs.ts` 的 `dialog.about.tagline` 同步改为「面向多主机的终端工作台」/「A multi-host terminal workspace」。
- 约束与权衡：纯文案改动，只影响关于弹窗首行标语，不涉及逻辑、布局与其它文案。
- 验证：中英分片同一键位同步修改，键数量与其余文案未变（无逻辑改动，未额外跑测试）。

## 2026-12-12 状态栏编码项始终可点击（无会话也弹说明，菜单位置夹在视口内）
- 背景/动机：编码项原先无终端会话时是 `disabled`，点击毫无反馈；菜单坐标也未做视口边界回收，窗口靠右时可能溢出。
- 关键改动点：
  1. `StatusBar.vue`：去掉 `disabled`，无会话时改用弱化样式（`.sb-item-dim`）但保持可点，菜单体内改为提示「当前没有可切换编码的会话」；键盘 Enter/Space 打开、Esc 关闭照旧。
  2. `StatusBar.vue`：菜单坐标按视口夹取（`left` 限在 8 ~ innerWidth-200，`bottom` 至少 8），贴右边或贴底不再溢出。
  3. `StatusBar.vue`：打开方式由 `click` 改为 `pointerdown`，起因是担心其它捕获阶段处理器 `preventDefault` 后 click 不再合成。
- 约束与权衡：`pointerdown` 未覆盖 WebKitGTK「窗口失焦后的首击不派发 pointerdown」，实机表现为点了没反应，已在后续（编码菜单点击不弹出）改回 `@click.stop`；其余两点（去 disabled + 视口夹取）保留。
- 验证：当时实机点击可见菜单弹出与视口夹取生效；首击不弹的问题由后续条目修正并重新复验。

## 2026-12-12 命令历史提示新增「AI 智能提示」方式
- 背景/动机：历史候选只能复用「以前打过的命令」；希望在提示符空闲时，把最近执行的命令与最近的终端输出交给模型，预测下一条最可能输入的命令，并以幽灵文字提示。
- 关键改动点：
  1. `config.rs` / `configStore.ts` / `SettingsPage.vue`：`historyHintMode` 增加 `"ai"`（sanitize 白名单同步，YAML 模板注释补充说明），设置页下拉新增「AI 智能提示」。
  2. `src/ai.rs`：新增 `ai_hint` 命令与非流式短提示词 `HINT_SYSTEM_PROMPT`（只输出一条可直接执行的命令；不确定输出空串；禁止编造路径与破坏性命令）；`sanitize_hint` 去掉代码块围栏、提示符前缀、只保留第一条非空行并限长 300 字符；请求里带最近 10 条命令 + 输出尾部 6000 字符，`max_tokens=64`。
  3. `TerminalCanvas.vue`：`refreshSuggest()` 增加 `hintMode === "ai"` 分支，改走 `refreshAiSuggest()`——仅在「输入行为空 + 光标行像提示符（结尾为 `$ # % > ❯ λ :`）+ 非 alt-screen/非回看/未断开」时，静默 900ms 后请求；返回的命令写入 `aiHint` 并复用幽灵文字渲染（`ghostText` / `updateHintPos`），一次提示符只请求一次，失败或无结果本轮跳过。
  4. 键位沿用既有提示：`→` / `Alt+L` 采用，`Alt+Enter` 采用并执行，`Esc` / `Alt+H` 关闭；AI 模式下 `↑/↓`（含 `Alt+J/K`）不再被「切换候选」拦截，仍交给 shell 翻历史，`Delete`（删除历史条目）对 AI 提示禁用。
  5. 命令提交（`rememberHistoryLine`）时复位 AI 状态并更新最近命令窗口；SSH 重连换绑新 sessionId 时清空窗口；采用提示后清缓存，避免删空输入行又把同一条弹回来。
- 约束与权衡：终端没有 shell integration，提示符就绪只能靠「光标行结尾字符」启发式判断，自定义提示符（结尾不是上述字符）不会出 AI 提示；命令长时间无输出时可能误判为提示符，此时幽灵文字只是展示，采用仍需用户按键，可随时 `Esc` 关闭；未配置 AI 时每次提示符会静默失败一次（不弹错误、不打断输入），同一提示符不重复请求。
- 验证：`cargo test` 93 项全过（新增 `sanitize_hint` 围栏/提示符/超长用例）；`TerminalCanvas.vue` / `SettingsPage.vue` / `configStore.ts` esbuild 语法校验通过；i18n 中英对齐 223/223。无 node 运行时，`vue-tsc` / `vite build` 未跑，需实机确认：切到 AI 提示后停在提示符片刻出现幽灵命令、`→` 采用、提交后重新预测、`↑` 仍能翻 shell 历史。

## 2026-12-12 命令历史提示方式选项去掉括号说明（详情保留在描述里）
- 背景/动机：设置页「命令历史提示方式」三个选项的文案后面各带一段括号说明（如「候选列表（按频度列 5 条）」），与下方本就详述该行为的描述重复，选中项也显得冗长。
- 关键改动点：`i18n.ts` 中英三个选项文案精简为「候选列表 / 幽灵文字 / 无提示」与「Candidate list / Ghost text / No hints」，`settings.historyHint.desc` 的描述保持原样，细节信息不丢。
- 约束与权衡：纯文案改动，仅影响设置页下拉项；选项 value（`list` / `ghost` / `off`）与配置读写一致，不影响已保存的配置。
- 验证：中英同步修改且键位一致（无逻辑改动，未额外跑测试）。

## 2026-12-12 状态栏编码可点击切换（按会话独立，切换后自动清屏重绘）
- 背景/动机：左下角编码原本只是只读状态；希望点击即可切换当前终端内容的显示编码（GBK/Big5 等），且切换后旧画面不能继续留着乱码。
- 关键改动点：
  1. `terminal/mod.rs`：`TermState` 增加 `decode_encoding` 与 `encoding_rs::Decoder`；`feed_bytes` 在非 UTF-8 时先把字节转码成 UTF-8 再喂 VT 解析器，解码器跨 read 保持状态（多字节字符被拆到两次 read 之间也不会乱码）；新增 `set_encoding` / `encoding_name`。
  2. `session/mod.rs`：`SessionRegistry::set_encoding` 按会话切换（每个会话各有独立 `TermState` 和解码器，互不影响）；新增 `set_session_encoding` 命令，切换成功后调 `clear_screen` 清可见区与回滚历史，再向 PTY 发 Ctrl+L（0x0C）让 shell 按新编码重绘提示符，避免停在空白画面。
  3. `StatusBar.vue`：编码项改为文字按钮，点击向上弹出 fixed 菜单（UTF-8 / GBK / GB18030 / Big5 / Shift_JIS / EUC-JP / EUC-KR / Windows-1252），当前编码打勾，点击外部或 Esc 关闭；无真实终端会话（设置页 / 群发视图）时禁用。
  4. `sessionStore.ts`：新增 `encodingOverrides`（sessionId → 编码名，仅内存态）与 `setEncodingOverride`，状态栏据此显示切换后的值，优先于后端会话元数据。
  5. `Cargo.toml` 增加 `encoding_rs` 依赖；i18n 中英补充按钮 tooltip、禁用态与菜单文案。
- 约束与权衡：原始 PTY 字节未留存，历史画面无法真正重解码，因此切换采取「直接清屏 + 让 shell 重绘」；重复选择当前编码也会清屏重绘，可当作刷新用。只改变显示侧解码，输入仍按 UTF-8 写 PTY（GBK 控制台下输入中文仍可能不被识别，需要时再补输入转码）。
- 验证：`cargo test` 92 项全过（含新增 GBK 字节跨 read 拆包的转码用例）；`StatusBar.vue` / `sessionStore.ts` esbuild 语法校验通过；i18n 中英对齐 222/222。

## 2026-12-12 主机列表折叠方向改为「从下向上收拢」
- 背景/动机：会话管理面板「主机列表」分区点击收起时，只是把可见窗口从底部裁掉、内容原地不动，方向感反了；期望收起时内容跟着往上收，展开时自上向下落回。
- 关键改动点：
  1. `SessionPanel.vue`：主机列表的 `GroupTree` 外包一层 `.sp-fold`（挂在原有滚动容器 `.sp-list` 内，拖拽放置的 `dragover/drop` 仍在外层，不受影响）。
  2. `.sp-fold` 增加 `transform` 过渡：收起时 `translateY(max(-40px, -50%))`，与原有的 `grid-template-rows` 1fr→0fr 高度过渡同步；展开时落回 0。位移取 `max(-40px, -50%)`：长列表最多上移 40px，短列表按自身一半高度，避免长列表位移过大像被甩出去。
  3. `prefers-reduced-motion` 下同步关闭该过渡，保持无动画。
- 约束与权衡：只改「主机列表」分区（用户指定）；「连接列表」收起后标题会贴到侧栏底部、整体位置下移的 FLIP 语义不同，未改动。裁剪仍由滚动容器负责，没有给分区加 `overflow: hidden`，避免影响其它浮层。
- 验证：改动仅为模板新增一层包裹 + CSS 过渡，脚本未变；无 node 运行时无法跑 `vite build`，需实机确认收起/展开的滑动方向与位移幅度（长列表 40px 上限是否合适）。

## 2026-12-12 状态栏「群发」状态改为可点击按钮（与 AI 模式按钮同款）
- 背景/动机：群发状态原先只是静态文字，看不出可以操作；希望和上一条新增的 AI 模式按钮一样具备按钮外观与点击行为。
- 关键改动点：
  1. `StatusBar.vue`：群发状态由 `span.sb-item` 改为 `button.sb-btn`，与 AI 模式按钮共用按钮样式；群发中时用 warning 描边（`.sb-bc-on`），AI 模式仍用 accent（`.sb-ai-on`）。
  2. 点击行为：未群发 → 打开「选择群发目标」弹窗（与会话面板新建群发同一入口）；群发中 → 切换到群发视图 tab（`pane.openBroadcastTab`，已有则激活并刷新目标数标题）。
  3. 刻意不做「再点一次结束群发」：多机同时写入被误点终止的代价大，结束仍走关闭群发 tab / 群发视图内关闭（关闭 tab 会 `clearBroadcastTargets`）。
  4. 样式类泛化：`.sb-ai` → `.sb-btn`、`.sb-ai-icon` → `.sb-icon`；删除不再使用的 `inBroadcast` 与 `.sb-item.sb-on`。
  5. i18n 中英新增 `statusBar.broadcastTip`、`statusBar.broadcastTipOn`（后者带目标数占位 `{count}`）。
- 验证：`StatusBar.vue` 的 `<script setup>` 经 esbuild 语法校验通过；i18n 中英键对齐 218/218 无单边缺失。实机确认：未群发时点击弹出目标选择、群发中点击切到群发视图、按钮描边颜色随状态变化。

## 2026-12-12 AI 模式支持数据目录下的自定义技能（skills/）
- 背景/动机：希望像其它 AI 工具那样，在存放配置文件的目录里放技能说明，AI 模式自动遵循；原先提示词完全写死，用户无法扩展。
- 关键改动点：
  1. 新增 `src/skills.rs`：扫描数据目录（默认 `~/.myterm/`，便携模式为 exe 同级）下 `skills/`，支持 `<name>/SKILL.md`（Agent Skills 标准，含 YAML frontmatter 的 `name` / `description`）与单文件 `<name>.md` 两种布局；无 frontmatter 时整篇当正文，name 缺省取目录名/文件名。
  2. `ai.rs`：`build_messages` 增加技能段落参数，`ai_chat` 每次请求重新扫描目录并拼到系统提示词末尾（`[可用技能]` 段，声明技能与输出规则冲突时以输出规则为准）；读取失败降级为空，不影响对话。
  3. 上限与安全：按名称排序取前 20 个技能，单技能正文 4000 字符、注入总量 12000 字符，按字符截断（不切坏多字节字符）并追加「已截断」提示；空描述且空正文的文件跳过。
  4. `main.rs` 注册 `mod skills`；README「配置与数据」补充 `skills/` 行、目录约定与示例 SKILL.md。
- 约束与权衡：技能内容全量注入（有上限）而非按需读取——MyTerm 的 AI 只有「生成命令」能力、没有读文件工具，无法做真正的渐进披露；因此技能规模大时会占用 token，故设总上限。当前只作用于 AI 模式对话，不改 git 提交信息生成。
- 验证：`cargo test --offline skills::` 4 项全过（frontmatter 解析、无 frontmatter 兜底、缺失目录、超长截断）；`cargo test --offline ai::` 15 项全过（构建消息签名变更后历史/上下文裁剪用例不受影响）。

## 2026-12-12 状态栏新增「AI 模式」点击入口（快捷键之外的显式按钮）
- 背景/动机：进入 AI 模式原先只有快捷键（默认 `Alt+I`），入口隐蔽、新用户发现不了，需要一个常驻可点的按钮。
- 关键改动点：
  1. `StatusBar.vue` 右侧新增 AI 模式按钮：常驻显示，开启时用 accent 描边并显示「AI 模式 · 已开启」；点击 `ai.toggle(pane.activeSessionId)`，同一会话再点即退出，切到别的会话点击则切到该会话。
  2. 可用性守卫与快捷键一致：`activeTabKind === "terminal"` 且有会话才可点（设置页 / 群发视图禁用，tooltip 说明原因）。
  3. 焦点：进入后 `TerminalCanvas` 的 `watch(aiActive)` 会把焦点交还终端 IME 承载层，点完按钮可直接打字，不需要再点回终端。
  4. i18n 中英新增 `statusBar.aiMode|aiModeOn|aiModeTip|aiModeDisabled`。
- 约束与权衡：按钮放在全局状态栏（作用于当前活动会话），与快捷键共用同一个 `ai.toggle` 入口，不引入「只在某个 pane 生效」的新状态；快捷键默认值不变，仍在设置页可改。
- 验证：改动的前端 Vue `<script setup>` 经 esbuild 语法校验通过；i18n 中英键对齐（216/216，无单边缺失）。实机确认：点按钮进入 AI 模式后可直接输入、再点一次退出、设置页与群发视图下按钮置灰。

## 2026-12-12 子标签快捷键改为 Ctrl+←/→（修复 Ctrl+PgDn/PgUp 不生效）
- 背景/动机：上一版子标签默认绑定 `Ctrl+PgDn` / `Ctrl+PgUp` 实测不生效；按用户要求改成 `Ctrl+Right` / `Ctrl+Left`。
- 根因：配置里写的是 `PgDn` / `PgUp`，而键盘事件的 `e.key` 归一化结果是 `PageDown` / `PageUp`，`comboMatches` 按归一化串比较时永远不相等——上一版默认值里还有 `Ctrl+Tab`（主标签改绑后仍匹配）把问题掩盖了。
- 关键改动点：
  1. `config.rs` / `configStore.ts`：`nextTab` / `prevTab` 默认值改为 `Ctrl+Right` / `Ctrl+Left`，注释与 config.yaml 模板同步。
  2. 迁移：`sanitize` 的旧默认值列表加入第二代默认（`Ctrl+PgDn` / `Ctrl+PgUp`），与第一代 `Ctrl+Tab,Ctrl+PgDn` / `Ctrl+Shift+Tab,Ctrl+PgUp` 一样整串命中即替换；用户自定义组合仍原样保留。
  3. `shortcuts.ts` 的 `KEY_NAMES` 增加 `PgDn→PageDown`、`PgUp→PageUp` 别名：用户手写这两种简写也不会再静默失效（保留兼容，不改默认键位）。
  4. README 键位表与 `docs/KEYMAP.md` 同步为 `Ctrl+Right` / `Ctrl+Left`。
- 约束与权衡：`Ctrl+←/→` 在 shell 里是 readline 的按词移动，被全局快捷键占用后终端内不可再用（用户明确要求，可在设置里改成别的组合）；`PgDn/PgUp` 只是别名修复，不再作为默认键位。
- 验证：`cargo test --offline config::` 10 项全过（迁移用例覆盖两代默认值）；改动的前端 TS 经 esbuild 语法校验通过；设置页读配置渲染、无需 i18n 改动。实机确认：`Ctrl+Right` / `Ctrl+Left` 在当前主机内切换会话标签。

## 2026-12-12 git 提交信息支持自定义格式模板（可追加 [功能号]）
- 背景/动机：希望像 VSCode 的提交信息插件那样自定义 AI 生成的 commit message 格式，典型需求是在信息末尾追加方括号功能号（工单号）。
- 关键改动点：
  1. 配置：`AiConfig` 新增 `commitFormat`（模板，默认 `{msg}`）与 `commitIssue`（默认功能号，默认空）；Rust `config.rs` 的 serde 默认值、`sanitize`（去首尾空白、格式留空回落 `{msg}`）、config.yaml 带注释模板与 `format!` 参数同步。
  2. `gitAiStore.ts` 新增纯函数 `formatCommitMessage(message, format, issue)`：`{msg}`=AI 信息、`{id}`=功能号；模板缺 `{msg}` 时视为前缀并把信息追加其后；功能号为空时删掉占位残留的空括号（`{msg} [{id}]` → `{msg}`）并压缩多余空格；`generate()` 用它拼装后再写回终端，`-m` 的值仍是拼装后的完整串。
  3. 气泡：`needsIssue` 计算属性判断模板是否用到 `{id}`，用到才显示「功能号」输入框（预填设置默认值、回车直接生成），`prompt()` 每次从设置默认值起步、`settle()` 复位，避免带上一次改过的工单号。
  4. 设置页 AI 分组新增「提交信息格式」「默认功能号」两行（含示例占位符）；i18n 中英补齐 `settings.ai.commitFormat.*`、`settings.ai.commitIssue.*`、`gitai.toast.issue|issuePlaceholder`。
- 约束与权衡：格式化在前端完成，后端仍只负责生成单行信息，`-m` 的转义/引号规则不变；默认 `{msg}` + 空功能号等价于现有行为，老配置无需迁移；功能号不跨次沿用，防止误带上一张工单的号。
- 验证：`cargo test --offline config::` 10 项全过（新增格式空白回落与功能号去空白断言，YAML 模板中的花括号已按 `format!` 规则转义）；改动的前端 TS / Vue `<script setup>` esbuild 语法校验通过；i18n 中英键对齐无单边缺失；环境无 node 运行时，`vue-tsc` / `vite build` 未执行，需实机确认：填写 `{msg} [{id}]` 后气泡出现功能号输入、生成结果为「信息 [功能号]」、功能号留空时只保留信息。

## 2026-12-12 Activity Bar 可停靠窗口左右侧（dock 空白处右键切换）
- 背景/动机：dock（活动栏 icon 竖条）原先固定在窗口最左，希望能在空白处右键选「靠左 / 靠右」，靠右时整条 icon 栏布局到窗体右侧。
- 关键改动点：
  1. `panelStore.ts` 新增内存态 `activityBarSide`（`left` 默认 / `right`）与 `setActivityBarSide`；`dockSideFromX` 不再硬编码左侧 48px，改为「活动栏可见时从停靠侧扣掉 48px」，拖拽面板换栏的命中区域与真实布局保持一致。
  2. `App.vue`：新增 `activityBarOnLeft` / `showRightCluster` 计算属性；活动栏按停靠侧渲染在左卡片（`[ActivityBar][seam][主侧栏]`）或右卡片（`[辅助侧栏][seam][ActivityBar]`，icon 栏落在窗口最右缘）；右侧卡片仅含活动栏时补一条静态分割条留白（与左侧同样处理），主区 `flush-right` 判断改用 `showRightCluster`。
  3. `ActivityBar.vue`：根节点右键（仅空白区域，icon 上不响应）弹出 Teleport 到 body 的小菜单，两项「靠左停靠 / 靠右停靠」当前侧打勾；点击菜单外或 Esc 关闭，渲染后按视口边界回收坐标避免贴边裁切；样式用独立的非 scoped 块（`act-ctx-*`）。
  4. i18n 新增 `activityBar.dock.title|left|right`（中英各 3 键）。
- 约束与权衡：只移动 icon 栏本身，不改变各面板自身的 `dockSide`（点击主侧栏 icon 仍打开左侧卡片），避免把左右栏宽度、拖拽分割条与面板归属一起翻转；与 `showActivityBar` 等布局开关一致，停靠侧仅内存态、不写入 config.yaml，重启回到靠左。
- 验证：改动的前端 TS / Vue `<script setup>` 经 esbuild 语法校验通过；i18n 中英键对齐无单边缺失；环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行，需实机确认：右键空白处弹菜单、靠右后 icon 栏位于窗口最右且与辅助侧栏同卡片、仅 icon 栏时主区与卡片间留白正常、拖拽面板换栏命中区域正确。

## 2026-12-12 标签切换拆成主标签 / 子标签两组快捷键（Ctrl+Tab 切主机，Ctrl+PgDn 切会话）
- 背景/动机：原先 `Ctrl+Tab` 只是把所有 pane 的终端标签展平后逐个切，语义上既不是标题栏的主机标签，也不完全是 pane 内的子标签；希望 `Ctrl+Tab` 切「主标签」（标题栏按主机分组的标签页），另用一组键切「子标签」（当前主机内的会话标签），且两组键都能在设置里改。
- 关键改动点：
  1. `paneStore.ts`：`stepTab` 的切换范围收窄为「当前主机分组」（`hostTabGroups` 中 `activeHostKey` 对应组的标签，分屏时同主机跨 pane 的标签一并计入），组内只有一个标签时不做任何事，避免看起来越权切到别的；新增 `stepHostTab` 与导出 `nextMainTab` / `prevMainTab`，按标题栏分组顺序循环并复用 `activateHost`（回到该主机最近激活的会话，与点击标题栏标签同一条路径）。
  2. `App.vue` 全局快捷键新增 `nextMainTab` / `prevMainTab` 命中分支（先于子标签判断），继续 `preventDefault + stopPropagation` 拦在终端之前。
  3. `config.rs` / `configStore.ts`：`ShortcutConfig` 新增 `nextMainTab` / `prevMainTab`（默认 `Ctrl+Tab` / `Ctrl+Shift+Tab`），`nextTab` / `prevTab` 默认改为 `Ctrl+PgDn` / `Ctrl+PgUp`；config.yaml 模板与注释同步新增两行。
  4. 旧配置迁移：`AppConfig::sanitize` 只在 `nextTab` / `prevTab` 整串仍等于旧默认值（`Ctrl+Tab,Ctrl+PgDn` / `Ctrl+Shift+Tab,Ctrl+PgUp`）时替换为新默认，用户自定义过的组合原样保留（由设置页冲突提示兜底）；`ConfigState::load` 检测到快捷键被迁移后立即回写 config.yaml，避免每次启动重复迁移。
  5. `shortcutConflicts.ts` 的 `SHORTCUT_KEYS` / `NAME_KEYS`、`statusTips.ts` 的 `APP_TIP_LABELS` 补齐两项；i18n 中英新增 `settings.shortcut.nextMainTab|prevMainTab.*` 与 `tips.app.nextMainTab|prevMainTab.*`，并把 `nextTab` / `prevTab` 的名称与说明改成「子标签 / 当前主机内的会话标签」。
- 约束与权衡：未采用裸 `Shift+Tab` 作子标签键——终端里它是反向补全（`ESC[Z`），全局占用会让 shell 里彻底失效，改为沿用原有的 `Ctrl+PgDn` / `Ctrl+PgUp`；子标签只在当前主机内循环，单会话主机下按键无反应属预期（跨主机是主标签的职责）；用户若手改过含 `Ctrl+Tab` 的自定义组合不会被强制迁移，设置页会标红冲突。
- 验证：`cargo check`、`cargo test config::`（含新增 `sanitize_migrates_legacy_tab_shortcuts`，10 个用例全过）通过；改动的前端 TS / Vue `<script setup>` 经 esbuild 语法校验通过，i18n 中英键对齐 896/896（无单边缺失）；环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行，需实机确认：Ctrl+Tab 在主机间切换并回到上次会话、Ctrl+PgDn/PgUp 在当前主机内换会话、设置页两组键位可改并即时生效。

## 2026-12-12 git commit 时的 AI 辅助：拦截回车 + 右下角气泡生成提交信息
- 背景/动机：写 `git commit` 时经常要临时想提交信息，配置了 AI 后希望有更顺手的入口；但又不希望每次提交都被打扰——只要成功用过一次，就不再自动提示。
- 关键改动点：
  1. 新增 `src/git_ai.rs` + Tauri 命令 `ai_git_commit_message`：本地会话用 `std::process::Command`（`spawn_blocking`）在会话目录跑 `git -c core.quotepath=false diff --staged --no-color --no-ext-diff`；SSH 会话复用底层 russh Handle 开独立 exec channel（`cd -- '<cwd>' && git diff …`），按 512KB 上限收集 stdout；命令带 `-a/--all` 时改读 `git diff HEAD`；diff 按 1.2 万字符截断后连同专用系统提示词交给既有 `ai::request_chat`（`api_key` / `request_chat` 提为 `pub(crate)`），只返回清洗过的一行提交信息（去代码围栏/引号、只留首行）。
  2. 新增 `stores/gitAiStore.ts`：`isGitCommitCommand` 判定「行尾是不带 `-m/-F/--no-edit` 等信息的 `git commit`，且后面不跟 `&&/;/|`」；`shouldPrompt` 再叠加「`gitAiHintSeen` 未置位、AI 已配置（`baseUrl`/`model` 非空，云端地址还要求已存 API Key，本地地址允许无 Key）、当前无气泡」；`generate()` 读 diff → 生成信息 → 先发 `\x03` 清行再写 `git commit -m '…'` 回车（按 shell 类型选引号：POSIX 单引号 / PowerShell `''` / cmd 双引号），成功后置 `gitAiHintSeen = true`；`runOriginal()` 只补发回车，保证被拦截的回车最终一定有结局。
  3. `TerminalCanvas.vue`：在 `onKeydown` 的裸回车路径（`RESERVED` 之后）加拦截——命中时 `preventDefault`、不向 PTY 写任何字节，记下命令/会话/shell 并弹气泡；气泡开着时同一会话再按回车＝直接执行原命令；`resolveCdBase()` 异步补齐 cwd 供后端读 diff；`i18n` 新增中英各 7 个键。
  4. 新增 `components/GitAiToast.vue`：复用 `ShortcutConflictToast` 的右下角定位（`right:16px; bottom:46px; z-index:2000`）与 `--ui-font-size` 字号体系，提供「AI 生成提交信息 / 直接执行 / ×（关闭并执行原命令）」、生成中与错误重试态；气泡**不自动消失**，避免用户离开时自动补发回车意外提交；`App.vue` 挂载。
  5. `config.rs` / `configStore.ts` 新增持久化字段 `gitAiHintSeen`（默认 false，config.yaml 模板同步注释），由 configStore 的既有防抖写盘持久化。
- 约束与权衡：只在「用户手敲回车」时拦截，历史↑召回后直接回车、快捷命令/粘贴执行都不触发（拿不到可靠的行首边界）；被拦截后原命令暂留 shell 输入行，关气泡即补发回车，AI 路径用 Ctrl+C 清行避免用户期间改行导致退格数错位；只用 `-m` 单行信息，正文/多段提交信息不支持；远端 exec 依赖登录 shell 支持 POSIX 语法；`--amend` 只读暂存区，暂存区为空时会提示先 add。
- 验证：`cargo check` 通过、`cargo test git_ai::` 3 个单测（清洗/截断/引号）通过；改动的前端文件用 esbuild 做语法校验、Vue `<script setup>` 抽取校验通过；用 WebKitGTK + 真实组件样式离线渲染浅色/深色两套主题确认气泡排版、按钮层级、错误行与长文本换行正常。环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行，需实机确认：本地与 SSH 两种会话生成提交信息、Ctrl+C 清行后执行、二次回车直接执行、用过一次后不再弹出。

## 2026-12-12 添加主机弹窗认证行：下拉高度与输入框对齐 + 保存密码按钮移到输入框左侧
- 背景/动机：认证方式下拉（密码/密钥）与密钥下拉都比同排输入框高一截，切换密码/密钥时弹窗高度还会跳 3px；密码框里的「保存为凭据对」软盘按钮常驻在输入框右内侧，挤占输入区域，且选中已管理密码时本就不该出现。
- 关键改动点：
  1. `NewHostDialog.vue` 样式：认证行两个 `<select>` 改自绘外观（`-webkit-appearance/appearance: none`，箭头用 `--fg-muted` 两段线性渐变绘制，右侧留 24px 并加 `text-overflow: ellipsis`），高度统一 `calc(var(--ui-font-size) + 13px)`；再补 `line-height: calc(var(--ui-font-size) + 1px)`，让行盒落在内容盒内——否则列向 flex 的自动最小高度会把下拉顶到 29px（显式 `height` 被忽略），切认证方式时弹窗跟着变高。
  2. `.auth-key-select` 去掉 `flex: 1`：它所在的 `.auth-key-body` 是列向 flex，`flex: 1` 作用在主轴上会把下拉撑高；宽度交给默认 stretch 铺满。
  3. 保存按钮 `.pw-cred-toggle` 由输入框内右侧（`right: 51px`）移到左内侧（`left: 3px`），显隐改为新增计算属性 `showSaveCredToggle`＝「未选中已管理密码且有密码输入」；输入框新增 `has-save` 类（`padding-left: 30px` 让出图标位），右侧内边距从 76px 收到 52px（只剩明文切换与已存密码下拉两个按钮）。
- 约束与权衡：选中已管理密码时保存按钮彻底隐藏，此时保存仍按原逻辑把输入框内容回写该凭据（`pickCredential` 会置 `savePasswordAsCredential = true`），只是不再有手动关闭回写的入口；编辑历史 `key_inline` 主机时下拉下方的提示行仍会占一行（比密码模式高 16px），属存量兼容提示，未改动。
- 验证：用 WebKitGTK 2.52 + 真实 `side-panel-shared.css` / 组件样式 / 打包字体离线渲染该行，实测密码行 26px、密钥行 26px（修复前密钥行 29px），并截图确认箭头绘制、文字不裁切、四种状态（空 / 有输入 / 已选凭据 / 密钥）行高一致且图标不压文字；环境无 node 运行时，`vue-tsc` / `vite build` 未执行，需实机确认主题配色下的箭头与按钮观感。

## 2026-12-12 快捷键冲突检测：设置页行内标记 + 启动右下角气泡
- 背景/动机：快捷键写错或与别的动作重复时按键静默失效，用户无从判断。希望在设置页能直接看出冲突，启动时也有一次集中提醒。
- 关键改动点：
  1. 新增 `lib/shortcutConflicts.ts`：把可配置项（`config.shortcuts.*`）与固定项（`Ctrl+B` / `Ctrl+Alt+B` / `Ctrl+Shift+B` / `Alt+F1` / `Alt+T`、Dock 图标 `Alt+Shift+*`）统一成条目，逐个用 `splitCombos` + `normalizeCombo` 归一化后登记，同一组合键被 ≥2 个条目占用即判为冲突（同一条目内重复书写不算）；导出 `SHORTCUT_KEYS` / `buildShortcutEntries` / `detectShortcutConflicts`。
  2. `SettingsPage.vue`：11 个快捷键行改为按 `SHORTCUT_KEYS` 的 `v-for` 渲染（原来 11 段重复模板块），冲突行的输入框加 `is-conflict`（红框红字），下方逐条显示「{组合键} 已被「{动作名}」占用」；分区顶部在有冲突时显示汇总条数与涉及组合键，并说明「重复绑定只有先匹配的生效；被系统/其他软件抢占的组合键不会传到应用，无法自动检测」；AI 分区的 `aiMode` 输入同样标记。
  3. 新增 `components/ShortcutConflictToast.vue`：`cfg.loaded` 后检查一次，有冲突才在右下角弹出气泡（列出冲突组合键、12 秒自动淡出、可 × 关闭），点「去设置」打开设置并定位到「快捷键」分类（`panel.pendingSettingsSection` + 设置页 `watch` 消费，避免依赖延时）。
  4. `i18n.ts` 新增 13 对键（冲突提示 4 + 固定项名称 5 + 启动气泡 4）；`App.vue` 挂载气泡组件。
- 约束与权衡：只能检测应用内静态重复绑定——系统级或第三方软件抢占的组合键根本不会传进 WebView，无法自动感知，界面文案已明确说明；气泡只在启动时检查一次，之后改键的即时反馈交给设置页行内标记，避免边输入边弹窗；默认配置（`Ctrl+Shift+P` / `Ctrl+W,Alt+Q` / `Alt+Shift+*` 等）之间无重复，正常启动不会误报。
- 验证：`esbuild` 语法校验（12 个文件）、模板引号 / `{{ }}` 配平、i18n 中英键对齐（missing 0、zh/en 仅各自为空集）全部通过；环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行，需实机确认：手工制造重复绑定后红框与行内提示、启动气泡与「去设置」跳转、默认配置下不误报。

## 2026-12-12 设置标签页恢复「整页显示」逻辑：收起两侧栏、只复用标题栏顶层标签
- 背景/动机：上一版把设置做成了 pane 子标签栏里的普通 tab，与终端并排、两侧栏常驻，和原先「设置画面整页显示」的观感不一致。要求：设置画面显示时不显示侧栏，只复用标题栏顶层标签，设置不需要子标签。
- 关键改动点：
  1. `panelStore.ts`：新增 `watch(pane.activeTabKind)`——进入设置（`settings`）时记录 `showLeftSidebar/showRightSidebar` 并双双收起，退出（切回终端 / 关闭设置 tab）时按快照恢复，与旧 `mainPage` 的行为一致；「活动会话变空自动收起侧栏面板」的 watch 在设置期间直接跳过，保留各面板的 active 状态，退出后侧栏内容原样回来；`selectPanel` 点侧栏面板时若正显示设置画面，先切回同 pane 的非设置 tab（没有则关掉设置 tab）再展开侧栏，避免设置画面与侧栏并存。
  2. `PaneView.vue`：`barTabs` 过滤掉 `kind === "settings"` 的 tab（设置不占子标签栏），新增 `showTabBar`——活动 tab 为设置时整条子标签栏隐藏，设置画面铺满主区；设置 tab 仍留在 pane 树里，入口与关闭都走标题栏顶层「设置」标签（`HostTabs`，× 关闭 / Ctrl+W）。
  3. `docs/PROMPT_TEMPLATE.md` 的面板说明同步为「tab 型面板复用标题栏顶层标签、显示期间收起两侧栏」。
- 约束与权衡：不做「关闭设置 tab 时顺带恢复侧栏」之外的状态机，侧栏恢复只依赖进入前的快照；设置画面显示期间显式点侧栏图标或切右侧栏开关仍可强制显示侧栏（用户主动操作优先）；设置 tab 隐藏子标签栏后，同 pane 其他终端标签暂时不可见，可通过标题栏主机标签切回。
- 验证：改动文件经 `esbuild` 语法校验与模板引号 / `{{ }}` 配平检查通过；环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行，侧栏收起与恢复、顶层标签切换需实机确认。

## 2026-12-12 设置页改为主区里的普通 tab（去掉页面自带关闭按钮）
- 背景/动机：设置此前是「主区整页」模式（`panelStore.mainPage`），打开时整页替换终端、期间收起两侧栏，且页面右上角自带 ×，与终端标签栏的交互不一致。希望设置就像普通标签页一样参与 tab 切换，关闭统一走标签栏的 ×。
- 关键改动点：
  1. `paneStore.ts`：`TermTab.kind` 增加 `"settings"`；新增 `openSettingsTab()`（在活动 leaf 建 `id = "settings-view"` 的设置 tab 并激活，已存在则只激活；树为空时先建根 leaf），新增 `SETTINGS_HOST_KEY` 供标题栏分组使用；`hostKeyOf` / `hostTabGroups` / `activeHostId` 纳入设置分组；关闭/批量关闭会话的判断由「非 broadcast」改为「kind 为 terminal」，设置 tab 不会被当成会话去调 `close_session`，也不清钉住快照；新增 `activeTabKind` 计算属性（`activeTabIsBroadcast` 基于它）。
  2. `panelStore.ts`：`Panel.openIn` 的 `"page"` 改为 `"tab"`，删除 `mainPage` 与 `sidebarVisibleBeforePage` 快照；`selectPanel` 对 tab 型面板改为调用 `pane.openSettingsTab()` 并直接返回（不 toggle、不再收起两侧栏）；`activeLeft/RightPanel`、`dockPanel` 改用 `openIn !== "tab"` 过滤；`hasTerminalContent` / `monitorTarget` 只看 `activeSessionId`。
  3. `PaneView.vue`：设置 tab 作为普通标签渲染（齿轮图标 `NERD.gear`、标题取 `t("settings.title")`、图标色用 `--accent`）；`pane-body` 内 `kind === "settings"` 时渲染异步加载的 `SettingsPage` 并沿用 `v-show` 切换；开启「主机子标签栏」时设置 tab 始终保留可见；右键菜单对设置 tab 禁用「重命名 / 复制会话」，加号按钮（新建会话）在设置 tab 下置灰；关闭 tab 只对终端会话调 `close_session`。
  4. `SettingsPage.vue`：删除右上角关闭按钮、`close()`、Esc 关闭监听与相关样式，标题行只留页面标题；根容器由 `height:100%` 改为 `flex:1 + min-height:0` 以适配 pane 内容区。`MainArea.vue` 移除 `mainPage` 整页分支与 `SettingsPage` 异步导入；`HostTabs.vue` 为设置分组提供齿轮图标与固定文案；`ActivityBar.vue` 的禁用提示改用 `pane.activeTabKind`；`App.vue` 的 AI 模式快捷键在设置 tab 激活时同样跳过；`commands.ts` 的「关闭标签」统一走 `pane.closeActiveTab()`（此前按 `activeSessionId` 反查，视图 tab 关不掉）。
- 约束与权衡：设置 tab 无对应后端会话，关闭它只关前端标签；`Ctrl+,` / 活动栏齿轮 / 标题栏菜单 / 命令中心 / X11 缺失弹窗 / 新建主机「去凭据」等入口仍统一走 `panelStore.selectPanel("settings")`，只是落入 tab 分支，重复触发只激活已有 tab（不会开出第二个设置）；标题栏主机标签里设置独立成组（与群发视图一致），点击可切回、× 关闭该 tab；设置 tab 激活时没有活动会话，因此依赖终端的侧栏面板按既有规则自动收起。
- 验证：改动文件经 `esbuild` 语法校验（19 个文件）与模板引号 / `{{ }}` 配平检查全部通过；i18n 中英键对齐 868/868、删除已无引用的 `settings.close`、把 `activityBar.needTerminalFromSettings` 文案改为「设置标签页」；环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行，设置 tab 的拖动分屏、子标签模式与 Esc/Ctrl+W 关闭需实机确认。

## 2026-12-12 标题栏左上角改为下箭头应用菜单（替代应用 logo）
- 背景/动机：左上角原先是一枚应用 logo 图片，只能点开「关于」，信息密度低；希望改成 Chrome 左上角那种下箭头，点开一个小菜单。
- 关键改动点：`TitleBar.vue` 把 `<img class="tb-logo">` 换成内联 SVG 下箭头按钮（26×26 常驻 7px 圆角底色 `color-mix(in srgb, var(--fg) 10%, transparent)` + `var(--hover)` 回退，平时就能看出是按钮；hover / 展开加深到 16% 并提亮箭头，展开时箭头旋转 180°），点击展开下拉面板，含 命令中心（`myterm:open-command-center` 事件，等价 Ctrl+Shift+P）/ 设置（`panelStore.selectPanel("settings")`）/ 分隔线 / 关于 MyTerm / 退出 MyTerm（复用标题栏既有的 `close()`）；菜单项右侧显示快捷键提示，面板用 `--bg-elevated` + `--border` + 圆角与阴影，跟随主题与界面字号；点击面板外部（`pointerdown` 捕获阶段）或按 Esc 关闭，Esc 在捕获阶段 `stopPropagation`，避免同一次按键被终端或命令中心继续处理；`i18n.ts` 新增 `titleBar.menu` / `menu.commandPalette` / `menu.settings` / `menu.quit` 四个键（中英各一份，「关于」复用 `titleBar.about`）。
- 约束与权衡：`.titlebar` 原本就因 `backdrop-filter` 形成层叠上下文，注释里已把整体 `z-index` 提到 100，下拉面板用 200 即可盖住侧栏；菜单不接管焦点，避免抢走终端键盘焦点；应用 logo 图片仍保留给「关于」弹窗与欢迎页使用，`public/app-icon.png` 未删除。
- 验证：`TitleBar.vue` 的 script 块经 `esbuild` 语法校验通过，模板属性引号与 `{{ }}` 配平检查通过，全库 `t()` 键引用无缺失；环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行，菜单弹出位置与主题配色需实机确认。

## 2026-12-12 设置页导航对调「快捷键」与「系统集成」，双击行为选项改称「复制会话」
- 背景/动机：设置页分类里「快捷键」夹在 X11 与 AI 之间、而「系统集成」在最后，常用项位置偏浅；另外双击行为的默认选项写作「复制开新 tab」，不如「复制会话」贴切。
- 关键改动点：`SettingsPage.vue` 的 `SECTIONS` 与模板区块同步调整为 外观 → 主题 → 终端 → 连接 → X11 转发 → 系统集成 → AI 助手 → 快捷键（整块平移，绑定、样式与保存逻辑未动）；`i18n.ts` 的 `settings.tabDoubleClick.duplicate` 中文改为「复制会话（默认）」、英文改为 `Duplicate session (default)`。
- 约束与权衡：滚动联动直接读 `SECTIONS` 顺序与 `[data-section]` 的 DOM 顺序，两处保持一致即可，无需额外映射；配置字段 `tab_double_click_action` 与取值 `duplicate/rename/none` 不变，已有配置不受影响；tab 右键菜单里的「复制标签页」保持原样。
- 验证：改动 `.vue` 的 script 块经 `esbuild` 语法校验通过，模板属性引号与 `{{ }}` 配平检查通过；环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行，导航高亮与滚动定位建议实机确认。

## 2026-12-12 前端中文文案全量接入 i18n（除注释与终端输出）
- 背景/动机：上一期只覆盖主界面外壳与设置页，功能面板、对话框、命令中心、状态栏轮播提示、终端右键菜单、AI 模式与 store 内提示仍是写死中文，英文界面下中英混杂。本期把前端剩余的用户可见文案全部改为 `t()` 取值。
- 关键改动点：
  1. `frontend/src/lib/i18n/` 新增四组中英分片：`panels`（309 键：会话/分组树/搜索/命令历史/快速命令/SSH 密钥/资源监控/数据摆渡/摆渡浏览与冲突弹窗/SFTP）、`dialogs`（280 键：新建与编辑主机/关于/X11 缺失/广播目标/广播条与广播视图/主机标签栏/命令中心/状态栏轮播）、`terminal`（62 键：PaneView 标签栏与右键菜单、TerminalCanvas 右键菜单/AI 模式画布/断线与启动提示）、`stores`（30 键：会话与 tab 命名、AI 错误、数据摆渡 notice、快速命令种子数据、本地环境分组显示名）；`i18n.ts` 由内联字典改为 `baseZh/baseEn` + 各分片合并，键总数 865，中英一一对应。
  2. 会随状态变化的文案改为「存键、渲染期取值」：`lib/statusTips.ts` 的提示由 `text/long/scene/detail` 改为 `textKey/longKey/sceneKey/detailKey` 并新增 `resolveTip()`；`lib/commands.ts` 的 `CommandItem` 由 `label/group` 改为 `labelKey/groupKey` + 可选 `labelParams`，`CommandCenter` 按当前语言匹配搜索；`StatusTips.vue` 改为在 computed 中解析文案，并 `watch` 解析结果重新测量宽度。
  3. 专项修正：`theme.ts` 的 `ACCENT_SWATCHES` 增加 `labelEn` 并新增 `swatchLabel()`（英文界面取 `labelEn`），终端右键字符高亮色板与 tab 色板 tooltip/无障碍名跟随语言；`ThemePreset` 增加 `labelEn` 与 `themeLabel()`，中国风主题给出英文名（玄青 Ink Celadon、宫墙 Palace Wall、青花瓷 Blue Porcelain、水墨 Ink Wash）并把「高对比度」译为 High Contrast，设置页主题卡片标题/tooltip 与命令中心「切换主题」条目都按当前语言取；`sessionStore` 新增 `groupDisplayName()`，把与后端共用的常量分组名「本地环境」只在展示层翻译（`GroupTree` 分组标题与删除确认、`NewHostDialog` 分组下拉）。
  4. 模板内联标签的说明文案改为「前缀键 + 标签 + 后缀键」拆分，未新增 `v-html`；带变量的文案统一用 `{name}` 占位。
- 约束与权衡：不翻译代码注释、`console.*` 日志、`invoke` 命令与参数、事件名、CSS 类名、正则与协议常量；与后端做等值比较的字面量保持中文（`SftpPanel` 的「目标会话未连接」「无法使用 SFTP」、`ferryStore` 的「已取消」、`sessionStore` 的 `LOCAL_ENV_GROUP` 常量本身）；主题名中英各一套（专有名词不复用描述，`labelEn` 仅界面展示用，配置里仍存主题 id）；后端 Rust 返回的错误与提示文案、终端输出本身不受界面语言影响。
- 验证：环境无 node 运行时，`vue-tsc --noEmit` / `vite build` 未执行；改用脚本自检——四组中英分片键集合完全一致且无重复（309/280/62/30），全库 692 处静态键引用均有定义、无动态拼键；用仓库内 `esbuild` 原生二进制对 39 个改动的 `.ts` 与 `.vue` `<script>` 块做语法校验全部通过；模板区已无中文、属性引号与 `{{ }}` 配平；语言切换后的实际观感与布局回归需实机确认。

## 2026-12-12 界面语言支持英文（自建 i18n + 主界面/设置页双语）
- 背景/动机：设置页「外观 → 界面语言」有「简体中文 / English」两项，但 `config.language` 从未被任何界面读取，选 English 没有任何效果。本期先建轻量 i18n 框架，并让主界面外壳与设置页跟随语言切换，其余功能面板后续按同一字典补齐。
- 关键改动点：
  1. 新增 `frontend/src/lib/i18n.ts`：`zhCN` / `enUS` 两张扁平点分字典（184 键一一对应）、`locale` ref、`setLocale()`（同步 `<html lang>` 与 localStorage `myterm:locale` 首帧缓存）、`t(key, params?)`（在渲染期读 `locale.value`，模板与 computed 都会随语言切换重渲染；缺键先回退中文再回退键名；支持 `{name}` 占位替换）。
  2. `configStore.apply()` 增加 `setLocale(config.value.language)`：启动 hydrate、设置页改动、恢复默认都即时生效并随 `set_config` 落盘。
  3. 主界面接入 `t()`：`StatusBar`（编码/语言/活动会话/群发/已连接主机，「语言」值随 locale 显示）、`TitleBar`（关于、布局开关与窗口按钮 tooltip）、`ActivityBar`（面板标题、禁用原因、「标题（快捷键）」）、`SidePanel`（面板标题、快速命令工具按钮、未知面板）、`MainArea` 欢迎页（引导语/主按钮/快捷键速查/页脚）、`App.vue` 拖拽 ghost 标题。`panelStore` 的 `Panel.title` 删除，改由 `t("panel.<id>.title")` 统一取，避免标题出现两份来源。
  4. `SettingsPage.vue` 全量接入（导航、分组标题、每项名称与说明、下拉选项、开关 tooltip、AI 密钥状态提示、主题区说明与卡片描述）；「界面语言」的说明文案改为与真实能力一致；主题卡片英文描述由 `theme.ts` 新增 `descEn` 字段提供；说明段落内含 `<code>` 强调的用 `v-html` 保持单条语句（内容为本文件静态文案）。
- 约束与权衡：本期只覆盖主界面外壳与设置页——终端输出、后端报错、命令中心（`commands.ts`）、状态栏轮播提示（`StatusTips.vue`）与各功能面板内部（会话/文件/SFTP/搜索/命令历史/快速命令/资源监控/SSH 密钥/数据摆渡）仍以中文为主；主题名（如「玄青」「宫墙」）作为专有名词保留中文，仅描述双语；不引入第三方 i18n 依赖；`locale` 额外写 localStorage，并由 `configStore` 首帧初始值读取（`readCachedLocale()`），避免英文用户在 `cfg.load()` 返回前先看到一帧中文。
- 验证：当前环境无 node/npm 运行时，`vue-tsc --noEmit`、`vite build` 未执行；已用脚本校验两份字典键数量一致（184/184）、无重复键、模板中所有静态键均存在；切换语言后的即时刷新与重启保持需实机确认。

## 2026-12-12 主题设置并入设置页独立「主题」分区，移除独立主题页
- 背景/动机：主题原先在设置页「外观」里只有一个下拉框 + 「预览」按钮跳独立主题页（Dock 🎨 / `Alt+Shift+T`），入口分散、体验割裂。要求把主题卡片直接放进设置页作为一个独立分类区块，并不再保留独立主题页。
- 关键改动点：
  1. `SettingsPage.vue` 新增 `data-section="theme"` 的「主题」区块：复用原主题页的卡片网格（主题自身色板画的界面预览 + 16 色 ANSI 色条 + 选中打勾），点击 `chooseTheme` 写 `cfg.config.theme`，由 configStore 的 watch 即时应用并防抖落盘；`SECTIONS` 增加「主题」导航项；移除「外观」里的主题下拉框、「预览」按钮与 `openThemePage`；快捷键说明去掉 `Alt+Shift+T`。
  2. `panelStore.ts` 删除 `theme` 面板（`PanelId`、`INITIAL_PANELS`、`ALWAYS_AVAILABLE`、`PANEL_SHORTCUTS` 的 `Alt+Shift+T`），相关注释同步为「设置页」；`icons.ts` 删除调色板图标；`MainArea.vue` 删除 `ThemePage` 异步组件与模板分支；`commands.ts` 删除「打开主题页」命令；删除 `ThemePage.vue`；`ActivityBar.vue` 禁用提示文案改为「当前显示设置页面」。
- 约束与权衡：命令中心保留 5 条「切换主题：xxx」，主题切换不依赖设置页；卡片预览用各主题自带色板，不受当前主题影响；独立页移除后 `Alt+Shift+T` 释放，未再分配给其他面板；设置页主题区块放在「外观」之后，外观区只留字号/光标等非配色项。
- 验证：当前环境无 node/npm 运行时，`vue-tsc --noEmit`、`vite build` 未执行；改动为模板/样式与面板注册表删除，需实机确认主题卡片选中态与切换即时生效。

## 2026-12-12 设置页改为「左侧分类栏 + 圆角卡片分块」
- 背景/动机：设置页原先是单列长滚动（各分类只有一条下划线标题），项多了以后找不到位置、观感松散。要求改成侧栏式导航，各设置类型独立成块，每块放进圆角矩形。
- 关键改动点：`SettingsPage.vue` 模板拆成 `.sp-layout` 两列——左侧 `.sp-nav` 分类栏（外观/终端/连接/X11 转发/快捷键/AI 助手/系统集成，`SECTIONS` 常量定义），右侧 `.settings-body` 滚动区；每个 `<section class="settings-group">` 加 `data-section` 锚点并改为卡片样式（`--bg-elevated` 底 + `--border` 描边 + 12px 圆角 + 内边距），分组标题去掉下划线、改为常规前景色加粗；导航项选中态用 `--accent-soft` 底 + 左侧 2px 指示条；滚动联动以视口 35% 处为探测线（`onScroll`），点导航用 `scrollIntoView({ behavior: "smooth" })` 跳转并立即高亮，滚到底部时强制高亮最后一节；窗口宽度 < 880px 时收起分类栏。
- 约束与权衡：不改任何设置项的绑定与保存逻辑，只动布局与样式；分类栏宽度固定 168px，内容区限宽 900px 居中，保持大屏可读性；`offsetTop` 依赖 `.settings-body { position: relative }` 作为 offsetParent，注释已标明原因。
- 验证：`vue-tsc --noEmit`、`vite build` 通过；滚动联动与卡片在真实窗口的观感需实机确认。

## 2026-12-12 资源监控支持本地主机 + 面板重绘
- 背景/动机：资源监控原先只对 SSH 会话可用，本地终端打开时图标禁用；且界面是三条进度条 + 两行文字，观感单薄。要求本地终端也能看本机性能，并让监控页更精致。
- 关键改动点：
  1. 后端新增 `local_monitor_snapshot`（`monitor.rs`）：用 `sysinfo`（新增依赖，`default-features = false` + `system`/`disk`）采集本机 CPU/内存/磁盘/负载/开机时长，返回与远端完全一致的 `ResourceSnapshot`，前端一套渲染；`System` 实例用 `OnceLock<Mutex<…>>` 跨轮询复用（CPU 使用率基于两次采样的节拍差，每次新建会永远读到 0）；磁盘按 `%SystemDrive%`（Windows）/根分区 `/`（其余平台）选盘，找不到退回第一块盘。
  2. `panelStore` 的 `activeSshSessionId` 改为 `monitorTarget`（`{ kind: "local" | "ssh", sessionId }`），`isPanelEnabled('resource-monitor')` 只要有活动终端就可用；`ActivityBar` 的禁用 tooltip 同步改为「请先打开本地或 SSH 终端」。
  3. `ResourceMonitorPanel.vue` 整体重绘：来源胶囊（本地绿点 / SSH 蓝点 + 主机名）+ 圆形刷新按钮（SVG 旋转图标，手动刷新期间旋转反馈，轮询不转以免每 2s 闪动）；CPU/内存两枚 SVG 环形仪表（accent → warning → danger 分档，`stroke-dashoffset` 过渡）；CPU 趋势面积图（保留最近 60 个采样点 ≈ 2 分钟）；磁盘用量卡（渐变条 + 已用/总量）；系统负载三宫格（按核数归一上色）+ 开机时长/刷新时间。空态改为「正在采集…」脉冲提示。
- 约束与权衡：本地/远端共用同一快照结构与渲染分支，避免两套 UI 漂移；本地首次采样 CPU 为 0（sysinfo 需要区间），不做假数据填充；切换会话或本地↔SSH 时清空快照与趋势历史，异步结果按 `{kind, sessionId}` 双重校验丢弃迟到响应；`color-mix` 仅用于状态点光晕，WebView 不支持时优雅降级（无光晕）。
- 验证：`cargo test --no-default-features`（83 passed）、`cargo clippy -D warnings`（忽略 `main.rs:399` 的既有 `chunks_exact` 告警）、`vue-tsc --noEmit`、`vite build` 均通过；环形仪表/趋势图的实机观感需在桌面窗口确认。

## 2026-12-12 新增数据版本校验：应用 x/y 变化时清空业务数据（保留密码）
- 背景/动机：数据库表结构、config.yaml 字段、pinned.json 结构会随版本演进，旧数据被新版本直接读取存在不兼容风险。要求按**应用版本**判定：major 或 minor（x.y）变化就清空除密码以外的所有数据，只有 patch（z）变化时沿用数据。
- 关键改动点：`config.rs` 新增 `APP_VERSION`（`env!("CARGO_PKG_VERSION")`）与数据目录下的 `data.version` 标记（内容为上次运行的版本号）；`data_version_compatible()` 用 `parse_semver` 逐段比较，`major` 与 `minor` 都相同才兼容（`z` 差异、预发布后缀不影响）。`reset_data_if_outdated()` 在 `main.rs` setup 中**先于** `ConfigState::load` / `migrate_database_file` / 各数据库 `load` 调用：不兼容时把 `config.yaml`、`myterm.db*`、`history.db*`、`pinned.json` 等业务数据整体移入 `backup/data-v<旧版本>-<时间戳>/`（移动失败才删除），随后写回当前版本标记；兼容时只刷新标记、不动数据。加密机密 `secrets.bin` / `master.key`（位于 `app_config_dir/secrets`）不在数据目录内，天然保留，密码、SSH 私钥、known_hosts 都不受影响。
- 约束与权衡：旧版本没有标记文件（或标记无法解析）按不兼容处理，即本次升级后首启会做一次清理；只移不删，用户回退旧版本时仍能从 `backup/` 找回主机与历史；便携模式（数据目录 = exe 目录）只清理 `is_data_artifact` 名单内的文件，并额外兜底跳过正在运行的可执行文件，避免误删 exe/DLL，清空后立即补回默认 `config.yaml` 以保住绿色版就地存储；清理失败时不写版本标记，下次启动继续尝试；发版时 `cargo` 版本号必须跟着 `y` 递增才能触发清理（`z` 只发补丁不清数据）。
- 验证：`cargo test --no-default-features config`（9 passed，新增 `clear_data_dir_moves_data_and_keeps_secrets`、`read_data_version_reads_marker_and_ignores_blank`、`data_version_compatible_only_keeps_same_major_minor`）、`cargo clippy --no-default-features -- -D warnings -A clippy::chunks_exact_to_as_chunks` 通过（`main.rs:399` 的 `chunks_exact` 告警为工具链新增的既有问题，与本次改动无关）。

## 2026-12-12 默认主题改为 Catppuccin Latte
- 背景/动机：用户要求默认主题改为 Latte。默认值只在 `config.yaml` 缺失时生效，但窗口静态底色与首帧 CSS 回退色仍是 Dracula 的 `#282a36`，不一起改会出现首次启动闪深色。
- 关键改动点：`src/config.rs` 的 `AppConfig::default` 与主题读取异常回退改为 `latte`，config.yaml 模板注释把 Latte 标为默认；`frontend/src/stores/configStore.ts` 的 `DEFAULT_CONFIG.theme` 改为 `latte`（启动缓存注释同步）；`tauri.conf.json` 的 `backgroundColor` 与 `frontend/index.html` 首帧 CSS 回退色统一改为 Latte 的 `#eff1f5`；README / RELEASE.md / 发版模板的主题清单同步标默认。
- 约束与权衡：只改默认值，已有 `config.yaml` 的实例主题不变（仍以文件里的 `theme` 为准）；`boot_background_color` 已有 `latte => #eff1f5` 映射，无需改动。
- 验证：`cargo test --no-default-features config`（6 passed）、`vue-tsc --noEmit` 通过；无 `config.yaml` 的新实例启动为 Latte 且无闪色需实机确认。

## 2026-12-12 AI 模式改为纯画布内绘制（原生终端式交互，无输入框/浮层）
- 背景/动机：上一版仍是「提示符行 HTML 输入框 + 弹出浮层」，与正常敲命令的观感割裂。要求 AI 输入像 `cd xxx` 一样直接出现在终端行里（提示符换成机器人），思考过程像 `docker buildx build` 的实时进度那样只占提示符下方一小块区域，最终以 `1) 2) 3)` 的 TUI 菜单形式给候选。
- 关键改动点：`TerminalCanvas.vue` 删除 `.term-ai` 覆盖输入框与 `.term-ai-panel` 浮层（模板、CSS、`aiRect/syncAiLayout/aiStyle/aiPanelStyle` 全部移除），改为 `drawAiOverlay()` 在 `draw()` 末尾用 Canvas 2D 绘制——提示符行画「机器人字形 + `❯` + 输入文本 + 竖线光标」，下一行起画状态区（状态行 `⠋ AI 思考中 1.2s` / 最近几行思考内容 / `1) …` 候选 / 键位提示），选中候选整行高亮；`onKeydown` 在 `aiActive` 时整体转交新的 `onAiKeydown`（字符/退格编辑、Enter 发送或执行、Tab 插入、空输入时 1-9 直接执行候选、↑↓ 切换、Esc 逐级退出、Ctrl+V 粘贴、Ctrl+C 取消）；IME `compositionend` 与 `input` 兜底在 AI 模式下追加到 `ai.input` 而非写 PTY，承载层位置改跟随 AI 光标；rAF 循环在 AI 思考中按 ~12fps 标脏以驱动转圈与计时；`nerdIcons.ts` 新增 `NERD.robot`（nf-md-robot 0xf06a9，已核对打包字体 cmap）。
- 约束与权衡：状态区高度就是提示符下方剩余行数，行数不足时先裁思考过程头部（只留最近几行，像构建日志），再裁状态行，候选与键位提示始终保留；提示符行与状态区是绘制层覆盖，不改写 PTY/终端缓冲，退出 AI 后原画面原样恢复；回看历史、alt-screen、切 tab、断线、滚轮上滚都直接退出 AI 模式，避免提示符离开实时区后键位被隐形捕获。
- 验证：`vue-tsc --noEmit`、`vite build` 通过；未做 GUI 实机验证（机器人字形与转圈依赖打包的 AdwaitaMono Nerd Font）。

## 2026-12-12 AI 模式改为流式思考 + 多候选命令 + 提示词入历史
- 背景/动机：希望 AI 的思考过程像 `docker buildx build` 的安装进度那样，只在限定区域内滚动展示；最终给出可挑选的命令候选（类似 GUI 聊天窗口）；用户输入的提示词也要进入命令历史，并以机器人图标区分。
- 关键改动点：`ai.rs` 改为 `stream: true` 的 SSE 请求，逐块解析 `delta.reasoning_content` / `delta.content`，按 60ms 合批通过 `ai-stream` 事件推送（带 requestId，前端丢弃过期增量）；系统提示词放宽为最多三条候选命令，新增 `extract_commands` 与 `strip_commands`，返回 `commands: AiCommand[]`；`history.rs` 的 `command_history` 表新增 `ai` 列（启动时 ALTER TABLE 迁移），`HistoryEntry.ai` 落库，高频聚合 `WHERE ai = 0` 排除提示词；`aiStore` 增加 reasoning / streamContent / selectedIndex / streaming 与 `bindStream`；`TerminalCanvas` 新增固定高度、自动滚底的「思考过程」区与候选列表，↑↓ 选择、Enter 执行、Tab 插入、Esc 取消，执行过的命令按普通历史记录；`CommandHistoryPanel` 对 AI 条目显示机器人图标，点击改为重新打开 AI 模式并回填提示词（不当 shell 命令执行）；前端补全前缀树过滤 AI 条目。
- 约束与权衡：思考区用固定高度 + 内部滚动，避免长思考把终端画面顶走；候选最多 3 条，防止一次给太多难以选择；提示词只出现在历史面板，不参与 shell 补全；`command_history` 迁移只加列不改旧数据（旧记录 `ai=0`）。
- 验证：`cargo test` 80 项通过（新增多候选、SSE 增量、AI 历史标记用例），`vue-tsc --noEmit` 与 `vite build` 通过；未做真实模型接口联调。

## 2026-12-12 AI 模式改为提示符行内交互，AI 设置并入设置页
- 背景/动机：AI 辅助要像 opencode TUI 一样直接在终端当前提示符处输入，而不是底部独立输入栏；dock 上单独的「AI 设置」入口与设置页重复。
- 关键改动点：`aiStore` 改为 `targetSessionId` 绑定，收集活动会话最近输出与 cwd 调 `ai_chat`；`TerminalCanvas` 按快照光标行（`cursor_y - display_offset` 与 gutter 宽度）绝对定位覆盖层，渲染「机器人 + ❯ + 输入框」，输入直接发模型、不进 PTY；返回后在提示符上方（空间不足翻到下方）展开浮层，Enter 执行 / Tab 插入 / Esc 取消，执行前按当前命令行内容发等量 `\x7f` 清空；切 tab、断线、进入 alt-screen、回看历史、组件卸载时自动退出；删除 `AiBar.vue`；`AiSettingsPage.vue` 并入 `SettingsPage.vue` 的「AI 助手」分组，`panelStore` 移除 `ai` 面板与 `Alt+Shift+A`，机器人图标仅保留给覆盖层。
- 约束与权衡：用 HTML 覆盖层而非改写 shell PS1，规避 zsh/bash/fish/PowerShell 提示符定制差异；输入框持有焦点，键盘事件不会写入 PTY；`aiStore` 由「底部栏」重写为「内嵌」后，dev 模式旧实例不会随 HMR 替换（Pinia setup store 未注册 `acceptHMRUpdate`），需整页刷新，曾据此排查「Alt+I 无效」的假象。
- 验证：`vue-tsc --noEmit`、`vite build` 通过。

## 2026-12-12 新增中国风主题并精简主题列表到 12 套
- 背景/动机：用户希望补充中国风配色，并把主题总数收敛到 12 个、删除色系相近的。
- 关键改动点：`theme.ts` 新增玄青（深）、宫墙（深）、青花瓷（浅）、水墨（浅）四套，各带 ANSI 16 色板；删除 Catppuccin Macchiato / Frappé 与 One Light / Tokyo Night Day；`config.rs` 的 `boot_background_color` 同步补四套启动底色并清理已删主题。
- 约束与权衡：浅色主题的 ANSI 颜色统一压深，保证白底可读；被删主题若仍写在配置里会回退 Mocha 显示，需在主题页重选。
- 验证：`vue-tsc --noEmit`、`cargo check` 通过。

## 2026-12-12 标题栏标签下横线与主体大圆角外框
- 背景/动机：希望标签下方有一条与选中标签同色相连的横线，并延伸成包住标签线以下整个主体的圆角矩形。
- 关键改动点：`TitleBar` 移除自身 `border-bottom`，横线改由 `App.vue` 新增的 `.window-frame` 统一绘制；`.window-frame` 包住 `.workbench` 与 `StatusBar`，`border: 2px solid var(--bg-base)` + `border-radius: 8px` + `overflow: hidden`，颜色取选中标签填充色，横线两端随圆角收口；`.workbench` 去掉 `height: 100%`、改用 `min-height: 0` 适配新的 flex 列容器。
- 约束与权衡：边框色与窗口底色相同，左右下三边主要靠内侧标签色带衬出轮廓；Linux 窗口不透明、未启用 `transparent`，因此这是窗口内部的圆角框，不是操作系统窗口本身的圆角。
- 验证：`vite build` 通过。

## 2026-12-11 右键菜单新增字符高亮色板与按色清除
- 背景/动机：用户希望选中字符后右键可以用多种颜色高亮，且标记多色后能按颜色分类单独清除某一种。
- 关键改动点：`TerminalCanvas.vue` 右键打开时一次性冻结选区输入到 `pendingMarkInputs`（selection 是非响应式 let、且快照可能漂移，模板不能现算），驱动 `ctxCanHighlight` / `ctxMarkColors` 两个 ref；菜单新增「字符高亮」段——9 色平铺色板（无选区/alt-screen 置灰、title 引导先选字符）、已用颜色芯片（色点 + 名称 + ×，点 × 只清该色）、清除全部高亮按钮；`onContextMenu` 在 `nextTick` 后量菜单尺寸 clamp 到视口防右下角溢出，`.term-ctx` 加 max-width/height + 滚动；`onMounted`/`onUnmounted` 对称注册/注销 `CHAR_MARK_EVENT`。
- 约束与权衡：不引二级菜单、不引 localStorage 最近使用色（标记是内存态、色域固定 9 色）；alt-screen（vim/top）下内容指纹持续失配，色板置灰避免点了没反应；清除某色后菜单保持打开并刷新芯片列表，其余动作关闭菜单。

## 2026-12-11 字符高亮标记：注册表与画布叠加渲染
- 背景/动机：用户希望通过右键把选中的字符用多种颜色高亮标记，并能按颜色分类单独清除。本条先落地底层能力（注册表 + 渲染），右键 UI 见下一条。
- 关键改动点：`termRegistry.ts` 新增非响应式 `charMarks`（sessionId → hex → line_no → 行标记）与 `lineFingerprint`（逐码元 FNV-1a、零分配）、`CHAR_MARK_EVENT`、`addCharMarks`/`clearCharMarkColor`/`clearAllCharMarks`/`getCharMarks`/`getMarkedColors`，`dropSnapshot` 同步清理；`TerminalCanvas.vue` 在 draw 文本之后、选区之前叠加渲染标记（`MARK_FILL` 模块级预转 rgba、零分配），注册 `CHAR_MARK_EVENT` 标脏；`clearScreen` 与 `commands.ts` 的 `clearActiveScreen` 在清屏前清本会话标记（行号会重排）。
- 约束与权衡：标记键用 `line_no` 但必须带内容身份（指纹+timestamp）校验——`line_no` 在 scrollback 满后退化为槽位号、新输出会复用同一批行号，单用行号会让高亮贴到无关新行；指纹失配即不画（不做反向重锚定，被挤出的行本就该丢弃）。只覆盖当前可见 snapshot 行，视口外行无内容可校验。固定 9 色不随主题变故色缓存不进 applyTermPalette。纯前端实现，不改 Rust/command/IPC 协议。

## 2026-12-11 凸显添加主机入口并引导空态用户
- 背景/动机：用户反馈「添加主机」入口隐晦（侧栏 + 按钮 hover 才显示），且新打开时空主窗体提示没有引导如何新建主机。
- 关键改动点：`MainArea.vue` 空态欢迎页在引导语下新增醒目的「添加主机（SSH）」主按钮 + 「新建本地终端」次按钮（分别走 `session.requestCreateHost()` / `pane.openDefaultTerminal()`），引导文案改为「连接远程主机，或新建一个本地终端开始使用」，并把「新建默认会话」键位文案改为「新建本地终端」以契合 Alt+N 新语义；`SessionPanel.vue` 给「添加主机」按钮加 `sp-tool-add` 类并调整 `.sp-tools` CSS——容器常显、仅该按钮常驻可见，其余工具按钮仍按 VSCode 风格 hover 淡入。
- 约束与权衡：不改快捷键与弹窗逻辑，复用全局 NewHostDialog 与默认 shell 解析；空态按钮用主题 `--accent`/`--border-strong` 等现有变量，无新增主题项；未改 Rust。

## 2026-12-11 Alt+N 新建会话改为「当前主机优先」
- 背景/动机：用户希望 Alt+N 不再固定新建默认本地终端——当前已在某主机会话里时，应在**该主机下再开一个会话**；只有当没有任何主机连接时才回退到默认配置（gitbash/pwsh/cmd）新建本地终端。
- 关键改动点：`paneStore.ts` 新增 `activeHostId` computed（基于 activeHostKey 排除 broadcast/other 哨兵、并校验主机存在于 allHosts）与 `newTerminalSmart()` action（有活动主机则复用 `sessionStore.openHostNewTab` 构造 SSH 参数 + 缺凭据引导 + 选中态联动，否则回退 `openDefaultTerminal`）；`App.vue` 全局快捷键 newTerminal 分支改调 `newTerminalSmart`。
- 约束与权衡：仅改快捷键入口语义——命令面板「新建终端」(`commands.ts`) 与空 pane 双击 (`PaneView.vue`) 仍走 `openDefaultTerminal` 保持原样；不改键位（Ctrl+Shift+T 与 Alt+N 同为 newTerminal，行为一并变化）；`selectedHostId` 因可被 clearHostSelection 置空、不与活动 tab 同步，故不用它判当前主机，改以活动 tab 解析为准。

## 2026-12-11 修复右键/快捷键清屏后不出现新提示符
- 背景/动机：用户反馈右键菜单「清屏」后屏幕空了但光标悬着，不出现新提示符，需敲回车才有——感觉不对。
- 根因：`clearScreen` / `clearActiveScreen` 只调用 `clear_session` 把 `ESC[2J/ESC[3J/ESC[H` 喂给本地 Term，不写 PTY；shell 完全不知情，故不会输出新提示符。此前为规避 PSReadLine 补空行而移除 Ctrl+L，但丢失了「触发 shell 重绘」这一关键副作用。
- 关键改动点：`TerminalCanvas.vue` 的 `clearScreen` 与 `commands.ts` 的 `clearActiveScreen` 改为 async 两段式——先 `await invoke("clear_session")` 本地清可见区+回滚历史，再 `await invoke("write_session", { text: "\u000c" })` 发 Ctrl+L（readline/PSReadLine 的 clear-screen 绑定，重绘提示符与当前输入行但**不执行**输入，比 `\r` 安全）。顺序上 await 本地清完成再发，避免重绘被随后本地清抹掉；两端失败均静默/告警不阻断。
- 约束与权衡：本地清保留「不清回滚历史残留、无命令回显」的既有语义；Ctrl+L 让 shell 自带重绘使双方光标模型重新对齐，代价是 PSReadLine 可能在顶部多补一空行——相比「无提示符」可接受。CMD 无 readline 绑定时 Ctrl+L 无效，仅本地清生效（与旧行为一致，不回退）。未改 Rust。

## 2026-12-11 跑马灯提示按 shell 权重分配频率，弱化 CMD / PowerShell
- 背景/动机：用户希望状态栏跑马灯主要提示 bash 键位与 MyTerm 自定义快捷键，CMD / PowerShell 的键位弱化、降低出现频率。
- 关键改动点：`statusTips.ts` 新增 `tipWeight` / `isSecondaryTip` / `buildTipQueue`，替换原 `shuffleTips`：MyTerm 权重 3、Bash/Zsh 权重 2、PowerShell/CMD 权重 1，按权重展开队列后洗牌并相邻去重（避免同一条连续出现）；`StatusTips.vue` 改用 `buildTipQueue`，并对次要提示（`isSecondaryTip`）加 `is-secondary` 类做视觉降色阶/降透明度。
- 约束与权衡：权重只在当前会话的提示池内生效（池仍按 shell 种类过滤），不把 bash 键位误显示到 PowerShell/CMD 会话；轮次长度随权重增长（bash 会话约 120+ 条/轮），30s 一条的节奏不变，故整体轮换周期变长但每条提示频次比例符合预期；无新增配置/依赖，未改快捷键映射。

## 2026-12-11 新增 root 权限预警（静态红色光晕 + 多信号检测 + 配置开关）
- 背景/动机：用户希望在 SSH 会话处于 root 时得到醒目的视觉预警，避免误在特权会话里操作；预警要静态红色光晕（无动画、不拦截输入），并可用设置开关控制，默认开启；同时按讨论结果做「登录身份 + best-effort shell 钩子」的多信号融合。
- 关键改动点：`AppConfig` 新增 `warnRoot`（默认 true，旧配置缺字段时 serde 自动补默认）；`ssh::connect_and_run` 认证后用独立 exec channel 跑只读 `id -u` 探测登录 uid（失败回退用户名），shell 就绪后注入固定串的 bash `PROMPT_COMMAND` / zsh `precmd` 钩子在每个提示符前打印 `OSC 777;R|U BEL`；`ssh_session_task` 用零分配字节状态机 `OscScanner` 在攒包循环里扫描该序列、仅状态翻转时 emit `root-alert`；前端新增 `RootWarningOverlay.vue`（全局挂载、Teleport、pointer-events:none、静态 inset 红光），按 `session_id` 表 + `pane.activeSessionId` 只highlight 当前活动会话，监听 `session-ended` 清残留；设置页「终端」分组加 `warnRoot` 开关。
- 约束与权衡：架构上 exec channel 永远以登录用户运行、`su -`/`sudo -i` 会重置环境丢失钩子，故这两种会话内切换**无法可靠感知**（设置页与组件注释已写明）；OSC 信号可被用户伪造，仅为 UI 提示、非安全边界。关闭开关后不探测/不注入/不渲染，但只对新建连接生效（已连接会话的钩子保留）。事件名用横线 `root-alert` 而非规约 §1.4 的点号——Tauri v2 限制事件名仅字母数字与 `-/:_`，与 `session-output`、`ferry-*` 现状一致。未改 `main.rs`（不新增模块/State，逻辑落在 ssh.rs，符合「main.rs 只装配」「非必要不新建文件」）；未动本地会话（无 root 概念）与终端热路径封装。验证：`cargo check`/`clippy -D warnings`/`cargo test` + `npm run build`。
## 2026-12-11 分割条与圆角卡片上下边界对齐
- 背景/动机：三张卡片顶部留 2px、底部留 4px，而左右分割条通高，hover/拖拽时的 accent 高亮线会伸出卡片上下边，与卡片轮廓对不齐；同时左右分割条模板上还挂着只用于区分的重复 class。
- 关键改动点：`App.vue` 的 `.splitter-zone` 统一加 `margin: 2px 0 4px`，让拖拽高亮线止于卡片上/下边；左右两处模板去掉无样式作用的 `splitter-zone--left` / `splitter-zone--right` 修饰类。同步订正三处与现状不符的注释：`App.vue` 左侧卡片与分割条留白说明、`TitleBar.vue` 标题栏底色变量用途（已供卡片间隙共用，不再与子标签栏共用）、`SessionPanel.vue` 连接区去线说明（并入分区样式注释，不再单列成段）。
- 约束与权衡：只改分割条自身 4px 宽区域的垂直外边距，卡片宽度、拖拽命中区与主区布局不变；左侧仅有活动栏（`.is-static`）时同样保留上下留白，与卡片右侧留白一致。
- 验证：`cd frontend && npm run build`（vue-tsc + vite）零 error。

## 2026-12-11 活动栏/侧栏/主区改为 VSCode Modern UI 圆角卡片
- 背景/动机：用户希望参照 VS Code Modern UI，把活动栏与左侧栏合并到同一个圆角矩形内；随后要求右侧栏采用同样外观、卡片之间的分隔带与标题栏同色，并让左中右三块整体下移原标题栏分隔线的高度，使中间主区标签栏上方也能看到分隔线，形成三张独立的圆角卡片。
- 关键改动点：`App.vue` 新增 `.left-cluster`（包裹 ActivityBar + 左侧 SidePanel）、`.right-cluster`（包裹右侧 SidePanel）与 `.main-wrap` 三张卡片，统一 8px 圆角、顶部 2px、左右/底部 4px 留白；`.workbench` 底色改为 `--tabbar-bg`，卡片间隙即标题栏同色分隔带；新增 `leftSidebarVisible` / `showLeftCluster` / `rightSidebarVisible` computed 与左分割条的按需拖拽入口。`ActivityBar` 改为透明并去掉 `backdrop-filter` / 右边框；`SidePanel` 新增 `embedded` 属性，嵌入卡片时由外层提供表面与轮廓，并移除已被卡片级高亮取代的 `highlight` 属性。`SplitBar` 由 4px 实心灰条改为等宽透明拖拽区，hover/active 才显示 1px accent 线。`TitleBar` 去掉底部 2px 分隔线；`PaneView` 子标签栏底色由 `--tabbar-bg` 改为 `--bg-panel`，让主区卡片上沿与标题栏色间隙形成可见分隔线。同时去掉侧栏标题、分区头、命令历史/快速命令分组头的多条 1px 横线，改用留白与弱底色分区。
- 约束与权衡：卡片容器只使用 `border-radius` + `overflow:hidden`，不添加 `backdrop-filter` / `transform` / `contain`，避免把 SessionPanel 等面板中未 Teleport 的 `position:fixed` 右键菜单变成卡片子元素而被裁剪或错位。左侧只有活动栏时，分割条区域保留 4px 留白但设为不可拖拽；dock 拖拽高亮改由卡片外层 `box-shadow` 承担，避免被自身圆角裁掉。
- 验证：`cd frontend && npm run build`（vue-tsc + vite）零 error。
## 2026-12-10 标题栏主机标签改为浏览器式视觉
- 背景/动机：用户希望顶部「主 tab」（标题栏主机标签）更像浏览器——选中标签左右下角以「部分圆/弓形」嵌入相邻标签、与内容区同色融合，标签栏底部整条线与选中标签同色，且整条标题栏底色统一。
- 关键改动点：`TitleBar` 把标签栏底色变量 `--tabbar-bg` 提升到标题栏根并让整条标题栏（左图标/中标签/右按钮）统一使用它（原左右半透明面板色与中间带色标签栏存在色差）；标题栏底线由 1px 灰色改为 2px 内容区色 `--bg-panel`，贯穿窗体宽度与选中标签、内容区连成一体；拖拽态背景改用同色 `--tabbar-bg` 避免变色。`HostTabs` 的 `.ht-strip` 改为继承标题栏的 `--tabbar-bg` 不再自定义；未激活标签透明融入底色，激活标签用内容区色 `--bg-panel`、`z-index:2` 凌驾相邻标签、`overflow:visible` 允许凸出块伸出，并由它自身左右下角的径向渐变伪元素画出**反向圆角凸出块**（圆心落在伪元素外侧角，圆内透明=刨掉的扇形露出相邻底色、圆外内容区色=矩形刨掉扇形剩余的凸出块）——凸出部分的边缘是向内收的凹弧而非向外鼓的圆；不依赖相邻标签，故只剩一个标签时右侧与「+」按钮区同样有过渡。
- 约束与权衡：标签栏底色回退到 `accent-soft`（兼容不支持 color-mix 的旧版 WebView2）；选中标签与内容区、底部线三者同色保证 seamless；过渡只涉及颜色/圆角，不触发重排。

## 2026-12-10 修复连接列表红绿点与会话名错位
- 背景/动机：同一 SSH 主机开多个会话时，打开/关闭其它 tab 后主机状态点误变红；连接列表显示已关闭会话的旧名，点击却跳到改名后的 opencode 会话。
- 关键改动点：`SessionManager` 新增 `recompute_host_status`，SSH 连接失败与会话退出路径由无条件 `set_host_status(disconnected)` 改为按剩余会话数推导；`hostSessions` 收集 tab 标题时去掉 `!t.ssh` 限制，使 `openSessionTab` 创建的无 ssh tab 标题也能覆盖 Rust 旧 `display_name`；`renameTab` 同时按 `tab.id` / `sessionId` 定位，修复从连接列表用 session id 改名只改 store 不改 tab 标题。
- 约束与权衡：状态推导沿用既有 `derive_status`（会话数为单一事实来源），不改变 preset / connecting 语义；`close_session` 的零会话保护保持原样；仅修展示与状态同步，无 IPC 协议或数据结构变更。

## 2026-12-09 数据摆渡：多目标同步浏览与逐目标路径
- 背景/动机：多目标摆渡时目标路径只有一份共享输入，浏览按钮只看第一个目标，无法适配各主机不同的主目录/文件系统。
- 关键改动点：`ferryStore` 新增 `targetPaths`（按目标 key 覆盖默认路径）、`effectiveTargetPath`、`applyBrowsePaths`、`applyTargetPathToAll`、`clearTargetPathOverrides`，`start` 改为逐目标构造 path；`FerryBrowseDialog` 在 target 模式按目标 key 分列，同步并行列目录、逐列选择、列内「应用到全部」与一次性确定；`DataFerryPanel` 目标项显示有效路径/自定义标记，默认路径行提供「应用到全部目标」回退入口。
- 约束与权衡：后端 `FerryTarget.path` 本就每目标独立，本次零后端改动；最多 32 路并行 `sftp_list` 属冷路径，单列失败只影响该列并回退默认路径；取消/Esc/遮罩关闭不改动任何路径，覆盖只在本次选中目标与当前面板会话内生效。

## 2026-12-09 修复临时提示一直不消失（连接失败等提示改为自动消失）
- 背景/动机：数据摆渡的连接失败提示（如「连接 root@… 失败：SSH 连接超时」）以及校验/结果提示一旦出现就常驻界面，只有再次操作才会清掉，用户反馈多处存在该问题。
- 关键改动点：`ferryStore` 把所有提示写入收口到 `setNotice()`（5 秒后自动清空，新提示重置计时），端点「连接失败」标记改由 `setEndpointError()` 管理（8 秒自动恢复为「可连接」，重试/成功立即清除），应用卸载时统一清计时器；`SftpPanel` 的远程编辑同步提示同样改为 6 秒自动消失并在切会话/卸载时清理。
- 约束与权衡：提示只是瞬时反馈，错误详情仍可从日志与端点结果追溯；需要持续可见的错误状态（如配置保存失败、SFTP 列表错误）保持原语义不变，避免掩盖真实故障。

## 2026-12-09 新增「数据摆渡」：跨不可互通主机的流式文件中转
- 背景/动机：A、B 两台服务器网络不通、当前机器可同时连通，用户需要一个内置于 MyTerm 的中转功能，把文件/目录从 A 发往多台目标主机，且不占用中转机的磁盘与整文件内存。
- 关键改动点：新增 `src/ferry.rs`（`ferry_prepare`/`ferry_start`/`ferry_resolve`/`ferry_cancel`/`ferry_release` 命令与 `ferry.progress`/`ferry.conflict`/`ferry.done`/`ferry.error` 事件），用 64KB 有界分块在两端 SFTP 之间直接流式拷贝、目录递归合并、符号链接跳过、同名文件逐个确认；`src/session/ssh.rs` 新增无 PTY 的 `ferry_connect` 供未连接主机按需建连；侧栏 dock 新增「数据摆渡」面板（`Alt+Shift+V`），支持源单选/目标多选、路径输入 + SFTP 浏览、进度与结果展示、取消与冲突弹窗。
- 约束与权衡：中转机不落任何临时文件、内存占用与文件大小无关（仅 64KB 缓冲 + 限流事件）；按需连接不创建终端 tab、不进会话快照，结束后由前端回收；同名目录合并、同名文件逐个确认（覆盖/跳过/全部覆盖/全部跳过/取消），取消在下一个块边界退出且不回滚已完整写入的文件；本地终端无 SSH handle，不能作为摆渡端点。

## 2026-12-08 版本号升级到 0.8.3

- 背景/动机：按用户要求将应用版本从 0.8.2 提升到 0.8.3（修订号），汇总 v0.8.2 以来的终端渲染稳定性修复与旧版 WebView2 兼容改动后发布正式版本。
- 关键改动点：统一更新全仓版本声明——`Cargo.toml`、`Cargo.lock`（myterm 包条目）、`tauri.conf.json`、`package.json`、`package-lock.json`、`frontend/package.json`、`frontend/package-lock.json`、`README.md` 当前版本表格；重写 `RELEASE.md` 为 v0.8.3 发布说明（新增 WebView2 运行时检测、标签序号复用、启动期 resize 消除、行号 gutter 固定宽度、Git Bash 光标漂移与空红点主机节点修复）。
- 验证：构建前端并通过 Tauri 打包，生成 MSI 与 NSIS 安装包并上传 Gitee Release。

## 2026-12-08 修复开启行号后输出期间 gutter 加宽触发的 resize（丢行/多出 `$`）

- 背景/动机：用户截图复现「第二次输入 dir 时」出现列表中间多一行空白、底部多出一个 `$`。截图中行号从 93 排到 128，正好在第二次 dir 输出时越过 100：旧逻辑在 `draw()` 里发现行号位数从 2 变 3，就改宽 `lineNoWidth` 并调用 `fitCanvas()` → 缩小 cols → `resize_session`。这次 SIGWINCH 落在命令输出中途，ConPTY reflow 与 Git Bash readline 重画叠加，留下空白残行/重复提示符。与「偶发」一致：只有行号跨 100/1000/10000 的那一帧才触发，通常正好发生在第二条命令输出时。
- 关键改动点：`TerminalCanvas.vue` 新增 `computeLineNoWidth()`，在首次 `fitCanvas`/创建会话前按「`scrollbackLines` + rows 上限 200」一次性预留行号宽度（默认 10000 回滚 → 5 位），会话内不再变化；删除 `draw()` 中「行号位数增加 → fitCanvas → resize_session」的逻辑，仅保留超限诊断日志 `LINE_NO_WIDTH_OVER`。
- 约束与权衡：行号 gutter 从会话开始即为固定宽度（默认配置下为 5 位，比原先按需加宽略宽），换来会话内没有任何 gutter 驱动的 SIGWINCH；关闭行号/时间戳或修改回滚上限仍按用户操作触发一次正常 resize。
- 验证：`npm run build`（vue-tsc + vite）零 error。

## 2026-12-08 消除启动期第二条多余 resize（配置晚到）

- 背景/动机：核查启动期 resize 调用时发现，除字体加载外还有一条路径：主区在 `get_config` 返回前就挂载，终端先按默认 `terminalFontSize`/行号/时间戳设置创建 PTY；配置到达后 `watch` 触发 `applyZoom` / `fitCanvas`，再补发一次真实 `resize_session`，启动期多出一次 SIGWINCH。
- 关键改动点：`App.vue` 的主区改为 `v-if="cfg.loaded"`，等 `configStore.load()` 应用完配置（`apply()` 已在 `loaded=true` 之前执行）后再挂载 PaneView/TerminalCanvas；配合上一版「先等字体再量行列建会话」，正常启动序列从 spawn 到首个提示符之间不再产生任何 resize。
- 约束与权衡：主区挂载最多延后一次 `get_config` IPC（毫秒级），活动栏/侧栏/标题栏仍即时渲染；配置读取失败时 `load` 回退默认值并照常置 `loaded`，不会卡住界面。
- 其余路径核查结论：ResizeObserver 首回调 `sendResize=false`、同尺寸不 invoke；window resize 仅在几何真变时生效；后端 create 以传入 cols/rows 直接 spawn，已存在会话只 refresh 不 resize；后端 resize 同尺寸直接丢弃（`RESIZE_NOOP`）；行号 gutter 仅在突破 999/9999 行时变化；Ctrl+滚轮缩放不持久化、不会在启动时重放。
- 验证：`npm run build`（vue-tsc + vite）零 error。

## 2026-12-08 修复新开 Git Bash 输入 dir 偶发丢行/缺空行

- 背景/动机：启动程序后新开 Git Bash，输入 `dir` 偶发内容丢失、排版里莫名少一行空行。根因是启动期多了一次不必要的 PTY resize：组件挂载时会话已用 fallback 字体度量出的 cols 创建，打包字体就绪后 cell 宽度变化 → 补发 `resize_session` → ConPTY 1809 重排 + Git Bash readline 重画，若恰好撞上 `dir` 输出就会丢行/错位。字体加载越慢（冷启动、杀软扫描字体文件）越容易命中，故表现为偶发。
- 关键改动点：`TerminalCanvas.vue` 的 `onMounted` 改为**先 await `document.fonts.load`（上限 3s）再量行列并创建会话**，让 PTY 一次就以最终尺寸 spawn，启动期不再产生 SIGWINCH；原「字体就绪后补测并 resize」仅保留为超时兜底路径（正常路径尺寸不变、不会触发）。
- 约束与权衡：最坏情况下建会话最多延后 3s（仍有「正在启动」遮罩），换取启动期 PTY 尺寸稳定；窗口拖拽/缩放、布局变化等真实 resize 路径不变。
- 验证：`npm run build`（vue-tsc + vite）零 error。

## 2026-12-08 修复连接列表展开动画顶端先出现静止横线

- 背景/动机：连接列表从收起状态展开时，动画向上移动过程中顶端先出现一条横线，标题与内容随后才滑到位，观感突兀。
- 关键改动点：`SessionPanel.vue` 调整分区分隔线的归属——连接区展开时改由 `.sp-section--connections` 的 `border-top` 画线（跟随 FLIP 位移动画一起上移），收起时才交回 `.sp-section--groups` 的 `border-bottom`。原先线固定在主机分组底边，展开瞬间分组先把线画在最终位置，连接区再从底部滑上来，形成「静止横线 + 迟到标题」的割裂。
- 约束与权衡：仅切换 1px 分隔线的归属，不改变分区高度、折叠动画与两种收起组合下的静态观感。
- 验证：`npm run build`（vue-tsc + vite）零 error。

## 2026-12-08 启动前检测 WebView2 运行时并提示安装

- 背景/动机：Win10 1809 等老系统或离线机器可能没有 WebView2 运行时；Tauri 窗口创建失败时 GUI 进程没有控制台，用户只能看到程序「闪一下就消失」，无法判断原因。
- 关键改动点：新增 `src/webview2_check.rs`，在 `main()` 最先执行 `ensure_runtime_or_exit()`——读取 EdgeUpdate 客户端固定 GUID 的 `pv` 版本值（依次查 HKLM WOW6432Node、HKLM、HKCU，覆盖不同安装方式）；缺失时弹原生 MessageBox，用户可选择用默认浏览器打开 WebView2 官方下载页，随后退出进程。`Cargo.toml` 的 `windows` 依赖新增 `Win32_System_Registry` feature。
- 约束与权衡：只在启动最早期做一次注册表探测，不引入子进程或新依赖；只判断「是否存在」（版本非空且非 `0.0.0.0`），不设最低版本门槛，避免误拦可运行环境。安装包场景下的 WebView2 下载/安装仍由 Tauri 安装器负责，本提示用于直接运行 exe 的兜底。
- 验证：`cargo check`、`cargo clippy -- -D warnings` 均零 error / warning。

## 2026-12-08 Win10 1809 / 旧版 WebView2 兼容性补齐

- 背景/动机：主力验证机为 Win10 1809，其 WebView2/Chromium 版本可能落后（`color-mix()` 需 Chromium 111+）。不支持时整条声明被 CSS 解析器丢弃，标题栏、命令历史补全弹窗、SSH 断线遮罩等会失去底色变透明，文字直接叠在终端画面/侧栏上不可读。
- 关键改动点：为剩余 8 处 `color-mix()` 补前置换色回退——`TitleBar.vue`（标题栏底色、logo 悬停）2 处、`TerminalCanvas.vue`（补全弹窗、弹窗毛玻璃态、快捷键徽标、底部提示、幽灵文字、断线遮罩）6 处；回退值统一用主题预置变量（`--bg-panel-translucent` / `--bg-elevated` / `--bg-base` / `--hover` / `--accent`）。现代内核仍命中末尾的 `color-mix` 声明，观感不变。
- 约束与权衡：不引入 JS 版本探测或独立构建分支，纯 CSS 双声明，新旧 WebView2 共用同一份产物；仅做可读性兜底，旧内核下会失去部分半透明/降饱和效果。其余现代特性（`:has()`、`@container`、`dvh`、`toSorted`、`structuredClone` 等）全仓检索未使用，无需处理；`letterSpacing`、`requestIdleCallback` 均已有能力检测。
- 验证：全仓检索确认无未加回退的 `color-mix()`；`npm run build`（vue-tsc + vite）零 error。

## 2026-12-06 版本号升级到 0.8.2

- 背景/动机：按用户要求将应用版本从 0.8.1 提升到 0.8.2（修订号），并发布正式版本。
- 关键改动点：统一更新全仓版本声明——`Cargo.toml`、`Cargo.lock`（myterm 包条目）、`tauri.conf.json`、`package.json`、`package-lock.json`、`frontend/package.json`、`frontend/package-lock.json`、`README.md` 当前版本表格；重写 `RELEASE.md` 为 v0.8.2 发布说明。
- 验证：构建前端并通过 Tauri 打包，生成 MSI 与 NSIS 安装包并上传 Gitee Release。

## 2026-12-02 版本号升级到 0.8.1

- 背景/动机：按用户要求将应用版本从 0.8.0 提升到 0.8.1（修订号）。
- 关键改动点：统一更新全仓版本声明——`Cargo.toml`、`Cargo.lock`（myterm 包条目）、`tauri.conf.json`、`package.json`、`package-lock.json`、`frontend/package.json`、`frontend/package-lock.json`、`README.md` 当前版本表格。
- 验证：grep 全仓核对无遗留 0.8.0 应用版本引用（仅剩第三方依赖 0.8.0 与 AICHANGELOG 历史记录，不涉及）。

## 2026-12-02 候选列表打开时 Tab 不再采用候选，始终透传给 shell 原生补全

- 背景/动机：用户期望列表提示弹窗打开时按 Tab 做 shell 原生补全（bash 习惯），但此前列表模式下 Tab 被拦截为「采用当前高亮候选」，与习惯冲突。
- 关键改动点：`TerminalCanvas.vue` keydown 处理移除列表模式下对 plain Tab 的拦截（原 preventDefault + acceptSuggest），Tab 一律透传终端交给 shell；采用候选入口保留 →/Alt+L，执行入口保留 Alt+Enter 与 Alt+1..5；同步订正采用写入等待的注释与弹窗底部键位提示（title 与可见文案均去掉「Tab 采用」）。
- 约束与权衡：不再提供「Tab 采用」路径后，想要 bash 式 Tab 补全无需先关列表（此前需 Alt+H/Esc），交互更顺；ghost 模式行为不变（本就不拦截 Tab）。
- 验证：`npm run build`（vue-tsc + vite）零 error。

## 2026-12-02 主题页预览卡片加固：显式 stretch + 子项 100% 宽，防 button flex 收缩 quirk

- 背景/动机：用户反馈主题选择页卡片的效果图只显示约一半宽度（收缩为内容宽、居左）。本机无法直接复现：dev 实例（CDP 探针实测 DPR 1.25 / 1.0、1366x768 双显示器、最大化）与 headless Edge 下 `.card-preview` 均铺满整卡（288.65/290.66px），生产构建 CSS 语义一致——判断是个别 WebView2 运行时/环境对 `<button>` 上的 flex 子项默认收缩（非 stretch）的 quirk。
- 关键改动点：`ThemePage.vue` `.theme-card` 显式声明 `align-items: stretch`；`.card-preview` 与 `.card-meta` 显式 `width: 100%`，双保险保证预览区与元信息区在任意内核下都铺满整卡宽度。
- 验证：`npm run build`（vue-tsc + vite）零 error；CDP 探针复测 `align-items: stretch`、预览宽度 288.65/290.66 铺满，截图确认视觉正常。

## 2026-12-02 版本号升级到 0.8.0

- 背景/动机：按用户要求将应用版本从 0.7.0 提升到 0.8.0（次版本号）。
- 关键改动点：统一更新全仓版本声明——`Cargo.toml`、`Cargo.lock`（myterm 包条目）、`tauri.conf.json`、`package.json`、`package-lock.json`、`frontend/package.json`、`frontend/package-lock.json`、`README.md` 当前版本表格。
- 验证：grep 全仓核对无遗留 0.7.0 引用（仅剩第三方依赖 0.7.0-rc.11 与 AICHANGELOG 历史记录，不涉及）。

## 2026-12-02 密码与已存密码整合：主机弹窗密码行改组合框；秘钥面板「凭据对」更名「密码」

- 背景/动机：认证下拉里「密码 / 凭据对 / 密钥」三项并存、凭据对是独立模式，概念割裂；用户希望像「分组」一样在一个输入框里手动输入或下拉选已存密码，且「凭据对」名称不直观。
- 关键改动点：
  - `NewHostDialog.vue`：认证下拉收敛为「密码 / 密钥」两项（credential 降为内部态，界面不再单独暴露）。密码行改组合框（复用 `.group-combo/.group-pop` 交互，下拉铺满输入框宽度）：手动输入密码，或点右侧 ▾ 下拉选已保存密码——选中即取回明文回显到输入框（可二次编辑），自动回填主机用户名；软盘保存开关对两种状态都生效（未选=新建凭据对，已选=把修改同步回写该密码，选中时默认开启），明文切换与 × 清除（保留输入文本转为手动模式）同样对两种状态生效。保存优先级：已选已存密码 > 软盘新建 > 手动输入。
  - `SshKeysPanel.vue`：面向用户的「凭据对」文案统一改为「密码」——区块标题、新建弹窗标题、空态/提示/删除确认；占位示例改为 `user@192.168.1.5` 与主机密码下拉自动命名对齐。后端命名空间仍为 credentials，数据兼容不动。
- 约束与权衡：凭据条只显示 id 与用户名、不显示密码（明文不出加密 KV）；选中已存密码回显明文改变了此前「明文不出加密 KV 到前端」的约束——现经 `credential_get` 按需临时取用（仅前端内存、不落盘），换取密码管理器的「查看/二次编辑」体验；下拉交互复用分组下拉的 `mousedown.prevent` 模式（焦点不丢失、选完即收），未做键盘导航——弹窗场景点击操作为主，保持简单。
- 验证：`npm run build`（vue-tsc）零 error。

## 2026-12-02 添加主机密码模式新增「保存密码为凭据对」选项

- 背景/动机：密码登录的主机每次添加都要手动在秘钥面板先建凭据对；希望输密码时顺手勾选保存，复用上一条的凭据引用链路。
- 关键改动点：`NewHostDialog.vue` 密码输入框右侧新增常驻软盘图标开关（悬停 title 提示「保存密码为凭据对『user@address』」，激活态高亮 accent 色）——固定占位，不改变弹窗尺寸；保存时先 `credential_create`（同 id 覆盖更新），主机认证自动切换为 `credential` 引用该凭据——明文密码只落加密 KV、不进主机表，改密码只需改秘钥库一处。凭据 id 自动取 `用户名@地址`（用户名留空退回地址），与主机默认命名一致便于查找；每次打开弹窗重置勾选。
- 约束与权衡：id 采用 `user@address` 自动生成而非让用户命名（少一次输入；同主机改密码=覆盖更新，语义正确）；`createCredential` 为异步 fire-and-forget（`void`），失败仅影响秘钥库缺失该凭据、主机仍按 credential 模式保存并在连接时报「凭据不存在」，未做回滚——凭据创建与主机保存无事务，保持简单。
- 验证：`npm run build`（vue-tsc）零 error。

## 2026-12-02 添加主机支持直接引用已存凭据对（密码明文只存后端加密 KV）

- 背景/动机：秘钥面板已支持创建「用户名+密码」凭据对，但添加主机时仍要手动再输一遍密码；希望在添加/编辑主机时直接选择凭据对复用，且不把明文密码带进前端。
- 关键改动点：
  - 后端 `hosts.rs`：`HostRecord` 新增 `credential_id`（SQLite 建列 + 旧库 `ALTER TABLE` 增量迁移），`auth_method` 枚举放行 `credential`；写入前校验补长度护栏。
  - 后端 `session/mod.rs` `create_ssh_session`：新增 `credential_id` 参数——非空时从加密 KV（`credentials` 命名空间）取回明文密码覆盖入参，凭据缺失/未设密码直接报错；明文仅在本函数内存使用，不经前端回传。
  - 前端认证链路全线透传 `credentialId`：`sessionStore`（Host/HostRecord/hasCredential/openHostNewTab/updateHost/createHost/toRecord/fromRecord）、`paneStore`（ssh 类型 + updateHostConnection 补丁）、`TerminalCanvas`（invoke 传参）、`pinnedStore`（开机恢复钉住连接）、`BroadcastTargetDialog`（群发目标）。
  - `NewHostDialog`：认证下拉新增「凭据对」——列出秘钥库凭据（id + 用户名），选中自动回填用户名（已填不覆盖）；补全凭据流程的保存门槛同步覆盖；编辑时回显已选凭据。
- 约束与权衡：采用「引用凭据 id」而非「把密码复制进主机表」——密码改一处处处生效、明文不出加密 KV，与 keyId 引用密钥的既有模式对称；代价是凭据被删除后引用主机会在连接时报「凭据不存在」（明确报错优于静默明文残留）；`host.password` 在 credential 模式下留空，切回密码模式需重新输入。
- 验证：`cargo clippy --all-targets -D warnings` 零 warning；`npm run build`（vue-tsc）零 error。

## 2026-12-02 文件图标颜色主题感知：浅色主题自动换深色变体（修复 Gruvbox Light 下目录图标发白）

- 背景/动机：文件面板的 Nerd 字体图标色是固定的品牌色，多为「为深底调的浅色系」（目录黄 #f9e2af、JS 黄、JSON/图片灰等），切到浅色主题（Gruvbox Light / Latte / GitHub Light）后与浅底几乎融为一体，用户反馈不清晰。
- 关键改动点：
  - `nerdIcons.ts`：`FILE_GLYPH_COLORS`（固定 hex）重构为 `FILE_ICON_COLORS`（`{cp, dark, light?}`，light 缺省 = 明暗同色、对比度足够）；13 个浅色系图标补 light 变体（同色相加深：目录/压缩包 #f9e2af→#b57614，Shell 绿 →#3f9c22，灰系 →#6c6f85 等）；`fileGlyphColor` 改为返回 `var(--ficon-<codepoint>)` 变量引用，未收录图标仍回退 `var(--fg-muted)`。
  - `theme.ts` `applyTheme`：按主题 `mode` 把每项写入 `--ficon-<codepoint>`（light 取变体），与既有语义变量同一写入时机——切主题零重渲染。
- 约束与权衡：品牌色语义保留（Python 蓝、TypeScript 蓝、YAML 红等深色两套同值）；light 变体为手工挑选的同色相加深值（未做逐主题精调，一套浅色变体通吃所有 light 主题）；主机图标品牌色（`GLYPH_COLORS`）未纳入本次范围，同样存在浅底可读性问题，待用户反馈再统一处理。
- 验证：`npm run build`（vue-tsc）零 error。

## 2026-12-02 文件管理：本地文件新增「打开方式…」（不识别的格式可选本机程序打开）

- 背景/动机：`local_open` 依赖系统默认关联，遇到无关联的扩展名（如 `.xyz`、未注册格式）就无法打开；需要一个「选本地软件打开」的入口，对齐资源管理器的「打开方式」。
- 关键改动点：
  - `shell_integration.rs` 新增 `show_open_with_dialog` 命令：Windows 走 shell32 `SHOpenWithDialog`（windows crate 已有绑定，零新依赖），与资源管理器「打开方式」一致——列已装应用 + 浏览本机程序；`OAIF_ALLOW_REGISTRATION` 允许勾选「始终使用此应用」注册默认关联（不传 `OAIF_REGISTER_DEFAULT`，绝不静默改默认），`OAIF_EXEC` 选完立即打开；路径经 `normalize_shell_path` 归一并校验存在；COM STA 显式初始化 + 守卫配对反初始化（与 `show_system_context_menu` 同模式）。
  - `SftpPanel.vue`：本地文件右键在「用默认程序打开」下新增「打开方式…」（仅 Windows 渲染，前端守卫 + 后端 cfg 双层）；处理函数 `openWithFromMenu` 复用 `joinPath` 与统一错误行。
- 约束与权衡：对话框模态阻塞命令线程直至用户关闭（与系统菜单命令同模式，线程池承受）；仅 Windows 提供（`SHOpenWithDialog` 为 shell32 专有），非 Windows 报错文案明确。
- 验证：`cargo clippy --all-targets -D warnings` 零 warning；`npm run build`（vue-tsc）零 error。

## 2026-12-02 文件管理：本地文件右键「用默认程序打开」提为菜单第一条

- 背景/动机：本地文件右键菜单第一条是「下载此文件」，常用操作「用默认程序打开」排在后面，不符合资源管理器的习惯；用户要求把打开放第一条。
- 关键改动点：`SftpPanel.vue` 右键条目菜单重排——本地文件时「用默认程序打开」置顶，「下载此文件」随其后；目录仍以「进入目录」为首选，远端文件菜单（下载 / 编辑此文件）不变。
- 约束与权衡：仅调整渲染顺序，处理函数复用不变；打开入口只对本地文件渲染，远端菜单首条仍为下载。
- 验证：`npm run build`（vue-tsc）零 error。

## 2026-12-02 快速命令分组内命令行的竖向引导线移除

- 背景/动机：快速命令面板分组下的命令行左侧画了 1px 竖向引导线（沿用会话侧栏 GroupTree 的做法），但命令行本身已有底分隔线与斑马纹，再叠加竖线视觉噪音，用户反馈观感怪异。
- 关键改动点：`QuickCommandsPanel.vue` 删除 `.qc-row.in-group::before` 引导线规则与模板上的 `in-group` class、`--qc-guide-left` 样式变量及 `GROUP_GUIDE_LEFT`/`CARET_CENTER` 常量；组内层级仅靠缩进（`GROUPED_COMMAND_INDENT`）表达。同批按用户反馈：组内缩进 30px → 23px（回收约半个字符宽 ≈7px），命令行文字相对分组标题左移，层级落差从 16px 收敛到 9px；快捷键徽标 `.qc-key` 放宽内边距（`padding: 2px 6px` + `line-height: 1` + `white-space: nowrap`），文字不再贴边、框内垂直居中，整体高度不变；选中态改为点击面板外即取消（复用面板已有的全局 pointerdown 捕获监听，store 新增 `clearSelect` action），与主机列表「点击别处取消选中」交互一致。
- 约束与权衡：不再与侧栏会话树视觉完全一致（会话树引导线保留，其行没有斑马纹/分隔线，竖线不冲突）；快速命令分组层级只有一层，缩进已足够。
- 验证：`npm run build`（vue-tsc）零 error。

## 2026-12-02 修复钉住连接行的关闭小叉常驻显示

- 背景/动机：钉住的连接行右侧关闭小叉此前被 `.sp-tree-session:has(.sp-pin svg) .sp-close` 规则设为常驻 0.55 透明度（当时考虑「钉住行常需要取消入口」），与其它行「悬停才出现」的显隐逻辑不一致，视觉上多余。
- 关键改动点：`SessionPanel.vue` 删除该特殊规则，钉住行小叉回到与普通行完全相同的悬停显隐（`.sp-tree-session:hover .sp-close` → opacity 1）；钉住的取消入口仍保留在行右键菜单「取消钉住」。
- 约束与权衡：小叉悬停逻辑收敛为单一路径，零特例；牺牲「不悬停也能一眼找到取消钉住按钮」的可达性——右键菜单入口足够。
- 验证：`npm run build`（vue-tsc）零 error。

## 2026-12-02 文件管理支持本地编辑打开：远端文件本地改、保存自动同步（含外部修改冲突检测）

- 背景/动机：文件管理此前对远端文件只能下载/上传，改一个配置文件要手动来回搬运；希望右键直接用本地常用编辑器打开远端文件，保存后自动同步回远端，且必须感知「编辑期间远端被外部修改」的冲突，绝不静默覆盖。
- 关键改动点：
  - `sftp.rs`：新增远程本地编辑子系统——`sftp_edit_open`（拉远端文件到工作副本 `appData/remote-edit/<hash>/<文件名>` 并用系统默认程序打开）、`sftp_edit_resolve`（冲突确认后强制上传）、`sftp_edit_close`（停止同步，保留本地副本）、`sftp_edit_list`（面板重开恢复状态）；`EditWatchRegistry`（Tauri State）登记同步任务，`EditShared` 共享远端 mtime 基线；后台巡检任务 `edit_watch_task`：本地 mtime 每 2s 轮询、改动后等一拍确认稳定再同步（防编辑器分段写入读到半截），上传前 stat 远端 mtime 与基线比对，不一致发 `conflict` 事件交前端确认；无待同步时每 6s 低频巡检远端，外部修改发 `remote_changed` 提醒（只提醒不阻断）；副本被删/远端被删/SSH 断连发 `stopped` 并自摘除。事件统一走 `sftp.edit`（kind: synced/conflict/remote_changed/error/stopped）。
  - `sftp.rs::cleanup_edit_copies` + `main.rs`：应用启动时清空上次运行遗留的工作副本（此时不可能有活动同步任务，整体删除安全）；注册新命令与 `EditWatchRegistry`。
  - `local_fs.rs`：新增 `local_open`——本地文件/目录用系统默认程序打开（复用 tauri-plugin-opener，无新依赖），经 `checked_path` 护栏。
  - `SftpPanel.vue`：远端文件右键新增「编辑此文件（保存自动同步）」（同步中变为「停止编辑同步」）；本地文件右键新增「用默认程序打开」；监听 `sftp.edit` 事件——`conflict` 弹确认框（确认调 `sftp_edit_resolve` 覆盖上传，取消则保留远端版本下次保存再确认），其余转黄色提示条（`.sftp-notice`，与红色错误行并列）；面板挂载时 `sftp_edit_list` 恢复编辑中列表，卸载时对称解绑监听。
- 约束与权衡：变更检测用轮询（本地 2s / 远端 6s）而非 notify crate，避免新增依赖（规范第 8 条），编辑器保存本身离散、2s 粒度足够；watch_id 取会话+路径哈希截断 u32（前端 JS Number 精度），冲突概率可忽略且最坏只是复用已有任务；同步任务在后端常驻，面板关闭不影响编辑与同步，同一文件重复打开幂等复用（只再次唤起编辑器）；冲突确认用 `window.confirm` 与面板现有删除确认同风格（自定义弹窗按规范需全局挂载，此处沿用轻量方案）；本地副本在同步停止后保留不删，尊重编辑器中可能未保存的内容。
- 验证：`cargo check --all-targets` 通过；`npm run build`（vue-tsc）零 error；`cargo clippy --all-targets --all-features -D warnings` 零 warning、`cargo fmt --all` 已执行（顺带清掉 3 处历史遗留 clippy 违规：terminal/mod.rs 测试的单元素 for 循环与冗余闭包、cursor_trace.rs 测试的 useless vec，均为测试代码机械改写）；`cargo test --bins`（local_fs 8 + cursor_trace 3）全过。

## 2026-12-02 文件管理默认隐藏隐藏文件，三点菜单可开关显示

- 背景/动机：文件管理面板此前原样列出所有条目，Linux 的 `.` 文件（`.bashrc`/`.git` 等）与 Windows 隐藏文件混在列表里干扰浏览；对齐资源管理器习惯，默认隐藏、需要时在「更多操作」（三个点）菜单里打开。
- 关键改动点：
  - `local_fs.rs`：`LocalEntry` 新增 `hidden` 字段——Windows 取 DOS 隐藏属性位（`FILE_ATTRIBUTE_HIDDEN`，`std::os::windows::fs::MetadataExt::file_attributes`），`.` 开头按 Linux 惯例统一视为隐藏（断链/无权限条目 meta 缺失时按名字规则兜底）。
  - `sftp.rs`：`SftpEntry` 新增 `hidden`（`.` 开头；SFTP 协议不透出 Windows DOS 隐藏属性，统一按 Unix 惯例）。
  - `SftpPanel.vue`：`showHidden` 开关（localStorage 持久化，key `myterm.sftpShowHidden`）+ `visibleEntries` 过滤渲染；三点菜单新增「显示隐藏文件」勾选项（切换后菜单保持打开以便看到勾选变化）；过滤后目录非空但全部为隐藏项时提示「含隐藏文件，可在更多操作里开启显示」。
  - 隐藏判定收敛在后端条目字段，前端只做过滤零重复逻辑；刷新/重命名/删除等操作仍基于完整 `entries`，选中名不受过滤影响（隐藏条目不渲染即不可选中）。
- 约束与权衡：隐藏是纯展示层过滤，后端仍返回全部条目（切换开关无需重新列目录）；Windows 上 `.` 开头文件（如 `.git`）也按隐藏处理，规则跨端统一而非严格跟随 Explorer 语义；TerminalCanvas 的 cd 模糊跳转本就跳过 `.` 目录（`safe_fuzzy_name`），与默认视图一致。
- 验证：`cargo test local_fs` 8 个全过（`list_dir` 单测补 `.dotfile` 隐藏断言）；`npm run build`（vue-tsc）零 error；`cargo clippy --all-targets -D warnings` 零 warning（应用关闭后补跑）。

## 2026-12-02 连接列表主机行新增 tab 显隐开关

- 背景/动机：同一主机常开多个终端 tab，用户希望临时聚焦其他主机时能把某主机的 tab 整体从主区 TabBar 隐藏，减少标签栏噪音；且需要保留「点选具体会话即可临时显示」的快捷路径，而非强制先取消隐藏。
- 关键改动点：
  - `paneStore` 新增 `hiddenHostTabs`（Set\<hostId\>，整体替换保证响应式）与 `toggleHostTabsHidden` action，作为显隐状态单一数据源；仅内存态，tab 不持久化故无需落盘。
  - `PaneView` leaf 的 TabBar 渲染列表改为 `barTabs`：过滤「隐藏主机的 tab」，仅激活中的那个例外（切走自动再隐藏）；显示区 TerminalCanvas 循环不过滤，保持全部挂载 + v-show 语义，避免后台终端组件销毁重建丢失输出订阅（性能红线）。
  - `SessionPanel` 连接列表主机行在会话数 badge 左侧新增眼睛按钮（张眼=展示、闭眼 accent 色=已隐藏），`@click.stop` 避免触发行选中/折叠；样式上按钮接管 `margin-left: auto` 推右、行内 badge 归零紧随其后（避免两个 auto margin 平分剩余空间）。
- 约束与权衡：隐藏粒度是主机级（按钮挂在主机行），单 tab 级显隐不做；`Ctrl+Tab` 全局切换（stepTab）仍会走到隐藏 tab 并激活显示——激活即例外可见，与「选中才显示」语义一致；本地 shell 的合成主机 tab（`local-*`，新建默认终端产生，不在连接列表）无入口也不受影响。
- 验证：`npm run build`（vue-tsc）零 error 后交付。

## 2026-12-02 编码规范改为 .agent Skill 单一源头，移除 docs 原文

- 背景/动机：编码规范同时存在于 `docs/` 原文与 `.agent/skills/myterm-coding-standard/references/` 副本两处，存在双源失同步风险；用户确认改用 Skill 内副本作为唯一源头，实现跨 IDE 复用。
- 关键改动点：
  - Skill 重构为标准 Agent Skills 格式：`.agent/skills/myterm-coding-standard/SKILL.md`（frontmatter name/description + 核心红线摘要）+ `references/rust-standard.md`、`references/frontend-standard.md`（完整规范全文副本，与原 docs 文件 SHA256 一致）。
  - 以 junction 链接接入各 IDE：`.trae/skills/myterm-coding-standard` 与 `.claude/skills/myterm-coding-standard` 均指向 `.agent` 下的 skill 目录（junction 为本地文件系统特性，不随 git 同步，协作者克隆后需自行创建）。
  - 经哈希比对确认副本一致后，移除 `docs/CODING_STANDARD.md` 与 `docs/TS_CODING_STANDARD.md`（回收站可恢复）；`docs/KEYMAP.md`、`docs/PROMPT_TEMPLATE.md` 非编码规范，保留。
  - 源码注释中的 `CODING_STANDARD 9.x` / `§17` 等按名称引用无需改动，可在 skill references 中检索到相同章节号。
- 约束与权衡：规范编辑入口从 `docs/` 转移到 `.agent/skills/.../references/`（改规范即改副本，改完无需同步）；放弃此前「Skill 提炼入口、docs 为人读原文」的双文件方案；`.agent` 不被 IDE 自动加载，依赖 junction 桥接。
- 验证：`Get-FileHash` 比对 docs 原文与 references 副本 SHA256 完全一致后删除；junction 建成后实测经链接可读取 `SKILL.md` 与 `references/`。

## 2026-12-02 变更记录移至仓库根目录 + 编码规范封装为项目级 Skill

- 背景/动机：变更日志是 AI 协作高频读写入口，放 `docs/` 层级偏深；编码规范此前只有人读文档，AI 助手需要每次手动索引，封装成项目级 Skill 后可随工程发布并被自动加载。
- 关键改动点：
  - `docs/AICHANGELOG.md` 经 `git mv` 移至仓库根目录 `AICHANGELOG.md`；同步修正活引用（`.agent/conventions.md` 三处、`src/session/ssh.rs` 注释一处），changelog 内部历史条目按规约不改写，`docs/` 内引用本就写「仓库根目录」无需调整。
  - 新增 `.trae/skills/myterm-coding-standard/SKILL.md`：规约索引 + 硬红线 + 交付门槛 + AICHANGELOG 四段式 + 快捷键冲突二次确认 + 文档同步 + Git 工作流。放在 TRAE 项目 Skill 标准发现路径 `.trae/skills/`（`.agent/` 下不会被自动加载），随工程提交发布。
  - `.agent/conventions.md` 规约索引表新增 Skill 入口一行，并说明其与 `docs/` 原文的关系（Skill 是执行入口，人读以原文为准）。
- 约束与权衡：Skill 内容从既有规约提炼为「入口 + 红线 + 门槛」，不复制全文，避免与 `docs/` 原文双源失同步；skill 位置与最初设想的 `.agent/` 不同，是自动发现的硬性要求。
- 验证：Skill frontmatter/name/description 按 Create 规范逐项自检通过（name 与目录一致、description 无冒号空格、含触发条件）；引用的规约文件与组件路径均实际存在。

## 2026-11-29 README 重写为正式对外项目说明

- 背景/动机：原 `README.md` 定位为内部精简版，仅有构建说明，无法直接用于 AtomGit 等公开仓库首页。
- 关键改动点：
  - 重写 `README.md`：新增项目简介、功能特性（终端 / SSH 与主机 / 文件管理 / 效率工具 / 外观）、技术栈、目录结构、环境要求、快速开始、配置与数据、常用快捷键、文档索引、平台限制与致谢。
  - 构建章节按当前 `tauri.conf.json` 更新：`bundle.active=true`、`targets=all`，产物含 `target/release/bundle/` 安装包；补充 Linux 构建依赖与便携模式说明。
  - 快捷键表与 `frontend/src/stores/panelStore.ts` 的 `PANEL_SHORTCUTS`、`docs/KEYMAP.md` 逐项核对后写入。
- 约束与权衡：仅改文档，不动代码与依赖；仓库当前无 `LICENSE` 文件，故未声明许可证，也未放置无实际文件的截图占位。
- 验证：文档中的版本号、构建脚本、数据目录、快捷键与源码/配置实际值逐项核对；纯文档改动无需编译。

## 2026-11-29 主机右键菜单将「打开」置顶

- 背景/动机：打开主机是右键菜单里最常用的操作，原先排在中段。
- 关键改动点：`frontend/src/components/GroupTree.vue` 主机右键菜单顺序调整为：打开、重命名、编辑、复制为新主机、删除。
- 约束与权衡：仅调整顺序，无逻辑变化。
- 验证：`npx vue-tsc --noEmit` 通过。

## 2026-11-29 前端目录归拢：工具模块收进 lib/、主题相关收进 theme/

- 背景/动机：`frontend/src` 根目录混放 12 个工具/引导模块，层级不清晰，找代码需要先猜位置。
- 关键改动点：
  - 新增 `frontend/src/lib/`：`commands`、`fastTooltip`、`overlayScrollbar`、`escClose`、`shortcuts`、`panelFocus`、`statusTips`、`historyTrie`、`cursorTrace`。
  - 新增 `frontend/src/theme/`：`theme`、`bootTheme`、`nerdIcons`、`nerd-font.css`。
  - 同步更新 `App.vue`、`main.ts`、stores 及 16 个组件的 import 路径。
  - `nerd-font.css` 内字体相对路径由 `./assets/fonts/...` 改为 `../assets/fonts/...`，避免移动后字体 404。
- 约束与权衡：只做文件移动与路径替换，不改逻辑；`components` 仍保持平铺，超大组件拆分另行安排。
- 验证：`npx vue-tsc --noEmit` 通过；`npm run build` 通过，字体被正确打包为 `dist/assets/AdwaitaMonoNerdFont-Regular-*.ttf`。

## 2026-11-29 删除分组支持选择「主机上移」或「一并删除」

- 背景/动机：此前删除分组只能把主机迁移到上一级，无法连同组内主机一起删除。
- 关键改动点：
  - `frontend/src/stores/sessionStore.ts` 的 `deleteGroup(groupId, { deleteHosts })`：`deleteHosts` 为真时逐个调用 `deleteHost`（关闭终端并同步 `remove_host` / `host_remove`），否则沿用迁移到上一级。
  - `frontend/src/components/GroupTree.vue` 分组右键菜单：空分组显示「删除分组」；有主机时显示「删除分组（主机上移）」与「删除分组及主机」，各自给出对应确认文案。
- 约束与权衡：本地环境分组仍受保护；一并删除不逐个弹确认，由分组级确认覆盖。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：有主机的分组右键出现两个选项，行为分别符合预期。

## 2026-11-29 本地环境分组禁止删除

- 背景/动机：本地环境分组由本机 shell 自动生成，误删会让本机 shell 入口消失。
- 关键改动点：
  - `frontend/src/stores/sessionStore.ts` 将 `LOCAL_ENV_GROUP` 提升为模块级导出常量；`deleteGroup` 遇到路径为「本地环境」的分组直接返回。
  - `frontend/src/components/GroupTree.vue` 右键该分组时显示禁用的「本地环境不可删除」，不提供删除操作。
- 约束与权衡：UI 按分组名判定（顶层为本地环境），其它同名嵌套分组也会显示禁用，属罕见场景。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：右键本地环境分组无删除项，其它分组仍可删除。

## 2026-11-29 点击分组/空白处取消主机选中

- 背景/动机：主机列表选中主机后，点击分组标题或其他区域选中态仍保留，像被粘住。
- 关键改动点：`frontend/src/stores/sessionStore.ts` 新增 `clearHostSelection`；`frontend/src/components/SessionPanel.vue` 在捕获阶段监听 `pointerdown`，目标不在 `.sp-item` 上且有选中主机时清空 `selectedHostId`。
- 约束与权衡：只清主机高亮，不改 `selectedSessionId`，主区终端不受影响；点击右键菜单项时同样会清除，属操作后自然结束。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：点击分组、空白、其他面板后主机高亮消失；点击主机行仍保持选中。

## 2026-11-29 分组支持右键删除

- 背景/动机：分组只能新建和拖拽，无法删除。
- 关键改动点：
  - `frontend/src/stores/sessionStore.ts` 新增 `deleteGroup(groupId)`：递归收集分组子树内主机并迁移到上一级（根级即无分组），同步 `set_host_group` / `host_set_group` 持久化，再移除分组节点。
  - `frontend/src/components/GroupTree.vue` 分组标题增加右键菜单（`kind` 区分主机 / 分组），根容器不提供删除；组内仍有主机时确认提示「N 台主机将移动到上一级分组」。
- 约束与权衡：分组本身不落库，删除空分组后重启不会恢复；删除分组会连同子分组一起移除，主机不删除只上移。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：右键分组出现「删除分组」；非空分组提示数量，确认后主机上移、分组消失。

## 2026-11-29 主机列表支持选中，右键先选中再弹菜单

- 背景/动机：主机列表单击没有选中态，右键弹出菜单后看不出菜单作用于哪台主机。
- 关键改动点：`frontend/src/components/GroupTree.vue` 单击主机调用 `session.selectHost(h.id)`；右键菜单打开前先选中该主机；行节点增加 `sel` 类与本地选中样式（弱蓝填充 + 左侧 accent 条，与连接树一致）。
- 约束与权衡：选中只改变高亮，不切换主区会话；开终端仍需双击或右键「打开」。复用全局 `selectedHostId`，与连接树状态保持一致。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：单击 / 右键主机时出现选中高亮，菜单打开期间保持。

## 2026-11-29 主机表单标签右对齐

- 背景/动机：字段标签左对齐时长短不一，右侧参差，视觉不够整齐。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 的 `.host-form .modal-row > span` 增加 `text-align: right`。
- 约束与权衡：仅主机表单生效，私钥侧挂面板保持原样；输入框起始位置不变。
- 验证：`npx vue-tsc --noEmit` 通过。

## 2026-11-29 加宽主机表单标签列，修复 DISPLAY 重叠

- 背景/动机：标签列固定 44px，「DISPLAY」这类较长标签会溢出压到右侧输入框上。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 主表单容器加 `.host-form`，标签列改为 `width: 4.8em`（随界面字号缩放）；私钥侧挂面板不受影响。
- 约束与权衡：所有输入框左边缘统一右移，X11 勾选框仍与输入框对齐。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：DISPLAY 标签完整显示且不与输入框重叠。

## 2026-11-29 调整 X11 提示措辞

- 背景/动机：原「需本地 X Server（如 VcXsrv）·去设置配置」表述生硬，没有说明入口在哪。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 提示改为「转到设置中心配置 X Server」，「设置中心」保持可点击并跳转设置页。
- 约束与权衡：仍保持单行（`white-space: nowrap`）。
- 验证：`npx vue-tsc --noEmit` 通过。

## 2026-11-29 修正 X11 勾选框与输入框左对齐

- 背景/动机：X11 勾选框继承了 `.modal-row input` 的 `flex: 1` 与 8px 内边距，视觉左边缘比上方输入框偏右。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 为 `.x11-toggle input[type="checkbox"]` 增加专用样式（`flex: 0 0 auto`、14×14、margin/padding 0），使其与文本输入框同一左起点。
- 约束与权衡：仅影响 X11 勾选框，不改动全局 `.modal-row input` 规则。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：勾选框左边缘与上方输入框对齐。

## 2026-11-29 精简 X11 提示文案为一行

- 背景/动机：X11 勾选行旁的提示与展开后的指引段落内容重复、占多行。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 提示精简为「需本地 X Server（如 VcXsrv）·去设置配置」，并 `white-space: nowrap` 保证单行；删除展开区里重复的 `.x11-guide` 段落及样式。
- 约束与权衡：说明集中到勾选行，DISPLAY / Cookie 的用法由各自 placeholder 承担。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：提示保持一行、弹窗宽度不变。

## 2026-11-29 X11 提示增加「去设置配置」引导

- 背景/动机：X11 勾选项旁的提示只说明可转发，没有指出 VcXsrv 需先在设置中配置路径。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 提示文案补充引导，并新增「去设置配置」链接；点击关闭主机弹窗并 `panel.selectPanel("settings")` 跳到设置页。链接用 `@click.stop.prevent`，避免触发外层 label 的勾选。
- 约束与权衡：跳转是主动操作，未保存的主机表单内容会丢弃（与 X11MissingDialog 的「打开设置」一致）。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：点击链接不切换勾选，并打开设置页。

## 2026-11-29 X11 明细展开改为平滑过渡

- 背景/动机：勾选「X11 转发」会让添加主机弹窗高度瞬间变化，观感突兀。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 将 DISPLAY / Cookie / 指引包进 `.x11-details`，用 `grid-template-rows: 0fr ↔ 1fr` + `transition` 做展开收起动画；明细常驻 DOM，收起时 `overflow: hidden` 裁剪，输入框在未启用时 `disabled`。
- 约束与权衡：依赖 WebView2 对 grid 行高过渡的支持（Chromium 117+）；不支持时退化为瞬时展开，功能不受影响。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：勾选 / 取消 X11 时高度平滑变化，无瞬间跳变。

## 2026-11-29 主机名留空时默认使用「用户@IP」

- 背景/动机：新建主机时名称留空只回退到 IP，辨识度不足；改为默认 `用户@IP`。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 名称兜底改为 `用户@IP`（未填用户时退回 IP），并同步主机名输入框提示文案。
- 约束与权衡：与 `sessionStore.createHost` 的兜底规则保持一致。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：填了用户名和 IP、名称留空保存后，列表显示 `user@ip`。

## 2026-11-29 添加主机默认不自动连接

- 背景/动机：添加主机点「确定」会立即发起连接，但多数情况下用户只想先登记到列表；改为默认只添加，连接作为独立动作。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 新增 `saveHost(connect)`，`confirmHost()` 仅保存、`confirmAndConnect()` 保存并连接；新建时底部按钮变为「取消 / 添加并连接 / 添加」，编辑时为「取消 / 保存」，补全凭据场景保持「保存并连接」；输入框 Enter 等同「添加」。
- 约束与权衡：`createHost(payload, false)` 复用复制主机的「只保存不连接」路径；补全凭据流程仍强制连接。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：点「添加」只出现在列表、不建 tab；点「添加并连接」才开终端。

## 2026-11-29 修复主机颜色「恢复默认」导致的黑色/透明图标

- 背景/动机：添加主机时点颜色区「×」，原生取色器因空值被渲染成黑色；保存后列表图标回退到偏淡的品牌色，在浅色主题下几乎透明。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 新增 `DEFAULT_HOST_COLOR`（色板高饱和蓝 `#40a9ff`）；`hostColor` 始终为有效色值，「×」改为重置到该默认色而非空串；编辑无显式颜色的主机时取 `hostGlyphColor(h)`，使预览与列表实际色一致。
- 约束与权衡：不再用空串表示「未设色」，避免 `<input type="color">` 把空值渲染成黑色；旧版默认蓝 `#89b4fa` 仍按未设色处理。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：点「×」后取色器与图标变蓝、列表图标同为蓝色且清晰可见。

## 2026-11-29 添加主机图标做水平视觉居中补偿

- 背景/动机：用户反馈添加主机的图标字形看起来偏右。排查为 Nerd Font 字形左右 bearing 不对称，flex 居中的是字宽盒而非可见墨迹，属于字体度量特性，不是布局错位。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 图标字面外包 `.icon-glyph`，统一 `transform: translateX(-1px)` 做视觉补偿。
- 约束与权衡：仅作用于添加主机弹窗的图标网格；若实际偏移量不同，只需调这一个 1px。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认图标是否居中，不居中可继续微调。

## 2026-11-29 主机密码框改用常驻显示/隐藏按钮

- 背景/动机：原密码框依赖浏览器原生 reveal 按钮，该按钮只在焦点态出现，切走窗口/失焦后就消失，已输入的密码无法再切换可见。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 密码输入包进 `.pw-field`，新增自定义眼睛按钮 `.pw-toggle`（有内容时常驻），点击在 `password` / `text` 间切换；用 `::-ms-reveal { display: none }` 隐藏 WebView2 原生按钮避免重复；弹窗打开时重置为隐藏态。
- 约束与权衡：本次只处理主机密码框；按钮显示与输入焦点无关，失焦后仍可切换。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：输入密码后切到别的窗口再回来，眼睛按钮仍在，可正常切换明文 / 密文。

## 2026-11-29 添加主机认证方式与凭据合并为一行

- 背景/动机：用户希望「认证方式」和「密码 / 密钥」放在同一行：左侧下拉选择密码或密钥（默认密码），右侧按选择显示密码框或密钥下拉，减少纵向占用。
- 关键改动点：
  - `frontend/src/components/NewHostDialog.vue` 用 `authMode` 可写 computed 替代原分段按钮；认证行改为「认证 + 方式下拉 + 凭据控件」，历史 `key_inline` 统一显示为「密钥」；删除 `selectKeyAuth` 与 `.auth-seg` 样式，新增固定宽度 `.auth-mode-select`。
  - `frontend/src/stores/sessionStore.ts`：`openHostNewTab` 按 `authMethod` 只传对应凭据（`key` → `keyId`；`key_inline` → `keyData`；密码 → 都不传），避免切换认证方式后仍误用旧凭据。
- 约束与权衡：不改后端与数据模型；历史内联私钥主机仍可在下拉里改为库中密钥。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：同行内切换密码 / 密钥即时切换右侧控件；切换后连接使用对应凭据。

## 2026-11-29 主机弹窗分层关闭：先关私钥面板再关弹窗

- 背景/动机：右侧「添加新私钥」面板是弹窗之上的一层，点空白处应先关最上层，而不是把主机弹窗一起关掉。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 新增 `closeTopLayer()`，遮罩 `@click.self` 与 `v-esc-close` 都改为调用它：`showKeyImport` 为真时先 `cancelKeyImport()`，否则才 `cancelHost()`。
- 约束与权衡：面板与主机弹窗的 Esc 行为保持一致；点击面板或弹窗内部不受影响。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：面板打开时点空白只关面板，再点一次才关主机弹窗；Esc 同理。

## 2026-11-29 移除主机密钥下拉的空密钥提示

- 背景/动机：下拉里已有「＋ 添加新私钥…」，点开即可看到引导，额外的「暂无密钥，请先在 SSH 密钥面板生成或导入私钥」文字显得冗余。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 删除该提示，仅保留历史内联私钥主机的替换提示。
- 约束与权衡：不影响下拉选项与导入流程；`.auth-key-empty` 样式仍被旧内联提示复用。
- 验证：`npx vue-tsc --noEmit` 通过。

## 2026-11-29 移除添加主机的口令字段

- 背景/动机：导入私钥时口令已用于解密并归一为未加密私钥存储，连接按 `keyId` 取用无需再传口令；内联粘贴入口也已移除，主机级口令字段失去作用。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 删除「口令」行与 `keyPassphrase` 状态（含打开弹窗时的赋值/重置），保存载荷不再传 `keyPassphrase`。
- 约束与权衡：历史 `key_inline` 主机已存的口令不会被清空——`updateHost` 对未传字段沿用原值；导入面板里用于解密的口令保留。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：密钥库认证表单不再出现口令；已有内联私钥主机仍可正常连接。

## 2026-11-29 主机密钥下拉支持直接添加新私钥

- 背景/动机：用户希望在「密钥」下拉里直接新增私钥，而不是先跳到 SSH 密钥面板；粘贴窗口从弹窗右侧展开，不打断当前主机表单。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 下拉新增哨兵项「＋ 添加新私钥…」，选中后在弹窗右侧展开 `.key-import-panel`（名称 / 私钥 / 口令 + 导入）；导入调用 `ks.importKey()`，成功后自动选中新密钥并切到 `key`；导入或取消都会清空粘贴内容，弹窗每次打开也会清空。
- 约束与权衡：面板用绝对定位挂在弹窗右侧（`left: calc(100% + 10px)`），窗口过窄时可能贴近或超出视口，后续可按需加自适应；后端仍是现有的 `key_import` 加密存储。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：下拉选「添加新私钥」右侧展开面板、导入成功后下拉自动选中、取消或再次打开不残留私钥内容。

## 2026-11-29 主机认证移除粘贴私钥，仅允许从密钥库选择

- 背景/动机：用户希望「密钥」认证只从密钥库选择，不再支持在主机弹窗里粘贴内联私钥；缺少密钥时给出引导。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 删除「来源」分段与内联私钥 textarea / `inlineKeyData`，认证保留「密码 / 密钥」，密钥行只保留下拉选择；无密钥时提示「请先在 SSH 密钥面板生成或导入私钥」；选择密钥时自动把认证方式切到 `key`；移除不再使用的 `.auth-key-area` 样式。
- 约束与权衡：后端仍保留 `key_inline` 兼容历史主机。编辑这类主机时下拉提示「当前使用内联私钥；选择库中的密钥可替换」，不选则保存后原凭据仍保留（`updateHost` 对空 `keyData` 沿用原值）；选定库中密钥即切换为 `key`。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：新建主机只能从密钥库选密钥；无密钥时有引导；编辑内联私钥主机不会丢配置。

## 2026-11-29 主机保存放宽校验并在连接时补全凭据

- 背景/动机：用户希望保存主机时只要求主机地址，用户名/密码/密钥可留空；等到实际连接时再补全，避免为了保存而被迫填写凭据。
- 关键改动点：
  - `frontend/src/components/NewHostDialog.vue`：`canConfirm` 改为仅校验主机地址非空；名称留空时用地址兜底；补全流程下额外要求对应凭据齐全；`confirmHost` 保存后若处于补全流程则自动继续连接；弹窗标题在补全时显示「补全登录凭据」并给出提示。
  - `frontend/src/stores/sessionStore.ts`：新增 `hasCredential()` 与 `connectAfterHostEdit`；`openHostNewTab()` 遇到缺凭据的 SSH 主机不再直接开 tab，而是打开编辑弹窗并置位补全流程。
  - `frontend/src/components/PaneView.vue`：`openHostNewTab` 返回空串（改走补全弹窗）时不再激活空 tab。
- 约束与权衡：补全的凭据会随「确定」写回主机（沿用现有加密存储），下次连接不再提示；普通保存不填凭据不会触发连接。名称自动用地址兜底，避免分组树出现空白行。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：仅填地址即可保存；双击缺凭据主机弹出补全框，填好后自动连上；取消后不发起连接。

## 2026-11-29 添加主机表单调整字段顺序

- 背景/动机：用户希望「主机名」「分组」放到「端口」下面，让 IP/用户/认证/端口等连接参数更集中，名称与归类信息靠后。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 将「主机名」「分组」两行从弹窗底部移到「端口」之后、「X11 转发」之前，字段绑定与校验不变。
- 约束与权衡：纯模板顺序调整，不涉及数据与校验；分组下拉的展开/失焦逻辑随块移动，行为保持一致。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：字段顺序符合预期，分组下拉仍可正常展开选择。

## 2026-11-29 添加主机认证方式合并为「密码 / 密钥」

- 背景/动机：用户反馈「密钥库」和「私钥」并列在认证方式里不易理解，二者本质都是公钥认证，差别只是私钥来源。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 顶部认证只保留「密码 / 密钥」；选密钥后新增「来源」分段「密钥库 / 粘贴私钥」，分别对应原 `key` / `key_inline`；密钥库下拉为空时提示先在 SSH 密钥面板导入；新增 `selectKeyAuth()`，从密码切到密钥时默认选密钥库，编辑已有主机按 `keyId`/内联自动落到对应来源。
- 约束与权衡：仅改前端交互，`authMethod`、`keyId`、`keyData` 等后端字段与校验逻辑不变，历史主机数据无需迁移。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：密码↔密钥切换、两种来源切换、编辑已有密钥主机回填来源均正常。

## 2026-11-29 添加主机默认图标色改用高对比色板

- 背景/动机：用户反馈添加主机时默认图标颜色不够醒目。原色板复用 Catppuccin 柔和强调色，首项为近白 `#cdd6f4`，随机默认色偏灰、低对比，浅色主题下尤其不清。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 新增独立 8 色高饱和预设（红/橙/黄/绿/青/蓝/紫/粉），随机默认色从该色板取；「恢复默认色」预览回退由固定 `#cdd6f4` 改为 `var(--fg)` 随主题自适应；色块尺寸 18→20px 并加内描暗边，选中态改为 2px 外环 + 内边。
- 约束与权衡：仅影响「添加主机」的图标色预设，不改 `theme.ts` 的 `ACCENT_SWATCHES`（终端 tab 标签色仍用原柔和色板）；已存在主机的图标色不受影响。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：新建主机色块清晰可辨、随机默认色醒目、点 × 恢复默认后在深浅主题下图标仍看得见。

## 2026-11-29 版本号升级到 0.7.0

- 背景/动机：本批新增 RSA 密钥生成、弹窗 Esc 关闭等功能，按用户确认将应用版本从 0.6.0 提升到 0.7.0（次版本号）。
- 关键改动点：同步更新 `package.json`、`package-lock.json`（根节点 + `packages[""]`）、`Cargo.toml`、`Cargo.lock`（仅 `myterm` 包）、`tauri.conf.json`、`frontend/package.json`、`frontend/package-lock.json`（根节点 + `packages[""]`）。
- 约束与权衡：`Cargo.lock` 中其它 `0.6.0` 为依赖 crate 自身版本，未改动；所有应用版本声明保持一致，避免后续 `cargo`/`npm` 自动改写差异。
- 验证：全仓版本声明统一为 `0.7.0`（已 grep 核对）。

## 2026-11-29 弹窗支持 Esc 关闭

- 背景/动机：用户要求所有弹窗在按下 Esc 时自动关闭。此前仅「关于」「X11 转发未就绪」各自实现了 Esc；「添加主机」「新建分组」「群发目标」「SSH 密钥（生成/导入/凭据）」「快速命令（命令/分组）」只能点取消或遮罩关闭。
- 关键改动点：
  - 新增全局指令 `frontend/src/escClose.ts`（`v-esc-close`）：弹窗挂载期间注册窗口级捕获监听，卸载即移除；多弹窗并存时仅最后挂载（最上层）响应；`isComposing` 时放行给 IME；带 `data-esc-ignore` 的控件内部不触发关闭。
  - `frontend/src/main.ts` 注册 `app.directive("esc-close", vEscClose)`。
  - 为 `NewHostDialog`、`SessionPanel`（新建分组）、`BroadcastTargetDialog`、`SshKeysPanel`（生成/导入/凭据三个弹窗，`ks.busy` 期间不关闭）、`QuickCommandsPanel`（命令/分组两个弹窗）的遮罩层加 `v-esc-close`。
  - `QuickCommandsPanel` 快捷键录制输入框加 `data-esc-ignore`，保证录制时 Esc 仍是「清除已录制组合」而非关闭弹窗。
- 约束与权衡：`AboutDialog`、`X11MissingDialog` 原已有各自的 Esc 逻辑（含焦点处理），保持不动；指令采用捕获阶段并 `stopPropagation`，避免 Esc 继续下发到终端/IME 层。
- 验证：`npx vue-tsc --noEmit` 通过。实机需用户确认：上述弹窗按 Esc 均关闭；快捷键录制框内按 Esc 只清除组合不关弹窗；弹窗关闭后终端内 Esc 仍正常发送。

## 2026-11-28 支持生成 RSA 密钥

- 背景/动机：用户问「RSA 不能自动生成吗」。此前 `key_generate` 仅支持 ed25519，因为生成走 `ring`，而 ring 不支持 RSA 密钥生成；`russh` 已开启 `rsa` 特性，具备生成能力，只是没接。
- 关键改动点：
  - `Cargo.toml` 新增 `rand = { version = "0.10", features = ["thread_rng"] }`（与 ssh-key 使用的 rand_core 0.10 对齐，复用 russh 已引入版本）。
  - `src/key_manager.rs::key_generate` 改为按类型分支：ed25519 仍走 ring 种子；新增 `rsa` 分支用 `PrivateKey::random(&mut rand::rng(), Algorithm::Rsa { hash: Some(HashAlg::Sha256) })`，由 ssh-key 默认生成 4096 位；未知类型返回错误。
  - `frontend/src/components/SshKeysPanel.vue` 生成弹窗的 rsa 选项文案由「请改用导入」改为「4096 位，生成较慢」；生成按钮在 `ks.busy` 时禁用并显示「生成中…」。
- 约束与权衡：RSA 固定 4096 位（`PrivateKey::random` 内 `DEFAULT_RSA_KEY_SIZE` 写死），生成约 0.5–3 秒，故加 busy 禁用防重复提交；Ed25519 路径与存储格式不变。若要 2048 位需改用 `rsa` crate 直接生成，本次未做。
- 验证：`cargo check`、`cargo clippy -- -D warnings`、`npx vue-tsc --noEmit` 均通过。实机需用户确认：SSH 密钥面板选 rsa 能生成、列表算法显示 rsa、可推送公钥并用它登录。

## 2026-11-28 放开 SSH 密钥管理面板入口

- 背景/动机：用户发现在「添加主机」里选「密钥库」时下拉为空。排查确认密钥的生成/导入/保存能力与 SSH 密钥面板 UI 均已实现，但入口被 `ALWAYS_DISABLED = ["ssh-keys"]` 硬编码关闭，界面上无法打开面板，等同于不可用。
- 关键改动点：`frontend/src/stores/panelStore.ts` 把 `ssh-keys` 从 `ALWAYS_DISABLED` 移入 `ALWAYS_AVAILABLE`（不依赖是否有终端会话，无终端也能管理密钥），删除 `ALWAYS_DISABLED` 常量；`frontend/src/components/ActivityBar.vue` 移除「SSH 密钥管理暂未开放」的特殊禁用提示；同步订正 `App.vue`、`ActivityBar.vue` 中「暂未开放」相关注释。
- 约束与权衡：面板经活动栏图标与 `Alt+Shift+D` 打开；「推送公钥」仍要求当前有活动终端会话（无会话时面板内提示先打开终端），生成/导入/删除不受影响。生成目前仅支持 Ed25519，其它类型仍走「导入」。
- 验证：`npx vue-tsc --noEmit`（0 error）。实机需用户确认：活动栏 SSH 密钥图标可点、能生成/导入密钥，随后「添加主机 → 密钥库」下拉能看到该密钥并成功连接。

## 2026-11-28 版本号升级到 0.6.0

- 背景/动机：用户要求把应用版本从 0.5.0 升级到 0.6.0，作为本批 UI 改进后的新版本。
- 关键改动点：`package.json`、`package-lock.json`（根节点与 `packages[""]` 两处）、`Cargo.toml`、`Cargo.lock`（仅 `myterm` 包条目）、`tauri.conf.json`、`frontend/package.json` 与 `frontend/package-lock.json`（两处）的版本号统一改为 `0.6.0`。
- 约束与权衡：`Cargo.lock` 里其他 crate 的 `0.5.0` 是依赖自身版本，未改动；前端私有包版本与主应用保持一致，避免同一仓库出现两套版本号。
- 验证：已核对各版本声明文件一致，均为 0.6.0。

## 2026-11-28 移除标题栏统一菜单，logo 点击打开「关于」

- 背景/动机：用户认为标题栏三横线菜单已无必要——各项功能都有独立入口，菜单反而占位；希望点击左上角 logo 直接打开「关于」。
- 关键改动点：
  - `frontend/src/components/TitleBar.vue`：删除三横线菜单按钮、`menus` 数据、`openMenu/closeMenu/runItem` 与文档点击关闭逻辑，移除 `useSessionStore` 依赖及下拉菜单相关样式；logo 改为 `.tb-logo-btn` 按钮，`@click.stop` 置 `store.showAboutDialog = true`（保留 `@mousedown.stop` 防拖拽）；`CommandCenter` 去掉 `@activated="closeMenu"`；布局快捷键 Ctrl+B / Ctrl+Alt+B / Ctrl+Shift+B / Ctrl+, 保留，仅去掉对菜单的关闭调用。
  - 同步更新 `panelStore.ts`、`sessionStore.ts`、`MainArea.vue`、`AboutDialog.vue` 中仍称「标题栏菜单」的注释；`docs/KEYMAP.md` 更正 logo 行为与行号开关入口说明。
- 约束与权衡：核实菜单项均有替代入口后移除——添加主机/新建群发走侧栏、布局开关有右侧按钮与快捷键、行号/时间戳在设置页与终端右键菜单、设置/主题有活动栏图标与 Ctrl+,、关于改由 logo 打开；未丢失可达路径。logo 命中区 26×26，略大于 18px 图标。
- 验证：`npx vue-tsc --noEmit`（0 error）。实机需用户确认：点击 logo 弹出关于弹窗、标题栏不再有三横线、右侧布局按钮与 Ctrl+B 等快捷键仍正常。

## 2026-11-28 分区工具按钮改为悬停整个分区即显示

- 背景/动机：主机列表、连接列表的工具按钮此前仅鼠标悬停标题行才淡入，入口偏隐蔽；用户要求鼠标进入对应章节区域（标题或列表）即出现。
- 关键改动点：`frontend/src/components/SessionPanel.vue` 的显隐选择器由 `.sp-head:hover .sp-tools` 改为 `.sp-section:hover .sp-tools`，标题或列表任意位置悬停都触发淡入；对应注释同步。
- 约束与权衡：仅调整悬停触发范围，按钮位置、淡入动画（0.12s）与其他分区工具行为不变；该规则为 SessionPanel scoped，不影响其他面板。
- 验证：纯样式改动，无构建影响（未改 TS / 模板逻辑）。

## 2026-11-28 全局悬停提示加速（自绘快速 tooltip）

- 背景/动机：用户反馈鼠标悬停按钮后提示出现太慢。原生 `title` 的弹出延迟由系统/WebView2 控制（约 0.5–1s），CSS/JS 无法调整，只能自绘提示层接管。
- 关键改动点：
  - 新增 `frontend/src/fastTooltip.ts`：在捕获阶段委托 `pointerover`，命中带 `title` 的元素时读取文本并同步移除 `title` 以阻止系统原生提示，`SHOW_DELAY=120ms` 后弹出单例气泡；`pointerout` / `pointerdown` / `scroll` / `blur` 时收起并还原 `title`；气泡优先显示在元素上方，空间不足翻到下方并夹在视口内；样式引用 `--bg-panel` / `--fg` / `--border` / `--ui-font-size` 主题变量，`pointer-events:none` 不挡鼠标。
  - `frontend/src/main.ts`：挂载前调用 `installFastTooltip()` 安装一次。
- 约束与权衡：只接管 DOM、不改各组件模板，现有 `title` 全部自动生效；临时移除 `title` 后若组件在悬停期间重新写入则不覆盖；未引入第三方提示库。全局接管意味着所有 `title`（含终端/面板）统一走新气泡。
- 验证：`npx vue-tsc --noEmit`（0 error）。实机需用户确认：悬停按钮提示明显变快、位置不越界、点击/滚动后不残留。

## 2026-11-28 连接列表新增「新建群发」入口并重画喇叭图标

- 背景/动机：用户希望在连接列表上直接新建群发，不必每次走标题栏「连接」菜单；同时反馈原喇叭图标偏小。
- 关键改动点：`frontend/src/components/SessionPanel.vue` 的「连接列表」分区头新增 `.sp-tools` 工具组与「新建群发」按钮，点击 `@click.stop` 置 `session.showBroadcastDialog = true`（与菜单同一入口，不误触分区折叠）；喇叭图标重画为更大锥体 + 右侧两道声波，填满 16×16 视域；`.sp-tools` 的注释同步补上该按钮。
- 约束与权衡：沿用分区头工具按钮「悬停淡入」的统一规则，与主机列表那组按钮观感一致；复用现有 `BroadcastTargetDialog`，不新增弹窗逻辑。
- 验证：`npx vue-tsc --noEmit`（0 error）。实机需用户确认：连接列表标题悬停出现喇叭按钮，点击弹出群发目标选择弹窗，图标在 20px 按钮内大小合适。

## 2026-11-28 「新建连接」统一更名为「添加主机」

- 背景/动机：主机列表分区头加号的实际行为是登记一台主机，而侧栏下方另有「连接列表」指活跃会话，两个「连接」概念冲突；用户确认改名为「添加主机」。
- 关键改动点：`frontend/src/components/SessionPanel.vue` 加号按钮 title 改「添加主机」；`frontend/src/components/TitleBar.vue` 菜单项改「添加主机…」；`frontend/src/components/NewHostDialog.vue` 弹窗标题改「添加主机 / 编辑主机」；`NewHostDialog.vue`、`sessionStore.ts`、`App.vue`、`theme.ts`、`nerdIcons.ts` 中相关注释同步更新（并把过时的「会话管理」分区名订正为「主机列表」）。
- 约束与权衡：仅改文案与注释，`requestCreateHost` 等逻辑与入口不变；编辑态标题一并改为「编辑主机」以保持语义一致。
- 验证：纯文案/注释改动，无逻辑影响；`npx vue-tsc --noEmit`（0 error）。

## 2026-11-28 三栏显隐快捷键改为 Alt+F1

- 背景/动机：用户要求把一键切换三栏显隐的 `Alt+\`` 改成 `Alt+F1`，避免反引号在部分键盘布局 / 输入法下的死键问题。
- 关键改动点：`frontend/src/App.vue` 的 `onGlobalShortcut` 在仅 Alt 修饰分支把物理键位判定从 `Backquote` 改为 `F1`，阻止默认行为与冒泡后统一翻转活动栏、左右侧栏；`docs/KEYMAP.md` Alt 章节的表格与说明同步更新。
- 约束与权衡：仍只拦截带 Alt 的组合，裸 `F1` 继续透传给 shell（CMD 的逐字符回放上条等键位不受影响）；判定用 `e.code` 而非 `e.key`，避开布局差异。该键为硬编，不进入 `ShortcutConfig`，设置页仍不可改；与现有 `Alt+Shift+字母` 的 Dock 面板键无冲突。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、IDE 诊断 0 条。实机需用户确认：终端聚焦与窗口聚焦下按 `Alt+F1` 能一次隐藏活动栏 + 左右侧栏、再按一次全部恢复；中文输入法下可命中；裸 `F1` 在 CMD 中仍可逐字符回放上条。

## 2026-11-28 仅有真实输入时才滚回光标

- 背景/动机：用户反馈内容超过一屏后滚到历史区，鼠标选择并松开（以及随后按方向键 / 功能键 / 快捷键）时视口会自动跳回光标，打断历史查看。期望鼠标操作与快捷键都不搬动视口，只有在真正输入内容时才回到光标。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 把 `dismissSelectionForInput()` 改为 `onActualInput()`——不再以「有选区」为前提，清选区与 `scrollToPrompt()` 一起只在真实输入落地时执行；`onKeydown` 移除通用分支的无差别调用，改为只在 Enter / Backspace / 可打印字符分支调用；方向键、Home/End、Esc、Ctrl+C、Tab 等只转发字节、不写入命令行内容的按键不再触发。粘贴、输入法上屏、采用历史候选等原有真实输入路径统一改走 `onActualInput()`。
- 约束与权衡：清选区与滚回光标绑定在同一入口，避免「高亮消失但视口不动」或「视口跳回但高亮还在」的割裂；鼠标按下 / 松开、滚轮、滚动条拖拽、三击 / 双击选词、复制 / 全选 / Shift+PgUp/PgDn 均不调用该入口，选区与历史位置保持不动；无选区时回看历史后键入字符 / 退格 / 回车现在也会回到底部，这是本次语义调整的目标；`scrollToPrompt()` 仍只在 `display_offset>0` 或光标越界时发 IPC，已在底部不产生额外滚动。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、IDE 诊断 0 条。实机需用户确认：① 滚到历史区鼠标选择并松开，视口保持原位；② 选择后按方向键 / 功能键 / 复制 / 翻页，视口与选区保持；③ 历史区直接键入字符 / 退格 / 回车 / 粘贴 / 输入法上屏后视口回到提示符；④ 已在底部时输入不产生额外滚动。

## 2026-11-28 输入时自动取消鼠标选区并定位光标

- 背景/动机：用户反馈鼠标选中终端内容后直接输入，选区高亮仍保留、视口还停在历史行，希望有内容输入时自动取消选区并把屏幕定位到光标（提示符）处。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 新增 `dismissSelectionForInput()`——有选区时清空 `selection`、标脏重绘并复用 `scrollToPrompt()` 滚回实时底部；覆盖键盘透传（`onKeydown`）、输入法上屏（`onCompositionEnd`）、非组合文本输入（`onImeInput`）、所有粘贴路径（`writePastedText`，含快捷键 / 右键菜单 / 原生 paste）、历史候选采用（`acceptSuggest` / `acceptAndSubmitSuggest`）；Enter 与候选执行分支用函数返回值避免重复发送 `term_scroll_to`。
- 约束与权衡：只在「有选区」时清选区与滚动，不改变无选区时回看历史直接按键的行为；复制 / 全选 / 翻页等快捷键在清选区逻辑之前 return，选区保留以便继续操作；输入法组字未上屏（`text` 为空）不清选区；滚动复用既有 `scrollToPrompt`，已在底部且光标未越界时不发 IPC；选区清除经 rAF 统一重绘，不增加同步绘制开销。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、IDE 诊断 0 条。实机需用户确认：① 选中历史输出后键入字符 / 粘贴 / 输入中文，高亮立即消失且屏幕回到提示符；② 回看历史时输入，视口滚回实时底部；③ 选中后复制与 Shift+PageUp 翻页仍正常、不清选区。

## 2026-11-28 连接列表断线远程主机显示红点

- 背景/动机：用户发现连接列表父节点前的绿点是固定写死的，要求「跟远程机器断开连接显示成红色点」。此前断线会让 `connected=false`，主机直接从连接列表消失，看不到断开状态。
- 关键改动点：
  - `frontend/src/stores/sessionStore.ts`：`Host` 增加运行时标记 `everConnected`；`applySessionList` 收到 Rust 推送的 `connected`/`connecting` 且带地址时置位（以 `host_addr` 判定远程，不依赖后端可能返回 `unknown` 的 `host_type`）；新增 `connectionTreeHosts`，包含当前已连接主机与「曾连过、已断开、带地址」的远程主机。
  - `frontend/src/components/SessionPanel.vue`：连接树父节点及其展开/折叠全量判断改用 `connectionTreeHosts`；状态点按 `connected` 切换 `on`/`lost` 类并加连接状态 tooltip。
  - `frontend/src/components/side-panel-shared.css`：新增 `.sp-dot.lost`，使用主题 `--danger` 红色。
- 约束与权衡：`connectedHostList` 仍仅统计当前已连接主机，供状态栏「已连接主机」计数使用，断线项不计入；`everConnected` 是内存标记、重启重置，避免从未连过的 SSH 配置挤进连接列表；本地 shell 主机无地址，退出后不显示红点。远端断开、连接失败、主动关闭会话都会收到 `disconnected`，均显示红点——主动关闭的主机也保留红点条目，符合「曾连接过」的展示语义。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、IDE 诊断 0 条。实机需用户确认：① SSH 远端断开后连接列表保留该主机并显示红点；② 从未连接过的 SSH 主机不出现在连接列表；③ 状态栏「已连接主机」计数不含断线项；④ 本地 shell 终端退出后无红点残留。

## 2026-11-28 修复冷启动右键打开目录不生效

- 背景/动机：资源管理器右键「在此目录打开 MyTerm」，应用未运行时启动后没有进入对应目录；已运行时右键打开正常。
- 关键改动点：
  - `frontend/src/App.vue`：冷启动取到的目录（`take_open_directory`）改为等 `initSessionSync()` 完成后再 `openDirectoryTab`——此前它与会话同步并行，`localShells` 未就绪时 `resolveDefaultShell` 回退到硬编码 `powershell`，若本机未安装该 shell 则 spawn 失败，表现为「tab 开了但目录不对」；把会话同步 Promise 提取为共享变量 `sessionReady`，钉住恢复与冷启动目录都复用它，避免重复调用 `initSessionSync`（其内部会注册 `session-list` 监听，重复调用会重复注册）。
  - `src/shell_integration.rs`：`directory_arg` 新增参数规范化——去首尾空白/包裹引号、处理 `file:///` URI 形态（`%V` 在不同 Windows 版本/目录形态下可能带引号或 URI 前缀，直接 `Path::is_dir()` 会失败导致冷启动目录丢失）；新增 `directory_arg_normalizes_quoted_and_uri_forms` 单测，用当前目录构造引号与 URI 形态验证。
- 约束与权衡：已运行实例走单实例插件 `emit("open-directory")` 路径，经静态核对（插件源码仅第二实例回调、首实例不消费 argv）与用户实测均正常，未改动；冷启动目录延后到 shell 列表就绪才建 tab，启动期多一次 IPC 等待但只在右键冷启动时发生；规范化仅做字符串规整，不做相对路径解析或目录猜测，非目录参数仍被丢弃。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、`cargo test --no-default-features`（64 passed，含新增单测）、`cargo clippy -- -D warnings` 均通过。实机需用户确认：① 应用未运行时在目录上右键打开 MyTerm，终端落在对应目录；② 已运行时右键仍正常；③ 带空格路径的目录右键也能正确进入。

## 2026-11-28 新增 Alt+` 一键切换三栏显隐

- 背景/动机：用户要求增加 `Alt+\`` 快速关闭左右侧栏和 Dock（活动栏）。经确认采用「一键切换」语义——任一栏可见则全部隐藏，三栏全隐藏时再按一次恢复；且按用户选择做硬编固定键，不纳入可配置体系。
- 关键改动点：`frontend/src/App.vue` 的 `onGlobalShortcut` 在仅 Alt 修饰分支里增加 `e.code === "Backquote"` 判定（用物理键位避开不同键盘布局下 `e.key` 变形，也避开已由 Alt+Shift+字母占用的 Dock 面板键）：三栏 `showActivityBar`/`showLeftSidebar`/`showRightSidebar` 按「任一可见则全隐、全隐则全显」统一翻转；`docs/KEYMAP.md` 的 Alt 章节加入该键及说明。
- 约束与权衡：硬编与 `Ctrl+B` 系列布局键一致，不动 `ShortcutConfig` 与 Rust 配置默认值；放在捕获阶段全局监听，终端聚焦时可用、输入框聚焦时让位，与既有布局键行为一致。恢复时直接恢复三栏显隐开关，不自动激活面板（保持用户此前的面板选择）。
- 冲突核对：现有 Alt 组合（F/N/Q/C/V/T、Alt+Shift+S/F/Q/D/C/H/M/T、Alt+JK/L/H、Alt+Enter、Alt+1..9）与 shell 默认键位（Alt+B/F/D/T/.?）均无 `Alt+\``，无冲突，无需二次确认。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、`cargo clippy -- -D warnings`、IDE 诊断 0 条。实机需用户确认：终端聚焦与窗口聚焦下按 `Alt+\`` 能一次隐藏活动栏+左右侧栏，再按一次全部恢复；中文输入法下按键能命中。

## 2026-11-28 KEYMAP 按修饰键归类重排，补全遗漏键位

- 背景/动机：用户要求快捷键清单按 `Alt+…` / `Ctrl+…` / `Ctrl+Shift+…` 归类重排。原文档按「可配置 / 硬编 / 面板内 / Shell」分节，同一修饰键散落多处，不便对照；且盘点源码时发现原清单漏了几组硬编快捷键。
- 关键改动点：`docs/KEYMAP.md` 整体重写为按修饰键分节（Alt / Ctrl / Ctrl+Shift / 其它组合 / 面板终端导航 / Shell 自身键位 / 冲突可调点 / 源码位置），每节表格统一「键位 | 功能 | 类型 | 来源」四列；补全原清单遗漏：`Alt+Shift+S/F/Q/D/C/H/M/T` 八个 Dock 面板切换（`PANEL_SHORTCUTS`）、`Ctrl+B`/`Ctrl+Shift+B`/`Ctrl+Alt+B` 布局开关（`TitleBar.vue`）、快速命令种子 `Ctrl+Alt+T`（`quickCommandStore.ts`）、终端 `Shift+PgUp/PgDn` 翻页；补记终端缩放 `Ctrl+=`/`Ctrl+-`/`Ctrl+0` 为硬编全局。
- 约束与权衡：仅重排与补全文档，未新增/修改/删除任何快捷键，不涉及 `ShortcutConfig` 或绑定代码，无冲突需二次确认；所有键位与默认值已对照 `configStore.ts`、`App.vue`、`TitleBar.vue`、`panelStore.ts`、`quickCommandStore.ts`、`TerminalCanvas.vue`、`CommandCenter.vue` 源码核对，`Alt+1..9` 编号范围按源码 `Digit1-9` 修正（原文档写 `Alt+1..8`）。
- 验证：纯文档改动，无构建影响。实机无需确认（键位未变）。

## 2026-11-24 钉住快照改为事件驱动同步（改名/改目录自动跟随）

- 背景/动机：用户希望改名、改目录都由事件触发自动同步钉住快照，而非各 UI 入口手动调用 + 10s 轮询。上一轮虽已修好「改名丢新名」，但做法是在两个改名入口各写一次 `renameBySession`，属分散调用，新增修改源头时容易漏接。
- 关键改动点：
  - `frontend/src/stores/termRegistry.ts`：新增 `SESSION_META_EVENT`（detail: `{ sessionId, title?, cwd? }`）与 `emitSessionMeta()`，沿用 `window.CustomEvent` 模式；`setSessionCwd()` 写入目录后统一派发 `cwd` 事件，所有写目录的源头（TerminalCanvas cd 跟踪、文件面板 applyPath、PEB 轮询）自动覆盖。
  - `frontend/src/stores/paneStore.ts`：`renameTab()` 改名成功后派发 `title` 事件，覆盖主区 tab 与侧栏会话树两个改名入口（二者底层都走 renameTab）。
  - `frontend/src/stores/pinnedStore.ts`：单点监听 `SESSION_META_EVENT`，按 sessionId 找到对应快照即时更新携带字段并写盘（非钉住会话忽略，只处理事件真正带的字段避免互相覆盖）；`sweep()` 瘦身为仅「清失效映射 + CMD/PowerShell 的 PEB 目录轮询（经 setSessionCwd 走同一事件）」，不再轮询 title 与直接改快照；移除 `renameBySession`；写盘统一为一个即时 `persist()`，删掉防抖定时器与常量。
  - `frontend/src/components/SessionPanel.vue`、`PaneView.vue`：移除改名后手动调 `renameBySession` 的代码（改由底层事件覆盖），PaneView 不再 import pinnedStore。
- 约束与权衡：事件常量放非响应式 `termRegistry` 而非 store 中，避免 paneStore/pinnedStore 互相 import 形成循环依赖；`window.CustomEvent` 与项目既有 `SESSION_CWD_EVENT` 同模式，无新增依赖。CMD/PowerShell 的进程 cwd 无 shell cd 事件可挂，仍只能 10s 轮询（经统一事件落盘）；其余 shell 的目录与所有改名都是改完即时写盘。写盘不再防抖：快照条目少、变更低频，且要保证「改完立即退出不丢」。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、`cargo clippy -- -D warnings`、IDE 诊断 0 条。实机需用户确认：① 侧栏与主区 tab 改名后立即退出再启动，显示新名字（事件路径代替原手动调用）；② SSH/Git Bash/WSL 里 cd 后钉住快照即时更新，重启落在保存目录；③ CMD/PowerShell 的目录仍在 10s 内同步；④ 取消钉住/主动关闭标签仍正常清理。

## 2026-11-24 修复钉住会话改名后重启丢失新名字

- 背景/动机：用户钉住会话后改名，重启恢复出来的是旧名字。根因是快照的 title 只在每 10s 的 `sweep()` 里刷新并落盘，改名后若未等到下一轮就退出，磁盘 `pinned.json` 仍是旧名；而 `renameSession` / `pane.renameTab` 改名链路完全没通知 pinnedStore。
- 关键改动点：
  - `frontend/src/stores/pinnedStore.ts`：新增 `renameBySession(sessionId, title)`——按运行期映射找到对应快照，立即更新 title 并写盘（非钉住会话 no-op）；新增 `persistNow()` 即时写盘（取消未执行的防抖，避免旧值覆盖），钉住 / 取消钉住 / 改名三个用户操作都改走它；`persist()` 防抖保留给 `sweep()` 周期刷新目录。
  - `frontend/src/components/SessionPanel.vue`：`commitEdit`（侧栏右键/双击改名）改名成功后调 `renameBySession`。
  - `frontend/src/components/PaneView.vue`：`commitTabRename`（主区 tab 改名）同样调 `renameBySession`，会话 id 取 `t.sessionId ?? t.id` 与 pin 的匹配规则一致。两个改名入口都覆盖。
- 约束与权衡：不在 `paneStore.renameTab` 底层直接同步，因 paneStore 与 pinnedStore 互相 import 会形成循环依赖；改为在两个 UI 入口各调一次，改动局限且覆盖全部改名路径。用户操作改用即时写盘后防抖窗口不再丢数据，周期目录刷新仍是防抖、不会增加写盘频率。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、`cargo clippy -- -D warnings` 通过。实机需用户确认：侧栏改名与主区 tab 改名后立即退出应用，重启恢复显示新名字；钉住/取消钉住仍即时生效。

## 2026-11-24 主动关闭标签清理钉住，会话被动结束仍保留

- 背景/动机：用户要求「钉住的 tab 主动关闭标签时应随之清理」。此前为避免应用退出时后端会话终止 emit `session-ended` 误删快照，把「关 tab」与「会话结束」统一改成只清运行期映射、快照常驻，导致主动关闭的钉住项成了无法从侧栏取消的残留收藏。
- 关键改动点：
  - `frontend/src/stores/paneStore.ts`：`closeTab(paneId, tabId, clearPin = true)` 增加可选参数——主动关闭（×、关闭连接、关闭主机、Ctrl+W、命令中心）默认调 `onTabClosed` 清理快照；`clearPin=false` 仅供会话被动结束路径。
  - `frontend/src/App.vue`：`session-ended` 监听改调 `closeTab(..., false)`，断线 / 应用退出只关 tab、不删快照，保留下次启动恢复能力。
  - `frontend/src/stores/pinnedStore.ts`：`onTabClosed` 恢复为删快照 + 清映射（经 `unpinSession`）；`sweep` 的「tab 不存在」分支仍只清映射（覆盖被动结束后残留的映射）；顶部与 restore/sweep 注释同步为新语义。
  - `frontend/src/components/SessionPanel.vue`：钉住标识 tooltip 改为「断线不解除，主动关闭标签则清理」。
- 约束与权衡：区分「主动关闭」与「会话被动结束」是本次关键——若二者统一处理，应用退出时后端会话终止会连带删掉钉住，重启又无法恢复；因此把清理责任放在 `closeTab` 调用方而非统一回调。用户已不再要求独立的「已钉住」管理区，主动关闭即清理后不再需要额外入口。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、`cargo clippy -- -D warnings` 通过。实机需用户确认：① 钉住的 tab 用 × / 关闭连接 / Ctrl+W 关闭后，重启不再自动恢复；② 钉住的会话断线、或直接退出应用再启动，仍自动恢复；③ 右键「取消钉住」仍正常删除。

## 2026-11-24 修复启动恢复后侧栏只显示最后一个主机

- 背景/动机：用户钉住 Git Bash 与 WSL 两个会话，重启后两个 tab 都打开了，但侧栏连接列表只显示 WSL 一个；点击 Git Bash tab 后侧栏才刷新出来。
- 根因：启动恢复 `restore()` 用 `openTerminalForHost` 批量建 tab，`putTab` 把每个新 tab 都设为激活，最终只有最后一个（WSL）的 `TerminalCanvas` 可见。隐藏 tab（`v-show=false`）的 canvas 尺寸为 0，`fitCanvas` 在 `w < 20 || h < 20` 处直接跳过，永远不发 `create_session`——后端未建立会话、主机状态停留 `disconnected`，而侧栏连接树只列已连接主机，故该主机不显示。点击 tab 后 canvas 变可见、拿到尺寸才建会话，侧栏随之刷新。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue`：`onMounted` 中 `ResizeObserver` 注册后增加兜底——若 `createRequested` 仍为 false（隐藏 tab 尺寸为 0 未触发 fitCanvas），用默认行列 80x24 先建后端会话，使 `register_session` 推送 `session-list`、侧栏立即显示该主机；tab 变可见后 `ResizeObserver` 用真实尺寸发 `resize_session` 修正，用户无感知。仅覆盖确未建会话的隐藏 tab，不影响可见 tab 与既有尺寸链路。
- 约束与权衡：默认 80x24 是终端通行尺寸；后端 `create_session` 幂等，后续真实尺寸由 `resize_session` 覆盖；不改动侧栏「只列已连接主机」的设计，也不提前展开全部主机，修复限定在会话创建时机一处。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、`cargo clippy -- -D warnings` 通过。实机需用户确认：钉住多个本地 shell 会话后重启，侧栏一次显示全部主机（无需逐个点击 tab）；点击此前隐藏的 tab 能正常 resize 到当前窗格尺寸、终端内容不错位。

## 2026-11-24 钉住改为固定收藏语义，修复重启丢失与目录记不准

- 背景/动机：用户反馈钉住功能不好用——① 重启后没自动恢复；② 关标签/断线后钉住就没了；③ 目录记不准（SSH 总回 home、Git Bash/WSL 的 cd 不保存）。根因：① 与 ② 同源，`paneStore.closeTab` 与后端 `session-ended` 事件都走 `onTabClosed → unpinSession`，退出应用时后端会话终止 emit `session-ended`，把快照从 `pinned.json` 删掉，下次启动自然无可恢复；③ 是 `sftp_cwd` 只返回会话起始 home（不跟随 shell 内 cd），且 Git Bash/WSL 的 cd 跟踪依赖文件面板挂载与「跟随终端目录」开关。
- 关键改动点：
  - `frontend/src/stores/pinnedStore.ts`：钉住改为固定收藏——新增 `unpinById`（唯一删除入口），`unpinSession` 仅经它删快照；`onTabClosed` 与 `sweep()` 的「tab 不存在」分支只清运行期 `sessionPins` 映射，不再删快照；`restore()` 不再因主机缺失而丢弃快照，抽出 `restoreOne` 单条恢复；`resolveCwd` 移除 SSH 的 `sftp_cwd` 查询（只给 home，会覆盖真实 cd 目录），改为 SSH/Git Bash/WSL 优先读 `getSessionCwd`。
  - `frontend/src/components/TerminalCanvas.vue`：`rememberHistoryLine` 提交 cd 时无条件（不再受 `followTerminalCwd` 开关限制）异步折算绝对路径，`advanceCdBase` 把结果写入 `termRegistry.setSessionCwd`；文件面板跟随仍按开关派发事件，二者解耦。
  - `frontend/src/stores/paneStore.ts`、`frontend/src/App.vue`：注释同步为新语义（关 tab / session-ended 只解绑运行期映射）。
  - `src/pinned.rs`：`PinnedConnection` 的手写 `Default` 改为 `#[derive(Default)]`（原基线遗留 clippy `derivable_impls` 报错，影响交付门槛）。
- 约束与权衡：快照生命周期只由用户显式取消控制，关闭标签、断线、应用退出均不解除；曾加过独立的「已钉住」管理区，按用户反馈去掉——不新增 UI 分区，取消钉住仍走会话树右键菜单（仅在会话打开时可见），因此会话关闭期间没有独立取消入口，这是用户明确接受的取舍。启动恢复时主机暂不可用（如 WSL 深度检测稍后完成）保留快照不丢；cd 目录跟踪为尽力而为（解析失败时保留上一次值），CMD/PowerShell 仍走 PEB 实时查询，不受影响；`setSessionCwd` 是非响应式 Map，不引入 Vue 深层代理开销。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 error）、`cargo check --no-default-features`、`cargo clippy -- -D warnings`（0 warning）、`cargo test --no-default-features`（63 passed）均通过。实机需用户确认：① 钉住后关标签/断线/重启应用，快照保留且启动自动重开 tab；② 在 SSH / Git Bash / WSL 会话里 `cd` 后钉住，重启恢复落在保存目录（SSH 不再回 home）；③ 会话树右键「取消钉住」能永久删除快照；④ 文件面板「跟随终端目录」开关行为不受影响。

## 2026-11-22 文件管理：重命名改为行内编辑（去掉弹窗）

- 背景/动机：用户希望文件重命名不再弹 `window.prompt` 框，直接在文件行上修改。
- 关键改动点：`frontend/src/components/SftpPanel.vue`：
  - 新增行内重命名状态 `renamingName` / `renameDraft` / `renameInputEl`；文件行名称列在 `renamingName === e.name` 时渲染 `<input>` 代替文件名 span。
  - `renameSelected`（更多菜单）与 `renameFromMenu`（右键菜单）统一改为进入行内编辑态：`nextTick` 后 focus + 全选原名；不再弹 prompt。
  - 新增 `commitRename`（回车 / 失焦提交，名称未变或为空直接收起，否则走 `call("rename")` + `refresh`）与 `cancelRename`（Esc 取消，置 `renameCancelled` 避免随后 blur 再次提交）。
  - `syncWithActiveTab` 切换会话时调 `cancelRename()`，避免编辑态输入框悬空到别的会话。
  - 输入框 `@click/@dblclick/@contextmenu` 均 `.stop`，避免触发行选中、双击打开、右键菜单；加 `.sftp-rename-input` 样式（强调边框、继承名称列弹性宽度）。
- 约束与权衡：提交/取消语义对齐常见文件管理器（回车或失焦确认、Esc 取消、整名选中直接输入）；后端 rename 命令与参数不变，仅替换交互层；刷新后列表重建，输入框自然收起。
- 验证：`npm run build` 与 lint 通过；实机需确认右键/更多菜单的重命名进入行内编辑、回车与失焦能提交、Esc 取消不误提交、切 tab 不残留输入框。

## 2026-11-22 文件管理：SSH 新会话连接中不再误报「无法使用 SFTP」

- 背景/动机：用户反馈 SSH 新会话打开目录时提示「目标会话未连接或已结束（无法使用 SFTP）」。根因是竞态：`create_ssh_session` 命令连接异步、立即返回，底层 russh Handle 要等认证成功才 `attach_ssh_handle`；前端新建 tab 后文件面板立刻 `syncWithActiveTab` → `sftp_cwd` / `sftp_list`，此时 handle 尚未注册，报该错误。
- 关键改动点：`frontend/src/components/SftpPanel.vue`：统一 SFTP 调用的 `call()` 改为 async，对 SSH 命令遇到「目标会话未连接 / 无法使用 SFTP」错误时做有限次延迟重试（10 次 × 300ms ≈ 3s 连接窗口），连接完成即自动成功；非该错误或到上限立即抛原错误；本地命令不变。
- 约束与权衡：选前端重试而非后端等待——后端 registry 无法区分「连接中」与「已结束」（两者都无 handle），后端等待会让真结束的会话白等；前端知道这是新 tab 场景，重试更精准。真正断连的会话重试到上限后仍报错（最多 3s）；重试期间切 tab 沿用进入时的 sessionId，与既有 call 捕获语义一致，syncSeq 防竞态不变。
- 验证：`npm run build` 与 lint 通过；实机需确认 SSH 新会话（含「在新标签打开」带 cwd）文件面板能自动列出目录、不再闪该错误；真断连会话约 3s 后仍给出错误提示。

## 2026-11-22 文件管理：空白处右键按当前目录显示完整菜单

- 背景/动机：用户反馈文件管理面板在空白处右键只显示「新建目录/上传/刷新」的精简菜单，期望像右键目录条目那样「按当前目录」给出完整操作。
- 关键改动点：`frontend/src/components/SftpPanel.vue`：
  - 右键菜单模板重构：条目右键保持原菜单；空白处右键（`ctxMenu.entry` 为空）改为以**当前目录**为上下文——本地增加「复制当前目录路径」与「系统右键菜单」（Windows），并把「进入路径」「在新标签打开」从「仅目录条目」放宽为「目录条目或空白处（当前目录）」，与「新建/上传/刷新」共同组成完整菜单。
  - `copyPathFromMenu` / `enterDirInTerminalFromMenu` / `openDirInNewTabFromMenu`：目标目录计算支持 `entry` 为空时用 `currentPath`（先前 `entry` 为空直接 return 或无目标）；文件条目仍不显示「进入路径/在新标签打开」（模板加 `is_dir` 守卫）。
  - SSH 远端不显示「复制当前目录路径」（远端路径无本机意义），但「进入路径/在新标签打开」对远端当前目录仍有效；
  - 分隔线由无条件渲染改为 `v-if="ctxMenu.entry || !isRemote"`：SSH 远端空白处上方分组为空（复制路径/系统菜单均隐藏），原来会让分隔线成为菜单第一项，表现为「顶部一条横线」。
- 约束与权衡：不引入虚拟 FileEntry，直接让各操作以 `currentPath` 为目标，避免改动后端与数据结构；「重命名/删除」对当前目录本身无意义，空白处不显示；系统菜单仍限「本地 Windows」，与上一处修复一致。
- 验证：`npm run build` 与 lint 通过；实机需确认空白处右键能复制/进入/新标签打开当前目录，条目右键行为不变，SSH 下无本地专属项。

## 2026-11-22 文件管理：SSH 会话不显示「系统右键菜单」

- 背景/动机：用户反馈 SSH 连接时文件管理面板的右键菜单仍出现「系统右键菜单」入口。该入口调用 Windows 资源管理器原生菜单，只能作用于本机路径，对 SSH 远端目录无意义且误导。面板注释的设计意图本就是「远端会话不渲染该项」。
- 根因：渲染条件只用了 `isWindowsHost`（判断**本机**是否为 Windows），未判断会话是否远端；本机为 Windows 时，SSH 会话也满足该条件。真正的远端判断是 `isRemote`（`!!activeTab.ssh`）。
- 关键改动点：`frontend/src/components/SftpPanel.vue`：
  - 空白处右键的系统菜单入口条件由 `isWindowsHost && !ctxMenu.entry` 改为 `isWindowsHost && !isRemote && !ctxMenu.entry`（关键漏洞）；
  - 文件条目右键的系统菜单入口由 `isWindowsHost` 改为 `isWindowsHost && !isRemote`（与外层 `!isRemote` 一致，防御性收紧）。
- 约束与权衡：仅前端渲染条件改动，后端 `show_system_context_menu` 无需改（其调用点 `showSystemMenu` 已有 `isRemote` 守卫，不会对本机弹远端路径菜单）；Windows 本地会话行为不变，仍可展开原生菜单。
- 验证：`npm run build` 与 lint 通过；实机需确认 SSH 会话下文件列表/空白处右键均无「系统右键菜单」项，Windows 本地会话仍有。

## 2026-11-22 Dock 图标加固定快捷键（用户指定键位）+ hover 提示

- 背景/动机：用户要求给 Dock 上的图标都加快捷键，并指定具体键位（Alt+Shift+字母系列 + Ctrl+,），且鼠标悬停 tooltip 要包含快捷键提示。
- 关键改动点：
  - `frontend/src/stores/panelStore.ts`：新增 `PANEL_SHORTCUTS: Partial<Record<PanelId, string>>` 固定映射——`Alt+Shift+S` 会话管理 / `Alt+Shift+F` 文件管理 / `Alt+Shift+Q` 搜索 / `Alt+Shift+D` SSH 密钥 / `Alt+Shift+C` 快速命令 / `Alt+Shift+H` 命令历史 / `Alt+Shift+M` 资源监控 / `Alt+Shift+T` 主题。设置不在固定映射内，沿用可配置 `openSettings`（默认 `Ctrl+,`），避免与既有分支重复绑定、也尊重用户对该键的自定义/禁用。
  - `frontend/src/App.vue`：全局快捷键（捕获阶段）遍历映射，`comboMatches` 命中即 `preventDefault + stopPropagation + selectPanel`；禁用规则由 `selectPanel` 内部统一拦截，与点击行为一致。
  - `frontend/src/components/ActivityBar.vue`：hover tooltip 追加「（快捷键）」；settings 读 `config.shortcuts.openSettings` 实际值，其余读固定映射，空值不追加。
  - `frontend/src/components/SettingsPage.vue`：快捷键分组补充说明 Dock 固定键位，设置项为可配置。
- 约束与权衡：Alt+Shift+字母避开现有不带 Shift 的 Alt+字母（复制/搜索/新建/关标签）与 Ctrl+Shift+字母；`Alt+Shift+T` 主题与 `Alt+T` 时间戳互不干扰（时间戳 handler 要求 `!shiftKey`）；固定映射不进 config.yaml，与 Ctrl+B 系列布局键一致；与用户自定义快速命令若撞键，Dock 在捕获阶段先命中并截断冒泡，导航键优先；`isTypingTarget` 保证输入框/命令中心内不抢键。
- 验证：`npm run build` 与 lint 通过；实机需确认各 Alt+Shift+键能切换/收起对应面板、禁用面板按键无副作用、hover 提示含正确快捷键、输入框内不误触发。

## 2026-11-22 光标样式默认值改为竖线（bar）

- 背景/动机：用户要求默认光标样式由块状（block）改为竖线（bar）。
- 关键改动点：
  - `src/config.rs`：默认 `cursor_style` 由 `block` 改为 `bar`；`sanitize()` 非法值回落由 `block` 改为 `bar`；配置生成注释同步；`sanitize` 测试断言同步为 `bar`。
  - `frontend/src/stores/configStore.ts`：`DEFAULT_CONFIG.cursorStyle` 由 `block` 改为 `bar`，与后端默认一致。
- 约束与权衡：只改默认值，不改已有用户的持久化配置——老用户 `config.yaml` 里已有的 `cursorStyle: block` 仍按其主动选择生效；如需竖线可在设置页选一次或删除该配置项。合法选项 block/bar/underline 与设置页下拉均不变。
- 验证：`cargo test --no-default-features`（64 passed）与 `npm run build`、lint 通过。

## 2026-11-22 X11 DISPLAY 留空：前后端校验统一为可选，修复编辑后无法连接

- 背景/动机：新建连接勾选 X11 转发后 DISPLAY 留空无法点确认；放宽前端后又发现**编辑保存后点开连接失败**——「正在建立连接」遮罩几秒后消失、tab 留在但无会话。根因是后端 `create_ssh_session` 有一道 `x11_forwarding && DISPLAY 为空 → Err("x11 display required...")` 校验，与 `build_x11_config`「空/非法 DISPLAY 返回 None、不阻断连接」的降级语义自相矛盾：前端 tab 建了、遮罩起来了，但后端直接拒绝建连。
- 关键改动点：
  - `frontend/src/components/NewHostDialog.vue`：`canConfirm` 移除 `x11Ok = !x11Forwarding || !!x11Display.trim()`，DISPLAY 留空不再阻断确认（IP/用户/凭证校验不变）；placeholder 改为「127.0.0.1:0.0（仅回环，可留空）」。
  - `src/session/mod.rs`：`create_ssh_session` 删除「启用转发但 DISPLAY 为空直接 Err」的校验；DISPLAY 留空按「不启用 X11」降级，由 `build_x11_config` 返回 None，SSH 连接照常建立。保留 DISPLAY/cookie 长度护栏与非空时的回环校验（在 ssh 模块）。
  - `frontend/src/stores/sessionStore.ts`（编辑凭据防护）：`updateHost` 中内联私钥 `keyData` / 口令 `keyPassphrase` 改为「空串沿用原值」，与 `password` / `x11Cookie` 一致——编辑时这两个敏感字段不回填明文，空串覆盖会清空已保存凭据（本次故障主机为密码登录，非此因，但属同类隐患，一并修掉）。
- 约束与权衡：X11 从「勾选即强制 DISPLAY」改为「附加能力、可降级」；长度护栏与合法 DISPLAY 的回环校验仍在后端，不放宽安全边界；编辑敏感字段空串不再误清，需真正改密钥时输入新值即可覆盖。
- 验证：`npm run build` / lint 与 `cargo check` / `clippy -D warnings` / `cargo test --no-default-features`（61 passed / 3 ignored）通过；实机确认：X11 勾选 + DISPLAY 留空时能确认、编辑保存后点开连接能正常连上、SSH 仍可用。

## 2026-11-22 群发会话关闭 resize 残影自愈，修复 ls 输出空行/列错位

- 背景/动机：用户截图反馈群发执行 `ls` 后 PowerShell 目录列表中间出现列错位（两个时间、`20:65` 非法时间、缺日期）与随机空行，多输入几次位置不同。定位到 `heal_resize_remnant` 是空行的直接制造者：它在 resize 后 800ms 窗口内用「上方行是下方行前缀」判定残影并 `reset_region` 清空——而多次 `ls` 的相似输出行（日期 `2024/7/1` 是 `2024/7/19` 前缀、重复目录列表）天然满足该前缀关系，被误判为 Git Bash readline 残影清空，留下位置随机的空行/错位。
- 关键改动点：
  - `src/terminal/mod.rs`：`TermState` 新增 `resize_heal_enabled`（默认 true），提供 `disable_resize_heal()`；`resize()` 与 `heal_resize_remnant()` 均按开关决定是否打开/执行自愈。
  - `src/session/local.rs` / `ssh.rs`：创建会话时若 `session_id.starts_with("bc_")`（群发专属会话）则关闭自愈。群发执行的是一次性命令（ls 等），无 readline 重画残影，关闭后不再误删正常输出行。
- 约束与权衡：主区交互 tab 的自愈保持开启，Git Bash 输入长行后 resize 的残影清理不受影响；群发 tab 失去该自愈（本就不需要），换来输出块稳定、空行不再随机漂移。仅后端改动，前端 `bc_` 会话创建链路无需变化。
- 验证：`cargo check` / `clippy -D warnings` / `cargo test --no-default-features`（61 passed / 3 ignored）通过；实机需确认群发连续执行 `ls` 不再出现列错位/随机空行，且主区 Git Bash 长行 resize 残影清理仍正常。

## 2026-11-22 修复群发执行命令后整屏刷新（布局抖动 + 字体尺寸错配）

- 背景/动机：改为独立 `bc_` 会话后用户反馈群发执行 `ls` 仍「整体刷新」，空行位置随机。深入排查发现两个与会话共享无关的 resize 源：
  1. `BroadcastBar` 成功提示用 `v-if`，出现与 2.5s 后消失两次改变主区高度，所有画布的 `ResizeObserver` 在 shell 输出期间下发 `resize_session`；
  2. webfont 就绪后 `cellW` 由 fallback 的 8px 变为打包字体的 9px，前端 `cols/rows` 改变但 `fitCanvas(sendResize=false)` 未同步后端，首份快照到达时 mismatch 补发（`session-output` / `draw` 两处无 `mountedAt` 抑制窗）在输出期间 resize。
  后端 alacritty reflow + `heal_resize_remnant` 清空残影行，前端整屏重绘，即用户所见「刷新」与空行漂移。
- 关键改动点：
  - `BroadcastBar.vue`：成功提示由 `v-if` 改为常驻元素 + `visibility` 切换，加 `min-height: 1.5em` 固定行高，整栏高度恒定，回车不再触发布局 resize。
  - `TerminalCanvas.vue`：`document.fonts.load().then()` 内在 `fitCanvas(rect, false)` 前后比较 `cols/rows`，若会话已创建且尺寸变化则主动 `scheduleResize()`，把对齐提前到启动早期（至多一行提示符），避免首份快照到达时才补发。
- 约束与权衡：提示行常驻占位使群发栏始终多一行高度（无提示时留白），换取布局稳定；字体就绪的 resize 仍发生但时机提前到用户不可见阶段；两处均为前端改动，后端 resize/reflow 语义不变。
- 验证：待 `npm run build` / lint 与后端 check/clippy/test 通过；实机确认群发连续执行 `ls` 不再整屏刷新、空行位置稳定。

## 2026-11-22 群发目标全面改用独立会话，消除双画布 resize 冲突

- 背景/动机：群发中「已打开会话」目标与主区 tab 共用同一 `sessionId`，两个不同尺寸的 `TerminalCanvas` 同时向同一 PTY 下发 `resize_session`，导致尺寸来回横跳、命令输出重复、空行位置随机；用户反馈执行 `ls` 后页面整体刷新且内容与初始不一致。曾评估禁用 alacritty reflow（配套状态私有，风险高）与扩展残影自愈（易误删真实输出），均放弃；用户选择「独立群发会话」方案。
- 关键改动点：
  - `BroadcastTargetDialog.vue`：`openSessions` / `managedHosts` 两类候选均携带完整连接参数（`ssh` / `cwd` / `shell` / `hostId`）；`confirm()` 中所有目标统一生成 `bc_` 前缀独立会话 id（会话类用 `bc_<原sessionId>`，主机类用 `bc_<hostId>`），不再镜像主区 tab 的 PTY。
  - `sessionStore.ts`：`BroadcastTarget` 新增 `cwd` / `ssh` 字段；`setBroadcastTargets()` 替换目标前先 `await close_broadcast` 回收旧 `bc_` PTY，避免孤儿会话，并避免 kill 落到新会话创建之后。
  - `BroadcastView.vue`：向 `TerminalCanvas` 透传 `cwd` / `ssh`，各分块按连接参数幂等创建独立本地 / SSH 会话；徽标文案由「复用会话 / 群发目标」改为「会话 / 主机」。
  - `session/mod.rs`：同步更新 `BroadcastMember` / `close_broadcast` / `broadcast_command` 注释为独立会话语义；后端扇出与回收逻辑不变（仍按 `bc_` 前缀识别成员会话）。
- 约束与权衡：群发分块看到的不再是与主区 tab 同一会话——命令历史、工作目录、shell 状态独立，这是彻底消除双画布 resize 冲突的必要代价；保留 `bc_` 前缀使 `close_broadcast` 现有回收逻辑可直接复用；SSH 群发现在能建立真实远端会话（此前主机类目标未传 `ssh`，实际建成本地 shell）。
- 验证：待前端 `npm run build` / lint 与后端 `cargo check` / `clippy -D warnings` / `cargo test --no-default-features` 通过；实机确认群发执行 `ls` 后不再整页刷新、空行位置稳定、各分块光标与输出独立。

## 2026-11-22 修复群发光标多窗格同闪 + 诊断日志刷盘

- 背景/动机：上一版用 `focused` ref 判断群发分块是否画光标，但分块间切换时 blur 可能丢失，导致本地两个窗格同时闪光标（SSH 那个不闪）；同时发现 `cursor-trace.log` 在终端高频事件下实时刷盘涨到 3.6MB。
- 关键改动点：
  - `TerminalCanvas.vue`：光标门控由 `props.active || focused.value` 改为 `props.active || (document.activeElement === imeEl.value)`——实时读 DOM 焦点（全局唯一），保证至多一个窗格画光标，不依赖可能残留的 focus/blur 状态；focus/blur 仍标脏保证切换帧即时重绘。
  - `cursor_trace.rs`：诊断日志改为**仅内存环形缓冲（CAP 8000）**，平时不写盘；移除 `TraceState.file` 字段与实时 `writeln!`/`flush`，`init` 只记录路径；仅 `dump_cursor_trace`（用户主动导出）时写文件。清除了磁盘上遗留的 3.6MB 旧日志。
- 约束与权衡：诊断能力保留（导出仍可拿到完整时间线），但不再"启动即有日志文件"，需主动导出才落盘——符合该模块"临时排查用"的定位；DOM 实时焦点判断在多分块间天然互斥，优于状态标记。
- 验证：`cargo check` / `clippy -D warnings` / `cargo test --no-default-features`（61 passed / 3 ignored）、`npm run build` 全通过；实机需确认群发只有当前窗格闪光标、不再刷日志。

## 2026-11-22 修复群发分块可输入但不显示光标

- 背景/动机：群发模式点击某目标窗格后可单独输入（DOM 焦点在 IME 承载层），但窗格内不显示终端光标。根因是光标绘制只按 `props.active` 门控，而 `BroadcastView` 为避免挂载抢焦点把各分块 `active` 恒设为 `false`。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue`：
  - 光标绘制条件由 `blinkOn && props.active` 改为 `blinkOn && (props.active || focused.value)`——普通 tab 仍靠 `active`，群发分块按 IME 承载层的 DOM 焦点（`focused`）判断，点哪块哪块画光标，与键盘输入目标一致；
  - IME textarea 的 `@focus`/`@blur` 由直接赋值改为 `onImeFocus`/`onImeBlur`，在设置 `focused` 同时 `dirty = true` 标脏，使焦点切换当帧即时重绘（否则要等下一次 530ms 闪烁翻转才补画）。
- 约束与权衡：保留「群发分块 `active` 恒 false 避免挂载抢焦点」的既定设计，不改为按 active 切换；失焦/失活都会标脏擦除残留光标，不会在多分块间留下多个光标；纯前端改动。
- 验证：待 `npm run build` 与 lint 通过；实机确认群发点击目标后窗格显示光标、切换到另一目标光标随之转移、普通 tab 行为不变。

## 2026-11-22 修复命令中心搜索框因左侧菜单收敛而偏离居中

- 背景/动机：标题栏三个平铺菜单收敛为单个 logo 后，左侧宽度变窄，原「flex:1 剩余空间居中」的搜索框随之偏左，不再位于窗口正中。
- 关键改动点：`CommandCenter.vue` 的 `.tb-center` 由 `flex:1 + padding` 改为相对 `.titlebar`（`position:relative`）绝对居中：`position:absolute; left:50%; transform:translateX(-50%); width:38vw`，与左右控件宽度彻底解耦；`.cc-box` 的 `max-width:38vw` 保持一致，窄窗口（<600px）隐藏规则不变。
- 约束与权衡：绝对定位后中间空白区域仍放行 mousedown 冒泡（拖拽能力不变）；`38vw` 在 600px 以上窗口不会与左右按钮重叠；以后左侧按钮增减不再影响搜索框位置。
- 验证：待 `npm run build` 与 lint 通过；实机确认搜索框居中、拖拽/点击/打开命令中心正常。

## 2026-11-22 标题栏三个平铺菜单收敛为 logo 统一主菜单

- 背景/动机：用户觉得顶部「连接/视图/帮助」三个平铺菜单没必要，希望像 opencode 那样左上角一个入口搞定；确认方案为「点击 logo 展开单菜单 + 保留全部旧快捷入口」。
- 关键改动点：`frontend/src/components/TitleBar.vue`：
  - `menus` 三组（连接/视图/应用）合入一个下拉，「应用」组新增「设置…（Ctrl+,）」「主题…」与「关于 MyTerm」；
  - 移除三个平铺菜单按钮与访问键机制（Alt+C/V/H、`MNEMONIC_MENUS`、`menuShortcut`/`menuTitle`、`findMenuButton`/`alignDropdown`/`dropdownLeft`），`openMenu` 由 `string|null` 改为布尔，点击 logo 切换；
  - 下拉按组渲染（`.tb-group-title`，非首组分隔线），加 `max-height:70vh` 滚动；logo 加 `.tb-logo-btn` 触发样式；保留 Ctrl+B / Ctrl+Alt+B / Ctrl+Shift+B / Ctrl+, 快捷键。
  - 旧入口（ActivityBar ⚙️🎨、Ctrl+,、命令中心、会话面板新建连接按钮）未删除，用户选择保留。
- 约束与权衡：单菜单成为统一入口但旧快捷路径并存，互不冲突；Alt+C/V/H 访问键随平铺菜单移除而取消（用户确认聚焦单菜单）；仅前端改动，无 Tauri/后端依赖变化。
- 验证：待 `npm run build` 与 lint 通过；实机需确认点击 logo 展开、三组项可点、Ctrl+, 仍开设置。

## 2026-11-22 X11 安装指引链接改为具体版本直链（noadmin）

- 背景/动机：用户确认应推荐免管理员权限版（noadmin），不再让用户到 releases 页面自行选版本，直接给具体下载链接省一步。
- 关键改动点：`X11MissingDialog.vue` 与 `SettingsPage.vue` 的 URL 常量由 `releases` 页面改为 `https://github.com/marchaesen/vcxsrv/releases/download/21.1.16.1/vcxsrv-64.21.1.16.1.installer.noadmin.exe`，按钮文案相应改为「下载 VcXsrv 21.1.16.1（noadmin）」。
- 约束与权衡：仅前端链接/文案变更，opener 插件与权限不变；选 noadmin 版因其免管理员权限、安装位置灵活（与后端探测路径匹配）、与正式版功能一致。用户看到的是官方 GitHub 直链，版本固定为当前验证过的 21.1.16.1，未来升级需同时更新两处常量。
- 验证：待 `npm run build` 与 lint 通过确认。

## 2026-11-21 标注 Linux 平台 X11 适配待办（仅文档/注释，不改行为）

- 背景/动机：用户规划 MyTerm 未来支持 Linux 平台，关注本地 X Server 来源与连接方式在 Linux 上的差异（Linux 桌面自带 Xorg/XWayland，无需下载 VcXsrv）。当前 X11 转发按 Windows/TCP 假设实现，先把差异与待办写进代码注释和变更记录，不做实际改动。
- 关键改动点：在 `src/session/ssh.rs` 的 `X11Config` 结构注释、`parse_x11_display` 文档、`server_channel_open_x11` 文档、`XServerManager` 结构注释四处标注「Linux 待办」。
- 约束与权衡：**仅注释，零行为变更**，Windows 现有流程不受影响；待办内容为规划性说明，不代表已实现。
- Linux 待办清单（未来实施时的差异点）：
  1. **X Server 来源**：Linux 的 X11 会话有 Xorg、Wayland 会话有 XWayland，系统自带，无需 `XServerManager` 拉起/回收；按平台跳过探测与拉起，改为直连既有实例。
  2. **连接方式**：Windows 走 TCP `127.0.0.1:6000`（VcXsrv）；Linux 走 Unix socket `/tmp/.X11-unix/XN`，需把 `server_addr: String` 扩展为可表示 socket 路径（或新增字段），桥接处 `TcpStream::connect` 改为 `tokio::net::UnixStream`。
  3. **DISPLAY 解析**：Linux 形如 `:0` / `:1`（无主机段），当前 `parse_x11_display` 把 `:0.0` 解析成 TCP `127.0.0.1:6000` 会连错目标；需按平台分支解析。
  4. **本地认证**：Windows 用 `-ac` 禁用访问控制 + 空 cookie；Linux X Server 需从 `~/.Xauthority`（或 `XAUTHORITY` 环境变量）读取 MIT-MAGIC-COOKIE-1 完成本地认证——这与发给 sshd 的 x11-req cookie 是两码事，不能混用。
  5. **安全白名单**：当前「仅回环地址」护栏针对 TCP；Unix socket 场景需改为校验 socket 路径归属本地用户、防越权。
- 验证：本次仅注释，待 `cargo check` / `clippy -D warnings` / `cargo test --no-default-features` 通过确认无回归。

## 2026-11-21 修复 X11 指引弹窗「下载链接点击无反应 + 底部多余链接」

- 背景/动机：实机反馈 X11 缺失提示弹窗里 `<a target="_blank">` 在 Tauri WebView 中被拦截、点击无反应，且底部另加的纯文本 URL 兜底显得多余。
- 关键改动点：
  - 依赖：`Cargo.toml` 新增 `tauri-plugin-opener = "2"`（解析到 2.7.3），`main.rs` 注册插件；`capabilities/default.json` 加 `opener:allow-open-url` + `opener:allow-default-urls`；前端加 `@tauri-apps/plugin-opener@^2.7.3`。
  - 前端 `X11MissingDialog.vue` 与 `SettingsPage.vue`：移除 `<a href target=_blank>` 与纯文本 URL 兜底段，改为「打开官方下载页」文字按钮，点击调 `openUrl(RELEASE_URL)` 交系统默认浏览器（浏览器预览无 Tauri 时 catch 退回 `window.open`）；删除相关 `.x11-url` / `.setting-desc a` 样式，新增 `.x11-link` / `.x11-text-link`。
- 约束与权衡：`opener` 权限含 `allow-default-urls`（放行 http/https/mailto 等），但应用内仅有两处硬编码常量 URL 会调用，不接受用户输入 URL，风险可控；不引入额外 UI 依赖。
- 验证：待 `cargo check` / `clippy -D warnings` / `cargo test --no-default-features` 与 `npm run build` 通过；实机需确认点击「打开官方下载页」能拉起系统浏览器。

## 2026-11-21 X Server 路径输入框支持原生文件选择弹窗

- 背景/动机：用户要求设置页的 X Server 路径既能手动输入，也能弹窗选择文件，两种方式并存。
- 关键改动点：
  - 依赖：`Cargo.toml` 新增 `tauri-plugin-dialog = "2"`（解析到 2.8.4），`main.rs` 注册 `.plugin(tauri_plugin_dialog::init())`；`capabilities/default.json` 加 `dialog:allow-open`；前端 `package.json` 加 `@tauri-apps/plugin-dialog@^2.8.4`。
  - 前端 `SettingsPage.vue`：导入 `open as openFileDialog`，新增 `pickXserver()`（过滤器 `exe`、单选、取消不改原值、回填由 configStore deep watch 自动落盘）；X11 路径控件改为「输入框 + 浏览…」按钮并排，新增对应样式（`.x11-path-control` / `.x11-browse-btn`）。手动输入路径仍可用，双模式并存。
- 约束与权衡：仅申请 `dialog:allow-open` 最小权限；文件对话框是原生弹窗，不涉及 WebView 权限；取消选择不修改已配置路径。
- 验证：待 `cargo check` / `clippy -D warnings` / `cargo test --no-default-features` 与 `npm run build` 通过；实机需确认「浏览…」能打开选择器并回填路径。

## 2026-11-21 设置页新增 X11 配置分组（X Server 完整路径 + 启动自动探测 + 缺失提示）

- 背景/动机：方案 A 移除内置 VcXsrv 后，路径靠环境变量/固定目录不够直观。用户要求在设置里加 X11 分组配置完整路径，启动后台自动探测填入（找不到留空），真正需要时弹提示指导下载配置。
- 关键改动点：
  - 后端 `config.rs`：`AppConfig` 新增 `x11_xserver_path`（camelCase `x11XserverPath`，默认空串，`#[serde(default)]` 自动兼容旧 config.yaml）；`sanitize` 加 1024 字符护栏；`to_commented_yaml` 加自解释注释段（Windows 路径经 `yaml_quoted` 转义反斜杠）；`ConfigState` 新增 `x11_xserver_path()` 读取与 `fill_x11_xserver_path()`（仅当为空时写入并原子落盘，不覆盖用户显式配置）。
  - 后端 `ssh.rs`：`detect_vcxsrv_path(app)` 抽出纯自动探测（环境变量 → 数据目录 → 系统目录，供启动后台调用）；`find_vcxsrv_exe` 改为配置项优先、配置项文件失效则回退自动探测；`ensure_ready` 找不到 exe 时 `app.emit("x11-server-missing", server_addr)` 通知前端（SSH shell 不阻断）。
  - 后端 `main.rs`：setup 的 `spawn_blocking` 增加后台探测 VcXsrv 并填入配置（不阻塞窗口显示）。
  - 前端：`configStore.ts` 的 `AppConfig`/`DEFAULT_CONFIG` 加 `x11XserverPath`；`SettingsPage.vue` 在「连接」与「快捷键」间新增「X11 转发」分组（完整路径输入框 + 官方 releases 链接 + 可选中纯文本 URL）；新建 `X11MissingDialog.vue` 监听事件弹安装/配置指引（含「打开设置」跳到设置页），在 `App.vue` 全局挂载；`NewHostDialog.vue` 原安装指引精简为「设置 → X11」一句，避免两处维护。
- 约束与权衡：配置项是**完整 exe 路径**（非目录），支持绿色版任意文件名；用户填的路径若文件已搬移会自动回退探测，避免永久失效；启动探测只填空白配置，尊重用户显式留空/指定；仍不分发 GPL 二进制，未引入 opener 插件（`target="_blank"` 交系统浏览器 + 纯文本 URL 兜底）。事件名仅字母/横线，符合 Tauri v2 约束，无订阅者时 emit 静默。
- 验证：待 `cargo check` / `clippy -D warnings` / `cargo test --no-default-features` 与 `npm run build` 通过；实机需确认：启动自动填路径、设置页改路径生效、未安装时弹窗出现。

## 2026-11-21 移除内置 VcXsrv，改为用户自行安装（方案 A）

- 背景/动机：X11 转发实机验证通过后，用户出于 GPL 合规与包体积考虑，选择「只提供下载链接 + 指导安装」，不再随 MyTerm 分发 VcXsrv 二进制（原内置目录约 101MB / 5202 文件）。
- 关键改动点：
  - `tauri.conf.json`：`bundle.resources` 移除 `resources/xserver`，只保留 `resources/blesh`；删除整个 `resources/xserver/` 目录（含被 GPL 覆盖的二进制与 README）。
  - 后端 `src/session/ssh.rs`：`XServerManager::find_bundled_exe` 改为 `find_vcxsrv_exe`，探测顺序为 `MYTERM_XSERVER` 环境变量 → 用户数据目录 `~/.myterm/xserver/vcxsrv.exe` → `ProgramFiles` / `ProgramFiles(x86)` / `LOCALAPPDATA` 下的 `VcXsrv/vcxsrv.exe`；`ensure_ready` 与补拉路径沿用同一函数，错误文案改为引导安装。探测到已有端口监听仍直接复用，不要求安装。
  - 前端 `NewHostDialog.vue`：X11 配置展开区新增安装指引（官方 releases 链接，Tauri 2 下 `target="_blank"` 交系统浏览器打开，并保留可选中的纯文本 URL 兜底）、`MYTERM_XSERVER` 用法说明与对应样式。
- 约束与权衡：**MyTerm 不再分发任何第三方 GPL 二进制**，分发义务转移给用户自行安装时承担；用户体验上首次需自行安装，但装后 MyTerm 仍可自动拉起，或设环境变量指向任意位置。复用已运行 X Server 的路径不受影响（未安装也能配合用户手动启动的 VcXsrv 使用）。未引入 opener 等新依赖。
- 验证：待 `cargo check` / `clippy -D warnings` / `cargo test --no-default-features` 与 `npm run build` 通过；实机需用户按新安装流程确认（先装 VcXsrv，再 X11 连接 + `xeyes`）。

## 2026-11-21 修复 X11 channel 打开时本地 X Server 可能已退出

- 背景/动机：实机验证中，SSH 连接建立时 `ensure_ready` 复用了当时在监听的临时 X Server，随后该实例退出；远端运行 `xeyes` 时 x11 channel 已打通到 myterm，但本地 6000 无监听，channel 被拒、报 `Can't open display`。
- 关键改动点：`src/session/ssh.rs` 的 `server_channel_open_x11` 在 `TcpStream::connect` 失败时，先通过 `app.state::<XServerManager>()` 调 `ensure_ready` 补拉内置 X Server，再重试连接；两次都失败才拒绝 channel。把 handler 持有的 `AppHandle` clone 进异步桥接闭包。
- 约束与权衡：补拉复用同一全局 `XServerManager`，仍受其 `Drop` 回收管理；仅回环地址，不引入新的攻击面；补拉失败只拒绝本次 x11 channel，不阻断 SSH shell。X11 前移到了「真正需要时」也能就绪，覆盖连接后 X Server 中途退出的自愈。
- 验证：`cargo check` / `clippy -D warnings` / `cargo test --no-default-features`（61 passed / 3 ignored）通过；待用户重连并跑 `xeyes` 实机确认。

## 2026-11-21 修复 X11 空 cookie 导致远端 xauth add 失败

- 背景/动机：实机验证 X11 转发时，远端回显 `/usr/bin/xauth: (stdin):2: bad "add" command line`。定位为 x11-req 已成功送达 sshd，但配置 cookie 留空时 sshd 执行的 `xauth add <display> MIT-MAGIC-COOKIE-1 <cookie>` 缺参数，远端认证项写入失败。
- 关键改动点：`src/session/ssh.rs` 的 `build_x11_config` 在 cookie 为空/全空白时，用 `ring::SystemRandom` 生成 16 字节随机数转 32 字符 hex 作为一次性占位 cookie（复用项目已有 ring 依赖），不再把空串透传给 `x11-req`；用户显式填写的 cookie 原样使用。
- 约束与权衡：占位值仅满足 xauth 参数格式，不参与真实认证（VcXsrv `-ac` 关闭访问控制），不落盘、不写日志；熵源异常时退化为固定占位串，仍保证 xauth add 参数非空。用户配置层面 cookie 仍可留空，UI 与持久化不变。
- 验证：待 `cargo check` / `clippy -D warnings` / `cargo test --no-default-features` 与实机复验（远端不再报 xauth 错、`echo $DISPLAY` 有值、GUI 弹窗）。

## 2026-11-21 内置 X Server 生命周期管理（捆绑 VcXsrv 方案）

- 背景/动机：用户希望 MyTerm 内置 X Server，免去手动安装 / 启动 VcXsrv。评估后采用「捆绑 + 自动拉起 + 自动回收」方案（自研 X Server 不现实；RDP/VNC 是另一套协议）。
- 关键改动点：`src/session/ssh.rs` 新增 `XServerManager`（Tauri State，全局唯一）——`ensure_ready` 先探测配置的回环地址是否已有 X Server 监听，无则从资源目录拉起 `vcxsrv.exe`（display 号按配置端口反推，`-multiwindow -ac -nowgl`），tokio sleep 轮询最多 2s 等就绪；`Drop` 在进程退出时 kill 由本管理器拉起的实例（复用系统实例不误关）。`src/main.rs` 注入该 State。`tauri.conf.json` 的 `bundle.resources` 增加 `resources/xserver`。新增 `resources/xserver/README.txt` 说明放置位置与 GPL 合规。
- 约束与权衡：**不随源码附带第三方 GPL 二进制**，需使用者合规获取 `vcxsrv.exe` 放入 `resources/xserver/`；三级路径探测与 `resources/blesh` 一致（打包两种布局 + 开发态工程目录兜底）。若 6000/配置端口已有实例（系统预装）则直接复用，不重复拉起。X Server 未就绪只降级本次 X11 转发、不阻断 SSH 连接；仍在连接的后台 task 内 await，不占 command handler。
- 验证：`cargo check`、`cargo clippy -- -D warnings`、`cargo test --no-default-features`（61 passed / 3 ignored）通过，IDE 诊断 0 条。
- 二进制获取（同日续）：用户确认后，从官方 GitHub 仓库 `marchaesen/vcxsrv` 的 21.1.16.1 release 下载 `vcxsrv-64.21.1.16.1.installer.noadmin.exe`（经 gh-proxy.org 加速，安装包装人 SHA-256 `dea6c7d6…d620`），用 7-Zip 解包提取全部 5202 个文件到 `resources/xserver/`（含 `vcxsrv.exe`、依赖 DLL、字体、locale），未运行安装程序、未改动系统。`README.txt` 已记录版本 / 来源 / 校验值 / GPL 合规提醒。内置拉起链路与远端 GUI 显示仍需实机确认。
- 待办/边界：macOS/Linux 未适配（X Server 捆绑仅 Windows 有意义，其他平台需系统自带 X Server 或走复用路径）；端口被非 X Server 程序占用时探测会误判为就绪；该目录约 101MB，会显著增大发布包。

## 2026-11-21 新增 SSH X11 转发（按主机配置）

- 背景/动机：用户要求给 SSH 会话增加 X11 转发，让远端 GUI 程序显示到本地 X Server（如 Windows 上的 VcXsrv）。经确认采用「每个 SSH 主机单独配置」与「cookie 可选 + 仅回环地址」方案。
- 关键改动点：
  - 后端 `hosts.rs`：`HostRecord` 新增 `x11_forwarding` / `x11_display`（SQLite，含旧库幂等迁移）与 `x11_cookie`（加密 KV `host_credentials`）；`validate` 加长度护栏；主机读写 / 删沿途贯通。
  - 后端 `session/ssh.rs`：新增 `X11Config` 与 `parse_x11_display`（纯函数，DISPLAY 语义 `6000+n` 与直写端口兼容、仅回环白名单、screen 解析）；`SshHandler` 新增 `x11` 字段并实现 `server_channel_open_x11`，把远端入站 x11 channel 与本地 X Server TCP 双向桥接（两路独立 tokio task，不阻塞 russh 事件循环）；`SshConnectParams` 加 `x11`，`connect_and_run` 在 session channel 上发 `x11-req`（multiconnection、MIT-MAGIC-COOKIE-1、screen）。新增 3 个 DISPLAY 解析单测。
  - 后端 `session/mod.rs`：`create_ssh_session` 追加 `x11_forwarding` / `x11_display` / `x11_cookie` 三个可选参数（兼容旧前端），做长度与「启用必填 DISPLAY」护栏，构造 `X11Config` 传入连接参数。
  - 前端：`sessionStore.ts` 的 `Host` / `HostRecord` 与 `toRecord`/`fromRecord`/`updateHost` 贯通三个字段（cookie 编辑留空沿用原值），`paneStore.ts` 的 `TermTab.ssh` 与 `updateHostConnection` 同步；`TerminalCanvas.vue` 调 `create_ssh_session` 带上三个参数；`NewHostDialog.vue` 新增「X11 转发」开关 + DISPLAY / Cookie 输入，启用时必须填 DISPLAY。
- 约束与权衡：安全上强制仅回环 X Server（远端一旦连上 X Server 可完全控制它），cookie 可空以适配 VcXsrv「Disable access control」，cookie 绝不写入日志；X11 配置非法只降级禁用并记日志，不阻断 SSH 连接；桥接失败仅关闭该 x11 channel，不影响交互 shell；未启用时不发 x11-req、远端开 x11 channel 直接拒绝。russh 版本 0.62.7 已核对真实 API（`server_channel_open_x11` / `Channel::split` / `request_x11`），未臆造。
- 验证：`cargo check --no-default-features`、`cargo clippy --no-default-features -- -D warnings`、`cargo test --no-default-features`（61 passed / 3 ignored）与 `npm --prefix ./frontend run build`（vue-tsc 0 error）均通过，IDE 诊断 0 条。需用户实机确认：VcXsrv 场景下远端 `xterm` 等 GUI 程序能显示到本地。

## 2026-11-21 移除 tab 栏覆盖式滚动条

- 背景/动机：用户觉得覆盖式半透明滚动条的视觉效果不好，要求移除该滚动条。
- 关键改动点：`frontend/src/components/PaneView.vue` 移除 `attachOverlayScrollbar` 的 import、`tabbarScrollbarCleanup` 状态与创建 / 清理逻辑，tab 栏不再挂自绘滚动条；CSS 注释同步更新。`overlayScrollbar.ts` 保留上一步新增的 options 通用能力（无调用方，不影响行为，供后续复用）。
- 约束与权衡：tab 栏不显示任何滚动条（原生条仍压成 0 高）；横向滚动完全由 `onTabWheel` 滚轮和左右箭头驱动，两者不受影响；`ResizeObserver` 仍保留用于箭头显隐刷新；其它面板的自绘滚动条不受影响。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：tab 栏无滚动条显示、滚轮与左右箭头仍可左右切换 tab。

## 2026-11-21 tab 栏滚动条改为覆盖式半透明指示块

- 背景/动机：用户希望 tab 溢出时滚动条与 tab 等高重叠、半透明常驻，鼠标移上去能看出大致滚动位置，滚轮滚动时随之变化，并且不需要拖拽滚动条（滚轮已可驱动）。
- 关键改动点：`overlayScrollbar.ts` 的 `attachOverlayScrollbar` 新增可选 `options`（`thickness` 支持 number 或实时计算函数、`background`、`radius`），update 时按实时厚度更新 thumb 尺寸与位置；`PaneView.vue` 的 tab 栏改为传选项：厚度取 tab 内容区高度（`clientHeight - paddingTop`）、背景用 `color-mix(in srgb, var(--accent) 16%, transparent)`、圆角 3px，并把原生 `::-webkit-scrollbar` 压回 0 高移除拖拽支持。横向滚动继续由 `onTabWheel` 滚轮和左右箭头驱动。
- 约束与权衡：自绘层 `pointer-events:none`，不拦截 tab 点击 / 拖拽 / 滚轮；指示块只做位置与范围提示，不可拖拽；厚度用函数按容器实时计算，主题字号变化时 ResizeObserver 触发 update 会同步尺寸；其余面板（侧栏等）不传 options，保持原细条样式，行为不变。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：指示块半透明与 tab 等高重叠、hover / 滚轮时显现并随位置变化、无法拖拽滚动条、tab 点击拖拽与终端滚轮不受影响。

## 2026-11-21 tab 栏支持滚轮转为水平滚动

- 背景/动机：用户反馈多个 tab 溢出时只能拖滚动条或点箭头，希望鼠标停在标签上时滚轮也能左右切换标签（VSCode 风格）。
- 关键改动点：`frontend/src/components/PaneView.vue` 新增 `onTabWheel` 并绑定到 `.pane-tabbar` 的 `wheel` 事件——垂直滚轮（`deltaY`）折算成 `scrollLeft` 实现左右滚动；内容未溢出时不拦截；触控板横向滚动（`|deltaX|` 占优）交回浏览器原生处理避免重复；`deltaMode` 像素 / 行 / 页折算成像素。滚动后的 `scroll` 事件沿用现有 `updateTabScrollHints` 刷新箭头与自绘滚动条。
- 约束与权衡：只接管垂直滚轮，不改变终端区域滚轮（终端画布不在 tabbar 内，事件不冒泡到此处）；箭头固定步长平滑滚动与滚动条拖拽保持不变；无溢出时完全不 `preventDefault`，避免吞掉无效滚轮。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：鼠标停在标签上垂直滚轮可左右滚动、到两端箭头禁用态正确、终端区域滚轮仍正常滚动缓冲。

## 2026-11-21 修复 tab 栏横向滚动条与标签重叠且无法拖动

- 背景/动机：用户反馈 tab 数量超过一屏时，底部滚动条与 tab 重叠、拖动被 tab 抢走。根因是 tabbar 把原生横向滚动条压成 `height: 0`，只留自绘 thumb 显示；自绘 thumb 画在栏底往上 10px，而 tab 因原生条不占位延伸到栏底，两者重叠；自绘层 `pointer-events:none` 又把拖拽穿透给下面的 tab，被 tab 拖拽逻辑接管。
- 关键改动点：`frontend/src/components/PaneView.vue` 恢复原生横向滚动条 10px 占位（透明但可拖拽），`scrollbar-width` 由 `none` 改为 `auto`，`::-webkit-scrollbar` 高度由 0 改为 10px（与 `overlayScrollbar.ts` 的 `H_THICKNESS` 一致）。自绘 thumb 仍覆盖其上负责渐变显隐，tab 下沿因原生条占位自然贴紧滚动条顶端。
- 约束与权衡：滚动条视觉位置不变（仍在栏底 10px），只是从「覆盖 tab」变成「tab 下方占位」；原生条 track / thumb 保持透明，拖拽事件穿透到原生条而非自绘层，tab 不再抢事件；滚轮横向滚动与左右箭头不受影响。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：多个 tab 溢出时滚动条贴紧 tab 下沿、可直接拖动滚动、左右箭头仍可用。
- 后续修正（同日）：用户反馈 tab 下沿与滚动条仍有空隙。根因是上一步加的 `scrollbar-width: auto` + `scrollbar-color: transparent transparent` 让 Chromium 走标准滚动条路径、忽略 `::-webkit-scrollbar` 的 10px 固定高度，原生条按默认更宽高度占位，与按 10px 定位的自绘 thumb 错位。改为去掉这两个标准属性（WebView2 走 Chromium 伪元素路径即可），并把栏底 1px 分隔线从 `.pane-tabbar` 移到 `.tabbar-wrap`（同时去掉 `.tab-arrow` 的 border-bottom），使 `elRect.bottom - H_THICKNESS` 算出的 thumb 顶端与原生滚动条顶端精确对齐，tab 下沿贴紧滚动条。

## 2026-11-21 快速命令标题栏工具按钮上移到 SidePanel

- 背景/动机：用户指出快速命令面板出现两个「快速命令」标题——SidePanel 标题栏已显示面板名，面板内部又有一行 `sp-head`，且新建命令 / 新建分组 / 折叠所有三个按钮藏在内部标题行里。要求去掉内部标题，把按钮完全提到 SidePanel 标题栏。
- 关键改动点：`QuickCommandsPanel.vue` 删除内部 `sp-head`（标题 + caret + 三个工具按钮）及 `collapsed.list` / `toggle` / `allCollapsed` / `toggleAll`，列表直接渲染；新增 `myterm:quick-command-action` 全局事件监听处理三个动作（折叠动作改为只切换全部分组折叠，不再有列表级折叠）。`SidePanel.vue` 在标题栏右侧为 `quick-commands` 面板渲染同款三个按钮，点击 emit 该事件，按钮 `@pointerdown.stop` 避免触发标题栏 dock 拖拽；同时把 `quick-commands` 加入 `panel-content--flush`，列表紧贴标题栏。折叠按钮的图标与 title 由 store 的 `areAllGroupsCollapsed` 驱动，折叠 / 展开时切换向下 / 向上双箭头，补上原先内部按钮随状态变化的样式。
- 约束与权衡：按钮逻辑仍留在面板组件内（面板异步加载，SidePanel 不直接持有面板方法），仅通过命名事件转发，符合命令历史面板的全局事件先例；SidePanel 只读 `quickCommandStore.areAllGroupsCollapsed` 用于图标，不重复维护折叠状态；三个按钮的 title / SVG 与原内部按钮一致；`panel-content--flush` 只影响顶部留白，不改行布局。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：面板内只剩一个标题、标题栏右侧显示三个按钮且点击可用、折叠按钮图标随分组折叠状态切换、按钮不误触 dock 拖拽。

## 2026-11-21 快速命令面板对齐命令历史样式并收敛操作到右键菜单

- 背景/动机：用户希望快速命令的列表样式与命令历史一致，行内只留执行箭头，编辑 / 删除等操作收进右键菜单，并把历史面板显示时间的位置用于显示该命令的快捷键。
- 关键改动点：`frontend/src/components/QuickCommandsPanel.vue` 命令行改用与历史面板相同的 `.ch-row` / `.ch-body` / `.ch-actions` 布局（斑马纹、底分隔线、选中态、hover 浮现箭头一致），右侧 `.ch-meta` 位放快捷键徽标；移除行内编辑 / 删除按钮与分组行的 × 删除按钮，新增 Teleport 右键菜单（命令行：编辑命令 / 删除命令；分组行：删除分组），沿用历史面板的视口边界定位与 pointerdown / Esc 关闭方式。
- 约束与权衡：顶部「新建命令 / 新建分组 / 折叠所有」工具按钮保留；执行箭头默认隐藏（`opacity: 0`，仍占 26px 位），hover 整行才浮现，无终端等禁用场景始终不显示；组内缩进引导线、选中态与 SQLite 持久化逻辑未改；右键菜单 Teleport 到 body 避免被列表 `overflow` 裁剪，样式在本组件 scoped 内定义，不改动命令历史面板。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：行样式与历史一致、行内只有 ▶、快捷键出现在右侧时间位、右键命令行 / 分组弹出对应菜单且点外部或 Esc 可关闭。

## 2026-11-21 修正辅助侧栏开关初始状态

- 背景/动机：用户发现启动后标题栏辅助侧栏按钮高亮（`showRightSidebar` 默认 `true`），但右栏三个 sidebar 面板默认都是 `active: false`，实际看不到侧栏，按钮选中态与实际显示不一致。
- 关键改动点：`frontend/src/stores/panelStore.ts` 将 `showRightSidebar` 初始值改为 `false`，同步 `sidebarVisibleBeforePage.right` 初值，并补注释说明首次开启由 `toggleRightSidebar` 自动激活面板。
- 约束与权衡：左栏默认值与各面板 active 状态不变；启动时右栏不高亮、不占位，首次点菜单 / `Ctrl+Alt+B` / ◨ 按钮时由 `toggleRightSidebar` 自动激活「快速命令」等可用面板，按钮随之高亮；无终端等无可用面板场景仍保持无内容。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：启动后辅助侧栏按钮不高亮、右栏不显示；首次点击后出现「快速命令」面板且按钮高亮。

## 2026-11-21 切换辅助侧栏时自动激活右栏面板

- 背景/动机：用户反馈菜单「视图 → 切换辅助侧栏」没什么效果。根因是该开关只翻转 `showRightSidebar`，而右栏渲染还要求存在 `activeRightPanel`；默认右栏三个 sidebar 面板均为 inactive，切换布尔值不会产生任何可见变化。
- 关键改动点：`frontend/src/stores/panelStore.ts` 新增 `toggleRightSidebar` action，打开时若无活动右栏面板，按面板定义顺序自动激活首个当前可用的右侧 sidebar 面板（复用 `isPanelEnabled` 过滤，再交给 `selectPanel` 展开右栏并独占激活）；`frontend/src/components/TitleBar.vue` 的菜单项、`Ctrl+Alt+B` 与标题栏 ◨ 按钮统一改调该 action，避免三处入口逻辑漂移。
- 约束与权衡：关闭侧栏保持原语义；已有活动面板时只切显隐，不替换用户当前选择；无终端 / 无可用右栏面板时仍只切开关（右栏因无内容不渲染），不强行激活被禁用面板；`selectPanel` 顺带处理设置页退出、隐藏面板恢复与同栏独占，不重复实现。`Ctrl+Alt+B` 键位与布局结构未改。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：右栏无内容时关掉再打开开关，会自动出现「快速命令」面板（有终端前提下）；已有活动面板时切换仍只收起 / 展开。

## 2026-11-21 清理已实现功能的 Phase 注释并梳理未完成项

- 背景/动机：代码注释里保留了大量早期 Phase / 占位说明，其中配置、SSH、SFTP、监控、密钥、会话、历史、搜索、终端渲染等早已落地，继续留在注释里会误导维护者；同时需要把真正未完成项单独梳理出来。
- 关键改动点：清理 `src/**/*.rs` 与 `frontend/src/**/*.{ts,vue}` 中已实现功能的 Phase 阶段标记与过时“占位/待接入”描述，改为当前职责描述；保留算法步骤、事件阶段（如「捕获阶段」「第一/第二阶段」）等技术性“阶段”用语；修正 `App.vue`「零 Rust invoke」与 `paneStore.ts`「后端未跟踪 cwd」两处过时说法。只改注释，不改行为。
- 约束与权衡：未实现项的 `Phase` / `TODO` 标记保留，便于后续检索；`docs/AICHANGELOG.md` 中的历史记录不改写。
- 仍未实现 / 仍受限：
  1. 快速命令快捷键仍由 `quickCommandStore.ts` 独立 `window keydown` 处理，未收编进统一快捷键体系，与标题栏 `Ctrl+B` / `Ctrl+,` 存在潜在冲突（`App.vue:88`、`QuickCommandsPanel.vue:8`、`quickCommandStore.ts:256`）。
  2. 标题栏菜单快捷键仍是「Phase 9 体系落地前的最小实现」，未与统一快捷键体系合流（`TitleBar.vue:124`）。
  3. `mainPage` 仍是设置 / 主题整页的专用状态，尚未替换为正式 Tab 系统（`panelStore.ts:105`）。
  4. SSH 密钥面板后端与 UI 均已实现，但入口仍被 `ALWAYS_DISABLED` 禁用（`panelStore.ts`、`ActivityBar.vue`）。
  5. WSL `/mnt/<盘符>` 路径无法映射回 Win32 路径，跟随终端目录在该场景仍受限（`SettingsPage.vue:261`、`TerminalCanvas.vue`）。
  6. 「复制当前工作目录」入口未提供；后端已有 `session_cwd`，复制 tab 仍使用创建时记录的起始目录（`paneStore.ts`）。
  7. 大文件下载仍受体积阈值拒绝（`src/local_fs.rs`）。
  8. `add_host` 只创建无 SSH 地址的预设主机，真实 SSH 由 `ensure_ssh_host` 承担；这是分层设计而非缺失（`src/session/mod.rs`）。
- 验证：`cargo check --no-default-features`、`cargo clippy --no-default-features -- -D warnings`、`cargo test --no-default-features`、`npm --prefix ./frontend run build` 均通过，IDE 诊断 0 条。

## 2026-11-21 历史提示候选项显示 Alt+N 并直接执行

- 背景/动机：用户希望在输入命令时的候选列表每一项上直接看到 `Alt+1` / `Alt+2` 等触发键，并按该键直接执行对应命令；此前 `Alt+数字` 只「采用」不执行，界面也不显示编号。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 把上一轮的快速命令快捷键徽标换成 `.sug-hotkey`（`Alt+1`…`Alt+8`）；`acceptAndSubmitSuggest` 支持传入下标，`Alt+Digit1..9` 分支改为 `acceptAndSubmitSuggest(idx)`；候选项 tooltip 与底部提示同步说明。`docs/KEYMAP.md` 增加 `Alt+1`…`Alt+8` 行，并把「界面不显示编号」的说明改为编号徽标与按键一一对应。
- 约束与权衡：候选上限 `SUGGEST_MAX=8`，徽标与按键一一对应；`Alt+9` 及超出当前列表长度的编号仍透传给终端（shell 数字参数键）；鼠标点击、`Tab` / `→` / `Alt+L` 仍是只采用不执行，避免改变普通提交语义；使用次数仍不展示。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：候选项右侧显示 `Alt+1` 等徽标、按对应键一条命令被采用并立即执行、无效编号仍交给终端。

## 2026-11-20 历史提示列表用快捷键徽标替代使用次数

- 背景/动机：用户反馈输入命令时的候选提示不用显示执行次数，但希望看到该命令是否已绑定快速命令快捷键，便于发现一键触发方式。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 移除候选条右侧的 `×N` 使用次数徽标与 `.sug-count` 样式；新增从 `quickCommandStore.commands` 构建的「命令 → 快捷键」映射，命令完全匹配且配置了快捷键时显示 `.sug-shortcut` 徽标；同步候选列表注释为「当前 tab / 最近 / 频度排序，最多 8 条」。
- 约束与权衡：候选排序仍沿用原有规则，使用次数只是不再展示；快捷键按命令原文精确匹配，只显示首个已配置快捷键的快速命令；未绑定快捷键的候选右侧为空，不影响删除按钮固定在行尾。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：提示列表不再出现 `×N`、已配置快捷键的快速命令在候选中显示对应组合键。

## 2026-11-20 移除标题栏中的首选项菜单入口

- 背景/动机：用户指出 Dock 已有设置入口，`Ctrl+,` 也能打开设置，菜单里的「首选项」重复；且该项挂在「编辑(E)」菜单下语义也不合适。
- 关键改动点：`frontend/src/components/TitleBar.vue` 删除整个「编辑(E)」菜单组及其「首选项」项，移除 `Alt+E` 访问键映射；菜单栏收敛为「连接 / 视图 / 帮助」，同步组件头注释与快捷键注释；Dock 图标和 `Ctrl+,` 打开设置保持不变。
- 约束与权衡：设置入口仍保留 Dock 与快捷键两处，可发现性不受影响；菜单访问键 `Alt+E` 释放，未改快捷键 `Ctrl+,`、设置页与 configStore。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：标题栏不再显示「编辑」菜单，`Alt+E` 无响应，`Ctrl+,` 与 Dock 设置图标仍可打开设置页。

## 2026-11-20 设置页默认 Shell 只列已安装项

- 背景/动机：设置页的下拉框硬编码了 PowerShell 7（pwsh），但本地环境面板只列探测到且可用的 shell；本机未安装 pwsh，导致下拉框有该项、侧栏却没有 `local-pwsh` 主机，且当前 `config.yaml` 里残留 `defaultShell: pwsh` 会让新建终端直接启动失败的 `pwsh.exe`。
- 关键改动点：`sessionStore.ts` 新增 `localShells`，从已 seed 的 `local-*` 主机派生 id/名称（后端只 seed 可用项，WSL 各发行版也在内）；`SettingsPage.vue` 下拉改为渲染该列表，并在检测到配置值不在列表中时回退到 PowerShell / 首个已安装项（由 configStore 防抖回写）；`paneStore.ts` 的 `openDefaultTerminal` / `openDirectoryTab` 改用同一份已安装列表校验，失效时运行时回退且展示名取真实主机名。
- 约束与权衡：不再硬编码 shell 选项，新增安装或卸载 shell 后随 `session-list` 自动反映；运行时回退只保证当前操作可用，配置回写由设置页 watch 完成，避免 store 间互相写配置；WSL 发行版现在也能作为默认 shell 使用。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：设置页只显示本机已有 shell、残留 `pwsh` 自动修正、新建终端与资源管理器打开都使用已安装项。

## 2026-11-20 无终端 tab 时禁用历史与快速命令面板

- 背景/动机：用户指出命令历史和快速命令在没有打开任何终端 tab 时仍可打开；两者都依赖活动终端上下文（历史来源、快速命令发送目标），空 tab 状态下展示没有意义。
- 关键改动点：`frontend/src/stores/panelStore.ts` 将 `command-history` / `quick-commands` 从 `ALWAYS_AVAILABLE` 移出，复用既有 `hasTerminalContent` 规则；Activity Bar 图标随之置灰并提示「请先打开一个终端会话」，`selectPanel` 统一拦截点击 / 快捷键 / 命令中心，最后一个 tab 关闭时已打开的侧栏自动收起。
- 约束与权衡：会话管理、主题、设置仍始终可用；资源监控仍需 SSH 会话；只改面板启用规则，面板内容与 SQLite 数据不变。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：无 tab 时两个图标禁用且无法打开，打开任意终端后可正常打开，关闭最后一个 tab 时侧栏自动收起。

## 2026-11-20 快速命令改用 SQLite 持久化

- 背景/动机：用户反馈快速命令每次启动都重置。根因是 `quickCommandStore` 只用硬编码种子初始化 Pinia，新建/编辑/删除/快捷键/折叠状态全在内存里，没有 localStorage 或后端写入。
- 关键改动点：新增 `src/quick_commands.rs`，在共用的 `myterm.db` 中建 `quick_command_groups` / `quick_commands` / `quick_command_meta` 三表，提供 `quick_command_list` / `quick_command_save`（数组顺序存 `sort_order`，一次事务全量替换，`initialized` 区分首次种子与用户主动清空）；`main.rs` 注册 `QuickCommandState` 与两个 command，磁盘失败降级内存库；`quickCommandStore.ts` 启动时加载，首次注入种子并落库，之后任一分组/命令字段（含折叠）变更 200ms 防抖回写，选中态不入库。`QuickCommandsPanel.vue` 注释同步。
- 约束与权衡：全量快照替换比逐条 upsert 更容易保证分组与命令一致，但每次变更写全量数据；快速命令数量有限，这点开销可接受。所有 SQL 字段用 `params!` 绑定，避免注入；`initialized` 标记确保用户清空后不会被种子重新填满。磁盘不可用时降级内存库，本次会话可用但重启后数据不保留。
- 验证：`cargo check --no-default-features`、`cargo clippy --no-default-features -- -D warnings`、`cargo test --no-default-features`（58 passed / 3 ignored，含 3 个新增 quick_commands 单测）、`npm --prefix ./frontend run build` 均通过，IDE 诊断 0 条。需用户实机确认：新建/编辑/删除/快捷键/折叠在重启后保留，用户清空后重启仍为空。

## 2026-11-20 快速命令缩进对齐会话侧栏

- 背景/动机：快速命令分组标题 / 组内命令 / 根级命令的缩进是 12/28/12px，和会话侧栏的 14/30/12px 层次不一致，且缺少分组引导线，视觉上分不清父子层级。
- 关键改动点：`frontend/src/components/QuickCommandsPanel.vue` 引入与 GroupTree 同名的缩进常量（GROUP_INDENT=14、GROUPED_COMMAND_INDENT=30、ROOT_COMMAND_INDENT=12、CARET_CENTER=8）；分组标题左内边距 14px，组内命令 30px、根级命令 12px；组内命令通过 `--qc-guide-left` 画 1px 引导线对齐折叠箭头中心；去掉之前为对齐历史面板加的左右 6px margin。
- 约束与权衡：只改视觉层级，分组折叠、选中、快捷键录制、发送 / 编辑 / 删除逻辑不变；斑马纹 / 底分隔线 / 选中竖线仍沿用历史面板；未改依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认分组标题、组内命令、根级命令的层次与会话侧栏一致，引导线对齐折叠箭头。

## 2026-11-20 历史面板 30 天范围说明改为弱提示

- 背景/动机：meta 行常驻「仅显示最近 30 天」文案占用视觉空间，用户希望改成弱提示，不再直接写在面板上方。
- 关键改动点：`frontend/src/components/CommandHistoryPanel.vue` 移除 meta 行的 `ch-range-note` 常驻文案与对应 CSS；改为搜索框 `title` 提示「仅显示最近 30 天的命令」，并在空结果文案里带上相同时间范围；搜索、过滤、折叠和 30 天截断逻辑不变。
- 约束与权衡：范围信息只在 hover 搜索框或结果为空时可见，降低常驻干扰，但用户不 hover 且列表非空时不会主动看到说明；时间范围仍由 `RECENT_DAYS` 单点控制，文案随常量更新。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认搜索框 hover 提示与空结果文案正确、面板上方不再显示常驻说明。

## 2026-11-20 历史面板增加普通模式单行选中竖线

- 背景/动机：快速命令点击行会出现背景高亮和左侧 2px accent 竖线，历史面板只有批量模式勾选时才有该样式，普通点击行没有视觉反馈。
- 关键改动点：`frontend/src/components/CommandHistoryPanel.vue` 新增 `selectedHistoryKey` 与 `rowKey` / `selectRow`；普通模式点击历史行设置选中 key，模板把 `is-selected` 条件扩展为「批量已选」或「普通模式 key 匹配」。复用既有 `.ch-row.is-selected` 样式（蓝色弱填充 + 左侧竖线），不新增 CSS。
- 约束与权衡：普通模式选中仅作视觉反馈，不触发执行或删除；批量模式仍由 checkbox / `selectedIds` 控制，点击行不会干扰多选；选中 key 用合并后的 `allIds` 拼接，重复命令合并行仍能稳定选中。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认点击历史行出现竖线、批量勾选不受影响。

## 2026-11-20 修复快速命令 hover 时的宽度跳动

- 背景/动机：快速命令分组的删除按钮和命令行的操作按钮原来用 `display: none` 切换，鼠标移入时才占位，导致分组名/计数和命令预览左右跳动；保留背景高亮即可，不需要宽度变化。
- 关键改动点：`frontend/src/components/QuickCommandsPanel.vue` 把 `.qc-del` 与 `.qc-actions` 改为 `display: inline-flex` 始终占位，默认 `opacity: 0` + `pointer-events: none`，hover 或 `:focus-within` 时只切到 `opacity: 1` 并恢复指针事件；保留原有行/分组 hover 高亮。
- 约束与权衡：按钮区始终占据固定宽度，命令预览的非 hover 可用宽度略减，换取无布局抖动；`pointer-events: none` 避免隐藏按钮被误点，`:focus-within` 保证键盘聚焦时按钮可见。折叠、发送 / 编辑 / 删除逻辑与快捷键不变。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认 hover 时只出现高亮与按钮淡入、文字不再左右跳动。

## 2026-11-20 快速命令面板样式对齐历史面板

- 背景/动机：快速命令面板与刚改版的历史面板并列时视觉差异明显：分组头是普通矮行、命令列表没有斑马纹与底分隔线、行内操作按钮和空状态尺寸也不一致。
- 关键改动点：`frontend/src/components/QuickCommandsPanel.vue` 分组头改为 sticky 通栏、底分隔线、右侧计数的历史日期分隔条样式；命令行补斑马纹 / 底分隔线 / 选中态蓝色填充与左侧 accent 条；行内发送 / 编辑 / 删除按钮改为 26px 容器、16px、2px 描边 SVG；空状态居中留白，列表留白与历史一致。
- 约束与权衡：纯样式调整，分组折叠、快捷键录制、发送 / 编辑 / 删除逻辑与数据结构均不变；分组名不使用 `uppercase`，避免改变用户自定义名称的显示。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认分组头吸顶、行斑马纹 / 选中态、按钮尺寸与历史面板观感一致。

## 2026-11-20 修正折叠 chevron 的旋转方向

- 背景/动机：展开态 chevron 是向下的 `∨`，折叠时用 `rotate(90deg)` 实际指向左侧，与「折叠=向右 `›`」的直觉相反；侧栏、分组树与历史面板三处都存在该问题。
- 关键改动点：`frontend/src/components/side-panel-shared.css`、`GroupTree.vue`、`CommandHistoryPanel.vue` 的折叠态旋转统一由 `rotate(90deg)` 改为 `rotate(-90deg)`，同步修正注释为「逆时针 90° 指向右侧」。`SearchPanel.vue` 的 `›` 按钮展开时转 90° 变向下，语义正确，未改动。
- 约束与权衡：只改 CSS transform 方向与注释，折叠状态逻辑、DOM 结构、快捷键和依赖都不变；三处样式仍保持同一套 chevron 尺寸与线宽。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：折叠后箭头指向右侧、展开后指向下方。

## 2026-11-20 历史面板日期折叠箭头样式与侧栏统一

- 背景/动机：新增的日期折叠箭头用字符 `▾` 绘制，尺寸偏小且随字体渲染变化，与侧栏统一的 SVG chevron 风格不一致。
- 关键改动点：`frontend/src/components/CommandHistoryPanel.vue` 把日期标题里的字符箭头换成与 `.sp-caret` 相同的 SVG chevron（`viewBox="0 0 16 16"`、`M4 6l4 4 4-4`），样式对齐 16px 容器 / 14px 图形 / 2px 描边 / `var(--fg-dim)` 与 hover 提亮，折叠旋转沿用工程的 `rotate(-90deg)`（向下→向右）。
- 约束与权衡：纯样式调整，折叠逻辑、可访问属性与 30 天过滤均不变；不新增依赖、不改快捷键。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认箭头大小与侧栏一致、折叠/展开方向符合预期。

## 2026-11-20 历史面板日期分组可折叠，并只显示最近 30 天

- 背景/动机：历史列表按日期分组后，日期标题只是静态标签，无法临时收起某个分组；列表还会展示后端返回的全部记录（最多 500 条，可能跨越数月），用户更关心最近活动。
- 关键改动点：`frontend/src/components/CommandHistoryPanel.vue` 新增 `RECENT_DAYS = 30`，`items` 在关键字过滤后按 `Date.now() - 30 天` 截断，连续重复合并只发生在过滤后的序列上；日期标题改为 `<button>`，点击切换该组折叠状态，带 `aria-expanded`、箭头指示与组内条数；时间范围改为搜索框 title 与空结果文案的弱提示（见后续条目）。
- 约束与权衡：只在展示层过滤，数据库与终端候选补全仍保留完整历史；折叠状态仅存组件内存，面板重建后回到全展开；不改后端查询上限、快捷键或依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：点击日期标题可收拢/展开、条数显示正确、30 天前命令不再显示、搜索与连续重复合并不受影响。

## 2026-11-20 默认主题改为 Dracula

- 背景/动机：用户要求把默认风格设为 Dracula。原默认 Mocha 只在 `config.yaml` 缺失时生效，且窗口静态底色与首帧 CSS 回退色仍是 Mocha 的 `#11111b`，首次启动会出现主题与底色不一致。
- 关键改动点：`src/config.rs` 的 `AppConfig::default` 与 `theme_id()` 锁异常回退改为 `dracula`，主题字段注释补上 `dracula`；`frontend/src/stores/configStore.ts` 的 `DEFAULT_CONFIG.theme` 改为 `dracula`，同步启动缓存注释；`tauri.conf.json` 的 `backgroundColor` 与 `frontend/index.html` 首帧 CSS 回退色统一改为 Dracula 的 `#282a36`。
- 约束与权衡：只改默认值与首帧底色，不改主题定义、CSS 变量、快捷键或依赖；已有 `config.yaml` 的主题值仍优先，不强制覆盖用户已保存的选择；未知主题 id 仍按前端 `getTheme` 回退 Mocha。
- 验证：`cargo check --no-default-features`、`cargo clippy --no-default-features -- -D warnings`、`cargo test --no-default-features`（55 passed）、`npm --prefix ./frontend run build` 均通过，IDE 诊断 0 条。需用户实机确认：无 `config.yaml` 的新实例启动即为 Dracula 且无闪色；已有配置仍保持原主题。

## 2026-11-20 修复滚动条插值重绘的 TS18048 类型错误

- 背景/动机：`npm --prefix ./frontend run build` 在 `TerminalCanvas.vue(771)` 报 `TS18048: 'snapshot.history_rows' is possibly 'undefined'`，前端交付门槛无法通过。根因是滚动条亮度插值重绘条件写成 `snapshot?.history_rows > 0`，而 `snapshot` 类型为 `TermSnapshot | null`，可选链结果变成 `number | undefined`，与 0 比较时 TypeScript 拒绝。
- 关键改动点：仅改 `frontend/src/components/TerminalCanvas.vue`：把条件改为 `snapshot !== null && snapshot.history_rows > 0`，并补注释说明首帧输出前 snapshot 为 null、必须先判空再取字段。
- 约束与权衡：只在已有回滚行且滚动条 alpha 未稳定时继续 rAF 重绘，行为与原意一致；不改 snapshot 类型、不改绘制逻辑，不触及 Rust、快捷键或依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error，vite build 成功），IDE 诊断 0 条。需用户实机确认滚动条亮度过渡与自动淡出正常。

## 2026-11-20 修复 Git Bash 在含空格安装路径下启动为空 tab

- 背景/动机：用户反馈本机打开 Git Bash 只有黑色空 tab、没有提示符，另一台机器正常。本机 Git 装在 `C:\Program Files\Git`，快速/深度检测把未加引号的绝对路径写进 `exec_path`；`resolve_command` 的 `split_cmd` 按空白拆分后把 `C:\Program Files\Git\bin\bash.exe` 拆成 `C:\Program` 与 `Files\Git\bin\bash.exe`，`spawn_command` 失败，前端收不到任何输出。另一台机器装在 `D:\Programs\Git`（无空格）所以未触发。
- 关键改动点：`src/session/local.rs` 新增 `exec_path_for_command_line`，Git Bash 快速检测与后台深度检测写入 `exec_path` 前统一给含空格路径加双引号；`find_git_bash_path()` 仍返回原始路径供 `shell_command` 的 `CommandBuilder::new` 直接使用，默认启动语义不变；新增单测覆盖含空格/不含空格两种路径的拆分结果。
- 约束与权衡：只在检测出的 Git Bash 可执行路径写入 `exec_path` 时加引号，不修改通用 `split_cmd` 对 WSL 命令行与 gsudo 带引号命令的处理；不新增依赖、不改前端、不触及快捷键。`shell_command` 默认分支虽能按 ShellKind 定位 Git Bash，但 `create_session` 优先使用 exec_path，故必须在源头修正。
- 验证：`cargo test --no-default-features -- --ignored --nocapture probe_gitbash_enter_and_resize` 用真实 ConPTY 确认 Git Bash 本身能正常出提示符；修复后 `cargo fmt --all` 已执行并还原其带入的无关格式化，仅保留本次改动相关格式；`cargo check --no-default-features`、`cargo clippy --no-default-features -- -D warnings`、`cargo test --no-default-features`（55 passed）均通过，新增单测通过，IDE 诊断 0 条。需用户实机确认：本机新建 Git Bash tab 能显示提示符并可输入命令。

## 2026-11-20 侧边面板内容区样式适配命令历史面板

- 背景/动机：命令历史面板改成按日期分组后，日期分隔条需要 sticky 贴顶；侧栏统一的内容区留白与文件管理共享样式的 padding-top 会让分隔条无法真正贴到顶边。
- 关键改动点：`frontend/src/components/SidePanel.vue` 的 `panel-content--flush` 条件由 `sessions || file-tree` 扩展到 `command-history` 与 `resource-monitor`；`CommandHistoryPanel.vue` 列表 padding 由 `2px 0 8px` 改为只保留 `padding-bottom: 8px`；`SftpPanel.vue` 的 `.sftp-list` 覆盖共享样式的 `padding-top: 2px` 设为 0，并补注释说明覆盖原因。
- 约束与权衡：纯 CSS/间距调整，不改面板数据逻辑、快捷键或依赖；覆盖共享样式仅在文件列表面板生效，避免影响其它复用 `.sp-list` 的面板。
- 验证：随今日提交一并验证；补记时 `npm --prefix ./frontend run build` 因 `TerminalCanvas.vue(771)` 的 TS18048 未通过（由 63650d8 引入，现已修复），本轮仅补记录未改代码。需用户实机确认：命令历史日期分隔条贴顶、侧栏留白一致、文件列表面板无回归。

## 2026-11-20 双击 tab / 会话节点行为改为可配置

- 背景/动机：改名入口已统一到右键菜单，双击主区 tab 与连接树会话节点默认改为「复制开新 tab」；希望该项可按习惯切换为进入重命名或关闭响应。
- 关键改动点：`src/config.rs` 的 `AppConfig` 新增 `tab_double_click_action`，默认 `duplicate`，`sanitize` 对未知值回落 `duplicate`，注释化 YAML 模板同步输出该字段；`frontend/src/stores/configStore.ts` 增加对应联合类型与默认值；`frontend/src/components/SettingsPage.vue` 新增「双击 tab / 会话节点行为」下拉（复制开新 tab / 进入重命名 / 无动作）；`PaneView.vue` 与 `SessionPanel.vue` 的双击处理按配置分派。
- 约束与权衡：未知配置值统一回落 `duplicate`，避免手改 YAML 产生无响应交互；改名入口始终保留在右键菜单，不受该项影响；未改快捷键、未新增依赖。
- 验证：`cargo check --no-default-features` 与 `cargo test --no-default-features` 通过；补记时前端构建受 63650d8 引入的 TS18048 阻塞（与本改动无关，现已修复）。需用户实机确认三种选项均生效，右键改名不受影响。

## 2026-11-20 改名入口统一到右键菜单，单击/双击语义收敛

- 背景/动机：此前 tab 与会话节点靠「单击间隔」触发改名，隐式计时容易误触，且与单击选中 / 双击复制的语义混杂。
- 关键改动点：`frontend/src/components/PaneView.vue` 与 `SessionPanel.vue` 删除 `RENAME_MIN` / `RENAME_MAX` / `lastTabClickId` / `lastClickTs` 等单击计时改名逻辑及相关常量；改名只保留右键菜单入口；单击仅激活 / 选中，双击复制开同主机新会话。
- 约束与权衡：不改动复制 / 打开会话的既有语义，仅收敛触发方式；右键菜单继续提供改名，避免功能丢失；未改配置、快捷键或依赖。随后提交 ff73d88 将双击行为扩展为可配置项。
- 验证：随今日提交一并验证；补记时前端构建受 63650d8 引入的 TS18048 阻塞，现已修复。需用户实机确认：单击不再误触改名、双击复制开新 tab、右键改名仍可用。

## 2026-11-20 命令历史提示 2.5 秒自动消失并加淡出动画

- 背景/动机：命令历史面板执行、删除、清空等操作后的提示文字常驻不消，视觉上一直占用提示位。
- 关键改动点：`frontend/src/components/CommandHistoryPanel.vue` 新增统一 `setHint(msg)`，写入提示后 2.5 秒自动清空，连续操作会重置计时；所有原 `hint.value = ...` 调用点改为 `setHint(...)`；模板给提示套 `<Transition name="ch-hint-fade">`，配 0.3s 淡入淡出；`onBeforeUnmount` 清理 `hintTimer` 防止定时器泄漏。
- 约束与权衡：只改提示 UI 与定时器，不触碰历史数据、IPC 或批量删除逻辑；卸载清理避免组件反复挂载后残留回调；未改快捷键或依赖。
- 验证：随今日提交一并验证；补记时前端构建受 63650d8 引入的 TS18048 阻塞，现已修复。需用户实机确认：提示 2.5 秒后淡出、连续操作重新计时、面板卸载无泄漏。

## 2026-11-20 滚动条与终端面板交互重构

- 背景/动机：侧栏自绘滚动条与终端自绘滚动条宽度、位置、样式不一致；命令历史搜索框只有一个「清空」按钮，容易把「清除搜索关键字」误当成「清空历史」；历史命令整行可点执行容易误触。
- 关键改动点：`frontend/src/overlayScrollbar.ts` 竖向 / 横向 thumb 粗细 6/4→10，淡入 300ms / 淡出 800ms / 空闲隐藏 800ms，新增贴边偏移常量并设为 0；`TerminalCanvas.vue` 终端自绘滚动条改为 10px 胶囊、主题变量 `--border-strong` 取色，rAF 每帧插值 alpha（拖拽 1.0、刚滚完 1.0→0.75、随后 0.75→0.55、空闲 0.55），滚轮与轨道点击更新 `lastTouch`，位置用 `canvas.clientWidth` 贴右边避免 DPR 取整缝；`SidePanel.vue` / `PaneView.vue` 去掉右内边距适配自绘滚动条；`CommandHistoryPanel.vue` 搜索按钮按是否有输入切换「清除搜索」/「清空历史」，命令主体改纯展示 div，执行入口移到右侧箭头按钮。
- 约束与权衡：alpha 插值需要对未稳定帧继续重绘，但仅在 `history_rows > 0` 时触发，避免无历史空转；主题切换时同步刷新滚动条色缓存，避免每帧 `getComputedStyle`；未改快捷键、未新增依赖。
- 验证：`cargo check --no-default-features` 与 `cargo test --no-default-features` 通过；补记时 `npm --prefix ./frontend run build` 在本提交引入的 `TerminalCanvas.vue(771)` TS18048（`snapshot.history_rows` 可选）处失败，现已由后续提交修复，本轮仅补记录未改代码。需用户实机确认滚动条外观 / 亮度过渡、搜索按钮语义、命令执行入口位置。

## 2026-11-20 命令历史面板重构：完整时间线、批量删除与浏览器风格显示

- 背景/动机：旧历史按 `command + shell` 覆盖计数，只留一条记录，无法回看完整执行时间线，也不支持批量选择与删除；面板交互需要更接近浏览器的历史列表体验。
- 关键改动点：`src/history.rs` 改为每次执行都 INSERT 新记录（单条 `use_count` 固定 1），`frequency` 改为 `GROUP BY command, shell` + `COUNT` 聚合，新增 `history_remove_many` 批量删除并在 `src/main.rs` 注册 command，配套单测改为验证完整时间线与聚合次数；`frontend/src/stores/commandHistoryStore.ts` 用唯一自增乐观 id 保留加载期间新命令，按 `command + shell` 在前端聚合 `useCount`，接入批量删除；`frontend/src/components/CommandHistoryPanel.vue` 大幅重构为按日期分组、连续重复合并显示、多选 / 批量操作 / 右键菜单的浏览器风格列表；`panelStore.ts` 同步调整。
- 约束与权衡：保留完整时间线后「使用次数」由前端按 command+shell 聚合得出，后端单条记录不再自增减计数；shell 维度隔离仍然保留；多选与右键菜单只作用于历史面板，不改终端输入语义；未改快捷键、未新增依赖。
- 验证：`cargo test --no-default-features` 55 passed / 3 ignored；补记时前端构建受 63650d8 引入的 TS18048 阻塞（与本改动无关，现已修复）。需用户实机确认批量删除、日期分组、连续重复合并、右键菜单与高频命令排序。

## 2026-11-20 文件面板支持一键定位到终端当前目录

- 背景/动机：文件面板手动导航后可能与终端真实工作目录脱节，缺少一键同步入口；原刷新图标被替换后需要在更多菜单里保留刷新能力。
- 关键改动点：`frontend/src/components/SftpPanel.vue` 顶部工具按钮由「刷新」改为「定位到终端当前目录」（准星图标），新增 `locateToTerminalCwd`：本地 CMD / PowerShell 调 `session_cwd` 读进程真实 cwd（PEB），Git Bash / WSL / SSH 按 `takePendingCwdTarget` → `getSessionCwd` 的命令跟踪链路取目录，拿到有效路径后走 `applyPath` 切面板；更多菜单新增「刷新列表」保留原刷新能力。
- 约束与权衡：Git Bash（MSYS2）进程 cwd 不随 `chdir` 变化，必须跳过 `session_cwd` 改走命令跟踪；定位只切文件面板视图，不改终端 cwd；目录不可达时给错误提示并保持原目录。未改 Rust IPC、快捷键或依赖。
- 验证：随今日提交一并验证；补记时前端构建受 63650d8 引入的 TS18048 阻塞，现已修复。需用户实机确认 CMD / PowerShell / Git Bash / WSL / SSH 下定位结果正确，更多菜单刷新仍可用。

## 2026-11-20 标签页支持自定义颜色，命令历史提示排序优化

- 背景/动机：标签颜色只有固定预设色板，无法使用自定义色；命令历史提示只按全局频次排序，当前 tab 刚执行过的命令不够靠前。
- 关键改动点：`frontend/src/components/PaneView.vue` 右键色板新增 `<input type="color">` 自定义颜色按钮，最近使用颜色通过 `localStorage` 持久化（最多 6 个，排在预设前，色板最多 11 预设 + 1 自定义），选中颜色推入最近使用首位；激活 tab 改为整条背景用 `color-mix` 按标签色 40% 染色并保留左侧竖条；color picker 打开期间用 `colorPickerOpen` 屏蔽全局 `pointerdown`，避免原生调色板关闭时误关右键菜单。`TerminalCanvas.vue` 提示候选上限 5→8，`commandHistoryStore.suggest` 增加可选 `sessionId`，排序为「当前 tab 最近执行过」>「最近 24 小时内」> 全局频次 > 时间；`docs/PROMPT_TEMPLATE.md` 同步相关说明。
- 约束与权衡：最近颜色只存浏览器 `localStorage`，不进 Pinia / SQLite，因此换浏览器或清站点数据会丢失；原生 color picker 是独立窗口，必须屏蔽其间的主菜单关闭逻辑；候选排序只影响展示，不改历史数据与入库次数；未改快捷键、未新增依赖。
- 验证：随今日提交一并验证；补记时前端构建受 63650d8 引入的 TS18048 阻塞，现已修复。需用户实机确认自定义颜色可选可持久化、激活 tab 染色与竖条并存、候选列表按当前 tab 优先排序。

## 2026-11-18 文件管理布局调整：去掉重复标题，路径输入框 + 右侧图标 + 三个点菜单

- 背景/动机：用户要求（接上一条「风格对齐会话管理」）：外层侧栏标题栏已显示「文件管理」，面板内不必再重复分区标题；文件管理下直接显示输入框，输入框右侧放返回上一级 / 刷新 / 三个点引导图标，底部按钮全部收进三个点菜单。
- 关键改动点：
  1. `frontend/src/components/SftpPanel.vue` 模板：删除 `.sp-head` 分区头（折叠箭头 + 全大写「文件管理」标题 + 工具按钮组）与 `listCollapsed` 状态、`sftp-body` / `sftp-section` 包裹层；顶部换成 `.sftp-toolbar`——左侧 `.sftp-path-input` 路径输入框（`v-model` + 回车提交 + Esc 回滚），右侧三枚 `.sp-tool` 图标按钮：上级目录（↑）、刷新（↻）、更多操作（三点圆点，inline `fill:currentColor` 覆盖共享 CSS 的 `fill:none`）。原 `.sftp-pathbar` 路径文字行删除（路径已由输入框承载）。
  2. 路径输入框逻辑：新增 `pathInput` / `pathDirty` / `commitPathInput` / `resetPathInput` / `onPathBlur`；提交时复用既有 `resolveCdPath` 解析（支持 `~`、相对路径、`..`、Windows 盘符 `D:`、Git Bash `/c` 形式），列目录失败则保持原目录并回滚输入框内容；与双击进入目录同一语义——只切面板视图，不改会话记住的终端 cwd；期间切 tab 的结果丢弃（sessionId 比对）。`currentPath` 变化时同步回填输入框，用户正在编辑的内容不被覆盖（`pathDirty` 标记）。
  3. 底部按钮行整体迁入「更多操作」下拉（Teleport 到 body，复用 `.sftp-ctx` / `.ctx-item` 样式，锚在按钮下沿右对齐并按视口回收坐标）：新建目录 / 上传文件… / 下载选中文件 / 重命名… / 删除 / 回到起始目录（原分区头里的 ⌂ 起始目录按钮一并收进菜单，功能不丢）。菜单项按 `selected` / `activeTab` / `loading` 置灰禁用（补 `.ctx-item:disabled` 样式）。全局 pointerdown / Esc 监听同时收起右键菜单与该菜单（点三个点按钮本身时交由 click 开关，避免「点一下关又开」）。
  4. `frontend/src/components/SidePanel.vue`：`panel-content--flush` 条件由 `panel.id === 'sessions'` 扩展为 `sessions || file-tree`，去掉文件管理面板顶部 8px 留白，让路径输入框紧贴「文件管理」标题栏。
- 约束与权衡：输入框只认回车提交（Esc / 失焦回滚），避免边输入边跳目录；路径跳转走面板自身的 `local_list` / `sftp_list`，不触发终端 cd，故终端当前目录不受面板手动导航影响；`.sp-item` 行样式、Nerd 类型图标、修改时间列、长名不换行横向滚动、右键菜单逻辑均未改动；未改 Rust / IPC / 快捷键 / 依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：面板顶部不再出现第二个「文件管理」标题，路径输入框紧随标题栏、右侧三枚图标位置对齐；输入绝对路径回车能跳转（相对路径 / `~` / 盘符均可），失败时输入框回滚且有错误提示；三个点菜单能正常展开/关闭，五个文件操作与「回到起始目录」均可用，未选中文件时相关项置灰。

## 2026-11-18 文件管理侧栏整体风格对齐会话管理

- 背景/动机：用户要求文件管理侧栏风格与会话管理（VSCode 树风格）一致，确认为整体对齐：复用共享样式、分区头 + 图标化工具按钮 + sp-item 列表行，保留全部功能。
- 关键改动点（仅 `frontend/src/components/SftpPanel.vue`）：
  - 新增 `<style scoped src="./side-panel-shared.css">` 复用会话管理 / 快速命令共用的 `.sp-head` / `.sp-caret` / `.sp-head-title` / `.sp-tools` / `.sp-tool` / `.sp-list` / `.sp-item` / `.sp-ico` / `.sp-empty` 等风格。
  - 模板：原 `.sftp-toolbar`（路径 + 三个文字按钮）改为可折叠 `.sp-head` 分区头（28px、SVG chevron 折叠箭头、全大写「文件管理」标题、hover 淡入的图标化上级/起始/刷新按钮，新增 `listCollapsed` 状态）；文件行改 `.sp-item sftp-row`（继承 26px 高、hover `--border`、选中蓝底 + 左 2px accent 条），图标类从 `.sftp-icon` 换成 `.sp-ico`；空态/加载态用 `.sp-empty`。
  - 当前路径改为分区头下一行弱底小字 `.sftp-pathbar`（无对应会话管理元素，风格贴近 `.sp-group-title`）。底部四个文字按钮改成 `.sp-tool` 图标化工具行（新建/上传/下载/重命名/删除），新增 `downloadSelectedFromBar` 复用既有 download；去掉列表的独立边框圆角框。
  - 样式：删掉旧 `.sftp-toolbar/.sftp-path/.sftp-icon/.sftp-hint/.sftp-empty` 等，`.sftp-panel` 不再 padding（贴齐侧栏），`.sftp-section` 铺满 + 头弱底/左内边距与 SessionPanel 同款，`.sftp-row` 仍 `width:max-content` 保证长名横向滚动；补 `:focus-within .sp-tools` 显形保证键盘可达。
- 约束与权衡：共享 CSS 用 scoped src 引入，类名不与 SessionPanel 互相泄漏；分区头工具按钮沿用 hover 淡入（与会话管理一致），底部文件操作按钮常驻可见（低频导航 vs 高频文件操作的区别）。未改任何 IPC / store / 右键菜单逻辑、未改快捷键（无需 `KEYMAP.md` 更新）/ 依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条，旧 class 名已全部清除。需用户实机确认：文件面板与会话管理视觉一致（分区头、折叠箭头、行高亮、图标按钮），上级/起始/刷新/新建/上传/下载/重命名/删除按钮仍可用，右键菜单与长文件名横向滚动不受影响。

## 2026-11-18 文件列表显示修改时间 + Nerd 文件类型图标（不换行横向滚动保留）

- 背景/动机：用户要求（合并 `PROMPT_TEMPLATE.md` 遗留第 5、7 项并扩展）：文件名不换行可横向滚动（已实现，本轮保留）、显示最后修改时间、按类型用 Nerd Font 图标区分（目录 / Python / C++ / 可执行程序等）。
- 关键改动点：
  1. `frontend/src/nerdIcons.ts`：新增文件类型图标体系——`fileGlyph(name, isDir, isSymlink)` 按目录 / 链接 / 特殊文件名（Dockerfile、Cargo.toml 等）/ 扩展名返回 Nerd 字形，`fileGlyphColor` 按类型给出辨识色。覆盖常见编程语言（py/cpp/c/rust/js/ts/java/go/php/lua/shell 等）、文档 / 图片 / 音视频 / 压缩包、平台可执行程序（exe→Windows、app→Apple、deb/rpm→Linux、bin/o/so→通用二进制）。所有 codepoint 用 Node 解析打包字体 cmap(format 12) 核验存在；语义取 Nerd Fonts v3 标准 devicons / Font Awesome 段（避开此前 nf-linux-* 的偏移坑）。
  2. `frontend/src/components/SftpPanel.vue`：`FileEntry` 补 `mtime?: number`（后端 `local_*`/`sftp_*` 早已下发 Unix 秒，无需改 Rust）；列表行图标从 emoji 换成 Nerd 字形 + 类型色，`title` 显示「目录 / 符号链接 / PY 文件」等文字标注；新增固定宽度的修改时间列 `formatMtime`（秒→本地 `YYYY-MM-DD HH:mm`）；图标加 `font-family: var(--nerd-font)`。
- 约束与权衡：图标颜色为写死的语义色（Python 蓝、C++ 蓝、Rust 橙等），浅色主题下个别深色值靠类型字形本身仍可辨；`.sftp-row` 用 `width:max-content` 保持长文件名横向滚动，新增两列后窄面板下文件名区更依赖横向滚动，属预期。未改后端、未改快捷键 / 依赖；纯前端展示增强。
- 验证：所有图标码位经 cmap 存在性核验，22 个关键类型码位映射到 22 个互异 glyph（Node 临时脚本解析 cmap format 12，已删除），确认无「多类型共用同一图标」；`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：目录 / Python / C++ / 可执行程序等显示不同且正确的 Nerd 图标与颜色（无豆腐块），修改时间正确按本地时区显示，长文件名仍不换行且可横向滚动看全名。

## 2026-11-18 标题栏字号收小一级

- 背景/动机：用户在上一条标题栏收窄后反馈字体偏大，希望稍小一些。
- 关键改动点（仅 `frontend/src/components/TitleBar.vue` 文字类字号，图标字号不动）：`.titlebar` 基础 `var(--ui-font-size)` → `calc(var(--ui-font-size) - 1px)`（下拉菜单项继承该字号一起收小）；`.tb-menu-btn` 由 `calc(var(--ui-font-size) + 1px)` 改为 `inherit`（不再比全局大 1px，跟随标题栏基础）；`.tb-shortcut` 由 `-1px` 改为 `calc(var(--ui-font-size) - 2px)`，保持比菜单文字再小一级的层级差。`.tb-layout-btn` 的 `20px` 是 ≡/◧/◨ 符号图标尺寸，非文字，未改。
- 约束与权衡：所有字号仍基于 `--ui-font-size` 相对计算，用户在设置里调界面字号时标题栏同比缩放；纯 CSS 调整，未改逻辑 / 快捷键 / 依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：菜单文字、下拉项、快捷键提示字号协调不拥挤，界面字号设置变化时标题栏同步缩放。

## 2026-11-18 标题栏高度收窄到约 4/5（40px → 32px）

- 背景/动机：用户要求（此前记在 `PROMPT_TEMPLATE.md` 遗留缺陷）：标题栏太宽，收窄到现有高度的 4/5 左右。
- 关键改动点：
  - `frontend/src/components/TitleBar.vue`：`.titlebar min-height` 40→32px；`.tb-menu-btn height` 30→24px；`.tb-dropdown top` 40→32px（下拉紧贴新标题栏底）；`.tb-layout-btn height/width` 40×36→32×30px；`.tb-win-btn height/width` 40×46→32×40px；`.tb-logo` 22→18px。
  - `frontend/src/components/CommandCenter.vue`：`.cc-box height` 26→22px（随标题栏等比收窄，保留上下各约 5px 余量）。
- 约束与权衡：`.titlebar` 高度由 min-height 与子元素最大高度共同决定，故把左右按钮高度一起改小，否则会被 40px 按钮撑回原高；命令中心下拉用 `getBoundingClientRect().bottom + 6` 动态定位、不依赖写死高度，无需改；窗口按钮 svg 15px、菜单按钮字号未动，保证可读性。纯 CSS 调整，未改逻辑 / 快捷键（无需 `KEYMAP.md` 更新）/ 依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：标题栏明显变窄，菜单胶囊 / 窗口按钮 / 搜索框比例协调不裁切，下拉菜单仍紧贴标题栏底部、命令中心展开位置正确，拖拽区域正常。

## 2026-11-18 文件列表文件名不换行、超长横向滚动

- 背景/动机：用户要求（此前记在 `PROMPT_TEMPLATE.md` 遗留缺陷）：文件管理文件名不要换行，改为横向滚动查看。此前长文件名会折成多行，行高被撑大、列表显乱。
- 根因：`.sftp-name` 用了 `overflow-wrap: anywhere` 允许折行，且 `.sftp-row` 是 block 级 flex 容器、宽度锁在列表可视宽内，`.sftp-list` 的 `overflow:auto` 没有横向内容可滚。
- 关键改动点（仅 `frontend/src/components/SftpPanel.vue` 的 scoped 样式）：`.sftp-name` 去掉 `overflow-wrap: anywhere` 与 `min-width: 0`，改 `white-space: nowrap`（flex item 不再被压缩到比内容窄）；`.sftp-row` 加 `width: max-content; min-width: 100%; box-sizing: border-box`——行宽取内容宽与容器宽的较大者，超长文件名把行撑宽从而让 `.sftp-list` 的横向滚动生效，短名字仍铺满行使选中/悬停高亮正常；`.sftp-list` 注释补充双向滚动意图。
- 约束与权衡：`box-sizing: border-box` 保证 `min-width:100%` 含 padding，避免短名字也误出横向滚动条；`.sftp-size` 维持 `flex-shrink:0; width:64px`，横向滚动时大小列跟随行右端。未改任何逻辑 / 依赖 / 快捷键；纯 CSS 行为调整。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：长文件名单行显示不折行，鼠标横向滚动可看全名，短文件名时无横向滚动条且选中/悬停高亮铺满整行。

## 2026-11-17 文件管理支持「进入路径」与右键目录「在新标签打开」

- 背景/动机：用户要求（此前记在 `PROMPT_TEMPLATE.md` 遗留缺陷）：文件管理支持命令行 cd 进入某个文件夹、支持新 tab cd 进入某个文件夹。确认交互为：右键目录项「进入路径」在**主窗体终端真实执行 cd 到该目录的绝对路径**（不弹窗）；右键目录项「在新标签打开」新开同会话 tab 并以该目录为起始目录。
- 关键改动点：
  1. `frontend/src/components/SftpPanel.vue`：右键菜单新增「进入路径」（仅目录项）与「在新标签打开」（仅目录项）。「进入路径」按 shell 语法拼 `cd <绝对路径>`（CMD 用 `cd /d "..."` 且路径转反斜杠，PowerShell / Git Bash / WSL / SSH 用 `cd '...'`），经 `write_session` 一次性写入 `{sessionId, text: cmd+\r}` 让 shell 真实执行；路径含所用引号或换行时拒绝注入防命令注入；注入后 `applyPath` 校验并更新面板（列目录成功才切）。同步改 `create_ssh_session` 注入的 cd 不进命令历史（未经 TerminalCanvas 的 lineBuf），这是真实终端命令的既有语义边界。
  2. 「在新标签打开」：本地沿用当前 tab 的 shell/hostId，SSH 复用当前 `ssh` 连接配置（host/凭证/密钥），目标目录作为 `cwd` 传给 `pane.openTerminalForHost`，新 tab 落到当前活动 pane 并激活。
  3. SSH 远端起始目录需后端支持：`create_ssh_session` 新增 `cwd: Option<String>` 参数（含长度护栏），`SshConnectParams` 加 `cwd` 字段；`src/session/ssh.rs` 在 `request_shell` 成功后延时 120ms 发 `cd '<dir>'\r` 到远端 shell（单引号包裹、拒绝含单引号/换行的路径防注入，失败仅告警不影响会话）。`TerminalCanvas.vue` 的 `create_ssh_session` invoke 带上 `cwd: props.cwd ?? null`（普通 SSH tab 为 null，用登录默认目录）。
- 约束与权衡：本地 `cwd` 用面板的 `/` 风格路径，Win32 Rust 与远端 POSIX shell 均接受；SSH 的 cd 走远端 shell 而非 SFTP，命令会出现在终端回显里（用户期望的「cd 进入」语义），不记入命令历史。SSH 连接是异步的，带 cwd 的新 tab 面板起始目录直接用 tab.cwd，不依赖尚未就绪的 `sftp_cwd`。cd 延时 120ms 是给 shell 初始化的经验值；单引号内含 `'` 的目录放弃 cd（极罕见），最坏落在登录默认目录，不影响连接。未改快捷键（无需 `KEYMAP.md` 更新）、未新增依赖。
- 验证：`cargo check --no-default-features` 0 警告；`cargo test --no-default-features` 54 passed / 1 ignored；独立 target 下 `cargo clippy -- -D warnings` 0 error / 0 warning；`npm --prefix ./frontend run build` 通过（vue-tsc 0 error）；IDE 诊断 0 条。需用户实机确认：右键目录「进入路径」后主窗体终端真实执行 cd（终端 prompt 切到目标目录、文件面板跟随）、CMD/PowerShell/Git Bash/SSH 各 shell 引号正确；右键目录「在新标签打开」本地新 tab 落在目标目录、SSH 新 tab 复用原连接并在远端 cd 到目标目录（终端可见 cd 回显）；普通 SSH tab 不受影响。

## 2026-11-17 修复候选列表向上弹出时删条目后底角漂移

- 背景/动机：用户反馈命令历史候选列表在光标**下方**弹出时正常，在光标**上方**（底部空间不足翻转上来）弹出时按 Del 删除一条后，弹窗右上角位置不变、底边随高度变矮而上移，观感错误——上方弹出应锚定底边（左下/右下角不动），让顶边随高度移动。此前记在 `PROMPT_TEMPLATE.md` 遗留缺陷里。
- 根因：`updateHintPos()` 无论向上/向下都只算 `top` 一种锚点（向上时 `top = max(0, cursorY - boxH - 2)`），且 `removeSuggest()` 删除后不重定位；于是向上弹出时 `top` 停在旧值、DOM 高度变矮后底边上移。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：`sugPos` 增加 `bottom` / `above` 字段；`updateHintPos()` 判断 `above` 后——向上弹出改用 `bottom = rect.height - cursorY + 2` 锚定底边（与条数无关），向下弹出仍用 `top` 锚定顶边；新增 `sugStyle` computed 按 `above` 只绑定 `bottom` 或 `top` 其一（并给另一边设 `auto`，避免 CSS top+bottom 同时存在把 auto 高度拉伸满容器）；模板 `:style` 改用 `sugStyle`。这样删除条目后无需 JS 重定位，CSS 自然保持底角不动、顶边随条数移动。
- 约束与权衡：`.term-body` 是 `position: relative` 且 canvas 铺满，故 `bottom` 用容器高度反推光标位置成立；仅上方弹出改用底锚，下方弹出行为不变。`boxH` 估算（行高×条数+24）仍只用于判断向上/向下的触发方向，不再参与定位值；未改候选计算 / 删除逻辑 / 键位 / Rust、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条。需用户实机确认：底部空间不足使候选弹到光标上方时，按 Del 删除条目后弹窗底边不动、顶边下移；光标下方弹出时删除仍锚定顶边不变；向上弹出时候选增多会顶边上移但不越过容器顶部。

## 2026-11-17 修复 Ctrl+Tab / Ctrl+Shift+Tab 分屏下无法跨 pane 切换

- 背景/动机：用户反馈分屏时 `Ctrl+Shift+Tab`（及 `Ctrl+Tab`）只在当前 pane 的 tab 里回绕，到头就停，无法切到相邻 pane 的 tab（此前记在 `PROMPT_TEMPLATE.md` 遗留缺陷里）。
- 根因：`paneStore.nextTab/prevTab` 只用 `findLeaf(root, activePaneId)` 取当前 leaf，在它自己的 `tabs` 内 `(idx±1) % len` 循环，从不触及其它 leaf；项目也没有任何键盘切 pane 的 action。
- 关键改动点（`frontend/src/stores/paneStore.ts`）：新增导出纯函数 `collectLeaves(node)` 按 DFS（children[0] 左/上、children[1] 右/下，与 PaneView 渲染一致）收集所有 leaf；`nextTab/prevTab` 统一走新的 `stepTab(delta)`——把所有 pane 的 tab 按视觉顺序展平成全局序列，按 `activePaneId + activeTabId` 定位当前 tab 后前进/后退一位并 `activateTab`（该 action 会把目标 pane 设为活动 pane、同步侧栏高亮），全局末尾/开头循环相连；找不到锚点时 next 落首项、prev 落末项；全局仅一个 tab 时不动作。`docs/KEYMAP.md` 补注「标签切换为全局跨分屏」语义。
- 约束与权衡：用 tab 展平序列而非「每个 pane 仅当前 tab」的方案，连续按 `Ctrl+Tab` 能依次走到所有 pane 的所有 tab，最贴合「跨分屏切换 tab」直觉；定位用 `activeTabId` 而非 `sessionId`（broadcast tab 无 sessionId），避免漏锚。未改键位组合（无 `KEYMAP.md` 键位表变更，仅补语义说明）、未改 Rust、未新增依赖、未加前端测试框架。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error），IDE 诊断 0 条；临时 Node 脚本模拟两 pane（A1-A3 / B1-B2）验证 DFS 顺序与循环：A3→B1→B2→A1→A2、反向 A2→A1→B2，均正确（脚本已删除）。需用户实机确认：分屏下 Ctrl+Tab / Ctrl+Shift+Tab 可从当前 pane 末尾跨到相邻 pane、全局循环正确、活动 pane 高亮与侧栏选中跟随。

## 2026-11-17 系统右键菜单改为完整菜单（补回第三方 shell 扩展项）

- 背景/动机：用户反馈弹菜单里没有资源管理器里常见的「通过 CodeBuddy CN 打开」「添加到压缩文件」「发送到」「打开方式」等第三方项，要求「与在文件上右键完全一样」。
- 根因：写最小程序 dump 两种 COM 获取路径的菜单项对比确认——旧的 `SHGetDesktopFolder + GetUIObjectOf` 只返回文件系统基础谓词（打开 / 剪切 / 复制 / 删除 / 属性等），完全不含 `HKCU\Software\Classes\*\shell` 下注册的第三方静态谓词（CodeBuddy / TRAE / Notepad Next / 7-Zip 等）；而 `SHCreateItemFromParsingName + IShellItem::BindToHandler(BHID_SFUIObject)` 能拿到与资源管理器一致的完整菜单（实测含「通过 CodeBuddy CN 打开」「添加到压缩文件」「其他压缩命令」「共享」「打开方式」「还原以前的版本」「发送到」等全部项）。
- 关键改动点（`src/shell_integration.rs`）：`show_system_context_menu` 用 `SHCreateItemFromParsingName` 解析路径成 `IShellItem`，再 `BindToHandler(BHID_SFUIObject)` 取 `IContextMenu`，替换原来的 `SHParseDisplayName` + `SHGetDesktopFolder` + `GetUIObjectOf`；`QueryContextMenu` flags 由 `CMF_EXPLORE` 改为 `CMF_EXPLORE | CMF_CANRENAME` 补回「重命名」；`MenuGuard` 不再管 PIDL（`IShellItem` 是 COM RAII 对象自动释放），移除 `CoTaskMemFree` / `SHParseDisplayName` / `SHGetDesktopFolder` 相关 import。路径规范化（`normalize_shell_path`）保留在前。
- 约束与权衡：`IShellItem::BindToHandler` 仍属传统 `IContextMenu` 体系，拿到的是资源管理器「显示更多选项」那套完整传统菜单；Win11 新式简洁菜单是 Explorer 内部实现、无公开 API 从外部弹出，本次不涉及。仍是同步阻塞调用与 STA 线程要求，未变。未改前端、未改依赖、未改快捷键。
- 验证：`cargo check --no-default-features` 0 警告；`cargo test --no-default-features` 54 passed / 1 ignored；独立 target 下 `cargo clippy -- -D warnings` 0 error / 0 warning；最小程序实测两种 API 的菜单项（方式 A 无第三方项、方式 B 全都有）坐实根因与修复。需用户实机确认：文件 / 目录的系统右键菜单现在包含「通过 CodeBuddy CN 打开」「添加到压缩文件」「发送到」「重命名」等项，且与资源管理器里该项右键的菜单一致、点击能正常执行。

## 2026-11-17 修复系统右键菜单坐标浮点导致 Tauri 参数校验失败

- 背景/动机：用户实机反馈点「系统右键菜单」报 `invalid args 'x' ... invalid type: floating point 406.2, expected i32`。改动子菜单样式后弹出坐标取自 `getBoundingClientRect().right/top`，这两个值是浮点数，而 Rust 命令 `show_system_context_menu(path, x: i32, y: i32)` 要求整数，Tauri 严格反序列化时直接拒绝。
- 关键改动点（仅 `frontend/src/components/SftpPanel.vue`）：在 `showSystemMenu` 入口把 rawX/rawY 用 `Math.round` 取整后再 invoke，一处覆盖 hover 延时与点击两个调用点。
- 约束与权衡：取整误差最多 0.5 CSS 像素，对菜单弹出位置无感知影响。未改 Rust、未改依赖、未改快捷键。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error）。需用户实机确认：悬停 / 点击「系统右键菜单」不再报参数错误，原生菜单正常贴着菜单项右侧弹出。

## 2026-11-17 系统右键菜单改为子菜单样式（右箭头 + 悬停右侧展开）

- 背景/动机：用户希望文件面板里的「系统右键菜单」项看起来像系统菜单的二级菜单——带右箭头，悬停时在侧边展开原生菜单，而不是点一下就地弹出。
- 关键改动点（仅 `frontend/src/components/SftpPanel.vue`）：菜单项文本后加 `.ctx-arrow`（›）并用 flex 右对齐，`.open` 态高亮；交互改为 `@mouseenter/@focus` 延时 200ms 展开、`@mouseleave/@blur` 取消延时、`@click` 立即展开（键盘可达）；弹出坐标从「右键位置」改为菜单项 DOM 的 `getBoundingClientRect().right/top`（右边缘对齐，系统菜单向右展开形成父子层级）；新增 `systemMenuOpen` 防重入（原生菜单是系统级模态，IPC 返回前不可重复弹）、`systemMenuTimer` 延时句柄；系统菜单关闭后 `.finally` 复位标志并收起整层菜单，避免删除操作后菜单指向已失效条目。timer 在 `closeCtxMenu` 与 `onBeforeUnmount` 中清理。
- 约束与权衡：保留点击展开作为无鼠标 / 键盘入口，与悬停共用同一防重入；200ms 延时对齐 Windows 二级菜单手感、避免快速划过误弹。原生菜单坐标仍由 Rust 内部做 CSS→物理→屏幕换算，前端只传菜单项右边缘的 CSS 坐标。未改 Rust、未改依赖、未改快捷键。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error）；需用户实机确认：本地会话右键后「系统右键菜单」项显示右箭头，悬停约 0.2 秒后原生菜单贴着该项右侧弹出、高亮保持，点击该项也可立即弹出，原生菜单关闭后整层菜单收起且列表已刷新；快速划过不误弹。

## 2026-11-17 修复系统右键菜单在 Git Bash 会话报 0x80070057（路径正斜杠）

- 背景/动机：用户实机反馈 Git Bash 会话下点「系统右键菜单…」报「解析路径失败: 参数错误 (0x80070057)」。写最小程序直接调用 `SHParseDisplayName` 对比确认：`C:\Users\...` 成功，而 `C:/Users/...`（正斜杠）与 `/c/Users/...`（MSYS2 盘符）都返回相同错误码。
- 根因：文件面板所有路径经 `normPath` 统一成正斜杠 `/`，`std::path::Path::exists()` 接受该形态所以前置校验通过，但 Shell 的 `SHParseDisplayName` 要求 Win32 反斜杠绝对路径；Git Bash 的 `cd` 参数又可能留下 MSYS2 `/c/...` 形态。上一次实现直接把面板路径原样交给 Shell，故在 Git Bash（以及任何传正斜杠的本地会话）下必现 E_INVALIDARG。
- 关键改动点（`src/shell_integration.rs`）：新增纯函数 `normalize_shell_path`，把 `/` 统一转 `\`，并把 `/c`、`/c/...` 的 MSYS2 盘符映射为 `C:\` / `C:\...`；`show_system_context_menu` 先用它规范化再做存在性校验与 `SHParseDisplayName`；错误提示带上「原始路径 → Shell 路径」便于后续定位；新增 4 个单测覆盖正斜杠 / MSYS2 / 盘符根 / 幂等 / UNC 误判。
- 约束与权衡：规范化只作用于传给 Shell 的副本，不改面板 `currentPath` 与终端路径语义。UNC 形态 `//server/share` 会转成 `\\server\share`（正确）；`/mnt/c/...`（WSL 挂载）不含盘符形态，按普通路径转换——WSL 会话本就不该走本机 Shell 菜单，前端未在 WSL 下特殊隐藏，属已知边界，本次不扩大范围。未改前端、未改依赖、未改快捷键。
- 验证：`cargo check --no-default-features` 0 警告；`cargo test --no-default-features` 54 passed / 1 ignored（含 4 个新用例）；独立 target 下 `cargo clippy -- -D warnings` 0 error / 0 warning；最小程序实测三种路径形态确认正斜杠与 MSYS2 均返回 0x80070057、反斜杠成功。需用户实机确认：Git Bash 会话（含 `cd /c/...` 后）右键文件 / 空白处点「系统右键菜单…」能正常弹出原生菜单。

## 2026-11-17 文件面板支持右键菜单与 Windows 系统原生右键菜单

- 背景/动机：文件管理面板此前只能靠底部按钮操作，用户希望在文件列表上直接右键唤起常用操作，并能在需要「打开方式 / 属性 / 压缩」等资源管理器原生能力时，从菜单里一键弹出系统右键菜单。系统菜单选项只在 Windows 本地会话出现，SSH 远端路径不适用。
- 关键改动点：

  1. 新增仅 Windows 编译的依赖 `windows = "0.62.2"`（`Cargo.toml` 的 `[target.'cfg(windows)'.dependencies]`，复用 Tauri 已带入的同版本，Cargo.lock 只在根包依赖表加一行，不引入新包版本；`cargo tree --target x86_64-unknown-linux-gnu` 下 0 个 windows 0.62，保证其它平台可编译）。
  2. `src/shell_integration.rs` 新增 `show_system_context_menu`（`main.rs` 注册）：CSS 坐标按窗口缩放换算为屏幕坐标，`SHParseDisplayName` → `SHGetDesktopFolder` → `GetUIObjectOf::<IContextMenu>` → `CreatePopupMenu` + `QueryContextMenu` → `TrackPopupMenu(TPM_RETURNCMD)` → `InvokeCommand`，用 RAII guard 保证所有返回路径都 `CoUninitialize` / `DestroyMenu` / `CoTaskMemFree`。非 Windows 编译走 `#[cfg(not(windows))]` 分支返回错误。
  3. `frontend/src/components/SftpPanel.vue`：列表行与空白处分别右键打开 Teleport 到 body 的菜单（边界回收 + 点外部 / Esc / 切 tab 关闭）；文件项含进入 / 下载、复制本地路径、重命名、删除、新建目录、上传、刷新；本地文件项与空白处在 `isWindowsHost`（`navigator.platform` 含 win）时多一项「系统右键菜单…」，调用上面的命令并在执行后刷新列表（原生菜单里的删除 / 重命名不经过面板，不刷新会导致界面与磁盘不一致）。
- 约束与权衡：系统菜单只服务本地会话——远端路径传 `SHParseDisplayName` 会被当成 shell 项解析，语义错误，故前端对 SSH 会话不渲染该项、后端仍以路径存在性二次校验。弹菜单是同步阻塞调用，Tauri 命令线程会一直等到用户选择，期间前端只关掉自己的菜单、不禁用列表（用户仍可操作，但系统菜单模态会拦截大多数输入）。`navigator.platform` 仅用于隐藏无效入口，真正的平台与路径守卫在 Rust 侧。未改快捷键（无需更新 `KEYMAP.md`）、未改配置项、未新增前端依赖。
- 验证：`cargo check --no-default-features` 0 警告；`cargo test --no-default-features` 53 passed / 1 ignored；`cargo clippy -- -D warnings`（因 build 脚本写 `libresource.a` 被其它进程占用，改在独立 `CARGO_TARGET_DIR` 下运行）0 error / 0 warning；`cargo tree` 两平台对比确认 windows crate 仅 Windows 编译；`npm --prefix ./frontend run build` 通过（vue-tsc 0 error）；IDE 诊断 0 条。需用户实机确认：Windows 本地会话下右键文件 / 空白处出现菜单，点「系统右键菜单…」弹出资源管理器原生菜单，选「打开」/「属性」等生效且列表随后刷新；SSH 会话下无该入口；切 tab / Esc / 点外部菜单正常收起。

## 2026-11-13 修正命令历史候选列表毛玻璃不可见（底色遮住模糊结果）

- 背景/动机：用户反馈上一轮加的毛玻璃「看不出来模糊效果」。根因是 `backdrop-filter` 只过滤元素**背后**的内容，元素自身的 `background` 绘制在模糊结果之上；初版用了 90% 不透明底色，只剩约 10% 的模糊结果能透出，肉眼几乎分辨不出。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue` 的 `.term-suggest`）：把毛玻璃声明拆到 `@supports (backdrop-filter: blur(1px)) or (-webkit-backdrop-filter: blur(1px))` 分支——支持时底色降为 `color-mix(in srgb, var(--bg-elevated) 70%, transparent)`、模糊半径由 `blur(12px)` 加大到 `blur(18px)`（同时写 `-webkit-` 前缀）；基础规则保留 `92%` 较实底色，作为环境不支持 `backdrop-filter` 时的兜底，保证候选项仍可读。
- 约束与权衡：底色太实会盖住模糊、太透又会让下方终端字符干扰选项；`70% + blur(18px)` 把 13px 等宽字符糊成均匀色块，兼顾玻璃质感与 `var(--fg)` 文字对比度。`@supports` 只判属性是否支持，不判运行时是否真的能采样 canvas 合成层；若 WebView2 对 canvas 不采样，表现会偏透，届时需换成不依赖 `backdrop-filter` 的实底 + 渐变高光方案。终端该区域正好是纯色背景时，模糊纯色本来就难辨认。未改主题变量、未改候选计算与键位、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 error、vite 构建成功），构建产物 CSS 中确认 `@supports` 分支生成了 `70%` 底色与 `blur(18px)`；IDE 诊断 0 条；未触碰 Rust，无需 cargo 验证。需用户实机确认：在有终端输出文字的位置弹出候选列表能看到背景被模糊、候选项文字清晰不被干扰；若是 `tauri build` 打包出的 exe，必须重新打包才会加载新 CSS，`tauri dev` 则热更新直接生效。

## 2026-11-13 命令历史候选列表改为毛玻璃并提升可读性

- 背景/动机：用户反馈候选列表「透过的颜色太透了，看不太出选项了」，要求增加毛玻璃效果。原 `.term-suggest` 是 `color-mix(in srgb, var(--bg-elevated) 78%, transparent)`，注释明确写着「半透明（不模糊）」，下方终端输出字符清晰透出并与候选项文字叠加；项目里其它下拉（命令中心 `.cc-pop`、标题栏 `.tb-dropdown`）用的是不透明 `--bg-elevated`，不存在该问题，故不动。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：`.term-suggest` 底色由 78% 提到 90%，新增 `backdrop-filter: blur(12px)` 与 `-webkit-backdrop-filter: blur(12px)`，注释改为解释「下方输出先被模糊、再叠较实底色」的意图；模板、候选计算、键位逻辑均未改。
- 约束与权衡：`blur(12px)` 与侧栏 / 活动栏 / 标题栏已有的毛玻璃规格保持一致；继续引用 `var(--bg-elevated)`，深浅主题自动跟随。初版的 90% 底色随后被置顶条目修正（遮住了模糊结果），本条作为该迭代的意图记录保留。未改 Rust、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 error），构建产物中确认 `color-mix(... 90%, transparent)` 与 `backdrop-filter:blur(12px)`；IDE 诊断 0 条。需用户实机确认：候选项不再被下方终端字符干扰（该目标由后续迭代最终达成）。

## 2026-11-13 标题栏命令中心搜索框宽度改为按屏宽百分比

- 背景/动机：用户反馈顶部搜索框的固定 `max-width: 420px` 在高分辨率显示器上显得过窄、不好看，希望按百分比取约 1/3 ~ 2/5 屏宽，并以「不挤占两侧控件、各留一定余量」为标准。
- 关键改动点（仅 `frontend/src/components/CommandCenter.vue`）：`.cc-box` 的 `max-width: 420px` 改为 `38vw`，保留 `width: 100%`，使实际宽度为 `min(38vw, .tb-center 可用宽度)`；`.tb-center` 的 `padding: 0 12px` 改为 `clamp(12px, 1.2vw, 28px)`，两侧余量随窗口宽度平滑放大。`TitleBar.vue` 中 `.tb-left` / `.tb-right` 仍为 `flex: none`，窄窗口下中间区域自动收缩；`@media (max-width: 600px)` 隐藏搜索框的规则未动。
- 约束与权衡：选 `vw` 而非 `%`，让宽度以视口（屏幕）为基准，而不是以扣除两侧控件后的剩余空间为基准；高 DPI / 系统缩放下 `vw` 基于 CSS 逻辑视口，可随缩放等比放大。未设固定像素上限，超宽屏下搜索框会持续变宽；下拉 `.cc-pop` 宽度由 `updatePop()` 跟随胶囊实际宽度，未额外限制。静置提示文案的 `fitTipText()` 与 `ResizeObserver` 本就按实际宽度重算，无需改动。未改 Rust、未改快捷键、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 error），构建产物中确认 `max-width:38vw` 且旧 `420px` 已消失；IDE 诊断 0 条。需用户实机确认：1400 默认窗口与高分辨率 / 最大化下搜索框约为屏宽 38%、左右菜单与窗口按钮位置不受影响；最小窗口 800px 下搜索框自动收窄且不与两侧重叠；点击后下拉宽度与位置跟随正确。

## 2026-11-13 tab 标签支持独立颜色（右键色板 + hover 预览）

- 背景/动机：用户希望在 tab 标签上右键能给单个标签设置独立颜色，允许二级菜单，也接受更好的交互方式。现有 tab 只有按主机品牌色着色的图标，无法按标签区分；项目里没有通用二级菜单组件。
- 关键改动点：
  1. `frontend/src/theme.ts`：抽出 `ACCENT_SWATCHES`（9 色 Catppuccin 强调色 + 中文名）与 `ACCENT_HEXES`，作为连接图标色与 tab 标签色的单一数据源；`frontend/src/components/NewHostDialog.vue` 改为引用该常量、删除本地重复的 hex 数组，默认随机色行为不变。
  2. `frontend/src/stores/paneStore.ts`：`TermTab` 增 `tagColor?: string`（hex），新增 `setTabColor(tabId, hex|null)` 遍历整棵树就地 mutate（null 时 delete 恢复默认）；`duplicateTab` 显式带上 `tagColor`，复制标签页不丢色。
  3. `frontend/src/components/PaneView.vue`：右键菜单内**直接平铺**色板（不做二级子菜单，少一次悬停与点击）+「清除颜色」，当前色用外圈标记；hover / 键盘聚焦色块即在目标 tab 上实时预览，离开或关闭菜单自动还原，点击才写入 store。颜色经 `--tab-tag-color` 同时体现在 tab 左侧竖条（伪元素，不与选中态顶部 box-shadow 冲突）、选中态顶部 2px 条与图标色；未设色时回退到主题 accent / 主机品牌色。色块用原生 `<button>` 并带 `title` 与 `aria-label`。菜单变高后新增渲染后按视口边界回收坐标，避免靠近屏幕右下角被裁掉。
- 约束与权衡：选一级平铺而非二级子菜单——项目没有子菜单范例，新写 hover 延时、左右翻转与 contains 判定会明显放大范围，而「菜单内直接放控件」已有 TerminalCanvas 右键菜单先例。颜色只存内存 pane 树：tab 本身不持久化、重启后重新创建，落盘需要重建整棵 tab 树，超出本次范围；分屏 / 拖动复用同一 tab 对象，颜色天然跟随。仅提供 9 个预设色，未引入原生取色器（与 Teleport 菜单的失焦 / pointerdown 捕获交互不稳定）。未新增依赖、未改 Rust、未改快捷键与设置项。
- 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 0 error、vite 构建成功）；IDE 诊断 0 条；未触碰 Rust 文件，无需 cargo 验证。实机需用户确认：右键 tab 后色板出现、hover 时目标 tab 实时变色、点击后色条 / 顶条 / 图标三者同步、清除后恢复默认、分屏与拖动后颜色保留、复制标签页沿用颜色、靠近屏幕右下角时菜单不被裁掉、Esc 与点击外部关闭菜单后预览不残留。

## 2026-11-13 cd 增加可选的 ble 风格模糊跳转（默认关闭）

- 背景/动机：用户希望 `cd` 支持模糊匹配：当前目录存在 `dev_action` 时输入 `cd action` 回车即可进入，匹配规则对齐项目内置 ble.sh 的 ambiguous 补全；功能要能在设置里开关且默认关闭，关闭时保持终端原生 cd 语义。
- 关键改动点：
  1. 新增配置 `cdFuzzyMatch`（默认 false）：`src/config.rs` 的 `AppConfig` / `Default` / `to_commented_yaml()`（注释 + 占位符 + 模板单测断言）、`frontend/src/stores/configStore.ts` 的类型与默认值、`frontend/src/components/SettingsPage.vue` 的开关行与说明。
  2. `src/local_fs.rs` 新增纯函数 `pick_fuzzy_dir` 与 IPC `fuzzy_cd_pick`：按 ble.sh `lib/core-complete.sh` L4399-4411 的逐级 fallback（前缀 → 子串 `:m:` → 首字符锚定子序列 `:a:` → 纯子序列 `:A:`）打分，同级取命中位置更靠前、字符更集中者，两个同等匹配不猜；过滤含 shell 元字符与隐藏目录，避免写回 PTY 时被解释成命令。`src/main.rs` 注册命令，新增 4 个单测覆盖各级规则、大小写、并列与安全过滤。
  3. `frontend/src/components/TerminalCanvas.vue`：Enter 提交时，只在「画面命令与按键缓冲完全一致、非 alt-screen、视口在底部」时解析单条 cd / chdir / Set-Location / sl 命令的单段相对目录名，按当前会话目录列子目录（本地 `local_list`、SSH `sftp_list`）交给 Rust 匹配；命中后一次 `write_session` 写入「0x7f 退格 × 参数长度 + 真实目录名 + \r」，并补发真实目录的 `SESSION_CWD_EVENT` 让文件面板跟随。解析失败或超时（300ms）按原样发回车，绝不吞键。基准目录由 `session_cwd`（CMD/PowerShell 进程真实 cwd）、`getSessionCwd`（文件面板跟随）与本组件按提交过的 cd 命令推算三级兜底。
- 约束与权衡：终端跑的是真实 shell，应用层没有内置 cd；改写只发生在回车提交时，写回的是目录名（由 shell 在它自己的当前目录解析），基准目录偶尔失准最坏是 cd 失败，不会误进入别的目录。不处理绝对路径 / 上级目录 / 复合命令 / `cd -` / 含空格需按 shell 转义的名字 / 多个同等匹配；默认关闭时零 IPC、零行为变化。命令历史仍记用户原始输入。未新增依赖、未改快捷键、未改动 ble.sh 资源。
- 验证：`cargo check --no-default-features`、`cargo clippy -- -D warnings`（0 warning）、`cargo test --no-default-features`（53 passed / 1 ignored，含 4 个新用例）、`npm --prefix ./frontend run build`（vue-tsc 0 error）均通过；IDE 诊断 0 条。实机需用户确认：设置页开启「cd 模糊跳转」后，在含 `dev_action` 的目录输入 `cd action` 回车能进入、屏幕显示被改写成 `cd dev_action`、文件面板跟随到新目录；关闭开关后 `cd action` 保持 shell 原生报错；CMD / PowerShell / Git Bash / SSH 下退格改写均正常、连按回车不丢键。

## 2026-11-13 从本地环境列表移除「管理员 CMD」预设

- 背景/动机：用户反馈侧栏「本地环境」分组里的「命令提示符（管理员CMD）」不太好用、无法正常启动，希望先从列表中移除，后续再考虑是否重新添加。
- 关键改动点（仅 `src/session/local.rs`）：`detect_local_shells()` 的 candidates 数组移除 `("admincmd", "命令提示符（管理员CMD）")` 一项；`detect_local_shells_deep()` 本就不生成 admincmd，故侧栏列表不再出现该项。`ShellKind::AdminCmd` 枚举、`parse`/`encoding` 映射、`shell_available` 的 admincmd 分支、gsudo 提权启动逻辑（`create_session` 的 exec_override）全部保留，作为「后续重新启用」的能力储备，未删除。
- 约束与权衡：仅移除列表项的生成（启动 / 解析能力保留），符合用户「先移除、后续再考虑」的意图；前端 `LOCAL_SHELL_NAMES` 与默认 shell 选项本就无 admincmd，侧栏列表完全来自后端 session-list，故前端无需改动。`mod.rs` 的 `local_shell_order`（admincmd 归 CMD 类）与既有单测（直接 seed admincmd 验证排序）保留，不影响；内存 seed 是启动期纯内存数据，需重启应用后重新推送 `session-list` 才生效。未新增依赖。
- 验证：`cargo check --no-default-features` 通过（仅删一行候选，编译安全；AdminCmd 仍被 parse/encoding/启动分支等多处使用，无 dead_code）。实机请确认：重启 `tauri dev` 后侧栏「本地环境」分组不再有「命令提示符（管理员CMD）」，其余 CMD/PowerShell/Git Bash/WSL 正常；历史已打开的管理员 CMD 会话不受影响（启动逻辑保留）。

## 2026-11-13 规约文档归位：总纲留 .agent，其余移入 docs/

- 背景/动机：用户认为规约类文档统一放到 `docs/` 比散在根目录或 `.agent/` 更标准；经确认采用折中方案——AI 协作工作流总纲 `.agent/conventions.md` 因与 agent 强相关留在 `.agent/`，其余项目级规约 / 参考文档（CODING_STANDARD、TS_CODING_STANDARD、KEYMAP、PROMPT_TEMPLATE、AICHANGELOG）移入 `docs/`。
- 关键改动点（纯文档结构调整，无代码改动）：
  1. `git mv` 将根目录 5 个文件移入 `docs/`（保留 git 历史）：`CODING_STANDARD.md`、`TS_CODING_STANDARD.md`、`KEYMAP.md`、`PROMPT_TEMPLATE.md`、`AICHANGELOG.md`。
  2. `.agent/conventions.md` 索引表与正文各处路径更新为 `../docs/...` 前缀（§1 索引、§3/§4/§5/§6 中对 KEYMAP/AICHANGELOG/CODING_STANDARD 的引用）。
  3. `docs/CODING_STANDARD.md` 总则 §0 第 14 条对 `.agent/conventions.md` 的引用改为 `../.agent/conventions.md`（跨目录相对路径）。
- 约束与权衡：未移动代码、未改功能、未新增依赖；快捷键权威仍为 `docs/KEYMAP.md`、变更记录仍在 `docs/AICHANGELOG.md`（后续追加请写到该路径）；`docs/` 内同目录文件互引保持原名（如 `KEYMAP.md`），无需前缀；`docs/AICHANGELOG.md` 中历史条目（"整理开发协作规约到 .agent/conventions.md"）描述当时"不移动"的意图已被本次调整覆盖，作为历史保留不改动。
- 验证：纯文档移动与引用修正，`git status` 确认 5 个文件为 renamed、总纲与各 md 内路径自洽；无编译产物变化。

## 2026-11-13 整理开发协作规约到 .agent/conventions.md

- 背景/动机：项目规约此前散落在 `CODING_STANDARD.md`、`TS_CODING_STANDARD.md`、`KEYMAP.md`、`PROMPT_TEMPLATE.md` 及多次对话形成的实践里，缺少一份面向 AI 协作的「总纲」；且此前改快捷键（如 `Alt+L` 占用、`Ctrl+加/减/0` 全局化）存在与现有键位冲突的隐患，用户要求建立「改快捷键与现有冲突需二次确认」的硬规则。
- 关键改动点：
  1. 新建 `.agent/conventions.md` 作为协作规约总纲：汇总 Git 工作流（dev 分支、自动提交推送 origin/dev）、交付验证门槛、AICHANGELOG 约定、文档同步、通用 AI 纪律，并**索引**既有根目录规约文件（不移动、不重复其内容）。
  2. 第 6 节「快捷键规约」正式写入 **【强制】冲突二次确认**：任何快捷键（可配置或硬编）新增/修改/删除前，须核对 `KEYMAP.md` 与 shell 默认键位，若与现有应用快捷键或 shell 仍在用的默认键位冲突，必须先用 `ask_followup_question` 与用户二次确认。
  3. `CODING_STANDARD.md` 总则 §0 补第 14 条（轻量引用 `.agent/conventions.md` 第 6 节），使该硬规则在母规约层面闭环。
- 约束与权衡：优先采用「总纲 + 索引」而非移动既有规约文件，避免破坏模板/CI/子代理对根目录文件的引用；`.agent/conventions.md` 与母规约冲突时以母规约为准。未改代码、未改功能、未新增依赖。
- 验证：纯文档改动，无编译产物变化；`git status` 确认 `.agent/conventions.md` 可被跟踪。实机无需验证（仅文档）。

## 2026-11-13 撤销 Alt+L 全局切换行号，回归提示选择语义

- 背景/动机：用户指出 `Alt+L` 此前被全局硬编为「切换行号」，抢占了终端历史提示与命令中心里 `Alt+L` 本应有的「提示选择」语义（终端 = 采用当前候选、命令中心 = 执行选中项），体验不好，希望 `Alt+L` 回归为提示选择快捷键。
- 关键改动点：
  1. `App.vue`：`onGlobalShortcut`（window 捕获阶段）删除 `Alt+L`（`KeyL`）切换行号分支，仅保留 `Alt+T` 切换时间戳。`Alt+L` 不再被全局吞掉，能透传到终端 IME 承载层（采用候选分支，原已实现于 `TerminalCanvas.vue` 行 1162）与命令中心输入框（执行选中项，原已实现于 `CommandCenter.vue` 行 353）。
  2. `KEYMAP.md`：全局辅助快捷键表移除「切换左侧行号 `Alt+L`」一行；第四节「`Alt+L` 双语义」警告改为「已统一为提示选择」；第六节冲突说明删除 `Alt+L` 双语义条目（标记已修复），并同步「`App.vue` 全局监听说明」与「硬编项纳入可配置」里的 `Alt+L` 提及。
- 约束与权衡：仅撤销 `Alt+L` 的全局占用，未触碰 `Alt+T`（切换时间戳仍全局占用，其抢占 Bash `Alt+T` 是既有问题，不在本次范围）。行号开关仍有入口（标题栏菜单「显示行号」、设置页开关），功能不丢。终端 `Alt+L` 采用候选、命令中心 `Alt+L` 执行选中项两处逻辑原本就已实现，只是被全局拦截而未生效，本次仅解除拦截。未改 Rust、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误）；IDE 诊断 0 条。实机请确认：终端有历史候选时按 `Alt+L` 采用当前候选（补到输入行，不执行）；命令中心内按 `Alt+L` 执行选中项；`Alt+L` 不再切换行号（行号改由标题栏菜单/设置页控制）。

## 2026-11-13 移除主界面欢迎页「等待连接…」文案

- 背景/动机：用户觉得主界面初始空状态（welcome 页）显示的「等待连接…」措辞奇怪——此时本没有任何连接在进行中，只是尚未打开会话，显示「等待连接」易让人误以为在等待某次连接或出了连接问题。
- 关键改动点（仅 `MainArea.vue`）：删除欢迎页 `.welcome-intro` 中的 `<p>等待连接…</p>` 一行，保留 `MyTerm` 标题与「从左侧『会话管理』打开会话，或用快捷键开始」的说明，布局更简洁自然。
- 约束与权衡：仅删文案，未改欢迎页结构、快捷键速查与样式；该文案仅此一处，不影响其它「等待数据…」等状态提示。未改 Rust、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误）；IDE 诊断 0 条。实机请确认：主界面初始空状态不再显示「等待连接…」，仅保留 MyTerm 标题与操作引导。

## 2026-11-13 Ctrl+加/减/0 缩放提升为全局（与 Ctrl+滚轮一致）

- 背景/动机：用户希望 Ctrl+加号/减号也能缩放终端，且与 Ctrl+滚轮效果一致。原实现把缩放逻辑放在终端 IME 的 `onKeydown` 里，只在终端真正获得焦点时生效；而滚轮缩放绑在 canvas（悬停即可），两者体验不一致——焦点在侧栏/设置页/命令中心时 Ctrl+加/减 无效。
- 关键改动点（仅 `TerminalCanvas.vue`）：
  1. 将 `Ctrl/Cmd + +/-/0` 缩放逻辑从终端内 `onKeydown`（绑在 IME 元素 `@keydown`，仅终端聚焦）上提到 `onGlobalKeydown`（window 捕获阶段监听，原来只处理 Esc 关右键菜单）。这样无论焦点在何处（终端/侧栏/设置页/命令中心输入框）按 Ctrl+加/减/0 都能缩放，与 Ctrl+滚轮一致。
  2. 删除终端 `onKeydown` 中已冗余的缩放分支，避免与全局监听重复处理（功能只由全局监听一处负责）。
- 约束与权衡：缩放仍是一次性前端度量缩放（applyZoom），不发送后端、不触发浏览器整页缩放；命中时 `preventDefault + stopPropagation`（捕获阶段）阻止事件落入输入框/终端，避免把 `+`/`-`/`0` 输入。组合键覆盖 `=`/`+`（放大）、`-`（缩小）、`0`（恢复设置项终端字号），与滚轮调用同一 `applyZoom`。未改 Rust、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误）；IDE 诊断 0 条。实机请确认：焦点在侧栏/设置页时按 Ctrl+加/减/0 也能缩放终端字号，Ctrl+0 恢复设置值，与 Ctrl+滚轮方向一致。

## 2026-11-13 幽灵提示限定在第一个空格之后才出现

- 背景/动机：用户希望幽灵（ghost）续写提示只在输入了第一个空格（命令名已输入完）之后才开始，避免在命令名阶段就用历史把整条命令名续写出来干扰输入。
- 关键改动点（仅 `TerminalCanvas.vue`）：
  1. `refreshSuggest()` 在算出 `prefix` 后新增判断：当 `historyHintMode === "ghost"` 且 `prefix` 不含空格时 `hideSuggest()` 并退出，不生成幽灵候选；列表（list）模式不受此限，仍可在命令名阶段补全命令名。
  2. `watch(hintMode)` 由「仅重定位」改为调用 `refreshSuggest()`，使从列表切到幽灵时若仍处命令名阶段能立即收起（而非沿用列表已展开的候选），并与「无提示」守卫统一。
- 约束与权衡：仅限制 ghost 的触发时机，不改变其渲染与采用/提交逻辑；空格判定用普通空格字符 `" "`（与 shell 参数分隔一致）；`history.suggest` 的前缀匹配逻辑不变，ghost 在参数阶段仍按整行前缀匹配历史并续写。未改 Rust、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误）；IDE 诊断 0 条。实机请确认：ghost 模式下输入命令名（如 `git`）不出现续写，敲入第一个空格并继续输入参数（如 `git s`）后 ghosts 才提示后续补全；列表模式在命令名阶段仍正常列出候选。

## 2026-11-13 合并命令面板与命令中心为统一入口（保留命令中心）

- 背景/动机：用户指出 `Ctrl+Shift+P` 弹出的「命令面板」与标题栏「命令中心」搜索框是两个重复的菜单，希望合并成一个。经确认，以功能更全的命令中心（命令 + 主机 + 会话 + 历史命令）为统一入口，`Ctrl+Shift+P` 也展开它，删除独立的居中命令面板浮层。
- 关键改动点：
  1. `CommandCenter.vue`：新增窗口捕获阶段 `keydown` 监听（沿用命令面板原逻辑），匹配 `shortcuts.commandPalette`（默认 `Ctrl+Shift+P`）时 toggle 展开/收起；`isTypingTarget` 仍放行终端 IME 承载层，使终端聚焦时也能呼出，其它输入框（如搜索面板）聚焦时不抢键。命令中心内部键盘导航补足 `Alt+H`（关闭）/ `Alt+J`（下）/ `Alt+K`（上）/ `Alt+L`（采用），与终端候选列表、原命令面板的 vim 风格一致。
  2. 删除 `CommandPalette.vue`，并在 `App.vue` 移除其 `import` 与 `<CommandPalette />` 挂载（命令中心随 `TitleBar` 常驻）。
  3. 文案/注释同步：设置页「命令面板」→「命令中心」并改写描述；`MainArea` 欢迎项「显示所有命令」→「命令中心」；`commands.ts` / `statusTips.ts` / `shortcuts.ts` / `panelStore.ts` / `TitleBar.vue` / `CommandHistoryPanel.vue` 的「命令面板」措辞改「命令中心」；`KEYMAP.md` 第四节标题、来源、表格与说明统一为命令中心。
- 约束与权衡：复用既有 `shortcuts.commandPalette` 快捷键配置键名（避免改 Rust config 结构与旧 `config.yaml` 兼容），仅 UI 显示名改为「命令中心」；快捷键默认值 `Ctrl+Shift+P` 不变。命令中心原有「静置态轮换提示」保留，点击或快捷键均展开同一下拉（命令 + 主机 + 会话 + 历史）。未新增依赖、未改 Rust。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 模块）；IDE 诊断 0 条。实机请确认：`Ctrl+Shift+P` 与标题栏搜索框点击打开的是同一个命令中心下拉（含命令/主机/会话/历史），且 `Alt+H/J/K/L` 可导航/关闭。

## 2026-11-13 优化资源管理器右键菜单文字为「在此目录打开 MyTerm」

- 背景/动机：用户觉得集成到右键菜单的项描述不够直观，应为「在此目录打开 MyTerm」（即在该目录启动 MyTerm 终端），而非「用 MyTerm 打开（此目录）」。
- 关键改动点：
  1. `src/shell_integration.rs`：注册表菜单文字由 `用 MyTerm 打开`（文件夹本体，`%1`）与 `用 MyTerm 打开此目录`（空白处，`%V`）统一改为 `在此目录打开 MyTerm`；循环注释同步。
  2. `SettingsPage.vue`：系统集成「资源管理器右键菜单」描述同步改为「在文件夹或其空白处右键显示『在此目录打开 MyTerm』」。
- 约束与权衡：仅改显示文案，注册表键路径（`Directory\shell\MyTerm` 等）、参数（`%1`/`%V`）、命令与图标逻辑均不变；已注册过的机器需重新开关一次（`set_shell_integration` 幂等重写，重新启用即覆盖新文字）。未改前端交互、未新增依赖。
- 验证：`cargo check --no-default-features` 通过；`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条。实机（Windows）请确认资源管理器右键项显示「在此目录打开 MyTerm」，点击后在该目录新建 MyTerm 终端 tab。

## 2026-11-13 设置页「命令历史提示方式」增加「无提示」选项（撤回 UI 关闭按钮）

- 背景/动机：用户澄清不想要候选列表上的可点击「关闭」按钮，而是希望在设置里提供「无提示」选项，由用户自行决定关闭命令历史候选提示。上一轮已提交的「关闭按钮」方案撤回（代码与样式还原）。
- 关键改动点：
  1. `configStore.ts`：`AppConfig.historyHintMode` 类型由 `"list" | "ghost"` 扩展为 `"list" | "ghost" | "off"`（默认值仍为 `"list"`）；`DEFAULT_CONFIG` 不变。
  2. `src/config.rs`：`history_hint_mode` 注释补充 `off`；`apply()` 的有效值匹配由 `"list" | "ghost"` 放开为 `"list" | "ghost" | "off"`（手改未知值仍回落 `list`），使 `off` 作为合法持久化值被后端接受（该字段为自由字符串，无需新增字段）；`config.yaml` 模板注释同步。
  3. `SettingsPage.vue`：「命令历史提示方式」下拉新增 `<option value="off">无提示（关闭候选）</option>`，描述补充「也可选择无提示完全关闭候选」。
  4. `TerminalCanvas.vue`：`refreshSuggest()` 开头增加 `historyHintMode === "off"` 守卫（清空候选并退出）；`watch(hintMode)` 在切到 `off` 时立即 `hideSuggest()`，使切换即时生效；模板 `v-if` 仅命中 `list`/`ghost`，`off` 天然不渲染。
- 约束与权衡：复用既有 `historyHintMode` 设置而非新增独立开关，语义更聚拢（提示方式=列表/幽灵/无）；候选列表的键盘交互（Tab 采用、Alt+数字、Alt+H/J/K/L 等）与「无提示」开关互不冲突——关闭后这些键均不生效。未改快捷键体系、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；`cargo check` 因开发机 `cargo run` 占用 `target` 未能复跑（Rust 仅改注释与一处 `matches!` 枚举量，无类型/API 变化）；IDE 诊断 0 条。实机请确认：设置选「无提示」后终端输入不再弹出任何候选（列表与幽灵文字都关闭）、切回列表/幽灵可立即恢复。

## 2026-11-12 说明 Alt+H/J/K/L 与方向键等效（候选列表提示 + KEYMAP）

- 背景/动机：用户指出应在合适位置说明终端内命令历史候选列表的 `Alt+H/J/K/L` 与方向键（及 `→`/`Esc`）等效。`KEYMAP.md` 此前只在「命令面板」段落写了这组键，终端候选列表（TerminalCanvas.vue）缺专门键位说明，且其底部提示只写了 `↑↓ 选择`，未提 `Alt+J/K`、未说 `Alt+L` = `→` 采用、`Alt+H` = `Esc`/左 关闭。
- 关键改动点：
  1. `TerminalCanvas.vue` 候选列表底部提示（`.sug-hint-keys`）：文本改为 `Tab/→/Alt+L 采用 · Enter 提交 · ↑↓/Alt+K·J 选择 · Alt+H/Esc 关闭 · Del 删除`；hover title 写明 `↑↓` 或 `Alt+K`（上）/`Alt+J`（下）移动、`→`/`Tab`/`Alt+L` 采用、`Alt+H` 或 `Esc` 关闭，与方向键 / `→` 等效。
  2. `KEYMAP.md` 新增「五、终端内命令历史候选列表（弹出补全）内快捷键」段落（来源 TerminalCanvas.vue），列出 `↑/Alt+K`、`↓/Alt+J`、`→/Tab/Alt+L`、`Enter`、`Alt+Enter`、`Esc/Alt+H`、`Del`，并注明 `Alt+H/J/K/L` 即 vim 风格方向键、与命令面板 `Enter` 执行语义不同；原「五、Shell」顺延为「六、Shell」。
- 约束与权衡：`Alt+H/J/K/L` 映射来自既有 `onKeydown` 逻辑（Alt+J/K 上下、Alt+L 采用、Alt+H 取消），本次只补文档/提示，未改按键行为；候选列表的 `Alt+1..5` 直选仍在代码中生效、界面不显示编号，故文档仅以「可用数字键直选（界面不显示编号）」一笔带过，呼应上一轮「不在选项上写数字」的要求。未改 Rust。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条。实机请确认候选列表底部提示能看到 `Alt+K·J`/`Alt+L`/`Alt+H` 与方向键的对应，且 `Alt+H/J/K/L` 实际操作与方向键一致。

## 2026-11-12 候选列表不显示 Alt+N 数字徽章（保留按键直选与排序）

- 背景/动机：上一轮给命令历史候选列表的每条加了 `Alt+N` 徽章，用户希望界面上不要写出具体数字——只保留「按数字直选 + 按序排列」的功能，不在候选项上显示 `Alt+1` 等字样。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. 删除每条候选右侧的 `Alt+N` 徽章（模板 `span.sug-hotkey` 与对应 `.sug-hotkey` CSS），候选项现在只显示命令文本与执行次数。
  2. 底部提示 hover title 去掉「`Alt+1..5` 直接采用对应编号的候选」一句，操作说明不再写出具体数字键；`Tab/→` 采用、`Enter` 提交、`↑↓` 选择、`Alt+Enter` 一步执行、`Alt+H/Esc` 关闭、`Del` 删除的说明保留。
- 约束与权衡：`onKeydown` 里的 `Alt+1..9` 直选逻辑（`acceptSuggest(idx)`，只对有效条数生效）和列表排序（按 `useCount` 降序、自然对应 `Alt+1` 选第一条）**保持不变**，只是不在 UI 暴露数字；幽灵文字模式本就不显示徽章。未改 Rust、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条。实机请确认：候选项上不再出现数字徽章、`Alt+1`/`Alt+2` 仍能采用对应候选、列表顺序与直选键位一致。

## 2026-11-12 移除命令中心（搜索框）内的 Alt+1..9 快速触发键

- 背景/动机：用户希望去掉命令中心搜索框里的 `Alt+1..9` 直接执行对应项的快捷键。
- 关键改动点（仅 `frontend/src/components/CommandCenter.vue`，配套更新 `KEYMAP.md`）：
  1. 删除 `ResultItem` 上的 `hotkey` / `isCommand` 字段，以及 `results` computed 里「给无自身快捷键的项顺序分配 `Alt+1..9`」的循环（命令项原本靠 `isCommand` 跳过分配，该字段一并移除）。
  2. 删除 `onKeydown` 里 `e.altKey && /^Digit[1-9]$/` 分支（不再按编号直达执行）。
  3. 删除下拉项右侧的 `Alt+N` 徽章（模板 `v-if="it.hotkey"` + `.cc-item-hotkey` 样式）。
  4. `KEYMAP.md`「三、命令中心内快捷键」表中移除 `Alt+1..9` 行，附录源码位置说明取消该标注。
- 约束与权衡：命令中心列表项仍可通过鼠标点击、`↑↓` 移动 + `Enter`、输入过滤后回车来选中执行；移除的是「按编号一步直达」的快捷方式。终端内命令历史候选列表的 `Alt+1..5` 直选（上一轮新增，位于 `TerminalCanvas.vue`）不属搜索框，本轮保留。未改 Rust、未新增依赖。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条。实机请确认：命令中心里 `Alt+1..9` 不再触发任何项、徽章消失、鼠标与 `↑↓`+`Enter` 仍可正常执行。

## 2026-11-12 命令历史候选列表支持 Alt+1..5 直选

- 背景/动机：用户希望弹出的候选列表能用 `Alt+1` 选第一个、`Alt+2` 选第二个，免去多次 `↑↓`。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. `onKeydown` 候选分支（仅 `hintMode === "list"`）新增 `Alt+1..9`：用物理键位 `e.code`（`/^Digit[1-9]$/`）换算索引，`idx < suggestions.length` 时调 `acceptSuggest(idx)` 采用该候选（不执行，沿用「采用后按 Enter 执行」流程）；超出条数的 Alt+N 不拦截，仍透传给终端。
  2. 每条候选右侧显示 `Alt+N` 徽章（`.sug-hotkey`，选中项跟随强调色），底部提示的 hover title 补充直选说明；幽灵文字模式不显示徽章、不拦截数字键，保持两种提示形态既有差异。
  3. 与命令中心的 `Alt+1..9` 不冲突：后者绑在自身输入框的 `@keydown.stop`，只在命令中心聚焦时生效；这里是终端 IME 层且仅候选列表弹出时生效。
- 约束与权衡：直选只「采用」（写入后缀并收起列表），不会像 `Alt+Enter` 那样立即执行，符合上一轮普通回车语义的回退；候选固定最多 5 条（`SUGGEST_MAX`），故有效键位是 `Alt+1..5`。shell readline 中 `Alt+数字` 是数字参数键，仅在列表弹出且编号有效时被应用接管，其余情况仍透传；未纳入 `ShortcutConfig`（硬编键位）。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条；本轮未改 Rust。实机请确认：Alt+1 / Alt+2 采用对应候选后再按 Enter 执行完整命令、徽章编号与列表一致、Alt+6 等无效编号不影响终端输入。

## 2026-11-12 列表提示：普通回车恢复为直接提交，候选需先 Tab 采用

- 背景/动机：用户反馈列表提示弹出时按 `Enter` 会直接采用并执行选中候选，希望回到「先 `Tab` / `→` 采用，再按 `Enter` 执行」的方式；`Enter` 应保持终端语义，只提交当前已输入内容。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. 移除 `onKeydown` 候选分支里 `hintMode === "list"` 下 plain `Enter` → `acceptAndSubmitSuggest()` 的拦截；普通 `Enter` 落到通用分支，走 `commitHistoryLine()` + 发送回车，列表由 `rememberHistoryLine()` 同步收起。
  2. `Tab`（及 `→` / `Alt+L`）仍只采用候选（写入后缀、关闭列表），随后 `Enter` 由 `pendingAcceptWrite` 串行（80ms 超时 + 幂等）保证完整命令先到 shell；`Alt+Enter` 仍可一步采用并执行。
  3. 候选列表底部提示改为 `Tab/→ 采用 · Enter 提交 · ↑↓ 选择 · Alt+H / Esc 关闭 · Del 删除`，hover title 写明 `Enter` 不执行候选、`Alt+Enter` 可一步执行；`acceptAndSubmitSuggest` 与候选分支注释同步。
- 约束与权衡：回退的是上一轮「Enter 优先作用于选中候选」的交互，不改候选数据、Tab 采用逻辑，也不动 `suggestDismissed` / `pendingAcceptWrite` 等吞键修复；幽灵文字模式行为不变（本来就不拦 Enter）。普通 Enter 会提交补全前的半截输入，这是用户明确要的终端语义。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条；本轮未改 Rust。实机请确认：列表弹出时 Enter 只提交当前输入、Tab 采用后 Enter 执行完整命令、Alt+Enter 仍可用、关闭候选后第一次 Enter 立即生效。

## 2026-11-12 「搜索终端内容」快捷键追加 Alt+F

- 背景/动机：用户希望用 `Alt+F` 快速打开搜索面板，与现有 `Ctrl+Shift+F` 并存。
- 关键改动点：
  1. `frontend/src/stores/configStore.ts` 的 `DEFAULT_CONFIG.shortcuts.search` 与 `src/config.rs` 的 `ShortcutConfig::default().search` 同步改为 `"Ctrl+Shift+F,Alt+F"`（后端默认值用于生成 `config.yaml`，必须与前端一致）。
  2. 匹配逻辑无需改动：`App.vue` 的 `comboMatches(e, cfg.config.shortcuts.search)` 对逗号分隔的多组合任一命中即触发，命中后 `openSearchPanel()` 打开并聚焦搜索输入框。`configStore.mergeShortcuts` 会把新增的默认组合自动追加到用户已有配置（用户 `config.yaml` 里仍写 `Ctrl+Shift+F`，运行时自动补 `Alt+F`），设置页、命令面板 hint、空态欢迎页的悬停提示随之同步。
  3. `KEYMAP.md` 更新默认键位表并注明与 shell `Alt+F` 的冲突；`SearchPanel.vue` 注释同步。
- 约束与权衡：`Alt+F` 在 Bash/Zsh 中是「右移一个单词」（`statusTips.ts` 的 shell 提示也列出该键），窗口捕获阶段会优先打开搜索面板，终端里该 shell 编辑键不再可用；需要它可在设置里把 `search` 改成不含 `Alt+F` 的组合。未改快捷键匹配 / 搜索面板逻辑，未新增依赖。欢迎页仍以 `Ctrl+Shift+F` 为主键帽，悬停提示列出两组组合。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；`src/config.rs` 经 rustfmt 语法解析通过、IDE 诊断 0 条。`cargo check --no-default-features` 因用户正在运行 `cargo run`（`target/debug/libresource.a` 被占用，os error 32）未能完成；本轮 Rust 仅改一行字符串字面量，无类型 / API 变化，关闭占用进程或应用重启后可复跑确认。

## 2026-11-12 主区无会话时显示欢迎页与快捷键速查

- 背景/动机：用户反馈刚启动、未连接任何会话时主窗体只有一句「主区（终端区域）」灰占位，希望像 CodeBuddy 空态页一样展示快捷键用法（如 `Alt+N` 新建默认会话、`Ctrl+,` 打开设置）。
- 关键改动点（仅 `frontend/src/components/MainArea.vue`）：
  1. `pane.root === null`（启动未连会话或关掉最后一个 tab）时，把占位换成欢迎页：应用图标 + 「MyTerm / 等待连接…」+ 引导语 + 5 条快捷键键帽 + 「快捷键可在设置中修改」。
  2. 键位取自 `configStore.shortcuts`（新建默认会话 / 显示所有命令 / 搜索终端内容 / 打开设置），`computed` 随用户改键实时刷新；一个动作有多组组合键时优先展示首选组合（`newTerminal` 优先 `Alt+N`），其余放进 hover title；第五项 `Ctrl+B` 是标题栏菜单固定的主侧栏开关键。
  3. 组合键拆分复用 `shortcuts.ts` 的 `splitCombos` / `normalizeCombo`，避免把 `Ctrl+,` 里的逗号误当成多组合分隔符；归一化后的 `Comma` 在界面还原成 `,` 键帽。
  4. 样式全部用主题 CSS 变量与 `--ui-font-size`，深浅主题与界面字号设置自动适配；移除不再使用的 `getPanelIconSvg` import 与旧占位样式。
- 约束与权衡：欢迎页是纯展示（键帽不可点击），不新增动作 / IPC；settings/theme 主区页面仍优先于欢迎页显示（沿用原有渲染优先级），pane 树非空时完全不渲染欢迎页，不影响终端性能。「搜索终端内容」等需要终端内容的键位在无会话时仅作速查展示。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条；本轮未改 Rust。实机请确认：启动空态显示欢迎页、`Ctrl+,` 与 `Alt+N` 键帽正确、改设置里的快捷键后欢迎页同步更新、打开任一会话后欢迎页消失。

## 2026-11-12 统一终端右键菜单文字字号

- 背景/动机：用户反馈菜单里的文字大小不统一。根因是 `.ctx-item`（复制/粘贴/清屏/诊断）用 `calc(var(--ui-font-size) - 1px)`，而三个 checkbox 标签 `.ctx-check` 写死 `12px`；默认字号 13px 时两者恰好相同，用户配置为 `uiFontSize: 16` 时变成 15px vs 12px，差异明显。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：`.term-ctx` 统一声明 `font-size: calc(var(--ui-font-size) - 1px)`；`.ctx-item` 与 `.ctx-check` 改为 `font-size: inherit`（`button` 的 UA 样式默认不继承字号，必须显式覆盖）。菜单文字从此只有一处字号来源，随设置里的界面字号同步变化。
- 约束与权衡：只收敛字号来源，不改字号数值（右键菜单仍比全局界面字号小 1px，保持与其它菜单的层级差）；标题栏菜单项仍继承全局 `var(--ui-font-size)`、快捷键提示仍为 -1px，属刻意层级差异，本轮未动。原生 checkbox 方框尺寸由 WebView 决定，不随文字字号缩放。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条；本轮未改 Rust。实机请确认：右键菜单所有项文字同大小、改设置里的界面字号后仍一致。

## 2026-11-12 右键菜单显示开关统一为 checkbox 方框

- 背景/动机：用户反馈上一轮新增的「显示行号 / 显示时间」用 ✓ 文字标记，与菜单里「启用 Shell 增强 (ble.sh)」的原生 checkbox 方框风格不一致，要求统一。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. 两个 `ctx-item ctx-toggle` 按钮改为 `label.ctx-check` + `<input type="checkbox" v-model="panel.showLineNumbers / showTimestamps">`，勾选态交给原生方框；v-model 仍复用 panelStore 的 computed setter，与视图菜单、全局快捷键共用同一配置。
  2. 把「启用 Shell 增强」原先的 label 内联样式抽成 scoped `.ctx-check` 类（含 hover、`border-radius`、checkbox `margin`），三个开关共用一份样式；删除不再使用的 `.ctx-toggle` / `.ctx-tick` 样式与 `ctxToggleGutter()`。
  3. 新增 `ctxFinishToggle()` 作为三个开关的统一收尾（关闭菜单 + `nextTick` 把焦点还给终端 IME 层），`ctxOnEnhance` 末尾也改用它，交互一致。
- 约束与权衡：本轮只统一右键菜单的形态、样式与收尾行为；配置来源、`[showLineNumbers, showTimestamps]` watch → `fitCanvas()`（标脏 + 重算 gutter + `resize_session`）、configStore 防抖落盘链路均未改。原生 checkbox 由 WebView 跟随 `color-scheme` 适配深浅主题，未额外定制配色；点击任一项仍即关闭菜单。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条；本轮未改 Rust。实机请确认：三个开关都有方框且勾选与配置同步、点击后仍可直接输入。

## 2026-11-12 终端右键菜单增加「显示行号 / 显示时间」开关

- 背景/动机：用户希望在主屏右键菜单里直接切换行号与每行时间戳，不必进「视图」菜单或记 `Alt+L` / `Alt+T`。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. 右键菜单在「清屏」与「启用 Shell 增强」之间新增两个 `ctx-item ctx-toggle` 按钮，左侧固定宽度的 ✓ 显示当前状态（与标题栏「视图」菜单勾选态一致）；新增 `.ctx-toggle` / `.ctx-tick` 样式，未开启时留空占位保证文字对齐。
  2. 新增 `ctxToggleGutter(kind)`：改写 `panel.showLineNumbers` / `panel.showTimestamps`（panelStore 的 computed setter 落到 `config.yaml`，与视图菜单、全局快捷键共用同一状态），关闭菜单并在 `nextTick` 把焦点还给 IME 承载层，切换完可直接继续输入。
  3. 不额外发 IPC、不手动标脏：组件已有的 `[showLineNumbers, showTimestamps]` watch 会调 `fitCanvas()`（标脏 + 重算 gutter 宽度 + `resize_session`），配置落盘由 configStore 的 deep watch 负责。
- 约束与权衡：两个开关与「复制 / 粘贴 / 清屏」一致，点击即关闭菜单；Shell 增强保持原有 checkbox 形态，未改动。切换会改变终端逻辑 `cols` 并同步后端尺寸，行为与 `Alt+L` / `Alt+T`、视图菜单完全一致；勾选态跟随配置实时刷新，无需重新打开菜单。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条；本轮未改 Rust。实机请确认：右键两个开关的 ✓ 与画面 gutter 同步、切换后终端可继续输入、视图菜单 / Alt+L / Alt+T 的状态保持一致。

## 2026-11-12 菜单栏补齐 Alt+E / Alt+V / Alt+H 访问键

- 背景/动机：用户要求给「编辑 / 视图 / 帮助」菜单加快捷键 Alt+E / Alt+V / Alt+H，与已有的「连接(C)」Alt+C 组成一套完整的菜单访问键。
- 关键改动点（仅 `frontend/src/components/TitleBar.vue`）：
  1. 三个菜单名改为 `编辑(E)` / `视图(V)` / `帮助(H)`，与 `连接(C)` 的标注风格一致；`data-menu-name` 随之变化，访问键打开菜单时 `findMenuButton` 仍按名称定位按钮、对齐下拉左边缘。
  2. 新增 `MNEMONIC_MENUS` 映射表（c/e/v/h → 菜单名），`onMenuKeydown` 里原来只判 Alt+C 的分支改为按映射表统一处理；只接受「单个 Alt」（排除 Ctrl/Meta/Shift），避免截胡 Ctrl+Alt+B 等组合快捷键。
  3. 新增 `menuShortcut()` / `menuTitle()`：按钮 tooltip 显示「编辑(E)（Alt+E）」，`aria-keyshortcuts` 标注 `Alt+E` 等，便于发现与无障碍访问；组件头注释与快捷键注释同步更新。
- 约束与权衡：`Alt+V` 是默认「粘贴」备用键（另有 Ctrl+Shift+V / Shift+Insert），`Alt+H` 是终端「关闭候选提示」及命令面板关闭键，`Alt+C` 同时是连接访问键与默认「复制」备用键。本轮与现有 Alt+C 行为保持一致：监听留在 window 冒泡阶段，终端 / 命令面板在自身 keydown 中 `stopPropagation` 时仍优先执行原键位，因此菜单访问键在标题栏、侧栏等非输入区生效，终端输入焦点下不抢这些组合。若后续要求终端内也能直接打开菜单，需改为捕获阶段并同步迁移粘贴 / 候选关闭键位。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条；本轮未改 Rust。实机请确认：Alt+E / Alt+V / Alt+H 打开对应菜单、Alt+C 仍打开连接菜单、重复按同一访问键关闭菜单、Ctrl+Alt+B 等组合不受影响。

## 2026-11-12 再修「关闭候选后第一次回车不响应」（补全所有吞键路径）

- 背景/动机：用户复测反馈上一轮的 `suggestDismissed` / `pendingAcceptWrite` 修复后问题仍在。复查 `TerminalCanvas.vue` 发现，上一轮只处理了「历史提示列表被回显重弹」这一条路径，而「第一次 Enter」还有多条互不相关的吞键入口，尤其是 IME 选词回车抑制——它位于 `onKeydown` 最前面，与历史提示状态完全无关。
- 根因（六条，均能把第一次 Enter 吞掉或变成空命令）：
  1. `onKeydown` 开头 `e.key === "Enter" && Date.now() - imeEndedAt < 60` 无条件吞掉 compositionend 后 60ms 内的任何 Enter。中文输入法里「Esc 取消候选 / 空格或数字选词上屏」都会触发 compositionend，紧随的真实提交回车被当成选词回车吞掉，第二次按（已过窗口）才生效——这正是「第一次无响应、第二次才触发」。
  2. 组字中按 Esc 关闭输入法候选时，部分输入法不补发 `compositionend`，`composing` 残留 `true`，后续 keydown 被 `if (composing ...) return` 整体放行/吞掉。
  3. 历史候选列表可见时按 Esc 仍走「放弃当前行」分支：清 `lineBuf` 且把 ESC 字节发给 shell；PowerShell / CMD 会清空输入行，第一次回车只剩空命令，看起来就是没反应。
  4. `acceptAndSubmitSuggest()` 在 `!item` 或 `write_session` 失败时直接 `return`，回车彻底不发；`pendingAcceptWrite` 把回车无限期挂在 IPC Promise 上（上一轮引入），后端繁忙时第一次回车被推迟到第二次之后。
  5. `hideSuggest()` 用 `v-if` 移除列表 DOM 后没有把焦点还给 IME 承载层，焦点回落 body 时第一次 keydown 根本不派发到 `onKeydown`。
  6. Alt+H 只在列表可见时置关闭态；列表被输出回显自动收起后按 Alt+H 会落到通用分支发字节给 shell，随后 `refreshSuggest()` 又可能把列表弹开，把紧随的 Enter 拦进候选执行分支。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. 选词回车抑制收紧为「有文本上屏 + 与 compositionend 属于同一手势（DOM `timeStamp` 差 <30ms）+ 墙钟 <60ms」，且只吞一次；`onCompositionEnd` 只在 `text` 非空时记录时间戳，按 Esc 取消组字不设窗口。另拆出独立的 `imeInputGuardUntil` 保留「compositionend 后补发 input 去重」语义，避免两个语义共用一个时间戳。
  2. 组字中按 Esc / Alt+H 时复位 `composing`、清抑制时间戳并把 Esc 交还输入法（不 preventDefault），防止后续按键被整体吞掉。
  3. 新增统一入口 `dismissSuggest(reason)`：置 `suggestDismissed`、收起列表、清 IME 抑制时间戳、把焦点还给 IME 层；不向 PTY 发字节、不清空已输入命令。列表可见时 Esc 与 Alt+H 走它（Esc 只关提示，放弃行需再按一次 Esc）；列表不可见时 Alt+H 也走它，不再发给 shell；采用候选同样走它。
  4. `acceptAndSubmitSuggest()` 改为同步：把「补全后缀 + `\r`」合并成一次 `write_session`，字节顺序天然正确、无需 `await` 回执，也不再有「候选失效 / 写入失败就静默吞回车」的分支（`!item` 回退成普通回车提交）。
  5. 通用 Enter 分支遇到 `pendingAcceptWrite` 时改为「Promise 完成或 80ms 超时先到者发送」+ 幂等标志，保证只发一次且不会无限期挂起；其余按键仍同步发送。
  6. 关键分支加 `ct()` 诊断锚点（`ENTER_GENERIC` / `ENTER_SUGGEST` / `ENTER_IME_GUARD` / `SUGGEST_DISMISS` / `IME_DISMISS`），仅在配置开启诊断时生效；列表底部提示补上 Esc 关闭。
- 约束与权衡：`IME_SAME_GESTURE_MS=30` 用于区分 IME 自动补发回车与用户真实回车；若个别输入法补发回车的时间戳差超过 30ms，会漏吞（表现为选词后立即提交），实机需重点验证中文输入法。列表可见时 Esc 改为「只关提示、保留输入」，放弃当前行需再按一次 Esc（Ctrl+C 不变）。`write_session` 的 4KB 上限对短补全后缀无影响，`\r` 与 `handle_input(Enter)` 的映射完全一致。本轮未改 Rust、未加依赖、未动终端渲染热路径。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条。实机请确认：中文输入法选词/取消候选后第一次 Enter 立即提交、Esc 或 Alt+H 关闭历史列表后第一次 Enter 执行原命令、Tab 采用候选后 Enter 执行完整命令。若仍复现，开启 `enableDiagnostics` 后导出 `cursor-trace.log`，按上述 `ct` 锚点看第一次 Enter 走到了哪个分支。

## 2026-11-12 实现帮助菜单「关于 MyTerm」弹窗

- 背景/动机：`TitleBar.vue` 的「帮助 → 关于 MyTerm」仍是 `disabled` 占位项（Phase 8 待实现），点击无反应；需要一个真正可用的关于对话框，展示版本与运行环境，并在反馈问题时能一键复制诊断信息。
- 关键改动点：
  1. 新增 `frontend/src/components/AboutDialog.vue`：Teleport 到 body 的模态弹窗，复用 `side-panel-shared.css` 的 `.modal*` 样式；展示应用图标/名称/版本、Tauri 版本、运行平台、Chromium 内核、技术栈与版权行；提供「复制版本信息」（额外包含完整 User-Agent）。
  2. 版本信息来自 `@tauri-apps/api/app` 的 `getName/getVersion/getTauriVersion`（`capabilities/default.json` 的 `core:default` 已含 app 只读权限），用 `Promise.allSettled` 逐项取值；浏览器 vite 预览不调 IPC，版本退回 `frontend/package.json` 的 `version` 并标注「浏览器预览」。
  3. 复制在 Tauri 下走已有 Rust command `write_clipboard_text`（避开 WebView 剪贴板权限弹窗），预览环境退回 `navigator.clipboard`；按钮旁显示成功/失败反馈，1.8s 复位并在卸载时清理定时器。
  4. `panelStore` 新增 `showAboutDialog`（与其余全局 UI 显隐状态同处）；`TitleBar.vue` 帮助菜单项去掉 `disabled` 并改为置位该布尔；`App.vue` 全局挂载一次 `<AboutDialog />`，与侧栏显隐、主区状态解耦。
  5. 关闭方式：遮罩点击 / Esc / 「关闭」按钮；Esc 在 window 捕获阶段拦截并 `stopPropagation`，避免 ESC 字节透传到终端 PTY；打开时把焦点移到「关闭」按钮。
- 约束与权衡：不新增 Rust command、不引入依赖、不动终端渲染热路径；只读 app IPC 在弹窗组件挂载时发一次，单项失败只让其字段显示「—」，弹窗仍可用。本轮只做「关于」信息展示，未做检查更新等需要网络/后端支持的能力。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、vite 134 模块）；IDE 诊断 0 条；本轮未改 Rust。实机请确认：帮助菜单可打开关于弹窗、Esc/遮罩/按钮均可关闭、复制按钮能粘贴出版本信息。

## 2026-11-12 修复列表提示关闭后第一次回车不响应（第二次才触发）

- 背景/动机：用户反馈关闭候选列表后按 Enter，第一次没有反应、第二次才触发；列表关闭后回车应立即按终端语义提交当前输入。
- 根因（两条）：
  1. `hideSuggest()` 只清候选，`session-output` 到达时 `syncLineBufFromGrid()` 会再调 `refreshSuggest()`，把列表重新弹开；下一次 Enter 又被候选分支拦进 `acceptAndSubmitSuggest()`（内部需 `await write_session` 才发回车），第一次回车因此被延迟/吞掉，用户再按第二次才走通用路径立即发送。
  2. `acceptSuggest()`（Tab / → / 点击采用）把补全后缀异步 `write_session` 后不等回执，用户紧接着按 Enter 时两个 IPC 并发，`commitHistoryLine()` 还会用尚未回显的画面把 `lineBuf` 覆盖成半截命令。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. 新增普通变量 `suggestDismissed`：Alt+H / Esc / Ctrl+C / 采用候选 / Enter 采用并执行时置位；`refreshSuggest()` 在置位期间只收起列表、不再重算候选；用户继续输入真实字符（keydown 单字符、Backspace、IME 上屏 / 粘贴）时清除，提示才会重新出现。
  2. 新增 `pendingAcceptWrite`：`acceptSuggest()` 保存后缀写入的 Promise；通用 Enter 分支若有待完成写入，则用缓冲里的完整命令 `rememberHistoryLine()`（跳过画面校正）并把 `handle_input(Enter)` 串到写入完成之后，避免半截命令先提交。
  3. 通用 Enter 提交后清除 `suggestDismissed`，下一行输入恢复正常提示；抽出 `sendKey()`，按是否有 pending 决定立即发送或串行发送。
- 约束与权衡：`suggestDismissed` 只在「用户主动关闭/采用」时置位，`refreshSuggest()` 因 alt-screen / 前缀不足自动收起候选时不置位，不影响正常的输入即提示；串行只作用于「刚采用过候选」的那一次 Enter，其余按键仍同步发送。幽灵文字模式共用同一套状态，行为一致。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块）；本轮未改 Rust。实机请确认：Alt+H 关闭列表后第一次 Enter 立即提交、Tab 采用候选后按 Enter 执行完整命令、继续打字后候选重新出现。

## 2026-11-12 修复输出超过 scrollback 上限后历史被自动清空、行号从 1 重来

- 背景/动机：用户配置 `scrollbackLines=10000`，输出超过上限后没有执行 clear，回滚历史却被整段清空、行号从 1 重新开始。诊断日志 `~/.myterm/cursor-trace.log` 抓到 `PTY_IN len=535 data=\e[3J\e[?25l\e[117X\e[117C\r\n...` 之后 `AFTER hist=177 → 0`。
- 根因（两条叠加）：
  1. ConPTY 在大量输出 / 整屏重绘时也会发 `ESC[3J`（ED3）；alacritty 0.24 的 `Term::clear_screen(ClearMode::Saved)` 直接 `grid.clear_history()`，按标准语义清空整个 scrollback，与用户是否执行 clear 无关。
  2. `is_clear_redraw()` 只在整包内找「任意位置的 ED2/ED3 + ≥8 组 `\e[K\r\n`」，带实际内容的整屏重绘帧或输出高峰的拼接包会被误判为清屏帧，再调一次 `reset_after_clear()`，把历史与行号一起归零。
- 关键改动点（仅 `src/terminal/mod.rs`）：
  1. 新增 `visible_text_len()`，`is_clear_redraw()` 加两道护栏：包长 ≤2048 且非控制序列的可见文本 ≤200。真清屏帧是「几百字节、几乎全是控制序列 + 末尾提示符」的短包；带目录/输出内容的整屏重绘帧文本量远超阈值，不再被当成清屏。
  2. 新增 `downgrade_saved_clear()`：`feed_bytes` 对**非清屏帧**里的 `ESC[3J` 等长替换为 `ESC[0K`（EL0），阻止 alacritty 清 scrollback；等长替换不改变字节流长度与后续 CUP 绝对坐标的偏移，EL0 在光标位于行首时几乎无副作用，逐行刷屏帧本身会完成可见区清空。无 ED3 时返回 None，热路径零额外分配。
  3. 真清屏帧（`is_clear_redraw` 命中）保留 ED3 并继续走 `reset_after_clear()`；UI 主动清屏 `clear_screen()` 直接喂 parser，不经过降级，行为不变。
- 约束与权衡：ED3 的标准语义只在「明确识别为清屏帧」时生效，程序自行发 `\e[3J`（非 ConPTY 清屏帧）不再清 scrollback，需要清屏请用 UI 清屏 / `clear` / `cls`（这些帧仍带 `\e[K\r\n` 刷屏，识别不受影响）。阈值按实测清屏帧（CMD `cls` ≈205B、Git Bash `clear` ≈145B、可见文本 ≤60B）留足余量。`line_no` 仍是相对当前保留窗口的编号（最老历史恒为 1），本轮只修「被意外归零」，未改成会话累计行号。
- 验证：`cargo test --no-default-features` 49 passed / 1 ignored（新增 `auto_ed3_frame_keeps_scrollback`、`content_redraw_frame_keeps_scrollback`，原有 4 个 clear 回归测试与 `plain_ed2_keeps_scrollback` 全通过）；IDE 诊断 0 条。本轮未改前端。实机请用 10000 行配置刷屏复测。

## 2026-11-12 列表提示交互优化：Tab / Enter 优先作用于选中候选

- 背景/动机：用户希望候选列表弹出时 Tab 不再直接透传给 shell 做原生补全，而是优先采用当前选中项；Enter 也不该把补全前的半截命令提交，应默认使用弹窗的当前选中项。真要用 shell 原生 Tab 补全，可先关闭列表再按 Tab。此版先按该方案实现，体验后再调整。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. `onKeydown` 的候选分支新增「仅列表模式（`hintMode === "list"`）」拦截：无修饰键的 `Tab` → `acceptSuggest()`（只把缺失后缀写入 PTY、不执行）；无修饰键的 `Enter` → `acceptAndSubmitSuggest()`（先 await 补齐后缀再发回车，历史入库用候选全文，避免留下残缺命令）。带 Ctrl/Alt/Meta/Shift 的组合与 `Alt+Enter` 分支不变；幽灵文字模式不拦截，两个键仍交还 shell。
  2. IME 组字放行与「选词回车」抑制位于该分支之前，中文输入法不受影响。
  3. 列表底部提示改为 `Tab/→ 采用 · Enter 执行 · ↑↓ 选择 · Alt+H 关闭 · Del 删除`，hover title 写明「先按 Alt+H 关闭列表，即可把 Tab 交给 shell 原生补全、Enter 直接提交已输入内容」。
- 约束与权衡：`Alt+H` 关闭列表后继续打字会重新提示，但 Tab 本身不触发 `refreshSuggest()`，故关闭后按 Tab 一定由 shell 收到；采用候选后 `hideSuggest()` 自动收起列表，紧接着再按 Tab 也交还 shell。Enter 采用并执行是「优先使用选中项」的最直接语义，体验后可再决定是否改成只采用不执行。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块）；本轮未改 Rust。实机请确认：列表弹出时 Tab 补全到选中命令、Enter 直接执行该命令、Alt+H 后再按 Tab 走 shell 补全。

## 2026-11-12 幽灵提示微调：补偿垂直基线差、去掉续写文字后的序号

- 背景/动机：用户反馈幽灵文字相对终端字符略微偏上，且续写文字后面的 `1/5` 序号徽标多余。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. `.term-ghost` 增加 `transform: translateY(0.14em)`：DOM 行盒按 `line-height` 居中的基线与 Canvas `alphabetic` 基线（`rowY + cellH - (cellH - fontPx)/2 - 2`）有 1~2px 差，按字号比例下移补偿，缩放时偏移量同步放大，不会在大字号下补偿不足。
  2. 删除 `.term-ghost-count` 徽标（模板里的 `{{ sugIndex + 1 }}/{{ suggestions.length }}` 与对应样式）及不再需要的 `gap`；候选仍可用 `↑↓` / `Alt+J/K` 循环切换，只是不在画面上显示序号。
- 约束与权衡：偏移用 `em` 而非固定像素，跟随终端字号缩放；不改候选数据与键位，列表模式仍显示 5 条及各自执行次数。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块）；本轮未改 Rust。实机请确认：切到幽灵文字后续写部分与已输入字符基线齐平、末尾无序号。

## 2026-11-12 幽灵提示右移一格并改用强调色：与正在输入的内容区分开

- 背景/动机：用户反馈幽灵文字与已输入内容之间夹着光标，间隔观感不对；且续写文字只是把前景色调淡，和输入文字的色差不足。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. `updateHintPos()` 里幽灵文字起点由 `cursorX` 改为 `cursorX + cellW`：光标本身占一格，续写文字从它右侧一格开始，三者（输入内容 / 光标 / 续写）不再挤在同一格；列表弹窗仍按 `cursorX` 定位，不受影响。
  2. `.term-ghost-text` 颜色由 `color-mix(--fg 45%, transparent)` 改为 `color-mix(--accent 75%, --bg-base)`：用主题强调色掺入背景降低饱和度，深色 / 浅色主题下都与画布前景色有明显色相差，也不会抢过光标与选中项。
- 约束与权衡：只改幽灵模式的定位与配色，候选来源、按频度降序取 5 条、键位与列表模式均不变；右移一格后光标贴近 pane 右边界时续写文字会被裁切，由 `.term-ghost` 的 `overflow: hidden` 兜住，不额外做换行（会破坏与终端网格的对齐）。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块）；本轮未改 Rust，`cargo test` 不受影响。实机请确认：切到幽灵文字后，续写部分紧接光标右侧一格、颜色明显区别于已输入命令。

## 2026-11-12 命令历史提示方式改为可配置：列表弹窗 / 幽灵文字二选一

- 背景/动机：两种提示形态各有取舍（列表能看到多条候选及频度但会覆盖少量输出；幽灵文字不遮挡但一次只显示一条），用户要求在设置里自行选择用哪种，而不是由代码定死。
- 关键改动点：
  1. `src/config.rs`：`AppConfig` 新增 `history_hint_mode`（`list` / `ghost`，默认 `list`）；`sanitize()` 把未知值收敛为 `list`；`to_commented_yaml()` 增加带注释的 `historyHintMode` 项，旧 config.yaml 缺字段由 `#[serde(default)]` 补默认值。
  2. `frontend/src/stores/configStore.ts`：`AppConfig` / `DEFAULT_CONFIG` 同步该字段（`"list" | "ghost"`），沿用既有 deep watch 防抖落盘；`frontend/src/components/SettingsPage.vue` 终端分组新增「命令历史提示方式」下拉（候选列表 / 幽灵文字）。
  3. `frontend/src/components/TerminalCanvas.vue`：恢复幽灵文字渲染（`.term-ghost*` 样式、字号/字距响应式镜像），与列表弹窗并存；`hintMode` 由配置计算，模板 `v-if` / `v-else-if` 二选一渲染。`updateHintPos()` 一次算好两套位置（列表按空间翻转、幽灵贴光标格），`watch(hintMode)` 让已打开的候选在切换设置时立即按新方式落位；候选查询、按频度降序取 5 条及全部键位由两种模式共用。
- 约束与权衡：默认 `list`，与上一轮选定的列表样式一致；切换设置即时生效，无需重启或新建会话。两种模式共用同一份 `suggestions` / `sugIndex`，切换时选中项与输入缓冲都不丢。配置只影响展示形态，不改变候选来源、shell 隔离与排序规则。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块 / 5.17s）；`cargo test --no-default-features` 47 passed、1 ignored（含 `config::tests` 的默认值 / 非法值 / 模板反序列化断言）；IDE 诊断 0 条。实机请确认：设置页切换后，输入 ≥2 字符立刻呈现对应形态，键位操作一致。

## 2026-11-12 命令历史提示恢复列表弹窗：按使用频度降序固定展示 5 条

- 背景/动机：用户反馈 fish 风格幽灵文字（只在光标后叠半透明续写文本）观感仍不理想——看不到可选候选，也看不出哪条更常用；要求回到「最初的列表提示」形态，并按使用频度从高到低列 5 项。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. 删除幽灵文字实现（`ghostText` / `ghostPos` / `updateGhostPos()` 及 `.term-ghost*` 样式），以及仅为它引入的 `termFontPx` / `termGlyphSpacing` 响应式镜像；恢复 `SUGGEST_ROW_H` / `sugPos` / `updateSuggestPos()`：弹窗跟随光标、宽度按 pane 自适应（240~560px）、底部空间不足时翻到光标上方，快照变化时重新定位。
  2. 模板恢复 `.term-suggest` 列表：每条显示命令原文、`×执行次数` 徽标（≥5 次高亮，hover 说明「列表按此从高到低排序」）、单条删除按钮；底部显示 shell 类别与键位说明（补上现有的 `Alt+H` 取消）。
  3. `refreshSuggest()` 在 `history.suggest()` 结果上再显式按 `useCount` 降序排序（次数相同则最近执行的在前）并 `slice(0, 5)`，保证列表自上而下即「最常用 → 最少用」且固定 5 条；键盘交互沿用现有能力（`Alt+J/K` 或 `↑↓` 选择、`Alt+L` 或 `→` 采用、`Alt+Enter` 执行、`Alt+H` 取消、`Delete` 删除），未回退功能。
- 约束与权衡：列表弹窗会重新覆盖少量终端输出，这是为「一次看到 5 条候选及其频度」主动接受的取舍；沿用 78% 半透明背景（不加模糊）与向上翻转，尽量少遮挡。候选仍按当前 shell 类别严格过滤、同命令去重，频度排序只作用于已匹配候选，不改变前缀匹配语义。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块 / 3.60s、主包 203.52 kB / CSS 34.79 kB）；IDE 诊断 0 条。本轮未改 Rust，`cargo test` 不受影响。实机请确认：输入 ≥2 字符弹出最多 5 条、次数自上而下递减、光标在底部时弹窗翻到上方。

## 2026-11-12 缩放/最大化后 `ls -l` 结果消失：把 alacritty 变高时的「历史回拉」推回去

- 现象：执行 `ls -l` → 连按回车 → 滚轮缩放 → 最大化/还原，终端里 `ls -l` 的输出消失（光标偶尔错乱但会自行恢复）。
- 取证（`SCREEN_AFTER_RESIZE` / `SCREEN_AFTER_REPAINT` 埋点）：变高时 `SCREEN_AFTER_RESIZE` 里仍有 `total 3553` 与整段 `ls` 输出，紧接着的 `SCREEN_AFTER_REPAINT` 只剩提示符块——内容是**被 ConPTY 的整屏重绘抹掉的**。
- 根因：alacritty `Grid::grow_lines` 在行数变多时会把 `min(历史行数, 新增行数)` 行从 scrollback **回拉**进可见区并下移光标；ConPTY 没有这个语义（它的缓冲区在缩小时已丢掉这些行，变高后只重绘自己剩下的内容）。于是回拉出来的历史先显示、~16ms 后被重绘覆盖，观感就是「命令结果没了」；回拉还让光标先下移再被 CUP 拉回，造成偶发错乱。
- 改动（`src/terminal/mod.rs`）：`TermState::resize` 在变高前按 `grow_lines` 的规则算出回拉量 `min(新增行数, 历史行数)`，resize 后用 SU（`CSI n S`，主屏会真正滚进 scrollback）把同等行数推回历史，再补一个 CUP 让光标跟随内容上移。可见区因此保持 ConPTY 的**顶对齐**语义：内容停在原位、空白补在底部，历史仍可滚动查看。
- 验证：新增 `resize_grow_keeps_screen_top_anchored`（3 行屏 → 6 行，断言历史行数不变、光标位置不变、原有行内容原位、新增行为空白）；`cargo test` 47 passed。真实 ConPTY 探针按缩放序列重放：变高前后光标行保持一致（`132×41 → 239×71` 都是 `cursor_y=36`），`stray_rows=0`。

## 2026-11-12 缩放后光标错乱续查：加屏幕内容摘要埋点，定位脏字符产生环节

- 现有结论（按新日志复核）：
  - 最新一轮（仅最大化/还原，2 次 `MAX_TOGGLE`、3 次 `RESIZE_CMD`）后端状态干净：`RESIZE_GRID` 后 ConPTY 整屏重绘（帧长与 `rows×~70B` 吻合，说明每行都被重画），`AFTER` 光标与 ConPTY 的 CUP 一致，`SNAP_SIZE_MISMATCH` 未触发。
  - 缩放那轮（11:19）留下的证据：缩到 `50×15` 后 ConPTY 先发一帧**旧尺寸**定位 `\e[18;11H`（0-based 行 17、列 10），我们的 grid 只有 15 行 → 被 clamp 到 `(14,10)`；随后整屏重绘才把光标放回 `(14,2)`。说明「旧尺寸帧晚于新尺寸 grid」这一形态会真实发生，且会短暂污染光标坐标（DSR 应答随之失真）。
  - 真实 ConPTY 探针按日志尺寸序列（`132×41 → 239×71 → 49×14 → 199×55 …`，含 `ls -la` 长行、250ms 节奏、DSR 应答写回）重放，`stray_rows=0`，无法复现脏字符——说明缺的是实机才有的交互时序，需实机日志定位。
- 改动（临时埋点，定位后删除）：
  1. `src/terminal/mod.rs`：新增 `TermState::screen_digest()`，输出非空行的 `行号|文本`（`>` 标光标行，单行截断 60 字）。
  2. `src/session/local.rs`：应用 resize 后记 `SCREEN_AFTER_RESIZE`，并在随后第一桶输出处理完再记 `SCREEN_AFTER_REPAINT`，用于判断脏字符是「我们 reflow 残留」还是「ConPTY 重绘自带」。
- 验证：`cargo check` 0 warning；`cargo test` 47 passed。

## 2026-11-12 滚轮缩放后再切窗口大小光标错位：尺寸对齐方向反转（几何为准，后端跟随）

- 现象：Ctrl+滚轮缩放字号后，再最大化/还原窗口，光标位置乱掉（提示符只占上半屏、光标停在半空）。
- 取证：
  - `cursor-trace.log`：`WIN_RESIZED w=181 h=25`（窗口被临时缩到极小）之后恢复到 `1920×1030`，但**没有对应的 `RESIZE_CMD`**——后端 grid 一直停在 `74×21`，画布却按新窗口渲染。
  - 真实 ConPTY 探针按日志中的缩放尺寸序列（`132×41 → 239×71 → 49×14 → 199×55 …`）跑完整轮次，Rust 侧 `cursor` 始终落在 `$` 行，term 模型自洽——问题不在字节解析。
- 根因：前端 `session-output` 处理器把「前端行数」改回后端快照的旧行数（`rows = payload.rows`），方向反了：一旦某次 `resize_session` 没送达（窗口瞬态过小导致测量被跳过、或落在 80ms 防抖窗口内被丢弃），后端永远不会被告知新尺寸，前端也被拉回旧尺寸 → 内容只占上半屏、光标停在半空。
- 改动（`frontend/src/components/TerminalCanvas.vue`）：快照到达时若后端 `cols/rows` 与前端几何算出的值不一致，改为调用 `scheduleResize()` 重新下发 `resize_session`（80ms 防抖、幂等），并记 `SNAP_SIZE_MISMATCH` 诊断。
- 验证：`npx vue-tsc --noEmit` 通过。实机复测请在设置页打开「诊断记录」开关，复现后 `cursor-trace.log` 里应能看到 `SNAP_SIZE_MISMATCH` 与随后的 `RESIZE_CMD`。

## 2026-11-12 切换最大化/还原后多出 `$` 行：resize 与字节解析统一到 term_task 同序执行

- 现象：Git Bash 连按回车后，来回切换最大化/还原几次，屏底会多出 2 个 `$` 提示符行。
- 取证（`C:\Users\buxiangkun\.myterm\cursor-trace.log`）：每次 resize 后 ConPTY 立即整屏重绘，其中一帧末尾停在 `cy=32 cx=118`——行列恰好是**中间尺寸**（不是最终 132×39）的右下角。说明该帧被按另一套尺寸解析了，之后 readline 的 SIGWINCH 重绘从这个错误位置补画提示符。
- 根因：resize 被拆到两个线程、两个时刻——`SessionRegistry::resize`（command 线程）先调 `master.resize`，ConPTY 随即按新尺寸重绘并吐出帧；Term grid 的 `resize` 却要等 term_task 下一个 16ms tick 才执行。两者之间到达的重绘帧因此可能按旧/新尺寸错配解析，光标被放到错误行；`try_recv` 一次应用多个中间尺寸时更明显（窗口动画 → 多次 SIGWINCH）。
- 改动：
  1. `src/session/local.rs`：PTY `master` 从 `SessionHandle` 移入 term_task（唯一持有者）；tick 内顺序改为「先 drain + 解析已缓冲字节（必为旧尺寸下产生）→ 再合并 resize 请求只取最后一个 → `master.resize` 后 `st.resize`」。删除 select 分支里的「立即 resize」，避免绕过字节序解析。
  2. `src/session/mod.rs`：`SessionHandle` 去掉 `master` 字段；`resize()` 只投递 `resize_tx`（错误上报随之移除，PTY 失败仅记 warn）。
  3. `src/session/ssh.rs`：占位句柄同步去掉 `master: None`。
- 效果：ConPTY 的重绘帧只可能由我们的 `master.resize` 触发，而 grid 尺寸在同一 tick 紧随其后更新，因此「帧的尺寸」与「解析时的 grid 尺寸」必然一致；中间尺寸不再下发给 ConPTY，重绘次数也减少。
- 验证：`cargo check --no-default-features` 0 warning；`cargo test --no-default-features` 47 passed；真实 ConPTY 探针（`probe_gitbash_enter_and_resize`，已补上 DSR 应答写回以对齐生产路径）3 轮 37↔39 行切换后屏幕仍是稳定的 `空行 + 提示符 + $` 结构，无多余 `$`。待实机确认。

## 2026-11-12 Git Bash 光标乱跳定案：删除 ConPTY 字节流归一化，输出原样交给 alacritty

- 现象：Git Bash 连按回车后，切换窗口最大化/还原，光标会乱跳；提示符之间的空行「时有时无」。
- 取证（真实 ConPTY 探针，`terminal::probe_gitbash_enter_and_resize`，`#[ignore]`）：
  - 归一化开启：启动与连续回车时光标正确，但**最大化/恢复后光标落在最后一个 `$` 下方 N 行**（N=屏上提示符个数），恢复后不回正；
  - 归一化关闭：起始终态、连续回车、最大化、恢复四阶段光标**始终落在最后一个 `$` 行**，内容与位置完全自洽。
- 根因：提示符前的空行是 Git Bash 默认 PS1 自带的真实输出（`D:\Programs\Git\etc\profile.d\git-prompt.sh` 第 13/35 行 `PS1="$PS1"'\n'`），ConPTY 的坐标（CUP）也是按「有空行」的模型给出的。此前在字节层删换行、再按累计 `shift` 改写 CUP，使「我们的网格布局」与「ConPTY 坐标系」永久错位；只要某类帧没被识别（无带参 CUP、`\n` 前是 `\e[?25l`、resize 后被 `just_resized` 抑制），偏移就随提示符数量累积 → 光标乱跳、空行忽有忽无。
- 改动：
  1. `src/terminal/mod.rs`：删除 `StartupStrip` 及其全部启发式（`is_conpty_redraw`、`prompt_leading_lf_positions`、`has_param_cup`、CUP 行号改写、跳换行、shift/budget/just_resized），`feed_bytes` 只剩「诊断日志 → `parser.advance` → 清屏兜底」；标配 `resize()` 不再碰归一化状态；文件 1964 → 954 行，相关单测一并删除。
  2. `src/session/local.rs`：删除本地会话的 `enable_startup_crlf_strip()` 调用。
- 取舍：提示符之间会出现 Git Bash 自身自带的空行（与在真实 Git Bash 窗口中一致）。若希望去掉，需要改用户 `PS1`（删除其中两处 `'\n'`），而不是在终端层改写字节流。
- 验证：`cargo check --no-default-features` 0 error 0 warning；`cargo test --no-default-features` 47 passed；探针四阶段光标均为 `(2,2)/(2,11)/(2,11)/(2,11)`。

## 2026-11-12 双击最大化「先超出屏幕再缩回」定案：启动窗口按显示器工作区夹取

- 现象：双击标题栏最大化后，像先放大超出屏幕、再缩回一点。
- 取证（`cursor-trace.log` 的 Rust 侧 `WIN_RESIZED`）：最大化终态 1920×1030（= 工作区），还原态 1750×1093——**比屏幕高 1080 还高 13px**，每个动作只有一个终态尺寸，无二次改尺寸；Win32 采样 928ms 也无过渡帧。
- 根因：初始窗口（`1400×900` 逻辑，125% → 1750×1125，系统已裁到 1093）本就在屏幕之外，最大化时宽度增大、高度反而缩短 → 视觉上的「放大后缩一下」。
- 改动：`src/main.rs` setup 内按当前显示器 `work_area()` 夹取窗口尺寸（留 60px 余量）并居中，命中时写 `WIN_CLAMP` 日志；`tauri.conf.json` 初始高度 900 → 820。
- 验证：`cargo check` 通过；待实机双击最大化确认高度不再回缩。

## 2026-11-12 双击最大化后「缩一下」：toggleMaximize 改为按真实状态显式 maximize/unmaximize

- 现象：双击标题栏最大化时，视觉上「先放到最大、又缩一点、再全屏」。
- 分析：`toggleMaximize()` 依赖后端当前状态决定方向；状态滞后（如刚结束原生拖拽、贴边吸附后）时会先执行还原再执行最大化，表现为放大后回缩一次。
- 改动（`frontend/src/components/TitleBar.vue`）：
  1. `toggleMax()` 改为先 `isMaximized()` 取真实状态，再显式 `maximize()` / `unmaximize()`，避免来回切换；
  2. 诊断补强：新增 `MAX_TOGGLE from=` / `MAX_DONE isMax=`，`onResized` 记录 `WIN_RESIZED w/h/max`——若日志里出现「先变大再变小」两组尺寸，即为窗口真的被二次改变；若只有一组单调变化，则属于 Windows 11 对无边框窗口的最大化动画本身。
- 验证：`vue-tsc --noEmit` 通过，`npm run build` 通过（4.08s）。

## 2026-11-12 标题栏拖拽改回系统原生 startDragging（手动 setPosition 降级为兜底）

- 背景/动机：手动 `setPosition` 逐帧驱动窗口「拖不跳但发涩」，用户质疑为何不用通用方案。
- 关键发现：`startDragging()` 当初「不生效」的真实原因是项目缺 Tauri 2 capabilities（IPC 被静默拒绝，见「Tauri 图标不显示」条目），该文件后来已补齐（`capabilities/default.json` 含 `core:window:allow-start-dragging`），原生方案其实早已可用。
- 改动（`frontend/src/components/TitleBar.vue`）：
  1. `onDragStart` 改为调用 `getCurrentWindow().startDragging()`：Windows 下即 `ReleaseCapture + WM_NCLBUTTONDOWN(HTCAPTION)`，窗口移动、贴边吸附、最大化拖拽还原由系统处理，**零逐帧 IPC**，抖动/卡顿/自激震荡问题一并消失；
  2. 原手动实现收拢为 `beginManualDrag()`，仅在 `startDragging()` reject 时兜底（保留屏幕绝对坐标 + 不等待回执的修正）；
  3. 移除手动路径作为主路径后 `DRAG_START` 标记 `native`，新增 `DRAG_NATIVE_ERR`（兜底触发时才出现）；
  4. 双击标题栏最大化/还原改为在 `onDragStart` 内自行判定（两次 mousedown <300ms、位移 <8px）并直接调 `toggleMax()`，并移除根节点的 `@dblclick`——`startDragging()` 的原生移动循环会抢走鼠标捕获，`dblclick` 不保证送达；保留根 `@dblclick` 会与自判重复触发导致「翻了两次等于没翻」。
- 验证：`vue-tsc --noEmit` 通过，`npm run build` 通过（3.78s / 4.14s）。实机：dev 下直接拖动标题栏即可，双击最大化、滚轮缩放、菜单与窗口按钮的 `@mousedown.stop` 均不受影响。

## 2026-11-12 标题栏拖拽跳动根治：位移改用屏幕绝对坐标（消除自激震荡）

- 背景/动机：上一版改用物理像素 + 真实 DPR 后仍有拖拽跳动。
- 根因：位移基准用的是 `e.clientX/clientY`（**相对视口**）。窗口由我们自己 `setPosition` 移动，光标相对窗口的位置会反向变化：窗口落后一帧 → client 变大 → 下一帧按放大量回拉 → 窗口追上 → client 变小 …… 与 rAF/IPC 延迟叠加形成自激震荡，即肉眼看到的跳动。距离拉长后震荡幅度更明显，与此前「拖越远晃越大」的现象同源。
- 改动（`frontend/src/components/TitleBar.vue`）：
  1. 新增 `dragStartScreen`，位移改取 `MouseEvent.screenX/screenY`（屏幕绝对坐标，**不随窗口自身移动变化**）之差 × `devicePixelRatio`，目标位置 = 按下时窗口物理位置 + 该位移；
  2. 删除已无用的 `dragStartMouse`；
  3. 诊断补强（仍由「诊断日志」开关门控，默认关闭，零常态开销）：`DRAG_START` 增加 `screen=`/`max=`；`DRAG_MOVE` 记录 `screen/target/win/lag`；新增 `DRAG_ACK`（setPosition 回执后的目标与实际位置差）、`DRAG_ERR`、`DRAG_END`。此前 `DRAG_START/DRAG_MOVE/WIN_MOVED` 已存在，但缺少「目标 vs 实际」的滞后量，无法区分是坐标算错还是 IPC 滞后。
- 验证：`vue-tsc --noEmit` 通过（exit=0），`npm run build` 通过。实机复测方式：设置页开启「诊断日志」→ 重启应用 → 拖拽标题栏 → 查看 `%APPDATA%\com.myterm.app\cursor-trace.log`，`DRAG_MOVE` 的 `target` 应随 mouse 单调平移、`lag` 稳定在个位数~几十像素且不来回变号。

## 2026-11-11 标题栏拖拽「拖得越远晃动越剧烈」根治：物理像素 + 浏览器真实 DPR

- 背景/动机：上一轮去掉 mousedown 内 await 后，「拖不动 / 起点闪动」消失，但出现新现象——拖得越远晃动越剧烈。
- 根因：上一轮用 `w.scaleFactor()` 把 `outerPosition()`（物理）除成逻辑坐标，再用 `setPosition(LogicalPosition)`；而 `setPosition` 内部 DPI 换算因子未必等于 `w.scaleFactor()`（多屏/不同 DPI 时尤其），导致每帧移动量都偏小，误差随拖拽距离**线性累积** → 越远越晃。
- 改动（`frontend/src/components/TitleBar.vue`）：
  1. 全程改用**物理像素**：`winPos` 直接存 `outerPosition()` 的物理值，`onMoved` 也存物理值，`dragStartWin` 取物理基准。
  2. 鼠标位移用**浏览器真实 DPR**（`window.devicePixelRatio`，与 `outerPosition` 同坐标系）换算物理像素，彻底不再使用 `w.scaleFactor()`。
  3. `setPosition` 改回 `PhysicalPosition`。移除 `scaleFactor` 变量及其在 onMounted/onResized 的赋值。
- 效果：窗口位移 = 起点物理位置 + 鼠标物理位移，与光标 1:1 跟手，**无累积误差**，远近都平稳。
- 验证：`vue-tsc --noEmit` 通过（exit=0）。实机请确认：长距离拖拽不再晃动，多屏不同 DPI 下仍跟手。

## 2026-11-11 标题栏拖拽「拖不动 / 起点闪动」根治：移除 mousedown 内 await + 改用 LogicalPosition

- 背景/动机：上一轮用 mouse 事件 + setPosition 自管拖拽后，用户反馈「要么拖拽不动，要么闪动」，体验极差。
- 根因（同一处）：`onDragStart` 是 async 且在 mousedown 里 `await getCurrentWindow().outerPosition()`——
  - 该 await 偶发抛错/变慢 → 后续 `addEventListener` 不执行 → 监听器加不上（表现为「拖不动」）；
  - 即使成功，await 延迟让窗口起点跳变（表现为「闪动」）。
  - 另：`* scaleFactor` 手动把 CSS 差换算物理像素，易产生亚像素取整抖动。
- 改动（`frontend/src/components/TitleBar.vue`）：
  1. 用 `getCurrentWindow().onMoved(...)` 持续缓存窗口逻辑坐标 `winPos`（物理 / scaleFactor），`onUnmounted` 反注册监听。
  2. `onDragStart` 改为同步：直接取 `winPos` 作基准、同步 `addEventListener`，**彻底去掉 mousedown 内的 await**。
  3. 全程改用 `LogicalPosition`：CSS px 差直接累加，`setPosition` 由 Tauri 统一做 DPI 取整，消除亚像素抖动。
  4. 保留 rAF 节流（每帧一次 setPosition）与拖拽时关闭 backdrop-filter（`.titlebar.dragging`）等已有消闪措施。
- 约束：Tauri 的 `startDragging()` / `data-tauri-drag-region` 在本机环境仍不生效，故维持手动 setPosition 方案；`onMoved` 在拖拽中也会触发，但基准用按下瞬间缓存的 `dragStartWin`，不读 winPos，故无反馈回路。
- 验证：`vue-tsc --noEmit` 通过（exit=0）。实机请确认：标题栏任意空白处（含命令中心两侧）按下即拖、起点不跳、拖动平滑。

## 2026-11-11 标题栏拖拽闪动修复：拖拽时关闭 backdrop-filter + rAF 节流

- 背景/动机：标题栏改用 mouse 事件 + setPosition 自管拖拽（Tauri 原生 startDragging 在本环境失效）后，拖拽时窗口「闪动」。
- 根因：`.titlebar` 的 `backdrop-filter: blur(12px)` + 半透明背景；窗口经 setPosition 移动（非系统原生拖拽）时，Chromium 每帧重采样模糊背后的终端内容，叠加每帧发起多次 setPosition（IPC 堆积）导致抖动/闪烁；且 mousedown 未 preventDefault，可能触发原生选区/拖拽 ghost。
- 改动（`frontend/src/components/TitleBar.vue`）：
  1. 拖拽期间给 `.titlebar` 加 `.dragging` 类：`backdrop-filter` 置 none、背景改 `var(--bg-panel)` 不透明实底，松手恢复毛玻璃——消除重采样闪烁。
  2. `onDragMove` 用 `requestAnimationFrame` 合并一帧内多次 mousemove，每帧只发一次 setPosition，减少 IPC 堆积与抖动。
  3. `onDragStart` 中 `e.preventDefault()`，阻止原生选区/拖拽 ghost。
  4. 坐标逻辑（物理像素 + scaleFactor）本身正确，保留；新增 `titlebarEl` ref 用于切换类。
- 验证：`vue-tsc --noEmit` 通过（exit=0）。

## 2026-11-11 诊断日志改为配置项门控（enableDiagnostics，默认关闭）

- 背景/动机：前端 `ct()`（cursorTrace 黑匣子）此前**无条件常开**，每秒 `trace_batch` 推后端，即使不调试也持续产生开销与日志；用户要求诊断日志应由配置项控制——需要时才开、不需要时关闭。
- 改动：
  - `frontend/src/cursorTrace.ts`：新增模块级 `enabled` 开关与 `setTraceEnabled(v)`；`ct()` 在 `!enabled` 时直接 return（不入队、不 IPC、零开销）。
  - `frontend/src/stores/configStore.ts`：`AppConfig` 增加 `enableDiagnostics: boolean`（默认 false）；引入 `setTraceEnabled`，在 `load()` 加载配置时同步，并加独立 watch 让开关改动实时生效。
  - `frontend/src/components/SettingsPage.vue`：终端设置区新增「诊断日志（光标跟踪黑匣子）」开关，附用途说明与导出提示。
  - `src/config.rs`：`AppConfig` 增加 `enable_diagnostics: bool`（Default=false）；`to_commented_yaml()` 增加带注释的 `enableDiagnostics` 项，保证配置文件里带该项说明。
- 约束：开启后行为同前（光标/缩放/快照等事件入队、每秒落盘、终端右键「导出光标诊断日志」可用）；关闭时为纯 no-op。Rust 侧 `#[serde(default)]` 缺字段自动补 false，旧 config.yaml 升级无碍。
- 验证：`vue-tsc --noEmit` 通过（exit=0）；`cargo check` 通过（exit=0）。

## 2026-11-11 历史提示改 fish 风格半透明幽灵文字（去掉遮挡的浮动弹窗）

- 背景/动机：用户反馈命令历史前缀补全的浮动弹窗（`.term-suggest`）在光标位于底部时会遮挡上方输出，且「弹窗」形态不够像 ctrl+r 的轻量搜索。需求：半透明提示、不弹窗、光标在底部也不遮挡；`Alt+Enter` 直接执行、`Alt+H/J/K/L` 选择、只是不再弹窗。
- 根因/旧实现：`.term-suggest` 是跟随光标浮在画布上的绝对定位列表（最多 5 条），`updateSuggestPos` 计算框高并翻转到光标上方，但仍在画布坐标系内覆盖输出。
- 改动（`frontend/src/components/TerminalCanvas.vue`）：
  1. 删除浮动弹窗与 `updateSuggestPos`/`sugPos`/`SUGGEST_ROW_H`，改为光标后「幽灵文字」：`ghostText` 计算当前候选 `command.slice(lineBuf.length)`（尚未输入的后半段），以半透明叠在光标格右侧（`.term-ghost`，`pointer-events:none`、`color-mix(fg 45%)`），不画框、不占空间、绝不遮挡其它输出。
  2. 触发条件不变：输入 ≥2 字符即按前缀过滤（`refreshSuggest`），候选保留 5 条供循环切换。
  3. 键盘：`Alt+J`/`Alt+K`（及 `↑↓`）在候选间循环切换、`Alt+L`/`→` 补全采用、`Alt+Enter` 采用并执行、`Alt+H` 取消当前提示（保留已输入内容）、`Delete` 从历史删除；`Esc`/`Ctrl+C` 原有清空行逻辑仍收起提示。
  4. 位置随光标/滚动实时更新（`updateGhostPos` 在 `session-output` 快照变化时调用）；alt-screen 或回看历史（`display_offset>0`）时收起。
  5. 字号/字距响应式镜像 `termFontPx`/`termGlyphSpacing`（cellW/cellH/fontPx 为 let，不触发 Vue 重渲），缩放时幽灵文字与终端对齐；多余 `shellLabel` 引入移除。
- 约束：仍是「输入即提示」而非显式 Ctrl+R 模式（按用户选择）；半透明续写文字与已输入部分由终端画布自身渲染拼接，宽字符/换行等边界与旧弹窗一致。
- 验证：`vue-tsc --noEmit` 通过（exit=0）。实机请确认：底部输入时幽灵文字不遮挡、Alt+JK 切换、Alt+L/→ 补全、Alt+Enter 执行、Alt+H 取消。

## 2026-11-11 标题栏空白区无法拖拽：CommandCenter 根容器误拦 mousedown

- 背景/动机：标题栏改为 mouse 事件 + `setPosition` 自管拖拽后，用户反馈命令中心两侧的空白区（红框区域）按住拖不动。
- 根因：两处空白都落在 `.tb-center`（`flex:1` 占满标题栏中段）内部，其根节点原有 `@mousedown.stop`（当初为防止点搜索框触发拖拽而加），把冒泡到 `.titlebar` 的 mousedown 全部拦掉。
- 改动（`frontend/src/components/CommandCenter.vue`）：`@mousedown.stop` 从根容器收窄到搜索框 `.cc-box` 本身；根节点只保留 `@dblclick.stop`。搜索框仍不触发拖拽、可正常聚焦，两侧空白放行冒泡 → 拖拽生效。
- 验证：`vue-tsc --noEmit` 通过。

## 2026-11-11 光标乱跳（日志二次定位）：中间光标小帧提前清掉 just_resized 致重绘漏抑制

- 背景/动机：第一轮按 `just_resized` 标记抑制 resize 重绘后，用户复测仍错乱并又给了 `cursor-trace.log`。日志第二次 resize（1384x892，行 264 `RESIZE_GRID` 设 `just_resized=true`）序列：`265` 先到一帧纯光标切换 `\e[?25l\e[?25h`（非重绘、prompt_n=0），`268` 才到 ls 整屏重绘 `\e[H Downloads...`。旧逻辑「遇到首个非重绘帧即清 `just_resized`」，被 `265` 那帧纯光标小帧过早清掉标记，导致 `268` 重绘帧未受抑制 → `NORM prompt_n=5` → `CUP_REWRITE 43;3H -> 38;3H shift=5`，光标被顶到倒数第 6 行（cy=37）。第一次/第三次 resize 因重绘帧紧跟 `RESIZE_GRID` 到达、无中间帧，所以没触发——这也解释了「时好时坏、偏移量随 resize 次数漂移」。
- 根因：`just_resized` 的清除条件太宽泛（任意非重绘帧都清），而 resize 与重绘帧之间常夹着光标显示/隐藏（`\e[?25h`）、DSR 应答等无关小帧。
- 关键改动（`src/terminal/mod.rs` `feed_bytes`）：
  1. `suppress = self.startup.just_resized && is_repaint;` —— 抑制**只针对整屏重绘帧**，真实新提示符帧（`is_repaint=false`）不被抑制，仍照常归一化（避免「空回车后下移一行」回归）。
  2. `prompt_n` 不再被 `suppress` 清零（仅 `adjust`/`strip_lf`/`reopen` 受 `suppress` 门控），以便用真实 `prompt_n` 判定。
  3. 清除 `just_resized` 的条件收紧为「真实新提示符帧」：`if just_resized && prompt_frame && !is_repaint`。纯光标帧、整屏重绘帧都不解除标记，重绘序列结束、首个真实提示符出现才恢复归一化。
- 验证：`cargo test --no-default-features` **73 passed / 0 failed**。新增回归 `resize_repaint_suppressed_through_intervening_cursor_frame`：先喂纯光标帧（断言标记仍在），再喂 ls 重绘帧，断言 `active` 不激活、CUP 原样渲染（带 shift=5 时仍落在第 10 行而非被减到第 5 行）。原有 `gitbash_empty_enter_keeps_prompts_contiguous` 等仍过，证明真实提示符归一化未回归。`cargo check` 通过。**实机 ConPTY 多次最大化/恢复切换仍建议用户再复测一次**。

## 2026-11-11 光标乱跳（日志定位）：resize 后 ls 重绘被误判为提示符帧、用累计 shift 改写 CUP

- 背景/动机：用户按上一轮方案加了 `cursor-trace.log` 黑匣子并提供了实机日志。日志直接抓到了 bug：切换最大化/恢复（`WINDOW_RESIZE`→`RESIZE_CMD`→`RESIZE_GRID`）后，ConPTY 按新宽度整屏重绘 `ls` 目录列表（`\e[H` 开头 + 绝对 CUP），该帧被 `prompt_leading_lf_positions` 误判为提示符帧（`prompt_n=1`），重新激活归一化窗口，于是 `CUP_REWRITE 38;3H -> 37;3H shift=1` 把列表与光标的绝对行号整体上移。而 `shift` 在多次提示符帧里跨帧累加（日志里 1→2），所以光标会被顶到「倒数第二行、倒数第 4~5 行」，且偏移量不固定——与用户描述完全吻合。前端 `SNAP` 与后端 `AFTER` 每帧一致，证明问题纯在后端 grid 光标被改写，非前后端不同步。
- 根因：归一化窗口仅靠 `prompt_n>0`（含 `ESC[<SGR>m\r\n` 的程序输出）或 `redraw` 重激活，缺少上下文判别。resize 后 ConPTY 的整屏重绘帧（以 `\e[H` 开头、无 ED、含 SGR+CRLF 前导 + 绝对 CUP）与真实新提示符（空回车后，不以 `\e[H` 开头）形态相似，被同样归一化；但其 CUP 已是 ConPTY 为新布局算好的正确坐标，套用陈旧/累计 shift 必然错位。此前的 `done` 闩锁方案会过度抑制（连 `clear`/空回车重绘也禁掉，5 个既有测试失败），故改用 resize 上下文判别。
- 关键改动点（`src/terminal/mod.rs`）：
  1. `StartupStrip` 新增 `just_resized: bool`（默认 false）。`resize()` 里在清零 `shift/active/budget` 的同时置 `just_resized=true`。
  2. `feed_bytes` 新增 `suppress = self.startup.just_resized`：suppress 时 `prompt_n` 强制为 0、`adjust`/`strip_lf` 强制为 false，**整帧不归一化**，ConPTY 的整屏重绘原样渲染。
  3. 帧末清理标记：仅当本帧**不是**「以 `\e[H` 开头且无 ED」的整屏重绘帧（`is_repaint`）时才把 `just_resized` 清回 false；即连续多帧重绘都被抑制，直到首个真实提示符/普通输出帧出现再恢复正常归一化。
  4. 诊断日志 `NORM` 行新增 `repaint`、`AFTER` 行新增 `suppress`，便于后续定位。
- 约束与权衡：真实新提示符（空回车后）不以 `\e[H` 开头、且未经历 resize（`just_resized=false`），仍照常归一化，故「按回车后往下串 1 行」的旧问题不回归；`clear`/`cls` 重绘（带 ED，走 `redraw` 分支）也不受影响。仅抑制「resize 后紧跟的 `\e[H` 整屏重绘」，正是用户复现路径。
- 验证：`cargo test --no-default-features` **72 passed / 0 failed**（新增 2 个回归测试：`ls_redraw_after_resize_is_not_normalized` 设 `just_resized` 后断言 CUP 原样渲染不偏移；`resize_repaint_keeps_just_resized_flag_until_normal_frame` 验证多帧重绘抑制与标记清除时机）。`cargo check` 通过。**实机 ConPTY 复测待用户确认**（日志已证明路径，但真机最大化/恢复多次仍建议复测一次）。

## 2026-11-11 诊断日志改为「启动即落盘」（用户反馈 .myterm 下找不到文件）

- 背景/动机：用户反馈 `C:\Users\buxiangkun\.myterm` 下没有 `cursor-trace.log`。排查发现两个叠加原因：① 运行中的 `myterm` 进程启动于 17:35，早于 Rust 诊断代码编译，旧二进制没有 `dump_cursor_trace` 命令与新右键菜单；② 上一版设计**必须手动点「导出光标诊断」才写文件**，用户只发现光标错了、不会额外去点按钮，且应用未重启时连按钮都不存在。
- 关键改动点：
  1. `src/cursor_trace.rs`：`State` 从「纯内存缓冲」升级为「内存环形缓冲 + 实时文件句柄」；新增 `init(app)` 在 `main.rs` 的 `setup` 最前面调用，**应用启动即在数据目录创建/清空 `cursor-trace.log` 并写入表头**；`push_raw` 每条事件 `writeln! + flush` 实时追加（write-through）。新增 `cursor_trace_path()` 命令返回绝对路径。
  2. `frontend/src/cursorTrace.ts`：前端事件除攒本地数组外，每秒最多一次 `trace_batch` 批量同步到后端实时文件；`markCursorIssue()` 改为**自动导出**（不再要求再点一次按钮），并在控制台打印文件路径；导出只推增量避免重复行与并发竞态。
  3. 移除 `markCursorIssue` 里重复的即时事件与并发 flush；导出/标记都走单一路径。
- 约束与权衡：实时追加会有极少量文件 IO（只在关键事件，纯文本包不记，正常每秒几十行以内），定位后可随诊断模块一起删除；`dump_cursor_trace` 仍保留，作用改为把前后端合并按时间排序后**重写**同一文件（更便于阅读），不再是唯一落盘途径。
- 验证：`cargo check` 0 warning；`cargo test --no-default-features` 70 passed / 0 failed；`npm run build`（vue-tsc + vite）通过。**必须重启 `npm run tauri dev`**（Rust 改动需重编译）；启动后无需任何操作即可在 `~/.myterm/cursor-trace.log` 看到含 3 行表头文件，这是判断诊断代码是否生效的最快办法。

## 2026-11-11 新增光标诊断黑匣子（上一轮修复后 Git Bash 仍错乱，改为先取真实字节流证据）

- 背景/动机：上一轮的 3 个根因修复（DSR 应答回写、跨帧 shift 收敛、resize 顺序）单测全绿但**实机仍复现**。停止继续静态推理，改为采集可关联的真实时序证据：用户描述「发现时位置已经错了」，说明需要能标记时刻并向前回溯，而不是事后截图。
- 关键改动点：
  1. `src/cursor_trace.rs`（新增）：内存环形缓冲 8000 行，前后端事件统一 `<epoch_ms> <来源> <事件>` 时间线；`escape()` 把 PTY 字节转成可读转义（`\e[3;3H\r\n`）。命令 `trace_batch`（前端批量推）、`trace_event`（即时 USER_MARK）、`dump_cursor_trace`（按时间数值排序写入 `~/.myterm/cursor-trace.log` 并返回路径）。零常态 IPC：前端攒本地数组，导出时才推送。
  2. 后端埋点：`feed_bytes` 记录 `PTY_IN`（原始包 + 包前光标）、`NORM`（归一化判定/shift/active）、`CUP_REWRITE`（原行→改写行 + shift）、`AFTER`（包后光标/视口/历史）；`resize()` 记 `RESIZE_GRID`；`registry.resize` 记 `RESIZE_CMD`；DSR 应答写回记 `REPLY_WRITE`。**只记含 ESC 或换行的包**，纯文本输出不记。`TermState` 加 `trace_id`（本地/SSH 会话创建时设置）区分多 tab。
  3. 前端 `frontend/src/cursorTrace.ts`（新增）+ `TerminalCanvas.vue` 埋点：`MOUNT/UNMOUNT`、`WINDOW_RESIZE`、`RO_CALLBACK`、`FIT`（含 w/h/cellH/dpr）、`RESIZE_SCHEDULE` / `RESIZE_SUPPRESSED` / `RESIZE_SENT`、`ZOOM`、`SNAP`（仅光标/视口/行数变化时记）。
  4. 终端右键菜单新增两项：**「标记光标异常（诊断）」**（写 `USER_MARK` 锚点）、**「导出光标诊断日志」**（合并落盘）。同时移除旧的每秒刷屏 `[term-diag]` / `[term-fit]` 控制台日志。
- 使用流程：`npm run tauri dev` → 打开 Git Bash → 满屏输出 + 几次回车 → 反复最大化/恢复、切主题页再回来 → **一旦发现光标位置错了立刻点右键「标记光标异常」** → 点「导出光标诊断日志」→ 控制台打印文件路径，把 `cursor-trace.log` 发回分析。日志里 `USER_MARK` 之前几百毫秒的 `PTY_IN/CUP_REWRITE/RESIZE_*/SNAP` 就能还原光标是怎么被搬走的。
- 约束与权衡：诊断模块是**临时工具**，定位后可整体删除；缓冲上限 8000 行、只在关键事件记录，正常操作几乎无开销；日志含 PTY 原始输出片段（可能有命令内容），仅本地落盘不上传。
- 验证：`cargo test --no-default-features` 70 passed / 0 failed（新增 3 个诊断模块单测）；`cargo check` 0 warning；`npm run build`（vue-tsc + vite）通过。实机日志待用户采集。

## 2026-11-11 定案：Git Bash 光标随机乱跳（DSR 应答丢失 + 跨帧 shift 污染 + resize 顺序反了）

- 背景/动机：用户长期反馈 Git Bash 光标「一会儿倒数第二行、一会儿倒数第 4~5 行」「没找到触发方式、发现时已经错了」，最大化/恢复、切主题重挂载后必现。翻阅 `AICHANGELOG` 发现此前十余次修复（首行空白、CUP 归一化、回车下串行、clear 重绘、重挂载抑制 resize、位图/行数对齐）**全部集中在前端 resize 时序与字节流归一化本身**，反复打补丁未触及两处架构级根因。
- 真实根因（3 个，均在后端，互相叠加）：
  1. **终端应答从未写回 PTY（主因）**：`TermState` 用 `Term::new(..., VoidListener)`，`VoidListener::send_event` 是空实现。alacritty 收到 `ESC[6n` 会把 `\x1b[行;列R` 作为 `Event::PtyWrite` 发出，应由宿主写回 PTY；MyTerm 直接丢弃。Git Bash 的 readline 在换行 / 重绘 / resize 后靠 DSR 查询光标位置，拿不到应答只能按猜测重绘提示符 → 光标随机落在倒数几行，且「发现时位置已经错了」（异步、无固定触发动作）。
  2. **`StartupStrip.shift` 跨帧累积污染任意 CUP（偏移量不固定的成因）**：`feed_bytes` 旧条件 `adjust = active || shift > 0`，只要 shift 非零，**任意包**（普通彩色输出、用户程序自己的 `ESC[行;列H`、ConPTY 整屏重绘）里的所有 CUP 都被减去这个陈旧偏移；而 shift 只在无参归位 `ESC[H` 时清零，Git Bash 提示符帧用带参 CUP 不清零。整屏重绘会为屏上**每个**历史提示符重发一次前导换行，shift 每次重绘翻倍累积 → 光标被顶到倒数第 2/4/5 行，偏移量随会话时长/重绘次数漂移。`resize()` 也完全没清 shift，窗口尺寸变了旧偏移仍生效。
  3. **resize 与 PTY 字节解析顺序反了（最大化/恢复必错的确定性成因）**：`registry.resize()` 先 `master.resize()`（shell 收 SIGWINCH 立刻按新尺寸整屏重绘、发出绝对定位 CUP）再投递 `resize_tx`；而 `term_task` 的 tick 里是**先 `feed_bytes` 再 `st.resize()`**，重绘帧按【旧尺寸】grid 解析，光标被 clamp/错位。
- 关键改动点：
  1. `src/terminal/mod.rs`：新增 `PtyReplies`（实现 `EventListener`，`Arc<Mutex<Vec<u8>>>` 收集 `Event::PtyWrite`），`TermState` 从 `Term<VoidListener>` 改为 `Term<PtyReplies>` 并暴露 `take_pty_replies()`；`build_full_buffer` 签名同步。
  2. `src/session/local.rs` / `src/session/ssh.rs`：`term_task` 每 tick 取走应答写回 PTY / SSH channel（DSR、DA 等），本地侧带 `log::debug`；同时把 `st.resize()` 排到 `feed_bytes()` **之前**。
  3. `src/terminal/mod.rs` 归一化收敛：`resize()` 清零 `shift` / `active` / `budget`；`reset_after_clear()` 清零 `shift`（保留 active，否则 clear 后首行空白回归）；整屏重绘帧（同帧 ≥2 个提示符前导换行）归零 shift；`adjust` 收紧为「仅启动窗口 / 提示符帧 / 清屏重绘帧」，普通帧的 CUP 原样交给 alacritty。
  4. `frontend/src/components/TerminalCanvas.vue`：移除三处掩盖症状的兜底——`draw()` 里光标越界 clamp 到末行并自动 `scrollToPrompt()`、收到快照时「display_offset 由 0 变正就 `term_scroll_to(0)`」、以及每秒刷屏的 `[term-diag]` / 行数差异诊断日志。这些会在 resize/重绘瞬态主动搬动视口，是二次扰动源。
- 约束与权衡：shift 仍跨帧累计（ConPTY 的 CUP 行号按「未吞换行」的累计布局递增，不能改成纯帧内），但只在布局重置事件（resize / clear / 整屏重绘）失效，且不再套用到非归一化帧。前端只保留低频 `[term-fit] resize` / `[term-lifecycle]` 日志。DSR 应答写回是标准终端行为，对 CMD/PowerShell/SSH 同样有益（无副作用）。
- 验证：`cargo test --no-default-features` **67 passed / 0 failed**（新增 5 个回归测试：DSR 光标位置应答、DA 应答、resize 清零 shift、普通 CUP 帧不被陈旧 shift 改写、整屏重绘归零 shift）；顺手修复历史遗留的过期断言 `config::tests::commented_yaml_is_parseable`（paste 默认值改为多组合键后写死单组合）。`cargo check` 与 `npm run build`（vue-tsc 0 错误）通过。`cargo clippy` 因用户正运行 `tauri dev` 占用 `libresource.a` 未能完成（非代码问题）。**实机 ConPTY 复测待用户确认**。

## 2026-11-10 修复独立设置页切主题重挂载后光标错位（重挂载首帧发了毁灭性 resize）

- 背景/动机：用户报告 gitbash 满屏输出 + 2 次回车，在独立设置页切主题、返回后光标「跑到倒数第二个提示符」。关键区分：**通过搜索框（命令面板）快速改主题没问题，只有走独立设置页（卸载+重挂载终端组件）才复现**——直接把根因锁定在前端组件生命周期，而非主题/resize 本身（搜索框切主题同样走 palette 但组件不卸载就正常）。
- 真实根因：独立设置页使终端组件卸载再重挂载。`onMounted` 首帧 `fitCanvas(bodyEl.getBoundingClientRect())` 在设置页刚关闭、布局未稳时可能测到**异常/偏小尺寸**，`changed=true`；而 `createRequested` 是**模块级变量**（会话已存在仍为 `true`），于是走 `scheduleResize()` 发出 `resize_session`，把后端 grid **临时缩到极小**。alacritty 在缩小时把内容挤入 scrollback（`history` 3→6）、把光标 `clamp` 上移；随后 `ResizeObserver` 用稳定尺寸再 resize 回来，但光标未完全复位。诊断日志证实返回后 `cy=39 off=0 history=6 atBottom=false`（正常应为 `cy=41 off=0`），且 `fRows=bRows=42`——**排除了「前后端行数差 1 行」假设**，确属 resize 扰动后端光标位置。`display_offset` 始终为 0（光标可见只是位置偏上），故搜索框切主题（不发 resize）一切正常。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：
  1. `fitCanvas` 增加 `sendResize` 参数（默认 `true`）。`onMounted` **首帧**与**字体加载回调**改传 `sendResize=false`：会话尺寸本就一致，先只建立 canvas 尺寸/行列、重绘，不向后端发 `resize_session`，避免瞬态尺寸触发毁灭性 resize；真正的尺寸变化仍由布局稳定后的 `ResizeObserver` / 窗口缩放判定。首次创建会话不受影响（`changed` 时若 `!createRequested` 仍 `requestCreate()`）。
  2. 此前已加、保留的辅助修复（仍有益、不与本修复冲突）：
     - `fitCanvas` 行数 `nr` 优先采用后端真实 `snapshot.rows`，几何估算仅作无快照回退；canvas 位图高度精确为 `rows*cellH*dpr`（消除底部空白）。
     - `listen("session-output")` 同步 `rows = snapshot.rows`；`display_offset` 被错置为非 0 且重挂载前在底部时自动 `term_scroll_to(0)` 滚回。
     - `draw()` 光标段 `display_offset===0` 且 `cy` 越界时 clamp 到末行并滚底。
  3. 临时诊断日志（**确认回归修复后移除**）：`draw()` 每秒打印 `[term-diag]`（`fRows/bRows/cy/off/history/atBottom` 等）；`fitCanvas` 在几何行数与 `snapshot.rows` 差 1 时打印 `[TerminalCanvas] 行数差异`（本次复现未触发，佐证非行数差）。
- 约束与权衡：仅重挂载首帧与字体回调不发 resize，其它路径（ResizeObserver、窗口缩放、行号宽度变化）仍正常发 resize；`createRequested`/`snapshot`/`cols`/`rows` 等模块级状态在重挂载时保留，保证对齐。本修复从根上避免「重挂载→resize→光标偏移」链路，不再依赖后端 resize 时序或光标兜底。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块、主包 `200.81 kB`）；IDE 诊断 0 条；本轮未改 Rust，`cargo test` / `cargo clippy` 不受影响。

## 2026-11-10 新增 `Alt+L` 切换行号、`Alt+T` 切换时间戳全局快捷键

- 背景/动机：用户要求用 `Alt+L` 开关左侧行号、`Alt+T` 开关时间戳显示（这两个是 `AppConfig` 已有的 `showLineNumbers` / `showTimestamps` 字段，设置页 / 标题栏菜单 / 命令面板都能改，但缺专属快捷键）。
- 关键改动点（`frontend/src/App.vue` 的 `onGlobalShortcut`）：在 `newTerminal` 分支后新增一块——仅当 `e.altKey && !ctrl && !shift && !meta` 时，按 `e.code` 判断：`KeyL` 切换 `cfg.config.showLineNumbers`、`KeyT` 切换 `cfg.config.showTimestamps`，均 `preventDefault + stopPropagation` 并 `return`。
- 约束与权衡：用 `e.code`（`KeyL`/`KeyT`）而非 `e.key`，兼容不同键盘布局 / 输入法；限定「仅 Alt」修饰，避免与 `Ctrl+Shift+T`（新建终端）等冲突；放在 typing-target 短路之后，故终端聚焦时生效、命令中心输入框聚焦时不抢键。改动直接写 `cfg.config.xxx`，由 `configStore` 的 `watch(config, {deep:true})` 自动防抖落盘（`set_config`），终端 `TerminalCanvas.vue` 已 watch 这两个字段即时重绘，无需额外接线。这两个快捷键是硬编码、未进 `ShortcutConfig`，因此不可在设置页改键、也不会出现在命令中心轮换提示里——如后续需要可配置，再纳入 `ShortcutConfig` 体系。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块、主包 `200.81 kB` / CSS `34.68 kB`）；IDE 诊断 0 条；本轮未改 Rust，`cargo test` / `cargo clippy` 结果不受影响。

## 2026-11-10 修正：搜索结果仅给「无自身快捷键」的项加 `Alt+N`，命令项不再叠加

- 背景/动机：上一条给搜索框前 9 项无差别加了 `Alt+1..9`，用户指出太粗暴——像 `Alt+N` 新建这种命令项本身已有全局快捷键，不该再叠加 `Alt+1` 之类的序号键（既重复又可能与全局键冲突）。
- 关键改动点（均 `frontend/src/components/CommandCenter.vue`）：
  1. `ResultItem` 新增 `isCommand?: boolean`；push 命令项时置 `isCommand: true`。
  2. 热键分配改为只遍历「非命令项」按顺序给 `Alt+1..9`：命令项（`isCommand`）跳过，继续保留其原有 `hint`（真实全局快捷键）；主机 / 会话 / 历史这些没有自身快捷键的项才拿到 `Alt+N` 徽章与触发能力。
  3. `onKeydown` 的 `Alt+Digit` 分支改为按「实际分配了 hotkey 的项」取对应项（`results.value.filter(it => it.hotkey)[idx]`），保证按下的 `Alt+N` 与界面上显示的 `Alt+N` 徽章指向同一项，不会错位到未显示徽章的命令项。
- 约束与权衡：命令项的 `hint`（如 `Alt+N` 新建、`Ctrl+Shift+P` 命令面板）原样显示，不再额外显示列表序号键；无快捷键项（主机/会话/历史）按它们在结果中的出现次序依次获得 `Alt+1..9`，最多 9 个；仍用 `Alt` 修饰避免与查询输入冲突、用 `e.code` 兼容不同键盘布局。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块、主包 `200.52 kB` / CSS `34.68 kB`）；IDE 诊断 0 条；本轮未改 Rust。

## 2026-11-10 命令中心搜索结果每一项加 `Alt+1..9` 快速触发键

- 背景/动机：用户希望搜索框（命令中心）列出来的所有选项都「给加一个快捷键」，而不是只能用 ↑↓ 选中再回车。命令项本就有全局快捷键 hint（如 `Ctrl+Shift+P`），但主机 / 会话 / 历史项没有可触发它们的快捷键。
- 关键改动点（均在 `frontend/src/components/CommandCenter.vue`）：
  1. `ResultItem` 接口新增 `hotkey?: string` 字段。
  2. `results` 计算属性在返回前给前 9 项统一分配 `Alt+1`…`Alt+9`（`list.forEach((it,i)=>{ if(i<9) it.hotkey = \`Alt+${i+1}\` })`），命令项的原有 `hint`（真实全局快捷键）仍保留。
  3. `onKeydown` 新增分支：`e.altKey && /^Digit[1-9]$/.test(e.code)` 时 `preventDefault` 并直接 `runItem(results.value[idx])`（用 `e.code` 而非 `e.key` 以兼容不同键盘布局 / 输入法）。数字键不裸用，避免与查询输入（如搜 `192.168`）冲突。
  4. 模板在每项右侧渲染 `<span class="cc-item-hotkey" v-if="it.hotkey">{{ it.hotkey }}</span>`，样式 `.cc-item-hotkey` 复用键帽观感（小号 nerd 字体、描边、面板底色）。
- 约束与权衡：热键用 `Alt` 修饰（不干扰输入框），故搜索时仍可正常输入含数字的关键字；前 9 项才有 `Alt+N`（与下拉可见区匹配），第 9 项之后仍只能 ↑↓+Enter；`Alt+数字` 在个别桌面环境可能被系统占用（如切换工作区），若冲突可后续改 `Ctrl+` 或 `Alt+Shift+`，但 `Ctrl+数字` 在 WebView 外可能被浏览器/系统强占，当前取 `Alt` 折中；命令项同时显示其真实 hint 与 `Alt+N`，视觉上略多但语义清晰（全局快捷键 + 列表内快速键）。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块、主包 `200.47 kB` / CSS `34.68 kB`）；IDE 诊断 0 条；本轮未改 Rust，`cargo test` / `cargo clippy` 结果不受影响。

## 2026-11-10 修复 `Ctrl+,` 打开设置页不生效、提示里逗号被吞

- 背景/动机：用户发现提示里 `Ctrl+,` 打开设置页的逗号被吃掉（显示成 `Ctrl+`），且真按 `Ctrl+,` 也打不开设置页。
- 根因：配置 `shortcuts.openSettings` 默认是 `"Ctrl+,"`，而项目把逗号同时用作「多组合分隔符」与「按键本身」——默认配置里 `newTerminal: "Ctrl+Shift+T,Alt+N"` 等多组合也用逗号分隔。`shortcuts.ts` 的 `comboMatches` 与 `statusTips.ts` 的 `buildAppTips` 都直接 `raw.split(",")`，于是 `"Ctrl+,"` 被拆成 `["Ctrl+", ""]`：匹配时只剩 `"Ctrl+"`（与真实按键 `"Ctrl+,"` 永不等），提示渲染则丢失逗号。
- 关键改动点：
  1. `frontend/src/shortcuts.ts`：`KEY_NAMES` 增加 `",": "Comma"`，让 `eventCombo` 把物理逗号键归一为 `"Comma"`，与组合分隔逗号区分；新增 `export const splitCombos()`，先 `combo.replace(/\+,/g, "+Comma")` 把「组合内的键逗号」改写占位，再按逗号切分，避免误把 `"Ctrl+,"` 当多组合分隔；`comboMatches` 改用它。
  2. `frontend/src/statusTips.ts`：`buildAppTips` 改用 `splitCombos` 拆分多组合；新增本地 `displayCombo()`，归一化后再把 `"Comma"` 还原成 `","`，使提示仍显示用户熟悉的 `Ctrl+,`。
  3. 不动默认值 `openSettings: "Ctrl+,"`：因 `mergeShortcuts` 也用逗号分隔多组合，改默认值为 `"Ctrl+Comma"` 会让旧配置合并时被拼成 `"Ctrl+,,Ctrl+Comma"`；保持原值 + 解析层保护即可兼容新旧配置。
- 约束与权衡：仅「组合内键逗号」被处理，多组合分隔符仍是逗号（与 `mergeShortcuts`、既有配置一致，无回归）；`Ctrl+,` 现在能正常打开设置页，命令中心/命令面板的快捷键提示也能正确显示逗号；其它含逗号的快捷键（如 `newTerminal` 的 `Alt+N`）解析不受影响。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块、主包 `200.20 kB` / CSS `34.45 kB`）；IDE 诊断 0 条；本轮未改 Rust，`cargo test` / `cargo clippy` 结果不受影响。

## 2026-11-10 提示加「提供方」前导词，按当前 shell 显示专用键位

- 背景/动机：用户觉得去掉前缀后分不清快捷键由谁提供，希望恢复一个前导词：标明这是 shell 给的还是工具给的——工具（MyTerm）提供不写前缀，shell 提供则写明具体 shell（Bash / Zsh / PowerShell / CMD 等）。
- 关键改动点：
  1. `frontend/src/statusTips.ts`：把 `StatusTip.source`（`"Bash" | "MyTerm"`）升级为 `provider: string`，语义变为「胶囊前导词」；新增 `ShellKind` 类型与 `normalizeShell()`（把 host 的 `shell` 字段 / `local-` 后缀归一化为 bash / zsh / powershell / cmd / fish / none）。`buildStatusTips()` 改为按 `shellKind` 过滤：只保留 `provider` 与当前会话 shell 匹配的那组提示（bash 会话只看 Bash 提示、PowerShell 会话只看 PowerShell 提示……），无会话时仅 MyTerm。
  2. 新增 17 条专用提示：`ZSH_TIPS`（4 条，标 `Zsh`，侧重与 bash 行为不同者如 `Ctrl+U` 删整行、`Alt+Q` 暂存当前行）、`POWERSHELL_TIPS`（6 条，标 `PowerShell`，PSReadLine / 控制台键如 `F2/F3/F7/F8/Alt+F7`）、`CMD_TIPS`（7 条，标 `CMD`，DOSKEY 键如 `F1/F2/F3/F7/F8/Esc/Alt+F7`）；与原有 34 条 `Bash` 提示合并进 `ALL_SHELL_TIPS`。`MyTerm` 提示保持 `provider: "MyTerm"`，始终显示。
  3. `frontend/src/components/CommandCenter.vue`：`bashFriendly` 的布尔判定改为 `shellKind`（`session.allHosts` 读 `host.shell`，回退到 `hostId` 的 `local-` 后缀；远端 SSH 无 shell 字段默认按 bash）；模板在键帽前插入 `<span class="cc-provider" v-if="tip.provider !== 'MyTerm'">{{ tip.provider }}</span>`，即工具提供不显示前缀、shell 提供显名；补 `.cc-provider` 样式（小标签，与键帽区分）；`tipTitle` 与池变更比对改用 `provider`。
- 约束与权衡：前导词只在 shell 提示出现，MyTerm 提示（如 `Ctrl+Shift+P` 呼出命令面板）胶囊内不加前缀，但 tooltip 仍写 `MyTerm · …`；同一物理键在不同 shell 行为不同（如 `Ctrl+U`：Bash 删到行首、Zsh 删整行）靠 `shellKind` 过滤各自只在本 shell 会话出现，不会混淆；远端 SSH 前端无法获知真实 shell，统一按 bash 显示（如需更准，需后端在 session-list 回传 shell 字段）；`fish` 暂未补专用数据，`normalizeShell` 归到 `fish` 时 `providerOf` 返回空，仅显示 MyTerm 提示。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块、主包 `200.15 kB` / CSS `34.45 kB`）；IDE 诊断 0 条；本轮未改 Rust，`cargo test` / `cargo clippy` 结果不受影响。

## 2026-11-10 提示改为 30 秒切换、长文案自适应填满输入框

- 背景/动机：用户要求提示切换间隔改成 30 秒，文案多说几个字、尽量占满输入框又不要超出，并去掉前面固定的 `MyTerm` / `Bash` 来源词。
- 关键改动点：
  1. `frontend/src/components/CommandCenter.vue`：轮换间隔由「2.5~4.5 分钟随机」改为固定 `TIP_HOLD_MS = 30_000`，淡入淡出仍 240ms；移除 `.cc-source` 来源标签及样式，胶囊里只留放大镜 + 键帽 + 说明。
  2. `frontend/src/statusTips.ts`：每条提示新增 `long` 展开文案（34 条 Bash/Readline + 11 条 MyTerm 全部补齐，约 20 字），保留 `text` 作为窄窗口降级、`detail` 用于 tooltip；新增 `tipTextCandidates()` 输出按长度降序的候选（long → text+detail → text）。
  3. 宽度自适应：`CommandCenter.vue` 用 `canvas.measureText` 配合文案区 `getComputedStyle` 的字体，按 `.cc-text` 实际可用宽度挑「能完整放下的最长一条」，尽量占满且不溢出；`.cc-text` 改为 `flex:1`，`text-overflow: ellipsis` 只作极端窄宽度兜底。窗口/侧栏变化（`ResizeObserver`）、字体加载完成（`document.fonts.ready`）、提示切换（`watch(tip)`）时重算；首帧先填完整文案，下一帧再按宽度精调，避免空白闪烁。
  4. tooltip 仍保留 `source · scene | 完整说明`，去掉的只是胶囊内固定前缀；`StatusTip.source` 字段继续用于提示池分组与池变更比对。
- 约束与权衡：30 秒为固定间隔（不再随机抖动），一轮 43 条约 21.5 分钟；文案是静态三级候选，不是按像素逐字填充，键帽特别长的条目在窄窗口会降级到精简文案（不截断、不溢出）；`canvas.measureText` 依赖 WebView 字体度量，字体加载完成后会重算一次。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块、主包 `196.94 kB` / CSS `34.26 kB`）；IDE 诊断 0 条；本轮未改 Rust，`cargo test` / `cargo clippy` 结果不受影响。

## 2026-11-10 快捷键弱提示从底部状态栏移到标题栏命令中心（可当搜索框）

- 背景/动机：用户反馈提示放在底部状态栏观感不好，希望移到标题栏，做成类似 VS Code Command Center 的控件：平时轮换显示提示内容，点击后还能原地当搜索框使用。
- 关键改动点：
  1. 新增 `frontend/src/components/CommandCenter.vue`，挂在 `TitleBar.vue` 中间原本的空位（此前只有一句「标题栏不再放搜索框」注释）：
     - 静置态：纯 CSS 放大镜 + 来源标签 `Bash`/`MyTerm` + 键帽 + 说明，沿用 `statusTips.ts` 的洗牌轮换、2.5~4.5 分钟随机间隔、240ms 淡入淡出、悬停暂停、配置 hydrate 后同步、`prefers-reduced-motion` 降级；输入态暂停轮换。
     - 输入态：点击后原地变输入框，placeholder「搜索命令、主机、会话或历史…」；结果下拉 `<Teleport to="body">` + fixed 定位（避开 `.titlebar` 的 `backdrop-filter` 层叠上下文与 `.app-layout` 的 `contain` 裁剪），↑↓ 选择、Enter 执行、Esc / 点击外部收起。
     - 结果来源：命令（共享 `commands.ts` 的 `useCommandItems()`）、主机（`session.allHosts`，已有 tab 则激活、否则开新终端）、会话（`pane.openSessionTab`）、历史命令（有查询且有活动终端才出现，`write_session` 重执行）；首次打开按需 `history.ensureLoaded()`，启动期不读历史。
     - 焦点：mousedown 阶段记录打开前焦点（点击非可聚焦控件会先 blur，等到 click 只剩 body），Esc / 点击外部关闭时还给终端；执行结果后若命令未接管焦点再兜底恢复。
  2. 新增 `frontend/src/commands.ts`：把 `CommandPalette.vue` 内部 20 余条命令与 `run()` 抽成 `useCommandItems()`，命令面板与命令中心共用一份定义；`CommandPalette.vue` 删除本地定义、改用共享模块。
  3. `frontend/src/shortcuts.ts` 导出 `isTypingTarget()`（原在 App.vue 内定义却从未调用）；`App.vue` 的捕获阶段全局快捷键与 `CommandPalette.vue` 的 `Ctrl+Shift+P` 监听加输入元素短路，避免命令中心输入框里按 `Ctrl+B` / `Ctrl+Shift+F` / `Ctrl+Shift+P` 被抢走。命令面板自身输入框仍可用 `Ctrl+Shift+P` 关闭；终端 `.term-ime` 例外，快捷键照常生效。
  4. `TitleBar.vue`：中间插入 `<CommandCenter @activated="closeMenu" />`，左右块加 `flex:none` 保证不被挤压；`CommandCenter` 根节点 `@mousedown.stop` / `@dblclick.stop` 阻止 `startDragging()` 与双击最大化，输入框覆写 `user-select:text`。
  5. `StatusBar.vue` 还原为纯状态信息（编码 / 语言 / 活动会话 / 群发 / 主机数），移除上一版加在中间的提示区与轮换逻辑；`statusTips.ts` 数据源保留并改为标题栏使用。
- 约束与权衡：胶囊占标题栏中间，左右菜单与窗口按钮仍可拖动；窄窗口（≤600px）隐藏胶囊；搜索为纯 `includes` 匹配（与命令面板一致，未引入模糊搜索）；历史命令点击直接重执行（与命令历史面板一致），仅在有活动终端时出现。原命令面板保留 `Ctrl+Shift+P` 入口，两个入口共用命令定义但浮层独立。副作用：其它输入框（设置页 / 搜索面板等）里现在也不会触发全局快捷键，这是启用既有 `isTypingTarget` 判定后的预期行为。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 128 模块、主包 `193.57 kB` / CSS `34.31 kB`）；IDE 诊断 0 条；本轮未改 Rust，`cargo test` / `cargo clippy` 结果不受影响。

## 2026-11-10 底部状态栏新增定期轮换的快捷键弱提示

- 背景/动机：用户希望在底部状态栏弱提示常用命令/快捷键（Bash/Readline 光标移动、删除剪切粘贴、历史搜索与复用、历史扩展、进程控制、补全，以及 MyTerm 自身快捷键），类似跑马灯或停留一会儿再变换，几分钟换一次且间隔不必固定，体验友好。
- 方案选择：不用持续滚动的跑马灯——状态栏只有 24px 高，滚动文字更抢注意力且长文本难读。改为「一条静置 + 短促淡入淡出切换」：停留 2.5~4.5 分钟随机（避免整点变化的机械感），切换时淡出/淡入 240ms；提示池洗牌后逐条播放，一轮内每条恰好出现一次，播完重新洗牌，避免连续重复或长期漏看。
- 关键改动点：
  1. 新增 `frontend/src/statusTips.ts`：按用户清单整理 34 条 Bash/Readline 提示（精简文案用于单行显示，场景与完整注意事项放 title），并从 `configStore.config.shortcuts` 动态生成 11 条 MyTerm 提示（多组合只显示首个、其余放 title；空串禁用跳过），用户改键后提示立即跟着变。
  2. 准确性过滤：`occupiedCombos()` 收集应用已占用的组合键，动态过滤掉会被 MyTerm 拦截的 readline 提示——默认隐藏 `Ctrl+W 删光标前一词`（closeTab）与 `Ctrl+L 清屏（保留当前输入行）`（clearScreen 会清空回滚历史），用户把这两个组合从应用快捷键里移除后提示自动恢复。按活动会话 `hostId` 判断 bash 类（Git Bash / WSL / SSH），CMD、PowerShell 与无会话时只显示 MyTerm 提示，避免把 readline 提示用在非 bash 环境。
  3. `frontend/src/components/StatusBar.vue`：在左右确定信息之间插入 `flex:1` 的提示区（来源标签 `Bash` / `MyTerm` + 键帽 + 说明，长文本省略号）；左右块加 `flex:none` 保证不被挤压；窄窗口（≤640px）隐藏提示，`prefers-reduced-motion` 去掉过渡与淡入淡出。
  4. 交互与生命周期：悬停暂停轮换并恢复可见（方便读完）、点击手动换一条、页面隐藏时暂停计时；配置从后端 hydrate 完成或切换会话 shell 后重建提示池，失效的当前条立即替换；`onUnmounted` 清理定时器与事件监听。
- 约束与权衡：提示默认常驻、暂无设置开关（如需可在设置页加开关，需同步改 `AppConfig` / `src/config.rs`）；一行显示的是精简文案，完整注意事项（`stty -ixon`、Zsh 差异、历史扩展说明等）在 hover 的 title 里；一轮 43 条约 1.8~3.2 小时走完，符合「几分钟换一次」的弱提示节奏。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 124 模块、主包 `185.95 kB` / CSS `32.44 kB`）；IDE 诊断 0 条；本轮未改 Rust，`cargo test` / `cargo clippy` 结果不受影响。

## 2026-11-10 修复前端 `vite build` 内联 CSS 代理报错

- 背景/动机：接上一条验证中提到的构建失败——`npm --prefix ./frontend run build` 里 `vue-tsc` 通过后，`vite build` 报 `[vite:html-inline-proxy] Could not load .../index.html?html-proxy&inline-css&index=0.css ... No matching HTML proxy module found`，无法产出 `dist`。
- 根因：`frontend/index.html` 为「启动底色跟随主题」在 head 里放了一段内联 `<style>`。Vite 7.3.7（`frontend/package-lock.json` 锁定版本，配合原生 Rollup 4.64.0）会把内联 `<style>` 转成 `?html-proxy&inline-css&index=N.css` 代理模块，再在 load 阶段从 `htmlProxyMap` 取回；本环境取不到该模块，构建在 HTML 处理阶段中断。查 Vite 源码确认 `vite-ignore` 只对 `<script>`（`getScriptInfo`）生效，`<style>` 节点无条件走内联 CSS 代理，无法用属性跳过；lock 与实际安装版本一致，不是依赖漂移。
- 关键改动点（`frontend/index.html`）：去掉静态 `<style>` 标签，把同一段 `html,body{margin:0;padding:0;background:var(--bg-base, #11111b);overflow:hidden;}` 改为由原有内联启动脚本**同步注入**（`document.createElement("style")` + `textContent` + `document.head.appendChild`）。
  1. 注入放在 IIFE 末尾、`try/catch` 之外，即使 localStorage 读取失败也必定注入首帧样式；`--bg-base`、`colorScheme` 的设置逻辑与默认回退色 `#11111b` 完全不变。
  2. 样式仍在 head 内同步生效，首帧底色、原生窗口/WebView 底色与 `configStore` 主题 hydrate 的三层一致性不受影响；`tauri.conf.json` 的 `csp: null`，动态注入 `<style>` 不受 CSP 限制。
  3. 不再产生任何 Vite 内联 CSS 代理模块；未改 `vite.config.ts`、未升降级依赖，构建链路改动最小。
- 约束与权衡：首帧样式规则现在位于 JS 字符串里（可读性略降），改样式需同步改这段字符串；该写法针对 Vite 7.3.x + 原生 Rollup 的代理问题，后续若升级 Vite 修复可评估改回静态 `<style>`。
- 验证：`npm --prefix ./frontend run build` 通过（`vue-tsc` 0 错误、`vite build` 123 模块、主包 `179.99 kB` / CSS `31.55 kB`、`✓ built in 3.59s`）；检查 `frontend/dist/index.html` 确认内联启动脚本、`--bg-base`、`#11111b` 回退与动态样式注入均原样保留。本轮未改 Rust，上一条的 `cargo test` / `cargo clippy` 结果不受影响。

## 2026-11-10 修复 Git Bash 首次打开后按回车整体下移一行

- 背景/动机：用户截图反馈「启动后打开 gitbash，输入回车，整体往下串了 1 行」：顶部第 1 行空白、第一个提示符落在第 2/3 行、第 4 行又空白、第二个提示符落在第 5/6 行，光标停在 `(2,5)`，行号 1~6。
- 根因（临时真实 PTY 探针：`portable-pty` 起本机 `D:\Programs\Git\bin\bash.exe --login -i`，117×42，逐帧 dump 字节流 + 连续两轮空回车；探针跑完已删）：
  1. ConPTY 给**每个**提示符前都注入一个前导 `ESC[32m\r\n`，即每个提示符上方留 1 行空白；帧尾用带参 CUP 绝对定位光标，行号按「没吞换行」的累计布局递增：`ESC[3;3H` → `ESC[4;1H` / `ESC[6;3H` → `ESC[7;1H` / `ESC[9;3H`。空回车后的整屏重绘帧还会把屏上所有历史提示符各重画一遍（各自再带一个前导换行）。
  2. 启动归一化窗口在第一个提示符写入第 0 行后就收敛（`active=false`）；这些后续帧不带 `ESC[3J`，`is_conpty_redraw()` 不会重激活窗口，于是每次回车都重新带回 1 行空白。
  3. 原 CUP 处理末尾无条件 `shift = 0`，即使同帧修正了行号，累计偏移也被丢弃；后续帧的 CUP 无法减掉前面累计吞掉的换行数，内容/光标再次错开。
- 关键改动点（`src/terminal/mod.rs`）：
  1. 新增 `prompt_leading_lf_positions()`：收集帧内所有「带参 SGR + `\r\n`」中的 `\n` 下标（定长数组、零堆分配），排除 PS1 内部的无参 `ESC[m\r\n`；新增 `has_param_cup()` 识别带行列参数的绝对定位（区别于 `ESC[H` 无参归位）。
  2. `feed_bytes` 识别「含前导换行 + 带参 CUP + 非 ED2/ED3 清屏帧」的提示符/整屏重绘帧，逐帧临时重激活窗口并按位置精确吞掉每个 `\n`（不再要求光标在第 0 行、首行空白）；普通彩色输出、CMD/PowerShell 提示符、清屏帧都不命中护栏。
  3. 带参 CUP 处理后**不再清零** `shift`，只在无参归位 `ESC[H` 时清零；`shift` 语义改为「自最近一次归位以来累计吞掉的换行数」，与 ConPTY 逐帧递增的 CUP 行号对齐。
  4. 新增 2 个回归测试：`gitbash_empty_enter_keeps_prompts_contiguous`（按探针实测帧构造启动 + 连续两次空回车，断言三组提示符连续排在 0/1、2/3、4/5 行、光标 `(2,5)`、无幻影历史、行号从 1 起）与 `prompt_frame_detector_guards`（无参 SGR、清屏刷屏、普通彩色输出不被误吞）。
- 约束与权衡：识别依赖实测形态「带参 SGR 后紧跟 CRLF + 同帧带参 CUP」；自定义 PS1 若改成无参 SGR 起头或去掉绝对定位将不命中，此时退回原生 ConPTY 布局（顶部留空行，但内容不丢失）。SSH 会话 `enabled=false` 完全不参与；`shift` 持续累计到下一次 `ESC[H` 归位，清屏重绘帧的归位会清零，与既有 clear/cls 归一化一致。
- 验证：真实 PTY 探针复测两轮空回车，`cursor=(2,1)` → `(2,3)` → `(2,5)`、画面 1~6 行为提示符/`$`×3 组、`history_rows=0`、`display_offset=0`；`cargo test --no-default-features` 61 passed / 1 failed（唯一失败为既有断言过期 `config::tests::commented_yaml_is_parseable`，`paste` 默认值已改为多组合键，与本轮无关）；终端模块 35 个单测全通过；`cargo clippy --all-targets -- -D warnings` 通过。前端 `npm --prefix ./frontend run build` 报 Vite 7.3.7 `[vite:html-inline-proxy] No matching HTML proxy module found`（`index.html` 内联 CSS），本轮未修改任何前端文件（`git status` 仅 `src/terminal/mod.rs`），属既有构建环境问题，需单独处理。临时探针代码与输出文件已删除。

## 2026-11-10 修复 clear 后回滚历史未清理（视口首行仍显示上限+1 行号）

- 背景/动机：用户配置 `scrollbackLines=10000`，输出超过上限后执行 `clear`，10000 行以前的显示没被清掉，只是当前窗口重绘、光标回到视口顶端，且视口顶端行号仍从 10001 开始。
- 根因（用 `new_with_history(80,24,20)` 分步实证）：
  1. `src/terminal/mod.rs` 的字节流唯一入口 `feed_bytes` 把清 scrollback 完全交给 VT 字节里的 `CSI 3 J`；`alacritty_terminal` 的 `ED 2` 只把可见区滚进历史而不清历史，因此不发 ED3 的 `clear` 变体（`clear -x` / `tput clear` / 部分 TERM、远端）会原样保留 10000 行旧内容。
  2. 即使带 ED3，ConPTY 重绘帧是「`\e[2J\e[3J` + 24 组 `\e[K\r\n` + 归位」在**同一包**里：ED3 先把历史清到 0，随后光标位于屏底的 24 次 `\r\n` 又滚出一屏空白历史；`discard_startup_blank_history()` 只处理 `hist==1`，一整包产生的多行空白清不掉，`history_rows` 又回到上限。
  3. 历史没清 → `snapshot()` 的 `line_no = window_top + row + history_size + 1` 仍算出 `10000+1`，行号 gutter 显示 10001；`display_offset` 也没归零。
  4. 附带路径分叉：命令面板「清屏（发送 Ctrl+L）」直接 `write_session("\x0c")`，与终端快捷键/右键的 `clear_session` 不一致，也不清历史。
- 关键改动点：
  1. `src/terminal/mod.rs` 新增 `is_clear_redraw()`：识别「ED2/ED3 + ≥8 组 `\e[K\r\n` 逐行刷屏」的清屏重绘帧，不要求 ED3；条件特异，单独 ED2 不命中，标准 ED2 语义（内容滚进历史）不变。
  2. `feed_bytes` 包末识别到该帧时调用新增的 `reset_after_clear()`：`grid.clear_history()`（清掉 ED2 滚入的旧内容 + 刷屏产生的空白历史）、`line_times.clear()`、`prev_max_line_no=0`、置脏；`clear_screen()` 改为复用同一方法，UI 入口与字节流入口行为统一。
  3. `frontend/src/components/CommandPalette.vue`：清屏命令由 `sendToActive("\x0c")` 改为 `invoke("clear_session")`，文案改为「清屏（清空回滚历史）」，与 `TerminalCanvas.vue` 的快捷键/右键一致。
  4. 新增 4 个回归测试（输出超过小上限 20 行 + Git Bash/CMD/PowerShell 三种真实 ConPTY 帧 + 无 ED3 变体 + 单独 ED2 护栏），断言 `history_rows==0`、`display_offset==0`、首行 `line_no==1`。
- 约束与权衡：只兜底带「逐行刷屏」的清屏帧；纯 `\e[H\e[2J` 且无刷屏的远端 clear 仍按标准终端语义保留历史（护栏测试明确这一点）。`line_no` 仍是相对当前保留窗口的编号（最老历史恒为 1），不是会话累计行号 —— 用户看到「超过 10000 行还能滚到第一行」是编号错觉，scrollback 上限本身生效，本次未改。`clear_session` 路径不复刻 `TerminalCanvas.clearScreen()` 的 `lineBuf` 清理（命令面板打开时通常无未完成输入）。
- 验证：`cargo test` 59 passed / 1 failed（唯一失败为既有断言过期 `config::tests::commented_yaml_is_parseable`，`paste` 默认值已改为多组合键，与本次无关）；`cargo clippy --all-targets -- -D warnings` 通过；`npm --prefix ./frontend run build` 通过；IDE 诊断 0 条。未做实机 ConPTY 复测，需用 release 包在 10000 行配置下分别执行 `clear` / `cls` 与命令面板清屏复测。

## 2026-11-10 启动底色跟随主题：消除启动期黑/白闪屏

- 背景/动机：启动过程有 4 次互不一致的着色 —— 原生窗口/WebView 静态 `#1e1e1e`（`tauri.conf.json`）→ HTML 首帧回退 `#1e1e1e`（`index.html`）→ Vue 挂载时 `configStore` 同步 `apply()` 默认 mocha `#11111b` → `cfg.load()` 读完 `config.yaml` 才切到用户主题。选浅色 Latte 时会出现明显的黑→白闪，高对比度主题是 → 纯黑。
- 关键改动点：
  1. 新增 `frontend/src/bootTheme.ts`：`applyTheme()` 每次把「主题 id + `ui.base` + mode」写入 WebView localStorage（带 hex 校验，存储不可用时静默降级）；缓存只是首帧加速，权威来源仍是 `config.yaml`，`cfg.load()` 会回写校正。
  2. `frontend/index.html`：head 里加同步内联脚本（位于 Vite 注入的 module script / CSS link 之前），渲染前读取缓存并写 `--bg-base` 与 `color-scheme`；内联 style 回退色统一为默认主题 mocha 的 `#11111b`。
  3. `frontend/src/stores/configStore.ts`：store 初始 theme 从同一缓存读取，避免 Vue 挂载时的同步 `apply()` 把刚着好的底色覆盖回 mocha。
  4. `tauri.conf.json`：静态 `backgroundColor` 从 `#1e1e1e` 改为 `#11111b`，首次启动（无缓存）三层一致。
  5. `src/config.rs` 新增 `ConfigState::theme_id()` 与 `boot_background_color(theme_id)`（6 套主题 id → `ui.base` 映射，注释标明须与 `theme.ts` 同步）；`src/main.rs` 在 setup 读完 `config.yaml` 后用 `WebviewWindow::set_background_color(Some(Color))` 同步 window + webview 两层底色（Tauri 2.12 运行时 API，`Color` 支持 hex `FromStr`），失败只告警不阻断启动。
- 约束与权衡：Rust 侧 6 个色值是 `theme.ts` 的镜像，新增/改主题时需同步（只影响启动那一瞬，运行期仍以 `theme.ts` 为准）；缓存仅覆盖 WebView localStorage，若清空 WebView 数据或手改 `config.yaml`，首帧会先显示缓存色再被 `cfg.load()` 校正一次；运行时切换主题不同步原生窗口底色（页面不透明、不可见），下次启动生效。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 错误 + vite build）通过、`cargo clippy --all-targets -- -D warnings` 通过、IDE 诊断 0 条；`dist/index.html` 确认内联脚本位于 module script / CSS link 之前；`cargo test` 55 passed / 1 failed，唯一失败是既有断言过期 `config::tests::commented_yaml_is_parseable`（`paste` 默认值已改为多组合键，与本次改动无关）。未做实机启动观感验证，需用 release 包分别以 latte / high-contrast 主题重启复测。

## 2026-11-10 命令历史改延迟加载：启动只读主机/会话数据

- 背景/动机：用户明确「启动时先把主机列表读出来就行，不可能一打开就要补全提示」。此前 `App.vue` 的 onMounted 并行触发 `ensureLoaded()`，即使上一轮已把 5000 条高频集挪到 idle，启动仍会立刻发 `history_list`（500 条）并在随后空闲时段拉 `history_frequent`（5000 条）+ 同步建前缀树；而补全只可能是「用户开了终端并输入」之后的需求，历史面板也要用户主动点开。
- 关键改动点：
  1. `frontend/src/App.vue`：移除 `useCommandHistoryStore().ensureLoaded()` 及其 import。启动期保留 `cfg.load()`（主题/默认 shell 必需）、`initSessionSync()`（`host_list` + `list_sessions` + 事件订阅）、`take_open_directory`。
  2. `frontend/src/stores/commandHistoryStore.ts`：`ensureLoaded()` 改为幂等、返回 Promise、带 in-flight 去重（`loading`）、失败可重试（`loaded` 仅在成功后置位）；`history_list` 结果不再覆盖式赋值，按 `command+shell` 合并保留加载期间 `add` 写入的负 id 乐观条目；失败也用内存已有条目建树，保证补全可用。
  3. 触发点：`TerminalCanvas.vue` 的 `onMounted`（首个终端出现，与 PTY/字体初始化并行）→ 加载完成后 `refreshSuggest()` 重算候选，避免「用户先输入、历史后到」导致补全弹窗一直不出现；`CommandHistoryPanel.vue` setup（用户主动打开历史面板）；`add` / `suggest` 内部兜底 `void ensureLoaded()`。用户既不打开终端也不打开历史面板时，本进程完全不读历史库。
  4. `clear` / `remove` 串行化到 `ensureLoaded().then(...)`：延迟加载会放大「清空/删除后，迟到的 `history_list` 把界面回填」的竞态，排在加载之后执行可消除；`history_clear` / `history_remove` 的 IPC 一并排到其后。
  5. `history_frequent`（5000 条）仍只在首次成功加载后的空闲时段补建，触发点随 `ensureLoaded` 整体后移。
- 约束与权衡：首个终端刚出现、历史尚未返回时，用户极快输入并触发补全可能得到空候选（加载完成后会自动重算一次）；`clear` / `remove` 从同步执行改为微任务内执行，反馈有极小延迟；历史库读取失败时 `suggest` 每次按键都会重试（异常路径，未做退避）。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 错误 + vite build）通过，IDE 诊断 0 条；启动链路已无 `ensureLoaded()` 调用（仅 store 内部、`TerminalCanvas`、`CommandHistoryPanel` 保留）；Vite 把 `commandHistoryStore` 拆成 3.39 KB 独立 chunk，主 JS `182.59 → 179.55 KB`（gzip `65.50 → 64.24 KB`），启动期不再加载历史 store 代码。未做实机启动计时与交互回归，需用 release 包复测「首次补全 / 历史面板 / 清空删除」。

## 2026-11-09 首屏不可见组件改按需加载（缩小启动期主包）

- 背景/动机：进一步压缩首屏时间。此前 24 个 `.vue` 组件全部静态 import，生产产物是单个 264.36 KB JS + 83.34 KB CSS（CSS 为 render-blocking），启动时无论组件是否可见都要解析执行；而 `panelStore` 默认只有 `sessions` 面板 active、`mainPage=null`、`pane.root=null`，主区终端树、设置/主题页、6 个侧栏面板、群发栏/弹窗首屏根本不会挂载。
- 关键改动点：
  1. `frontend/src/components/SidePanel.vue`：`SessionPanel` 保持同步（唯一首屏面板），其余 6 个面板（QuickCommands / Search / SshKeys / Sftp / ResourceMonitor / CommandHistory）改 `defineAsyncComponent(() => import(...))`，模板不动。
  2. `frontend/src/components/MainArea.vue`：`SettingsPage`、`ThemePage`、`PaneView` 改异步；`PaneView` 的 chunk 连带包含 `TerminalCanvas.vue` / `BroadcastView.vue`（最重的一块终端绘制代码）与其 scoped CSS，首屏完全不加载。
  3. `frontend/src/App.vue`：`BroadcastBar`、`BroadcastTargetDialog` 改异步（原本就在 `v-if` 分支）。`CommandPalette`（Ctrl+Shift+P 全局 keydown 在自身 `onMounted` 注册）与 `NewHostDialog`（无条件挂载 + watch 预填表单）**保持同步**，避免异步化后快捷键失效 / 首次打开表单不回填；二者体积较小，重构收益不抵风险。
  4. 首屏 `v-show` 组件（TitleBar / ActivityBar / SidePanel / SplitBar / StatusBar / MainArea）保持同步：`v-show` 不阻止 mount，异步化仍会在首屏触发 loader，且会延迟 dock 拖拽广播与自绘滚动条初始化。
  5. 新增 `frontend/src/panelFocus.ts`：`selectPanel()` 只改 store，异步组件要等 chunk 解析 + Vue 挂载才存在，原先「打开面板后同步 dispatch `myterm:focus-search` / `myterm:focus-history`」必然早于监听注册而丢焦点。改为 `requestPanelFocus()` 同时 dispatch（已挂载路径）+ 留一条 2s TTL 的 pending 请求，`SearchPanel` / `CommandHistoryPanel` 的 `onMounted` 用 `takePanelFocus()` 补消费；`App.vue` 的 Ctrl+Shift+F 与 `CommandPalette` 的「搜索 / 历史」跳转统一走它。
  6. Vite 自动分 chunk，未改 `vite.config.ts`（默认 `base:'/'` 与 Tauri `frontendDist` 兼容，无需 manualChunks / CSP 调整）。
- 约束与权衡：首次切到某面板 / 首次打开终端会有一次本地 chunk 加载（本地协议，通常几十毫秒），未加 loading 占位与空闲预取（避免把解析开销搬回启动期）；`quick-command-triggered` 的 toast 在面板未挂载时仍会丢（现状即如此，命令发送由始终绑定的 `quickCommandStore` 完成，无功能回归）；`myterm:session-cwd` 已有 `setPendingCwdTarget/takePendingCwdTarget` 补偿，`SftpPanel` 首次打开需回归「面板关闭期间 cd」场景。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 0 错误 + vite build）通过，IDE 诊断 0 条。产物：主 JS `264.36 → 182.59 KB`（gzip `91.02 → 65.50 KB`）、阻塞渲染的主 CSS `83.34 → 31.55 KB`（gzip `10.89 → 5.01 KB`），拆出 12 个 JS chunk + 11 个 CSS chunk；`dist/index.html` 仍只引用入口 JS/CSS，无全量 modulepreload。未做实机启动计时，需用 release 包复测。

## 2026-11-09 启动速度优化：消除 setup 期外部进程探测与前端 IPC 瀑布

- 背景/动机：反馈启动偏慢。定位到两类主耗时：① `main.rs` 的 setup 主线程同步执行 `detect_local_shells()`，其中 Git Bash 判定走 `find_git_bash_path()` 全量探测，最坏会 spawn `where.exe`、2 次 `reg`、`powershell.exe Get-PSDrive` 并遍历盘符，PowerShell 冷启动常达数百毫秒～秒级，而 setup 返回前窗口无法显示；② 前端 `onMounted` 把 5+ 次 IPC 串成瀑布，启动期还全量拉 5000 条高频历史并在主线程同步建前缀树，`configStore` 读回配置后又整份写回磁盘。
- 关键改动点：
  1. `src/session/local.rs`：拆出 `find_git_bash_path_fast()`（仅 5 个标准安装路径 stat），启动期 `detect_local_shells()` 与 `shell_available("gitbash")` 只走快速版，零 spawn；命中即把绝对路径写入 seed 的 `exec_path`。全量探测改为 `detect_git_bash_path_slow()`，由后台 `detect_local_shells_deep` 触发并用 `OnceLock` 缓存结果，避免 `shell_command` 每次新建 Git Bash 终端都重复探测；`all_drive_roots()` 改为 A-Z 盘符 `Path::exists()`，去掉 PowerShell spawn。
  2. `src/session/mod.rs`：`seed_local_shells` 由 `or_insert_with` 改为允许后到的深度检测补齐已有条目中为空的 `exec_path`（原先不会覆盖）。
  3. `src/secrets.rs` 新增 `namespace()`（一次读盘 + AES 解密取出整个命名空间）；`hosts.rs::host_list`、`key_manager.rs::key_list`、`secrets.rs::credential_list` 由「每条记录重新读盘解密」改为一次解密后内存查表；`host_list` 空表直接返回，跳过 secrets 目录与主密钥初始化。
  4. `src/main.rs`：tokio runtime worker 固定 4（原按 CPU 核数创建十几个 OS 线程）；setup 注释明确「启动期禁止 spawn 外部进程」。
  5. `frontend/src/App.vue`：配置加载、命令历史加载、主机/会话同步、两个事件订阅并行发出；仅保留「配置就绪 + 订阅完成 → `take_open_directory`」这一必要依赖（默认 shell 影响新建终端），事件订阅不再排在多个 await 之后，同时消除漏事件窗口。
  6. `frontend/src/stores/configStore.ts`：hydrate 期间跳过 deep watch 触发的多余 `set_config` 写回，用 `await nextTick()` 精确解除标志，用户后续修改仍照常防抖落盘。
  7. `frontend/src/stores/commandHistoryStore.ts`：先用 `history_list` 500 条建一棵可用的小前缀树，5000 条高频集移到 `requestIdleCallback`（无则 `setTimeout`）补建，并与期间新增命令按 `shell+command` 去重合并，避免启动期大 JSON + 同步建树阻塞输入。
  8. 顺带按 `cargo clippy --all-targets -- -D warnings` 收敛 4 处 lint（含 `decode_wsl_output` 的 `as_chunks::<2>()`、PEB 读取的 `div_ceil`）。
- 约束与权衡：非标路径 Git Bash / WSL 发行版仍由后台任务经 `session-list` 补推，`initSessionSync` 保持「先 listen 再拉快照」的竞态保护；`OnceLock` 缓存 `None` 意味着同一进程内新装 Git 需重启才生效；高频补全集在空闲时段补齐前只有最近 500 条候选，最终集合不变；A-Z 盘符枚举不再区分 PSDrive Provider，但本地盘与网络映射盘同样覆盖。
- 验证：`cargo check`、`cargo clippy --all-targets -- -D warnings`、`npm --prefix ./frontend run build`（vue-tsc + vite build）均通过；未做实机冷启动计时，需在目标机用重新构建的 release 包复测。

## 2026-11-09 浅色主题配套修复：标题栏/根底色/悬停底色去硬编码

- 背景/动机：切到 Latte 后标题栏仍是暗色。
- 根因：`TitleBar.vue` 标题栏底色硬编码 `rgba(30, 30, 46, 0.85)`；更关键的是 `index.html` 里 `html,body` 写死 `background:#1e1e1e`，而标题栏是半透明的——透出的始终是这层固定深色，只改标题栏本身不够。
- 关键改动点：
  1. `index.html`：根底色改 `var(--bg-base, #1e1e1e)`（首帧未应用主题时仍回退深色）；
  2. `TitleBar.vue`：标题栏底色改 `color-mix(in srgb, var(--bg-panel) 85%, transparent)`，保持原有 85% 不透明度但跟随主题；
  3. `PaneView.vue` 标签 hover / 拖拽目标、`SearchPanel.vue` 结果行 hover 的硬编码 `#31324466` 统一改 `var(--hover)`。
- 验证：`npm run build` 通过。

## 2026-11-09 新增浅色主题 Catppuccin Latte

- 背景/动机：此前全部主题均为深色，白天/强光环境下阅读吃力。
- 关键改动点：
  1. `theme.ts`：`ThemePreset` 增加 `mode: "dark" | "light"` 与 `ui.hover`（列表行 hover 底色），5 个深色主题补 `mode`/`hover`；
  2. 新增 `latte` 主题（Catppuccin Latte）：Base `#eff1f5`、Text `#4c4f69`、强调 `#1e66f5`，含 16 色 ANSI 色板（与官方终端移植一致）；
  3. `applyTheme()` 写入 `--hover` 并设置 `document.documentElement.style.colorScheme = t.mode`，让原生滚动条/输入控件跟随明暗（浅色下不再残留深色滚动条）；
  4. 三处硬编码 `rgba(255,255,255,0.04~0.05)` 的 hover 底色（`SessionPanel` 分组头、`SftpPanel` 行、`SshKeysPanel` 行）改用 `var(--hover)`，否则浅色主题下 hover 不可见；
  5. `config.rs` 配置模板注释补充 `latte` 选项。
- 约束与权衡：主题页卡片预览直接用各主题自身色板绘制，新主题自动出现在主题页，无需改 UI；终端 Canvas 仍按 `term` 色板逐 cell 绘制，浅色背景与 ANSI 配色同步更换。
- 验证：`npm run build`（vue-tsc 0 错误）通过。

## 2026-11-09 命令补全弹窗限高 5 条并改半透明

- 背景/动机：历史命令多时补全弹窗一次列 8 条，高度过高把上方输出整块遮住，影响边看输出边操作。
- 关键改动点（`TerminalCanvas.vue`）：
  1. `SUGGEST_MAX` 8 → 5（前缀树已按匹配度与使用次数排序，取前 5 条即最匹配的）；
  2. `.term-suggest` 背景改 `color-mix(in srgb, var(--bg-elevated) 78%, transparent)`（纯半透明，不加毛玻璃——模糊会让下方输出不可辨认）；
  3. `.sug-hint` 与 `.sug-count` 的底色同步改半透明（72%），避免弹窗内出现不透明色块。
- 约束与权衡：弹窗高度估算（`n * SUGGEST_ROW_H + 24`）随条数自动变矮，上下翻转逻辑不变；继续输入收窄候选的行为不变。
- 验证：`npm run build` 通过。

## 2026-11-09 修正 cwd 现查方案：MSYS2 不同步 Win32 cwd，Git Bash 仍走命令跟踪

- 背景/动机：上一条把「现查进程 cwd」用在了所有本地 shell，实测 Git Bash 里 `cd /e/Workspace` 后打开文件管理仍显示 `C:/Users/buxiangkun`。
- 根因（实测结论）：用真实子进程验证——`bash --noprofile --norc -c "cd /e/Workspace && sleep 3"` 运行中读其 PEB `CurrentDirectory`，得到的仍是**启动时的目录**。MSYS2/Cygwin 的 `chdir` 只更新自身的 POSIX cwd，不同步到 Win32 进程 cwd，所以 PEB 方案对 Git Bash 结构性无效（CMD/PowerShell 则正常，见 `process_cwd_reads_child_working_directory`）。
- 关键改动点：
  1. 恢复「待处理 cd 目标」注册表（`termRegistry.ts`：`set/take/clearPendingCwdTarget`，`dropSnapshot` 一并清理），`TerminalCanvas` 回车提交 cd 时登记，面板打开时消费一次。
  2. `SftpPanel.syncWithActiveTab()` 改为两段：先补上关闭期间最后一条 cd 目标（所有 shell 通用）；再仅对 `cmd` / `powershell` 调 `session_cwd` 现查进程 cwd（脚本内 cd 也能跟上），`gitbash` / `wsl` 跳过以免用启动目录覆盖正确结果。
  3. 保留 `session_cwd` 命令与 PEB 实现（对原生 Windows shell 仍有价值），移除临时探针测试。
- 约束与权衡：Git Bash 只能感知「用户回车提交的 cd」（脚本/别名内部切换、`pushd` 复合命令不跟随），这是不修改 shell 启动脚本前提下的上限；面板实时跟随时成功即清除待处理记录，避免重复跳转。
- 验证：`npm run build` 通过；`cargo test` 中 `process_cwd_reads_child_working_directory` 通过；探针测试确认 Git Bash 的 Win32 cwd 不随 cd 变化（据此定案）。

## 2026-11-09 文件管理打开时「现查」终端真实所在目录（替换事件补记方案）

- 背景/动机：上一条用「面板关闭期间补记 cd 目标」兜底，仍依赖命令解析与事件链路；改为打开文件管理时直接问 shell 进程当前在哪个目录，最简单也最准确。
- 关键改动点：
  1. `local.rs` 新增 `process_cwd(pid)`：Windows x64 按 PEB 读取（OpenProcess → NtQueryInformationProcess(ProcessBasicInformation) → PEB+0x20 ProcessParameters → +0x38 CURDIR.DosPath，UNICODE_STRING），封装在私有 `win_cwd` 模块；类 Unix 走 `/proc/<pid>/cwd`；其它目标返回 None。
  2. `session/mod.rs` 新增 `SessionRegistry::process_cwd()` 与 Tauri 命令 `session_cwd(session_id)`（SSH 无本地子进程 → Ok(None)），并在 `main.rs` 注册。
  3. `SftpPanel.vue`：`syncWithActiveTab()` 在恢复起始目录并刷新后，受 `followTerminalCwd` 开关约束调用 `session_cwd`，命中且与当前不同则 `applyPath()`（列目录成功才切换）。
  4. 移除上一条新增的「待处理 cd 目标」注册表（`termRegistry.ts` 的 `set/take/clearPendingCwdTarget`、`TerminalCanvas` 的记录调用、面板消费逻辑）——已被现查方案取代，避免两套机制并存。
- 约束与权衡：提权会话（gsudo）与 WSL 会话读到的仍是外层进程目录，失败时回退到起始目录 / 上次跟随记录；实时 cd 跟随事件保留，面板打开时可见即时切换；PEB 偏移仅对 x64 成立，32 位构建返回 None。
- 验证：新增 `process_cwd_reads_child_working_directory`（起一个 `cmd.exe` 在 `C:\Windows`，断言读回该目录）通过；`cargo build --no-default-features` 与 `npm run build` 均通过。

## 2026-11-09 修复「先 cd 再打开文件管理」时侧栏不显示当前目录

- 背景/动机：在终端里 `cd` 到目标目录后再打开文件管理侧栏，侧栏仍显示会话起始目录（E 盘项目目录），必须再执行一次 cd 才会跟随。
- 根因：文件面板由 `SidePanel` 用 `v-else-if` 挂载，切到其他面板即卸载；`cd` 跟随依赖面板自己监听 `SESSION_CWD_EVENT` 并在校验成功后写 `sessionCwd`。面板关闭期间的 cd 没有任何监听者，事件被直接丢弃，重新打开时只能读到起始目录或更早的记录。
- 关键改动点：
  1. `termRegistry.ts` 新增「待处理 cd 目标」注册表：`setPendingCwdTarget` / `takePendingCwdTarget` / `clearPendingCwdTarget`（覆盖式只留最近一次），并在 `dropSnapshot` 里一并清理。
  2. `TerminalCanvas.vue`：Enter 提交时除派发实时事件外，同时把 cd 目标写入注册表——组件常驻，面板关着也不会丢。
  3. `SftpPanel.vue`：抽出 `applyPath()`（列目录→校验→落盘 `sessionCwd`）供两处复用；`onSessionCwd` 跟随后清除待处理目标，避免下次打开被旧目标再跳一次；`syncWithActiveTab()` 在恢复起始目录 / 上次记录并刷新后，再消费一次待处理目标（解析 + 列目录成功才切换），且受 `followTerminalCwd` 开关约束。
- 约束与权衡：仍保持「列目录成功才切换、失败保持原目录且不报错」；只保留最近一次 cd 目标（相对路径按面板当时的目录解析），不做长链回放；开关关闭时不消费、不记录。
- 验证：`npm run build` 通过（120 模块）。

## 2026-11-09 修复 Git Bash `cd` 到 D/E 盘时文件管理不跟随（停在原盘目录）

- 背景/动机：Git Bash 里 `cd /d`、`cd /d/xxx` 后文件管理面板始终停留在 E 盘内容，`cd /e` 同样无效；CMD / PowerShell 正常。
- 根因：
  1. `extractCdTarget()` 无条件把目标开头的 `/d` 当成 CMD 的 `cd /d` 开关剥掉——Git Bash 的 `/d` 本身就是 D 盘根，`cd /d` 于是被识别成「`cd` 回家目录」（跳到 E 盘起始目录），`cd /d/foo` 被削成 `/foo` 而落到 E 盘不存在的路径，校验失败后面板静默保持原目录。
  2. `resolveCdPath()` 只匹配 `/c/...` 这种带尾斜杠的形式，裸盘符 `/d`、`/e` 不映射，Windows 上会按「当前盘根 + d」解析到 `E:\d`，同样列目录失败。
- 关键改动点：
  1. `TerminalCanvas.vue`：`extractCdTarget(cmd, shell)` 只在 `shell === "cmd"` 时剥离 `/d`；调用处传入 `currentShell.value`。
  2. `SftpPanel.vue`：盘符映射正则改为 `/^\/([a-zA-Z])(\/.*)?$/`，`/d` → `D:/`、`/d/foo` → `D:/foo`（裸盘符补尾斜杠，避免变成「D 盘当前目录」的相对路径）；WSL 的 `/mnt/d` 与 `/mnt/d/...` 一并跳过；另补 CMD 裸盘符 `cd d:` → `D:/`。
- 约束与权衡：未改变「列目录成功才切换、失败保持原目录」的既有语义；`/usr/bin` 这类多字母根目录不会被误判成盘符；SSH 会话路径不经该映射。
- 验证：映射用例逐条核对（`/d`→`D:/`、`/d/foo/bar`→`D:/foo/bar`、`/e`→`E:/`、`/mnt/d`→跳过、`D:`→`D:/`、`/c/Users/bx`→`C:/Users/bx`）；`npm run build` 通过（120 模块）。

## 2026-11-09 标题栏「向下还原」按钮改用 Windows 通用还原图标

- 背景/动机：最大化后按钮显示的是两个等大方框互相压线的自绘图形，与 Chrome / Edge / Windows 标题栏通用的「还原」图标不一致，观感上像两个叠错的方框。
- 关键改动点：`TitleBar.vue` 的 `v-else` 分支改为通用画法——前置方框（左下）完整描边，后置方框（右上）只画未被遮挡的三段边（上边、右边、到前置方框右边为止的短边，外加左上到前置方框上边的一段左竖线），`fill="none"` + `stroke-width="1"`，与最大化图标的 1px 线宽、16×16 视图框保持一致。
- 约束与权衡：只改还原态图标，最大化图标与按钮尺寸 / hover 样式不动；用描边而非填充路径，避免依赖按钮背景色遮挡。
- 验证：`npm run build` 通过（120 模块，3.65s）。

## 2026-11-09 补全弹窗新增 Alt+Enter：采用当前候选并直接执行

- 背景/动机：用户希望候选提示弹窗打开时可以用一个组合键「一步到位」——等价于先按 → 采用候选、再输入回车执行，省去两次操作。
- 关键改动点：
  1. `TerminalCanvas.vue` 新增 `acceptAndSubmitSuggest()`：取当前高亮候选，写入缺失后缀后 `rememberHistoryLine()` + `resetInputTracking()` + `scrollToPrompt()`，再走 `handle_input` 发送 `Enter`（Rust 侧映射为 `\r`）。
  2. `onKeydown` 的候选弹窗分支最前面拦截 `Enter + Alt`（`preventDefault` / `stopPropagation` 后直接返回），弹窗未打开时不拦截，不影响原有 Alt+Enter 透传语义。
  3. 弹窗底部提示行补上「Alt+Enter 执行」，与既有的「→ 采用 · ↑↓ 选择 · Del 删除 · Esc 关闭」并列。
- 约束与权衡：先 `await write_session` 再发回车，避免两个 IPC 并发时回车先到、把补全前的半截命令提交给 shell；历史入库直接用候选文本而不用 `readInputLine()`（此刻终端回显尚未刷新，会读到旧行导致历史留残缺命令）；候选弹窗关闭、无候选时该组合键行为不变。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 120 模块）。顺带修复同一快捷键分支里既有的 `rerender()` 未定义（全选后无重绘、且 vue-tsc 直接报 TS2304），改为标脏 `dirty = true` 由 rAF 循环统一重绘；本轮未改动 Rust。

## 2026-11-09 修复 Git Bash 光标比提示符低一行（启动帧换行吞掉后未补偿绝对定位）

- 背景/动机：Git Bash 会话（保留 `--login -i`，需要 `/etc/profile` 提供的 PATH / 别名 / `user@host MSYSTEM ~` 提示符）在提示符打印完后，光标稳定比 `$ ` 低一行；略过启动脚本虽能让光标归位，但提示符退化成 `bash-5.3$`，不可接受。需要用真实 ConPTY 探针定位根因，而不是继续盲调。
- 关键改动点：
  1. 用临时探针（`portable-pty` 真实起 `bash --login -i`，117×42，喂给 `TermState`）拿到实测字节流：`\e[2J…\e[H` + 41×CRLF + `\e[H`，随后若干整屏重绘帧，提示符帧为 `\e[32m\r\n` + `user@host UCRT64 ~` + `\r\n$ ` + `\e[33X\e[33C\e[3;3H`。即 ConPTY 先用真实前导 CRLF 分行，末尾再用**绝对定位** `ESC[3;3H` 摆光标。
  2. 根因：`terminal/mod.rs` 的启动归一化为了让顶部不留空行，吞掉了第 0 行的那句前导 `\n`，但 ConPTY 的 `ESC[3;3H` 仍按「没吞」的布局算行号 → 内容整体上移一行、光标却停在原第 3 行，正好低一行。
  3. `StartupStrip` 新增 `shift: u16` 记录「自最近一次绝对定位以来被吞掉的 `\n` 数」；`feed_bytes` 改为按顺序处理包内所有绝对定位（`ESC[H` 无参归位、`ESC[<行>;<列>H/f`），把行号减去 `shift` 并夹紧到 1，合成后送解析器，随后 `shift = 0` 重新对齐。新增 `startup_abs_positions` / `parse_cup` / `write_dec`，仍是定长数组 + 栈缓冲，零堆分配。
  4. 旧版 ConPTY 用 `ESC[2;nH` 代替前导换行（历史实测常量）时，在「首屏空白且未吞过换行」条件下仍把行 2 归一到行 1，保持既有行为与测试不变；CMD 尾部 `ESC[2;22H` 走同一条「减 shift」路径，结果与原来的 2→1 一致，行为无变化。
- 约束与权衡：仍保留 `--login -i`，不做跳过启动脚本的规避；窗口收敛后若仍有未消费的 `shift`，继续修正后续绝对定位（提示符与 CUP 可能分帧到达），直到下一次归位清零；SSH 会话不启用该窗口，字节流零干预。
- 验证：真实 PTY 探针复测——Git Bash `cursor=(2,1)`（提示符在第 0/1 行，光标停在 `$ ` 末尾）、CMD `cursor=(21,0)` 与修复前一致；新增回归测试 `real_gitbash_login_keeps_cursor_on_prompt_line`（按今日实测字节流构造，含尾部 `ESC[3;3H`），`cargo test --no-default-features terminal::` 29 个测试全部通过；临时诊断日志（`pty_read_loop` 前 40 包、`term_task` 前 10 帧 cursor）与探针代码已删除；`cargo build --no-default-features` 通过。

## 2026-11-08 布局按钮选中态改为 dock 图标风格（左侧强调竖条）

- 背景/动机：用户明确标题栏右侧三个布局按钮（≡ / ◧ / ◨）的选中效果要参考 CodeBuddy / VS Code 活动栏 dock 图标——即激活时仅「左侧强调竖条 + 图标高亮」，不要整块背景、也不要底部细条。上一轮的「底部 2px 细条」不是 dock 风格，本轮纠正。
- 关键改动点：`TitleBar.vue` 的 `.tb-layout-btn.is-on` 把 `box-shadow: inset 0 -2px 0 var(--accent)`（底部条）换成 `border-left-color: var(--accent)`（左侧竖条）；普通态加 `border-left: 2px solid transparent` 占位，保证开关切换时按钮宽度不跳；`transition` 同步由 `box-shadow` 改为 `border-color`。打开态仍只改文字色 + 左竖条，**无背景填充**；hover 由通用规则给淡灰背景（临时交互态，dock 图标也有）。
- 约束与权衡：仍是同一组按钮、同一套开关逻辑（showActivityBar / showLeftSidebar / showRightSidebar），`aria-pressed`、动态 tooltip、快捷键、菜单项均不变；竖条贴最左边缘、高度贯穿按钮，更贴近 VS Code 活动栏观感；圆角下竖条两端有极轻微弧度，可接受。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 布局按钮打开态改为克制高亮（去掉整块背景填充）

- 背景/动机：用户反馈侧栏打开时右侧布局按钮整块背景变色（上一轮加的 `background: var(--accent-soft)`），观感过重，希望贴近 CodeBuddy / VS Code 的克制效果（仅高亮、不涂满背景）。
- 关键改动点：`TitleBar.vue` 的 `.tb-layout-btn.is-on` 删除整块 `background: var(--accent-soft)`，仅保留 `color: var(--accent)`（文字强调色）与 `box-shadow: inset 0 -2px 0 var(--accent)`（底部 2px 细条）；`.tb-layout-btn.is-on:hover` 也去掉背景填充，hover 时由通用 hover 规则提供淡灰背景。关闭态仍为灰字无底。
- 约束与权衡：只调整打开态的呈现，不改动点击逻辑、快捷键、菜单项与窗口按钮；强调色仍用主题变量，深浅主题一致；底部细条比整块背景更贴近 VS Code 活动栏图标的激活指示。若你指的是别的元素（例如标题栏文字菜单的 hover / 下拉浮层背景），告诉我再调。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 标题栏右侧按钮放宽并增加布局开关状态反馈

- 背景/动机：用户截图反馈标题栏右侧的布局开关与窗口控制按钮「小气挤巴」，并希望侧栏打开 / 关闭时对应按钮有视觉区别。
- 关键改动点：
  1. `TitleBar.vue` 三个布局按钮（≡ / ◧ / ◨）加 `:class="{ 'is-on': store.show* }"`、`aria-pressed` 与动态 title（隐藏 / 显示…），点击逻辑不变；CSS 开启态用 `--accent` 前景 + `--accent-soft` 弱底 + 2px 底部强调条，关闭态用 `--fg-dim` 灰字无底，hover 与过渡统一。
  2. 间距与热区：`.tb-right` 的 gap 2→4px、右内边距 4→8px；布局按钮去掉 `margin: 0 2px`，高度 32→40px、宽度 42→44px、字号 +5→+6px；窗口按钮宽度 46→48px、图标 12→14px 并加 6px 圆角；分隔线留白加大（高 20→22px、margin 6→8px、色改 `--border-strong`）。
- 约束与权衡：只改标题栏右侧按钮的视觉与状态呈现，不动布局开关的切换逻辑、快捷键、菜单项与窗口控制行为；窗口按钮仍保留 40px 通高热区，符合 Windows 点击习惯；状态色沿用主题变量，深浅主题一致。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 下拉菜单与被点击的菜单按钮左对齐

- 背景/动机：菜单栏只用一个 `.tb-dropdown`，固定 `left: 0`（相对整个 nav），点「视图 / 帮助」时下拉仍从第一个菜单下方弹出，体验不自然；应跟随点击的按钮左对齐。
- 关键改动点：
  1. `TitleBar.vue`：新增 `menuNavEl` / `dropdownLeft`，`alignDropdown(name, btn?)` 取被点击按钮的 `offsetLeft`（键盘 Alt+C 打开时按 `data-menu-name` 查找对应按钮）；`toggleMenu` 在打开 / 切换前先对齐，点同一项仍关闭；`onMenuClick` 从 `currentTarget` 取按钮元素。
  2. 模板给按钮加 `:data-menu-name`，下拉加 `:style="{ left: dropdownLeft + 'px' }"`；CSS 的 `left: 0` 保留作为兜底。`.tb-menu` 本就是 `position: relative`，按钮 `offsetLeft` 与下拉的 containing block 同一基准，无需额外换算。
- 约束与权衡：仍是单个下拉容器（不改成每个按钮各挂一份），菜单数据、快捷键、勾选态、点击外部关闭等逻辑不变；菜单按钮都在标题栏左侧，未额外做右边界钳制（窗口宽度远大于菜单区 + 200px 最小宽度），若以后菜单项变多或出现右侧菜单再按窗口宽度限制 left。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 中文统一回退到系统 UI 字体，补齐随包字体许可文件

- 背景/动机：上一轮统一字体后，菜单等处的中文由 `--nerd-font` 链尾 `monospace` 回退，观感不再是用户喜欢的「原来标题栏菜单」的系统 UI 中文字体；同时项目随包分发 `AdwaitaMonoNerdFont-Regular.ttf` 却没有附许可证文件，存在合规缺口。用户确认按建议修改。
- 关键改动点：
  1. `nerd-font.css`：`--nerd-font` 链尾 `monospace` 之前加 `"Microsoft YaHei UI", "Microsoft YaHei"`，汉字按逐字符回退落到系统 UI 中文字体（与原来标题栏按钮一致）；只引用字体名、不打包任何微软字体文件，西文与 Nerd 图标仍用 AdwaitaMono。`TerminalCanvas.vue` 的 `FONT_FAMILY` 常量同步加同样回退，避免终端与界面中文不一致。
  2. 读取字体 name table 确认许可：`SIL Open Font License 1.1`（ID 13）、版权 `Copyright 2015-2026, Renzhi Li (aka. Belleve Invis)`（ID 0）、许可链接 `https://openfontlicense.org/`（ID 14）、Nerd Fonts 3.5.1（ID 5）。据此在 `frontend/src/assets/fonts/` 新增 `OFL.txt`（官方许可全文，直接从 openfontlicense.org 下载，未经复述）与 `FONT_NOTICE.txt`（字体名/版本/版权/许可/上游来源说明，并声明系统字体仅按名引用）。`nerd-font.css` 注释指向这两个文件。
- 约束与权衡：不改字体文件本身、不改字号/字重/布局；中文回退只在 Windows 生效，其它平台仍按系统字体回退，观感可能不同；字体 name table 的描述（ID 10）指向 Iosevka 项目，与文件名中的 AdwaitaMono 不一致，NOTICE 按字体内部声明如实记录，不臆测上游归属；微软雅黑相关名称只是 CSS/Canvas 字体名，不含字体文件再分发。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 全应用字体统一为 AdwaitaMono Nerd Font

- 背景/动机：用户反馈设置画面、主机列表的命令提示符与菜单栏字体观感不一致，希望全部使用随包分发的 AdwaitaMono Nerd Font。排查发现两类原因：表单控件（button / input / select / textarea）的 UA 样式默认使用系统字体、不继承全局；另有若干组件显式指定 `Consolas, "Cascadia Mono", monospace` 或 `var(--ui-font, system-ui, sans-serif)`（该变量从未定义，实际回退系统无衬线字体）。
- 关键改动点：
  1. `nerd-font.css`：`--nerd-font` 扩展为完整回退链（AdwaitaMono → JetBrainsMono / FiraCode Nerd → Cascadia → Consolas → monospace），作为全应用唯一字体族来源；`App.vue` 全局 `font-family` 改为引用该变量。
  2. `App.vue` 全局样式新增 `button, input, select, textarea, optgroup, option { font-family: inherit; }`，让设置页下拉框 / 输入框、菜单栏按钮、弹窗控件继承同一字体。
  3. `SettingsPage.vue` / `CommandPalette.vue` / `CommandHistoryPanel.vue` / `TerminalCanvas.vue` 里 4 处 `Consolas, "Cascadia Mono", monospace` 改为 `var(--nerd-font)`；终端启动遮罩标题 / 副标题 2 处 `var(--ui-font, system-ui, sans-serif)` 改为 `var(--nerd-font)`。
  4. Canvas 终端绘制的 `FONT_FAMILY` 原本已以 AdwaitaMono Nerd Font 开头，与 `--nerd-font` 链保持一致，未改动。
- 约束与权衡：只统一字体族，不改各处的字号、字重、颜色与布局；`--nerd-font` 仍保留等宽回退链，字体文件加载失败时观感不塌陷；图标类（`.sp-ico` 等）本就用 `var(--nerd-font)`，本次一并纳入单一来源；中文仍按浏览器回退到系统中文字形（字体文件不含中文）。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 文件管理工具栏精简：去掉来源标签，路径与按钮同行

- 背景/动机：用户反馈文件管理顶部的「本地 · cmd / SSH · user@host」来源标签不必显示，路径与右侧导航按钮各占一行浪费空间，希望合并到同一行。
- 关键改动点：
  1. `SftpPanel.vue` 模板去掉 `.sftp-source` 与独立的路径行，当前路径改为工具栏左侧 flex 项，↑ / ⌂ / ⟳ 三个按钮保持右侧；删除不再使用的 `sourceLabel` / `sourceTitle` computed。
  2. CSS 删除 `.sftp-source`；`.sftp-path` 改为占满剩余宽度 + 单行省略号（`:title` 可看完整路径），按钮加 `flex-shrink: 0` 防止长路径挤压。
- 约束与权衡：只改工具栏呈现，本地 / SSH 分流（`isRemote` / `activeTab`）、cd 目录同步与文件操作逻辑不变；无活动终端时路径留空、按钮仍禁用；路径过长不再换行而是省略，避免工具栏被撑高。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 下拉菜单宽度按内容自适应，避免短标签换行

- 背景/动机：用户截图指出「视图」下拉菜单被限定宽度，「切换活动栏 / 切换辅助侧栏」等短标签被折成两行、快捷键提示挤在右侧；菜单应根据显示内容适当放宽。
- 关键改动点：`TitleBar.vue` 的 `.tb-dropdown` 由单纯 `min-width: 200px` 改为 `width: max-content` + `min-width: 200px`，宽度按最长一行（标签 + 快捷键）撑开；`.tb-item` 加 `white-space: nowrap`，标签与快捷键在任何情况下都不折行。
- 约束与权衡：只改宽度策略与换行行为，菜单数据、快捷键、勾选态与点击逻辑不变；`.tb-shortcut` 的 `margin-left: auto` + `padding-left: 32px` 保留，菜单变宽后快捷键仍右对齐并与标签保持间距；绝对定位下拉的 `left: 0` 对齐方式未调整。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 文件管理跟随终端 cd 目录（可在设置中开关）

- 背景/动机：用户要求文件管理显示内容与终端当前 `cd` 进去的目录同步，并参考 WindTerm 提供开关控制是否根据 cd 调整目录显示；此前面板只按会话起始目录显示，终端里 cd 后不同步（无 OSC 7 / shell cwd 上报）。
- 关键改动点：
  1. 配置开关 `followTerminalCwd`：新增于 `src/config.rs`（字段 / 默认值 / 带注释 YAML 模板 / format 参数）、`frontend/src/stores/configStore.ts`（接口 + 默认值）、`SettingsPage.vue`「终端」分组开关；默认开启，老 config.yaml 由 `serde(default)` 与前端 `normalize()` 自动补值。
  2. `TerminalCanvas.vue`：在 `rememberHistoryLine()`（Enter 提交、已由 `readInputLine()` 校正命令文本）里识别单条 `cd` / `chdir` / `pushd` / `Set-Location` / `sl` 命令，剥 CMD `/d` 与引号，派发 `myterm:session-cwd` 事件（带 sessionId 与目标参数）；复合命令、管道、重定向不跟随，开关关闭时不派发。
  3. `SftpPanel.vue`：监听该事件，只处理当前活动会话；以面板当前目录为基准解析 `~` / 绝对 / 相对 / `..`（逐段折叠，避免后端 `checked_path` 拒绝 `..`），本地兼容 Windows 盘符与 Git Bash `/c/...` 映射、跳过 WSL `/mnt/...`；用 `local_list` / `sftp_list` 列目录成功才切换，cd 失败静默保持原目录；成功后把目录写入 `termRegistry` 的会话 Map。
  4. `termRegistry.ts`：新增 `SESSION_CWD_EVENT` 与按会话的 `sessionCwd` Map（`setSessionCwd` / `getSessionCwd`），`dropSnapshot` 随 tab 卸载清理；`SftpPanel.syncWithActiveTab()` 在开关开启时优先恢复该会话最近一次 cd 的目录，`homePath` 仍保留会话起始目录（⌂ 回起点）。
- 约束与权衡：不解析终端提示符、不做 OSC 7 注入（需改 shell rc 与后端 VT 字节流，成本高且脆弱）；只覆盖 Enter 提交的整条命令，粘贴/IME 路径与脚本内部 cd、别名/函数、pushd/popd 栈不跟随；Enter 时命令尚未执行，因此以「目录可列出」为落地条件，权限不足/断连也按失败处理；后台 tab 的 cd 不同步，切回时按该会话已记录的目录恢复；SSH 侧按 POSIX 路径处理，远端 Windows OpenSSH 暂不覆盖。
- 验证：`cargo test` 54 通过（config 模板序列化单测覆盖新字段）、`cargo check`、`cargo clippy --all-targets -- -D warnings` 零告警、`npm run build` 通过（vue-tsc 0 错误、vite 119 模块）；`src/config.rs` 既有 rustfmt 差异不在本次范围，未做全文件格式化。

## 2026-11-08 文件管理列表精简：去掉时间戳/权限，文件名优先完整显示

- 背景/动机：用户反馈文件管理里时间戳和权限不必展示，文件名才是关键，应该直接完整显示；此前四列布局把文件名挤到很窄的空间，超长名称以省略号截断。
- 关键改动点：
  1. `SftpPanel.vue` 列表行去掉「修改时间」「权限」两列及对应的 `formatMtime` / `formatPerm` 与 CSS 规则，`FileEntry` 接口同步移除不再使用的 `mtime` / `permissions`。
  2. `.sftp-name` 去掉 `nowrap + ellipsis`，改为 `overflow-wrap: anywhere`，正常文件名单行完整显示、超长文件名换行也不截断；`.sftp-size` 加 `flex-shrink: 0` 保证右侧大小列不被挤压。
- 约束与权衡：本地 / SSH 两类来源共用同一列表组件，改动对两端一致；后端 `local_fs.rs` / `sftp.rs` 仍返回时间与权限字段，协议与数据结构不变（前端忽略即可），避免无谓改动；图标与文件大小保留，目录不显示大小。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 搜索侧栏依附主窗体：按会话隔离状态、无终端时自动关闭

- 背景/动机：用户反馈在 tab1 搜索后切到 tab2，搜索侧栏仍显示 tab1 的查询与结果；期望搜索状态按活动终端隔离（tab2 没搜过就显示初始态），所有终端关闭时搜索侧栏随 dock 图标禁用一起关闭。
- 关键改动点：
  1. `SearchPanel.vue`：新增按 sessionId 缓存的 `TabSearchState`（查询、大小写/全词/正则/范围/上限、结果、错误、当前命中、选项展开）；watch `pane.activeSessionId` 切换时保存旧会话状态、恢复新会话状态（无记录则初始态），用 `restoring` 标志抑制恢复时的防抖重搜；immediate 初始化。
  2. `SearchPanel.vue`：抽出 `syncCanvasHighlights()`，只把当前活动会话的命中下发到画布（重搜、切换 tab、恢复状态统一走它），`jump` 的当前命中仍单独标记；避免 tab1 的高亮在 tab2 界面残留。
  3. `panelStore.ts`：watch `pane.activeSessionId`，所有终端会话关闭时把依赖主窗体且当前禁用的 sidebar 面板 `active` 置 false，`activeLeft/RightPanel` 变空 → SidePanel 与分隔条一起收起；设置/主题页只替换主区显示，活动会话仍在，不触发关闭。
- 约束与权衡：状态缓存放在搜索面板实例内，切换其它侧栏面板导致组件重建时回到初始态（用户未要求跨关闭保留）；结果列表按会话隔离但 `scope=all` 的跨会话结果仍归属发起搜索的那个 tab；只清理 sidebar 面板，会话管理入口与 page 型面板不受影响；后端与搜索命令协议不变。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 搜索结果点击后主界面匹配项高亮

- 背景/动机：用户反馈搜索结果点击后主界面能跳转到对应位置，但画布上的匹配文本没有高亮；此前只有结果列表里的 `<mark>` 是黄色，终端画布没有任何搜索高亮链路。
- 关键改动点：
  1. `frontend/src/stores/termRegistry.ts`：新增按会话的搜索高亮状态（`SearchMatch` / `SearchHighlights`、按绝对行号分组的 `byLine`、当前命中 `active`）与 `setSearchHighlights` / `setActiveSearchMatch` / `clearSearchHighlights` / `getSearchHighlights`，并导出 `SEARCH_HIGHLIGHT_EVENT`；`dropSnapshot` 同步清理。继续保持非响应式，由显式事件通知画布标脏。
  2. `SearchPanel.vue`：每次重搜前清空旧高亮并通知重绘，结果产出后按会话批量下发全部命中；点击结果时写入当前命中、记录列表选中项，再照旧 `activateTab + term_scroll_to`；面板卸载时清空高亮。
  3. `TerminalCanvas.vue`：由主题 `warning` 色生成两档半透明高亮色（随主题刷新）；在 `draw()` 的选区叠加之前，按 `line.line_no` 给视口内所有命中画淡色矩形、当前点击项画醒目矩形；字符索引经 `isWide` 换算成显示列（CJK 宽字符占 2 列）；通过 `myterm:search-highlight` 事件置 `dirty = true`，复用 rAF 与跳转时已有的重绘。
  4. `src/terminal/mod.rs`：`build_full_buffer` 跳过 `WIDE_CHAR_SPACER`，与 `snapshot()` 一致，保证后端缓冲行文本与画布游程文本同源，避免 CJK 行索引错位；新增单测覆盖。
- 约束与权衡：高亮按 1-based 绝对行号定位，滚动时跟随内容；只在搜索面板打开 / 有结果期间存在，重搜、切换查询、面板卸载即清除，切 tab 由 sessionId 隔离，tab 卸载时 `dropSnapshot` 清理；后端只改缓冲文本生成，不动 `term_search_buffer` / `term_scroll_to` 的协议与跳转行为；终端内 `cd` 的实时目录同步仍属另一议题。
- 验证：`cargo test` 54 通过、`cargo check`、`cargo clippy --all-targets -- -D warnings` 零告警、`npm run build` 通过（vue-tsc 0 错误、vite 119 模块）。

## 2026-11-08 修正本地文件面板起始目录与终端不一致

- 背景/动机：用户截图显示本地 CMD 提示符在 `C:\Users\kermit>`，文件管理却列出 `D:/RustWork/myterm`；原因是 `local_cwd()` 取的是应用进程当前目录（开发/便携模式下是 exe 所在目录），而 PTY 未显式指定 cwd 时 shell 默认落在用户目录，两者不是同一个值。
- 关键改动点：
  1. `src/local_fs.rs`：新增 `pub fn default_shell_cwd()`，Windows 取 `%USERPROFILE%`、其它平台取 `$HOME`，都不可用才回退进程目录；`local_cwd()`（及 `checked_path("")` 的空路径回退）改用它，路径统一成 `/` 风格的逻辑不变；新增单测校验默认值与空路径回退一致。
  2. `src/session/local.rs`：`spawn_local_session` 在 `cwd` 为空或路径无效时显式 `command.cwd(default_shell_cwd())`，不再依赖 portable-pty 的隐式默认目录；右键打开目录传入有效 cwd 时仍优先使用。
  3. `SftpPanel.vue`：注释同步为「默认目录与 shell 启动目录一致」，取目录逻辑不变（`tab.cwd` 优先，否则 `local_cwd`）。
- 约束与权衡：终端实际启动目录与文件面板默认目录由同一个函数决定，避免便携模式 / 不同平台再次漂移；SSH 分支仍用 `sftp_cwd`；终端内 `cd` 的实时同步仍待 shell 集成（OSC 7），本次只修起始目录一致性。
- 验证：`cargo test` 53 通过、`cargo check`、`cargo clippy --all-targets -- -D warnings` 零告警、`rustfmt --check src/local_fs.rs`、`npm run build` 通过。

## 2026-11-08 资源监控跟随主窗体 SSH 会话

- 背景/动机：资源监控原先要在下拉里选 SSH 会话，且本地终端活动时仍可打开 / 残留旧主机数据；用户要求跟随主窗体当前终端：SSH 显示该主机监控、本地不显示且图标禁用、会话关闭停止监控、多个 SSH 会话之间切换自动跟随而不必关闭重开。
- 关键改动点：
  1. `panelStore.ts`：新增 `activeSshSessionId`（活动 tab 带 `ssh` 字段且主区未被设置/主题整页替换）；`isPanelEnabled('resource-monitor')` 改为依赖它，本地终端 / 无终端 / 设置主题页一律禁用图标。
  2. `ActivityBar.vue`：资源监控禁用时的 tooltip 单独说明「仅对 SSH 会话可用」。
  3. `ResourceMonitorPanel.vue`：移除会话下拉与「默认选首个会话」逻辑，改为监听 `panel.activeSshSessionId`：变化时立即采集新会话并重建 2s 轮询；变为空时停止轮询、清空快照与错误、显示提示；异步响应按 sessionId 校验，避免切换后旧主机数据覆盖新主机；工具栏改为显示当前跟随的 SSH 来源。
- 约束与权衡：面板在无可用 SSH 会话时保留打开状态但停止采集（不自动收起侧栏），这样从本地切回 SSH 时无需重新打开；`monitor.rs` 的 CPU 增量状态按 session_id 隔离，切换主机不会串算；后端采集命令与参数不变。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 文件管理跟随主窗体终端并支持本地目录

- 背景/动机：文件管理原先只列 SSH/SFTP 远端目录，还要手动在下拉里选 SSH 会话；用户要求去掉会话选择，文件系统跟随主窗体活动终端——本地显示本机当前目录、SSH 显示远端当前目录，内容与主窗体同步。
- 关键改动点：
  1. 新增 `src/local_fs.rs`：`local_cwd` / `local_list` / `local_read` / `local_write` / `local_mkdir` / `local_remove` / `local_rename` 七个命令，与 `sftp_*` 对称；路径经 `checked_path` 校验（拒绝 NUL 与 `..` 组件防越权），条目字段与 `SftpEntry` 对齐，单文件读写沿用 25MB 上限；新增 3 个单测（路径护栏、分隔符归一、目录枚举排序）。
  2. `src/sftp.rs`：新增 `sftp_cwd`，用 `SftpSession::canonicalize(".")` 取远端会话初始目录；`src/main.rs` 注册全部新命令。
  3. `SftpPanel.vue`：移除 SSH 会话下拉与「选第一个会话」逻辑，改为 computed 跟随 `pane.activeSessionId`（切换 tab / 会话结束自动重算）；按 `tab.ssh` 分流 `sftp_*` / `local_*`；本地起始目录取 `tab.cwd`（右键打开目录时记录）或后端 `local_cwd()`，SSH 取 `sftp_cwd`；路径统一 `/` 风格，↑ / ⌂ 导航适配 Windows 盘符；工具栏显示当前来源（本地 shell 或 SSH 用户@主机）。
- 约束与权衡：条目结构与操作按钮在两种来源下完全一致，前端不按来源隐藏功能；本地 Windows 权限无 POSIX mode，用只读位近似 0o444 / 0o644；终端内 `cd` 的实时目录暂无上报（无 OSC 7 集成），面板以会话起始目录为准并支持面板内继续导航，实时同步需后续补 shell 集成；远端起始目录是 SFTP channel 的初始目录（通常 home），不等同于交互 shell 已 `cd` 到的目录。
- 验证：`cargo test` 52 通过、`cargo clippy --all-targets -- -D warnings` 零告警、`npm run build` 通过（vue-tsc 0 错误、vite 119 模块）。

## 2026-11-08 侧栏图标按主区内容启用，搜索/快速命令同步禁用输入

- 背景/动机：软件刚打开时除会话管理、主题、设置外的图标没有可关联的主区内容，不应可点；搜索/快速命令需要主窗体显示终端内容才有意义，打开设置/主题整页时也应禁用；SSH 密钥先禁用待后续完善。
- 关键改动点：
  1. `panelStore.ts`：新增 `hasTerminalContent`（`pane.activeSessionId` 非空且 `mainPage === null`）与 `isPanelEnabled`；白名单 `sessions` / `theme` / `settings` 始终可用，`ssh-keys` 始终禁用，其余面板需要主区终端内容；`selectPanel` 统一拦截，图标点击 / 快捷键 / 命令面板都无法绕过。
  2. `ActivityBar.vue`：图标按 `isPanelEnabled` 灰显（`pointer-events: none` 连拖拽一起拦截），tooltip 区分「SSH 密钥暂未开放」「请先打开终端会话」「当前显示设置/主题页面」；点击处理同步兜底。
  3. `SearchPanel.vue`：无终端内容时禁用搜索输入框与「重新搜索」按钮，`runSearch` 也加守卫，覆盖自动重搜与快捷键。
  4. `QuickCommandsPanel.vue`：无终端内容时禁用「发送到当前终端」按钮并阻止 `onSend`；`side-panel-shared.css` 补 `.sp-tool:disabled` 灰显样式。
- 约束与权衡：启用规则放在 panelStore 单点维护，避免图标、快捷键、命令面板各自判断不一致；沿用「主区页面打开时收起两侧栏」的既有行为，不额外改动布局；资源监控原有的「需具体会话」判定并入统一规则；全局快捷键触发的快速命令仍由 quickCommandStore 按 `activeSessionId` 兜底。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 侧栏文案改名：会话管理 / 主机列表 / 连接列表

- 背景/动机：用户要求把侧栏三处标题改成更贴切的名称。
- 关键改动点：`panelStore.ts` 面板标题「连接管理」→「会话管理」；`SessionPanel.vue` 两个分区头「主机分组」→「主机列表」、「连接」→「连接列表」；引用这些显示名的组件注释同步更新。
- 约束与权衡：只改显示文案与引用该文案的注释，面板 id（`sessions`）、CSS 类名、数据库字段、菜单「新建连接」等均不变；描述数据模型 / 代码区域的表述（如 hostGroups 分组树、`sp-section--groups` 区域）不是显示文案，保持原样；`AICHANGELOG.md` 历史条目按当时名称保留。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 消除连接管理标题栏与「主机分组」分区头之间的空隙

- 背景/动机：用户截图指出侧栏「连接管理」标题栏与下面「主机分组」小标题之间有一道空隙，希望两者贴合。
- 关键改动点：`SidePanel.vue` 给会话面板的 `.panel-content` 加 `panel-content--flush` 修饰类，只把 `padding-top` 由 8px 收为 0，分区头紧贴面板标题栏。
- 约束与权衡：只改会话面板，搜索 / 文件管理 / SSH 密钥等其它面板保留原有顶部留白；分区头自带弱背景与折叠箭头，贴合后仍有标题栏的 1px 分隔线区分层次。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 新建主机可选分组，无分组主机放到根级

- 背景/动机：用户希望新建连接时不选分组也可以，主机默认放在最外层，且默认状态不产生任何分组。
- 关键改动点：
  1. `NewHostDialog.vue`：去掉分组必填校验与确认时的空分组拦截，输入框提示改为「可选，留空放在最外层」，分组下拉过滤掉无分组容器；`canConfirm` 只保留 IP / 用户 / 认证方式校验。
  2. `sessionStore.ts`：导出 `ROOT_GROUP_ID`，新增 `ensureRootGroup()` 作为无分组主机的承载容器（name 为空、始终排最前）；`createHost` 不再回退 `SSH` / `默认分组`，空分组直接放入该容器，`host.group` 为空；`loadHostsFromDb` 对空 `groupPath` 同样放根级，不再建「未分组」。
  3. `GroupTree.vue`：无分组容器不渲染标题/折叠箭头、不画引导线，主机用更小的根级缩进（`ROOT_HOST_INDENT = 12`）；拖到该容器按根级处理（`moveNodeToRoot`：分组提到根级末尾、主机变无分组），避免分组被嵌进不渲染标题的容器。
  4. 路径与拖拽：`hostCurrentPath` / `applySessionList` 的路径收集忽略空组名，`moveHostToPath([])` 与 `moveNodeToRoot` 都把主机归入无分组容器并回写空 `group_path`；折叠/展开所有与「全折叠」状态统计跳过无分组容器。
- 约束与权衡：复用现有 `HostGroup[]` 结构，用不渲染标题的容器承载根级主机，避免改动 `findHostById` / `findLocation` / `allHosts` 等查找与拖拽逻辑；数据库 `group_path` 空串即表示无分组，无需新增字段或迁移；本地 shell 主机仍按「本地环境」分组动态生成。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条；本轮未改动 Rust。

## 2026-11-08 数据文件改用通用名 myterm.db

- 背景/动机：全应用已收敛为一个 SQLite 文件多张表，`history.db` 以单个业务模块命名不再合适；用户希望文件名通用一些。
- 关键改动点：
  1. `src/config.rs`：新增 `pub const DB_FILE = "myterm.db"`（与 `config.yaml` 同目录），文件名定义集中到配置/路径模块；`history.rs` / `hosts.rs` 都引用它，删除 `history::DB_FILE`。
  2. `src/config.rs`：新增 `migrate_database_file(app)` 与纯函数 `migrate_db_file(dir)`，在 setup 打开任何数据库连接前把已有的 `history.db` 整体改名为 `myterm.db`；同目录 rename 是原子操作，`command_history` / `hosts` 等所有表与数据完整保留；新文件已存在时不覆盖。
  3. `src/main.rs`：setup 在 `ConfigState` 之后、两个数据库 State 之前调用迁移；三个模块的注释同步为 `myterm.db`。
  4. 单测：新增「旧文件改名保留内容 + 新文件存在时不覆盖」用例。
- 约束与权衡：选产品名 `myterm.db`，不绑定任何单表；启动时只做一次文件改名，不复制、不重写表结构；便携模式（exe 同目录）与默认 `~/.myterm/` 都走同一套路径解析与迁移逻辑。`config.rs` / `history.rs` 既有 rustfmt 差异不在本次范围内，未做全文件格式化。
- 验证：`cargo test` 49 通过、`cargo check`、`cargo clippy --all-targets -- -D warnings` 零告警、`npm run build` 通过。

## 2026-11-08 主机表并入共用数据库、取消默认测试机

- 背景/动机：用户明确「一个 db 文件、多张表」即可，不需要为主机单独建 `hosts.db`；测试机不应默认注入，由用户手动添加；SSH 机器都从 SQLite 加载。
- 关键改动点：
  1. `src/history.rs`：`DB_FILE` 公开为全应用共用文件名，模块注释写明「一个文件 / 多张表」；`load` 设置 `busy_timeout(5s)`。
  2. `src/hosts.rs`：改用 `history::DB_FILE` 打开同一个数据库文件，只建 `hosts` 表与索引；删除 `meta` 表、全部初始迁移常量 / `seed_initial` 及默认测试机数据；打开连接同样设置 `busy_timeout(5s)`，与历史模块各持一条连接但按表隔离。
  3. `src/main.rs`：setup 注释改为「与命令历史共用 history.db」。
  4. `frontend/src/stores/sessionStore.ts`：`applySessionList` 新增主机分支只接受 `host_type === 'local'` 的本地 shell，SSH 主机不会由事件凭空创建；主机清单仍由 `host_list` 从数据库加载，新建 / 编辑 / 删除 / 分组照常落库。
  5. 单测：把「初始迁移幂等」用例改为「空库无主机 + 重复建表幂等」。
- 约束与权衡：保留 `history.db` 文件名，既有命令历史数据不受影响；两个模块各持一条连接，靠 `busy_timeout` 规避并发写锁冲突，后续若要统一连接可抽出共享 `AppDb`；此前若已生成过独立的 `hosts.db`，该文件不再被读取，其中主机需重新添加（用户明确表示手动添加）。
- 验证：`cargo test` 48 通过、`cargo check`、`cargo clippy --all-targets -- -D warnings` 零告警、`rustfmt --check src/hosts.rs`、`npm run build` 通过；`history.rs` 既有 rustfmt 差异不在本次范围内，未做全文件格式化。

## 2026-11-08 主机配置改由 SQLite 管理，移除前端临时测试种子

- 背景/动机：侧栏「测试」分组与「测试机 137」是前端 `seedTestHost()` 每次启动临时注入的占位数据。项目已用 SQLite 持久化命令历史，用户要求主机也交给数据库管理，并把这条测试机数据迁入数据库，之后按普通连接直接使用，前端不再硬编码注入。
- 关键改动点：
  1. 新增 `src/hosts.rs`：`hosts.db`（与 `config.yaml` / `history.db` 同目录）建 `hosts` 表存主机非敏感字段、`meta` 表记录一次性迁移标记；密码 / 内联私钥 / 私钥口令走 `secrets` 的 AES-256-GCM 加密 KV（命名空间 `host_credentials`），`host_list` 时解密合并，SQLite 不存明文；SQL 全参数化，写入前做长度与枚举校验。
  2. 首次启动执行一次性迁移：把 `h_seed_test_137`（测试机 137 / 192.168.100.137:22 / kermit，分组「测试」）写成普通数据库记录，凭据写入加密 KV；`meta` 标记后不再重复写入，用户编辑或删除该主机都不会被重新注入。
  3. `src/main.rs`：setup 加载 `HostState`（磁盘不可用降级内存库），注册 `host_list` / `host_save` / `host_remove` / `host_set_group` 四个命令。
  4. `frontend/src/stores/sessionStore.ts`：删除 `seedTestHost` 及其调用；`initSessionSync` 先 `host_list` 载入主机再订阅 `session-list`，数据库主机不会被事件降级成缺凭据的占位条目；新建 / 编辑 / 删除 / 拖拽分组分别同步落库；`createHost` / `updateHost` / `setHostGroup` 同步 `Host.group`，保证连接时传给后端的分组与数据库一致。
- 约束与权衡：主机库独立于 `history.db`，避免历史清空与上限截断影响主机；Rust `SessionManager` 仍只维护运行期会话与连接状态，不重复存主机配置；本地 shell 主机继续由系统检测动态生成、不入库；编辑已打开连接时运行期显示仍以 `session-list` 为准，重启后以数据库为准。`hosts.rs` 新增 4 个内存库单测（初始迁移幂等、CRUD 往返、分组更新、载荷校验）。
- 验证：`cargo test` 48 通过、`cargo check` 与 `cargo clippy --all-targets -- -D warnings` 零告警、`npm run build` 通过（vue-tsc 0 错误）。

## 2026-11-08 侧栏微调：分组缩进收窄、引导线让开图标、折叠箭头加粗

- 背景/动机：用户确认分组子项引导线的方向符合预期，但顶层具体分组（本地环境/测试）相对「主机分组」缩进偏多，只需能看出上下级；竖线与主机图标贴得太近甚至重叠，而线的本意是让一组主机看起来同属一个分组；折叠展开箭头偏细。
- 关键改动点：
  1. `GroupTree.vue`：缩进常量改为 `GROUP_INDENT = 14`（顶层分组，比分区头 6px 多 8px）、`HOST_INDENT = 30`（分组下主机，比分组多 16px）、`INDENT_STEP = 10`（每多嵌一层的递进量）；模板三处公式按新常量计算，主机缩进保持 30px 不动。
  2. 引导线 `--guide-left` = `GROUP_INDENT + depth * INDENT_STEP + CARET_CENTER`，仍对齐分组折叠箭头中心；分组缩进收窄而主机不动后，线与主机图标的间距由约 2px 增至约 8px，不再重叠，整组主机的左边界更清楚。
  3. `side-panel-shared.css` 与 `GroupTree.vue`：`.sp-caret .chev` 的 `stroke-width` 由 1.4 提到 2，侧栏分区头、连接树与分组树的折叠箭头统一加粗。
- 约束与权衡：只调整定位数值与线宽，分组数据、折叠/拖拽逻辑、分区头背景与竖线贯穿范围不变；共享样式里的箭头加粗会同步作用于其它侧栏面板，保持观感一致；深层嵌套仍按 10px 递进，引导线与图标的 8px 间距在各层一致。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条。

## 2026-11-08 按截图修正侧栏：分区头左移、引导线移到分组子项区域

- 背景/动机：用户截图标记两处不符预期——红框圈出的「主机分组 / 连接」分区头内容还要再左移一点；红色竖线的目标位置是每个具体分组（本地环境/测试…）展开后的子项区域左侧，而不是分组标题前的一小段短竖线。
- 关键改动点：
  1. `SessionPanel.vue`：两个分区头 `.sp-head` 的左内边距由 12px 收到 6px，箭头与标题左移，与下层具体分组箭头拉开层级差；弱提亮底保留。
  2. `GroupTree.vue`：移除 `.sp-group-title::before` 短竖线；改为 `.sp-group-hosts::before` 贯穿线，从子项区域顶部到底部，位置 `--guide-left` = 分组缩进 + 折叠箭头中心 8px（约在主机图标左侧 2px），由父级 `.sp-group` 按 depth 下发；分组折叠时随子项容器一起隐藏，嵌套分组各自成线。
  3. 常量 `GUIDE_GAP` 改为 `CARET_CENTER = 8`，组件说明与样式注释同步。
- 约束与权衡：只改定位与呈现，分组数据、折叠/拖拽逻辑、连接树与分区头背景均不变；线用 1px `--border-strong`，贯穿多条主机时不会抢眼；`pointer-events: none` 保持主机点击与拖拽放置判定不受影响。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条。

## 2026-11-08 侧栏连接管理再调整：收紧缩进、分组前缀竖线、分区头弱背景

- 背景/动机：用户反馈左侧留白偏大；分区头下方那条贯穿整列的竖线在只有一个「主机分组」时没有意义，希望改为在每个具体分组（本地环境/测试…）前画竖线；「主机分组」「连接」是标题，背景应与下方子项略有差异以示突出。
- 关键改动点：
  1. `GroupTree.vue`：缩进改为基准 10px、每级 10px（原实现基准 12px、每级 14px），顶层具体分组与主机分别缩进 20px / 30px，深层继续按 depth 递进；`INDENT_BASE` / `INDENT_STEP` / `GUIDE_GAP` 提为组件常量，便于后续微调间距。
  2. `GroupTree.vue`：每条分组标题新增 `::before` 短竖线（2px 宽、`--border-strong`，只标记分组、主机没有），水平位置由内联 CSS 变量 `--guide-left` 随 depth 下发；`pointer-events: none` 保证折叠点击与拖拽放置判定不受影响。
  3. `SessionPanel.vue`：移除分区头下方的贯穿竖线及其 `groups-collapsed` 折叠标记；两个分区头 `.sp-head` 加 `rgba(255, 255, 255, 0.05)` 弱提亮底，与透明子项区分，避免实心灰块在深色侧栏里割裂。
- 约束与权衡：只改视觉呈现，分组数据、折叠/拖拽逻辑与连接树不变；分区头背景用中性半透明而非主题实心色，跨主题都只比内容区亮一档；短竖线仅覆盖分组标题行高，分组折叠后仍可见，不随内容滚动拉成长线。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），改动文件 IDE 诊断 0 条。

## 2026-11-08 侧栏连接管理：分组层级缩进 + 顶部标题栏配色收敛

- 背景/动机：用户反馈「主机分组」与「本地环境 / 测试」等具体分组是上下级，但左侧折叠箭头完全对齐，看起来像平级；侧栏顶部「连接管理」标题栏整块亮灰底配高亮白字，与深色侧栏割裂、观感突兀。
- 关键改动点：
  1. `GroupTree.vue`：层级基准改为「分区头第 0 级 → 顶层具体分组第 1 级 → 子分组/主机第 2 级」，分组标题缩进 `12 + (depth + 1) * 14`、主机项 `12 + (depth + 2) * 14`；分组名加 `min-width: 0` 与省略号，避免缩进后长名称撑出横向滚动条。
  2. `SessionPanel.vue`：主机分组分区头下方新增与折叠箭头对齐的层级引导线（CSS 伪元素，挂在 section 上不随列表滚动；分区折叠时由 `groups-collapsed` 隐藏）；`GroupTree` 的递归嵌套与拖拽放置判定不变。
  3. `SidePanel.vue`：`.panel-header` 去掉 `var(--border)` 实心底和 `var(--border-strong)` 亮边，改为透明底 + `var(--border)` 细线；标题文字 `var(--fg)` 降为 `var(--fg-muted)`、图标降为 `var(--fg-dim)`，拖拽态底色改用 `var(--accent-soft)`。
- 约束与权衡：只调整缩进与配色，不动分组数据、折叠状态、连接树逻辑和 Tauri 交互；标题栏样式作用于所有侧栏面板，切换面板时观感统一；缩进使顶层文本起点右移 14px、主机右移 28px，窄栏下长名称以省略号收尾。
- 验证：`npm run build` 通过（vue-tsc 0 错误、vite 119 模块），三个改动文件 IDE 诊断 0 条。

## 2026-11-07 弹窗底部快捷键提示补充 Del 删除

- 提示文案改为「→ 采用 · ↑↓ 选择 · Del 删除 · Esc 关闭」；快捷键说明不换行，窄 pane 下优先省略左侧 shell 类别标签。
- 验证：`npm run build` 通过。

## 2026-11-07 补全弹窗支持 Del 键删除选中候选

- 弹窗打开时按 `Delete` 直接删除当前 `↑↓` 选中的候选历史（`Ctrl/Alt/Win+Delete` 不拦截，交回 shell），不影响已输入内容；删空后弹窗自动关闭。
- 验证：`npm run build` 通过。

## 2026-11-07 补全弹窗：键盘选中项也显示删除按钮

- `↑↓` 键盘选中的候选项（`.sug-item.active`）与鼠标悬停一样显示右侧 `×` 删除按钮，不必移动鼠标。
- 验证：`npm run build` 通过。

## 2026-11-07 补全弹窗每条候选支持手动删除

- 需求：之前执行出错/不想要的命令仍会被提示，希望直接在提示框里删掉。
- 弹窗每条候选右侧新增悬停显示的 `×` 按钮：点击只删除该条历史（`mousedown.stop` 不会触发「采用」），输入内容与光标不受影响。
- 删除复用 store 的 `remove`：同步移除内存条目与前缀树节点，本次弹窗立即移除该项、后续输入不再提示，并异步调用 `history_remove(id)` 删库；选中下标随列表收敛。
- 验证：`npm run build` 通过（119 模块）。

## 2026-11-07 新增单条历史删除（清理误入某类 shell 的错误记录）

- 现象：CMD 里输入 `cat pack` 仍出现 `cat package.json` 提示。排查数据库发现该命令确实以 `shell='cmd'` 记录了一条（旧版跨 shell 提示把这个 Git Bash 命令「带进」CMD 并被执行、入库），按类别严格过滤后它仍属于 CMD 类，因此继续被提示。
- 清理能力：历史面板每条新增悬停显示的 `×` 删除按钮，点击只删这一条（不触发重执行）；删除时同步移除内存条目与前缀树候选，提示立即失效，并异步调用新增的 `history_remove(id)` 删库。
- 说明：这是历史数据被污染，不是提示逻辑串类；新版本不会再产生这类跨类记录。
- 验证：`cargo test` 44 通过、`cargo clippy --all-targets -D warnings` 零告警、`npm run build` 通过。

## 2026-11-07 命令历史提示按 5 类 shell 严格隔离（修复跨 shell 串提示）

- 现象：在 Git Bash 里输入的命令，切到 CMD 后仍出现在历史补全弹窗里（上一版只是把异源候选「弱化显示」，没有真正隔离）。
- 归类规则（前后端一致，见 `shell_class`）：`cmd` → CMD、`powershell`/`pwsh` → PS、`gitbash`/`bash` → Bash、所有 `wsl-*` 发行版 → WSL、SSH 会话 → SSH；无法识别记为空串（未知）。
- 写入端归一：`history_add` 落库前把 shell 标识收敛到 5 类，同一命令只在同类内累加次数（WSL 不同发行版合并计数）。
- 读取端兼容：`history_list` / `history_frequent` 返回前再次归一，上一版按原始标识（如 `wsl-ubuntu-24.04`）落库的记录自动收敛。
- 前端补全严格过滤：`suggest` 只返回与当前会话同类别的候选，未记录来源的旧数据不再参与提示；弹窗底部标注当前提示属于哪类历史（`CMD 历史` / `Bash 历史` …）。
- 历史面板保留每条来源徽标，便于跨类翻查。
- 验证：`cargo test` 44 通过（新增 5 类归类与旧数据归一用例）、`cargo clippy --all-targets -D warnings` 零告警、`npm run build` 通过。

## 2026-11-07 命令历史按 shell 类型分类（提示区分来源）

- 需求：同一条命令可能在不同 shell（CMD / Git Bash / PowerShell / SSH）里执行，历史与提示应区分来源类型。
- 表 `command_history` 新增 `shell TEXT NOT NULL DEFAULT ''`：`(command, shell)` 组合才去重累加，`dir` 在 cmd 与 Git Bash 中各算各的次数；旧库启动时由 `PRAGMA table_info` 检测自动补列，旧记录标记为空串（来源未知）。
- 新增/修改命令：`history_add` 增加可选 `shell` 参数（去空白、统一小写后入库）；`history_list` / `history_frequent` 返回值增加 `shell`。
- 前端 `HistoryEntry` 增加 `shell`：`commandHistoryStore.add()` 按「命令 + shell」乐观更新与回填；前缀树按同一维度去重（`SUGGEST_CAP` 12→16 留出跨 shell 余量）。
- 补全排序：`suggest(prefix, limit, shell)` 同源（当前 shell）候选优先，其余按使用次数降序；同一条命令在多个 shell 都有记录时只展示最匹配的那条，避免重复行。
- 界面区分：`TerminalCanvas` 按会话推导当前 shell（SSH 记 `ssh`，本地取主机 shell 标识），候选弹窗每条显示 shell 徽标（同源强调色、异源弱化色）；`CommandHistoryPanel` 每条也显示来源徽标。
- 验证：`cargo test` 42 通过（新增「不同 shell 同名命令独立计数」与旧库 shell 迁移断言）、`cargo clippy --all-targets -D warnings` 零告警、`npm run build` 通过。

## 2026-11-07 修复命令历史被 shell 侧补全截断（补全提示内容残缺）

- 现象：输入 `cat packa` 后按 Tab 由 shell 补全为 `cat package.json` 再回车，历史里只存了按键缓冲 `cat packa`，前缀补全因此提示残缺命令。
- 原因：`lineBuf` 只统计经过 keydown 的字符，shell/readline 自己插入的补全字符不触发 keydown，两边不一致。
- 修复（三重保障）：
  1. **随快照同步**：`session-output` 收到画面后，若「输入起点→光标」的文本比缓冲更长且以缓冲为前缀，则把补全结果并回 `lineBuf`（只追加、不改写），补全后候选立即按完整命令刷新；
  2. **Enter 还原**：提交时优先取画面「输入起点→光标」文本；起点因滚动/重绘失效时，退回「用按键缓冲在可见行里找最后一次出现位置」的锚点法；仍失败才用按键缓冲；
  3. **坐标系修正**：屏上行按 `cursor_y - display_offset` 换算，滚动状态下也能定位输入行。
- 交互调整：`Tab` 不再被历史候选截走，交给 shell 做原生文件/命令补全；采用历史候选改为 `→` 或鼠标点击（`↑↓` 选择、`Esc` 关闭），避免两套补全互相抢占。
- 补全弹窗条目增加 `title`，长命令可悬停查看全文。
- 说明：修复只对后续记录生效；此前已存的残缺记录仍需在历史面板点「清空」后重建（或继续使用）。
- 验证：`npm run build` 通过。

## 2026-11-07 命令历史前缀补全（内存 Trie + 高频候选）

- 后端新增 `history_frequent(limit)`：按 `use_count DESC, time DESC` 返回高频命令（默认/上限 5000 条）；`history_list` 仍只返回最近 500 条供面板展示；数据库保留上限由 500 提升到 5000，窄化测试用 `insert_limited` 传入小上限，避免插入数千条拖慢用例。
- 前端新增 [historyTrie.ts](frontend/src/historyTrie.ts)：前缀树节点保存「经过该前缀的候选」（每个节点最多 12 条，按使用次数降序归位）；查询 O(前缀长度)，直接拿到排好序的候选，无需每次按键全量过滤排序。大小写不敏感匹配，返回原文条目。
- `commandHistoryStore` 启动时并行加载最近历史与高频历史（失败降级），构建前缀树；新增/重复执行时增量 `insert` 保持树内次数与排序最新，清空时重建空树。
- `TerminalCanvas` 键入 ≥2 个字符时在光标下方弹出候选（空间不足翻到上方）：`Tab` 补全（只发送缺失后半段）、`↑↓` 循环选择、`Esc` 关闭、鼠标点击采用；显示使用次数徽标（≥5 次强调色）。alt-screen（vim/top）或回看历史时自动收起，切换 pane 时隐藏。
- 验证：`cargo test`、`cargo clippy --all-targets -D warnings` 零告警、`npm run build` 通过。

## 2026-11-07 命令历史记录使用次数并标记高频命令

- 表新增 `use_count`（默认 1）：同命令再次执行时由「删旧插新」改为 `UPDATE` 计数 +1、刷新时间与来源并保留原 id（列表 key 稳定，排序改为按最近使用时间）。
- 旧库自动迁移：启动时 `PRAGMA table_info` 检测缺列并 `ALTER TABLE ... ADD COLUMN use_count ... DEFAULT 1`，已有历史不丢。
- 前端 `HistoryEntry` 增加 `useCount`，乐观更新时同步累加；命令历史面板每条显示 `×N`，≥5 次用强调色标记为高频，1 次不显示避免噪音。
- 验证：`cargo test` 40 通过（新增旧表迁移与计数累加测试）、`cargo clippy -D warnings` 零告警、`npm run build` 通过。

## 2026-11-07 命令历史改用 SQLite 持久化

- 前端 `commandHistoryStore` 不再使用 localStorage：启动时从后端加载一次；新增记录先乐观插入，落库后用返回的真实 id 回填；清空同步删库。
- 新增 [src/history.rs](src/history.rs)：rusqlite（bundled，免依赖系统 SQLite）单连接 + Mutex；表 `command_history(id, command, session_id, time)`，写入时先删同命令再插（去重保留最新），并按 id 倒序截断到 500 条；磁盘不可用时降级为内存库，不阻塞终端功能。
- 数据库路径与配置文件同策略：`config.rs` 抽出 `resolve_data_dir`（可执行程序同级有 `config.yaml` → 便携目录；否则 `~/.myterm`），`history.db` 与 `config.yaml` 同目录。
- 新增命令 `history_list` / `history_add` / `history_clear`。
- 验证：`cargo test` 39 通过（含新增去重与上限截断测试）、`cargo clippy -D warnings` 零告警、`npm run build` 通过。

## 2026-11-07 修复清屏（Ctrl+Shift+L）与 clear 不一致、顶部多空行

- 问题：清屏原实现向 shell 发送 Ctrl+L（`\x0c`），由 PSReadLine 自行滚屏清屏，会在顶部留一行空行，且不清回滚历史，与执行 `clear` 的屏幕结果不同。
- 实现：新增后端 `clear_session` 命令，向本地 VT 解析器喂入 `ED2 + ED3 + CUP`（清可见区、清 scrollback、光标回左上），并同步重置行时间戳与最大行号；前端快捷键与右键「清屏」改调该命令，不再写入 PTY，本地/SSH、PowerShell/CMD/Git Bash/WSL 行为统一。
- 验证：`cargo test` 37 通过（含新增 clear_screen 单测）、`cargo clippy -D warnings` 零告警、`npm run build` 通过。

## 2026-11-07 修复界面字号设置不生效

- 问题：设置「界面字号」后界面无变化。根因是 `applyUiFontSize` 只把 `--ui-font-size` 写入 `:root`，但全项目组件都写死 `font-size: 12px` 等固定值，没有任何地方消费该变量；且后端把范围 clamp 到 10-24，输入 40 会被收敛且输入框仍显示 40。
- 实现：
  - 22 个组件/样式中 120 处固定 `font-size: Npx` 改为 `calc(var(--ui-font-size) + (N-13)px)`（N=13 用 `var()`），默认 13 时视觉与改造前完全一致；终端网格字体不受影响（仍由 terminalFontSize 控制）。
  - `nerd-font.css` 的 `:root` 增加 `--ui-font-size: 13px` 初值，避免配置加载前首帧 `calc(var(...))` 失效回落。
  - `.sp-item`、StatusBar、TitleBar 固定 `height` 改 `min-height`，大字号时容器随文字撑开。
  - 设置页字号输入框 `@change` 时收敛到 10-24，并在说明中标注范围，解决「输入 40 但显示与生效不一致」。
- 验证：`npm run build` 通过（vue-tsc 0 错误）。

## 2026-11-07 config.yaml 生成带详细注释

- 需求：自动生成的 config.yaml 需要注释说明每项功能与可选值，否则不知如何手改。
- 实现（`src/config.rs`）：新增 `AppConfig::to_commented_yaml()`，用模板逐项输出「注释 + 当前值」；注释涵盖主题/光标样式/默认 shell/快捷键的可选值与数值范围（与 `sanitize()` 实际收敛范围一致）；字符串统一走 `yaml_quoted()` 双引号转义，空串与含 `\` `"` 的值不会破坏 YAML。
- `write()` 改用该模板，因此首次创建与设置页每次保存都保留完整注释（手改时自行新增的行内注释会在下次保存时被重写）。
- 测试：新增 `commented_yaml_is_parseable`（注释模板仍可反序列化）与 `quoted_scalar_escapes_special_chars`。
- 验证：`cargo test` 36 通过、`cargo clippy -D warnings` 零告警。

## 2026-11-07 设置项改为 YAML（~/.myterm/config.yaml）

- 需求：配置改用 YAML；默认 `~/.myterm/config.yaml`，若可执行程序同级存在配置文件则优先生效；首次启动文件不存在时自动在 `~/.myterm` 下创建（含目录）。
- 实现（`src/config.rs`）：
  - 新增 `serde_yaml 0.9`，文件常量改为 `config.yaml`；
  - 新增 `resolve_config_path()`：① 可执行文件同级 `config.yaml` 存在即用（便携/绿色版）；② 否则 `home_dir()/.myterm/config.yaml`（home 获取失败回退当前目录）；
  - `load()` 仅在文件缺失或 YAML 解析失败时补写默认配置（解析成功不再每次覆盖用户手改内容），写入前 `create_dir_all` 自动建 `~/.myterm`；
  - 原子写临时文件扩展名改为 `yaml.tmp`；
  - 测试：`partial_yaml_fills_defaults` + 新增 `yaml_roundtrip_keeps_fields`（校验 camelCase 键与嵌套 shortcuts）。
- 兼容性：旧 `config.json` 不再读取（首次启动会按默认值生成 config.yaml），设置页文案与注释同步更新。
- 验证：`cargo test` 35 通过、`cargo clippy -D warnings` 零告警、`npm run build` 通过。

## 2026-11-07 连接行悬停显示关闭小叉

- 需求：鼠标移到侧栏具体连接上时出现关闭小叉，点击即可关闭该连接。
- 实现（`SessionPanel.vue`）：会话行末尾新增 `.sp-close` 按钮，默认 `opacity: 0` 但始终占位（避免行内文字抖动），`hover` 时 150ms 渐显；点击 `stop` 冒泡后调用 `session.closeSession(s.id)`，与右键「关闭」同一路径；内联改名时不显示，避免与改名输入框冲突。

## 2026-11-07 侧栏连接树支持右键菜单

- 需求：主机节点右键可关闭该主机连接；具体连接右键支持关闭 / 复制 / 重命名。
- 实现：
  - `SessionPanel.vue`：主机与会话节点绑定 `contextmenu`，弹出 Teleport 到 body 的深色菜单（按视口裁剪、点击外部或 Esc 关闭，样式全部取主题变量）；
  - 主机菜单「关闭主机连接」→ `paneStore.closeHostTabs(hostId)`，关闭该主机全部终端 tab 与后端 PTY；
  - 连接菜单「关闭」→ 新增 `sessionStore.closeSession(id)`，内部走新增的 `paneStore.closeSessionById(id)`：本地 shell 会话 id 是 tab.id、SSH 会话 id 是 sessionId，统一按两者定位 tab 后关闭，无对应视图则直接关后端 PTY；
  - 「复制」→ `openHostNewTab(host)`，按同一主机配置（shell 或 SSH 参数）再开一个连接；「重命名」→ 复用连接树既有内联改名输入框。

## 2026-11-07 tab 滚动箭头改用 SVG 并在边界禁用

- 需求：箭头风格更精致（用 SVG 绘制），且滚到两端时不要消失，改为不可点击，避免连点时误触最右 tab 的 × 关闭。
- 实现（`PaneView.vue`）：
  - 箭头图标改为 12px 线条 chevron（`stroke: currentColor`，1.5px 圆头），不再依赖字体字符；
  - 新增 `hasTabOverflow`：仅 tab 溢出时两侧箭头同时出现（tab 少时完全不渲染）；
  - 到边界时按钮保留占位并 `disabled`，颜色降为 `--fg-subtle`、悬停不变亮，杜绝「箭头消失→连点落到关闭按钮」的误触。

## 2026-11-07 tab 溢出时出现左右滚动箭头

- 需求：tab 超过一屏出现横向滚动时，在 tab 栏左右两端各加一个箭头按钮用于滑动。
- 实现（`PaneView.vue`）：
  - 新增 `.tabbar-wrap` 包裹 tabbar，左右箭头作为独立 flex 项占位（不遮挡 tab 内容），仅在对应方向仍有未露出 tab 时显示；
  - 点击箭头按 180px 步长 `scrollBy({ behavior: "smooth" })` 平滑滚动；
  - 箭头显隐由 tabbar 的 `scroll`、`ResizeObserver`（窗口缩放/侧栏开合）以及 tab 增删/改名共同驱动。

## 2026-11-07 tab 栏横向滚动条改为覆盖式

- 问题：把底部内边距和滚动条厚度各减 2px 后，tab 下沿与栏底仍有空隙——空隙实际来自滚动条「占位」（有横向溢出时原生条固定占 4px 高度，未滚动时该带全空）。
- 修复（`PaneView.vue`）：原生横向滚动条高度压成 0（`::-webkit-scrollbar { height: 0 }`，`scrollbar-width: none`），不再占位；自绘 thumb 仍挂在不滚动的 `.pane-leaf` 上，悬浮于 tab 栏底部 4px 区域内，悬停/滚动时渐变浮现。滚轮与 Shift+滚轮横向滚动不受影响。

## 2026-11-07 收窄 tab 标签与滚动条之间的空隙

- 需求：tab 下沿与滚动条之间有一条明显空隙带，希望压缩该区域。
- 实现：`PaneView.vue` 去掉 tab 栏的 2px 底部内边距（`padding: 4px 6px 0`），横向滚动条占位由 6px 降到 4px；`overlayScrollbar.ts` 横向 thumb 改用独立的 4px 粗细（竖向仍保持 6px 便于拖拽），并同步贴底偏移计算。

## 2026-11-07 滚动条淡出更舒缓

- 需求：出现速度保持现状，消失动画再慢一些。
- 实现（`overlayScrollbar.ts`）：拆分为两个时长——淡入 350ms（保持快速响应）、淡出 900ms；`show()/hide()` 切换前分别设置 inline `transition` 时长，使本次变化立即按对应时长生效。滚动停止后的待机淡出延时由 700ms 调整为 1000ms。

## 2026-11-07 修复 tab 栏横向滚动条位置

- 现象：横向滚动条像贴在 tab 标签下沿，且下方留有空隙。
- 原因：
  1. 自绘层直接挂在 `.pane-tabbar`（它本身是滚动容器）上，thumb 处于滚动内容坐标系中，会随横向滚动一起位移；
  2. 横向 thumb 使用 `bottom: 1px`，与轨道底边存在间隙。
- 修复：`PaneView.vue` 把自绘层挂到不滚动的父级 `.pane-leaf`，位置由 tabbar 的矩形换算；`overlayScrollbar.ts` 横向挂宿主时改为 `top = 容器底边 - 6px - 1px`（贴轨道、避开底部边框），并为 tab 栏补 2px 底部内边距，让滚动条与 tab 之间留出呼吸空间。

## 2026-11-07 屏蔽空白区域的浏览器默认右键菜单

- 现象：在窗口空白处右键会弹出 WebView 的网页菜单（刷新、另存为、检查元素等），不符合桌面应用观感。
- 实现（`App.vue`）：全局 `contextmenu` 监听统一 `preventDefault`；
  - 终端画布自带的自绘右键菜单不受影响（其自身已 `preventDefault`，全局逻辑遇到 `defaultPrevented` 直接放行）；
  - `input / textarea / contenteditable` 保留原生编辑菜单（剪切/复制/粘贴），但终端透明 IME 承载层（`.term-ime`）除外。

## 2026-11-07 侧栏滚动条贴近分隔线

- 现象：侧栏滚动条离右边界（分隔线）较远，看起来悬在内容中间。
- 原因：自绘层挂在各滚动容器上，而面板容器因列表行内边距/布局内缩，右边缘并不在侧栏边界上。
- 修复：`overlayScrollbar.ts` 新增可选 `host` 参数——竖向滚动条改挂到侧栏根节点，按容器可视区换算坐标后固定贴右边界 1px 绘制；横向滚动条仍挂容器自身（贴边逻辑只对竖向成立）。`SidePanel.vue` 扫描时对竖向容器传入侧栏根节点。

## 2026-11-07 修复分屏时多个 pane 同时「激活」

- 现象：分屏后两个终端都显示实心光标；点击另一个 pane 后侧栏选中高亮不跟随，出现「A 有光标、侧栏却选中 B」的分裂状态。
- 根因：
  1. `TerminalCanvas` 绘制光标只看光标格是否在视口内，没有用 `props.active` 门控，导致非活动 pane 也画光标；
  2. `paneStore.activatePane` 只更新 `activePaneId`，不同步侧栏选中（同步逻辑只存在于 `activateTab`）。
- 修复：
  - `TerminalCanvas.vue`：光标绘制条件加 `props.active`，非活动终端不显示光标；`watch(props.active)` 在失去激活时也标脏重绘，否则会残留旧光标块。
  - `paneStore.ts`：`activatePane` 调用 `syncActiveSelection(paneId)`（该函数参数化并支持指定 pane），让侧栏选中跟随被点击 pane 的激活 tab；全局保持唯一活动 pane。

## 2026-11-07 滚动条改为覆盖式自绘，显隐带渐变

- 现象：上一版滚动条在悬停时瞬间出现/消失，太生硬；希望像 VSCode 一样渐变。
- 原因：WebView2 的 `::-webkit-scrollbar-thumb` 不支持 `transition`，只改颜色只能瞬切，CSS 层无法做动画。
- 实现：新增 `frontend/src/overlayScrollbar.ts`，在原生滚动条所在窄条区域叠加一层自绘 thumb，用 `opacity` 过渡（350ms）实现淡入淡出；滚动中保持可见，停止 700ms 后无悬停则淡出。自绘层 `pointer-events: none` 不拦截操作，原生滚动条保留占位与拖拽能力（视觉透明）。
  - `SidePanel.vue`：自动扫描侧栏内所有可滚动容器并挂载自绘条，`MutationObserver` 跟进动态新增内容，根节点销毁时统一清理。
  - `PaneView.vue`：tab 栏横向滚动条同样接入，随 `tabbarEl` 变化重挂、卸载时清理。
  - 原「悬停才显示」的原生 CSS 规则删除，原生条一律透明。

## 2026-11-07 修复连接过多挤占主机分组高度

- 现象：连接越来越多时，主机分组区被压缩，出现自己的滚动条、高度变小。
- 根因：分组区 `flex: 0 1 auto`（可收缩），连接区 `flex: 1 1 auto`（可增长）；两者基准高度之和超出容器时，负空间按比例分摊，分组区被一起压小。
- 修复（`SessionPanel.vue`）：
  - 分组区改为 `flex: 0 0 auto` + `max-height: 50%`：高度 = min(内容, 左栏一半)，永不因连接变多而收缩；超出半分后由自身列表滚动。
  - 连接区改为 `flex: 0 1 auto`：按内容高度、不主动撑满（连接少时紧贴分组区下方），空间不足时只收缩自己并在自身列表滚动；可使用分组区未占满的空闲空间，但不反向挤压分组区。

## 2026-11-07 滚动条改为悬停才显示

- 需求：滚动条在鼠标移上去时才显示，比常驻更清爽。
- 实现：滚动条轨道仍透明且保持占位（避免出现/消失时内容抖动），滑块默认 `transparent`；鼠标悬停该滚动容器时滑块显示为 `var(--border-strong)`，直接按住滑块时再提亮为 `var(--fg-subtle)`。
- 覆盖范围：侧栏所有面板滚动容器（`SidePanel.vue` 的 `.side-panel *`，含上轮的分区独立滚动）与主区 tab 栏横向滚动条（`PaneView.vue` 的 `.pane-tabbar`）；`scrollbar-color` 同步按悬停切换，兼顾新版 Chromium/Firefox 路径。

## 2026-11-07 左侧栏「主机分组 / 连接」改为各自独立滚动

- 需求：主机分组与连接两部分各用独立滚动条；主机分组有最大可用高度，未达上限时连接区紧跟其下，主机过多时分组区定高、连接不再下移。
- 实现：`SessionPanel.vue` 容器去掉整体 `overflow-y: auto`，改为 `overflow: hidden`；两个 section 标记为 `sp-section--groups` / `sp-section--connections`。
  - 主机分组：`flex: 0 1 auto` + `max-height: 50%`（内容少时贴合内容高度，超过左栏一半后内部滚动）。
  - 连接：`flex: 1 1 auto` + `min-height: 0`，列表区 `overflow-y: auto`，占满剩余高度独立滚动。
  - 分区标题 `.sp-head` 设 `flex-shrink: 0`，滚动只发生在列表区。
- 滚动条样式复用上一轮侧栏统一深色细条（`.side-panel *`），两区内部滚动均跟随主题。

## 2026-11-07 侧栏滚动条统一为主题深色细条

- 现象：打开多个连接后侧栏出现 WebView2 默认的浅色原生滚动条，与深色主题不一致。
- 原因：只有主区 tabbar 做了 `::-webkit-scrollbar` 定制，侧栏各面板的滚动容器（如 `SessionPanel` 的 `.session-panel`、`sp-list`、下拉列表等）仍用默认样式。
- 修复：`SidePanel.vue` 新增非 scoped 样式块，以 `.side-panel` 为根统一绘制 8px 细滚动条（透明轨道、`var(--border-strong)` 圆角 thumb、悬停 `var(--fg-subtle)`、隐藏箭头按钮），并用 `scrollbar-width/color` 覆盖可继承路径；对内部子组件（各面板）全部生效。

## 2026-11-07 修复关闭激活 tab 后侧栏选中焦点丢失

- 现象：打开两个 tab 并选中第二个，关闭第二个后侧栏的选中高亮消失，但键盘输入实际已落到第一个 tab（主区视觉与侧栏状态不一致）。
- 根因：`paneStore.closeTab` 只把 leaf 的 `activeTabId` 回退到相邻 tab，没有同步 `sessionStore` 的 `selectedHostId / selectedSessionId`（该同步原先只在 `activateTab` 里做）。
- 修复：新增内部 `syncActiveSelection()`，在「关闭的是活动 pane 的激活 tab」时调用，使侧栏选中焦点跟随回退后的 tab；树已空时清空选中。非活动 pane 关闭 tab 不受影响。

## 2026-11-07 tab 右键菜单新增「关闭标签页」

- 需求：在 tab 页右键菜单增加关闭功能，关闭当前 tab。
- 实现：`PaneView.vue` 右键菜单在「复制标签页」下新增「关闭标签页」，复用 × 按钮的 `closeTabAndSession`：终端 tab 同步 `close_session` 关闭后端 PTY，群发视图 tab 仅移除视图（无对应单会话）。
- 菜单顺序：重命名 / 复制标签页 / 关闭标签页 / 分隔线 / 向右拆分 / 向下拆分。

## 2026-11-07 移除标题栏搜索框

- 需求：去掉标题栏中间的搜索框。
- 实现：`TitleBar.vue` 删除 `.tb-center` 搜索输入框及其样式（`.tb-center` / `.tb-search`），标题栏只保留左侧 logo + 菜单与右侧布局/窗口按钮，中间空白仍可拖拽或双击最大化。
- 搜索入口不变：活动栏「搜索」图标、侧栏搜索面板、全局快捷键 `Ctrl+Shift+F`。

## 2026-11-07 tab 右键菜单新增「复制标签页」

- 需求：在 tab 页右键菜单增加复制功能，复制当前 tab。
- 实现：`paneStore.duplicateTab(paneId, tabId)` —— 按原 tab 的 shell / cwd / SSH 连接参数（含密码或密钥引用）生成新的独立 sessionId，标题沿用「序号. 名称」编号规则，新 tab 紧挨原 tab 右侧插入并通过 `activateTab` 激活（同步左侧主机与会话选中态）。
- 菜单：`PaneView.vue` 右键菜单在「重命名」下新增「复制标签页」；群发视图 tab 无单会话，该项禁用置灰。
- 边界：复制沿用 tab 创建时记录的 cwd，不跟踪原终端运行中的当前目录（后端未暴露该信息）。

## 2026-11-07 终端粘贴/复制改走系统原生剪贴板（去掉网页权限弹窗）

- 现象：在终端里粘贴时弹出「http://localhost:52173 想要查看复制到剪贴板的文本和图像」的允许/阻止提示，像网页一样。
- 根因：粘贴走 `navigator.clipboard.readText()`，这是 WebView 的网页剪贴板 API，Chromium 会按站点权限弹窗确认。
- 修复：
  1. `Cargo.toml` 引入 `tauri-plugin-clipboard-manager = "2"`，`src/main.rs` 新增 `mod clipboard` 并注册插件。
  2. 新增 `src/clipboard.rs`：`read_clipboard_text` / `write_clipboard_text` 两个 command，由 Rust 侧通过 `ClipboardExt` 直接读写 Windows 系统剪贴板。
  3. `TerminalCanvas.vue`：右键「粘贴」与配置快捷键 `Ctrl+Shift+V` 改为 `invoke("read_clipboard_text")`；「复制选区」改为 `invoke("write_clipboard_text")`；保留 textarea 原生 `paste` 事件路径（该路径本就不会弹权限框）。
- 结果：粘贴/复制不再出现任何网页式权限提示；换行归一化（`\r`）与命令历史采集逻辑不变。

## 2026-11-07 修复右键打开菜单时选区高亮消失

- 现象：选中一片文本后点右键准备复制，高亮选区立即消失。
- 根因：`mousedown` 未区分按键，右键也进入「单击选择」分支，把选区重置为点击处的零宽选区（随后 mouseup 因零宽而清空选区）。
- 修复：`TerminalCanvas.onMouseDown` 仅处理左键（`e.button !== 0` 直接返回）；右键仅定位菜单并聚焦 IME 承载层，选区状态保持不变，菜单里的「复制选区」正常可用。

## 2026-11-07 Phase 7/8/9 实现（配置系统 / 剪贴板 / 命令面板与命令历史）

### Phase 7：config.json 配置系统 + 主题体系（commit 961a79a）

- 后端新增 `src/config.rs`：config.json 存于 Tauri 应用配置目录，camelCase 字段 + `#[serde(default)]` 缺字段补默认 + 数值收敛（字号/回滚/超时等）+ 临时文件 rename 原子写入；提供 `get_config` / `set_config` / `reset_config`。
- 回滚行数接入真实会话：`TermState::new_with_history` 按配置创建历史环形区（默认 10000，范围 1000~100000），本地 PTY 与 SSH 均生效；已打开会话需新建后才使用新值。
- 前端新增 `stores/configStore.ts`：启动加载 → 组件直接 v-model 改字段 → deep watch 统一应用主题/字号 + 250ms 防抖落盘；后端不可用时回退默认值。
- 新增 `theme.ts` 5 套主题（Mocha / Macchiato / Frappé / Dracula / 高对比度），每套含界面语义色 + 终端 16 色板；`applyTheme` 写 `:root` CSS 变量，组件样式统一引用变量（19 个组件 318 处硬编码色迁移为变量），终端 Canvas 按主题色板重绘。
- 设置页改为真实配置：外观（主题/语言/界面字号/终端字号/光标样式/闪烁/行号/时间戳）、终端（回滚/复制裁剪/关闭确认/默认 Shell）、连接（超时/保活）、快捷键（6 项可编辑）、系统集成（右键菜单）共 20+ 项；新增「恢复默认」与保存状态提示。
- 新增主区「主题页」（`ThemePage.vue` + ActivityBar 第 9 个入口）：5 张主题预览卡（含 ANSI 色条）点击即生效；设置页「主题」项提供「预览」跳转。
- 终端字号/光标样式/闪烁/主题均实时生效：字号变化重测 grid 并通知 PTY resize，光标支持 block/bar/underline 与 530ms 闪烁。
- 初版说明（待后续微调）：`connectTimeoutSecs`/`keepaliveSecs` 已持久化但尚未接入 russh 连接参数；`confirmCloseRunning` 已持久化但关闭确认尚未接入；`language` 仅记录，仅少量文案可跟随；部分弹窗/面板内部配色仍为默认深色。

### Phase 8：剪贴板 + 终端右键菜单（commit f01e4df）

- 终端右键菜单：复制选区 / 粘贴 / 清屏；点击外部、Esc、窗口失焦均关闭；菜单用 fixed 定位在鼠标处。
- 配置化快捷键：复制 `Ctrl+Shift+C`、粘贴 `Ctrl+Shift+V`、清屏 `Ctrl+Shift+K`（设置页可改；终端内 Ctrl+C 仍是 SIGINT）。
- 粘贴统一换行为 `\r`（PTY 需回车才执行），多行粘贴逐行执行；IME 承载层拦截原生 paste，避免“浏览器插入 + 我们写 PTY”重复。
- 复制去行尾空白改为读取 `config.copyTrimTrailing`；新增 `shortcuts.ts` 组合键归一化（大小写/顺序无关），供终端与全局快捷键共用。

### Phase 9：命令面板 + 命令历史（commit 0a11654、ab53eb7）

- 命令面板（`CommandPalette.vue`）：`Ctrl+Shift+P` 呼出，模糊过滤、↑/↓/Enter/Esc、鼠标点击；内置 15+ 命令（新建终端/关闭标签/清屏/搜索/命令历史/设置/主题页/5 套主题切换/行号/时间戳/恢复默认），命令列表随 store 状态动态生成。
- 全局快捷键（App.vue 捕获阶段）：`Ctrl+Shift+F` 打开搜索面板并聚焦输入框；`Ctrl+Shift+T` 新建终端；输入框内不触发，终端 IME 承载层例外（终端聚焦时快捷键仍可用）。
- 命令历史（`commandHistoryStore.ts` + `CommandHistoryPanel.vue`）：TerminalCanvas 采集输入行（含 IME 上屏、多行粘贴；Enter 提交，Esc/Ctrl+C 丢弃），跨 pane 汇总、localStorage 持久化、上限 500 条、同命令去重保留最新；面板支持跨 pane 关键字搜索、来源 tab 与时间展示、点击即写入活动会话并回车重执行，可一键清空。
- 说明：历史为「输入回显」级近似记录，shell 内方向键调历史/复杂行编辑可能与缓冲不一致；精确语义以 shell 自身 history 为准。

## 2026-11-07 设置页新增「资源管理器右键菜单」集成

- 背景/动机：用户要求在设置里增加配置项，把 MyTerm 集成到资源管理器右键菜单——在某个文件夹（或其空白处）右键可选「用 MyTerm 打开」，即自动新建一个 tab 并把目录切到该文件夹。
- 关键改动点（后端）：
  1. 新增 `src/shell_integration.rs`：只写当前用户注册表（HKCU，免管理员权限）——`Directory\shell\MyTerm`（文件夹本体，参数 `%1`）与 `Directory\Background\shell\MyTerm`（目录空白处，参数 `%V`），菜单命令为 `"<exe>" "<目录>"`；提供 `shell_integration_status`（`reg query` 判定是否已注册）、`set_shell_integration(enabled)`（`reg add`/`reg delete`，幂等）、`take_open_directory`（取走首次启动携带的目录）。统一用 `reg.exe` 子进程，不引入 `winreg` 新依赖。
  2. `Cargo.toml` 增加 `tauri-plugin-single-instance = "2"`：已运行实例被二次唤起时不再开新进程，而是 `unminimize + set_focus` 并向主窗口 `emit("open-directory", dir)`。
  3. `main.rs`：注册单实例插件（回调里用 `shell_integration::directory_arg` 解析首个「确实存在的目录」参数）；`.manage(PendingOpenDirectory::new(启动参数中的目录))` 解决**首次启动**时前端尚未挂上 `listen` 的时序丢事件问题；注册三个新 command。
  4. `session/local.rs`：`spawn_local_session` 改为参数对象 `LocalSessionSpec { session_id, shell, exec_override, cols, rows, cwd }`（同时修掉 clippy `too_many_arguments 8/7`），并新增 `cwd`——PTY spawn 时直接 `command.cwd(dir)`，目录不存在则回退 shell 默认目录，避免 spawn 直接失败；`session/mod.rs` 的 `create_session` 增加 `cwd` 参数并改用参数对象调用。
- 关键改动点（前端）：`paneStore` 的 `TermTab` 增加 `cwd?` 并新增 `openDirectoryTab(dir)`（固定用 PowerShell 在活动 pane 新建 tab，不复用上次选择的 shell）；`PaneView` → `TerminalCanvas` 透传 `:cwd`，`create_session` invoke 带上 `cwd`；`App.vue` 同时监听 `open-directory` 事件与首次启动的 `take_open_directory`；`SettingsPage` 新增「系统集成」分组 + 开关（先写后端再更新 UI，失败回滚显示）。
- 约束与权衡：`cwd` 在 spawn 时设置而非事后发 `cd`，无闪烁且语义清晰；菜单项固定新开 tab 而不复用已有 tab，符合「在当前窗口新开 tab」的诉求；`reg add` 失败会把 stderr 回传给前端便于提示。注意：dev 模式下注册的是 `target\debug\myterm.exe`，实机验证需用打包后的安装版，或在 dev 下重新点一次开关以刷新 exe 路径。
- 验证：`cargo clippy --all-targets -- -D warnings` 零告警、`cargo test` 32 passed、`npm run build` 通过。实机需验：设置页打开开关 → 资源管理器右键文件夹/空白处出现「用 MyTerm 打开」→ 点击后（未运行则启动、已运行则聚焦）新建 tab 且提示符目录即为该文件夹；关闭开关后菜单项消失。

## 2026-11-07 修复中文输入被打断（组字期间 input 被误发送）

- 背景/动机：上一版 IME 承载层上线后，用户反馈「候选框闪一下就消失、有的汉字能输入有的不能、输入内容乱」。根因是组字期间浏览器持续派发 `input` 事件（内容为未上屏的拼音字母），`onImeInput` 未区分组合态，把这些拼音当文本写进 PTY 并**清空承载层**——直接摧毁输入法内部组字状态，导致候选窗闪退与上屏丢字。
- 关键改动点（`TerminalCanvas.vue`）：
  1. 新增模块内 `composing` 标志，`compositionstart` 置 true（同时清空承载层）、`compositionend` 置 false；`onKeydown` 首行判断改为 `composing || e.isComposing || keyCode===229`，补上部分输入法不提供 `isComposing` 的缺口。
  2. `onImeInput` 首行 `if (InputEvent.isComposing) return;`——组字中的 input 一律丢弃，彻底不再打断输入法。
  3. 新增 `imeEndedAt` 时间戳：抑制「候选窗回车选词」紧跟的 Enter keydown（60ms），避免选词确认被当成命令提交；`onImeInput` 在组字结束后 30ms 内丢弃补发的 input，避免同一段中文重复写入（部分输入法 compositionend 后会再发一次带最终文本的 input）。
- 约束与权衡：60ms/30ms 时间窗为经验值，覆盖「选词回车」「补发 input」两类常见时序；若用户在上屏后 60ms 内立刻按回车执行命令，该次回车会被吞掉（可再按一次），概率极低。未引入 xterm.js 的屏外 textarea 方案，保持候选窗跟随光标。
- 验证：`npm run build` 通过。实机需验：中文输入法连续上屏多个词组不闪退、不丢字、不重复；用回车选词后不会误执行命令；英文与快捷键行为不变。

## 2026-11-07 终端支持中文输入（IME 承载层）

- 背景/动机：用户反馈终端内无法输入中文。根因是键盘事件直接挂在 `<canvas>` 上——Canvas 不可编辑，Windows/WebView2 的输入法不会在非可编辑元素上启动组字，`compositionend` 几乎不会触发；且 `onKeydown` 对所有按键无条件 `preventDefault`，即使有组字事件也会被打断。
- 关键改动点（`TerminalCanvas.vue`）：
  1. 新增透明 `<textarea class="term-ime">` 作为 IME 承载层，持有键盘焦点（`canvas` 的 `tabindex/keydown/focus/blur` 全部迁移到它）；`position:absolute; width:1px; height:1em; opacity:0`，在 draw 中跟随光标格定位（CSS px，位置未变不写 style），让候选窗贴近输入处。
  2. `onKeydown` 首行加 `if (e.isComposing || e.keyCode === 229) return;`——组字期间不 `preventDefault`、不 `stopPropagation`，交还 IME 处理。
  3. `onCompositionEnd` 取 `e.data`（兜底 `ta.value`）后**立即清空承载层**再 `write_session`；新增 `onImeInput` 兜底粘贴/语音等非组合上屏路径（读到空值不重复发送）。
  4. 所有焦点入口（激活切换、画布点击、窗口 resize 夺焦、`defineExpose.focus`）由 `canvasEl.focus()` 改为 `imeEl.focus()`；`onWindowResize` 的「避免抢焦点」判断排除本终端 IME 层，避免把自身误判为别处输入框。
- 约束与权衡：`write_session` 后端用 `text.into_bytes()`（UTF-8）直写 PTY，ConPTY 与 MSYS 均按 UTF-8 接收，无需改动后端；不引入 xterm.js 式屏外 textarea（屏外会导致候选窗偏离），采用 1px 光标跟随方案；IME 组字期间按键会冒泡到全局快捷键监听（组字键多为字母，影响可忽略）。
- 验证：`npm run build` 通过。实机需验：切换中文输入法 → 输入拼音候选 → 回车/空格上屏，PowerShell/Git Bash 中显示并执行（如 `echo 中文`）；英文按键、`Ctrl+C`、方向键、页滚动、粘贴均保持原行为。

## 2026-11-07 Tab 右键菜单新增「重命名」

- 背景/动机：tab 改名目前只能靠两次有间隔的单击（Windows 资源管理器式）触发，发现性差、不好用；用户要求右键菜单也提供改名入口。
- 关键改动点（`PaneView.vue`）：右键菜单在「向右拆分 / 向下拆分」之上新增「重命名」项并加一条 `.ctx-sep` 分隔线；新增 `renameFromMenu()` 复用 `startTabRename()`，与双击改名共用同一套内联输入状态与提交/取消逻辑（回车提交、Esc 取消、失焦提交）。
- 顺带修复：全局 `pointerdown`（window 捕获阶段）原来无条件关闭菜单，会在 `pointerup` 前移除菜单 DOM，导致菜单项 `click` 落空（拆分项同样有此隐患）；改为新增 `menuEl` ref，点击落在菜单内部时直接 return 不关闭。Teleport 内的 ref 可正常绑定到实际 DOM。
- 约束与权衡：不改动既有双击改名逻辑与其时间窗口规则；菜单仍是 Teleport 到 body 的 fixed 定位，保持不被 pane overflow 裁剪。
- 验证：`npm run build` 通过。实机右键 tab → 点「重命名」→ 标签进入输入态，回车/失焦保存、Esc 取消；右键拆分项点击也应更稳定。

## 2026-11-07 TabBar 激活 tab 自动滚入可视区

- 背景/动机：tab 开多后横向溢出，新打开的 tab 定位在视口右侧之外，标签不可见，必须手动拖滚动条才能找到，与 VSCode「激活编辑器自动滚动到可见」的体验不符。
- 关键改动点（`PaneView.vue`）：新增 `tabbarEl` ref 绑定 `.pane-tabbar`；`revealActiveTab()` 用 `getBoundingClientRect` 对比 tabbar 与 `.t-tab.is-active`，左侧被裁则 `scrollLeft` 左移、右侧被裁则右移，只做**最小幅度**滚动、两端留 6px（与 tabbar 内边距一致），已可见时完全不滚动；`watch` 监听 leaf 节点 `activeTabId`，`nextTick` 后执行（保证新 tab DOM 已插入可测量），`immediate` 覆盖初次挂载；split 节点返回 `null` 天然跳过。
- 约束与权衡：仅监听激活 tab 变化，不额外挂 ResizeObserver——窗口缩放导致激活 tab 被裁属独立场景，可后续按需补；未使用 `scrollIntoView`（会连带滚动祖先容器/页面），直接算 `scrollLeft` 更可控。
- 验证：`npm run build` 通过。实机开 10+ 个 tab：新开一个应自动滚到可见；点击左侧被裁 tab 应自动左滚；关闭末尾 tab 后激活项也应回到可见区。

## 2026-11-07 TabBar 横向滚动条改为 VSCode 风格细暗条

- 背景/动机：tab 开多后 `.pane-tabbar`（`overflow-x: auto`）露出 WebView2 默认滚动条——浅色、带两端三角箭头按钮、高 17px，与深色主题完全违和（用户截图确认）。
- 关键改动点（仅 `PaneView.vue` 的 `.pane-tabbar` 样式）：加 `scrollbar-width: thin` + `scrollbar-color: #45475a transparent`（Firefox/标准属性兜底）；`::-webkit-scrollbar` 高度 6px、track 透明、thumb `#45475a` 圆角 3px、hover 提亮为 `#585b70`（Mocha surface1→surface2）；`::-webkit-scrollbar-button` 置 `display: none` 去掉箭头按钮。6px 而非更细的 4px，兼顾低调与可拖拽。
- 约束与权衡：只改滚动条视觉，不动 tab 宽度/收缩策略与横向滚动交互；滚动条出现时 tabbar 自然增高 6px（Chromium 自定义滚动条仍占位），pane 内容区随之少 6px，终端已有 resize 逻辑可自适应，未做 overlay 悬浮（需 JS 实现，超出本次需求）。
- 验证：`npm run build` 通过。实机开 8+ 个 tab 确认：滚动条为深灰细条、无箭头按钮、悬停变亮。

## 2026-11-07 主机分组树移除常驻选中高亮（仅保留 hover）

- 背景/动机：上一轮把「连接」段主机父节点改为仅折叠时高亮后，用户指出「连接」段**上面**的「主机分组」树里仍有常驻选中态（即 `GroupTree` 主机项按 `selectedHostId` 常亮）。按同一规则，分组树不应一直显示选中块，只有鼠标移入/点击时才有视觉反馈。
- 关键改动点（仅 `GroupTree.vue`）：主机项 `:class` 移除 `sel: session.selectedHostId === h.id`，保留拖拽 `drop-before/drop-after` 状态；同步删除 scoped 样式里已无引用的 `.sp-item.sel` 规则（避免死样式）。
- 约束与权衡：只调整视觉，不动 `selectHost`/`onHostClick` 逻辑——单击仍选中主机（驱动主区联动与连接树），只是不再常驻高亮；hover（`.sp-item:hover` 灰底）与拖拽指示不受影响。「连接」段的主机父节点规则（仅折叠时高亮）保持不变。
- 验证：`npm run build` 通过。实机检查：分组树主机项无操作时无底色，hover 有灰底，拖拽前后插入线正常。

## 2026-11-07 连接树选中态：主机父节点仅折叠时高亮

- 背景/动机：用户反馈连接树默认一直有选中态、过于突兀，要求「具体连接（会话）才高亮，分组（主机父节点）默认不高亮，只有收缩时才高亮」。原实现父节点 `sel` 仅按 `selectedHostId` 判定，而主区切 tab 会自动 `selectHost` 并自动展开该主机，导致展开态下父节点与当前会话子节点**同时高亮**，形成上下两块常驻色块。
- 关键改动点（仅 `SessionPanel.vue` 模板）：父节点 class 由 `{ sel: selectedHostId === host.id }` 改为 `{ sel: selectedHostId === host.id && !isExpanded(host.id) }`。展开时高亮只落在具体会话子节点；折叠时子节点不可见，由父节点承载该分组的选中指示。hover 效果（`.sp-item:hover` 灰底）保持不变。
- 约束与权衡：不改 store 选中逻辑（`selectedHostId/selectedSessionId` 仍驱动主区联动与 `selectedSession`）；第一段「主机分组」树的主机项即具体连接、无子级展开，保持原选中高亮不变。副作用：展开态下点击主机若该主机无选中会话，则无高亮反馈——符合「展开时只有具体连接高亮」的要求。
- 验证：`npm run build` 通过。实机检查：展开主机 → 仅会话行高亮；折叠主机 → 主机行高亮；hover 各项正常。

## 2026-11-07 侧栏列表选中态配色：纯灰亮块 → 低饱和主题蓝 + accent 条

- 背景/动机：用户反馈左边栏列表选择状态突兀。原 `.sp-item.sel` 为纯灰 `#45475a`（Mocha surface1），在 `#181825` 深底上形成高亮灰白块，无色相、与 accent 蓝不呼应。
- 关键改动点：`side-panel-shared.css` 与 `GroupTree.vue`（scoped 重复定义）的 `.sp-item.sel` 统一改为 `rgba(137, 180, 250, 0.14)` + `box-shadow: inset 2px 0 0 #89b4fa`——VSCode 树选中风格：带色相的弱填充 + 左侧 2px accent 条；hover（`#313244`）与选中（蓝调弱填充）在色相上区分开，选中项上 hover 叠加自然。
- 约束与权衡：分组树/连接树两处共用 `.sp-item.sel`，GroupTree 未引 shared css（历史独立样式），故两处同步修改保持一致；SftpPanel 的 `.sftp-row.sel`（`rgba(137,180,250,0.18)`）已是同风格低饱和蓝，未动；弹窗/菜单类选中（NewHostDialog/SearchPanel/TitleBar）非侧栏列表场景，不在本次范围。
- 验证：`npm run build` 通过。实机刷新后侧栏点选主机/会话确认新选中态。

## 2026-11-07 侧边栏：「已连接主机」与「连接」整合为可展开连接树

- 背景/动机：用户要求把侧边栏里平级的「已连接主机」和「连接」两段整合到一起，形成可展开的 tree。原来两段是 `SessionPanel.vue` 内两个平级 `<section>`：第二段平铺 `session.connectedHostList`（点击只 `selectHost`），第三段平铺 `session.selectedHostSessions`（依赖 `selectedHostId` 单向联动），不是父子关系；`panelStore` 里与之相关的面板 id 只有 `sessions`，并非两个独立面板。
- 关键改动点：
  1. `frontend/src/stores/sessionStore.ts`：把 `selectedHostSessions` 内联的「按主机取会话」逻辑抽成通用函数 `hostSessions(hostId)`（本地 shell 主机会话动态取自主区 tab 并按 `hostId` 汇总、其余取 Rust 会话列表），并导出；`selectedHostSessions` 改为委托它的 computed，**保留原有导出**（`selectedSession` / `MainArea`、`connectedHostList` / `StatusBar` 均依赖，不能删）。`connectedHostList` 保留为树的父节点列表。同步更新顶部「三段式 + 数据 100% 前端占位」的过时注释。
  2. `frontend/src/components/SessionPanel.vue`：三段式改为两段式——第一段「主机分组」不变；原第 2、3 段合并为一个标题为「连接」的 tree section。每个已连接主机是**父节点**（新增 caret 展开箭头 + 原有状态点/图标/名称/会话数 badge），点击 `toggleHost` 展开或折叠并 `selectHost`；其下 `hostSessions(host.id)` 生成的会话是**子节点**（缩进 + 左侧引导线），点击切会话、两次有间隔单击内联改名、空态「该主机暂无会话」均保留。新增 `connectionTree` computed 一次性生成 `{host, sessions}[]`，模板不重复查询；展开状态 `expandedHosts`（按 hostId，可同时展开多个主机），`watch(selectedHostId)` 在从未手动折叠过时自动展开，保持主区切 tab 的联动体验；`allCollapsed` / `toggleAll` 纳入主机节点，折叠所有/展开所有仍一键切换。点击会话子节点时**先 `selectHost(hostId)` 再 `selectSession`**，否则展开非选中主机的会话时 `selectedHostSessions` / `selectedSession` 仍指向旧主机，`MainArea` 不会切换。
  3. 注释同步：`SidePanel.vue`（三段式 → 两段式）、`GroupTree.vue`（第二/三段描述 → 连接树）、`sessionStore.ts` 的 `renameSession` 注释。`side-panel-shared.css` 未改，树层级样式写在 `SessionPanel.vue` 的 scoped 样式里。
- 约束与权衡：只改前端展示结构，后端 / Rust / session-list 协议零改动；纯前端局部 `expandedHosts` 不持久化（刷新重置，与 `collapsed` 一致）。`allHosts` 仍只汇总顶层 `g.hosts`，嵌套子分组里的主机不会出现在连接树父节点列表——这是原第二段就存在的既有行为，本次未扩大范围修正。选中高亮依赖 `openTerminalForHost` 中 `tab.id === sessionId`，已核对成立。未引入新依赖、未加新组件。
- 验证：`npm run build`（`vue-tsc` 类型检查 + vite，103 模块）通过、IDE lint 0 条；`cargo fmt --all --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo clippy --release -- -D warnings`、`cargo test` 均通过（后端未改动，确认无回归）。实机效果建议 `npm run tauri dev` 打开多个本地终端后展开/折叠主机节点、点会话子节点切换、试折叠所有/展开所有。

## 2026-11-07 本地环境：管理员 CMD 改名 + 固定展示顺序

- 背景/动机：用户要求把「管理员 CMD」改名为「命令提示符（管理员CMD）」，并把「本地环境」分组顺序调整为 CMD → PowerShell → Git Bash → WSL。此前顺序由 `SessionManager::snapshot()` 的 `group → display_name` 字典序决定（中文名按 Unicode 码点排，CMD/管理员 CMD 落到末尾），与用户期望不符。
- 关键改动点：
  1. `src/session/local.rs`：`detect_local_shells()` 的候选项展示名 `("admincmd", "管理员 CMD")` 改为 `("admincmd", "命令提示符（管理员CMD）")`。**只改展示名**，`id` 仍为 `admincmd`（前端按 `host_id` 的 `local-` 后缀推导 shell 种类、后端 `create_session` 也据此解析，图标/启动逻辑零影响）。
  2. `src/session/mod.rs`：新增常量 `LOCAL_ENV_GROUP`（与前端同名常量一致，`seed_local_shells` 改用它，消除字面量重复）与排序键函数 `local_shell_order(host_id)`，按 `local-` 后缀映射为 CMD(0，含 admincmd) → PowerShell(1，含 pwsh) → Git Bash(2) → WSL(3，`wsl-*`)，未知 id 排末尾。`snapshot()` 排序改为：先按 group；仅「本地环境」组内按该次序（同类别内再按 display_name 兜底），其它分组保持原字典序。前端按推送顺序插入分组树且无二次排序，故此处即最终展示顺序。
  3. 新增 `#[cfg(test)] mod tests` 2 个单测：排序键的四类次序与同类变体/未知项归类；端到端 `snapshot()` 顺序断言（故意乱序 seed，断言输出为 `命令提示符 (CMD)` / `命令提示符（管理员CMD）` / `PowerShell` / `PowerShell 7` / `Git Bash` / `Ubuntu-22.04`）。
- 约束与权衡：用户只点了四类主次序，未单列管理员 CMD 与 PowerShell 7——按同类归组处理（管理员 CMD 紧跟 CMD、PowerShell 7 紧跟 PowerShell）；若希望它们另排，改 `local_shell_order` 一行即可。排序键按 `host_id` 而非展示名分类，故以后改名不会打乱顺序；会话列表排序、SSH/测试分组的字典序均未改变。**需重启应用**：主机条目是启动时 seed 的纯内存数据，改名与顺序都要重启后重新推送 `session-list` 才生效。
- 验证：`cargo test` 31/31 通过（含新增 2 个）、`cargo fmt --all --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo clippy --release -- -D warnings`、`npm run build` 均通过。

## 2026-11-07 从「本地环境」移除 Docker Desktop 内部 WSL 发行版

- 背景/动机：用户反馈 `docker-desktop` 不好用，决定先移除。报错 `无法将磁盘 "\\?\D:\dockerData\DockerDesktopWSL\main\ext4.vhdx" 附加到 WSL2 … MountVhd/HCS/ERROR_PATH_NOT_FOUND`。该条目不是前端硬编码，而是 `detect_local_shells_deep()` 通过 `wsl.exe -l -q` 枚举发行版后，经 `SessionManager::seed_local_shells*` 生成 `local-wsl-docker-desktop` 主机并随 `session-list` 推送到左侧「本地环境」。本机实测输出为 `Ubuntu-22.04` / `docker-desktop` / `docker-desktop-data`。
- 判断依据：`docker-desktop` 与 `docker-desktop-data` 是 Docker Desktop 自行管理的 WSL2 后端**内部发行版**——没有可交互登录 shell、不提供用户环境，且依赖 `ext4.vhdx` 数据盘；数据盘缺失时 `wsl -d` 必然挂载失败。把它们当成普通发行版列成可双击终端，是一条点开就失败的死条目。故从「可交互 shell 枚举」中排除，而非修补启动命令。
- 关键改动点（仅 `src/session/local.rs`）：
  1. 新增 `DOCKER_INTERNAL_DISTROS` 常量与 `is_docker_internal_distro()`（大小写不敏感精确匹配两个内部发行版名，不误伤 `docker-desktop-user` 之类自定义发行版）。
  2. 把原 `enumerate_wsl_distros()` 内联的「去 BOM / 去 `*` 默认标记 / 丢空行」清理链抽成纯函数 `parse_wsl_distro_list()`，并在其中追加 Docker 过滤；`enumerate_wsl_distros()` 改为调用它，行为不变、可单测。
  3. 更新 `detect_local_shells_deep()` 与枚举函数的文档注释，说明只列可交互发行版。
  4. 新增 `#[cfg(test)] mod tests` 3 个单测：大小写不敏感过滤且普通发行版不被误排除、模拟 `wsl -l -q` 输出（BOM / `*` / CRLF / 空行 / 两个 Docker 发行版）后只剩 `Ubuntu-22.04` 与 `Debian`、无 Docker 时列表不变。
- 约束与权衡：seed 是纯内存 `or_insert_with`、前端分组树无持久化，故**需重启应用**条目才会消失；本次只是不再生成主机条目，未卸载 Docker Desktop、未注销 WSL 发行版、未改动用户数据。其余 WSL 发行版（如 `Ubuntu-22.04`）与全部本地 shell 不受影响；`detect_local_shells()` 快速检测路径本来就不含 WSL，无需改动。若日后 Docker Desktop 改用别的内部发行版名，只需扩充常量。
- 验证：`cargo test` 29/29 通过（含新增 3 个）、`cargo fmt --all --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo clippy --release -- -D warnings`、`npm run build` 均通过。

## 2026-11-07 光标偏右：Canvas 文字绘制与网格用了两套宽度基准（全局修复）

- 背景/动机：用户截图反馈 CMD **和** PowerShell 的光标都偏右两格、Git Bash 不偏。关键判据：PowerShell 本次完全未改动（上一轮 PROMPT 只动了 CMD），却同样偏右 → 与 PROMPT / 后端光标列 / ConPTY 定位序列都无关，是前端渲染的共性问题；Git Bash 输入行只有 `$ x`（col 2）看不出，CMD/PowerShell 提示符 16~21 列才明显，说明偏差**随列号累积**。
- 定量诊断（两个临时实证，跑完即删）：
  1. 解析打包的 `AdwaitaMonoNerdFont-Regular.ttf`（`hmtx`/`cmap`）：unitsPerEm=1000，所有 ASCII glyph advance=600 → 14px 下真实字宽 **8.400px**；而 `updateMetrics()` 用 `cellW = Math.ceil(measureText("W").width) = 9`。
  2. 根因：文字由 `ctx.fillText(run.text, x, ...)` **整串一次绘制**，浏览器按真实浮点字宽 8.4px/字符推进；而光标 `gw + cx*cellW`、gutter `gutterChars()*cellW`、选区换算全部按 **9px 整数网格**。两套基准每列相差 0.6px，累积偏差：Git Bash col 2 = 0.14 格（看不出），CMD col 17 = **1.21 格**，PowerShell col 21 = **1.50 格**——与用户观察一致。
  3. headless Chromium 实测（`spacing_probe.html`）：设 `letterSpacing = cellW - realW = 0.599px` 后，整串文字 n=1/8/16/17/18/21 的 measured 与 `n*cellW` 偏差全部 **0.000px**；不补齐时 n=21 偏差 **-12.571px ≈ 1.4 格**。
- 关键改动点（仅 `frontend/src/components/TerminalCanvas.vue`）：
  1. `updateMetrics()`：先清 `letterSpacing="0px"` 量出字体真实 advance width `realW`；保留整数 `cellW = Math.ceil(realW)`（保证 `cols` 不变、不触发 PTY resize、像素仍对齐），把差值存入新增的 `glyphSpacing = cellW - realW`。浏览器不支持 `letterSpacing` 时回退为 `cellW = realW`（浮点但仍自洽）。
  2. `draw()` 每帧设置 `ctx.letterSpacing = \`${glyphSpacing}px\``：canvas 位图重设会清空 context 状态、`drawRun`重设 font 后也需保持，故每帧应用；同时显式归位`ctx.textAlign = "left"`（gutter 行号绘制会临时改成 right）。整串 fillText 由此严格按 `col*cellW` 网格推进，与光标/gutter/选区统一基准。
  3. `onMounted()`：打包字体用 `font-display: swap`，首帧 `measureText` 可能量到 fallback 字体；显式 `document.fonts.load(FONT, "W")` 后重算度量 + `fitCanvas` + 置脏重绘（失败则沿用当前度量）。
- 约束与权衡：不改后端、不动 `cols/rows`、不新增依赖；`letterSpacing` 依赖 WebView2/Chromium（TS 5.7 的 `lib.dom.d.ts` 已含该属性，headless Edge 实测 `supported: true`），不支持时浮点回退仍消除漂移。宽字符分支仍逐字符按 `cellW*2` 推进，不受字距影响。临时脚本/实证页已删除。
- 验证：`npm run build`（`vue-tsc` 类型检查 + vite，103 模块）通过；`cargo fmt --all --check` / `cargo check` / `cargo clippy --all-targets --all-features -- -D warnings` / `cargo clippy --release -- -D warnings` / `cargo test` 均通过（后端未改动，确认无回归）。实机需 `npm run tauri dev` 开 CMD/PowerShell 输入字符，确认光标紧贴输入内容、gutter 与选区不再错位。

## 2026-11-07 CMD 提示符与输入间统一留一格空格（PROMPT 加 $S）

- 背景/动机：用户反馈 Git Bash 的 `$ `、PowerShell 的 `> ` 都让「提示引导箭头」与输入内容隔一格，输入内容落在光标位置；CMD 原生 `PROMPT=$P$G` 让输入紧贴 `>`，而光标看起来隔了一格，视觉不一致。用户选择「统一留一格空格」，要求由 CMD 启动设带尾随空格的 PROMPT、让 ConPTY 自行算列号，不破坏退格/Tab 补全。
- 诊断（第三次临时探针 `examples/prompt_probe.rs`，跑完即删）：把真实字节流喂进 `TermState` dump 光标列与行文本，确认后端**没有列偏移**——三种 shell 输入字符都精确落在「输入前光标所在列」；差异来自 ConPTY 定位序列：Git Bash / PowerShell 提示符后发 `\e[1C`（右移一格），CMD 用 `\e[2;17H` 绝对定位到提示符紧后。前端 `drawRun` 与光标块同用 `gw + col*cellW`，坐标一致。故这不是渲染错位，而是 CMD 提示符本身缺那一格。
- 探针实测四种设 `PROMPT` 的方式（基线 / `cmd.env("PROMPT", "$P$G$S")` / `/K ... & prompt $P$G$S` / 两者都设）：`$S` 均生效，启动帧 CUP 由 `\e[2;17H` 变为 `\e[2;18H`，输入回显仍是纯 `x`（无额外定位序列），vte 写在 col 17 → 显示 `C:\Users\kermit> x`。另抓「设 PROMPT 后执行 `cls`」的字节流：`\e[3J` + 24 组 `\e[K\r\n` 刷屏、CUP 行号 2 等上一轮清屏修复依赖的特征**全部不变**，仅 `\e[2;1H` 后的提示符多输出一个空格（`3e 20`），故 clear/cls 修复不被破坏。
- 关键改动点：
  1. `src/session/local.rs`：`ShellKind::Cmd` 的 `/K` 命令串由 `chcp 65001 >nul` 改为 `chcp 65001 >nul & prompt $P$G$S`。选 `/K` 命令串而非 `CommandBuilder::env("PROMPT", ...)`：管理员 CMD 走 gsudo 的 `exec_override`，环境变量未必透传给提权的子 `cmd.exe`，命令串则一定生效。
  2. `src/session/mod.rs`：管理员 CMD 的 gsudo `exec_override` 同步带上 `& prompt $P$G$S`，保持普通/提权 CMD 视觉一致。
  3. `src/terminal/mod.rs` 单测：按探针真实字节流更新 fixture（`real_cmd_f3()` 的 CUP `\e[2;17H` → `\e[2;18H`、`real_cmd_cls_frame()` 的提示符补尾随空格）；`input_lands_on_prompt_cursor_column` 的 CMD 期望光标列 16 → 17；新增 `cmd_prompt_and_input_are_separated_by_one_space`，同时断言启动帧路径与 `cls` 重绘帧路径都产出 `> x` 且不出现 `>x`。
- 约束与权衡：不改终端渲染层、不碰 CUP 归一化（列号由 ConPTY 自行计算，退格/Tab 补全不受影响），SSH 侧零改动；`/K` 命令串多执行一条 `prompt`（无输出、不污染首屏）；用户在 CMD 内手动执行 `prompt` 可覆盖该设置，属预期行为；`chcp 65001` 编码切换保持不变。探针产物与日志已删除，`examples/` 空目录已清理。
- 验证：`cargo test` 26/26 通过（含新增验收用例）、`cargo fmt --all --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo clippy --release -- -D warnings`、`npm run build` 均通过。实机效果需 `npm run tauri dev` 开 CMD 输入一个字符确认 `> x`、退格与 Tab 补全正常。

## 2026-11-07 清屏后首行空白：clear/cls 触发第二次 ConPTY 重绘，需重激活归一化窗口

- 背景/动机：启动首行空白已修复，但执行 `clear` / `cls` 后空行复现。用临时探针（`examples/clear_probe.rs`，跑完即删）启动真实 shell、等启动帧收敛后写入 `clear`/`cls`，抓取清屏后分帧字节流，确认这是**另一次 ConPTY 屏幕重绘**，会重新发送「第 2 行」定位，而启动窗口早已收敛，归一化未覆盖。
- 探针实测结论（第二次，Windows 11 / portable-pty 0.8）：
  - CMD `cls`：`\e[?25l\e[?25l\e[H` + 24 组 `\e[K\r\n` + `\e[3;1H` + OSC 标题 + `\e[3J` + **`\e[2;1H`** + 提示符。仍是 CUP 定位到第 2 行。
  - Git Bash `clear`：命令回显帧、`\e[?25l\e[H\e[?25h` 帧、重绘帧（`\e[2J\e[3J` + 24 组 `\e[K\r\n` + `\e[K\e[H\e[?25h`）、提示符帧（`\e[?2004h\e[32m` **前导 `\r\n`** + 提示符首行 + `\r\n$`）。
  - PowerShell `cls`：同样带 `\e[3J` + 24 组刷屏，但提示符用 `\e[H` 归位，无第 2 行定位，故一直无空行。
  - 共同特征：重绘帧含 `ESC[3J`（ED 3）且同包含 24 组 `ESC[K\r\n` 逐行刷屏；三种 shell 的启动帧都不含 `ESC[3J`。防冻结 resize 与此无关。
- 关键改动点（`src/terminal/mod.rs`）：
  1. `StartupStrip` 增加 `enabled`（仅本地 PTY 为 true，SSH 会话永不参与重绘重激活）。新增 `is_conpty_redraw`：**双条件**检测（含 `ESC[3J` 且同包 ≥8 组 `ESC[K\r\n`），零分配整包扫描，避免把用户程序单独发出的 ED 3 误判为清屏重绘。
  2. `feed_bytes` 检测到重绘帧时重新激活归一化窗口（`active=true`、预算归零）。**重绘帧内只做 CUP 归一化、不吞 `\n`**——24 行 `\e[K\r\n` 是 ConPTY 逐行刷屏，吞掉会破坏屏幕重绘；清屏后的提示符帧才恢复正常吞换行与收敛。重绘帧末尾第 0 行通常仍空白（`\e[H` 归位），窗口因此保持到提示符帧，正好覆盖 Git Bash `clear` 的前导 CRLF。
  3. 未采用「重激活轮数上限」：那会让用户第 N 次 `clear` 又复现空行，属于功能缺陷；改用精确双条件检测替代。
  4. 单测新增 6 个真实字节流用例：Git Bash `clear` / CMD `cls` 后无空行、重绘帧刷屏保留且窗口保持到提示符帧、PowerShell `cls` 行为不变、仅含 `ESC[3J` 不误触发、SSH 会话忽略重绘。
- 约束与权衡：双条件依赖 ConPTY 的 `\e[3J` + 逐行刷屏形态，若未来 ConPTY 改变重绘序列需按实测更新；`\e[K\r\n` 计数阈值 8 是保守值（实测 24）。SSH 侧零改动（窗口默认 `enabled=false`），未改任何 shell 启动命令，banner 完整保留。临时探针与日志已删除，`examples/` 空目录已清理。
- 验证：`cargo test` 24/24 通过；`cargo fmt --all --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo clippy --release -- -D warnings`、`npm run build` 均通过。

## 2026-11-07 本地终端首行空白（定案）：真实 ConPTY 探针定位为 CUP 绝对定位，归一化行号 2→1

- 背景/动机：前两版连续实机失败（CMD 空行消失但光标错位、Git Bash 仍有空行）。停止猜测，用项目已有的 `portable-pty` 写**临时探针**（`examples/pty_probe.rs`，跑完即删）在本机启动真实 CMD / Git Bash / PowerShell，抓取启动分帧字节流并对照「带/不带 ConPTY 防冻结 resize」。此前所有假设（前导 CRLF、PS1 带 `\n`、`ESC[2J` 幻影历史行）均被证伪。
- 探针实测结论（Windows 11 / portable-pty 0.8）：
  - Git Bash 第 2 帧：`\e[?25l\e[?2004h\e[2J\e[m\e[32m` **`\e[2;1H`** `kermit@… MINGW64 ~\e[m\r\n$\e[1C…`——ConPTY 用 CUP 把提示符绝对定位到**第 2 行**，第 1 行因此留空。这就是首行空白的真正成因，与 `\n`/CRLF 无关，故「吞前导换行」对 Git Bash 永不生效。
  - CMD 第 3 帧：`\e[K\r\nC:\Users\kermit>` + 20 组 `\e[K\r\n` + **`\e[2;17H`** + OSC 标题。既有前导 CRLF（吞掉可消空行），又有尾部 CUP 把光标定位回第 2 行——这正好解释「空行消除但光标错位」。
  - PowerShell 第 2 帧：`\e[?25l\e[2J\e[m\e[H` + 提示符，用 `\e[H` 归位到 1;1，无第 2 行定位 → 一直没有空行。
  - resize 对照：两种 shell 的启动字节流在带/不带 resize 时完全一致，防冻结 resize 不是成因。
- 关键改动点（`src/terminal/mod.rs`）：
  1. 新增 `startup_cup_row_positions`：在整包上定位 `ESC[2;<列>H/f` 中行号 `2` 的下标（定长 `[usize; 8]`、零分配；要求第四字节为 `;`、后接数字与 `H`/`f`，因此不会误伤 `\e[2J`、`\e[?25l` 或行号非 2 的 CUP）。`feed_bytes` 逐字节喂入时把这些位置的 `2` 换成 `1`——**等长替换**，提示符与光标一起上移一行。
  2. 保留「吞掉光标在第 0 行且第 0 行全空白时的 `\n`」，用于处理 CMD 的前导 CRLF；两者各司其职。
  3. 窗口收敛回到「第 0 行一出现真实内容即关闭」：探针证明 CUP 与提示符在同一包内，整包预扫描已覆盖，无需延长窗口；延长反而可能误改用户随后运行程序里的 `\e[2;1H`。删除上一版的临时 `[startup-hex]` 诊断与 `settle` 缓冲。
  4. 单测改用**探针抓到的真实字节流**作 fixture：`REAL_F1` / `REAL_GITBASH_F2` / `REAL_CMD_F2` / `real_cmd_f3()` / `REAL_PS_F2`，新增 4 个用例断言首行是提示符、Git Bash 第 2 行是 `$`、**CMD 光标 `cursor_y == 0` 不再错位**、PowerShell 行为不变、未启用窗口（SSH 语义）仍保留原始字节流。旧的模拟字节流用例保留并标注「非真实，仅测通用分帧/预算」。
- 约束与权衡：CUP 归一化只在启动窗口内生效（4096 字节预算护栏 + 第 0 行出现内容即收敛），仅匹配行号恰为 2 的 CUP/HVP；若某 shell 启动帧用 `ESC[3;1H` 等其它行号，需按实测扩展。仍未改动任何 shell 启动命令，banner 完整保留，SSH 侧零改动（窗口默认关闭）。临时探针与日志已删除，`examples/` 空目录已清理。
- 验证：`cargo test` 18/18 通过（含 4 个真实字节流用例）；`cargo fmt --all --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo clippy --release -- -D warnings`、`npm run build` 均通过。实机效果仍建议 `npm run tauri dev` 双击三种 shell 各确认一次。

## 2026-11-07 本地终端首行空白（修正）：判据改为 grid 状态 + 分帧单测 + 临时 hex 诊断

- 背景/动机：上一版「启动期前导换行归一化」实机验证**未修复**——双击 Git Bash 后仍逐帧出现第一行、第二行 `kermit@... MINGW64 ~`、第三行提示符。根因是上一版把「窗口关闭」判据建立在**字节流前缀**上（首个可打印字节即关闭窗口），默认启动输出在单个包内、且前导 CRLF 位于最前面；真实 ConPTY 输出分帧到达、帧间夹任意控制序列 / 裸 C0 控制字节，窗口被这些字节提前关闭，后续帧的前导换行便未被吞掉。上一版 4 个单测**全部是单包喂入**，恰好漏掉这个场景。
- 关键改动点：
  1. `src/terminal/mod.rs`：删除脆弱的 `StartupVt` 极简 VT 状态机与 `startup_vt_advance`；判据改为 **grid 状态**——`feed_bytes` 在窗口内只吞「光标仍在第 0 行、且可见区第 0 行尚无任何可见字符」时到来的 `\n`；`\r` 只归列不换行，始终原样透传。窗口在**每包末尾**检查第 0 行是否已有内容（不是逐字节），有则收敛关闭，避免热路径每行扫 grid。绝对光标定位（如 `ESC[4;1H`）使光标离开第 0 行后不再吞，CMD banner 不受影响。`startup_line0_has_content` 只判断字符、忽略空格 cell 的 SGR 颜色属性，避免 ConPTY 启动设色导致误判收敛。保留 4096 字节预算护栏。
  2. 单测新增 `startup_strip_handles_split_packets`：模拟真实分帧（初始化 ESC 序列 / 裸 C0 控制字节 / OSC 标题含大量可打印字节 / 前导 CRLF 单独成帧 / 提示符分两帧）。旧实现在此场景必然失败，新实现通过。
  3. 临时诊断：`log_startup_bytes`（仅 debug 构建打印 `[startup-hex]` 前 6 包、每包前 96 字节 hex，每会话独立计数，查表转 hex 零 format!），用于在实机仍异常时一次定位真实启动字节流；**确认修复后删除**。
- 约束与权衡：仍未改动任何 shell 启动命令，banner 完整保留，SSH 侧零改动（窗口默认关闭）。grid 状态判据不依赖字节流形态，对分帧/控制序列不敏感，但**仍未基于真实 ConPTY 字节流验证**：若实机首行空白仍在，需凭 `[startup-hex]` 判断空行是否来自 `ESC[n;1H` 绝对定位或 `ESC[2J` 幻影历史行——那属于另一种成因，需另作处理。
- 验证：`cargo test` 14/14 通过（含分帧新增用例）、`cargo fmt --all --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo clippy --release -- -D warnings`、`npm run build` 均通过。

## 2026-11-07 本地终端首行空白：启动期前导换行归一化

- 背景/动机：双击打开 Git Bash / CMD 会话，可见区第一行是空白，提示符整体下移一行；PowerShell 无此现象；且一直存在（非本轮编码改动引入）。用户明确要求不丢 banner、不改 shell 启动命令，判定为渲染侧问题。诊断依据：截图里行号 1/2/3 连续、三行时间戳相同，说明是启动同一 tick 的可见区内容（不是滚动后露出的 scrollback 行）；`printf '%q\n' "$PS1"` 显示 PS1 的 `\n` 在末尾（提示符第二行换行）、开头没有前导换行，且命令输出结束后的新提示符前无空行——故空行来自启动字节流的前导 CRLF（ConPTY / login profile 注入），而非 shell 提示符格式。
- 关键改动点：
  1. `src/terminal/mod.rs`：`TermState` 新增「启动期前导换行归一化窗口」（`StartupStrip`），默认关闭；新增 `enable_startup_crlf_strip()`。`feed_bytes` 在窗口内吞掉前导 `\r`/`\n`，遇到首个真正要显示的内容字节立即关闭窗口，此后所有字节原样透传。为不误吞 ESC 控制序列内的可打印字节，配套极简 VT 状态机（`StartupVt`：Ground/Esc/Csi/Osc/OscEsc，只覆盖启动序列常见形态，不承担完整 VT 解析）；控制序列字节原样喂给 vte。加 `STARTUP_STRIP_BUDGET = 4096` 字节预算护栏，异常 PTY 长期不输出内容时窗口强制关闭，避免后续换行被持续吞掉。窗口跨 `feed_bytes` 分包保持状态；未启用时热路径只有一个 `bool` 判断。
  2. `src/session/local.rs`：仅本地 PTY 创建 `TermState` 后调用 `enable_startup_crlf_strip()`。`src/session/ssh.rs` 零改动——SSH 远端 MOTD / shell rc 的首行空行属于真实内容，且远程 SSH 处理按开发节奏后置。
  3. 单测（`src/terminal/mod.rs` 的 `probe` 模块）新增 4 个：吞前导 CRLF 后首行直接是提示符且 PS1 自身换行保留、CMD banner 与提示符间空行保留、窗口未启用时行为不变（SSH 场景）、超预算强制关闭后换行恢复生效。
- 约束与权衡：不动任何 shell 启动命令（CMD 的 `/D /K chcp 65001`、Git Bash 的 `--login -i` 均保持），banner 完整保留；只处理「会话启动第一帧」的可见区空白，`discard_startup_blank_history()` 仍独立负责 `ESC[2J` 产生的 scrollback 幻影行，两者不互相替代。窗口关闭条件偏保守（任何非控制序列、非 CRLF 字节都关闭），宁可不修也不误吞真实内容；UTF-8 多字节首字节（>=0x80）同样触发关闭，中文 banner 不受影响。极简 VT 状态机不覆盖 DCS/SOS 的完整终止语义，仅按 ST 近似处理，启动序列中未出现该形态。
- 验证：`cargo test startup_strip` 4/4 通过；`cargo fmt --all --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`npm run build` 均通过。实机效果需 `npm run tauri dev` 双击 Git Bash / CMD 确认首行不再空白、banner 仍在。

## 2026-11-07 本地 CMD 编码与中文（第一刀）：启动切 UTF-8 + 状态栏显示真实编码

- 背景/动机：按开发节奏先着重本地 cmd、远程 SSH 后置。中文 Windows 下 `cmd.exe` 默认 OEM 代码页 CP936，中文输出为 GBK 字节，而 `TermState::feed_bytes` 交给 vte 按 UTF-8 解析 → 中文乱码；同时 `StatusBar.vue` 把编码写死为 `UTF-8`，无论当前会话实际编码。本次只解决「编码与中文」这一件事。
- 关键改动点：
  1. `src/session/local.rs`：`ShellKind::Cmd` 启动命令由裸 `cmd.exe` 改为 `cmd.exe /D /K "chcp 65001 >nul"`——`/D` 跳过 AutoRun 注册表脚本、`/K` 执行后保持交互会话、`>nul` 抑制 "Active code page" 提示行。让 cmd 输出/输入字节统一为 UTF-8，vte 零改动即正常显示中文，IME 中文输入（`write_session` 发 UTF-8）也被正确接收。新增 `ShellKind::encoding()` 返回 `(编码名, 代码页)`，CMD/AdminCmd 为 `("UTF-8", 65001)`，其余为 `("UTF-8", 0)`。
  2. `src/session/mod.rs`：`SessionInfo` 增加 `encoding` / `code_page` 两个序列化字段；`SessionManager` 新增 `register_session_with_encoding`，原 3 参数 `register_session` 保留为默认 UTF-8/0 包装（SSH 侧 `ssh.rs` 零改动，符合「远程后置」）；`create_session` 按 `shell_kind.encoding()` 登记，编码随既有 `session-list` 事件下发，不新增 command / event / IPC。管理员 CMD 的 gsudo `exec_override` 同步带上 `/D /K "chcp 65001 >nul"`，避免提权 CMD 仍输出 GBK。`snapshot()` 的 clone 是冷路径，未引入热路径分配。
  3. `frontend/src/stores/sessionStore.ts`：`RustSession` / `Session` 加编码字段，`applySessionList` 映射时透传。
  4. `frontend/src/components/StatusBar.vue`：新增 `activeEncoding` computed，按 `pane.activeSessionId` 查会话元数据；CMD 显示 `UTF-8 · CP65001`，其余会话显示 `UTF-8`，群发会话 / 无会话 / 未收到列表时显示 `—`。同步更正「编码为硬编码默认值」的过期注释。
- 约束与权衡：选「源头统一编码」而非「运行时 GBK→UTF-8 转码」——后者需新增 `encoding_rs` 之类依赖（规范 2.4 要求先确认），且转码落在 `pty_read_loop` 热路径，还要处理 GBK 双字节被 4096 缓冲切断的状态机，违反 9.6 热路径红线。代价是用户在 CMD 内手动执行 `chcp 936` 后输出重新变为 GBK，本迭代不感知（状态栏仍报启动编码）；运行时 chcp 感知/切换、其它代码页会话、SSH 远端 locale 编码均留待后续迭代。`/K` 启动会让 CMD 首屏不显示版本横幅，属可接受的行为差异。
- 附带（交付门槛修复，与编码功能无关）：`cargo clippy -- -D warnings` 暴露 3 处既有债务，均为零行为变更的机械修正——`src/key_manager.rs:49-50` 两个 unit variant 去掉多余的 `{ .. }`（`unneeded_struct_pattern`）、`src/session/ssh.rs:68` 文档注释独立段落补空行（`doc_lazy_continuation`）。此前的迭代只跑 `cargo check`，未跑 clippy，故一直遗留。
- 验证：`cargo fmt --all`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`npm run build`（vue-tsc + vite）均通过。中文显示需 `npm run tauri dev` 实机确认（如 `dir` 中文目录名、IME 输入中文）。

## 2026-10-24 Phase6 开工：M0 安全加密存储 + M1(部分) known_hosts 主机密钥钉固

- 背景/动机：开始实现 Phase 6（拆解见 `PHASE6-PLAN.md`）。采用默认决策：加密用 `ring`（russh 已在用，尽量零新增下载）、主机密钥 TOFU 钉固、SFTP/监控后续复用当前活动具体会话连接。
- 关键改动点：
  1. M0 `src/secrets.rs`（新增）：`SecretsStore`（AES-256-GCM 整体加密单文件 `secrets.bin` + 32 字节随机主密钥 `master.key`，位于 app_config_dir/secrets）；命名空间 KV API；tauri commands `secret_kv_get/set/remove/list`。`Cargo.toml` 显式加 `ring 0.17`；`main.rs` 注册模块与命令。已知取舍：主密钥与密文同机存放（后续可升级 OS keyring）。
  2. M1(known_hosts) `src/session/ssh.rs`：`SshHandler` 由“总是接受”改为 TOFU 钉固——首次接受并记录 `host:port→公钥`，已记录且一致则接受，公钥变更则拒绝（防中间人）；known_hosts 经 M0 加密存储（namespace `known_hosts`）。
- 验证：`cargo check` 通过。M1 剩余（密钥登录 `authenticate_publickey`）与 M1b/M2–M6 待续。

## 2026-10-25 Phase6 M1 密钥登录 + M1b 暴露底层 SSH Handle

- 背景/动机：继续 Phase6。M1 补齐 SSH 公钥（密钥）登录，保留现有 password 方案；M1b 暴露底层 russh Handle 供 SFTP/资源监控在同一连接开额外 channel（不影响交互式 PTY）。
- 关键改动点（`src/session/ssh.rs`、`src/session/mod.rs`）：
  1. `SshConnectParams` 新增 `public_key: Option<PublicKeyRef>`（公钥认证引用：私钥可来自加密存储 `keys` 命名空间的 `key_id`，或内联 `key_data`，可选 `passphrase`）；为 None 时退回密码登录——**现有 password 方案完全保留**。
  2. `connect_and_run` 认证改为 `authenticate()`：优先 `authenticate_publickey`（私钥经 `russh::keys::load_secret_key` 解析/解密 openssh/pem/加密，再用 `PrivateKeyWithHashAlg::new(Arc, None)` 构造），失败回退密码。
  3. M1b：连接成功后把 `russh::client::Handle<SshHandler>` 包进 `Arc` 存入 `SessionRegistry.ssh_handles`（因 Handle 自身不可 Clone，用 Arc 共享）；会话结束时 `detach_ssh_handle` 摘除。新增 `attach_ssh_handle`/`get_ssh_handle`/`detach_ssh_handle`；`get_ssh_handle` 预留给 M5 SFTP / M6 资源监控（同连接开 sftp/exec channel，不影响 PTY）。
  4. `SshHandler` 改为 `pub` 以便注册表引用其类型。
- 验证：`cargo check` 通过（无警告）。密钥登录需在 M3 密钥管理面板接 UI 与加密存储 `keys` 命名空间后才可在前端触发；当前后端 `create_ssh_session` 仍传 `public_key: None`（密码路径不变）。
- 依赖说明：未新增 crate（私钥解析复用 russh 自带 `russh::keys`，加密沿用 `ring`）。

## 2026-10-25 Phase6 M4 新建主机弹窗认证改造（密钥/私钥替代明文 password + bindings 维护）

- 背景/动机：M1 公钥登录已就绪但前端无法触发；M3 密钥管理面板已可生成/导入密钥。M4 把认证从「仅明文 password」升级为「密码 / 密钥库引用 / 内联私钥」三选一，并维护 主机→密钥 绑定。
- 关键改动点：
  1. 后端 `create_ssh_session`（`src/session/mod.rs`）新增 `public_key: Option<ssh::PublicKeyRef>` 参数；构造 `SshConnectParams` 时填入（原 `public_key: None` → 用参数）。认证逻辑（M1 的 `authenticate`）优先公钥、回退密码。新增公钥引用护栏（内联私钥 ≤16KB、key_id 长度护栏）。
  2. `PublicKeyRef`（`src/session/ssh.rs`）加 `#[derive(Clone, serde::Deserialize)]` 与字段 `#[serde(default)]`，作为命令参数宽容解析（前端可只传部分字段 / null）。
  3. bindings 维护：`src/key_manager.rs` 新增内部函数 `add_key_binding`，在 `create_ssh_session` 通过密钥库密钥登录时把 `host_id` 去重追加到该密钥的 `bindings`，供 SSH 密钥面板展示「绑定了几个主机」。
  4. 前端：`Host` 接口（`sessionStore.ts`）与 `TermTab.ssh`（`paneStore.ts`）扩展 `authMethod / keyId / keyData / keyPassphrase`；`createHost` / `updateHost` / `openHostNewTab` / `updateHostConnection` 全链路透传；`TerminalCanvas.vue` 向 `create_ssh_session` 传 `publicKey`；`NewHostDialog.vue` 新增认证方式分段选择（密码 / 密钥库下拉选已保存密钥 / 私钥粘贴 OpenSSH-PEM，二者均支持可选口令；编辑模式恢复认证字段，内联私钥明文不回填）。
- 验证：`cargo check` 与 `npm run build`（vue-tsc + vite）均通过。
- 取舍：bindings 仅做正向绑定（新建/连接时加），主机删除/改密钥时的旧绑定清理留待后续；内联私钥同 password 待遇（仅前端内存、不落盘）。
- 下一步：M5 SFTP 文件管理器（复用 M1b 的 russh Handle 开 sftp channel）、M6 资源监控。

## 2026-10-27 Phase6 M5 SFTP 文件管理器（复用 M1b Handle 开独立 SFTP channel）

- 背景/动机：M1b 已暴露 SSH 会话底层 russh Handle 供复用；M4 让前端可触发公钥登录。M5 在同一连接上开独立的 SFTP subsystem channel，提供远程文件浏览/上传下载/新建目录/删除/重命名，与 PTY 交互式会话互不干扰。
- 关键改动点：
  1. 依赖：`Cargo.toml` 新增纯 Rust 的 `russh-sftp = "3.0.1"`（与 russh 0.62 兼容，未冲突；传递引入 dashmap/tokio-util/serde_bytes 等）。
  2. 后端 `src/sftp.rs` 新建：命令均为 `async fn`（Tauri 2 原生支持，直接 `.await` russh 异步 API）——`sftp_list`（目录浏览，自动跳过 `.`/`..`）、`sftp_read`（读取小文件，>25MB 提示走 scp）、`sftp_write`（上传字节、覆盖写，>25MB 拒绝）、`sftp_mkdir`、`sftp_remove`（按元数据类型自动选 remove_file/remove_dir）、`sftp_rename`。核心 `open_sftp` 复用 `SessionRegistry::get_ssh_handle` 取 `Arc<Handle>`，开 `channel_open_session` + `request_subsystem(true, "sftp")` + `SftpSession::new(chan.into_stream())`，操作完 `close` 回收。
  3. 前端 `SftpPanel.vue` 新增（接入 `panelStore` 预留的 `file-tree` 面板 id）：从 `paneStore.collectTabs()` 过滤 SSH 会话下拉选择；目录导航（进入/上级/根/刷新）；双击目录进入、双击文件经 `sftp_read` 下载为 Blob；工具栏支持新建目录/上传（`<input type=file>` 读字节经 `sftp_write`）/删除/重命名；列表展示图标·名称·大小·mtime·权限（octal）。`SidePanel.vue` 把原 `file-tree` 占位替换为 `<SftpPanel />`。
- 验证：`cargo check`（0 warning）与 `npm run build`（vue-tsc + vite）均通过。
- 取舍/约束：每次操作新建独立 SFTP channel（开销小、断开即回收），未做连接池；单文件传输上限 25MB（经 IPC 字节传输的安全护栏，避免大字节撑爆内存），大文件提示走 scp；`sftp_remove` 仅能删空目录（递归删留待后续）；上传/下载走内存字节，非本地路径流式（零新增 Tauri 插件依赖）。
- 下一步：M6 资源监控（复用 M1b Handle 开 exec channel 采集 CPU/内存/磁盘）。

## 2026-10-27 Phase6 M6 资源监控（复用 M1b Handle 开 exec channel 采集 CPU/内存/磁盘）

- 背景/动机：M1b 已暴露 SSH 会话底层 russh Handle 供复用；M5 已用其开 SFTP channel。M6 在同一连接上开独立的 exec channel，执行只读采集命令解析 `/proc` 与 `df`，提供远端 CPU/内存/磁盘/负载/开机时长的实时概览，与 PTY 交互式会话互不干扰。
- 关键改动点：
  1. 后端 `src/monitor.rs` 新建：命令 `monitor_snapshot`（async）；`run_exec` 复用 M3 `key_push` 的 exec 模式（`channel_open_session` + `exec(true, cmd)` + 读 `ChannelMsg::Data`）；采集脚本纯只读（awk 解析 `/proc/stat`、`/proc/loadavg`、`/proc/meminfo`、`/proc/uptime` 与 `df -B1 /`），按前缀分段解析；CPU 使用率基于两次采样的节拍增量（用 `OnceLock<Mutex<HashMap<session_id,(busy,total)>>>` 存基线，首帧为 0）；解析处对缺失字段降级为 0（安全护栏）。
  2. 前端 `ResourceMonitorPanel.vue` 新建（接入 `panelStore` 已预留的 `resource-monitor` 面板 id，右栏）：从 `paneStore.collectTabs()` 过滤 SSH 会话下拉选择（默认选中当前活动 SSH 会话）；前端按 2s 固定间隔轮询 `monitor_snapshot`（每次轮询独立开 exec channel，断开即回收，无需长驻任务）；仪表盘展示 CPU%/核数、内存已用/总量、磁盘(/)已用/总量、负载(1/5/15)、开机时长，并展示上次刷新时间。
  3. `SidePanel.vue` 把原 `resource-monitor` 占位替换为 `<ResourceMonitorPanel />`。
- 验证：`cargo check`（0 warning）与 `npm run build`（vue-tsc + vite）均通过。
- 取舍/约束：前端轮询而非后端长驻推送（实现更简、断开自愈）；每次轮询独立开 exec channel（开销小）；采集依赖远端 Linux 的 `/proc` 与 `df`/`nproc`（目标为 Linux 服务器，BSD/macOS 不适用，缺失字段降级为 0）；CPU% 需两次采样，首帧显示 0。
- 下一步：Phase6 收尾（资源监控 NET 曲线、递归删目录等增强可后续补）。

## 2026-10-25 Phase6 M2 凭据对库 + M3 SSH 密钥管理面板

- 背景/动机：继续 Phase6。M2 提供凭据对 CRUD（加密落盘 + 脱敏）；M3 提供密钥生成/导入/列表/详情/删除/推送公钥，并接前端面板。
- 关键改动点：
  1. M2 凭据对（`src/secrets.rs`）：新增 `credential_list/create/delete/get`，存于加密存储 `credentials` 命名空间；列表脱敏（只回传 `has_password`，不回传明文密码）；`credential_get` 回传明文仅用于连接（Rust 内存，前端不常驻）。
  2. M3 密钥管理（`src/key_manager.rs` 新增）：`key_generate`（当前仅 ed25519，用 ring 生成种子 + `Ed25519Keypair::from_seed`，私钥归一为未加密 OpenSSH 存 `keys` 命名空间）、`key_import`（解析 OpenSSH/PEM，加密私钥透传 passphrase 解密后归一）、`key_list`（脱敏：算法徽标/指纹/绑定数）、`key_get`（含私钥，供登录/推送）、`key_delete`、`key_push`（复用 M1b 暴露的 russh Handle 在同一连接开 exec channel，把公钥幂等追加到远端 `~/.ssh/authorized_keys`，不影响 PTY 会话）。
  3. 前端（`frontend/src/stores/sshKeysStore.ts` 新增、`SshKeysPanel.vue` 新增、`SidePanel.vue` 接入）：上块密钥（生成/导入/列表含算法徽标·指纹截断·绑定计数·推送/删除）、下块凭据（新建/列表脱敏/删除）；推送需当前活动会话（无则提示先开终端）。
- 验证：`cargo check` 与 `npm run build`（vue-tsc + vite）均通过，3 个前端文件 0 lint。
- 取舍/待续：RSA 生成暂未实现（`key_generate` 对非 ed25519 返回提示改用「导入」）；主机→密钥/凭据的 `bindings` 维护留待 M4（新建主机弹窗引用时填充）。

## 2026-10-24 修复：管理员 CMD 项不显示（available 判定疏漏）

- 背景/动机：用户本地环境列表看不到「管理员 CMD」。
- 根因：① `detect_local_shells` 新增了 admincmd 候选，但 `shell_available("admincmd")` 无分支、落 `_ => false`，启动 seed 时被 `if !s.available { continue; }` 跳过；② 属 Rust 改动，`tauri dev` 需重启重新编译才生效（前端 HMR 不重编 Rust）。
- 关键改动点（`src/session/local.rs`）：`shell_available` 增加 `"admincmd" => path_exists("C:\\Windows\\System32\\cmd.exe")`（与 cmd 同源；gsudo 是否存在运行时再校验）。
- 验证：`cargo check` 通过；需重启 `tauri dev` 重新编译后生效。

## 2026-10-24 修复：回看历史时行号/时间只显示顶部一小段（gutter 下界量纲错误）

- 背景/动机：连接后多行回车超过一屏，向上滚动回看历史，行号/时间只出现在视口顶部一部分、下方全空（截图 1–28 行有、下面没有）。
- 根因：`TerminalCanvas.vue` gutter 下界用 `inputRow = cursor_y - display_offset`（这是「内容行 lid」量纲），却与屏上行 `line.row` 比较。仅 `display_offset=0` 时两者相等；向上回看时 `display_offset` 增大使 `inputRow` 变小，导致只有顶部 `row<=inputRow` 的行被标注。
- 关键改动点：下界改为按屏上行判断——`display_offset>0`（回看历史）时 `inputRow = rows-1`（可见行都是真实历史内容，整屏标注）；`display_offset=0`（实时底部）时 `inputRow = cursor_y`（只标到输入行，下方屏幕留白不标）。
- 验证：`vue-tsc` + `vite build` 通过，lint 零错误；纯前端绘制修正。

## 2026-10-24 全局所有"手指"光标统一为默认箭头（pointer/not-allowed→default，不做特殊处理）

- 背景/动机：用户要求所有出现手指（pointer）的地方一律换成箭头，禁用态也不做特殊（not-allowed 一并换）。
- 关键改动点：全局（`frontend/src`）把 `cursor: pointer` 与 `cursor: not-allowed` 全部改为 `cursor: default`（grab/grabbing 此前已改）。覆盖 BroadcastTargetDialog / BroadcastBar / TitleBar / PaneView / NewHostDialog / SettingsPage / SearchPanel / QuickCommandsPanel 及侧栏 shared / GroupTree / SessionPanel。
- 保留：`cursor: text`（终端/输入框文本光标）与 `col-resize`/`row-resize`（分隔条调整）——非手指且有功能意义。
- 验证：全局搜索无 pointer/not-allowed/grab/grabbing 残留；`vue-tsc` + `vite build` 通过，lint 零错误。

## 2026-10-24 侧栏列表"手指"光标统一改为默认箭头（pointer→default）

- 背景/动机：鼠标移到侧栏连接管理等列表上时光标变手指（pointer），用户使用大光标时希望一律箭头、避免误判/误触。
- 关键改动点：
  1. `side-panel-shared.css`：`.sp-head`/`.sp-item`/`.sp-tool`/`.modal-actions .btn`/`.group-pop div` 的 `cursor: pointer` → `default`（弹窗禁用态 `not-allowed` 保留）。
  2. `GroupTree.vue`：`.sp-group-title`/`.sp-item`/`.ctx-item` 的 pointer → default。
  3. `SessionPanel.vue`：`.sp-group-title`/`.sp-check` 的 pointer → default。
- 验证：`vue-tsc` + `vite build` 通过，lint 零错误；纯 CSS 光标调整。

## 2026-10-24 去掉侧栏面板标题栏抓手光标（grab→default）

- 背景/动机：鼠标放到「连接管理」等侧栏面板标题上时光标变成抓手（grab/grabbing），用户使用大光标时抓手非常显眼，想点菜单栏菜单时易被误判/误触。
- 根因：`SidePanel.vue` 的 `.panel-header`（dock 拖拽入口）设了 `cursor: grab`，`:active` 设 `cursor: grabbing`。
- 关键改动点：`.panel-header` 与 `.panel-header:active` 的 `cursor` 均由 grab/grabbing 改为 `default`；dock 拖拽功能保留（由 pointer events 驱动，不依赖光标样式）。
- 验证：`vue-tsc` + `vite build` 通过，lint 零错误；纯 CSS 光标调整。

## 2026-10-24 新增「管理员 CMD」本地项（gsudo 内嵌提权）

- 背景/动机：用户希望在本地环境列表增加「管理员 CMD」，点击后像 WindTerm 那样弹提权确认，确认后在 MyTerm 内嵌打开管理员权限的 CMD（而非弹独立窗口）。Windows 内嵌 ConPTY 无法让子进程比父进程权限更高，须借 gsudo 桥接（普通权限 MyTerm 跑 `gsudo cmd.exe`，gsudo 弹 UAC 并把提权后 CMD 的 I/O 转回当前终端）。
- 关键改动点：
  1. `src/session/local.rs`：`ShellKind` 增加 `AdminCmd`（derive 补 `PartialEq`）；`parse("admincmd")`；`detect_local_shells`（Windows）新增候选 `("admincmd","管理员 CMD")`（仅 Windows 显示）；`shell_command(AdminCmd)` 兜底分支；新增 `find_gsudo(app)`（优先 `resource_dir/gsudo.exe`，回退系统 PATH）；`resolve_command` 改用引号感知的 `split_cmd`，支持 gsudo 绝对路径含空格（Program Files 下）。
  2. `src/session/mod.rs` `create_session`：当 `shell_kind == AdminCmd` 时，用 `find_gsudo` 解析 gsudo 绝对路径并以 `exec_override = "<gsudo> cmd.exe"` 启动；找不到 gsudo 返回友好错误提示（引导安装/管理员运行）。
  3. 前端无需改动：`local-admincmd` 作为普通本地 shell 透传（hostGlyph 对 `admincmd` 含 `cmd` 匹配 CMD 图标）；点击后内嵌会话经 gsudo 桥接 UAC 后的提权 CMD 的 I/O。
  4. `tauri.conf.json`：预留 `bundle.resources: ["gsudo.exe"]` 以便打包包含；因本机网络被墙无法获取 gsudo.exe，暂时移除该声明以免 dev build 因资源缺失失败，待放入 gsudo.exe 后可恢复。
- 依赖：gsudo（MIT，gerardog/gsudo）单文件 exe，需置于项目根 `gsudo.exe` 或系统 PATH。
- 验证：`cargo check` 通过；前端 `npm run build` 此前已通过。运行时需 gsudo 存在方可内嵌提权。

## 2026-10-24 修正：会话序号统一由会话名自带，并给远程 SSH 补序号

- 背景/动机：第三段"连接"列表需区分同一主机的多个会话；本地会话名本带序号（`1. CMD`，内容色）而远程 SSH 会话名缺序号；上版误加浅色 `.sp-idx` 导致本地出现双序号且颜色不一。
- 根因：本地会话 display_name 走 `sessionName`(=tab 标题，带 `N. ` 前缀)，SSH 走 `ssh.displayName`(=主机名，无前缀)，两者不一致。
- 关键改动点：
  1. 撤销 `SessionPanel.vue` 第三段浅色序号（`<span class="sp-idx">` 与 `.sp-idx` 样式），序号不再单独渲染，统一由会话名自带（内容色），无双序号、颜色统一。
  2. `paneStore.openTerminalForHost`：SSH 的 `displayName` 改用与本地一致的带编号标题 `${n}. ${host.name}`，使远程 SSH 会话在"连接"列表也显示序号。
- 验证：`vue-tsc` + `vite build` 通过，lint 零错误。

## 2026-10-24 活动栏统一鼠标光标（撤销去放大）

- 背景/动机：用户反馈鼠标在活动栏图标间移动时"鼠标光标变化"（pointer/not-allowed 切换），希望始终一种光标；上版误改为"去掉 hover 放大"并非所要。
- 关键改动点（`frontend/src/components/ActivityBar.vue`）：
  1. 撤销去放大：恢复 `.activity-icon:hover .icon-emoji { transform: scale(1.12) }`。
  2. 统一光标：`.activity-icon` 与 `.activity-icon.disabled` 的 `cursor` 由 `pointer`/`not-allowed` 改为 `default`，鼠标移动时始终默认箭头、不再切换指针样式。
- 验证：`vue-tsc` + `vite build` 通过，lint 零错误；纯 CSS 交互调整。

## 2026-10-24 列表图标改用品牌色 + 新建连接默认色取列表文字色

- 背景/动机：侧栏分组树、已连接主机、标签页的 Nerd Font 图标统一主题蓝(#89b4fa)，单调；新建/编辑连接弹窗默认色也是蓝色，与列表文字色不符。
- 关键改动点：
  1. `frontend/src/nerdIcons.ts` 新增 `GLYPH_COLORS` 品牌色映射（Ubuntu 橙 #e95420、Debian #d70a53、Docker #2496ed、Git Bash #f05032、PowerShell #5391fe、Windows #0078d4、macOS #a2aaad、Arch/Fedora/CentOS/NixOS 等各发行版）、`glyphColor(cp)` 与 `hostGlyphColor(h)`（用户显式 iconColor 优先；旧默认蓝 #89b4fa 视为未选色回退品牌色；未收录回退列表文字色 #cdd6f4）。
  2. `GroupTree.vue` / `SessionPanel.vue` 主机项图标改为 `:style="{ color: hostGlyphColor(h) }"`；`PaneView.vue` 标签页 `tabColor` 改用 hostGlyphColor（群发用喇叭色）。
  3. `NewHostDialog.vue` 新建/编辑默认色由 #89b4fa 改为列表文字色 #cdd6f4；色板首位加入 #cdd6f4 并默认高亮。
- 约束与权衡：品牌色仅为前端展示映射，不写入数据；用户显式所选色仍优先。旧数据存 #89b4fa 时会被当作未选色→显示品牌色，避免历史连接一刀切蓝。
- 验证：`vue-tsc` + `vite build` 通过（修复 GLYPH_COLORS 中 NERD.windows 与显式 0xf17a 重复键的 TS1117）。

## 2026-10-24 修复：开启行号/时间后文本选区/光标整体右偏（漏减 gutter 偏移）

- 背景/动机：选中某行 `https://www` 时实际高亮到其后约一个 gutter 宽度的字符（如 `depin.org/`），选区与点击位置错位。
- 根因：终端内容因 gutter（时间 `[HH:MM:SS]` + 行号）整体右移 `gw = gutterChars(...) * cellW`，但鼠标事件换算内容列的 `cellFromEvent` 仅用 `(clientX - rect.left) / cellW`，未减去 gutter 字符数，导致列号整体偏大一个 gutter 宽度（时间10 + 分隔1 + 行号2 + 右留白1 = 14 字符）。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue` 的 `cellFromEvent`）：`col = Math.floor((clientX - rect.left) / cellW) - gutterChars(showLineNumbers, showTimestamps, lineNoWidth)`，再 clamp 到 `[0, cols]`。绘制侧（选区/光标）本就按 `gw + col*cellW` 反算，坐标修正后两侧一致。
- 验证：`vue-tsc` + `vite build` 通过，lint 零错误；纯前端坐标修正，后端无改动。

## 2026-10-24 gutter 优化：显示范围以输入行(光标)为下界(含空格行) + 行号时间差异化配色 + 行号精确右对齐

- 背景/动机：内容不足一屏时，屏幕下方空白行不应标注（噪点）；但输入行及其之上的空格/空行应完整标注。且行号/时间同色、行号疑似未右对齐。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：
  1. （修订）显示下界改为「当前输入行（光标）」：`inputRow = snapshot.cursor_y - snapshot.display_offset`（与光标绘制同源）。只绘制 `line.row <= inputRow` 的行——输入行及其上方的每一行（**含空格/空行**）都显示行号/时间，输入行下方屏幕空白不画。撤销了此前「按是否有非空白内容过滤」的逻辑：终端空白行是空格填充，按空白过滤会误伤应显示的空格行；现统一以光标行为界，既保证输入行上方（含空格）完整标注，又避免底部无内容的屏幕留白被标注。回看历史（display_offset>0）时光标落在视口底行，故所有可见历史行均显示。
  2. 配色差异化且弱化：拆 `GUTTER_COLOR` 为 `GUTTER_LN_COLOR = #585b70`（Catppuccin surface2，较暗）与 `GUTTER_TS_COLOR = #7f849c`（overlay1，稍亮），两者有层次但不抢主文本 `#cdd6f4` 的视觉焦点。
  3. 行号精确右对齐：由 `rightEdge - s.length * cellW` 估算改为 `ctx.textAlign = "right"` + `fillText(s, rightEdge, ...)`，画完重置 `textAlign = "left"`（时间保持左对齐），避免 cellW 估算/字体度量导致的偏差。
- 验证：`vue-tsc` + `vite build` 通过，lint 零错误；纯前端绘制调整，后端无改动。

## 2026-10-24 主屏显示缩放：Ctrl+滚轮 / Ctrl+±（含 Ctrl+0 复位）

- 背景/动机：用户希望主屏终端内容可缩放查看（放大排障、缩小看更多）。要求两种入口：Ctrl+滚轮连续缩放、Ctrl+加减号单步缩放。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：
  1. 固定的 `FONT_PX`/`FONT` 常量改为可变 `fontPx`/`FONT`（`let`），新增 `FONT_DEFAULT=14`/`FONT_MIN=8`/`FONT_MAX=40`/`ZOOM_STEP=1`；抽出 `updateMetrics()` 按 `fontPx` 重算 `cellW`/`cellH` 与 `FONT`（供文本/光标/选区/gutter/滚动条统一使用），`applyZoom(px)` 做范围 clamp 后调 `updateMetrics()` 并 `fitCanvas()` 重测 `cols/rows`。
  2. `onWheel`：原 `Ctrl+滚轮` 放行浏览器，现改为 `Ctrl` 按下时按 `deltaY` 幅度换算步长缩放（`preventDefault` 阻止整页缩放）。
  3. `onKeydown`：新增拦截 `Ctrl/Cmd + (+/=/-/0)`——`+`/`=` 放大、`-` 缩小（各 ±`ZOOM_STEP`）、`0` 复位到 `FONT_DEFAULT`；均 `preventDefault` 且不向 shell 发送，避免误输入与浏览器整页缩放。
- 约束与权衡：缩放仅改前端字号度量与终端逻辑 `cols/rows`（后端 PTY 尺寸随之 resize，与「显示行号/时间」开关、行号宽度自适应共用 `fitCanvas` 机制），不改变字符语义；行高固定 1.25 倍跟随字号。范围限制在 8–40px 避免不可读。纯前端交互，未改动 Rust 后端。
- 验证：`vue-tsc` + `vite build` 通过，无 lint 错误。

## 2026-10-24 行号/时间功能修复：一次性大量输出时历史行漏时间（取巧批次时间）

- 背景/动机：行号/时间功能上线后，跑 `ss` 等一次性超量输出时，只有最后停在屏幕上的几十行有时间，向上滚动看历史「有的行有时间、有的没有」。根因：原实现只对「当前可见窗口内的行」打时间戳；而一次性大量输出时中间数百行在到达瞬间已滚入历史区、从未进入任一帧的可见窗口，故 time 始终是 0，滚动查看即缺失。
- 关键改动点（`src/terminal/mod.rs` 的 `TermState::snapshot`）：采用用户提议的取巧方案——不逐行记时，只在「确有新输出的 dirty tick」取一次 `now`（批次时间，同一 tick 产生的多行时间一致，即「一样就都一样」）；并把时间戳赋给「本次产生的所有行」，范围 `[prev_max_line_no+1, 实时底行(history_size+rows)]`，**含已滚入历史区、当前不可见的行**。后续滚动到这些行时从 `line_times` 取回，时间不再缺失。`line_times` 索引基于稳定的绝对内容行号（与搜索一致），scrollback 淘汰时头部 drain 同步，新增时尾部 resize。
- 约束与权衡：同批次（同一 tick 瞬间到达）的多行时间相同，不做逐行精确时间（性能更优、实现更简）；若某批次跨多个 tick 缓慢产生，不同 tick 的 `now` 自然不同，行间时间呈现批次级差异。时间精度为「输出批次」级（≤16ms 窗口），满足排障，不引入每字符系统调用。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零警告通过；前端无改动（时间戳字段与绘制已就位）。

## 2026-10-24 主窗体显示绝对行号 + 逐行时间戳（alt-screen 自动隐藏，配置/视图菜单开关）

- 背景/动机：用户希望主窗体输出带行号与每行时间便于排障，但 top/vim/less 等全屏程序（alt-screen）不显示；并要求可在配置/视图菜单开启。经确认：行号=绝对内容行号（与搜索一致）、时间=逐行精确输出时间、配置用前端本地持久化（暂不建 config.json）。
- 后端（`src/terminal/mod.rs`）：
  - `LineSnapshot` 增 `line_no: u32`（绝对内容行号，算法与 `build_full_buffer` 一致：`(window_top+row)+history_size+1`，滚动时稳定）与 `timestamp: i64`（毫秒，0=无）；`TermSnapshot` 增 `is_alt: bool`。
  - `TermState` 增 `line_times: Vec<i64>`（索引=line_no-1）与 `prev_max_line_no: u32`；原自由函数 `build_snapshot` 重构为实例方法 `TermState::snapshot`：仅对「本次新输出」行（line_no>prev_max）打 `SystemTime::now()`，历史行保留产生时间；与 scrollback 同步（淘汰时头部 drain 并下调 prev_max，扩张时尾部 resize）；`is_alt` 用 `term.mode().contains(TermMode::ALT_SCREEN)`。
  - `src/session/{local,ssh}.rs` 调用处改为 `st.snapshot(&session_id)`；测试 `probe_grow_and_scroll` 同步更新。
- 前端：
  - `termRegistry.ts` 的 `SnapLine/TermSnap` 与 `TerminalCanvas.vue` 自有 `TermSnapshot/LineSnapshot` 补 `line_no/timestamp/is_alt`。
  - `panelStore.ts` 增 `showLineNumbers/showTimestamps`（从 localStorage 初始化 + `watch` 持久化）。
  - `TitleBar.vue`「视图」组增「显示行号」「显示时间」两个 `checked` 勾选项。
  - `TerminalCanvas.vue`：开启增强时在左侧预留 gutter（行号 5 位 + 时间 8 位 HH:MM:SS），`fitCanvas` 的 `cols` 扣除 gutter 宽度；绘制行号（右对齐 muted）/时间，文本/光标/选区 x 起算点右移 gutter；`is_alt` 时跳过行号/时间绘制（但空间仍预留，避免终端宽度随 alt 切换抖动）；开关变化 `watch` 触发 `fitCanvas` 重测 → 后端 resize。
- 约束与权衡：时间戳基于「行号窗口 + 新输出行赋值当前时间」，history 被大量淘汰/清屏重排时边界行时间可能错位（已知瑕疵，排障场景可接受）；行号固定 5 位（超 99999 行极罕见）；gutter 预留致开启时终端逻辑 cols 略减并触发一次 resize；配置按用户选择走前端 localStorage，未建 config.json 系统（Phase 7 再统一）。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零警告通过；`npm run build` 通过。

## 2026-10-24 超屏回看历史时隐藏提示符光标（修复滚动「光标上跳」）

- 背景/动机：连接终端、`ss` 等输出超屏后向上滚动（scrollback）查看历史时，实心光标块粘着它的 grid 绝对行随视口上移，从屏幕底部「向上跳」进历史内容里，影响阅读且不符合主流终端（WindTerm/Windows Terminal）在回看历史时隐藏提示符光标的习惯。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue` 绘制循环）：光标绘制条件由「`cy` 落在视口内即画」收紧为「`cy` 落在视口内 **且 `display_offset === 0`（实时底部）**」。回看历史（`display_offset > 0`）时提示符在视口外/历史区，不再绘制光标；滚回实时底部时光标重现并停在提示符处。
- 约束与权衡：仅影响渲染（光标绘制），未改动滚动逻辑、快照结构或 Rust 后端；`term_scroll_to`/`term_scroll` 等滚动命令行为不变，搜索跳转高亮等逻辑不受影响。
- 验证：`vue-tsc` + `vite build` 通过，无 lint 错误。

## 2026-10-24 连接管理底部分组改名为「会话」并为会话项加顺序号

- 背景/动机：连接管理（SessionPanel）最底部第三段原本显示标题「连接」且无序号；用户要求该分组名为「会话」，且每个会话项按列表顺序显示序号（1/2/3…）。
- 关键改动点（`frontend/src/components/SessionPanel.vue`）：
  1. 第三段分区标题文字「连接」→「会话」。
  2. `v-for="s in ..."` 改为 `v-for="(s, idx) in ..."`，每个会话条目首部新增 `<span class="sp-idx">{{ idx + 1 }}</span>`（编辑态也显示），并新增 `.sp-idx` 样式（左侧 18px 固定宽、muted 色、右对齐、tabular-nums，不挤占名称）。
- 约束与权衡：序号用 `idx + 1`（基于当前选中主机的会话列表顺序），仅展示、不参与 key（key 仍是 `s.id`）；样式为纯展示补充，未改动 store 逻辑与 Rust 后端。
- 验证：`vue-tsc` + `vite build` 通过，无 lint 错误。

## 2026-10-24 内容超屏回看历史时敲回车自动滚回光标（提示符）处

- 背景/动机：终端内容超过一屏、视口因回看历史（或搜索跳转）停在历史上方时，用户敲回车期望「回到光标/提示符处」执行，而不是让回车看似作用于历史高亮块、且后续因后端 auto-scroll 导致高亮块错位下移一行。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`）：新增 `scrollToPrompt()`——`onKeydown` 捕获到 `Enter` 时，先读 `getSnapshot(sessionId).display_offset`，若 `>0`（停在历史上方）则 `invoke("term_scroll_to", { offset: 0 })` 把视口滚回实时底部（光标/提示符处），再发送回车。后端 `term_scroll_to` 的 `offset=0` 即实时底部，已在该位置时不重复发滚动命令，无副作用。
- 约束与权衡：仅针对回车键（用户明确要求「敲回车」），未对所有输入键铺开；复用既有 `getSnapshot` 与 `term_scroll_to` 接口，未改动任何 Rust 后端。普通字符输入仍走原有逻辑（聚焦/搜索跳转行为不受影响）。
- 验证：`vue-tsc` + `vite build` 通过，无 lint 错误。

## 2026-10-13 WSL 主机图标改为对应 Linux 发行版图标（取自新建窗口图标列表）

- 背景/动机：WSL 主机此前在侧栏/标签页前显示通用「终端」图标（0xf120），与真实发行版不符。用户要求换成具体的 Linux 图标，且从「新建连接」弹窗的图标列表里挑一个合适的。
- 关键改动点（`frontend/src/nerdIcons.ts`，纯前端、后端无改动）：
  1. 新增 `wslGlyph(distro)`：依据 WSL 发行版名匹配 `nf-linux-*` 图标（Ubuntu→0xf31b、Debian→0xf306、Fedora→0xf30a 等共 21 个常见发行版），未匹配到时回退「Linux (Tux)」企鹅（0xf31a，即新建窗口图标列表第一项/默认项）。
  2. `hostGlyph` 新增分支：`shell` 以 `wsl` 开头（WSL 主机的 shell 形如 `wsl-ubuntu-24-04`，由 host_id 去 `local-` 前缀得到）→ 截取发行版名调用 `wslGlyph` 选图标；其余本地 shell（powershell/cmd/gitbash）与 SSH 逻辑不变。
  3. 选中的码位全部落在打包字体已核对的 `nf-linux-*` 区间（0xf300–0xf31d），随应用分发、无需本机额外字体即可渲染；与 NewHostDialog 图标选择器共用的同一套 `LINUX_ICONS` 字形，视觉一致。
- 约束与权衡：仅依据发行版名做关键字匹配（不 spawn `wsl.exe` 查精确版本，避免额外开销/阻塞）；用户显式在新建窗口挑的 `icon` 仍优先于自动推导（hostGlyph 第一道判断）。图标由 shell 标识派生、无需持久化。
- 验证：`npx vue-tsc --noEmit` 零 error。建议 `npm run tauri dev` 实机确认「本地环境」下 WSL 发行版（如 Ubuntu）显示对应企鹅/发行版图标，而非通用终端图标。

## 2026-10-13 增设 WSL / SSH 启动遮罩提示（缓解冷启动数秒黑屏误判「不好用」）

- 背景/动机：WSL 首次打开需数秒启动子系统，期间 PTY 无输出，终端画布纯黑，用户误以为程序坏掉。用户要求给出明确提示，告知「正在启动」而非静默黑屏。
- 关键改动点（`frontend/src/components/TerminalCanvas.vue`，纯前端、后端无改动）：
  1. 新增 `@term-starting` 遮罩层：仅对「启动慢」的会话展示——`shell` 以 `wsl-` 开头（WSL 发行版，如 `wsl-ubuntu-24-04`）或存在 `ssh` 对象（远程连接）；本地 PowerShell/CMD/GitBash 瞬时启动，`shouldShowStarting()` 为 false，不展示。
  2. 触发时机：`requestCreate` 发出 `create_session`/`create_ssh_session` 后若属慢启动会话即显示遮罩并起 30s 兜底定时器。
  3. 收起时机：`session-output` 监听器收到**首个含真实可见文本**的快照（shell 提示符等）即 `hideStarting()`；空 grid 首帧（term_task 每 16ms 推送的无内容帧）不算，确保遮罩覆盖真正冷启动窗口而非闪一下就消失。30s 兜底定时器无论如何收起，避免极端卡死。
  4. 文案区分：WSL →「正在启动 WSL 子系统… / 首次启动需要几秒钟，请稍候」；SSH →「正在连接远程主机… / 建立连接中，请稍候」。含旋转 spinner 动画，遮罩 `pointer-events: none` 不拦截键盘/鼠标输入。
- 约束与权衡：判定依据复用既有 `TermSnapshot` 流式字段（lines/runs/text），不新增后端 IPC；暖启动（已运行的 WSL 发行版）首个内容帧秒到，遮罩几乎不可见；本地瞬时 shell 完全不展示，避免无谓遮挡。`npx vue-tsc --noEmit` 零 error。建议 `npm run tauri dev` 实机确认：冷启动 WSL 时显示「正在启动 WSL 子系统…」，数秒后自动消失进入终端。

## 2026-10-13 修复 WSL 发行版名乱码（字间多空格）+ 无名空条目 + 双击打不开会话

- 背景/动机：用户反馈截图——「本地环境」下除 `Ubuntu` 外多出一个无名条目；`Ubuntu` 名字每个字符间像是多了空格、风格与其它项不一致；双击该条目只开出空 tab，未建立会话。
- 根因（探针实证）：`wsl.exe -l -q` **仅在进程环境含 `WSL_UTF8` 时输出 UTF-8，否则在管道下输出 UTF-16LE**。本机 shell 恰好设了 `WSL_UTF8=1`，但 Tauri 应用进程的环境没有它 → wsl 返回 UTF-16LE（实测无 `WSL_UTF8` 时字节为 `55 00 62 00 …`）。`enumerate_wsl_distros` 原先用 `String::from_utf8_lossy` 解码 UTF-16LE，导致：(a) 每个 ASCII 字符后夹一个 NUL（U+0000），前端渲染为「字与字之间多出空格」；(b) 末尾 `\r\0\n\0` 之后残留一个只剩 NUL 的片段，而 `trim()` 不把 U+0000 当空白 → 通过空行过滤 → 生成 `display_name` 为空、`exec_path = "wsl.exe -d \0"` 的伪主机（列表里的无名条目），双击时 `wsl -d <乱码>` 找不到发行版 → 会话立即失败，前端 `.catch` 吞错后只留空 tab（默认发行版的 `*` 标记也因尾随 NUL 未被正确去除）。
- 关键改动点：`local.rs` `enumerate_wsl_distros` 给 `wsl.exe` **显式注入 `WSL_UTF8=1`** 强制 UTF-8 输出（确定性修复）；同时新增 `decode_wsl_output` 兜底——检测字节流是否含 NUL（ASCII 文本每两字节夹一个 0x00；合法 UTF-8 不会出现 NUL，故不误判），是则按 UTF-16LE 逐 u16 解码，否则按 UTF-8，兼容不支持 `WSL_UTF8` 的旧版 wsl；并逐行去 BOM、去默认发行版 `*` 后缀、去空行。
- 约束与权衡：以「注入环境变量强制 UTF-8」为主、「NUL 启发式解码」为兜底，双保险覆盖新旧 wsl；均为启动期冷路径（一次），无性能顾虑。`wsl -d Ubuntu-24.04 -e echo` 实测可正常启动，确认修复后 exec 有效。空 tab 的通用 UX（create_session 失败后未关闭 tab）不在本次范围，留待按需处理。
- 验证：探针实证 `WSL_UTF8` 有无时的字节差异；`wsl -d Ubuntu-24.04 -e echo WSL_OK` 输出正常；`cargo clippy --all-targets --all-features -- -D warnings` 零错误零警告；`cargo fmt --all` 已执行。待 `npm run tauri dev` 实机确认发行版名正常、无无名条目、双击可正常进入 WSL 会话。

## 2026-10-13 启动期旁路检测 Git Bash / WSL（WSL 按具体发行版名逐行展示）

- 背景/动机：不是每台机器都装了 Git Bash / WSL，且可能装多个 WSL 子系统。原实现统一枚举并把 WSL 笼统显示成「WSL」。按用户要求改为启动期旁路检测：固定位置快速显示，未命中再后台搜索；WSL 不再显示「WSL」，而是以具体发行版名（如 Ubuntu / Debian）逐行展示，支持一台机器多个子系统。
- 关键改动点：
  1. `local.rs` `detect_local_shells`（同步、固定位置、不 spawn 进程）：只 seed PowerShell / PowerShell 7 / CMD / 标准路径 Git Bash，移除笼统的「WSL」候选，启动瞬时、不阻塞 UI。
  2. 新增 `detect_local_shells_deep`（后台执行）：Git Bash 未命中标准路径时搜 GIT_HOME、scoop、C:\\Git、C:\\tools\\Git、C:\\ProgramData\\Git；存在 `wsl.exe` 时以 `wsl.exe -l -q` 枚举全部发行版，每个发行版独立成行（`host_id = local-wsl-<Distro>`、`name` 即发行版名、`exec_path = "wsl.exe -d <Distro>"`）。
  3. `local.rs` `spawn_local_session` 增加 `exec_override` 参数；新增 `resolve_command`：有覆盖命令时直接拆分使用，否则按 `ShellKind` 推导默认命令（非标 Git Bash / WSL 发行版由此走正确可执行）。
  4. `mod.rs` `HostEntry` 增 `exec_path`；`seed_local_shells` 写入该字段；新增 `host_exec`（取主机可执行覆盖）与 `seed_local_shells_and_notify`（seed 后 emit `session-list` 推送前端）；`create_session` 取主机 `exec_path` 作为 `exec_override` 传入 spawn。
  5. `main.rs` setup：同步快速 seed 后，用项目 `Arc<Runtime>` 的 `spawn_blocking` 后台跑深度检测（遵守第 6.2 节「禁止 std::thread::spawn 混着 tokio 任务」约束），完成后自动推列表更新面板，不阻塞启动。
  6. 前端 `sessionStore.ts` `initSessionSync`：改为先订阅 `session-list` 再拉初始快照，避免后台深度检测事件早于监听而漏更新。
  7. 顺带修复存量 clippy（`too_many_arguments` 依 §17 明确允许，补 `#[allow(clippy::too_many_arguments)]`；`&**runtime`→`&runtime` 修 `explicit_auto_deref`），满足交付前 `cargo clippy -D warnings` 零警告。
- 约束与权衡：深度检测需同步 spawn `wsl.exe`（阻塞），故走 tokio `spawn_blocking` 阻塞池，不占 worker 线程、不阻塞启动；WSL 发行版名直接作为展示名（不再缀「WSL」），仍归入同一「本地环境」分组；快速路径不展示笼统「WSL」，避免无 WSL 机器出现无意义空条目；WSL 默认发行版名带的 `*` 后缀在解析时已去除。
- 验证：`cargo check` 通过；`cargo clippy --all-targets --all-features -- -D warnings` 零错误零警告；`cargo fmt --all` 已执行；`npx vue-tsc --noEmit` 零 error。建议 `npm run tauri dev` 实机验证多 WSL 发行版是否逐行展示、非标 Git Bash 路径是否被搜到。

## 2026-10-13 修复「输出超一屏后滚动看不到最前面内容」（滚动条误隐）并补完审计余项

- 背景/动机：用户反馈「cmd 输入 ls（msys64 ls.exe）输出超过一屏后，滚动时最前面的 Windows 版本 banner 不显示了」。用真实 ConPTY 探针（spawn 真 cmd.exe + PTY 抖动 + 输入真 `ls` + 按真实应用方式逐块喂 TermState）复现并定位。
- 探针结论（后端无缺陷，已实证）：真实启动字节为 `ESC[?9001h ESC[?1004h ESC[?25l ESC[2J ESC[m ESC[H` + banner + `ESC]0;…BEL` + `ESC[4;1H` + 提示符；msys64 `ls` 在 PTY 下输出为逐行纯文本（`\r\n` 结尾，无 ESC[2J/3J/2K）。逐块喂入后 hist 单调增长（0→1→7→17→21），**banner 始终在缓冲区最老行（buf[0]）**，`scroll(100000)` 滚顶后快照首行即 banner；`ESC[2J` 只把可见区推进历史不清历史，`ESC[3J` 才会清 scrollback（msys ls 不发）。即内容不丢、滚轮链路（wheel→pendingScroll→rAF 合并→term_scroll→scroll_display→dirty→tick 快照）健康。
- 根因（前端，可滚但不可发现）：实测 hist=21 而 rows=30——`scrollbarThumb` 的隐藏条件写的是 `history <= rows`（应为「仅无历史」），`onMouseDown` 滚动条命中带同样是 `history_rows > snapshot.rows`。于是有 21 行历史可滚时**滚动条不显示、右缘拖拽无响应**，用户只剩滚轮每格 3 行一条慢路，体感就是「最前面的内容不显示了/无法滚动」。放大窗口后 alacritty `grow_lines` 把 scrollback 拉回可见区使 hist 坍缩（21→0 或 77→6），该误判同样触发——与上一条「放大后无法滚动」同源。
- 关键改动点：
  1. `TerminalCanvas.vue` `scrollbarThumb`：隐藏条件 `history <= rows` → `history === 0`（历史 ≤ 可见行数时仍有可滚内容，必须显示 thumb）。
  2. `TerminalCanvas.vue` `onMouseDown`：滚动条命中带 `history_rows > snapshot.rows` → `history_rows > 0`，与绘制条件对齐（拖右缘即可跳转/拖拽）。
  3. `TerminalCanvas.vue`：`term_scroll`（rAF 合并处与 Shift+PageUp/PageDown 翻页）与 `term_scroll_to`（滚动条拖拽、SearchPanel 跳转沿用同函数）的 `.catch(() => {})` 静默吞错改为 `console.warn` 记录会话 id 与错误，与 `resize_session` 修复口径一致。
  4. `paneStore.ts` `closeHostTabs`（删除连接路径）：原来只关前端 tab 不关后端会话，SessionRegistry 留下孤儿 term_task/PTY/子进程；补 `invoke("close_session")`（群发视图 tab 无单会话跳过；× 按钮路径本就关闭，此处对齐）。
- 约束与权衡：alacritty「放大把 scrollback 拉回可见区」是标准终端行为（xterm.js 同），不反向 hack grid；内容全部上屏时确实无历史可滚（探针测试锁定该契约：hist=0 时 scroll 为 no-op 且内容全在可见区）。滚动条现在只要 hist>0 即显示，hist 很小时 thumb 较高（`max(24, …)`），属可接受的视觉表达。
- 验证：真实 cmd + msys64 ls 探针逐块复现（hist 0→21、banner 留存、滚顶可见）后探针已移除；`cargo check`/`cargo test`（9 passed）通过；`npx vue-tsc --noEmit` 零 error。

## 2026-10-13 审计并修复多 tab / 放大 / 页面切换下的无法输入与无法滚动问题

- 背景/动机：用户反馈「启动 cmd → 输出超出一屏 → 双击标题栏放大 → 内容无法滚动」，并要求整体排查多 tab、放大、页面切换等操作下可能的无法输入/无法滚动。对 `TerminalCanvas.vue`/`PaneView.vue`/`paneStore`/`App.vue` 与 Rust session 侧做了全链路审计，并用 alacritty `Term` 探针实证放大后的历史/滚动行为。
- 审计结论（探针实证，非缺陷）：放大窗口时 alacritty `Grid::grow_lines` 会把 `min(新增行数, history)` 行历史拉回可见区并同步裁剪，`display_offset` 下移；内容远超一屏时放大后历史仍在、滚动正常（100 行输出 24→60 行：history 77→41，offset 3→41 可到顶，快照字段一致）；内容仅略超一屏时放大后 history=0、无历史可滚——属终端正确行为（内容已全部可见）。后端滚动链路（wheel→pendingScroll→rAF 合并→term_scroll→scroll_display→dirty→tick 快照）本身健康，「放大后无法滚动」在该场景下不是代码缺陷。
- 关键改动点（4 处真实缺陷）：
  1. `TerminalCanvas.vue` `onMouseDown`：`e.preventDefault()` 会连带阻止浏览器「点击聚焦」——从侧栏/搜索框/其他 pane 点回终端后画布没有 DOM 焦点，keydown 不再派发到画布（无法输入，Shift+PgUp/PgDn 本地翻页滚动一并失效）。在 preventDefault 后显式 `canvas.focus({ preventScroll: true })` 补回聚焦；`BroadcastView` 注释声明的「点击分块即可本地键入」也由此真正生效。
  2. `TerminalCanvas.vue` `onKeydown`：移除 `props.active` 门控（保留 RESERVED 与新增 `!props.sessionId` 防御）。keydown 能派发到画布即说明画布持有 DOM 焦点（事件目标必为焦点元素），门控只会丢真实输入：群发分块 active 恒 false 导致键入被全丢；多 pane 下点击非活动 pane 的画布后 props 尚未刷新也会丢首字符。焦点管理仍由 active watch / 点击聚焦负责；`onCompositionEnd` 补同类 sessionId 防御。
  3. `PaneView.vue`：`active` prop 由「本 pane 内的活动 tab」收紧为「全局活动终端」（`t.id === node.activeTabId && node.id === store.activePaneId`）。原语义下多 pane 会有多个画布同时 active=true：window resize 时各画布焦点夺回互相抢焦（可能抢到用户不在使用的 pane），键盘接管路由随之混乱。新语义全局仅一个画布参与抢焦，且 active=true 必然 v-show 可见（不会聚焦隐藏画布）。
  4. `TerminalCanvas.vue` `onWindowResize`：焦点夺回条件从「仅 active」扩展为「active 或仍持有 DOM 焦点」，覆盖群发分块（active 恒 false）中正在键入时最大化窗口失焦的场景。
- 僵尸会话修复（Rust，同类「无法输入/无法滚动」根因）：本地 shell 退出（`exit`）/读错误时 `pty_read_loop` 直接结束，而 `term_task` 的 select 各路均不完成 → 16ms tick 永久空转，直到某次写入失败才退出，且退出后无任何清理：注册表残留 handle（Term 常驻内存）、滚动置脏但无 tick 推快照（无法滚动）、输入写入即失败（无法输入）、session-list 仍显示已连接。修复：read task 退出时经容量 1 的 dead 通道通知 term task；term_task 新增 dead 分支即退出，收尾执行 `kill_then_remove` + `unregister_session` 并 emit `session-ended`。SSH 侧两类同类缺口一并修：会话 task 退出原先只注销 SessionManager、不同步移出 SessionRegistry（handle 残留）；连接失败路径同样只清理 Manager——占位 handle 无人消费输入、无 task 推快照，前端 tab 成为僵尸视图。现两者均补 registry 清理 + `session-ended`。
- 前端联动：`App.vue` 订阅 `session-ended`，按 sessionId 找到对应 tab 并 `closeTab`（幂等：用户已手动关过、或 `bc_` 群发会话无 tab 时安全跳过）。行为变化：shell 退出 / SSH 断连 / 连接失败后对应 tab 自动关闭，不再保留无法输入/滚动的死视图。
- 约束与权衡：自动关 tab 是当前架构（无「已退出」状态视图）下的务实选择，代价是断连即丢最后画面、连接失败原因仅记 Rust 日志前端不可见——登记为 `KNOWN_ISSUES.md` ISSUE-002，后续可做「会话已结束」状态视图 + 失败原因回显，由用户决定是否手动关 tab。移除 `onKeydown` active 门控的安全性基于「keydown 事件目标必为焦点元素」：画布不可见时浏览器会将焦点移出，不存在隐藏画布收到键入的路径。
- 验证：`cargo check` 通过；`cargo fmt --check` 中本次改动区域干净（存量 diff 位于未改动代码与探针 WIP，未一并重排）；`npx vue-tsc --noEmit` 零 error；IDE 诊断零新增。放大/滚动行为经探针实证（见上）。

## 2026-10-12 修复 SSH 会话放大窗口后终端不重排 / 不扩容（ISSUE-001）

- 背景/动机：KNOWN_ISSUES ISSUE-001——SSH 会话放大窗口后已有内容维持旧尺寸、后续输出仍按旧宽度排版；本地 shell 会话正常。根因已定位：`ssh_session_task` 的 `resize_rx` 被两处消费且各只更新一侧——select 的 resize 分支只调 `window_change` 通知远端 PTY，不重设本地 `TermState`、不置 dirty；而 `resize_session` 到达时 task 通常正阻塞在 select 上，消息几乎总被 resize 分支取走，本地 grid 尺寸不变、下一 tick `take_dirty()` 为 false 不推快照，前端停留在旧网格（本地网格宽度决定显示换行宽度，故「不重排」与「新输出按旧宽度」同源）。
- 关键改动点：
  - `src/session/ssh.rs` → `ssh_session_task` resize 分支：`window_change` 之后同一分支内 `term_state.lock().expect("term state poisoned").resize(cols, rows)`，本地与远端两侧在同一路径一起更新（resize 内部置 dirty，快照仍由下一 tick 统一 emit）；tick 分支 `try_recv` 排空保留作兜底并补注释说明（`TermState::resize` 幂等）。
  - `src/session/mod.rs` → `SessionRegistry::resize`：PTY `master.resize` 失败不再提前 return——先 `resize_tx.try_send` 保证 Term 侧一定收到消息，PTY 错误仅作为返回值上报，避免「PTY 改失败时本地 Term 也不重排」。
  - `frontend/src/components/TerminalCanvas.vue` → `scheduleResize`：`invoke("resize_session")` 的 `.catch` 由静默吞掉改为 `console.warn` 记录会话 id 与错误，保留此类问题的可观测线索。
- 约束与权衡：快照仍只由 tick  emit（不新增即时 emit 路径），保持 16ms 攒包批处理不变；tick 内 `try_recv` 兜底与 select 分支重复应用同一尺寸无副作用（幂等）；前端仅补日志不改控制流。SSH 连测试机 137 的实机复验（输出超一屏 → 放大窗口 → 已按新宽度重排）待用户执行，本地会话行为无回归风险（路径未动）。
- 验证：`cargo check` 通过；`npx vue-tsc --noEmit` 零 error。

## 2026-10-12 修复「连接管理」列表双击出现文字选择高亮

- 现象：在左侧「连接管理」面板双击主机/会话列表项时，会选中条目文字并出现蓝色高亮。
- 根因：列表条目样式 `.sp-item` 未设置 `user-select: none`（仅分区头 `.sp-head`/`.sp-group-title` 设了），双击即触发浏览器默认文本选择。
- 关键改动点：为 `.sp-item` 补 `user-select: none`——`side-panel-shared.css`（覆盖「已连接主机」「连接」列表，QuickCommandsPanel 共用同样式）与 `GroupTree.vue`（覆盖「主机分组」树内主机条目）各一处；同时给内联改名输入框 `.sp-rename-input` 补 `user-select: text`，避免被父级 none 影响改名时选字。
- 验证：`npx vue-tsc --noEmit` 通过。

## 2026-10-12 修复新开本地会话天生多 1 行空白 scrollback（滚动后内容整体下移一行、光标相对错位）

- 现象：打开本地 cmd tab 后，在终端区向上滚动（或单击/滚动），可见内容整体下移约一行，光标相对提示符往上串了一行（其绝对位置未变），滚轮向下可滚回；「Microsoft Windows [版本 …]」横幅上方露出一行空白。
- 根因：cmd/ConPTY 启动固定发 `ESC[2J`（= alacritty `ClearMode::All`），而 alacritty `Grid::clear_viewport` 即便在空屏上也会「至少向上滚 1 行」，把 1 行空白推进 scrollback。于是每个新建本地 cmd 会话天生带 1 行空白历史（`history_size()==1`）；此后任意正向滚动都会把这行空白露出并让可见内容整体下移一行（`display_offset` 0→1，光标 `cursor_y - display_offset` 同步上串）。用临时探针以真实 ConPTY + alacritty `Term` 逐字节重放定位：history 0→1 精确发生在 `ESC[2J` 的 `J` 字节；与 ConPTY 的「先缩后放」两次 resize 无关（不做 dance 结果一致）。
- 关键改动点：`src/terminal/mod.rs` 的 `TermState` 新增 `discard_startup_blank_history()`，在 `feed_bytes` 每次喂入后调用；当且仅当「处于实时底部（offset==0）、历史恰好只有 1 行、且该行全为空白（空格且无属性修饰）」时调用 `grid.clear_history()` 丢弃这行幻影空白。真实输出产生的历史会使行数 > 1，条件自然不再命中，用户真实 scrollback 不会被误删。探针验证：清历史后 `hr 1→0`、可见区首行仍为启动横幅。
- 附带：`TerminalCanvas.vue` 中「单击误滚」的旧诊断/旧判定（`diag` 浮层、`onDocMouseDown` 全局监听、快照打点等）已全部移除；`onMouseDown` 进入选择态时同步初始化 `dragClientY` 保留（避免首次 mousemove 前自动滚屏用旧值误判出界）。后端 `terminal/mod.rs`、`session/mod.rs` 的临时 offset 诊断 `eprintln` 已移除，临时探针测试文件已删除。
- 验证：`cargo check` 通过；`npx vue-tsc --noEmit` 通过。

## 2026-10-11 搜索覆盖整个会话缓冲区（含滚动历史）

- 背景/动机：用户反馈搜索不好用——搜半天没反应、反复试才搜到，且「就是超长不好找才搜索」。根因：原搜索只遍历前端持有的「可见快照」（`getSnapshot` 仅含当前屏幕 rows 行），而快照只在后端有输出时经 `session-output` 推送，滚动查看的历史行本就不在快照里；能否命中取决于快照恰巧包含目标内容。
- 关键改动点：后端 `terminal/mod.rs` 新增 `build_full_buffer`（遍历历史区 `Line(-history_size)` 至可见区，`abs_line = -L` 与既有 `scrollCoord` 约定一致）+ 序列化结构 `TermBuffer`/`BufferLine`；`session/mod.rs` 新增 `search_buffer` 方法与 `term_search_buffer` 命令，`main.rs` 注册。前端 `SearchPanel.runSearch` 改为对每个目标会话 `invoke("term_search_buffer")` 拉完整缓冲区后全量匹配（不再依赖 `getSnapshot` 的可见行）。
- 约束与权衡：完整缓冲区上限由 `SCROLLBACK_LINES`（1 万行）决定，单次搜索经 IPC 传入前端全量文本匹配；超长输出命中可能很多，沿用既有 `limit`（默认 500）截断。命中后 `term_scroll_to` 跳转回对应行（`TermState::scroll` 已置脏，画面会刷新）。每行仅传文本不带颜色，搜索与结果高亮不受影响。范围仍受「全部/当前」开关控制（默认当前激活终端）。
- 验证：cargo check 通过；vue-tsc + vite build 通过（前端 92 modules，无 lint 错误）。

## 2026-10-11 搜索默认范围改为「仅当前激活终端」

- 背景/动机：搜索面板的搜索范围默认是「全部打开的终端」，但用户多数时候只想在当前正看的这个终端里找内容，默认全量反而干扰。
- 关键改动点：`SearchPanel.vue` 的 `scope` 默认值由 `"all"` 改为 `"active"`（仅当前活动终端）；下拉项「全部打开的终端 / 仅当前终端」仍保留，需要时可手动切回全量。
- 约束与权衡：默认收窄到当前激活会话（`pane.activeSessionId`），其余多开终端不再参与匹配，结果更聚焦；跨终端搜索仍是同一选项切换即得，无功能损失。
- 验证：vue-tsc + vite build 通过（前端 92 modules，无 lint 错误）。

## 2026-10-11 终端窗口最大化后无法输入（失焦修复）

- 背景/动机：连接终端后正常输入（如 `ls` 可执行），但点击窗口最大化/还原后立刻收不到键盘输入。后端 `create_session`/`resize_session`/`handle_input` 均为幂等（仅调整 PTY 尺寸、不关闭会话），排除后端挂掉；定位为前端焦点问题。
- 根因：`onKeydown` 绑定在 canvas 上，靠 canvas 持有 DOM 焦点才捕获键盘事件；初始聚焦由 `props.active` 的 watch 触发 `focus()`。窗口最大化是系统级操作，会让 WebView2 失焦，而 `active` 状态未改变，focus watch 不触发，canvas 拿不回焦点，故 keydown 不再派发到终端。
- 关键改动点：`TerminalCanvas.vue` 的 `onWindowResize`（window resize 兜底）在重算 canvas 位图后，若 `props.active` 为真且当前未在输入框/文本域/可编辑区打字（`document.activeElement` 判定），则调用 `canvasEl.value?.focus({ preventScroll: true })` 主动夺回焦点。
- 约束与权衡：仅当本终端为活动态才夺回焦点，避免切到别的 pane 时误抢；避让弹窗输入框（搜索框/新建连接等 input、textarea、contentEditable），否则会抢走用户正在输入的光标。该兜底与 `active` watch 的聚焦互补，不冲突。
- 验证：vue-tsc + vite build 通过（前端 92 modules，无 lint 错误）。

## 2026-10-11 连接图标选择：默认选企鹅 + 区分 hover 与选中 + Linux 为主

- 结论（用户澄清）：默认**应当**选中第一个图标（Linux 企鹅），真正的问题是——鼠标划过网格时，hover 高亮与「已选中」用了同款蓝色，导致划到哪个（尤其第一个）看起来都像被选中。
- 修复① 默认选第一个：`hostIcon` 默认恢复为 `0xf31a`（企鹅）；新建/编辑预填未选时均回退 `0xf31a`；`confirmHost` 直接存 `hostIcon.value`（不再改 undefined）。
- 修复② 区分 hover 与选中（关键）：`.icon-cell:hover` 改为中性灰边框(#585b70)+深灰底(#313244)，与 `.sel` 的蓝色边框(#89b4fa)+浅蓝底明显不同；并加 `.icon-cell.sel:hover` 让已选中项悬停仍保持蓝色。这样鼠标划过网格不再产生「被选中」的错觉。
- 修复③ 顺序以 Linux 为主：`nerdIcons.ts` 的 `LINUX_ICONS` 重排——企鹅(0xf31a)置顶，随后常见发行版 Ubuntu/Debian/Fedora/CentOS/AlmaLinux/Red Hat/Arch/Mint/Manjaro/openSUSE…，小众/专业发行版靠后，**Windows(0xf17a) 与 macOS(Apple 0xf302) 放到最后**。
- 验证：vue-tsc + vite build 通过（无 lint 错误）。

## 2026-10-11 连接管理新增「删除连接」选项

- 需求：侧栏连接树（GroupTree）右键菜单原只有「编辑/打开」，现增加「删除」。
- Rust：`session/mod.rs` 新增 `SessionManager::remove_host`（从注册表 `inner.hosts` 移除并 `emit_list`），并加对称 Tauri 命令 `#[tauri::command] remove_host`；`src/main.rs` 的 `generate_handler` 注册该命令（与 `add_host` 配对）。
- `paneStore.ts`：新增 `closeHostTabs(hostId)`，整树收集该主机下所有 tab 后逐个 `closeTab`（同 leaf 多 tab 按序关、最后一个才收缩空 leaf），删除连接时清理其运行中会话视图。
- `sessionStore.ts`：新增 `deleteHost(id)`——`findLocation` 递归从分组树摘除主机；清 `selectedHostId`/`editingHostId`（并关弹窗）；调 `pane.closeHostTabs(id)` 关 tab；过滤掉引用该主机的本地静态会话；最后 `invoke("remove_host", {hostId})` 同步后端（失败仅告警不阻断）。已加入 store 导出。
- `GroupTree.vue`：右键菜单新增红色「删除」项（`.ctx-item.danger`，Catppuccin 红 #f38ba8），点击经 `window.confirm` 二次确认（提示含连接名与「会关闭所有已开终端」）后再 `session.deleteHost`。
- 验证：vue-tsc + vite build 通过（前端 92 modules）；`cargo check` 通过（remove_host 命令编译 + 注册无误）。
- 说明：主机数据为前端内存态（无 localStorage 持久化，重启由 seedTestHost 等重建），故删除仅影响当前会话；若后续接入持久化，删除亦应同步落盘。

> 每次非平凡改动必须追加一条。格式与意图复用机制见 CODING_STANDARD.md 第 14 节。

## 2026-10-11 连接弹窗加宽 + 图标支持自定义颜色

- 弹窗加宽：`NewHostDialog` 专属 scoped 样式把 `.modal` 宽度由 320px 提到 440px（仅影响新建/编辑连接弹窗，不改共享文件以免波及其它弹窗）。
- 图标自定义颜色：新增 `Host.iconColor?: string`。`createHost`/`updateHost` payload 增加 `iconColor`。
  - `NewHostDialog.vue`：图标行下方新增「颜色」行——原生取色器 `<input type="color">` + 8 个 Catppuccin 预设色板（点击即填）；右侧 `×` 清除恢复默认色。所选颜色实时预览到上方图标网格（`:style` 绑定 `hostColor`）。默认空 = 沿用默认色。
  - 渲染处绑定颜色：侧栏分组树 `GroupTree`、会话面板 `SessionPanel` 的 `.sp-ico`，以及主区 `PaneView` 的 `.t-ico`，均加 `:style="iconColor ? { color } : null"`。
  - `PaneView` 改 `tabGlyph`/`tabColor` 按 `hostId` 反查 `session.findHostById` 取主机图标与颜色（TermTab 本身不带 icon 字段），故编辑主机图标/颜色后已开 tab 实时生效。
- 验证：vue-tsc + vite build 通过（92 modules）。

## 2026-10-11 新建/编辑连接弹窗增加 nf-linux-* 图标选择

- `nerdIcons.ts`：新增 `LINUX_ICONS`（15 个 nf-linux-* 发行版/系统字形：Tux/Arch/Debian/Fedora/Gentoo/Mint/Manjaro/Raspberry Pi/Red Hat/SUSE/Ubuntu/openSUSE/Void/Slackware/CentOS/FreeBSD），codepoint 取自 Nerd Fonts Seti-UI「linux」集，随打包的 AdwaitaMono Nerd Font 分发无需本机安装。`hostGlyph` 改为优先返回主机自带 `icon` 字段，否则回退原 ssh/local 默认逻辑。
- `sessionStore.ts`：`Host` 接口加可选 `icon?: number`；`createHost` / `updateHost` 的 payload 增加 `icon`，写入并随连接保存。
- `NewHostDialog.vue`：在「分组」行上方新增「图标」行——一排自动换行的 Nerd Font 字形按钮组成的网格，选中项蓝色高亮（`rgba(137,180,250,0.18)` + `#89b4fa`）；新建默认 Tux(0xf312)，编辑时预填主机已有 `icon`。提交时把 `icon` 一并传给 store。
- 图标在侧栏分组树（GroupTree）与主区 tab（PaneView）均经 `hostGlyph` 渲染，故用户所选图标自动同步到两处，无需额外改动。
- 验证：vue-tsc + vite build 通过（92 modules）。

> 新条目置顶，条目之间仅空一行，不使用 `---` 分隔线。
> 预开发阶段（一行代码没写之前）的所有规范/架构/提示词调整汇总成一条。Phase 0（代码迭代开始）后每 Phase 一条。

## 2026-10-10 快速命令提示改为真实结果 + 显示目标终端

**性质**：缺陷修复（诊断 + UX）。需求：用户反馈点快速命令显示"已发送"但 WSL 无反应，需定位。

**背景/动机**：上一轮已补 CR 修复"不执行"，但用户仍报无反应。排查 `putTab` 会激活新 tab、`activeSessionId` 取活动 tab sessionId、Enter 键发送 `b"\r"`（keys.rs）与快速命令补的 `\r` 一致——链路正确。仍可能：① 命令发到了非 WSL 的活动终端（提示未告知目标）；② `write_session` 实际失败被 `.catch` 吞掉、提示却乐观显示"已发送"。原 tip 是误导式乐观提示（违反诚实反馈）。

**关键改动点**：

- `paneStore.ts`：新增 `activeTabTitle` computed（活动 tab 标题），导出供发送提示展示目标终端。
- `quickCommandStore.ts`：`sendCommand` 改 `async` 返回真实结果 `{ ok, name, target, error? }`，`await invoke` 后如实返回；快捷键触发把结果带入 `quick-command-triggered` 事件。
- `QuickCommandsPanel.vue`：`onSend`/`onShortcutTriggered` 按真实结果提示——成功显示「已发送「X」到 <终端名>」；无终端显示「请先打开终端」；失败显示「发送失败（<终端>）：<原因>」。

**约束与权衡**：不在未定位前臆改发送目标；先以诚实提示暴露"发到哪/是否失败"，再据现象决定（若显示发到 WSL 仍无反应=PTY 投递问题需运行时日志；若发到别的终端=活动 tab 未指向 WSL 的激活 bug）。

**验证**：`npx vue-tsc --noEmit` 零 error；lint 零诊断。待用户复测确认 tip 指向与成败。

## 2026-10-10 修复快速命令发送不生效（缺 CR 不执行）

**性质**：缺陷修复。需求：快速命令 ▶ / 全局快捷键点击后终端无响应。

**背景/动机**：用户反馈快速命令不起作用、疑问是否 Phase 4 未实现。排查确认 Phase 4 的真实发送已接通（`sendCommand` 调 `write_session`），但命令缺换行符——ConPTY 行模式需 `CR(\r)` 才执行，`LF` 仅回显不执行；后端 `broadcast_command` 已正确补 `b'\r'`，快速命令路径漏补，故命令写入 PTY 却不回车、shell 无响应。面板 tip 仍写「Phase 4 接真实终端后生效」误导。

**关键改动点**：

- `quickCommandStore.ts`：`sendCommand` 发送前补 `CR`（已含 `\r`/`\n` 行尾则不重复补），与 `broadcast_command` 一致；无活动终端返回 `null` 由调用方提示先开终端。
- `QuickCommandsPanel.vue`：`onSend`/`onShortcutTriggered` 提示区分「已发送当前终端」与「请先打开终端」；清理 3 处 `（Phase 4）` 占位文字；组件头注释改为「发送已接通，持久化/快捷键冲突收编待做」。

**约束与权衡**：换行符在前端补（保持 `write_session` 为原始字节原语），与 broadcast 在后端补的分工不同但语义一致；不重复补行尾避免双回车。

**验证**：`npx vue-tsc --noEmit` 零 error；lint 零诊断。

## 2026-10-10 对照修订后 TS 规约审查并修复前端代码

**性质**：代码审查 + 缺陷修复。需求：按修订后的 TS_CODING_STANDARD.md 复查 `frontend/src` 合规性。

**背景/动机**：刚据豆包评审修订完前端规约（区分 error/warning、Canvas `will-change` 标准化、rAF 禁大对象分配、triggerRef 同模块等），需回查既有代码是否仍合规、有无真实缺陷。

**关键改动点（4 处明确违规/bug 已修）**：

- `TerminalCanvas.vue`：Canvas CSS `will-change: contents`（非标准）→ 改 `contain: paint layout; will-change: transform;`（对齐 1.4.2）。
- `TerminalCanvas.vue`：绘制热路径每 run 做 `[...run.text].some` 分配数组 → 改 `for...of` 按码点迭代，零分配（对齐 1.2.3）。
- `quickCommandStore.ts`：`bindShortcutTrigger` 匿名监听、无幂等保护（重复调用会重复发命令且不可移除）→ 加 `shortcutListenerBound` 锁 + 命名句柄（对齐 1.5）。
- `App.vue`：顶部性能注释写 `will-change: contents`「加在主区 Canvas」，实际在 `TerminalCanvas.vue` 且值已不合标准 → 更正注释指向真实位置与正确 CSS。

**合规确认（无需改，规约必要且代码做对）**：快照存普通变量不进响应式（1.1）；rAF 查脏不每帧重画（1.2.2）；各组件 `addEventListener`/`ResizeObserver`/rAF 均在 `onUnmounted` 对称清理（1.5）；滚轮累积 rAF 合并 IPC（1.3）；后台 tab `v-show` 保终端（1.7）；无 `deep:true` watch、热路径无深拷贝。

**报告未强改（当前规模风险低，待定）**：`PaneView` 递归实例各挂一对全局 `window` 监听（N 节点=N×2，已清理非泄漏，可上提单例）；`TerminalCanvas` 空闲常驻 60fps rAF（可改按需调度）；`App.vue` 根级拖拽监听未包 `onMounted`/`onUnmounted`（根不卸载影响极小）。

**验证**：`npx vue-tsc --noEmit` 零 error；lint 零诊断。

## 2026-10-10 修订 TS_CODING_STANDARD.md（据豆包评审逐条修正）

**性质**：流程/规范修订。需求：按豆包评审修正前端规约中理想化/有张力/技术偏差/缺失项。

**背景/动机**：豆包评审指出硬门槛理想化（warning 一刀切、noUnusedLocals 误伤 SFC）、规则张力（一次只做一件事 vs 性能 checklist）、技术偏差（Canvas will-change 非标准、rAF 零分配绝对化、markRaw 副作用、IPC 阈值写死、triggerRef 跨模块）、缺失（版本声明/a11y/包体积）、表述重复（DoD 与正例重列）。

**关键改动点**：

- 区分 error/warning：零 error 为硬门槛，warning 允许但须 PR/AICHANGELOG 逐条说明或登 `.vue-tsc-ignore`，禁 `@ts-ignore`/`const _unused` 垃圾代码。
- Vue SFC 未用变量：由 vue-tsc 识别模板引用，ESLint 待引入（`@vue/eslint-config-typescript`）；明确禁为消报错写 hack。
- 「一次只做一件事」粒度=功能/bug 级，commit 按关注点拆分，不要求拆 PR。
- `triggerRef` 须与 `shallowRef` 同模块；markRaw 后响应式元数据用单独 `ref` 暴露。
- rAF 内「禁止大对象分配」（小对象字面量允许，引擎有 nursery 优化）；IPC 16ms/4KB 阈值可覆盖且须注释原因。
- Canvas `contain: paint layout` + `will-change: transform`（`contents` 标注非标准不推荐）。
- 新增版本基线（Vue≥3.5 / Pinia≥4 / `@tauri-apps/api`≥2 即 Tauri v2 / TS≥5.7 / vue-tsc≥2）。
- 补 a11y 基础要求与包体积约束（按需引入/<500KB gzip 首屏预算）。
- DoD 与 1.10 清单改为引用章节编号去重；反例 `new Array`→`Uint8Array`。

**约束与权衡**：项目当前 ESLint 未引入，规范标明「待引入」；warning 允许但需登记，避免为合规而 hack（评审核心关切）。

**验证**：文档评审；对应前端代码尚未因此改动。

## 2026-10-10 新增 TS_CODING_STANDARD.md 前端专属规约

**性质**：流程/规范建设。需求：工程 TS 代码占比大，需与 Rust 母规约同样严格的 TS/Vue 专属代码规约，聚焦性能与可维护性。

**背景/动机**：现有 `CODING_STANDARD.md` 以 Rust 为核心，前端规则分散在 9.7/9.8 等节；缺少成体系的前端性能红线（响应式/rAF/监听清理/克隆决策）与可维护性条款（类型纪律、store 边界、测试、DoD）。

**关键改动点**：

- 新建 `TS_CODING_STANDARD.md`（母规约为 `CODING_STANDARD.md`），对齐总则并细化：性能硬约束（大对象 `markRaw`/`shallowRef`、rAF 合并与零分配、IPC 聊天抑制、Canvas 禁抗锯齿+`contain`+`v-show`、监听清理、克隆决策、v-if/v-show、key/虚拟滚动、重排）、类型纪律（strict/零 any/显式 props-emits/store 返回显式）、状态边界（App.vue 只装配、单一数据源、action 单一职责）、组件/异步/IPC/错误/命名/注释/测试/lint 规范，以及前端 DoD 与反例正例。

**约束与权衡**：母规约 9.6/9.7/9.8 性能红线在本文件直接复用并扩展，冲突以母规约为准；本文件为母规约的前端补充，不自成体系重复。

**验证**：文档评审；后续前端迭代按本文件第 12 节 DoD 执行。

## 2026-10-10 设置页退出时切换 dock 功能应先关闭设置页

**性质**：Bug 修复 + 行为修正。需求：进入设置后点击其它 dock 功能，应先关闭设置画面、主区回到进入设置前的终端 tab 页，再切换到所点功能。

**背景/动机**：原 `selectPanel` 的侧栏分支未处理「当前正处于设置页」的情况——在设置页点 资源监控/会话管理 时 `mainPage` 仍停在 `'settings'`，设置页持续渲染不关闭，被点面板只挂到侧栏，表现为「设置画面没关掉、资源监控显示不对」。

**关键改动点**：

- `panelStore.ts` `selectPanel` 侧栏分支开头新增：若 `mainPage.value` 非零（处于设置页），先 `getPanel("settings").active=false`、`mainPage.value=null`，并把 `showLeftSidebar/showRightSidebar` 恢复为 `sidebarVisibleBeforePage` 快照，再继续按原规则激活所点面板。页面型分支维持「进设置收起两侧栏 + 记录快照、退出恢复」不变。

**约束与权衡**：仅修正「设置页 + 侧栏并存」这一状态，未改动「点已激活图标=收起该栏」的 VSCode 独占交互；返回后若某侧栏仍激活，再次点它在展开/收起间切换（同 VSCode）。

**验证**：`vue-tsc` 零类型错误。手动：设置→资源监控→会话管理，设置页关闭、主区回到终端 tab、所点面板在对应侧栏展开。

## 2026-10-10 标题栏双击最大化：空白区可最大化、控件不触发

**性质**：Bug 修复。需求：双击标题栏空白处应最大化/还原窗口；部分区域无响应让用户怀疑受搜索框影响。

**背景/动机**：`.tb-left`/`.tb-center`/`.tb-right` 三个大容器都挂了 `@dblclick.stop`，而 `.tb-center` 是 `flex:1` 占满中间，导致整块中间（含搜索框）与左右区双击都被吞掉，只有极少数缝隙能响应，表现「有些能有些不能」。

**关键改动点**：

- `TitleBar.vue`：把 `@dblclick.stop` 从 `.tb-left`/`.tb-center`/`.tb-right` 三个容器移除；改为加在真正的交互控件上——菜单按钮、下拉项、布局按钮、最小化/关闭按钮、搜索 `<input>`（控件本身双击不触发最大化）。最大化按钮故意不加 `.stop`，双击它同样最大化/还原（与单击切换一致）。

**约束与权衡**：单点标题栏空白仍可拖拽移动（`onDragStart` 在 mousedown 同步调 `startDragging`）；双击序列由 `onDragStart` 的 300ms 同位移判定跳过拖拽、交给 `@dblclick`。

**验证**：`vue-tsc` 零类型错误。手动：双击标题栏各处空白区均最大化/还原；双击搜索框/按钮不触发窗口缩放。

## 2026-10-10 dock 面板默认左右栏归属调整

**性质**：结构调整。需求：会话管理/文件管理/搜索/SSH 密钥 默认在左栏；快速命令/命令历史/资源监控 默认在右栏；设置仍为主区页面。

**背景/动机**：原默认列归属不符合用户心智（搜索曾被放在 dock 底部、快速命令在左），按用户要求重排固定面板的默认 `dockSide`。

**关键改动点**：

- `panelStore.ts` `INITIAL_PANELS` 重排：左栏 = sessions/file-tree/search/ssh-keys，右栏 = quick-commands/command-history/resource-monitor，settings 仍 `openIn:"page"` 置底；`defaultSide` 与 `dockSide` 同步。`PanelId` 新增 `search`（先于 command-history）。
- `icons.ts` `ICON_PATHS` 补 `search` 放大镜 SVG（否则 `Record<PanelId,string>` 缺键编译失败）。

**约束与权衡**：固定 8 个面板不变（仍不允许动态增减）；ActivityBar 按 `dockSide` 排序渲染，数组顺序即栏内图标顺序。

**验证**：`vue-tsc` 零类型错误。

## 2026-10-10 搜索改回常规 dock 面板（搜索主窗体终端文本），移除命令面板

**性质**：结构调整 + 功能澄清。需求：dock 搜索应是常规 dock 图标（与上方功能一致、可独占切换），放在命令历史上方，功能是搜索主窗体终端文本（VSCode 风格），而非底部按钮 + 命令面板。

**背景/动机**：之前误把 dock 搜索做成底部独立按钮 + 全局命令面板（搜索命令/功能），与用户期望「搜索主窗体文本」不符。

**关键改动点**：

- `panelStore.ts`：新增面板 `search`（dockSide 右、openIn 侧栏），置于 `command-history` 之前；移除 `showCommandPalette/openCommandPalette/closeCommandPalette` 状态与导出。
- `ActivityBar.vue`：删除底部 `.activity-extra` 搜索按钮及其样式；图标统一走 `getPanelIconSvg`。
- `SidePanel.vue`：新增 `search` 分支，渲染搜索输入框 + Phase 9 占位（检索终端滚动缓冲）。
- `TitleBar.vue`：标题栏搜索框 `@focus/@click` 由 `openCommandPalette()` 改为 `selectPanel('search')`。
- `App.vue`：移除 `CommandPalette.vue` 挂载与导入；删除 `CommandPalette.vue` 文件。
- `PROMPT_TEMPLATE.md`：Phase 9 将 dock/标题栏搜索更正为内容搜索，命令面板单列 Phase 9 实现。

**约束与权衡**：真实文本匹配需终端缓冲区（Phase 8 才落地），故搜索面板当前为占位，归 Phase 9；未顺手实现内容检索本身。

**验证**：`vue-tsc` 零类型错误；`cargo check` 不受影响（纯前端改动）。

## 2026-10-10 群发后端数据模型：单一群发会话关联多个已连接主机（仅数据模型层）

**性质**：功能实现（数据模型层）。需求：群发在后端建模为「一个会话对象关联多个已连接主机」，左侧面板/网格展示不变（用户确认仅数据模型层）。

**背景/动机**：原 `broadcast_command` 直接吃一串 `session_ids`，没有「群发=一个会话」的概念；为与前端 `broadcastTargets` 对齐，引入 `BroadcastSession`。

**关键改动点**：

- `session/mod.rs`：新增 `BroadcastMember{ host_id, session_id }` 与 `BroadcastSession{ id, members }`；`SessionManagerInner` 新增 `broadcasts` 表；新增 `create_broadcast(members)->id`、`broadcast_members(id)`、`close_broadcast(registry, id)`（回收专属 `bc_` 成员会话，已开会话保留）。
- `session/mod.rs` 命令：`create_broadcast`/`close_broadcast` 注册到 `main.rs`；`broadcast_command` 签名由 `session_ids: Vec<String>` 改为 `broadcast_id: String`，内部按 `broadcast_members` 扇出到各 `session_id`（仍追加 CR 执行、4KB 上限、丢新策略）。
- 前端 `sessionStore.ts`：新增 `broadcastSessionId`；`setBroadcastTargets` 调 `create_broadcast`（失败兜底仍按本地目标）；`clearBroadcastTargets` 调 `close_broadcast`；`broadcastCommand` 按 `broadcast_id` 扇出。

**约束与权衡**：`bc_` 会话是群发专用容器，群发结束由 `close_broadcast` kill 回收，避免 registry 堆积孤儿 PTY；已开会话复用原 sessionId、不污染交互 tab。左侧面板/网格不展示 `broadcasts`（仅数据模型）。

**验证**：`cargo check` 通过；`vue-tsc` 零类型错误。

## 2026-10-09 终端 scrollback + 滚动条（群发超长输出可回看）

**性质**：功能实现。需求：群发分块输出超长时应有纵向滚动条方便查看结果（终端 tab 同样受益）。

**关键改动点**：

- `terminal/mod.rs`：scrollback 从 0 开到 10k 行（`SCROLLBACK_LINES`）；`TermState` 新增 `scroll/scroll_to/take_dirty`（dirty 收进结构体）；`build_snapshot` 改为按 `display_offset` 平移的显示窗口遍历（`Line(window_top + row)`，负 Line 直接索引 grid 历史区）；快照新增 `display_offset`/`history_rows` 字段。
- `local.rs`：`TermState` 装入 `Arc<Mutex<>>`（SessionHandle.term 共享给滚动 command 短锁访问；term_task 锁段内纯同步不跨 await），dirty 标志从 task 局部变量移入 TermState。
- `session/mod.rs`：`SessionHandle` 新增 `term` 字段；registry 新增 `term_scroll/term_scroll_to`；两个 command `term_scroll`（相对 ±N 行，滚轮/Shift+PageUp）、`term_scroll_to`（绝对 offset，滚动条拖拽）已注册 main.rs。
- `TerminalCanvas.vue`：滚轮一格 3 行（累积进 `pendingScroll`，rAF 每帧合并成一次 IPC）；右缘 4px 半透明 thumb（内容未超屏不显示）；mousedown 命中右缘 12px 命中带进入拖拽，window mousemove 跟随；`Shift+PageUp/PageDown` 本地翻页（不发给 shell）；光标 y 按 `cursor_y - display_offset` 换算，滚出视口不画。

**约束与权衡**：滚动只改 display_offset 不动 grid，快照经 16ms tick 重推（滚动响应 ≤1 帧 + 16ms）；滚轮高频 IPC 用 rAF 合并（60/s → ≤1 invoke/帧）；`alacritty_terminal 0.24.2` 的 `Scroll` 枚举在 `grid` 模块、`display_offset` 是 `Grid` 的方法（字段私有）——Term 侧无独立 getter。

**验证**：`cargo clippy -- -D warnings` 零警告；`npm run build` 通过。验收：会话里跑超长输出（如 `dir -Recurse`）→ 分块/终端出现滚动条 → 滚轮回看历史、拖拽 thumb 跳转、Shift+PageUp/PgDn 翻页；滚回底部后继续观察实时输出。回到底部可用滚轮滚到底或点击滚动条最下端（offset=0）。

## 2026-10-09 群发验收修复：bc_ 会话误注册成主机 + ConPTY 回车符

**性质**：缺陷修复（上一条群发真实执行的手动验收问题）。

**现象**：(1) 勾选主机后「已连接主机」凭空多出条目，反复勾选持续增长；(2) 群发命令回显在分块画布上但 shell 不执行。

**根因与修复**：

- `TerminalCanvas` 的 `hostId` 缺省回落到 `sessionId`，BroadcastView 分块未传 → `create_session("bc_h1", host_id="bc_h1")` 把群发会话注册成新主机并推送 session-list，前端 `applySessionList` 按新主机合并进分组树。修复：BroadcastView 补传真实 `hostId`/`sessionName`；后端 `create_session` 对 `bc_` 前缀会话跳过 `manager.register_session`（群发会话是执行容器而非用户资产，不进 session-list、不涨主机 session_count）。已长出的脏数据是内存态，重启即清。
- 群发命令追加 `\n`（LF）：ConPTY 输入按行模式处理，仅 CR 触发执行，LF 只回显不执行。修复：`broadcast_command` 改追加 `\r`——与按键路径 Enter 编码（keys.rs `"Enter" => \r`）一致，即群发模拟的正是「按下回车键」。CR 为终端标准 Enter 编码，Linux 侧 tty 行规程 ICRNL 默认转换处理，无需按会话类型区分。
- 补充：分块未传 `shell` → `bc_` 会话按平台默认起 PowerShell，与主机所选 bash 不符。修复：BroadcastView 透传 `h.shell`（"gitbash"/"wsl" 等，ShellKind::parse 直接支持）。

**验证**：`cargo check` 零错误零警告；`npm run build` 通过。验收：勾选主机不再新增「已连接主机」条目；群发 `dir` 各分块真实执行并回显输出。

## 2026-10-09 群发真实执行：分块接入实时终端画布 + 专用群发会话

**性质**：功能实现（Phase 4 群发接真实 PTY，替换 BroadcastView 占位文案）。

**需求**：用户要求实现群发分块「（Phase 4 接真实执行，此处实时显示 test-app-01 的输出）」占位对应的真实执行与实时回显。

**关键改动点**：

- 后端 `broadcast_command` 参数从 `host_ids`（写入主机的全部活跃会话）改为 `session_ids`（精确写入指定会话），并移除 `SessionManager` 依赖。原「写主机全部会话」会把群发命令塞进用户正在交互的 tab（vim/top 被污染），改为前端显式指定会话集合。
- 群发会话语义：每台目标主机一个**专用群发会话** `bc_<hostId>`，由分块内终端画布挂载时幂等 `create_session` 创建（复用 Phase 3 幂等设计，重复勾选不重复建会话）。
- `sessionStore`：`broadcastCommand` 重写为 async（`invoke("broadcast_command", { sessionIds, input })`，返回后端实际送达数）；新增 `broadcastSessionIdOf(hostId)`；删除 `lastBroadcast`（唯一消费者是占位渲染）与 `ensureHostTab` 依赖（群发不再往 pane 塞 tab）；`paneStore.ensureHostTab` 连同导出一并删除（死代码）。
- `BroadcastView.vue`：分块输出区由占位文案替换为内嵌 `TerminalCanvas`（`:active="false"` 不自动抢焦点，点击分块可本地键入）；`bpane-body` 改为无 padding flex 容器，渲染交给画布 DPR 绘制。
- `BroadcastBar.vue`：`sendBroadcast` await 送达数，提示区分「全部送达」与「N/M 台（会话未就绪或队列满）」。

**约束与权衡**：bc_ 会话在取消勾选/关闭群发 tab 时不关闭（TerminalCanvas 卸载不 close 的拖拽分屏规则），泄漏上限 = 出现过的目标主机数，重复勾选幂等复用，应用退出全部回收；群发与用户 tab 会话完全隔离是安全优先的取舍（失去「延续 tab 内 cwd 状态」的群发方式，但多主机群发本就各机独立）。

**验证**：`cargo check` 零错误零警告；`npm run build` 75 modules 通过。手动验收：勾选 ≥2 台主机 → 群发 tab 分块各自出现 PowerShell 提示符 → 底部输入 `dir` 回车 → 各分块实时显示各自输出 → 取消勾选分块随之消失。

## 2026-10-09 群发 UX：关闭群发 tab 即取消勾选 + 命令输入框移至主窗口底部

**性质**：交互改进（Phase 4 群发表征）。

**需求**：用户希望 (1) 关掉「群发」tab 时自动取消所有勾选、终止当前群发；(2) 群发命令输入框放到主窗口底部，而非左侧会话面板。

**关键改动点**：

- `sessionStore` 新增 `clearBroadcastTargets()`：清空 `broadcastTargetIds` 并关闭群发视图 tab（幂等）。
- `paneStore.closeTab`：被关闭的 tab 为 `kind === "broadcast"` 时调用 `clearBroadcastTargets()`，即关 tab = 取消勾选（与取消最后一个勾选的链路一致，无递归风险——tab 已先移除，二次 close 走早退）。
- 左侧 `SessionPanel` 移除「命令群发」分区（输入框、吸底样式、第四段折叠状态）；命令输入框逻辑迁至新建的 `BroadcastBar.vue`。
- 新增 `BroadcastBar.vue`（主窗口底部栏：显示「群发到 N 台」+ 输入框 + ▶ 群发 + 发送提示），仅当有勾选目标时显示。
- `App.vue` 把主区包进纵向 `.main-wrap`（主区 + 底部栏），`MainArea` 补 `min-width/min-height: 0` 适配列布局。

**约束与权衡**：底部栏不自动抢焦点（避免打断终端输入）；仅当 `broadcastTargetCount > 0` 出现，与之前「勾选才显示」一致。SessionPanel 现严格为「主机分组 / 已连接主机 / 会话」三段。

## 2026-10-09 修复：勾选群发后覆盖整个主区、原有 tab 全不可见

**性质**：交互修复（Phase 4 群发表征）。

**背景 / 动机**：用户反馈「一勾选群发所有 tab 页都看不到了」。根因：原 `MainArea` 在 `broadcastTargetHosts.length > 0` 时用 overlay 把整个 `pane-workspace` 替换成群发网格，导致用户已开的终端 tab 全部被遮住；且发送时 `arrangeBroadcastGrid` 又会把整棵 pane 树重排，进一步打乱布局。

**关键改动点**：

- 群发改为「在 pane 系统内新开一个 `群发` tab，tab 内按主机分块」：`TermTab` 增加 `kind: "terminal" | "broadcast"`；`paneStore` 新增 `openBroadcastTab`/`closeBroadcastTab`（已有则激活，否则在活动 leaf 新建）。
- `sessionStore.toggleBroadcastTarget`：勾选后自动开/激活群发 tab，全部取消则关闭之；原有终端 tab 全程不受影响。
- 新增 `BroadcastView.vue` 承载分块网格（从 `MainArea` 迁出），`PaneView` 对 broadcast tab 渲染该组件、且不对其调 `close_session`；终端 tab 仍用 `TerminalCanvas` 且保持全部挂载 + `v-show`（后台输出订阅不变）。
- 删除 `MainArea` 的群发 overlay 与相关样式、`paneStore.arrangeBroadcastGrid`（与 BroadcastView 重复），`broadcastCommand` 不再重排 pane 树。

**约束与权衡**：群发视图 tab 标题随目标数动态为 `群发 (N)`；当前每块输出仍为 Phase 4 占位（真实逐主机回显 Phase 5 接入）。`TermTab.sessionId` 改为可选以容纳无会话的群发视图 tab；`TerminalCanvas.sessionId` 同步可选并加空值守卫。

## 2026-10-09 修复：双击本地环境任意 shell 都打开 PowerShell（Phase 4 回归）

**性质**：Bug 修复（Phase 4 seed 链路）。

**背景 / 动机**：用户反馈「本地环境不管打开哪个，开的都是 PowerShell」。根因：`seed_local_shells` 写入的 `host_id` 为 `s.id`（如 `cmd`/`powershell`），漏了约定前缀 `local-`。而前端 `applySessionList` 用 `host_id.startsWith("local-")` 解析 `shell` 种类、后端 `create_session` 也靠 `local-` 前缀回退推导 shell。前缀缺失 → `host.shell` 恒为 `undefined` → `create_session` 收不到 shell 且 `session_id` 是 `term-xxx`（非 `local-` 前缀）→ 退化成平台默认 PowerShell。

**关键改动点**：`src/session/mod.rs` `seed_local_shells`：主机 `host_id` 改为 `local-<shellId>`（如 `local-cmd` / `local-powershell`），与 `HostEntry` 文档约定及 `create_session` 回退推导一致。前端据此正确解析出 `cmd`/`gitbash`/`wsl` 等 `shell` 透传，双击打开即启动正确 shell。

**约束与权衡**：仅修 seed 前缀，不动前端解析与前缀约定；`host_id` 现已与 `create_session` 回退、`applySessionList` 的 shell 解析三处一致。

## 2026-10-09 修复：关闭会话后「已连接主机」列表不刷新（一直保留）

**性质**：Bug 修复（Phase 4 会话状态推导语义）。

**背景 / 动机**：用户反馈「已连接的主机，关闭后列表不更新，只要打开就一直保留」。根因：`unregister_session` 只把 `session_count -1`，未改 `host.status`；前端「已连接」列表按 `status !== "disconnected"` 过滤，故关闭后仍判定为已连接，永久滞留。

**关键改动点**：

- `src/session/mod.rs` 新增 `derive_status(host_type, session_count)`：状态由「活跃会话数」单一事实来源推导——preset 主机固定 `preset`；其余有会话=`connected`、会话归零=`disconnected`。
- `register_session` / `unregister_session` 据此设置 `host.status`；`seed_local_shells` 初始状态改为 `disconnected`（尚未开终端）。
- 由此「已连接主机」列表随会话开关实时刷新：开终端→出现，关会话→移除。

**约束与权衡**：本地 shell 在未开终端时显示为 `disconnected`（段1 树中图标 ✕），仅「已连接」列表（段2）在有活跃会话时出现；语义一致、单一事实来源。PTY 进程自行退出（如 `exit`）未触发 unregister 的情况仍属独立生命周期问题，不在本次修复范围。

## 2026-10-09 Phase 4：会话管理面板接真实数据 + 多会话 + 命令群发 + 快速命令真实发送

**性质**：后端新模块（会话管理器）+ 前后端集成（真实主机/会话列表、群发、快速命令发送）。

**背景 / 动机**：Phase 1~3 的会话管理面板是前端占位数据，主机/会话均不真实。Phase 4 按 PROMPT_TEMPLATE 把会话面板接到 Rust 推送的真实数据，支持多会话管理、命令群发到多台主机会话、快速命令真实写入活动终端。经与用户确认采用「真实数据优先 + 分组作视图层」（主机/状态来自 Rust，前端分组仅作展示归类、拖拽归类持久化回 Rust），本次实现「核心优先」（真实列表、双击激活、群发分块网格；快速命令配置持久化留待下一轮）。

**关键改动点**：

- 后端 `src/session/mod.rs` 新增 `SessionManager`（`std::sync::Mutex` 保护 HostEntry/SessionInfo 表；持有 AppHandle，状态变更经 Tauri 事件 `session.list` 推送全量快照）。新增 `HostEntry/SessionInfo/SessionList` 模型，字段对齐前端。
- 新增 Tauri 命令：`list_sessions`（拉取快照）、`set_host_group`（拖拽归类持久化）、`add_host`（新建预设主机占位）、`broadcast_command`（把命令写入多台主机活跃会话 PTY，末尾补换行使其执行；返回送达会话数）。
- `create_session` 增加 `host_id`/`display_name` 参数，创建会话后调用 `register_session` 登记到归属主机（会话数 +1）；`close_session` 增加 `unregister_session`（会话数 -1）。`main.rs` 在 `setup` 注入 AppHandle 并种子本机可用 shell 主机（归入「本地环境」分组）。
- 前端 `sessionStore`：由前端占位改为消费 `session.list` 事件（按主机 id 合并：更新状态/会话数、按 group 路径移动、补新增）；`initLocalShells` 改为 `initSessionSync`（拉取一次 + 订阅事件）；`broadcastCommand` 改为真实群发 + 主区分块网格；拖拽主机后 `setHostGroup` 持久化分组路径；新建主机 `add_host` 持久化。
- 透传通道：`TermTab`/`TerminalCanvas`/`PaneView` 把 `hostId` 与会话展示名传给 `create_session`（Rust 据此归属主机）。
- `paneStore` 新增 `ensureHostTab`（确保主机有会话 tab）、`arrangeBroadcastGrid`（按 ≤3 单行 / ≥4 按 √n 折行排布分块网格）、`activeSessionId`（快速命令发送目标）。
- 快速命令 `sendCommand` 由占位改为真实写入活动终端 PTY（`write_session`），并显示最近发送提示。
- 主机项新增会话数 badge。

**约束与权衡**：

- Tauri 命令内禁 `.await`，`SessionManager` 全同步（cold path 短锁），AppHandle 存独立 Mutex、emit 时克隆后释放，不与状态锁形成嵌套竞争（打破死锁）。
- 事件 `session.list` 为全量快照（仅状态变更时推送，非逐字符输出流），符合 CODING_STANDARD「批量事件」约束；输出流仍走既有 `session-output`（每会话 per-char）。
- 前端分组树为客户端结构、按 Rust 主机 id 合并；仅拖拽归类/新建主机会回写 Rust，其余分组操作（建空组、排序）为前端本地态，重载不持久化（持久化留待后续 Phase）。
- 本地 shell 主机始终视为已连接（本机随时可开终端），故第二段「已连接主机」默认列出本地 shell，便于勾选群发；预设/SSH 主机状态由 Rust 标记。
- 快速命令配置（分组/快捷键）持久化按范围约定留待下一轮，本次仅实现真实发送。

## 2026-10-08 功能：主机分组支持分组拖拽（嵌套子分组）+ 上下重排

**性质**：交互增强（段1 主机分组树拖拽）。

**动机**：用户要求分组也能拖动——A 分组拖到 B 分组里成为其子分组；并且分组/主机项都可通过拖拽调整上下摆放顺序。

**改动点**：

- `sessionStore`：
  - 拖拽高亮状态由单一 `dragOverGroupId` 升级为带位置的 `dragOver: { id, position: 'into'|'before'|'after' }`（新增 `DropPosition` 导出类型）。
  - 新增通用 `moveNode(dragId, dragType, targetId, targetType, position)`：递归 `findLocation` 定位节点所在数组与下标；`isDescendant` 阻止把分组拖入自身子树；`into`=作为目标分组子级（host→hosts / group→children 末尾追加），`before/after`=同级前/后插入（上下重排）。非法组合按直觉回退：host 落 group 上→归入该 group；group 落 host 上→作为该 host 所在分组的子分组（前→首/后→尾）。移除旧的 `moveHost`/`dragOverGroupId`/`setDragOverGroup`。
- `GroupTree.vue`：分组标题 `draggable="true"`（与主机同样可拖）；拖拽源写入 `node-id`+`node-type`+`text/plain`（Firefox 兜底）。放置判定：落在分组「区块」(标题/项目之外的空白)=嵌套(`into`)；落在分组标题/主机项上按光标上/下半区=同级 `before/after`。高亮：`.sp-group.drag-over`（嵌套，左蓝条）、`.drop-before`/`.drop-after`（上下蓝条）。子项 `.stop` 阻止冒泡到父分组避免误高亮。

**约束与权衡**：本地 shell 主机（`h.shell` 存在）仍 `:draggable="!h.shell"` 不可拖（保持既往约定）；`into` 且 host 已在目标分组则无操作（避免重排到末尾）。双击/右键开终端、单击选中逻辑未变。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 精简：主机分组（段1）去除已连接绿点（由段2「已连接主机」表达）

**性质**：UI 精简（会话管理面板块 1）。

**动机**：用户指出段1 主机分组里的绿点（已连接标识）与段2「已连接主机」列表重复，可移除。

**改动点**：

- `GroupTree.vue`：移除主机项 `<span class="sp-dot" :class="h.connected ? 'on' : 'off'">` 的 DOM 与配套 `.sp-dot / .sp-dot.on / .sp-dot.off` 样式（仅 GroupTree 作用域使用，段2 在 `ConnectedHosts.vue` 独立样式不受影响）。主机名 `<span class="sp-name">` 直接顶到项内边距，无对齐依赖。

**约束与权衡**：主机分组保留完整的增删/拖拽/双击开终端等能力，仅去掉视觉冗余的连通性标识；连通性信息仍由段2 列表承载。Host.connected 字段保留（数据语义未变）。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 交互：左侧 Activity Bar 去掉持久选中态，改为 hover/点击动效

**性质**：交互/视觉微调（左侧 dock）。

**动机**：用户要求左侧 dock 不显示选中（高亮/指示条）状态，改为 hover 有动作、点击有动作。

**改动点**：

- `ActivityBar.vue`：移除 `.activity-icon.active` 背景高亮与左边缘 `.icon-indicator`（2px 蓝条）及其 DOM 元素；模板 `:class` 去掉 `active`，新增 `pulsing`。
- 新增 `pulseId` ref：点击 `onIconClick` 切换面板后给该 icon 打 `pulsing` 类，`setTimeout(220ms)` 清除；CSS `@keyframes icon-pop`（scale 1→0.82→1）作点击回弹反馈。
- hover：`.icon-emoji` 加 `transition: transform` 与 `.activity-icon:hover .icon-emoji { transform: scale(1.12) }` 轻微放大反馈。
- **整框不变色**：移除 `.activity-icon:hover` 的背景高亮（用户要求只 icon 有动效、方框背景不变）；拖拽半透明也改为仅作用于 `.icon-emoji`（`dragging` 类），不动整框。
- 面板 `active` 状态仍由 `store.selectPanel` 维护（功能不变），仅不再渲染持久选中样式。顶部注释同步更新。

**约束与权衡**：点击脉冲与 hover 放大共用 `.icon-emoji` 的 transform，脉冲动画播放期间覆盖 hover 缩放，结束后回归 hover 态，无冲突；拖拽（dragging 半透明）逻辑不受影响。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 微调：标题栏高度收窄 4px（44→40）

**性质**：样式微调（TitleBar 尺寸）。

**动机**：用户建议标题栏再稍窄 2~4px 更协调。

**改动点**：

- `TitleBar.vue`：`.titlebar` 高度 `44px → 40px`；联动 `.tb-dropdown` 的 `top: 44px → 40px`（菜单对齐标题栏下沿）、`.tb-win-btn` 高度 `44px → 40px`（避免按钮溢出标题栏）。

**约束与权衡**：菜单按钮 `.tb-menu-btn`（30px）、布局按钮 `.tb-layout-btn`（32px）均低于 40px，不受高度缩减影响；下拉菜单位置仅依赖 titlebar 高度，已同步。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 修复：标题栏窗口控制改为 VS Code（codicon）风格 + 最大化/还原区分

**性质**：UI 风格对齐（TitleBar 窗口控制）。

**动机**：(1) 用户指出右上角最大化按钮在「已最大化/未最大化」时图标无区别，应可区分；(2) 后续用户认为 `▢/▣` Unicode 字形「有些怪」，要求与 VS Code 风格一致。

**改动点**：

- `TitleBar.vue`：窗口控制三个按钮（最小/最大/关闭）整体改为内联 SVG，路径取自 VS Code `codicon`（`chrome-minimize`/`chrome-maximize`/`chrome-restore`/`chrome-close`），`viewBox=0 0 16 16`、`fill: currentColor`，尺寸 12px，与 VS Code 标题栏一致。
- 最大化按钮按 `isMaximized` 切换图标：未最大化显方框（maximize），已最大化显「叠放双框」（restore）；提示文案同步「最大化 / 向下还原」。
- 移除此前为区分态加的 `.is-max` 蓝字高亮——VS Code 仅靠图标形状区分，不额外染色（避免「怪」观感）；`isMaximized` 状态仍由挂载时 `isMaximized()` 初值 + `onResized` 订阅同步。

**约束与权衡**：仅 Tauri 生效；浏览器预览 `isTauri` 为 false，`isMaximized` 恒 false，显示 maximize 常态。布局按钮（≡/◧/◨）保持文字图标不变，仅窗口控制走 SVG。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 修复：改名输入框按内容宽度自适应（不撑满窄 tab）

**性质**：样式/交互微调（改名 input 宽度）。

**动机**：用户指出标题较窄的 tab 进入改名时，输入框因 `flex: 1` 撑满整条 tab（最宽 180px），窄标题也被拉宽，不合适。

**改动点**：

- `PaneView.vue`：`.t-rename` 去掉 `flex: 1`，改为 `flex: 0 1 auto; width: auto;`，并给 input 绑 `:size="Math.max(4, editingName.length || 4)"`，宽度随文字长度自适应（最小 40px）。
- `SessionPanel.vue`：段3 改名框 `.sp-rename-input` 从无样式（默认 20 字符宽）补为 `flex: 0 1 auto; width: auto;`，同样绑 `:size` 按内容自适应（最小 60px），保持两侧一致。

**约束与权衡**：用 `size` 属性估算宽度（`size` 按平均字符宽，CJK 略窄于实际，可接受）；未引入隐藏 span 测量，保持简单。tab 仍受 `max-width: 180px` 约束，超长名照常截断。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 修复：分组拖到分组上应默认嵌套（含空分组/标题区）

**性质**：交互修复（段1 分组树拖拽判定）。

**动机**：用户实测发现「把测试环境拖到生产环境里作为二级目录」做不到——原实现把分组标题（及仅含标题的空分组整块）判成 `before/after` 同级重排，导致分组拖到分组上永远被当重排、无法嵌套。

**改动点**：

- `GroupTree.vue` 新增 `computeGroupPosition(e)`：落到分组**标题区**（含空分组，整块即标题）一律 `into`（嵌套）；仅落在分组**体的上/下边缘 15% 带**才返回 `before`/`after`（同级重排）；分组体内部其余区域也 `into`。
- 分组容器 `.sp-group` 的 `dragover`/`drop` 改走 `onDragOverGroup`/`onDropGroup`（内部用 `computeGroupPosition`），不再由标题单独拦截；标题移除自身 `dragover`/`drop` 与 `drop-before/after` 类，事件冒泡到容器统一判定。
- 新增 `.sp-group.drop-before`/`.drop-after` 蓝色上下横条（拖到分组顶/底边缘重排时），`into` 维持 `.drag-over` 左蓝条+底色高亮。
- 主机项仍走 `onDragOverPos`/`onDropPos`（host 间 `before/after` 重排），分组间重排现可经「拖到分组顶/底边缘」或「拖到某主机项上→归入该主机所在分组」实现。

**约束与权衡**：分组拖到分组 = 默认成为子分组（最常用直觉）；想与某分组同级排序时，把拖拽源停在目标分组的**最上/最下边缘**即可。本地 shell 主机仍不可拖。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 功能：tab 可在同 pane 内拖拽调换顺序

**性质**：主区交互增强（TabBar 内 tab 重排，复用既有拖拽机制）。

**动机**：用户要求 tab 的顺序可拖拽调换（同一条 TabBar 内调整先后）。

**改动点**：

- `paneStore.dropOnTab(targetPaneId, targetTabId)`：新增同 leaf 内重排——读取模块变量 `dragPayload`（拖拽源），仅当 `fromPaneId === targetPaneId` 时，从 `leaf.tabs` 取出源 tab 插入到目标 tab 之前/位置（splice 重排后整体赋值触发响应式），其余情况忽略（跨 pane 移动仍由 pane 显示区 drop 负责）。
- `PaneView.vue`：`.t-tab` 增加 `@dragover.prevent="onTabDragOver(t)"`、`@dragleave="clearDropTarget"`、`@drop.stop="onTabDrop(t)"`；新增 `dropTargetTabId` 状态与 `onTabDragOver/onTabDrop/clearDropTarget`，拖拽悬停目标 tab 高亮（`.t-tab.is-drop-target` 蓝色描边），`dragend` 一并清除高亮。tab 上的 `dragover` 仅 `preventDefault`（允许 drop），不复用 `dragOverPane`，避免误显分屏指示。

**约束与权衡**：重排只在同一 leaf（同一条 TabBar）生效；跨 pane 移动 tab 仍是拖到目标 pane 显示区中心（既有行为）。重排不改变 tab 的激活态与所属主机/会话，段2/段3 不受影响。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 功能：双击 tab 标题为该主机再开一个新会话

**性质**：主区交互增强（pane tab → 复用开终端逻辑，与段1「打开主机」同语义）。

**动机**：用户要求双击主区 tab 的「标题」即可为该 tab 所属主机再开一个会话（新 tab），免去回到段1 双击主机；改名入口是「两次有间隔单击」，与双击不冲突。

**改动点**：

- `PaneView.vue`：标题 `<span class="t-title">` 增加 `@dblclick="onTabTitleDblClick(t)"`；新增 `onTabTitleDblClick`（取 `t.hostId` → `session.allHosts` 反查 Host → `store.openTerminalForHost(host)` 开新 tab，沿用 `hostSeq` 编号与「再开一个终端」语义）；新建后若 `activePaneId` 存在则 `activateTab` 自动激活并联动段2/段3 高亮。无 `hostId` 或查不到主机则忽略。

**约束与权衡**：复用 `openTerminalForHost`（与段1 双击/右键「打开」完全一致），故本地 shell 主机（PowerShell/CMD）双击标题即多开带编号 tab、段3 动态聚合；SSH 占位主机复用时亦开新 tab，但其段3 列表依赖静态 `sessions`（本函数不额外登记会话条目，属既有架构取舍，用户当前场景为本地环境）。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 功能：点选主区 tab 自动联动段2/段3 高亮

**性质**：交互联动（主区 pane ↔ 会话树面板）。

**动机**：用户要求点击主区某个 tab 时，左栏「已连接主机」（段2，selectedHostId）与「会话」（段3，selectedSessionId）应自动跟随高亮到该 tab 对应的主机与会话，形成双向一致。

**改动点**：

- `paneStore.activateTab`：激活 tab 后，调用 `useSessionStore()` 同步 `selectedHostId` / `selectedSessionId`。hostId 取 `tab.hostId`（本地 shell tab 直接有）；SSH 占位 tab 无 `hostId` 时，从 `sessionStore.sessions` 按 `tab.sessionId` 反查 hostId；查不到则置 null。
- `sessionStore.selectSession`：补全 `selectedHostId` 设置（原先只设 `selectedSessionId`），与文件头注释一致——按 sessionId 在 `sessions` 中反查 hostId 后写入；查不到则保持原值不覆盖。

**约束与权衡**：paneStore 与 sessionStore 互为导入（已存在），Pinia store 在 action 内 `useXStore()` 惰性取用，循环依赖安全；本地 shell tab 的会话 id 即 tab id，由段2 选中驱动段3 动态聚合（见前条目），与本次 tab→段2/段3 高亮互不冲突。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 功能：会话支持改名，段3 列表与主区 tab 双向联动

**性质**：前端交互增强（会话树 ↔ 主区 pane 共享标题字段）。

**动机**：用户要求会话可改名，且改名入口两处都有——左侧「会话」列表（段3）与主区 tab 标签，任一处改完另一处即时同步。序号前缀（如 `1. PowerShell`）为默认行为，改名后覆盖默认名。改名触发遵循 Windows 资源管理器习惯：对**同一项两次有间隔的单击**才进入改名——间隔太短（< 500ms，等同双击）不改名，间隔太长（> 2000ms，视为两次独立选中）也不改名，仅落在区间 [500ms, 2000ms] 才改名。

**改动点**：

- `paneStore`：新增 `renameTab(tabId, name)`，遍历整棵树定位 tab 并改 `TermTab.title`（唯一数据源）。
- `sessionStore`：新增 `renameSession(id, name)`——shell 会话优先改主区 tab 标题（段3 动态读取它），静态 SSH 会话无 tab 则改静态会话列表；空名忽略。
- `SessionPanel`：段3 会话项单击首先选中（`selectSession`），再次单击同一已选中项进入内联 `input` 编辑（`onSessionClick`），回车/失焦提交、`Esc` 取消，调用 `renameSession`；编辑态自动全选文字，`v-focus` 改为 `focus()+select()`。
- `PaneView`：主区 tab 标签单击首先激活（`activateTab`），再次单击同一已激活 tab 进入内联 `input` 编辑（`onTabClick`，编辑时 `draggable` 置否避免误拖），回车/失焦提交、`Esc` 取消，调用 `renameTab`；编辑态同样自动全选。
- 改名校验：`renameSession`/`renameTab` 对空名（trim 后为空）忽略不写入，即清空提交自动回退到修改前的名字（不做强制提示，更顺手）。
- 两处输入框样式分别补在 `side-panel-shared.css`（`.sp-rename-input`）与 `PaneView` scoped 样式（`.t-rename`）。

**约束与权衡**：段3 对 shell 主机本就动态汇总主区 tab，故改名 `TermTab.title` 自然同时反映到段3 与主区 tab，无需额外同步逻辑；静态 SSH 会话（Phase 4 前无 tab）改名走静态列表。改名不重置序号——`hostSeq` 计数不变，仅显示文案变化。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 修复：段1双击开终端须联动段2/段3（本地 shell 进已连接列表 + 会话带编号）

**性质**：交互行为纠正（前端），会话树 ↔ 主区 pane。

**动机**：用户纠正——段1「主机分组」里双击「本地环境」开新 tab 时：① 若是首次打开，应把该主机加入段2「已连接主机」；② 同时在段3「会话」增加一条带编号项；③ 段2 选中某主机时，段3 列出该主机所有已开会话供点击切换。上一条「双击不联动」理解有误，本条补正。

**改动点**：

- `sessionStore`：新增 `connectedHostList`（段2 展示用）= 已连接非 shell 主机（始终在列）∪ 主区有 ≥1 个 tab 的本地 shell 主机（首次打开后自动出现）；保留原 `connectedHosts`（剔除 shell）给群发等 SSH 语义使用。
- `SessionPanel`：段2 的 `v-for` 与空态改读 `session.connectedHostList`。
- `GroupTree.openHost`（双击/右键「打开」）：开 tab 后调用 `session.selectHost(h.id)` + `session.selectSession(id)`，使主机进入段2 选中态、段3 立即列出其带编号会话并高亮新项。
- `GroupTree.onHostClick`（段1 单击）：仍不调用 `selectHost`（仅双击触发联动，避免单击误切换）。

**约束与权衡**：shell 主机按「主区是否有其 tab」推导是否出现在段2——关闭其全部 tab 后自动移出（符合「未连接」直觉）；段3 对 shell 主机动态汇总其全部 tab，开多个 tab 即多条带编号会话（`PowerShell #1`/`#2`…），点击切换。SSH 占位主机段3 沿用静态会话，真实连接待 Phase 4 统一改动态。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 修复：主机分组双击仅开新 tab（不联动）+ 新开终端按主机编号

**性质**：交互行为纠正（前端），会话树 ↔ 主区 pane。

**动机**：用户纠正上一条实现——(1) 第一段「主机分组」列表双击应只开新 tab，**不做会话面板联动切换**（不抢占选中态、不自动聚焦/切换）；会话切换只由第二段「已连接主机」选中后在第三段会话里点击触发。(2) 新开终端都叫同名（如 PowerShell）无法区分，需带编号。

**改动点**：

- `paneStore.openTerminalForHost`：新增 `hostSeq: Map<hostId, number>`，同主机内按自增序号给 tab 标题编号（`1. PowerShell` / `2. PowerShell`…），关闭后计数继续递增以便区分；函数不再写入任何会话面板选中态。
- `GroupTree.openHost`（双击/右键「打开」）：仅调用 `pane.openTerminalForHost(h)` 开新 tab，去掉原先的 `session.selectSession(id)` 联动切换。
- `GroupTree.onHostClick`（第一段「主机分组」单击）：**改为不再调用 `selectHost`**，即第一段单击/双击/右键都不触发会话面板切换；`onHostContextMenu` 同样去掉 `selectHost`。会话切换仅由第二段「已连接主机」单击 `selectHost` 触发。

**约束与权衡**：第三段「会话」的会话切换逻辑（点击切换已开终端）保持不变，仅由第二段「已连接主机」列表选中后驱动，与用户预期一致；本地 shell 主机（host.shell 存在）的已开终端 tab 在主区多 tab 中可见、且当其主机在第二段被选中时于第三段动态汇总（带编号），满足「会话里显示多个 cmd」。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-08 功能：主机可开多个终端 + 会话列表动态汇总

**性质**：前端交互增强（会话树 ↔ 主区 pane 联动），联动 sessionStore 与 paneStore。

**动机**：用户要求本地环境/已连接主机都能像 SSH 一样「开多个终端」——双击 cmd 应每次都开一个新 tab（而非聚焦已有），且第三段「会话」列表应动态反映该主机已开的终端（一个主机可显示多个 cmd）。此前 `openSessionTab` 按 sessionId 去重，重复双击同一 shell 只是聚焦旧 tab，开不出多个；shell 也仅靠 sessionId 前缀 `local-<kind>` 推导，未显式传递。

**改动点**：

- `paneStore`：`TermTab` 增加 `hostId?` / `shell?`；新增 `openTerminalForHost(host)`——永远新建全局唯一 sessionId 的独立 tab（不复用），并记录 hostId + shell；`openSessionTab` 维持「选中即切换、去重」语义，供会话列表点击复用。
- `TerminalCanvas`：新增 `shell?` prop，调 `create_session` 时显式透传 `shell`（替代原先恒为 `null`），后端据此启动正确 shell；`PaneView` 向 `TerminalCanvas` 传 `:shell="t.shell"`。
- `GroupTree`：`openHost`（双击/右键「打开」）改为 `pane.openTerminalForHost(h)` + `session.selectSession(id)`；单击仍只 `selectHost`（不误开窗口）。
- `sessionStore`：`selectedHostSessions` 改为动态——本地 shell 主机（host.shell 存在）按 hostId 从 pane 树汇总已开终端 tab；占位 SSH 主机沿用静态会话（Phase 4 接真实连接后统一改为动态）。`selectedSession` 从动态列表解析，点击会话即切换对应 tab。

**约束与权衡**：本次仅前端，未改 Rust（`create_session` 的 `shell` 参数此前已实现）。占位 SSH 主机双击暂以默认 shell 开终端（真实 SSH 待 Phase 4）；本地 shell 主机为本次动态汇总的主路径。

**验证**：`npm run build` 通过（vue-tsc 零 error）。

## 2026-10-06 功能：Windows 本地 shell 检测 + 「本地环境」子分组

**性质**：Phase 3 增强（后端命令 + 前端会话树），联动 Rust 与前端。

**动机**：用户要求 Windows 下会话管理支持 PowerShell / CMD / Git Bash / WSL，检测环境中真实存在的才提供，并在主机分组下新增「本地环境」子分组。

**后端改动（`src/session/local.rs` + `mod.rs` + `main.rs`）**：

- 新增 `ShellKind` 枚举（Powershell / Pwsh / Cmd / GitBash / Wsl / UnixShell）与 `parse`、平台 `default`（Win→PowerShell，类 Unix→$SHELL）。
- 新增 Tauri 命令 `detect_local_shells`：按平台候选清单逐个探测可用性——Windows 走 `cmd /c where` + 已知安装路径（Git Bash `C:\Program Files\Git\bin\bash.exe`、PowerShell 7 `C:\Program Files\PowerShell\7\pwsh.exe`、`wsl.exe` 等）；类 Unix 走 `sh -c command -v`。只回传 `available:true` 的。
- `shell_command(shell)` 按种类选可执行与启动参数（Git Bash 用 `bash.exe --login -i`；WSL 用 `wsl.exe`；其余 Windows 默认带 `-NoLogo`）。
- `create_session` 增加 `shell: Option<String>` 参数，shell 种类推导优先级：**显式参数 > session_id 前缀 `local-<kind>` > 平台默认**。这样 `TerminalCanvas` 只需传 sessionId（`local-powershell` 等）即可让后端重启对应 shell，无需改动 tab 模型。

**前端改动（`sessionStore.ts` / `GroupTree.vue` / `TerminalCanvas.vue` / `App.vue`）**：

- `Host` 增加 `shell?: string`；`connectedHosts`（已连接主机段）排除本地 shell 主机（避免进 SSH 会话/群发目标死路）。
- 新增 `initLocalShells`：调用 `detect_local_shells`，仅把环境中存在的 shell 作为主机归入「本地环境」分组（`id=local-<kind>`、`shell=<kind>`、`connected:true`）。`App.vue` `onMounted` 触发，Tauri 未就绪时静默跳过。
- `GroupTree` 点击本地 shell 主机：`pane.openSessionTab({ id: 'local-<kind>', name })` 直接开本地终端；本地 shell 主机 `draggable=false`（不可拖入其它分组）。
- `TerminalCanvas` 调 `create_session` 显式传 `shell: null`（由后端按 sessionId 前缀推导）。

**验证**：`cargo check` 通过；`npm run build` 通过（69 modules）。启动后「会话管理 → 本地环境」列出本机可用 shell，点击即开对应终端；不存在的（如未装 Git Bash）不出现。

## 2026-10-06 修复：Phase 3 终端卡死不响应（快照只在首帧/resize 推送）

**性质**：Phase 3 严重 bug 修复（后端逻辑），Rust 侧。

**动机**：用户反馈启动后「bash 窗口很久都不响应」。复现日志（`run_out2.txt`）显示会话首屏 banner 正常到达，但之后约 60 秒无任何快照推送，敲键回显/命令输出均不渲染，终端表现为完全冻结；用户强制关闭窗口后进程以 `0xffffffff` 退出。

**根因**：`src/session/local.rs` 的 `term_task` 用 `dirty` 标志控制是否 `build_snapshot` 并 `emit`。`dirty` 初始为 `true`（推首帧），但**只有 resize 分支会把它重新置 `true`**；PTY 读循环把输出 `push` 进队列后，`term_task` 每个 tick `drain` 并 `feed_bytes` 更新了 Term，却从不置 `dirty`，于是快照永不重推——前端永远停在首帧。键盘输入其实已送达 PTY（链路正常），只是 shell 回显/命令输出不被渲染，观感等同「卡死不响应」。

**改动**：`term_task` 的 tick 分支先 `drain` 取出整批输出，若非空（`has_output`）即 `dirty = true`，再逐包 `feed_bytes`；resize 分支保持原逻辑。这样只要有新输出就重推快照（仍沿用 16ms 批量攒包，无每字符推送）。

**验证**：`cargo check` 通过（Finished dev profile）；`npm run build` 通过（69 modules）。重启 `cargo run` 后：首屏 banner → 敲 `dir`/`ls` 出输出 → Ctrl+C 中断均实时渲染，终端恢复响应（原 60s 冻结与崩溃应为冻结 UI 被强关所致，根因解除后应不再出现）。

## 2026-10-06 调整：主机项光标改回系统默认箭头

**性质**：视觉微调（光标样式），纯前端。

**动机**：用户再次确认不必为可拖拽主机项设置抓取（grab）光标，普通箭头指针即可（历史已移除 grab/grabbing）。

**改动**：`GroupTree.vue` 的 `.sp-item` 由 `cursor: pointer`（手型）改为 `cursor: default`（系统箭头）；拖拽过程中浏览器原生拖拽光标属 HTML5 行为不受影响。

**验证**：`npm run build` 通过。

## 2026-10-06 Phase 3：本地 PTY 终端 + alacritty Term + Canvas 2D 真实字符渲染

**性质**：Phase 3 迭代（首个终端业务后端，新增依赖 alacritty_terminal 0.24 / portable-pty 0.8 / tokio time+sync+macros）。

**动机**：落实 PROMPT_TEMPLATE 阶段表 Phase 3——每个终端 tab 接一个真实本地 PTY，Rust 侧 VT 解析 + grid 快照批量推送，前端 Canvas 2D 真实字符渲染，验收「敲命令出输出、Ctrl+C/D 生效」。

**改动**：

1. `src/terminal/keys.rs`（新增）：key_event_to_bytes 纯函数——Ctrl+字母/散点控制字符、方向键/编辑键 CSI 序列（含 1;mod 修饰编码）、F1-F12（SS3/CSI）、Alt 前缀 ESC 组合、UTF-8 可打印字符；附 8 个单测（cargo test 全过）。
2. `src/terminal/mod.rs`（新增）：TermState 封装（Term<VoidListener></voidlistener> + vte Processor + 自定义 GridSize 实现 Dimensions，scrolling_history=0 留 Phase 8）；build_snapshot 按连续同色 cell 游程编码生成可见区快照（颜色 id 约定：0/1=默认 fg/bg、2..257=调色板、≥0xFF000000=真彩 RGB；flags bit0 bold/bit1 italic/bit2 dim），宽字符 spacer 跳过由前端按字符 advance 渲染。
3. `src/channel.rs`（新增）：PTY 输出→Term 用有界丢旧队列 DropOldQueue（容量 256；std mpsc 的 SyncSender 无 receiver 访问权做不到丢旧，故以 Mutex+VecDeque 实现 push 满丢旧/drain mem::take 零分配排空）；前端输入→PTY stdin 走 tokio mpsc(256) try_send 丢新。
4. `src/session/local.rs`（新增）：spawn_local_session 每会话恰好 2 个后台任务——spawn_blocking PTY 读循环（栈上 4KB 缓冲，EOF 断连）+ tokio Term task（16ms tick 排空队列→parser.advance 攒包→快照 emit `session.output`；select 即时消费键盘输入写 writer / resize 改 grid）。
5. `src/session/mod.rs`（新增）：SessionHandle（input_tx/resize_tx/master/child）+ SessionRegistry（Mutex<HashMap></hashmap>，闭包式短锁访问，command 全同步无跨 await 持锁）；5 个 command：create_session（幂等，存在即 resize）/handle_input/write_session（4KB 上限，IME/群发预留）/resize_session/close_session（先 kill 后 remove）。
6. `src/main.rs`：装配三模块 + 注册 commands（业务不进 main）。
7. `frontend/src/components/TerminalCanvas.vue`（新增）：纯渲染组件——订阅 session.output 过滤 sessionId，快照存普通变量（禁入 reactive）；rAF 脏检查（无新快照直接 return）；游程绘制（纯 ASCII 整串 fillText 合并调用、混排逐字符网格 advance、bold 0-7 色提升亮色、dim 降透明度、block 光标）；DPR 适配 + imageSmoothingEnabled=false + contain:paint；keydown 保留组合（F5/F11/F12/Ctrl+Shift+I/J/C/R）放行、其余 preventDefault 后 invoke handle_input；compositionend→write_session；ResizeObserver→行列变化才 debounce 80ms resize；挂载即 create_session（幂等），v-show 保持后台 tab 会话持续输出。
8. `components/PaneView.vue`：灰框占位替换为 TerminalCanvas（每 tab 一个，v-show 显隐）；× 关闭按钮 → closeTabAndSession（显式 close_session；组件卸载不关会话——拖拽分屏也会销毁重建组件）。
9. `stores/paneStore.ts`：TermTab.sessionId 改必填（每 tab 对应真实后端会话）。
10. `components/PaneView.vue`（验收修复）：.pane-body 补 `display:flex`——非 flex 容器中 .term-body 的 `flex:1` 失效，高度塌陷溢出 63px 被 overflow:hidden 裁剪（浏览器 getBoundingClientRect 实测 307px > 244px）。
11. `src/session/local.rs`（验收修复）：spawn 后立即做一次「rows-1 → rows」真实尺寸变化强制 conhost 刷新输出泵——ConPTY 偶发输出冻结（子进程存活但输出停在初始 16 字节序列，外部 resize 后才恢复）；另 pty_read_loop 前 3 包打点。
12. `src/session/mod.rs`（验收修复）：create_session 全路径诊断日志（spawning/ready/spawn failed），PTY 首屏黑屏时看日志即知断在哪一环。
13. `src/session/local.rs` + `components/TerminalCanvas.vue`（黑屏根因修复）：Tauri v2 事件名不允许 `.`，`session.output` 使前端 listen reject 并中断 onMounted（rAF 循环永不启动），而 invoke 与后端 emit 均正常，形成「后端日志全通、前端纯黑」的割裂现象。事件名改为 `session-output`；listen 补 try/catch，注册失败不再中断挂载。诊断手段：debug_status command 把前端状态写回窗口标题定位（已随修复移除）。

**约束与权衡**：PTY 输出丢旧用 DropOldQueue 而非 std mpsc（SendError 取回数据方案不如 VecDeque 直观，语义等价且免 channel 反向依赖）；create_session 幂等分支直接走 resize（tab 拖拽分屏重建 canvas 不丢会话）；resize_session 与 Term grid resize 分离（master.resize 同步直调 + resize_tx 通知 Term task），丢中间帧无影响。

**验证**：`cargo check` / `cargo clippy -- -D warnings` 零 warning；`cargo test` 8/8 通过（按键映射）；`npm run build` 通过（69 modules）。手动验收步骤：`cargo tauri dev` → 左栏选会话开 tab → PowerShell banner 出现 → 敲 dir/ls 出输出 → Ctrl+C 中断 / Ctrl+D 或 exit 关 shell → 拖分割条行列自适应 → 右键拆分后两 pane 独立会话。

## 2026-10-06 Phase 2：主区 Pane 容器 + Tab Bar + Canvas 灰框占位 + 多 pane 分屏 + tokio runtime 装配

**性质**：Phase 2 迭代（纯前端布局层 + Rust 装配，无业务后端、无 Tauri command/event）。

**动机**：落实 PROMPT_TEMPLATE 阶段表 Phase 2——把主区从 Phase 1 占位升级为 VSCode 式 pane/tab 工作区，并预置 Phase 3 起所有异步任务依赖的 tokio runtime，为接 PTY 留好装配位。

**改动**：

1. `stores/paneStore.ts`（新增）：pane 二叉树模型（PaneLeaf=容器+tabs / PaneSplit=方向+ratio+双子）；actions 覆盖 openSessionTab（会话选中联动，已有 tab 激活不重复开）、activatePane/activateTab、closeTab（空 leaf 自动收缩树）、splitTab（右键拆分）、setSplitRatio（分割条拖拽）、tab 拖拽分屏（beginTabDrag/dragOverPane/dropOnPane：中心=移动 tab，四边 25% 区域=边缘分屏）。树形变化用不可变重建（节点数小，成本可忽略），单 leaf 内 tab 增删用就地 mutate；dropHint 为跨 pane 实例的单一放置指示状态。
2. `components/PaneView.vue`（新增）：递归渲染 pane 树——split 分支输出双子树 + 可拖拽分割条（pointer capture，按方向换算占比，clamp 0.15~0.85）；leaf 分支输出 TabBar（点击激活 / × 关闭 / HTML5 拖拽 / 右键「向右拆分/向下拆分」菜单）+ Canvas 2D 灰框占位（contain: paint，居中提示文案，Phase 3 替换真实绘制）+ 放置指示遮罩。右键菜单 Teleport 到 body，全局关闭监听随实例卸载清理。
3. `components/MainArea.vue`：占位分支替换为 pane 工作区（优先级保持 设置页 > 群发分块 > pane）；watch 会话选中 → `paneStore.openSessionTab`（immediate，启动即开 s1 的 tab）；树空显示空态占位。
4. `src/main.rs` + `Cargo.toml`：新增 tokio（rt-multi-thread）依赖，`Arc<Runtime>` 经 `.manage()` 注入 Tauri State，本阶段无消费者（Phase 3 command 经 `tauri::State<Arc<Runtime>>` 取用）。

**约束与权衡**：insertSplit 保持非空签名（调用方以局部变量收窄根节点，避免 `PaneNode | null` 在递归处污染 children 元组类型）；tab 拖拽依赖 tauri.conf.json `dragDropEnabled: false`（勿回退）；群发视图/设置页打开时 pane 区域被覆盖属预期。

**验证**：`npm run build` 通过（vue-tsc + vite，66 modules）；`cargo check` / `cargo clippy -- -D warnings` 零 warning。

## 2026-10-06 规划：Phase 6 SSH 密钥面板功能集定稿（密钥列表 + 凭据对库上下两块）

**性质**：预开发规划（仅 PROMPT_TEMPLATE，无代码改动）。

**动机**：讨论 SSH 密钥面板是否需要会话式分组折叠——结论是不需要（密钥数量级小，业界均为平铺，信息密度优先）；用户进一步提出参照 WindTerm OneKey，把面板分为上（密钥）/下（凭据对）两块。

**定稿内容**（写入 Phase 6 行与验收标准）：

1. 密钥列表（上块）：生成 ed25519/RSA / 导入 / 删除（提示绑定主机数）/ 行内算法徽标 + 指纹 + 绑定计数 / ⬆ 一键推送公钥到 authorized_keys。
2. 凭据对库（下块）：用户名+密码 独立成库（OneKey 模式），新建主机时选用、连接时未配置认证自动提示选择；落盘加密存储。
3. 新建主机弹窗认证方式改为「凭据对 / 密钥」引用，替换 Phase 1 占位的明文密码字段。
4. 验收标准：生成密钥→推送→密钥登录成功；新建凭据对→主机引用→连接自动填充。

## 2026-10-06 新增：快速命令快捷键（录制/展示/全局触发）+ 命令二次编辑

**性质**：新功能 UI（Phase 1 占位数据）。

**动机**：用户要求新建命令时可设置快捷键、已有命令可二次编辑、列表中在名称前显示快捷键方便直用。

**改动**：

1. `quickCommandStore.ts`：`QuickCommand` 增加 `shortcut` 字段；导出 `normalizeShortcutEvent`（修饰键顺序固定 Ctrl+Alt+Shift+Meta，录制与全局匹配共用同一规则）；`ensureGroup` 抽出供新建/编辑共用；新增 `updateCommand`（编辑）；新增 `bindShortcutTrigger`（全局 keydown 匹配 → 占位发送 + 广播 `quick-command-triggered` 事件；输入框聚焦时不拦截；TODO Phase 9 收编统一快捷键管理并处理与标题栏快捷键冲突）。
2. `QuickCommandsPanel.vue`：命令行名称前显示快捷键徽标（等宽字体蓝描边）；hover 操作加「编辑」（铅笔），弹窗改为新建/编辑二合一（标题/按钮文案随 editingId 切换）；快捷键录制输入（点击聚焦后按组合键即录制，Esc 清除，× 清空按钮）；监听全局触发事件显示提示。
3. `App.vue`：挂载时调用 `bindShortcutTrigger()` 一次（面板开合不影响快捷键生效）。
4. 种子数据：「实时进程 top」预置 Ctrl+Alt+T 演示。

**验证**：`npm run build` 通过（vue-tsc + vite build，61 modules；修复工具栏新建按钮将 PointerEvent 传入可选参的类型错误）。

## 2026-10-06 新增：快速命令面板分组管理（分组/折叠/新建/删除）+ 侧栏样式抽取共享

**性质**：新功能 UI（Phase 1 占位数据）+ 重构。

**动机**：用户要求快速命令面板像会话面板一样支持新建、分组、折叠。

**改动**：

1. 重构：抽取 `side-panel-shared.css`（分区头/折叠箭头/条目/工具按钮/弹窗/分组下拉），SessionPanel 与 QuickCommandsPanel 通过 `<style scoped src>` 共享，SessionPanel 样式块瘦身约 200 行（视觉零变化）。
2. 新增 `quickCommandStore.ts`：单级分组 + 折叠 + 命令 CRUD；新建命令时分组可填可选（填新名自动建组、名称缺省取命令首词）；删除分组时组内命令上移到未分组（不丢数据）；▶ 发送为 Phase 4 占位（TODO 标注写入活动 pane PTY）。
3. 新增 `QuickCommandsPanel.vue`：分组行（点击折叠 + 计数 + hover 删除）、命令行（名称 + 等宽字体命令预览 + hover 发送/删除，depth 缩进）、折叠所有与分组折叠联动、新建命令/分组弹窗复用共享样式；展示行在 computed 中扁平化（分组行 + 命令行单循环渲染，避免模板重复）。
4. `SidePanel.vue`：quick-commands 面板接 QuickCommandsPanel，占位 fallback 清理。
5. PROMPT_TEMPLATE Phase 4 任务行与验收标准同步（快速命令分组管理 + ▶ 发送）。

**验证**：`npm run build` 通过（vue-tsc + vite build，61 modules）。

## 2026-10-06 新增：命令群发主区自动分块视图（不复用会话 pane）

**性质**：新功能 UI（Phase 1 占位数据）。

**动机**：群发后各主机执行结果不同，需要并排直接对比。用户要求勾选目标后主区自动分块（2→左右、3→左中右、4→田字），不复用现有会话 pane。

**改动**：

1. `sessionStore.ts`：新增 `broadcastTargetHosts`（目标主机列表计算属性，主区按此渲染）、`lastBroadcast`（最近群发命令）；`broadcastCommand` 群发时回填 `lastBroadcast`，TODO 标注 Phase 4 改为订阅各主机输出事件回填。
2. `MainArea.vue`：新增群发分块视图（优先级：设置页 > 群发视图 > 会话占位）——CSS Grid 布局，`≤3 台单行铺开（2→左右、3→左中右），≥4 台按 ceil(√n) 列折行（4→田字）`；每块 = 主机头部（绿点 + 名称 + 「群发目标」徽标）+ 独立滚动输出区，未群发显示「等待群发命令…」，群发后回显 `$ 命令` + 占位说明；勾选变动实时增减分块，全部取消自动退出视图。
3. `SessionPanel.vue`：群发提示文案改为「结果见主区分块（Phase 4 接实时输出）」。
4. PROMPT_TEMPLATE Phase 4 任务行与验收标准同步（分块网格 + 折行规则）。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：命令群发分区改为勾选目标后才出现

**性质**：交互调整，纯前端。

**动机**：用户反馈群发分区应按需出现——未勾选任何目标时不显示，避免常驻占位。

**改动**（SessionPanel.vue）：第四段「命令群发」加 `v-if="session.broadcastTargetCount > 0"`，勾选≥1 台已连接主机才渲染，全部取消勾选自动消失；标题计数简化为恒显「已选 N 台」（不再有「未选目标」分支）。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 新增：会话管理面板「命令群发」（UI 布局，Phase 4 接真实执行）

**性质**：新功能 UI（Phase 1 占位数据）。

**动机**：用户需要同时向多个窗口会话执行相同命令。经讨论定名「命令群发」，位置集成在会话管理面板（不新增活动栏 icon），真实执行依赖 PTY 故写入 PROMPT_TEMPLATE Phase 4 任务行。

**改动**：

1. `sessionStore.ts`：新增 `broadcastTargetIds`（目标主机 Set，整体替换赋值保证响应式）、`toggleBroadcastTarget`、`broadcastTargetCount`（勾选中且仍已连接的主机数，掉线自动剔除）、`broadcastCommand`（Phase 1 占位，返回送达数，TODO 标注 Phase 4 invoke broadcast_command）。
2. `SessionPanel.vue`：第二段「已连接主机」每行新增群发勾选框（独立于行选中，@click.stop）；面板底部新增吸底「命令群发」分区——标题行右侧显示目标计数、输入框（回车群发）+ ▶ 发送按钮，未选目标时禁用；群发后绿色提示 2.5s（计时器随组件卸载清理）；该分区纳入「折叠所有」联动。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：「文件」菜单改名「会话(S)」并接访问键

**性质**：文案 + 交互调整，纯前端。

**动机**：用户要求「文件」菜单改名为「会话(S)」——终端软件以会话为中心，「文件」不符合产品语义。

**改动**（TitleBar.vue）：菜单名改为「会话(S)」（菜单内「新建连接…」条目沿用）；`onMenuKeydown` 增加 Alt+S 访问键弹出/收起该菜单，与标注的 (S) 名实相符。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 修复：标题栏下拉菜单被侧栏遮挡

**性质**：Bug 修复，纯前端。

**动机**：用户反馈左侧栏显示时，标题栏下拉菜单跑到侧栏背面看不到。

**根因**：`.titlebar` 的 `backdrop-filter` 形成独立层叠上下文，内部下拉菜单的 `z-index: 10000` 被困在该上下文中；侧栏在 DOM 中靠后且同样有 `backdrop-filter`，整层绘制在标题栏之上。

**改动**（TitleBar.vue）：`.titlebar` 增加 `position: relative; z-index: 100`，整体提升标题栏层叠层级，下拉菜单随上下文浮于侧栏之上。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：标题栏布局开关按钮胶囊化并放大

**性质**：样式调整，纯前端。

**动机**：用户要求右侧布局开关按钮（≡◧◨）加大，且 hover 效果参照左侧菜单的胶囊化样式。

**改动**（TitleBar.vue）：`.tb-layout-btn` 与 `.tb-win-btn` 拆分——布局开关改为 32px 胶囊（border-radius 6px、字号 16→18px、宽 42px）；窗口控制按钮保持 Windows 惯例的通高热区不变；两者共用 hover 背景色不变。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：菜单胶囊化选中态 + 下拉菜单快捷键

**性质**：样式 + 交互增强，纯前端。

**动机**：用户反馈菜单（文件/编辑/视图/帮助）hover/选中态上下贴边太满，希望圆角括住文字即可；并要求下拉菜单项增加快捷键提示。

**改动**（TitleBar.vue）：

1. `.tb-menu-btn` 从 44px 通高改为 30px 胶囊（border-radius 6px + 垂直居中留白），hover/active 括住文字不再贴边。
2. `MenuItem` 新增 `shortcut` 字段，下拉项右侧置灰右对齐显示快捷键提示；新增全局 keydown（Phase 9 快捷键体系前的最小实现）：Ctrl+B 主侧栏 / Ctrl+Alt+B 辅助侧栏 / Ctrl+Shift+B 活动栏 / Ctrl+, 首选项（先匹配 Alt/Shift 组合避免 Ctrl+B 截胡）。
3. 「首选项」从 Phase 7 占位改为真实动作——打开主区设置页。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：撤销标题文字，加大菜单字体与右侧按钮

**性质**：视觉调整，纯前端。

**动机**：用户澄清「MyTerm」应用名称文字是此前刻意移除的（设计意图：仅 logo + 菜单，不放标题文字），上一轮补标题文字属于误判；真实诉求是菜单字体和右侧布局/窗口按钮大小要与 44px 栏高匹配。

**改动**（TitleBar.vue）：移除 `.tb-title`（模板与样式，意图复用：标题栏不放应用名文字）；菜单按钮字号维持 14px；右侧布局按钮（≡◧◨）与窗口按钮（—▢✕）字号 13px → 16px、宽度 38px → 46px。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 修复：标题栏补应用名称文字并加大字号

**性质**：视觉补全，纯前端。

**动机**：用户反馈标题栏变高后标题字体没变大。排查发现标题栏此前只渲染 logo + 菜单，应用名称文字一直缺失；菜单字号 12→13px 变化过小不明显。

**改动**（TitleBar.vue）：logo 右侧新增 `<span class="tb-title">MyTerm</span>`（16px 加粗，与组件注释「logo + 标题 + 菜单栏」的设计对齐）；菜单按钮字号 13px → 14px。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：标题栏加高 35px → 44px，更舒展

**性质**：视觉调整，纯前端。

**动机**：用户反馈标题栏太窄、观感憋屈小气。

**改动**（TitleBar.vue，仅样式）：`.titlebar` 与菜单/布局/窗口按钮高度 35px → 44px；字号 12px → 13px；logo 18px → 22px；按钮 padding、分隔符与间距同步放大；下拉菜单 `top` 对齐 44px。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：设置图标固定到活动栏最底部（VSCode 风格）

**性质**：视觉顺序调整，纯前端。

**动机**：用户要求设置（dock）图标放到活动栏最下面，与 VSCode 齿轮位于底部一致。

**改动**：`panelStore.ts` 的 `INITIAL_PANELS` 数组中 `settings` 移至末位（数组顺序即 Activity Bar 图标渲染顺序），注释补充「settings 固定最底部」约定。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 同步：PROMPT_TEMPLATE.md 对齐连接状态移除与设置主区页面

**性质**：文档同步（总纲与代码现实对齐）。

**动机**：连接状态面板移除后总纲未更新；且设置改为主区独立页面后总纲的 Panel 接口描述也已过时。

**改动**（PROMPT_TEMPLATE.md）：

1. 布局图 Activity Bar 列移除 🔌 图标（保留行位置避免破坏对齐），「8 个 icon」→「7 个 icon」。
2. 面板数据结构：Panel 接口改为 7 个面板并补充 `openIn` 字段说明（settings 为 page 型）；全局状态补 `mainPage`；显示逻辑与动作描述对齐 store 现实现（selectPanel page 分支、dockPanel 命名、page 型不可 dock）。
3. Phase 6 任务行：移除「连接状态面板」及验收标准中的「SSH 延迟/带宽」（其载体面板已删）。

**验证**：文档改动，无代码影响。

## 2026-10-06 移除：删除「连接状态」面板（信息冗余）

**性质**：面板精简，纯前端。

**动机**：用户反馈连接状态面板没啥用——主机的连接状态在「会话管理」列表（绿/灰点）和「已连接主机」分段中已完整展示，独立面板信息重复。

**改动**：面板从 8 个精简为 7 个。删除 `panelStore.ts` 中 `connection-status` 的 PanelId 定义与 INITIAL_PANELS 条目、`icons.ts` 图标、`SidePanel.vue` 占位分支，同步修正各文件「8 个」注释为「7 个」。TypeScript 的 `Record<PanelId, ...>` 约束保证无遗漏引用。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：启动时不再默认显示资源监控

**性质**：初始状态调整，纯前端。

**动机**：用户反馈应用刚打开时右栏就显示「资源监控」，但此时还未连接任何主机，展示无意义。

**改动**：`panelStore.ts` 的 `INITIAL_PANELS` 中 `resource-monitor` 的 `active` 初始值由 `true` 改为 `false`。启动时仅左栏显示「会话管理」；需要时点活动栏图标手动打开（Phase 4 连接真实主机后可由连接事件驱动展开）。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：设置页打开期间收起两侧栏，关闭时恢复

**性质**：交互调整，纯前端。

**动机**：用户反馈设置页显示时，右栏「资源监控」等主机相关页面仍同时显示，观感冲突。设置页应独占主区视野。

**改动**：`panelStore.ts` 的 `selectPanel` page 分支增强——打开主区页面时快照两侧栏显隐（`sidebarVisibleBeforePage`，模块内普通变量无需响应式）并收起左右栏；关闭页面时按快照恢复。分割条随 `v-if` 条件自动隐藏。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 新增：设置改为主区独立页面（VSCode 风格），支持设置项说明

**性质**：功能结构调整 + 新增设置页（Phase 1 占位数据），纯前端。

**动机**：用户提出设置不应打开侧栏，应像 VSCode 一样在主区打开独立 Tab 页，空间更全，能容纳每个设置项的说明文字。

**改动**：

1. `panelStore.ts`：`Panel` 接口新增 `openIn: "sidebar" | "page"`，仅 `settings` 为 `"page"`；新增 state `mainPage`（当前打开的主区页面，Phase 2 由正式 Tab 系统替代）。`selectPanel` 对 page 型面板改为切换 `mainPage` 开合并同步图标高亮，不触碰侧栏；`activeLeftPanel/activeRightPanel` 过滤掉 page 型面板（防止 settings.active 时被侧栏渲染）；`dockPanel` 对 page 型早退（设置不可拖拽 dock）。导出 `mainPage`。
2. 新建 `SettingsPage.vue`：标题行（设置 + × 关闭）+ 分组设置列表（外观/终端/连接），每项含名称、控件、一行灰色说明；值存组件内 reactive（Phase 7 接真实配置）；Esc 键与再次点击活动栏图标也可关闭。
3. `MainArea.vue`：`mainPage === 'settings'` 时整页渲染 `<SettingsPage />`，否则维持原会话占位。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 修复：点击侧栏面板标题栏不再收起整个侧栏

**性质**：交互修复，纯前端。

**动机**：用户反馈左右侧栏的标题栏被点击时整栏自动关闭，不符合预期。根因是面板标题区的纯点击接入了 `panelStore.selectPanel` 切换逻辑，而该逻辑对「已激活面板」的行为是收起整栏（此行为本意只属于 Activity Bar 图标）。

**改动**：`SidePanel.vue` 移除标题区 `@click="onHeaderClick"` 及该函数；标题区仅保留拖拽 dock 能力（pointerdown/move/up + didDrag 阈值判定），纯点击不触发任何行为。收起/展开侧栏唯一入口为 Activity Bar 图标点击（行为不变）。同步更新脚本头部与模板注释。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 调整：移除主机项的抓取/抓取中光标，恢复普通指针

**性质**：视觉微调（光标样式），纯前端。

**动机**：用户反馈光标样式不必更换，普通指针即可。

**改动**：`GroupTree.vue` 删除 `.sp-item[draggable="true"]` 的 `cursor: grab` 与 `:active` 的 `cursor: grabbing` 两条规则；悬停主机项恢复 `.sp-item` 原有的 `cursor: pointer`，与第二、三段列表项一致。拖动过程中操作系统/浏览器渲染的「移动」光标属原生 HTML5 拖拽行为，页面无法自定义为纯箭头，保持不变。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 修复：Tauri 窗口内拖拽主机光标变禁止、无法放置（根因在窗口配置）

**性质**：环境配置修复（非前端代码问题）。

**动机**：用户在 Tauri 窗口里真实鼠标拖拽主机到「测试环境」，移到目标分组时光标变圆圈禁止、松手未移动。此前 Playwright + Chromium（浏览器环境）验证均通过，说明前端逻辑本身正确，问题出在 Tauri 运行环境。

**根因**：`tauri.conf.json` 窗口配置未设 `dragDrop`，Tauri v2 默认 `true`（文件拖入支持）。Windows 上 Tauri 接管 WebView2 的拖放目标处理器后，页面内 HTML5 拖拽（dragover preventDefault / drop 事件）失效——dragstart 有虚影但任何位置都不允许放置。

**改动**：`tauri.conf.json` 主窗口增加 `"dragDropEnabled": false`（本项目的 Tauri v2 配置字段名为 `dragDropEnabled`/`drag-drop-enabled`，而非文档里的 `dragDrop`——填错会被 build.rs 校验直接报 unknown field），把拖放控制权交还 WebView2。代价是 Tauri 层的文件拖入事件不再触发（Phase 1 未使用；将来如需拖文件进终端，可用页面内 HTML5 drop 的 `DataTransfer.files` 实现）。

**验证**：待用户重启应用（`tauri.conf.json` 变更需重启 tauri dev，热更新不生效）后真实拖拽确认。

## 2026-10-06 修复：拖拽主机结果不对——高亮残留与拖回原分组重排

**性质**：交互修复（Phase 1 占位数据），纯前端。

**动机**：用户反馈拖拽主机到分组后结果不对。分析定位两处缺陷：①拖拽高亮 `dragOverId` 是递归组件各实例私有 `ref`，悬停嵌套子分组时父分组高亮残留（父子同时高亮），落点在子分组后 `onDrop` 只清子实例、`dragend` 只清源实例，父实例蓝色高亮拖完仍挂在错误分组上，Esc 取消同样残留；②`moveHost` 无条件「先移除再追加」，把主机拖回自己所在分组会被重排到列表末尾。

**改动**：

1. `sessionStore.ts` 新增共享拖拽悬停状态 `dragOverGroupId` 与 `setDragOverGroup(id|null)`（单一数据源，所有递归实例读写同一份，进入子分组自动覆盖父高亮）；`moveHost` 开头增加判断——主机已直属于目标分组时直接返回（保留原位，跨层移入子孙分组不受影响）；导出二者。
2. `GroupTree.vue` 移除本地 `dragOverId`，高亮判断与读写全部改走 store；`@dragend` 改为 `session.setDragOverGroup(null)`，任意实例都能清干净全局高亮。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 调整：折叠/展开所有按钮支持两种状态切换

**性质**：功能 UI 微调（Phase 1 占位数据），纯前端。

**动机**：用户指出「折叠」与「展开」应算作同一操作的两种状态。原「折叠所有」按钮改为切换按钮：未全折叠时点击收起所有（三段分区 + 树内全部分组），已全折叠时点击展开所有；图标随状态在双 chevron-up / 双 chevron-down 间切换，`title` 同步「折叠所有 / 展开所有」。

**改动**：

1. `sessionStore.ts` 新增 `expandAllGroups()`（递归展开全部分组）与 `areAllGroupsCollapsed()`（仅判断树内分组是否全折叠，三段分区的折叠态在组件内合并）；导出二者。
2. `SessionPanel.vue` 以 `computed` 合并三段本地折叠态与 `session.areAllGroupsCollapsed()` 得到 `allCollapsed`，`toggleAll` 按状态调用展开/折叠；按钮 `v-if` 切换两种图标与提示文案。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 新增：分组支持「a/b/c」路径式多级嵌套

**性质**：功能增强（Phase 1 占位数据），纯前端。

**动机**：用户希望新建分组可直接用 `abc/def/hjk` 这样的「/」分隔路径一次性定义多级嵌套分组；新建主机的分组字段也沿用同一语法，主机归入路径最深处分组。

**改动**：

1. `sessionStore.ts` 新增 `ensureGroupPath(path)`：按 `/` 切分逐级在父级 `children` 中按名查找，缺失则新建，返回最深一层 `HostGroup`；同级重名归并、跨层允许同名。`createGroup(name)` 改为走 `ensureGroupPath`（整条路径已存在则无操作）。`createHost` 的分组定位改为 `ensureGroupPath(groupName)`，主机 push 进最深分组。移除不再使用的 `findGroup`（全局递归查找）。
2. `SessionPanel.vue` 新建分组弹窗标签改为「路径」、占位与说明提示支持 `/` 多级；新建主机弹窗分组输入框占位提示可用 `/` 多级；`modal-desc` 内 `code` 增加深色样式。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 新增：分组列表内拖拽主机到其他分组

**性质**：功能增强（Phase 1 占位数据），纯前端。

**动机**：用户希望在分组树里直接把主机拖到其它分组（含嵌套分组）中重新归类。

**改动**：

1. `sessionStore.ts` 新增 `findGroupById(groups, id)`（递归按 id 查分组）与 `moveHost(hostId, targetGroupId)`：先从原位置递归移除主机，再 push 进目标分组（跨层/嵌套均可）。导出 `moveHost`。
2. `GroupTree.vue` 主机项加 `draggable="true"` + `@dragstart`（写入 `text/host-id`、effectAllowed=move）；分组标题加 `@dragover`（preventDefault + dropEffect=move + 高亮）、`@dragleave`、`@drop`（读取 hostId 调 `moveHost`）。脚本引入 `ref` 管理 `dragOverId` 高亮态。
3. 样式：`.sp-group-title.drag-over` 高亮背景 + 左侧蓝条；`.sp-item[draggable]` 抓取/抓取中光标。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 调整：设置图标采用 VSCode 风格标准齿轮轮廓

**性质**：视觉微调（图标资源），纯前端。

**动机**：上一版齿轮中心孔过大、轮齿像射线，用户仍觉得不像设置齿轮，要求参考 VSCode。

**改动**：`frontend/src/components/icons.ts` 的 `settings` 路径替换为类 VSCode / Material 的标准「描边齿轮」——带轮齿的外圈轮廓 + 中心圆孔（单路径双子形），沿用外层 `fill:none; stroke:currentColor` 线描渲染，轮廓清晰、无太阳既视感。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 调整：设置图标由「太阳」改为真正的齿轮

**性质**：视觉微调（图标资源），纯前端。

**动机**：用户反馈活动栏「设置」图标当前是「小圆 + 八条长射线」，视觉上像太阳而非齿轮，要求换成齿轮样式。

**改动**：`frontend/src/components/icons.ts` 的 `settings` 路径由「圆心 r3 + 八条长射线」改为「本体圆 r6 + 八枚短粗轮齿（stroke-width 2.2）+ 中心填充孔 r2.5」，呈现标准 cog 轮廓。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 验证：拖拽移动主机——真机浏览器端到端确认

**性质**：验证（非改动代码逻辑；仅修正临时调试疏漏）。

**动机**：用户反馈拖拽到其它目录时光标变禁止、无法放置。为确认真实行为，用 Playwright + 真实 Chromium 加载构建产物，以原生 `DragEvent` 模拟「把 prod-web-01 从『生产环境』拖到『测试环境』」。

**结论**：

1. 光标问题已解决——`dragover` 的 `defaultPrevented === true`，说明放置目标正确 `preventDefault`，浏览器不会显示禁止图标。
2. 移动逻辑正确——`drop` 触发 `onDrop` → `moveHost`，等待 Vue 异步刷新后，目标分组确实包含该主机、源分组不再包含（`targetHasMoved=true / sourceStillHas=false`）。

**说明**：调试过程中一度误以为 `moveHost` 不生效，根因是加临时日志时漏写了 `removeFrom(hostGroups.value)` 调用，导致 `moved` 为空提前 return；恢复该调用后逻辑正常。已删除所有临时 `console.log` 与验证脚本、Playwright 依赖。

**验证**：`npm run build` 通过（vue-tsc + vite build）。

## 2026-10-06 修复：拖拽到目标分组时光标变禁止、无法放置

**性质**：交互修复（Phase 1 占位数据），纯前端。

**动机**：用户反馈拖到其它目录时光标变成禁止图标，拖拽无法完成。

**改动**：`GroupTree.vue` 移除 `onDragOver` 中「悬停即展开分组」的响应式状态写入——拖拽过程中 mutate store 会触发 DOM 重排/重渲染，浏览器在重排瞬间丢失当前放置目标，从而显示禁止光标。改为仅在落点时移动主机；同时把 `@dragover/@dragenter` 改为 `.prevent.stop`（确保每次都 `preventDefault`，且阻止冒泡到祖先），放置目标为整个 `.sp-group`（含主机列表区域）。嵌套分组用 `.stop` 防止落点误归父级。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 修复：拖拽放置目标过小、嵌套冒泡与高亮闪烁

**性质**：交互修复（Phase 1 占位数据），纯前端。

**动机**：用户反馈拖拽不好用——原放置目标仅为很细的分组标题条，难以对准；且进入嵌套子分组时高亮会误清、拖到非目标处不生效。

**改动**：`GroupTree.vue` 将 `@dragover/@drop/@dragleave` 从分组标题移到整个 `.sp-group` 容器（含主机列表区域），命中范围更大；用 `.stop` 阻止嵌套分组冒泡，确保落点归最内层分组；新增 `onGroupLeave` 以 `currentTarget.contains(relatedTarget)` 判断，仅在真正离开本分组时清除高亮（避免进入子分组时闪烁）；悬停即自动展开目标分组便于放入嵌套；主机项加 `@dragend` 清理残留高亮。高亮样式改为整块 `.sp-group.drag-over`（左侧蓝条 + 背景），标题同步提亮。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 新增：主机分组标题栏工具（新建分组 / 折叠所有）

**性质**：功能 UI 实现（Phase 1 占位数据），纯前端。

**动机**：用户要求在「主机分组」标题栏，除已有的「新建主机」外，再增加「新建分组」与「折叠所有」两个操作，便于批量整理与收起。

**改动**：

1. `sessionStore.ts` 新增 `createGroup(name)`：新建顶层分组，重名忽略；新增 `collapseAllGroups()`：递归把树内所有分组标记折叠。均导出。
2. `SessionPanel.vue` 标题栏按钮由单个「+」改为图标按钮组：新建分组（folder-plus）、折叠所有（双 chevron-up）、新建主机（plus），常驻显示且带 `title` 提示。
3. 新增「新建分组」弹窗（复用 modal 样式，仅一个名称输入，回车确认）；`collapseAll` 同时收起三段分区与树内所有分组。
4. 样式：原 `.sp-add` 改为 `.sp-tools`/`.sp-tool` 工具栏（图标按钮统一 14px 描边 SVG）。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 新增：会话管理三段式面板（类 VSCode 资源管理器）

**性质**：功能 UI 实现（Phase 1 占位数据），纯前端。

**动机**：用户要求"会话管理"面板像 VSCode 资源管理器分三段——第一段主机分组、第二段已连接主机、第三段选中主机的会话（二级），且第三段选中后主窗体切换到该会话。

**改动**：

1. 新增 `frontend/src/stores/sessionStore.ts`：占位数据 `hostGroups`（环境分组→主机，含 `connected`）、`sessions`（hostId→会话）；选中态 `selectedHostId`（决定第三段）、`selectedSessionId`（主窗体跟随）；computed `connectedHosts / selectedHostSessions / selectedSession`；actions `selectHost / selectSession`。
2. 新增 `frontend/src/components/SessionPanel.vue`：三段式渲染——① 主机分组（可折叠，连接状态绿点）② 已连接主机列表 ③ 选中主机的会话列表（二级），点击高亮并联动 store。
3. `SidePanel.vue` 的 `sessions` 分支由双层占位改为 `<SessionPanel />`。
4. `MainArea.vue` 读 `session.selectedSession`：选中会话时显示"会话名 + 主机名"占位，否则提示去选择；占位图标复用 `getPanelIconSvg('sessions')` SVG（修复一处 import 路径 `./components/icons`→`./icons`）。

**验证**：`npm run build` 通过。

**说明**：当前为 Phase 1 占位（数据写死在 store 里）；Phase 4 由 Rust 推送真实主机/连接/会话覆盖即可，组件与 store 接口无需改动。

## 2026-10-06 调整：面板图标由 emoji 换成类 VSCode 线描 SVG

**性质**：UI 视觉调整，纯前端。

**动机**：用户要求 Activity Bar / 面板标题 / 拖拽预览的图标换成类似 VSCode 的线描图标，不使用 emoji。

**改动**：

1. 新增 `frontend/src/components/icons.ts`：8 个面板各对应一组 24x24 viewBox 描边 SVG 路径（`stroke="currentColor"`，颜色继承文字色），导出 `getPanelIconSvg(id)`。
2. `ActivityBar` / `SidePanel` / `App.vue（拖拽 ghost）` 的图标渲染由 `{{ panel.icon }}`（emoji）改为 `v-html="getPanelIconSvg(...)"`，并调整尺寸样式为 SVG（`:deep(.codicon)` 设 20/16/14px）。
3. 各图标近似：会话=终端窗、文件=文件夹、快速命令=闪电、历史=时钟、设置=齿轮、SSH 密钥=钥匙、连接状态=插头、资源监控=折线图。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：标题栏隐藏软件名，仅显示图标

**性质**：UI 微调用，纯前端。

**动机**：用户觉得标题栏显示 "MyTerm" 文字多余，希望只显示图标。

**改动**：`TitleBar.vue` 删除 `<span class="tb-title">MyTerm</span>` 及其 `.tb-title` 样式，仅保留左上角 app 图标（icon.png）。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：收起侧栏后 Activity Bar 图标仍高亮

**性质**：状态一致性 bug 修复，纯前端。

**动机**：用户反馈点击已选中的左侧 dock 图标（连点两次）后，侧栏收起（窗体关），但 Activity Bar 上的图标仍是选中（高亮）状态，视觉不一致。

**根因**：`selectPanel` 在"点击已 active 且栏可见的图标 → 收起该栏"分支（`panelStore.ts`）只置 `showLeftSidebar/showRightSidebar = false`，未把 `target.active` 置 `false`，故侧栏关了但图标保持高亮。

**改动**：收起分支同步 `target.active = false`，使"栏关闭 ↔ 图标不高亮"一致；再次点击同一图标仍走 else 分支重新激活并展开。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：分组改为递归树（多层嵌套 + 缩进 + 逐层折叠）

**性质**：UI 结构升级，纯前端。

**动机**：用户希望像文件夹一样看出层次关系、并支持多层嵌套。

**改动**：

1. `sessionStore.ts`：`HostGroup` 加 `children?: HostGroup[]`（递归）；分组折叠状态 `collapsedGroups` + `toggleGroup` + 递归 `findGroup` 下沉到 store；`createHost` 用 `findGroup` 按名归类（兼容多层）。
2. 新增 `GroupTree.vue`：递归组件，渲染任意层级分组树；分组标题带 chevron 可折叠，主机与子分组按 `depth` 递增 `paddingLeft`（每层 +14px）形成缩进层次；`defineOptions({ name: "GroupTree" })` 支持自引用。
3. `SessionPanel.vue`：第一段列表改用 `<GroupTree :groups="hostGroups" :depth="0" />`；移除组件内分组折叠逻辑（已在 store）。

**说明**：当前占位数据为一层，结构已支持多层嵌套；要产生子分组需后续在分组上提供「新建子分组」入口（本次未做）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：每个分组（HostGroup）可单独折叠

**性质**：UI 交互增强，纯前端。

**动机**：用户希望「主机分组」下的多个分组（如生产环境/测试环境）能各自独立折叠，而非只能整体折叠整个「主机分组」段。类 VSCode 每个文件夹单独收起。

**改动**：`SessionPanel.vue` 新增 `collapsedGroups`（按 group id 记录）与 `toggleGroup(id)`；每个 `.sp-group-title` 变为可点击行，左侧带 chevron（复用 `.sp-caret`，折叠 `rotate(-90deg)`），点击 `toggleGroup` 切换该组主机列表 `v-show`；`.sp-group-title` 样式改为 flex 可点击行（hover 高亮标题与 caret）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：分组选择改为自定义深色下拉（弃用原生 datalist）

**性质**：UI 优化，纯前端。

**动机**：用户反馈原生 `datalist` 弹出的分组列表风格（系统/亮色）与 VSCode 深色主题不统一、很怪。

**改动**：`SessionPanel.vue` 弃用 `input + datalist`，改为自定义 combobox：`.group-combo` 内含可输入 `input` 与绝对定位 `.group-pop` 深色浮层（聚焦展开、失焦关闭、选项 `mousedown.prevent` 选中并关闭）；`.modal` 移除 `overflow:hidden` 以允许浮层溢出。保留可填可选语义。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机弹窗布局（描述 + 字段重排 + 密码字段）

**性质**：UI 优化，纯前端（密码为 Phase 1 占位）。

**动机**：用户希望弹窗加描述说明，且字段顺序按重要性排——IP 置顶、主机名沉底，并补上"密码"字段（"填 IP 和密码就能登录"）。

**改动**：

1. `SessionPanel.vue` 弹窗：标题下加 `.modal-desc` 说明文字；字段重排为 **IP → 用户 → 密码 → 端口 → 分组 → 主机名**（IP 最上、主机名最下，placeholder 标注可空）；新增密码行 `type="password"`。
2. `sessionStore.ts`：`Host` 接口加 `password?`；`createHost` 接收并存储 `password`（Phase 4 接入真实 SSH 时使用）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机弹窗端口框隐藏数字增减按钮

**性质**：UI 细节优化，纯前端。

**动机**：用户反馈端口数字框不应显示浏览器原生的上下增减按钮（spinner）。

**改动**：`SessionPanel.vue` 新增 `.modal-row input[type="number"]` 样式隐藏 spinner（`-webkit-appearance:none` + `-moz-appearance:textfield`），保留 `type="number"` 的数字输入语义。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机「分组」字段改为可填可选（combobox）

**性质**：UI 交互优化，纯前端。

**动机**：用户反馈分组不应限定为只能选已有分组，应既能选也能直接填新分组名。

**改动**：

1. `SessionPanel.vue` 弹窗「分组」由 `<select>` 改为 `<input list="host-group-list">` + `<datalist>`（原生 combobox）：可下拉选已有分组名，也可直接输入新名；状态 `hostGroupId` 改名 `hostGroupName`。
2. `sessionStore.ts` `createHost` 参数 `groupId` 改为 `groupName`：按分组名查找已有分组，命中则归入，未命中则新建分组（空名回落「默认分组」）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机改为居中弹窗（modal）而非内联表单

**性质**：UI 交互优化，纯前端。

**动机**：用户反馈点击「+」后弹出框体验更好，内联表单不够聚焦。

**改动**：`SessionPanel.vue`

- 移除列表内的 `.sp-create` 内联表单；状态 `creatingHost` 改名 `showHostDialog`，`startCreateHost` 改名 `openHostDialog`。
- 模板末尾用 `<Teleport to="body">` 渲染居中弹窗：半透明遮罩（点击遮罩关闭）+ 卡片「新建主机」，含主机名/分组(select)/地址/用户/端口 字段，回车确认、取消/确定按钮。
- 样式：删除 `.sp-create*` 系列，新增 `.modal-mask / .modal / .modal-title / .modal-body / .modal-row / .modal-actions .btn(.ok)`（VSCode 深色风格，确定按钮高亮蓝）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机「+」按钮改为常驻显示

**性质**：UI 细节优化，纯前端。

**动机**：用户反馈 hover 才出现的「+ 新建主机」按钮不易发现，应一直显示。

**改动**：`SessionPanel.vue` `.sp-add` 移除 `opacity: 0` 与 `.sp-head:hover .sp-add { opacity: 1 }`，改为 `opacity: 1`（默认 `#a6adc8`），保留 `.sp-add:hover` 背景/前景高亮反馈。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：入口语义改为「新建主机」（连接即会话，会话随连接自动产生）

**性质**：UI 功能修正，纯前端（Phase 1 占位）。

**动机**：用户澄清本意是"新建主机"——多数终端软件里连接一台主机即等于创建一个会话；"已连接主机""活动会话"应由连接状态自动派生，不该手动新建会话。故把上轮的「+ 新建会话」入口改为「+ 新建主机」。

**改动**：

1. `sessionStore.ts`：`Host` 接口加 `address / user / port` 字段（为 Phase 4 真实连接预留）；`createSession` 改为 `createHost(payload)`，新建即 `connected: true`，并自动 push 一个默认 `bash` 会话（`sessions`），随即 `selectHost`+`selectSession` 切到该主机/会话——即"已连接主机"与"活动会话"自动出现。
2. `SessionPanel.vue`：「主机分组」段标题右侧加 VSCode 风格 `+`（新建主机），点击展开内联多行表单（主机名 / 分组选择 / 地址 / 用户 / 端口）；「会话」段原 `+` 与内联表单移除（会话不再手动新建）。

**说明**：Phase 1 仍为前端占位（新建即模拟已连接）；Phase 4 接入 Rust 时把 `createHost` 对接真实 SSH 连接即可，已连接主机与活动会话的逻辑无需改动。

**验证**：`npm run build` 通过。

**性质**：UI 功能补全，纯前端（Phase 1 占位）。

**动机**：用户反馈没有新建会话入口。当前项目为 Phase 1 纯前端占位（`main.rs` 无 PTY/Session/连接命令，`sessionStore` 全为占位数据），尚无真实 SSH 连接后端。

**改动**：

1. `sessionStore.ts` 新增 `createSession(name, hostId)`：在 `sessions` 生成一项（id 含时间戳+自增），并自动 `selectHost`+`selectSession` 切到新会话。
2. `SessionPanel.vue`「会话」段标题右侧加 VSCode 风格 `+` 按钮（hover 显示，`.sp-head:hover .sp-add`）；点击在列表顶部展开内联表单（会话名输入 + 已连接主机选择 + 确定/取消），回车或 ✓ 确认、✕ 取消。默认主机取当前选中的已连接主机，无则取首个。

**说明**：目前新建仅在前端 store 生成占位项，未真正建立 SSH 连接；待 Phase 4 接入 Rust 时把 `createSession` 对接真实连接即可。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：折叠指示器改为 VSCode 风格细 chevron

**性质**：UI 细节优化，纯前端。

**动机**：用户认为展开/折叠指示用 VSCode 的下箭头/右箭头 chevron 比实心三角（▾/▸）更精致。

**改动**：`SessionPanel.vue` 三段 caret 由字符 `▾/▸` 换成内联 SVG chevron（线条 `stroke`）；`.sp-caret` 样式为 16px 方块居中，`.sp-caret .chev` 加 `transform` 过渡，`.sp-caret.is-collapsed .chev` 折叠时 `rotate(-90deg)`（朝下→朝右），并加 `.sp-head:hover .sp-caret` 高亮。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：会话管理三段均可折叠（类 VSCode 资源管理器）

**性质**：UI 交互增强，纯前端。

**动机**：用户希望三段（主机分组 / 已连接主机 / 会话）能像 VSCode 资源管理器分区一样点击标题收起。

**改动**：`SessionPanel.vue` 把单一 `showGroups` 改为 `collapsed` 响应式对象（groups/connected/sessions 三段独立折叠）；每段标题点击 `toggle(key)` 切换展开/收起，左侧 caret 指示状态（▾ 展开 / ▸ 折叠）。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：双击标题栏不最大化（startDragging 吞掉 dblclick）

**性质**：交互 bug 修复，纯前端。

**动机**：上轮已加 `@dblclick="toggleMax"`，但双击标题栏仍不能最大化。

**根因**：`startDragging()` 须在 `mousedown` 同步调用，且会启动 OS 拖拽会话、吞掉随后的 `dblclick` 事件，导致容器 `@dblclick` 不触发。

**改动**：`onDragStart` 记录上次 mousedown 时间与坐标，若本次与上次间隔 <300ms 且位移 <8px（双击序列），跳过 `startDragging`，让浏览器正常派发 `dblclick` → `toggleMax`；普通单击拖拽只有一次 mousedown，不受影响。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：标题栏窗口控制按钮无响应 + 双击不最大化

**性质**：Tauri 配置缺失 + 交互补全，Rust 侧需重编。

**动机**：用户反馈标题栏最小化 / 最大化 / 关闭按钮点击无反应，双击标题栏也不能最大化。

**根因**：项目从未创建 Tauri 2 的 capabilities 文件。Tauri 2 默认拒绝所有 IPC 命令，`getCurrentWindow().minimize / toggleMaximize / close / startDragging` 的调用被静默 reject（Promise 不抛到 UI），故按钮全无反应；而纯前端布局按钮（改 store）正常。上一轮移除 `data-tauri-drag-region` 后，双击最大化从未自行实现。

**改动**：

1. 新增 `capabilities/default.json`：授权 `core:default` 及窗口 `allow-start-dragging / minimize / maximize / unmaximize / toggle-maximize / set-fullscreen / close`。
2. `tauri.conf.json` 主窗口显式 `label: "main"`，与 capability 的 `windows: ["main"]` 匹配。
3. `TitleBar.vue`：容器加 `@dblclick="toggleMax"` 实现双击最大化；`.tb-left` / `.tb-right` 加 `@dblclick.stop` 避免双击按钮时误触发最大化。

**验证**：前端 `npm run build` 通过。Rust 侧须重新编译（`cargo run` / `dev:all`）以使 capabilities 在 `generate_context!()` 编译期嵌入生效。

## 2026-10-06 修复：点击 dock 图标偶发无反应 / 误 dock 到对侧并关栏

**性质**：交互 bug 修复，纯前端。

**动机**：用户复现——① 点击"快速命令"首次无反应、再点才生效；② 点击"设置"后该面板被 dock 到左侧、右侧栏整栏关闭。

**根因**：`didDrag` 在 `pointermove` 中**任意微小移动**即置 `true`（无阈值），且 `pointerdown` 立即广播 `dock-drag-start`。点击图标时鼠标轻微抖动也会让 `didDrag=true`：

- `onIconPointerUp` / `onHeaderPointerUp` 据此误调 `dockPanelByX(panel, clientX≈ActivityBar 左区)` → `dockSideFromX` 判 `left`，把右侧面板误 dock 到左侧并关掉原右栏（现象②）；
- `onIconClick` / `onHeaderClick` 因 `didDrag=true` 跳过 `selectPanel`（现象①"无反应"），下次点击才因 `didDrag` 已复位而生效。

**改动**：`ActivityBar` / `SidePanel` 的 `pointerdown` 仅记录起点、不再立即广播 `dock-drag-start`；`pointermove` 增加 4px 阈值，仅当移动超过阈值才置 `didDrag=true` 并广播 `dock-drag-start`+`dock-drag-move`（纯点击不进入拖拽、不显示 ghost、不误 dock）。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：点击 Activity Bar 图标误触发 dock 关闭整栏

**性质**：交互 bug 修复，纯前端。

**动机**：用户反馈"启动后点击历史命令图标，资源监控窗口整栏关闭"。实际是单纯点击图标也会触发 dock 逻辑。

**根因**：`ActivityBar.onIconPointerUp` / `SidePanel.onHeaderPointerUp` 在 `pointerup` 时**无条件**调用 `store.dockPanelByX`，未判断本次是否真发生拖拽。单纯点击（未移动）也调用了它；点击位置落在 Activity Bar（左区域），`dockSideFromX` 判为 `left`，于是把原本 `right` 的面板 dock 到 `left`，并按 VSCode 风格关闭原右栏（`showRightSidebar = false`），表现为整栏消失。`onIconClick` / `onHeaderClick` 的 `didDrag` 去重只阻止了 `selectPanel`，没阻止 `dockPanelByX`。

**改动**：`onIconPointerUp` / `onHeaderPointerUp` 仅在 `didDrag`（真正发生过移动）时才调用 `dockPanelByX`；单纯点击只由 `onIconClick` / `onHeaderClick` 走 `selectPanel`（切换 active），不再误 dock、不再误关栏。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：Rust 编译失败（tauri-build 版本与 tauri 对齐）

**性质**：构建修复，仅 Cargo 配置。

**动机**：`cargo run` 报 `cannot find function \`default_window_icon_from_app_icon_resource\` in module \`tauri::image\``，`generate_context!` 引用了 tauri-build 未生成的函数，整次编译失败、无法启动应用。

**根因**：tauri 与 tauri-build 的版本号已解耦。本工程 `tauri = "=2.12.1"`，而 crates.io / rsproxy 镜像中 `tauri-build` 最高仅 **2.7.1**（之后直接 `3.0.0-alpha.3`）；原 `tauri-build = "2"` 解析到 2.6.3，其 codegen 生成的函数名与 tauri 2.12.1 宏期望的不符。另：`bundle.icon` 必须含 `.ico`（Windows 上 `generate_context!` 需要嵌入图标资源），已补 `icons/icon.ico`。

**改动**：

- `tauri.conf.json` 的 `bundle.icon` 加入 `icons/icon.ico`。
- `Cargo.toml` 的 `tauri-build` 锁定为 `=2.7.1`（tauri 2.12.1 的配套 build 版本），镜像可获取。

**验证**：`cargo build` 成功（`Finished dev profile [unoptimized + debuginfo]`）。

**注意**：cargo 不允许用同一 registry 定义两个 source id，故 `[patch.crates-io]` 指向官方源的方案不可行；直接锁定 `tauri-build = "=2.7.1"` 即可对齐。

## 2026-10-06 修复：标题栏不可拖拽 + 拖走后原栏不隐藏

**性质**：交互 bug 修复，纯前端。

**动机**：上轮 VSCode 风格改完后用户反馈两点——① 自定义标题栏点击无法拖拽移动窗口；② 面板拖到右侧后左侧 dock 未隐藏。

**根因与改动**：

1. **标题栏拖不动**：`data-tauri-drag-region` 在当前 Tauri 2 / Windows 环境下未触发窗口拖拽。改为在 `TitleBar.vue` 标题栏容器 `@mousedown="onDragStart"`，主动调用 `@tauri-apps/api` 的 `getCurrentWindow().startDragging()`（仅 Tauri 环境生效）；所有按钮 / 下拉项保持 `@mousedown.stop` 阻止冒泡到标题栏，避免误触拖拽；移除失效的 `data-tauri-drag-region` 属性。
2. **拖走后原栏不隐藏**：拖拽释放时 `ActivityBar` / `SidePanel` 早已调用 `store.dockPanelByX`，但 `dockSideFromX` 要求指针必须落在"对侧侧栏像素区域"内才算 dock，落点在中部主区即返回 `null`（整次拖拽取消），导致 `dockPanel` 从未执行、原栏不隐藏。放宽判定：落点在中线右侧即判为 `right`（左侧同理），贴合"拖到右边"的直觉。

**验证**：`npm run build` 通过（`vue-tsc` + `vite build`）。

**注意**：标题栏拖拽仅在 Tauri 运行时生效；浏览器 vite 预览下 `startDragging` 被忽略。Activity Bar 上的面板 icon 始终保留（用于切回视图），拖走后消失的是对应侧栏（SidePanel）本身。

## 2026-10-06 VSCode 风格 UI 改进（拖走收起栏 + 半透明 dock + 自定义标题栏）

**性质**：交互/视觉重构，纯前端 + `tauri.conf.json` 一处。

**动机**：用户要求更贴近 VSCode 的三项改进。

**关键改动**：

1. **拖走后原栏隐藏（需求1）**：`panelStore` 新增 `showActivityBar` / `showLeftSidebar` / `showRightSidebar` 栏显隐状态；`activeLeftPanel` / `activeRightPanel` 由"自动激活第一个未隐藏面板"改为纯 computed（不再写 side effect）；`dockPanel` 拖到新栏后把旧栏 `showXSidebar=false`（收起）、新栏 `true`（展开）；`selectPanel` 点击已 active 且栏可见时收起该栏（VSCode：再点折叠侧栏）。
2. **统一半透明 dock 风格（需求2）**：`ActivityBar` 与 `SidePanel` 背景由 `#1e1e2e` 改为 `rgba(30,30,46,0.72)` + `backdrop-filter: blur(12px)`（VSCode 毛玻璃侧栏观感）。
3. **自定义标题栏（需求3）**：新增 `TitleBar.vue`——左侧 logo+标题+菜单栏（文件/编辑/视图/帮助），"视图"菜单含"切换活动栏/主侧栏/辅助侧栏"布局开关；右侧布局开关按钮（≡ ◧ ◨）+ 窗口控制（最小化/最大化/关闭，用 `@tauri-apps/api` 的 `getCurrentWindow`）。`App.vue` 布局改为 column（TitleBar 在上 + `.workbench` 横向容器在下），侧栏/活动栏 `v-show` 接入 `show*` 状态，splitter 的 `v-if` 同步。`tauri.conf.json` `decorations: true → false` 启用自定义标题栏（标题栏 `data-tauri-drag-region` 提供拖拽）。
4. **依赖**：`frontend` 安装 `@tauri-apps/api@2` 供窗口控制；标题栏按钮在浏览器 vite 预览（无 `__TAURI_INTERNALS__`）自动忽略窗口控制，避免报错。

**约束与权衡**：

- 窗口控制仅在 Tauri 运行时生效；`decorations=false` 后窗口边框/拖拽完全由自定义标题栏负责。
- `activeLeftPanel`/`activeRightPanel` 去掉 auto-activate 后，某栏无 active 面板即返回 `null` → 侧栏隐藏；点活动栏对应 icon 可重新展开（栏 `show*` 置 true）。
- 验证：`npm run build` 通过（`vue-tsc` + `vite build`）；`cargo build` 在 `decorations=false` 下重编成功（`Finished dev profile in 2.99s`）。

## 2026-10-06 拖拽 dock 增加跟随鼠标的 ghost 预览

**性质**：交互/视觉优化，纯前端。

**现象**：拖拽面板 dock 时只有到达目标栏才显示蓝色高亮，拖拽过程中看不到"拿起了什么"，缺少实时反馈。

**关键改动**：

1. 新增 `dock-drag-start` 事件：`ActivityBar` 的 icon `pointerdown`、`SidePanel` 的标题区 `pointerdown` 各广播一次（detail 含 `x, y, panelId`）；`dock-drag-move` 事件补充 `y` 坐标。
2. `App.vue` 维护 `draggingGhost`（panelId/x/y）+ `ghostPanel` computed；监听 `dock-drag-start/move/end`，渲染一个 `position: fixed`、`pointer-events: none` 的 `.drag-ghost` 预览卡片，跟随指针并偏移 14px 避免遮挡；落点蓝色高亮（`dockHint`）保留。
3. 源元素拖拽中半透明反馈：`.activity-icon.dragging`（opacity 0.35）、`.panel-header.dragging`（opacity 0.5 + 底色）。

**约束与权衡**：ghost 用 `transform: translate` 固定偏移 + `left/top` 跟随，拖拽时每帧更新；`pointer-events: none` 保证不拦截指针事件。`dockSideFromX` 仍只用 x 判定落点，不受影响。

**验证**：`npm run build` 通过（`vue-tsc` 类型检查 + `vite build` 均成功）。

## 2026-10-06 修复窗口内容"半屏"（`#root` 高度链断裂）

**性质**：布局缺陷修复，纯 CSS。

**现象**：应用窗口内容只渲染在顶部约 1/3，下方为大片黑底空白。

**根因**：`App.vue` 模板最外层为 `<div id="root">` 包裹层，但全局样式仅给 `html, body, #app` 设定了 `height: 100%`，遗漏 `#root`。于是高度链断裂：`#app`(100%) → `#root`(height auto) → `.app-layout`(`height: 100%` 相对 auto 失效)。`.app-layout` 退化为内容高度，仅渲染约面板内容高度，其余露出 `body` 的 `#11111b` 背景。

**关键改动**：`frontend/src/App.vue` 全局样式选择器 `html, body, #app` → `html, body, #app, #root`。

**约束与权衡**：保留 `#root` 包裹层（改动最小）；亦可去掉该层让 `.app-layout` 直挂 `#app`，但涉及模板结构改动，未采用。Vite HMR 即时生效。

## 2026-10-06 一条命令启动前后端（concurrently 包装）

**性质**：开发体验优化（仅脚本），零业务代码 / 零工程结构改动。

**背景/动机**：本工程 `tauri.conf.json` 位于根目录（非 Tauri 标准 `src-tauri/` 子目录），`@tauri-apps/cli` 的 `tauri dev` 因目录探测（`must contain a tauri.conf.json ... in any subfolder`）不可用；`cargo run` 也只编译运行 Rust，不会自动拉起 Vite。用户希望一条命令启动前后端。

**关键改动点**（`frontend/package.json`）：

1. 新增 devDependency `concurrently`。
2. scripts 新增：
   - `"rust": "cd .. && cargo run"`（切到工程根启动 Rust 后端）
   - `"dev:all": "concurrently -k -n vite,rust -c blue,green \"npm:dev\" \"npm:rust\""`（并行启动 Vite 与 Rust，任一方退出即杀掉全部）
3. 移除在非标准结构下不可用的 `"tauri"` 脚本（其 `tauri dev`/`tauri build` 均会因子目录探测失败）。

**用法**：

```bash
cd d:\RustWork\myterm\frontend
npm run dev:all
```

**约束与权衡**：

- `concurrently` 并行拉起 Vite 与 `cargo run`；因 `target/` 已缓存，Rust 端增量启动约秒级，窗口打开时 Vite（默认 52173）通常已就绪。
- 官方 `tauri dev` 会先等待 `beforeDevCommand`（前端）完成再启动 Rust，体验更稳；实现该体验需把工程迁移到标准 `src-tauri/` 结构（移动 Cargo.toml/build.rs/src/capabilities/icons/tauri.conf.json 到 `src-tauri/`，届时 conf 中既有的 `../frontend` 路径即正确）。属较大改动，按需另做。

## 2026-10-06 验证 `cargo build` 并修复两处工程级阻断

**性质**：验证 + 依赖/资源修复，无业务逻辑改动。

**背景/动机**：上一轮补齐 Tauri CLI 后，运行 `cargo build` 验证完整工具链，暴露两处阻断（均非工具链缺失，而是工程自身问题）。

**关键改动点**：

1. **缺失 `icons/icon.ico`**：`tauri-build` 生成 Windows 资源文件需 BMP 编码（3.00 格式）的 `icon.ico`，但 `icons/` 仅有 `icon.png`。先后用 `png-to-ico`、`to-ico` 生成的均为 PNG 压缩型 ICO，`rc.exe` 报 `RC2175 : not in 3.00 format`；最终用 Pillow（`python -c` 调 `PIL`）从 `icon.png` 生成标准 BMP 多尺寸 `icon.ico`（16/24/32/48/64/128/256），`rc.exe` 通过。
2. **传递依赖版本错配（无 `Cargo.lock`）**：`Cargo.toml` 精确锁 `tauri = "=2.11.0"`，但工程无 `Cargo.lock`，cargo 把传递依赖浮动到最新（codegen 2.7.1 / runtime-wry 2.11.3）。`generate_context!` 宏自 2.11.x 起生成对 `tauri::image::default_window_icon_from_app_icon_resource` 的调用，而该函数直到 **Tauri 2.12.x** 才在主 crate 的 `image` 模块引入，故 `tauri 2.11.x` 系列根本无法编译（`E0425`）。
   - 修复：`Cargo.toml` 中 `tauri = "=2.11.0"` → `"=2.12.1"`；`tauri-build = "=2.6.3"` → `"2"`（放开约束，cargo 选中兼容的 2.7.1）。`2.12.1` 为最新稳定 2.x 且含该函数。
3. **CLI 对齐**：`@tauri-apps/cli` 由 `2.11.0` 升到 `2.12.1`，与运行时版本一致。

**约束与权衡**：

- 升级 `tauri` 主依赖到 `2.12.1` 是使工程可编译的必要修复：原 `=2.11.0` 组合（缺 `Cargo.lock`）本身不可编译。若需严格回到 2.11.x，必须恢复与之兼容的旧 `Cargo.lock`（精确锁定 codegen/macros 旧版本），而非仅靠 `=2.11.0` 主 crate。
- `cargo build` 已生成并提交 `Cargo.lock`，建议保留以保证可复现构建。
- 验证结果：`cargo build` 成功（`Finished dev profile [unoptimized + debuginfo] target(s) in 1m 00s`）。

## 2026-10-06 开发基础环境就绪（Tauri CLI / 系统依赖核验）

**性质**：开发环境 / 工具链补齐，纯配置，零业务代码改动。

**背景/动机**：检查 Phase 1 运行环境时确认 `cargo tauri` CLI 缺失（执行 `cargo tauri dev` 报错 `no such command: tauri`），其余系统依赖齐全。

**关键改动点**：

1. 安装官方 npm 版 Tauri CLI `@tauri-apps/cli@2.11.0`（与工程锁定的 `tauri` 2.11.0 版本一致），为预编译二进制，比 `cargo install tauri-cli` 源码编译更快更稳。
2. `frontend/package.json` 新增该 CLI 为 devDependency，并在 scripts 增加 `"tauri": "tauri"`。此后 `npm run tauri dev` / `npm run tauri build` 等价 `cargo tauri dev` / `cargo tauri build`。

**约束与权衡**：

- 系统依赖已核验齐全，无需安装：MSVC 链接器（`C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64\link.exe`）、WebView2 Runtime（`C:\Program Files (x86)\Microsoft\EdgeWebView\Application\154.0.4258.53`）。
- 前端依赖此前已 `npm install`（`esbuild` postinstall 被 allowScripts 策略拦截，但二进制已随包自带，`npm run build` 实测通过）；`vue-tsc` 类型检查与 `vite build` 均成功。
- 验证：`node_modules/.bin/tauri --version` 输出 `tauri-cli 2.11.0`。
- 未采用 `cargo install tauri-cli`：在 Windows 上源码编译 CLI 需拉取并编译大量依赖（含可能触发 openssl-sys / perl 等构建工具问题），风险与耗时均高；npm 预编译版是 Tauri 官方提供的等价方案。

## 2026-10-06 Phase 1 修复 dock 拖拽缺陷（Activity Bar / 侧栏标题区不一致 + 高亮缺失）

**性质**：Phase 1 缺陷修复，纯前端，零新依赖、零 Rust 改动。

**背景/动机**：检查 Phase 1 验收时发现 4 处 dock 拖拽相关缺陷：① 侧边面板标题区只绑定 `selectPanel`，未实现「拖拽 dock 到另一栏」（验收明确要求「面板标题区可拖」）；② ActivityBar 拖拽结束仍会触发 `@click` 导致 `selectPanel` 误选中、状态反复；③ `dock-drag-move` 事件广播后无人消费，状态 B 要求的「目标栏高亮提示」未实现；④ 拖拽坐标只用窗口中线硬判，鼠标落在主区也强制归边，未实现「主区松手取消」。

**关键改动点**：

1. `panelStore.ts` 新增 `dockSideFromX(clientX)`（唯一坐标判定来源：左栏右边界 = Activity Bar 48px + leftWidth；右栏左边界 = innerWidth - rightWidth；中间主区返回 null 表示取消）与 `dockPanelByX(id, clientX)`（复用判定，主区不调用 dockPanel）。ActivityBar 与 SidePanel 标题区共用同一判定，行为一致。
2. `ActivityBar.vue` 改用 `store.dockPanelByX`；新增 `didDrag` 标志，拖拽中发生过移动则 `onIconClick` 跳过，避免拖拽结束误触 `selectPanel`；`pointerup` 广播 `dock-drag-end`。
3. `SidePanel.vue` 标题区从 `@pointerdown.capture="store.selectPanel(...)"` 改为完整 Pointer Events 拖拽（down/move/up + click 区分），复用 `store.dockPanelByX`；新增 `highlight` prop 接收高亮状态；根元素与标题区加 `dock-hint` 蓝色高亮（box-shadow 不影响布局）。
4. `App.vue` 监听 `dock-drag-move`（用 `store.dockSideFromX` 实时高亮目标栏）与 `dock-drag-end`（清高亮）；分割条 `pointerup` 顺带清高亮兜底；两处 `SidePanel` 传入 `:highlight`。

**约束与权衡**：

- 坐标判定放 store 而非组件内，保证 Activity Bar 与侧栏标题区两处拖拽行为一致，且主区取消逻辑只有一份事实来源。
- 高亮用 `box-shadow` 而非 `outline`/`border`，避免改变布局盒尺寸触发重排。
- `didDrag` 区分点击与拖拽是 Pointer Events 拖拽的常见去重手段，比单纯依赖 `click` 更稳（拖拽后浏览器仍会派发 click）。
- 未新增 composable 文件：两处拖拽逻辑短且各自需要 store/宽度，内联在组件内符合「非必要不新建文件」；若后续 Phase 2+ 拖拽模式增多再考虑抽 `useDockDrag`。
- 验证：`npm run build` 通过（vue-tsc 类型检查无 error，vite build 34 modules，dist 77KB JS + 3KB CSS）。

## 2026-10-05 Phase 1 — Tauri 空壳 + VSCode 左中右三栏布局骨架（完成）

**性质**：Phase 1 代码迭代完成。核心交付 — `cargo tauri dev` 跑通完整应用窗口弹出。

**背景/动机**：PROMPT_TEMPLATE Phase 1 定义的目标是 Tauri 空壳 + Vue 3 左中右三栏布局 + Activity Bar 8 icon + Panel store + 拖拽 dock + 分割条可拖拽调宽。Phase 1 零业务后端（没有 PTY、没有 Term、没有 Session、没有 tokio spawn），只有完整 UI 骨架和 Pinia 状态管理，为 Phase 2 接主区 Pane/Canvas 做容器准备。

**关键改动点**：

1. **Cargo.toml tauri 生态链精确锁定**：`tauri = "=2.11.0"`（MSRV 1.77.2，edition 2021）；`tauri-build = "=2.6.3"`（tauri 2.11.0 自身声明的兼容范围 `^2.6.0`，注意不是 `=2.11.0`）；子 crate 通过 `cargo update --precise` 强制锁定（tauri-runtime 2.11.3、tauri-runtime-wry 2.11.3、tauri-macros 2.6.3、tauri-utils 2.9.3）。原因：不锁的话 Cargo 会把 tauri-runtime/tauri-runtime-wry 拉到 2.12.1（内部 API 已不兼容 2.11.0），导致 `UnexpectedMenuKind` 等 19 个编译错误。
2. **tauri.conf.json 字段名修正**：WebView2 参数从 tauri 1.x 的 `additionalArguments`（数组）改为 tauri 2.x 的 `additionalBrowserArgs`（空格分隔的字符串）；`startDraggingEnabled` 和 `webviewUrlIsolation` 是 tauri 1.x 字段，2.x 已移除；`bundle.icon` 必须非空数组（空数组导致 proc macro panic），补 `icons/icon.png`。
3. **Linux Tauri 全套 dev 依赖安装**：`libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libvpx-dev libxdo-dev libatk1.0-dev libatk-bridge2.0-dev libpango1.0-dev libcairo2-dev libgdk-pixbuf2.0-dev libepoxy-dev libssl-dev build-essential`（运行时库已存在，缺的是 .pc 文件和头文件）。
4. **图标占位文件**：64×64 RGBA PNG（tauri::generate_context! 要求严格 RGBA，RGB 三通道会 panic）。
5. **环境链最终状态**：Node 24.21 + npm 11.19 + Rust 1.99.0 + tauri-cli 2.11.5（1.99 是 edition2024 支持的最低版本下限，之前 1.81 跑不过 dlopen2 0.8.2 edition2024）。
6. **前端 Vue 3 骨架（Phase 1 之前已创建）**：ActivityBar（8 icon + 拖拽 dock）+ SidePanel（左/右栏面板 + 双层会话占位）+ SplitBar（可视分割条）+ MainArea（占位"主区（终端区域）"）+ panelStore（Pinia store：INITIAL_PANELS 8 个固定面板、独占模式 selectPanel、dockPanel、hidePanel/showPanel）。
7. **构建验证结果**：`npm run build` 通过（34 modules，dist 76KB JS + 3KB CSS，Node 24 下 vue-tsc + vite 无 EBADENGINE 警告）；`cargo check` 通过；`cargo clippy -- -D warnings` 零 warning；`cargo tauri dev` 2m09s 编译完成 → 窗口弹出（运行时 GLib/libEGL/dconf 警告是 Linux webkit2gtk 权限问题，非致命）。

**约束与权衡**：

- **为什么不升级到 tauri 2.12.x 或 3.x**：2.12.x 内部子 crate（tauri-runtime、tauri-runtime-wry、tauri-macros）已升级到 edition2024，且 API 有不兼容变更（tauri 2.12.0 本身声明 MSRV 1.90）；3.x 是 alpha 阶段（3.0.0-alpha.2）且需要 MSRV 1.95，生产项目不能用 alpha。最终选 tauri 2.11.0 是稳定 release、MSRV 1.77.2、edition 2021、API 稳定的最低可用版本。
- **为什么精确锁定子 crate 版本**：tauri = "=2.11.0" 的 Cargo.toml 里声明的是 `tauri-runtime ^2.11.0`，Cargo 会拉到满足范围的最高版本（2.12.1），导致内部 API 不兼容。必须用 `cargo update --precise` 把整个生态链锁到与 tauri 2.11.0 同时发布的版本。
- **为什么 Node 24 下仍然用 vite 5.3**：Node 24 完全支持最新 vite（6.x），但当前 vite 5.3 build 已经稳定通过，没必要在 Phase 1 收尾阶段升级引入新变量。vite 5.3 的 CJS Node API deprecation 警告不影响构建产物。
- **为什么保留 tauri.conf.json 里的 WebView2 参数**：`--force-gpu-rasterization` 等 4 个参数强制 GPU 加速（CODING_STANDARD 9.7 硬约束），虽然 Linux 下可能因 /dev/dri 权限失效，但 Windows/Mac 上能生效；Linux 下 WebKit2GTK 也有独立的 GPU 渲染路径，参数保留有意义。
- **磁盘空间警告**：debug build 后 target/ 约 2.3G，/home 分区只剩约 2.3G（67G 总 / 62G 已用）。release LTO build 会更大，建议定期 `cargo clean` 或将 CARGO_TARGET_DIR 指向其他分区。

---

## 2026-10-03 预开发阶段 — 项目初始化 + 规范/架构/提示词三件套确立（汇总）

**性质**：预开发阶段，一行代码没写。所有改动集中在三份文档（PROMPT_TEMPLATE.md / CODING_STANDARD.md / AICHANGELOG.md）的反复打磨，从最初的 eframe 技术栈 → 最终确定 Tauri + Vue 3 + Canvas 2D 技术栈，从纯终端定位 → VSCode 级完整 IDE 布局。

**背景/动机**：用户一开始说"类似 WindTerm 的 Rust 终端"，几轮澄清后真实目标是 VSCode 级 IDE（activity bar + 可拖拽到左右侧的面板 + 多 tab + 拖拽分屏 + 远程文件树 + 资源监控 + SSH 密钥管理）。性能要求 Xshell/WindTerm 级别（cat 大文件也要 45fps+）。不能用 egui_term。后端 Rust 核心 100% 保留。

**关键改动点（按时间线）**：

1. **规范三件套创建**：PROMPT_TEMPLATE.md（团队迭代指令模板）+ CODING_STANDARD.md（Rust 编码规范）+ AICHANGELOG.md（变更记录）。CODING_STANDARD 总则 13 条（AI 铁律）+ 20 节（架构扩展原则 → clone 约束 → 性能硬约束 → Canvas 绘制约定 → 检查清单）。
2. **规范从原则升级为可执行约束**：clone 决策顺序 4 步（引用 → move → Arc → clone）+ 硬性禁止场景 + 成本速查表；Session trait 统一抽象 + 7 条架构扩展原则（加新后端不修改 SessionManager）。
3. **技术栈切换**：eframe/egui → Tauri 2.x + Vue 3 + Canvas 2D。后端 Rust 核心 100% 保留（alacritty_terminal + russh + portable-pty + tokio）。Canvas 2D 直接绘制终端（禁止 xterm.js DOM 渲染）。
4. **产品形态确立**：VSCode 级布局 — Activity Bar（8 个 icon：会话/文件/快速命令/命令历史/设置/SSH 密钥/连接状态/资源监控）+ 左中右三栏（独占模式，每个面板独立 dockSide 可拖拽切换）+ 主区 Pane（Tab Bar + Canvas 2D）+ 拖拽分屏。会话管理是双层面板（上层主机列表 + 下层选中主机的会话详情）。
5. **Canvas 批量绘制优化**：行级脏标记（dirty_rows: BitSet）+ bincode 二进制序列化 + 连续同色分块绘制（100 cell 从 200 次 API 降到 ≤6 次）+ 离屏滚动（drawImage 上移，60fps 连续刷大文件零丢帧）。
6. **全面性能硬约束 4 维度 17 条红线**：Rust 后端（channel 硬容量 256、Vec 预分配、热路径禁 format!/Box、spawn 数量上限、锁 ≤1ms）+ Tauri/WebView2（GPU 强制加速、禁透明/毛玻璃、rAF 无脏数据跳过、Canvas 禁抗锯齿）+ Vue/Pinia（markRaw snapshot、v-show 替 v-if、禁深度 watch、CSS containment）+ 构建（release profile 4 项参数、log max_level_warn、esbuild + 关 source map、包体积目标）。6 项性能基准测试（每 Phase DoD 必须跑）。
7. **Phase 路线图 9 个阶段，前端驱动顺序**：Phase 1（Tauri 空壳 + VSCode 布局骨架）→ Phase 2（主区 Pane + Tab Bar + Canvas 灰框 + 分屏 + tab 拖拽）→ Phase 3（本地 PTY + Term + Canvas 真实绘制）→ Phase 4（SessionManager + 会话面板接真实数据）→ Phase 5（SSH）→ Phase 6（SFTP + 密钥 + 连接状态 + 资源监控）→ Phase 7（Config + 主题）→ Phase 8（滚动 + 选择 + 复制粘贴）→ Phase 9（快捷键 + 命令面板）。Phase 1-2 零业务后端。
8. **PROMPT_TEMPLATE 清理**：删除代码片段（Pinia store interface 等）改为纯文字描述；删除"已完成阶段摘要"重复表格（变更记录统一写 AICHANGELOG）；清除"原/旧/之前"等历史对比措辞（预开发阶段不提过去版本）。

**约束与权衡**：

- **为什么 Tauri + Vue 而不是 eframe**：eframe 生态没有 activity bar、侧边面板可拖拽、VSCode 级 dock 布局的现成组件，全部自造轮子工作量 3-5 倍；但 Tauri 的终端渲染比 egui OpenGL 光栅化慢约 1.5 倍，弱机器差距略大。最终 Canvas 批量攒包策略 + 构建硬约束可缩小差距到 egui 的 80-90%。
- **为什么 Phase 1-2 先搭骨架后接后端**：Canvas 2D 要画在 Vue `<canvas>` 元素上，后端先写一堆代码时前端还没容器放，会导致返工；前端驱动可快速验证布局（改 CSS 比重写 Rust 快 10 倍）。
- **channel 硬容量 256 的值**：256 对应 16ms × 16KB/s 终端输出（极端 burst），满了丢消息比撑爆内存好 — 终端输出是实时流，丢几行比程序崩溃可接受。
- **spawn 数量上限**：活跃 pane × 2 + 3，严格限制防止 flush 循环里偷偷 spawn 导致线程爆炸。
- **性能基准 fps 目标 45fps**：60fps 是理想但弱机器达不到，45fps 是兼顾强弱机器的底线，弱机器 fallback 到 30fps 但不允许低于。
- **Canvas 连续同色分块绘制放前端 draw 阶段**：Rust 后端只负责输出 grid snapshot，分块逻辑在 CanvasRenderer 里统一处理，后端更简单；bincode 序列化 Phase 3 实现时前端需要 `@dao-xyz/borsh` 或类似库解码。
- **AICHANGELOG 汇总成一条**：15 条预开发记录全是规范调整，一行代码没写，汇总成"预开发阶段"更清晰；后续 Phase 0 开始写代码后，每 Phase 追加一条。

---

以下是汇总前的完整历史记录（保留供溯源）：

<details>
<summary>汇总前的完整历史（15 条）</summary>

## 2026-10-11 嵌入 Adwaita Mono Nerd Font（图标免安装，随 exe 分发）

- 用户把字体放在 `C:\Users\kermit\Downloads\AdwaitaMono (1)`，复制 `AdwaitaMonoNerdFont-Regular.ttf`（默认等宽版，family 名即 `AdwaitaMono Nerd Font`）到 `frontend/src/assets/fonts/`。
- `nerd-font.css` 加 `@font-face`（normal/normal，`font-display: swap`）引用该本地文件；`--nerd-font` 变量首项仍为 `AdwaitaMono Nerd Font`。浏览器直接加载打包字体，不再依赖用户系统安装（之前显示方框 = 系统无该字体回退 tofu）。
- 验证：vite build 通过（91 modules），`dist/assets/AdwaitaMonoNerdFont-Regular-*.ttf`（4.07MB）已随前端资源产出；Tauri 打包时 dist 进 exe，图标字体随应用分发。
- 说明：终端本体字体仍是 JetBrains Mono Nerd Font（lazyvim 风格，见上条），仍依赖系统安装 JetBrains Mono Nerd Font；如需也嵌入，同理复制并加 @font-face。src/assets 下 ttf 为二进制，建议加 .gitignore 避免提交仓库。

## 2026-10-11 主机 / 终端 tab 前加 Nerd Fonts 图标（nf-linux- 风格）

- 新建 `frontend/src/nerdIcons.ts`：导出 NERD codepoint 映射 + `nf()` + `hostGlyph()`（按主机类型选图标）。图标取 Font Awesome 集：ssh 主机→`nf-fa-linux`（企鹅 0xf17c，对齐用户说的「nf-linux-」）、本地 powershell/cmd→`nf-fa-windows`、本地其它→`nf-fa-terminal`、群发→`nf-fa-bullhorn`。
- 三处加入图标（淡蓝 #89b4fa，需本机装有 Nerd Font 才能渲染，否则豆腐块）：
  - `GroupTree.vue` 分组树主机项（连接管理主列表）
  - `SessionPanel.vue`「已连接主机」项
  - `PaneView.vue` 主区终端 tab（ssh→企鹅 / 本地→终端或 windows / 群发→喇叭）
- 验证：vue-tsc + vite build 通过（90 modules）。

## 2026-10-11 终端字体改为 LazyVim 风格（JetBrains Mono Nerd Font）

- 用户偏好 LazyVim 观感。终端为 Canvas 自绘，字体由 `TerminalCanvas.vue` 的 `FONT` 常量控制。
- 改为 LazyVim 标志字体 `JetBrains Mono Nerd Font`（带图标字形），逐级回退：`JetBrains Mono → FiraCode Nerd Font → Cascadia Code → Cascadia Mono → Consolas → Courier New → monospace`；字号 13→14px。
- 说明：需在本机安装 **JetBrains Mono Nerd Font**（nerd-fonts）才能看到图标字形，否则按 fallback 串回退到 Consolas 等宽。LazyVim 默认 `guifont=monospace:h17`，想要完全一致可把 `FONT_PX` 调到 17。
- 验证：vue-tsc + vite build 通过（89 modules）。

## 2026-10-11 全量统一为本地打包字体（换机器一致，无需安装）

- 你打包的 `AdwaitaMonoNerdFont-Regular.ttf`（Nerd Font，含图标字形）已在 `src/nerd-font.css` 通过 `@font-face` 定义，并随前端资源分发（构建后位于 `dist/assets/*.ttf`，打到 exe 后不依赖系统字体）。
- 本次把所有写死系统字体/未打包字体的地方统一首选该打包字体：
  - `TerminalCanvas.vue`：`FONT_FAMILY` 首选由 `JetBrainsMono Nerd Font`（未打包）改为 `"AdwaitaMono Nerd Font"`，终端渲染不再依赖本机是否装 JetBrains Mono 即可看到图标字形与一致字形。
  - `App.vue`：根 `font-family` 由系统无衬线栈改为打包 Nerd Font 栈（整体 LazyVim 风等宽观感）。
  - `SearchPanel.vue` / `QuickCommandsPanel.vue`：原 `Consolas, "Courier New", monospace` 改为 `var(--nerd-font)`。
- 回退链保留 `JetBrainsMono/FiraCode/Cascadia/Consolas/Courier New/monospace` 仅作极端兜底。`--nerd-font` 变量本身亦首选 `AdwaitaMono Nerd Font`。
- 验证：vue-tsc + vite build 通过（91 modules，ttf 资源 4.07 MB 进包）。

## 2026-10-11 搜索框对齐 VSCode 截图（左侧箭头 + 框内右侧图标 + 右下角 …）

- 参考用户提供的 VSCode 搜索面板截图，搜索面板布局改为：左侧 `›` 展开箭头（点击旋转 90° 展开/收起搜索选项）、输入框**内部**右侧嵌 `Aa`（区分大小写）/ `ab`（全词匹配，带下划线，对齐 codicon-whole-word）/ `.*`（正则）三个切换按钮，输入框右下角 `…` 展开更多选项。
- 新增「搜索选项」区（`›` 与 `…` 共用展开态）：范围（全部打开的终端 / 仅当前终端）、结果上限（默认 500，防海量输出卡顿）、↻ 重新搜索。
- `runSearch` 支持 `scope`/`limit`；watch 依赖同步加入；命中达上限显示 "N+ 个结果"。
- 配色沿用项目 Catppuccin 暗色主题（截图是 VSCode 浅色，仅借其**布局**，不改主题）。
- 验证：vue-tsc + vite build 通过（89 modules）。

## 2026-10-11 搜索面板改为 VSCode 风格（切换按钮移到输入框右侧）

- 按用户要求把搜索框视觉对齐 VSCode：输入框右侧一排 toggle 按钮 **Aa（区分大小写）/ ab（全词匹配）/ .*（正则）**，激活态蓝色高亮（rgba(137,180,250,0.16) + #89b4fa）；最右侧保留 ↻ 重新搜索。原本输入框下方的复选横排（.opts）移除。输入框 padding-right 预留 104px 给右侧按钮区，避免文字被遮挡。
- 验证：vue-tsc + vite build 通过（89 modules）。

## 2026-10-11 实现搜索面板（dock 搜索主窗体终端文本，VSCode 风格）

- 动机：Activity Bar 已有 search 面板（panelStore PanelId "search"，注释标记「真实匹配 Phase 9 落地」），此前是占位。用户要求像 VSCode 一样搜索主面板显示的内容，支持大小写/全词/正则，结果列表显示、点击跳转到对应位置。
- 架构约束：终端是 Canvas 2D 自绘（TerminalCanvas），文本来自后端 `session-output` 推送的 `TermSnapshot.lines[].runs[].text`，无 xterm.js、无 scrollToLine；但后端已有 `term_scroll_to({sessionId, offset})`（TerminalCanvas:532）可用于跳转。
- 关键改动：
  1. 新增 `stores/termRegistry.ts`：非响应式 `Map<sessionId, TermSnap>`，TerminalCanvas 收到 `session-output` 时 `registerSnapshot` 登记最新快照、`onUnmounted` 时 `dropSnapshot`（避免进响应式系统导致每帧重渲）。
  2. `paneStore.collectTabs()`：深度遍历 pane 树收集所有 `{paneId, tab}`（broadcast tab 无会话，搜索时跳过）。
  3. 新增 `components/SearchPanel.vue`：输入框 + 区分大小写/全词/正则 三复选 + 实时防抖(150ms)搜索；遍历 collectTabs 对每个 tab 取快照、逐行拼接文本、正则匹配收集命中（行号=display_offset+row、命中列用于高亮）；结果按匹配列出（tab 标题·行号·整行文本，命中片段 <mark></mark> 黄底高亮）；点击 → `activateTab` + `invoke term_scroll_to` 把匹配行居中（offset=max(0, absLine-floor(rows/2))）。
  4. `SidePanel` 的 search 占位区替换为 `<SearchPanel />`。
- 范围说明：前端仅持有**屏幕可见**快照，故当前搜索范围是各打开终端的可见内容；完整滚动历史搜索需后端配合（序列化 scrollback 或新增 search command），后续可扩展。
- 验证：vue-tsc + vite build 通过（89 modules）。

## 2026-10-11 修复分组乱跑 + 二次打开 SSH 报 "不知道这样的主机" (os error 11001)

- 现象：打开【测试机137】时主机从「测试」分组跑到「本地环境」；再次打开（term-2）后端报 `ssh connect failed: 不知道这样的主机 (os error 11001)`。
- 根因（两个叠加 bug）：
  1. `applySessionList` 把后端回推的 `rh.host_addr`（后端 `ensure_ssh_host` 存为 `format!("{addr}:{port}")` = `"192.168.100.137:22"`，见 src/session/mod.rs:432）**原样赋给 `c.host.address`**。第 1 次打开时 `address` 还是纯净 IP、连接正常发起；后端回推把 `address` 污染成 `192.168.100.137:22`；第 2 次打开把整串当主机名传给 russh → 解析失败 11001。
  2. `seedTestHost` 漏设 `group` 字段 → `openHostNewTab` 传 `group: ""` → 后端 `ensure_ssh_host` 把主机记到空分组，前端显示为「本地环境」。
- 改动：`applySessionList` 两处（现有主机覆盖行681、新增主机分支行696）对 `host_addr` 用 `lastIndexOf(":")` 拆出纯 `address` 与 `port`（兼容 IPv6 `[::1]:22`）；`seedTestHost` 补 `group: "测试"`，并确保 `user/password` 预置（kermit / Dfitc@123456）。`TerminalCanvas` 的连接前 `[ssh] create_ssh_session →` 日志保留以便排查。
- 验证：vue-tsc + vite build 通过（85 modules）。重启后：137 留在「测试」分组、多次双击均用纯净 IP 连接。

## 2026-10-11 防御 SSH 连接 "不知道这样的主机" (os error 11001) + 诊断日志

- 现象：双击已打开的 137 再开一个 tab，后端报 `ssh connect failed: 不知道这样的主机 (os error 11001)`。
- 分析：11001 = WSAHOST_NOT_FOUND，host 字符串非空但无法解析；已核对前后端字段映射正确（`TerminalCanvas` 传 `host=s.host` → 后端 `create_ssh_session(host: String)`），故问题在传过去的 host 串本身——多为首尾空格 / 带 `:端口` / `ssh://` 前缀 / 填成了主机名（后端 `host.is_empty()` 校验通过，所以不是空串）。保存与开 tab 两处此前均未 trim。
- 改动：`NewHostDialog.confirmHost` 对 address/user/groupName/name 做 trim（密码不 trim，避免误删有意空格）；`sessionStore.openHostNewTab` 构造 ssh 时对 address/user 再 trim（双保险）；`TerminalCanvas` 发起 `create_ssh_session` 前 `console.log` 打印实际 host/port/user，便于定位。
- 验证：vue-tsc + vite build 通过（85 modules）。待用户在 DevTools 看 `[ssh] create_ssh_session →` 实际 host 值，并确认左侧 137 编辑框 IP 为纯 `192.168.100.137` 且 `Test-NetConnection 192.168.100.137 -Port 22` 可达。

## 2026-10-11 修复双击主区 tab「再开一个」也回退 PowerShell（统一开主机入口）

- 背景/动机：上一轮修了分组树双击/右键「打开」后，用户反馈双击主区已存在的 137 tab 标题想「再开一个」，新 tab 仍是 PowerShell——同一类 bug 的第二个入口。
- 根因：`PaneView.onTabTitleDblClick`（`PaneView.vue:73`）调 `store.openTerminalForHost(host)`，直接把 `Host` 透传进去（与之前 GroupTree 的错法一致），`tab.ssh` 为空 → 后端回退本地 shell。
- 关键改动点：把「构造 ssh 对象并开新 tab」抽成 `sessionStore.openHostNewTab(h)`，作为分组树与主区 tab 双击的**单一来源**（SSH 构造 `ssh:{host,port,user,password,group,displayName}`，本地传 `shell`，内部顺带 `selectHost`/`selectSession`）；`GroupTree.openHost` 与 `PaneView.onTabTitleDblClick` 均改调它，删掉各自内联的透传/构造；并清理 `GroupTree` 因不再使用而残留的 `usePaneStore` 导入与声明。
- 约束与权衡：彻底收敛到 TS 规约 §3.6 要求的单一构造路径，未来任何「打开主机」入口都应走 `openHostNewTab`，不再有第二个漏构造 ssh 的地方。行为不变（双击 tab 再开一个同主机会话、自动激活并联动段2/段3）。
- 验证：vue-tsc + vite build 通过（85 modules），零 lint 错误。

## 2026-10-11 修复测试机打开变成 PowerShell + 种子填入真实 SSH 凭证

- 背景/动机：用户点击预置「测试机 137」打开的竟是本地 PowerShell，而非远程 SSH；并补齐凭证（用户 kermit / 密码 Dfitc@123456 / 端口 22）。
- 根因：`GroupTree.openHost` 直接把 `Host` 实例透传给 `pane.openTerminalForHost(h)`；但该函数需要显式 `ssh` 连接对象（`Host` 类型刻意不含 `ssh` 字段），导致 `tab.ssh` 为空，后端 `create_ssh_session` 收不到连接参数而回退本地 shell（PowerShell/cmd）。手动新建的连接之所以正常，是因为 `createHost` 在调 `openTerminalForHost` 时显式构造了 `ssh` 对象——分组树打开这条路径漏了。
- 关键改动点：`GroupTree.openHost` 改为按 `hostType` 显式构造入参——SSH 主机传 `ssh:{host,port,user,password,group,displayName}`（缺省 port 22、空 user/password 转空串、group 取 `h.group`）；本地主机传 `shell`。`sessionStore.seedTestHost` 把测试机凭证从空改为 `user:"kermit"`、`password:"Dfitc@123456"`、`port:22`。
- 约束与权衡：类型边界保留（`Host` 仍是展示/分组元数据，不含连接对象）；打开入口统一收敛到「显式构造 ssh」这一条路径，与 `createHost` 一致。同时把该坑沉淀为编码规范（见下）。
- 规范强化：TS_CODING_STANDARD.md 新增 §3.6（`Host` 不含 ssh，打开 SSH 必须显式构造，禁透传）与 §4.7（弹窗/Modal 必须全局挂载于 App，禁寄生侧栏组件、调用方禁为渲染弹窗切侧栏）；CODING_STANDARD.md §9.8 新增第 6、7 条对齐上述两条。
- 验证：vue-tsc + vite build 通过（85 modules），零 lint 错误。

## 2026-10-11 修复「新建连接」与侧栏联动 + 弹窗提升为全局

- 背景/动机：用户反馈标题栏「新建连接」会先关闭左侧「连接管理」侧栏，再点又打开侧栏+弹窗——二者不应联动，新建后只要侧栏开着能看到即可。
- 根因：新建/编辑连接弹窗 DOM 写在 SessionPanel 内，而 SessionPanel 仅在侧栏可见时挂载；标题栏菜单项为让弹窗能渲染，被迫 `store.showLeftSidebar=true; store.selectPanel("sessions")` 先开侧栏。
- 关键改动点：新增全局组件 `NewHostDialog.vue`（`<Teleport to="body">`，由 `App.vue` 挂载一次），承载新建/编辑连接表单（从 SessionPanel 迁出，复用 `side-panel-shared.css` 弹窗样式）；`sessionStore.requestCreateHost()` 仅置 `showNewHostDialog=true` + 清编辑态（不再要求调用方联动侧栏），`openEditHost()` 同时置 `showNewHostDialog=true`；`TitleBar.vue`「新建连接…」菜单项改为只 `session.requestCreateHost()`；`SessionPanel` 删除新建/编辑弹窗的 script 与模板块、移除仅弹窗使用的 `watch` 导入，分区头「新建连接」按钮改调 `session.requestCreateHost()`。
- 约束与权衡：弹窗显隐完全由 store 布尔控制，与侧栏可见性解耦；标题栏与侧栏共用同一全局弹窗，行为一致；新建确认后连接进入分组树，用户打开侧栏即可见。编辑入口（GroupTree 右键）仍经 `openEditHost` → 同一弹窗。
- 验证：vue-tsc + vite build 通过（85 modules），零 lint 错误。

## 2026-10-11 预置测试连接（免重启重复添加）

- 背景/动机：用户要求每次重启（前端内存态重置）不必手动重新添加 ssh 192.168.100.137，需一个常驻「测试连接」。
- 关键改动点：sessionStore 新增 `seedTestHost()`，在 `initSessionSync`（无论后端 list_sessions 拉取成败）末尾调用——向分组树加一条 SSH 主机（id 固定 `h_seed_test_137`、address `192.168.100.137`、port 22、name「测试机 137」、分组「测试」、user/password 留空、status disconnected）。同地址已存在（含后端 session-list 推送）则跳过，避免重复；仅加 Host 条目，不自动开 tab、不调后端 add_host（SSH 连接参数本就不落盘，符合现有约束）。利用 `applySessionList` 只增不减的特性：种子先入树，后端空拉取不会清掉它。
- 约束与权衡：固定 id 便于与后端推送按 id 对齐；user/password 留空需「打开」前先右键「编辑」填凭证（上一轮已支持编辑）；若用户手动删了该条目，重启仍会重新种子（符合「不用每次加」诉求）。
- 验证：vue-tsc + vite build 通过，零 lint 错误。

## 2026-10-11 会话管理更名连接管理 + 分区按钮 hover 显示 + 标题栏新建连接

- 背景/动机：用户反馈 (1)「会话管理」概念改为「连接管理」更贴切；(2) 主机分组头部的工具按钮应像 VSCode 那样鼠标移上去才显示；(3) 标题栏「会话」菜单加「新建连接」，与侧栏新建按钮同一弹窗。
- 关键改动点：UI 文案「会话」→「连接」——侧栏第三段标题「会话」→「连接」、弹窗标题「新建/编辑主机」→「新建/编辑连接」、侧栏按钮 tooltip「新建主机」→「新建连接」、活动栏面板标题「会话管理」→「连接管理」（panelStore）、标题栏菜单「会话(S)」→「连接(C)」且访问键 Alt+S→Alt+C。VSCode 风格：SessionPanel 分区头工具按钮（新建连接/新建分组/折叠所有）默认 `opacity:0`，`.sp-head:hover .sp-tools` 时淡入。跨组件新建连接：sessionStore 新增 `showNewHostDialog` 布尔与 `requestCreateHost()`；侧栏按钮与标题栏菜单共用同一弹窗（弹窗 DOM 在 SessionPanel 内 Teleport，由 store 布尔驱动 v-if）；标题栏菜单项 action 先 `store.showLeftSidebar=true` + `store.selectPanel("sessions")` 确保面板可见再 `requestCreateHost()`（因侧栏用 v-if 卸载，布尔驱动可避免 watch 信号错过挂载时机）。
- 约束与权衡：仅改面向用户的 UI 文案，不批量重命名内部 store/类型名（sessionStore/paneStore 字段保留，避免大范围重构与回归）；`activeLeftPanel` 是只读属性，设置面板走 `selectPanel()` 而非直接赋值。按钮 hover 隐藏后用户需悬停分区头才发现工具，与 VSCode 行为一致（可发现性靠 hover 提示）。
- 验证：vue-tsc + vite build 通过，零 lint 错误。

## 2026-10-11 会话（主机连接）二次编辑

- 背景/动机：用户反馈已添加的主机（SSH 连接配置：IP/用户/密码/端口/分组/显示名）无法二次修改——此前 SessionPanel 只有「新建主机」弹窗，右键菜单仅有「打开」。
- 关键改动点：复用新建主机弹窗做「编辑模式」。sessionStore 新增 `editingHostId`/`openEditHost`/`updateHost`/`findHostById`；SessionPanel 用 `watch(editingHostId)` 预填表单并弹窗（密码不回显、留空=保留原值），确认时按 editingHostId 分流新建/更新；GroupTree 右键菜单新增「编辑」项。updateHost 改前端 Host 对象、分组变化时 `moveHostToPath`+`setHostGroup` 持久化，并调用 paneStore 新增的 `updateHostConnection` 同步所有该 hostId 已开 tab 的 ssh 配置与 title（保留编号前缀）。已建立 PTY 连接不自动重连，下次「打开」该主机用新参数建连。
- 约束与权衡：后端无 update_host 命令（SSH 连接参数本就不落盘，仅 group/status 持久化），故编辑仅更新前端状态与已开 tab；符合终端工具「改连接信息需重开终端」常理。密码安全：编辑弹窗不回显原密码，留空即保留——避免明文暴露与误清空。本地 shell 主机 display_name 由 tab 标题权威，编辑 SSH 主机则同步 ssh.displayName。
- 验证：vue-tsc + vite build 通过，零 lint 错误。

## 2026-10-03 全面性能硬约束（4 个子节 + 17 条红线 + 6 项基准测试）

- 背景/动机：用户明确要求"要性能尽可能好"，当前规范里的性能约束只有 clone 决策顺序、Canvas 两层优化、IPC 批量攒包这几块，不成体系且不够硬。需要补齐 Rust 后端、Tauri/WebView2、Vue/Pinia、构建四个维度的可执行硬约束。
- 关键改动点：CODING_STANDARD 新增 9.6 Rust 后端硬约束（channel 硬容量 256、Vec 预分配、热路径禁 format!/Box、spawn 数量上限、Mutex try_lock）；9.7 Tauri/WebView2 硬约束（GPU 强制加速、禁透明/毛玻璃、rAF 无脏数据跳过、Canvas 禁抗锯齿）；9.8 Vue/Pinia 硬约束（markRaw snapshot、v-show 替 v-if、禁深度 watch、CSS containment）；9.9 构建硬约束（release profile 4 项参数、log max_level_warn、vite esbuild 压缩 + 关 source map、包体积目标）。总则新增第 13 条"性能硬约束优先级最高"。检查清单新增两组：性能硬约束红线（17 条逐项验证）+ 性能基准测试（6 项每 Phase DoD 必须跑）。
- 约束与权衡：channel 硬容量 256 的值怎么定？256 对应 16ms × 16KB/s 终端输出（极端 burst），满了丢消息比撑爆内存好 — 终端输出是实时流，丢几行比程序崩溃可接受；spawn 数量上限"活跃 pane × 2 + 3"的 +3 是给 SessionManager、Config watcher、flush timer，严格限制防止 flush 循环里偷偷 spawn 导致线程爆炸；性能基准测试的 fps 目标 45fps 是因为 60fps 是理想但弱机器达不到，45fps 是兼顾强弱机器的底线；弱机器 fallback 到 30fps 但不允许低于这个值。

## 2026-10-03 新增 Canvas 批量绘制优化 + 架构扩展原则

- 背景/动机：用户明确要求两点：① cat 大文件刷屏也要快，不能逐 cell 渲染；② 架构要利于扩展（加新后端/新面板不修改现有模块）。
- 关键改动点：PROMPT_TEMPLATE 架构铁律第 2 条加行级脏标记（dirty_rows: BitSet）+ bincode 二进制序列化；第 3 条加两层 Canvas 前端优化（连续同色分块绘制：100 cell 从 200 次 API 降到 ≤6 次；离屏滚动：ctx.drawImage 整体上移，60fps 连续刷大文件零丢帧）；新增第 9 条架构扩展原则 7 条（Session trait 统一抽象 + Renderer/Source 解耦 + TerminalCanvas 纯渲染 + Tauri event 按 event_name 分类型 + 后端模块独立 + command 单功能 + Config 统一反序列化）。CODING_STANDARD 新增第 1 节「架构扩展原则」7 个子节；第 14 节 Canvas 2D 绘制约定全文重写（两层优化 + 分块绘制示例 + 7 条性能约束）；后续章节编号全部后移一位（2→3, ..., 19→20）。
- 约束与权衡：连续同色分块绘制在 Rust 后端 snapshot 编码阶段做还是 Canvas 前端 draw 阶段做？选前端 draw 阶段做 — Rust 后端只负责输出 grid snapshot，分块逻辑在 CanvasRenderer 里统一处理，后端更简单；离屏滚动只在高频滚动检测触发时启用（避免平常小量输出时多一次 drawImage 开销）；bincode 作为 IPC 序列化格式的前提是前端能解 bincode（Phase 3 实现时需要 `@dao-xyz/borsh` 或类似库）。

## 2026-10-03 删除 PROMPT_TEMPLATE "已完成阶段摘要"重复表格

- 背景/动机：项目根目录已有 AICHANGELOG.md 作为唯一变更记录，PROMPT_TEMPLATE 里的"五、已完成阶段摘要"表格和 AICHANGELOG 重复维护，容易不同步。
- 关键改动点：删除 PROMPT_TEMPLATE.md 里的"五、已完成阶段摘要"整个章节（含 Phase/内容/验证方式/状态四列表格）；在 Phase 路线图章节末尾加一行说明（变更记录统一写 AICHANGELOG.md，PROMPT_TEMPLATE 不重复）；后续章节编号前移（原六→五、七→六、八→七）。
- 约束与权衡：AICHANGELOG.md 是唯一权威变更记录源，PROMPT_TEMPLATE.md 只保留 Phase 路线图（未来规划）和本次迭代目标，不记录历史完成情况；两边各司其职。

## 2026-10-03 Phase 路线图重排为前端驱动顺序

- 背景/动机：用户指出旧路线是后端驱动（Phase 1-2 先写 Tauri 壳 + 本地 PTY，Phase 4 才搭 Activity Bar + dock 布局），但 Canvas 2D 要画在 Vue 模板里的 `<canvas>` 元素上，后端先写一堆代码时前端还没容器放，会导致返工。
- 关键改动点：Phase 1 从"空壳 + tokio runtime"改为"完整 VSCode 布局骨架"（左中右三栏 + Activity Bar 8 icon + Panel store + 拖拽 dock + 分割条可拖拽），新增 pinia / @tauri-apps/api 依赖；Phase 2 从"本地 PTY + Term"改为"主区 Pane + Tab Bar + Canvas 2D 占位灰框 + 分屏 + tab 拖拽"（纯前端 Vue DOM 组件，零业务后端，tokio runtime 才初始化）；Phase 3 才开始写第一个终端功能（本地 PTY + Term + Canvas 真实绘制 + key_event_to_bytes + 批量攒包）；Phase 4 从"多 pane"改为"SessionManager + 会话面板接真实数据"；SSH 仍 Phase 5、Config Phase 7 不变。
- 约束与权衡：Phase 1-2 零业务后端（只有 Tauri 空壳和 Vue 布局骨架），Phase 3 才接第一个 Rust 功能；这样 Phase 1 结束就能看到完整 VSCode 级布局并快速调整，避免后端写一堆代码后布局改了又要返工；Tauri 的 Rust 后端在 Phase 1 只起空壳作用，Phase 2 才初始化 tokio runtime，Phase 3 才开始 invoke。

## 2026-10-03 会话管理改为双层面板（VSCode 文件+语法树样式）

- 背景/动机：用户之前要的"主机分组折叠树"（一个主机展开下面有会话）不符合预期，用户说类似 VSCode "文件树 + 语法树"的双层结构 — 上层紧凑主机列表、下层选中主机的会话详情。
- 关键改动点：状态 A 左栏从折叠树改双层面板（上层主机列表：✓●✕⚙ 状态 icon + 主机名 + 地址 + badge(会话数)；下层会话详情：选中主机的会话列表）；状态 C 左栏同步改双层；会话存储结构从 HostGroup（三层嵌套）改为 HostEntry（主机列表行）+ SessionInfo（会话行）双层；新增主机列表状态（●正在连接/✕已断开/⚙预设未连）、sessionCount badge、lastConnectedAt 字段。
- 约束与权衡：双层之间有可拖拽分割条（纯前端实现）；主机列表支持预设 SSH 配置（⚙ 未连状态，点击可快速连接）；HostEntry.status 的 sessionCount 是 Rust 后端实时计算的，前端只负责渲染；点击主机行切换下层会话列表（前端 Pinia 状态，不 invoke Rust），点击会话项才 invoke Rust 激活对应 Pane tab。

## 2026-10-03 修正 Pane / Canvas 2D 层级绘制

- 背景/动机：用户指出之前状态 A/D/E 里 Pane 和 Canvas 2D 的绘制不对 — Tab Bar 画在主区外面、Canvas 2D 画成一个独立小框嵌在 Pane 里但同时还有 DOM 终端文字，实际应该是 Canvas 2D 占满 Pane 内部终端显示区域、所有终端字符都画在 Canvas 上、没有 DOM 终端文字。
- 关键改动点：状态 A 主区 Pane 1 重构 — Tab Bar 画在 Pane 顶部（属于 Pane 内部）、Canvas 2D 画在 Tab Bar 下方占满整个 Pane 终端显示区域、删除了 Pane 里的 DOM 终端文字；新增「Pane 层级」列表（Pane 容器 > Tab Bar Vue DOM + Canvas 2D 元素 + 可选状态条）；状态 D 两个 Pane 各自加 Tab Bar + Canvas 2D 子结构；状态 E 三个 Pane 各自加 Tab Bar + Canvas 2D 子结构；每个 Pane 独立 Tab Bar（Vue DOM 组件）+ Canvas 2D（终端显示）+ Rust Term 实例。
- 约束与权衡：Canvas 2D 是 `<canvas>` 元素，和 Tab Bar 的 Vue DOM 并存；Canvas 2D 占满 Pane 内部终端显示区域（Tab Bar 以下、边框以内）；所有终端字符（$ echo hello 等）都画在 Canvas 上，不存在 DOM 终端文字；这个层级结构和 VSCode 的终端 panel 一致（Tab Bar 在顶部、终端内容区域占满剩余空间）。

## 2026-10-03 PROMPT_TEMPLATE 改为 VSCode 独占侧栏模式

- 关键改动点：状态 A 重画为 VSCode 独占模式（左栏当前选中 dockSide='left' 的那个面板、右栏当前选中 dockSide='right' 的那个面板、Activity Bar 上可以同时有两个高亮 icon）；状态 B（拖拽 dock 过程）重画（Activity Bar 上 icon 也可以作为拖拽起点、目标栏高亮提示、拖拽只改 dockSide 不改当前选中）；状态 C（拖拽完成）重画（📁 从 dockSide='left' 变 'right' 后右栏自动显示它、原来的 💻 被切走）；状态 D/E（分屏）同步加上左中右三栏背景，侧栏保持独占；面板数据结构：计算属性从 leftPanels/rightPanels（tab 列表）改为 activeLeftPanel/activeRightPanel（各自最多 1 个），active 字段语义改为"当前是否被点击选中、选中后该栏独占显示"；selectPanel 动作改为"把同 dockSide 的其他面板设为 inactive"。
- 约束与权衡：独占模式是 VSCode 的标准交互（Explorer/Search/Git/Debug 每个 icon 对应左栏一个面板，Extensions/Settings 等对应右栏），独占比多 tab 更清晰；Activity Bar 可以同时有两个高亮 icon（一个 dock 在左、一个 dock 在右），这是独占模式的自然结果；面板内容 invoke Rust 的逻辑不变，纯前端管理 dockSide/active/width/hidden。

## 2026-10-03 PROMPT_TEMPLATE 清除所有代码片段，改为纯文字描述

- 关键改动点：Pinia store TypeScript interface 代码块 → 纯文字描述（Panel 接口字段列表 + 全局状态 + 计算属性 + 动作）；删除状态 C 后面重复的旧 Pinia store 代码块；数据流图里 16ms flush task 的伪代码（`while interval.tick().await:`）→ 定时器触发描述；前端 TerminalCanvas.vue 的伪代码（`listen()` / `invoke('handle_input', ...)`）→ 组件生命周期 + requestAnimationFrame + 键盘输入描述；架构分层图和约束里的技术名词（`Vec<u8>`、`invoke`、`Canvas 2D API`）保留作为概念标识，不算代码。
- 约束与权衡：PROMPT_TEMPLATE 定位为「团队开发指令模板」，面向产品迭代阶段说明和 AI 助手的上下文输入，不应含具体实现代码；代码规范（CODING_STANDARD.md）和迭代目标（每次 Phase 开始时的详细 spec）才放代码示例；产品形态 ASCII 图、数据流 ASCII 图、面板清单表格、Pinia store 纯文字描述全部保留。

## 2026-10-03 PROMPT_TEMPLATE 补 8 个 Dock 面板清单 + 资源监控

- 背景/动机：用户明确了真正的 VSCode 级布局需求 — 不是"整个侧边面板从左拖到右"的两栏切换，而是每个面板独立维护 dockSide，形成左中右三栏并存。Activity Bar 上 📁→左栏、🐚→左栏、🌐→右栏、⚙️→右栏，随时可拖拽切换 dock 边。
- 关键改动点：状态 A 重写为左中右三栏布局（每个面板独立 dockSide，左栏 📁🐚、右栏 🌐⚙️ 各自 tab 切换）；新增状态 B（面板拖拽 dock 过程 — 半透明副本跟随鼠标、Pointer Events、setPointerCapture、松手时判断鼠标位置自动吸附）；新增状态 C（拖拽完成后对比状态 A，📁 从左栏 dock 到右栏）；新增面板数据结构（Vue Pinia store：Panel 接口含 dockSide: 'left'|'right'，leftPanels/rightPanels 计算属性过滤，纯前端零 Rust 依赖）；原分屏状态 C/D/E 重新编号为 D/E/F，且都加上左中右三栏背景（侧栏完全不受主区分屏影响）；docking 规则从 ExperienceRecall 提炼（维护 dockSide 状态 + Pointer Events + 松手吸附判断）。
- 约束与权衡：docking 机制用 Pointer Events（pointerdown/move/up + setPointerCapture）而不是 mousedown，因为 Pointer Events 统一鼠标/触控板/触屏输入，pointercapture 保证拖拽过程中不会因指针移出面板而丢事件；dockSide 判断逻辑：鼠标 x 坐标与窗口中线比较 + 边界阈值（面板宽度一半），主区范围内松手则取消拖拽面板回原位；侧栏宽度也是 Vue reactive（leftWidth/rightWidth），拖拽分割条实时更新，零 Rust 参与。

## 2026-10-03 技术栈切换 - eframe/egui → Tauri + Vue 3 + Canvas 2D

- 背景/动机：用户明确产品目标是 VSCode 级完整 IDE（activity bar + 可拖拽侧边面板 + 多 tab + 拖拽分屏），而非纯终端。eframe/egui 生态无法现成支撑 activity bar、侧边面板拖拽、VSCode 级 dock 布局，且弱机器上终端渲染性能差距明显。Tauri + Vue 前端 DOM 布局可直接复用成熟组件生态，Canvas 2D 直接绘制终端比 xterm.js DOM 渲染快 2-3 倍，后端 Rust 核心（alacritty_terminal + russh + portable-pty + tokio）100% 保留。
- 关键改动点：PROMPT_TEMPLATE.md 全文重写 — 技术栈行改为 Tauri 2.x + Vue 3 + Canvas 2D；产品形态图改为 VSCode 级布局（activity bar + 侧边面板可拖拽 + 主区 tab + 拖拽分屏 + Canvas 终端绘制区）；架构分层图重写为三层（Vue 前端 DOM + Tauri IPC + Rust 后端模块）；架构铁律 8 条重写（每 pane 独立 Term 在 Rust tokio 线程池、终端输出批量攒 16ms 后一次性推送前端、Canvas 2D 直接绘制不走 DOM、key_event_to_bytes 纯函数在 Rust 做映射、activity bar/dock/tab 纯前端实现）；Phase 路线图重写为 9 个 Phase（Tauri 壳 → 本地 PTY + Canvas → 多 pane 分屏 → activity bar + dock → SSH → 文件树 → Config → 滚动/选择 → 快捷键/命令面板）。CODING_STANDARD.md 全文重写 — 新增前端依赖清单（package.json）、前端命名规范、Canvas 2D 绘制约定取代原 egui Painter 约定、IPC 性能约束（9.5 节批量攒包规则）、Tauri command 规范、新增前端代码规范检查清单。
- 约束与权衡：Canvas 2D 终端渲染比 xterm.js DOM 快 2-3 倍，但比 egui OpenGL 光栅化慢约 1.5 倍（弱机器上差距略大），折中后 Canvas 批量攒包策略可缩小差距到 egui 的 80-90%；IPC 批量攒包是性能关键约束（每 16ms 或 ≥ 4KB 一次性推送），禁止每字符单独 invoke；Term 在 Rust tokio 线程池里不需要 Send（每个 pane 独立后台 task），简化了 Term 所有权管理；activity bar / dock / tab bar 纯前端实现，前端和 Rust 的唯一接口是 invoke（键盘输入）+ event（终端输出），职责边界清晰。

## 2026-10-03 PROMPT_TEMPLATE 重构 - 补产品形态 + Phase 路线图

- 背景/动机：产品定位之前模糊（"类似 WindTerm 的 Rust 实现"），用户明确了三个核心特性：VSCode 风格 dock（可拖拽到左右侧）、多 tab、拖拽分屏。需要让 AI 理解清楚形态和架构影响。
- 关键改动点：项目身份表新增产品定位三要素（dock + tab + 分屏）、新增「产品形态说明」ASCII 布局图 + 核心架构约束（每 pane 独立 Term + SessionHandle + channel）；架构分层图更新为 app + egui_dock + PaneManager 三层架构；约束 1/3/5/7 重写为多 pane 版本（channel 标注丢旧/丢新策略）；新增第 4 节「预计 Phase 路线图」共 9 个 Phase，明确每个 Phase 新增哪些依赖；后续章节编号同步。
- 约束与权衡：Phase 顺序设计 — Phase 3 多 tab 零新增依赖（Phase 2 已有 alacritty_terminal），Phase 4 分屏才引 egui_dock；SSH 延后到 Phase 6（核心功能稳定后再加网络层）；路线图不是承诺，实际迭代时可调整，但每次只做一个 Phase。

## 2026-10-03 规范审查 - 6 项修复 + 4 项增强

- 背景/动机：对 CODING_STANDARD.md 做完整审查，发现笔误、版本号矛盾、channel 丢弃策略未定义等问题，以及 Session trait 示例、快捷键映射、Config 规则等缺失。
- 关键改动点：🔴 修复 tauri_panic 笔误 → catch_unwind、修复「最新 stable」→ `^x.y.z` 版本号规则、明确 channel 满丢弃策略（backend_to_ui 丢旧 / ui_to_backend 丢新）；🟡 收窄 .to_owned() 禁止范围、标注 strip = true 平台限制、模块注释节改为引用第 11.3 节；🟢 新增第 6.4 节 Session trait 完整示例 + LocalSessionHandle impl、新增第 13.3 节快捷键与输入映射规则（Ctrl/方向键/Enter 等标准映射表 + 纯函数约束）、新增第 10.5 节 Config 模块规则（Arc<Config></config> + 禁止热更 + 禁止存敏感信息）、Painter 代码块补 Phase 4 优化路线图。
- 约束与权衡：channel 丢弃策略的选择依据终端语义 — 终端输出是时间序列（丢旧保新），用户输入是顺序敏感（丢新保旧）；Config 热更新延后到 Phase 2 之后，避免初始化阶段过度设计；快捷键映射 Phase 1-3 只覆盖可打印字符 + Ctrl + 方向键，F1-F12 等 F 键后续加。

## 2026-10-03 规范调整 - 删除 emoji 禁止 + 注释尽可能详细

- 背景/动机：用户反馈 Rust 规范不应限制 emoji（与 shell 脚本不同，Rust 代码注释里 emoji 不影响编译和渲染），同时要求注释尽可能详细（公共 API 文档要包含意图、参数、返回值、边界条件、线程安全、性能、示例）。
- 关键改动点：总则删除原第 7 条「禁止 emoji」，新增第 5 条「注释尽可能详细」并引用第 11 节；第 11 节重写为 5 个子节（公共 API 文档模板 + 私有函数注释 + 模块注释 + 代码旁注释强制点 + 纪律），附好/差对比示例；日志章节删除 emoji 禁止；检查清单 emoji 条目删除，注释条目扩展为 6 条；第 4.2 节改为引用第 11 节避免重复。
- 约束与权衡：emoji 限制从项目级规则中移除，不与 shell 脚本规范对齐（两者终端渲染场景不同）；注释详细度是硬约束，后续 AI 写公共函数必须按第 11.1 节模板输出文档注释。

## 2026-10-03 性能规范重构 - clone 约束从原则改为决策算法

- 背景/动机：用户反馈原 clone 约束（「热路径零 clone，冷路径能省则省」）是口号而非可执行规则，AI 在冷路径上仍可能无脑使用 clone。需要给出硬性决策顺序、禁止场景、成本参照和审查 checklist。
- 关键改动点：CODING_STANDARD.md 总则第 2 条改写为「clone 有成本，禁止无脑使用」并引用第 9 节；第 9 节全文重写，新增 4 步决策顺序（引用 → move → Arc → clone）、硬性禁止场景清单、成本速查表、Arc 适用边界（>1KB + 共享 ≥2 次才推荐）、clone 审查 checklist（grep `.clone()` 逐条验证）；检查清单新增「clone 审查」分组 4 条。
- 约束与权衡：Arc 原子引用计数有开销，设置了「>1KB + 共享 ≥2 次」阈值，避免小数据过度工程化；Copy 类型 clone 直接禁止（clippy 也会警告）；热路径零 clone 是硬红线，冷路径决策顺序是强约束但允许合理例外（需注释说明）。

## 2026-10-03 规范重构 - AICHANGELOG 格式从表格迁移到语义化条目

- 背景/动机：参考 shell-scripting-rules.md 规范风格，旧版简单表格只罗列文件，无法让后续模型理解「为什么改」。语义化条目格式要求写出背景/动机、关键改动点、约束与权衡，可被直接读取复用。
- 关键改动点：CODING_STANDARD.md 全文重写为总则置顶 + 技术规范 + AI 工作流 + 检查清单的结构；AICHANGELOG.md 格式从表格改为语义化条目；两条记录同步迁移。
- 约束与权衡：同时迁移了 Phase 0（文档创建）和本次重构两条记录，确保历史完整可追溯。

## 2026-10-03 Phase 0 新增项目文档三件套

- 背景/动机：项目从零开始，必须先确立团队开发指令、编码规范、变更记录机制，后续迭代遵循既定规则而不是每轮重新讨论。
- 关键改动点：创建 PROMPT_TEMPLATE.md（团队迭代指令模板）、CODING_STANDARD.md（Rust 编码规范）、AICHANGELOG.md（变更记录初始化）。
- 约束与权衡：最初版 CODING_STANDARD 写了硬编码文件树，后续用户指出不应限制文件结构，改为只约束行为和质量。

## 2026-10-10 Phase 5 - SSH 会话（russh + 密码登录）+ 清理占位假会话

- 背景/动机：Phase 4 已接 Rust 真实会话数据，但新建主机仍是空壳、缺少远程连接能力。Phase 5 目标：新增 SSH tab，密码登录远程服务器，会话面板显示 SSH 主机并联动 ●/✕ 状态。同时清理 Phase 1 遗留的占位假会话（prod-web-01 等无真实连接的伪主机/伪会话），避免面板出现无法连接的幽灵条目。
- 关键改动点：后端新增 src/session/ssh.rs（russh 0.51 客户端，TCP 连接 → 密码认证 → 开 shell 通道 → 单 task 合并读/写/攒包/关闭；channel.split 为 read/write 半端，读端 wait() 入丢旧队列、写端 data/window_change 走 AsyncRead）；SessionHandle 改造为 master/child 改为 Option、新增 ssh_close_tx 关闭信号（kill_then_remove 兼容 SSH 关闭）；SessionManager 新增 ensure_ssh_host（status=connecting）/set_host_status；新增 create_ssh_session command（同步 handler，runtime.spawn 异步连接 task，立即返回，连接结果经 session-list 事件联动 connected/disconnected）。前端：TermTab 增 ssh 字段、TerminalCanvas 挂载时按 ssh 是否存在分流调 create_ssh_session/create_session、PaneView 透传 :ssh、SessionPanel 新建主机弹窗已含 IP/用户/密码/端口、sessionStore.createHost 按地址分流（SSH 开真实连接 tab、不再预置假 bash 会话）、applySessionList 同步 hostType/address/status。Cargo.toml 新增 russh = "^0.51"（依赖清单 CODING_STANDARD 2.3 预声明版本）。
- 约束与权衡：command handler 不 .await，异步连接 spawn 到注入的 tokio runtime，状态靠 session-list 事件驱动（符合 CODING_STANDARD 5.3）；SSH 复用与本地一致的 SessionHandle 抽象 + DropOldQueue（容量 256）+ TermState 批量攒包 16ms，前端 TerminalCanvas 零感知来源差异；密码仅本次连接使用、不落盘、日志禁止打印（安全第 11 条）；russh handler 接受所有主机密钥（开发态不做 known_hosts 校验，Phase 6 密钥管理再加钉固）；新增依赖按 CODING_STANDARD 2.4 在迭代说明点明（russh ^0.51，SSH 客户端唯一可行选择，活跃维护）。

## 2026-10-10 依赖升级：russh 0.62.4 + vite 7

- 背景/动机：用户询问 russh 能否升到 0.62.4、vite 能否升到 7。实测验证可行性并落地。
- 关键改动点：russh 0.51 → 0.62.4（Cargo.toml）；vite 5.3 → 7、@vitejs/plugin-vue 5 → 6（package.json）。russh 0.62 默认加密后端 aws-lc-rs 的 aws-lc-sys 需要 NASM（本机未装）→ 构建硬失败；改用 ring 后端（default-features=false, features=["flate2","ring","rsa"]），与 0.51 一致、纯编译无 NASM 依赖，ssh.rs 无需改动（现有 API 写法恰好兼容 0.62）。vite 7 需 Node ≥20.19，本机 Node v24.15.0 满足；plugin-vue 同步升 6。
- 约束与权衡：russh 改用 ring 而非上游默认 aws-lc-rs（取舍：放弃 aws-lc-rs 的 FIPS/性能特性，换取免 NASM 的构建环境兼容性；ring 覆盖 SSH 所需的 AES-GCM/ChaCha20-Poly1305 与 ECDSA/Ed25519/RSA 校验，功能完整）。若日后环境装了 NASM，可切回默认 aws-lc-rs 后端以贴近上游推荐。vite 7 升级未改任何源码/配置语义，仅依赖版本联动。

## 2026-10-10 终端文本选择（流式选区 + 选择即复制）

- 背景/动机：主窗体此前只能输入并显示执行结果，无法框选复制输出——这是终端基本能力。用户要求实现选择功能且性能尽可能好。
- 关键改动点：仅前端 `TerminalCanvas.vue`（纯 canvas 渲染，后端 TermSnapshot 已含完整 runs 文本，无需改 Rust）。选区状态存普通变量 `selection`（屏上行/列，禁入响应式）；高亮在 `draw()` 末尾叠加半透明矩形，**复用既有 rAF 绘制通道，零额外重绘**——拖拽时只 `dirty=true`，每帧至多一次重绘。复制仅在 `mouseup` 写一次剪贴板（「选择即复制」）。支持：拖拽区域选择、双击选词（按空白/制表符边界扩展）、三击选整行；行尾空白在复制时剔除；宽字符按 2 列正确换算。canvas 加 `user-select:none` 避免与浏览器原生选择冲突。
- 约束与权衡：复制文本直接拼接 runs（含空格），行内/行尾语义与常见终端一致。未引入鼠标自动滚屏（拖出视口边界不自动翻页），如需可后续补充。

## 2026-10-10 修复：选区随滚动粘内容（line_id 而非屏上行）

- 背景/动机：初版选区用屏上行/列，滚轮滚回看历史时高亮停在原屏幕位置、内容已变——用户反馈「选择完全不是同一内容」。需让高亮随内容移动。
- 关键改动点：`TerminalCanvas.vue` 选区锚点/焦点改用语义稳定的**内容行 line_id = 屏上行 - display_offset**（对齐后端 `build_snapshot` 的 `Line(window_top + row)`、`window_top = -display_offset`）。mousedown/mousemove/selectWord 记录 line_id；draw 高亮与 copySelection 均按 `line.row - display_offset` 反查当前可见行。手动滚动只滑动窗口、内容 line_id 恒定，故高亮与复制文本恒定粘在原内容上。
- 约束与权衡：line_id 基于 alacritty 的 Line 索引，对「手动滚回归看历史」完全稳定（已解决主诉）；对「终端持续输出自动下移」场景，Line 索引会随内容推入历史而整体偏移（与 xterm 在输出写入选区时清选区的边界一致），本实现不额外处理，仍由下次点击清除。性能 unaffected：仍复用 rAF + 仅标脏，零额外重绘。

## 2026-10-10 拖拽选择自动滚屏（出界翻页）

- 背景/动机：用户要求拖拽选择到视口顶/底边界外、屏幕外还有内容时，需自动滚动以延伸选区。
- 关键改动点：`TerminalCanvas.vue`：新增 `dragClientY` 记录拖拽中鼠标 clientY（window 级 mousemove 监听，可超出画布）；在既有 `loop()`（每帧 rAF）中，若 `selecting` 且鼠标在视口顶/底外，按出界像素算速度（1~8 行/帧，越远越快）累积 `pendingScroll` 并复用现有 `invoke("term_scroll")` IPC 合并通道（每帧至多一次），同时把选区焦点 `er` 设为滚动后视口边界行的 `line_id`（顶外=0-newOff，底外=rows-1-newOff），选区随内容自动延伸。滚动量基于当前 `snapshot.display_offset` 预测并 clamp 到 `[0, history_rows]`，到边界则停止滚动。
- 约束与权衡：自动滚屏仅在选择拖拽进行中生效（selecting=false 即停，不干扰普通滚动条/滚轮）；焦点用预测 offset 的边界行 line_id，与后端实际滚动量一致（边界 clamp 时 actual=0 不滚、焦点保持）。性能最优：滚动走既有 pendingScroll 合并（一帧一次 IPC），绘制仍由 dirty 驱动、零额外重绘循环。

</details>
