# 缺陷登记

已定位、待修复（或已修复待回归）的缺陷统一登记在本文件；本文件是缺陷的唯一事实源。修复时**直接在对应条目上标注**，不另开文档、不删除条目。

## 维护规则

| 动作 | 做法 |
| --- | --- |
| 登记新缺陷 | 按「条目模板」在「详情」追加，编号 `DEF-NN` 顺延；同步更新「索引」表 |
| 修复缺陷 | 原条目「状态」改 `已修复`，并在「修复记录」补写：根因确认结论、实际改动落点、逐条验收标准的验证结果（含需实机确认项）；`AICHANGELOG.md` 照常置顶记录（本文件记缺陷事实与修复标注，AICHANGELOG 记变更履历，两者都要） |
| 不修复 / 合并 | 「状态」改 `不修复` / `已合并`，理由写进「修复记录」，原文保留 |

- 状态取值：`待修复` / `复现中` / `修复中` / `已修复` / `不修复` / `已合并`。
- 优先级约定：P1 主流程错误优先修；P2 特定场景错误；P3 边缘失真可延后。
- 「涉及位置」的行号以登记日代码为基线；代码漂移后按函数 / 组件名重新定位，不追新行号。
- 排查工具：滚动 / resize / 光标类缺陷复现时先开诊断（config `enableDiagnostics`，产出 `cursor-trace.log`，含 `SNAP` / `RESIZE_GRID` / `RESIZE_HEAL` / `REPLY_WRITE` 等事件），对照事件序列定位触发链路。

## 条目模板

```markdown
### DEF-NN（优先级）一句话标题
- 状态：<待修复|复现中|修复中|已修复|不修复|已合并>
- 发现：<日期>（来源：用户报告 / 代码审读 / 探针）
- 影响范围：<开关、会话类型、场景>
- 涉及位置：<文件 + 函数（登记日行号）>
- 触发条件 / 复现步骤：…
- 实际 vs 预期：…
- 根因：…（置信度不足的子项明确标注「待探针确认」）
- 修复方向：…（只记方向，不写实现细节）
- 验收标准：AC1 / AC2 / …，每条可观察、可判定
- 修复记录：（修复后填写）
```

## 索引

| 编号 | 优先级 | 状态 | 现象摘要 | 主要涉及 |
| --- | --- | --- | --- | --- |
| DEF-01 | P1 | 已修复 | 未满屏回滚时提示符下方留白整片显示时间/行号 | `TerminalCanvas.vue`、`terminal/mod.rs` |
| DEF-02 | P1 | 已修复 | scrollback 满后新输出行时间戳永久冻结 | `terminal/mod.rs` |
| DEF-03 | P1 | 已修复 | 进 alt-screen 清空主屏历史行时间戳 | `terminal/mod.rs` |
| DEF-04 | P2 | 已修复 | 启动空白历史未清干净，刚开终端即可触发 DEF-01 | `terminal/mod.rs` |
| DEF-05 | P2 | 已修复 | 滚动多入口竞态、滚动条近底不吸附 | `TerminalCanvas.vue`、`session/mod.rs` |
| DEF-06 | P2 | 已修复 | resize/reflow 错位时间戳；回看历史时 resize 扰动视口 | `terminal/mod.rs` |
| DEF-07 | P2 | 已修复 | SSH resize 与字节解析时序与本地相反 | `session/ssh.rs` |
| DEF-08 | P3 | 已修复 | 编码切换重放后清屏点之后的时间戳被改写 | `terminal/mod.rs` |
| DEF-09 | P2 | 已修复 | 新建子标签「沿用当前目录」取值不稳：不跳/跳错、alt-screen 与嵌套 SSH 识别失败 | `paneStore.ts`、`PaneView.vue`、`TerminalCanvas.vue`、`termRegistry.ts` |
| DEF-10 | P2 | 已修复 | Alt+L 采用 cd 候选后回车丢失命令粗体（Enter 后路径/模糊改写使回显与登记文本不一致） | `TerminalCanvas.vue`、`termRegistry.ts` |
| DEF-11 | P2 | 已修复 | 非全屏 TUI（top）按 q 退出后折叠，输出末行漏在折叠提示外 | `TerminalCanvas.vue` |
| DEF-12 | P2 | 已修复 | top 里按 q 后执行命令，折叠该命令无反应（键击缓冲残留污染命令段文本） | `TerminalCanvas.vue` |
| DEF-13 | P2 | 已修复 | Linux 本地 bash 会话模糊 cd 基准目录失准，`cd R` 不命中 RustWork | `TerminalCanvas.vue` |
| DEF-14 | P2 | 已修复 | 文件穿梭只剩一个子标签时 × 无反应，无法关闭 | `dirCompareStore.ts`、`DirComparePanel.vue`、`PaneView.vue` |
| DEF-15 | P2 | 已修复 | 文件穿梭复制完成后目标侧列表不刷新，提示与目录内容不一致 | `dirCompareStore.ts`、`i18n`、`dir_compare.rs` |
| DEF-16 | P2 | 已修复 | 文件穿梭删除非空目录失败：提示目录不为空 | `local_fs.rs`、`sftp.rs`、`dirCompareStore.ts` |
| DEF-17 | P1 | 已修复 | 文件穿梭漏复制隐藏项与软链：隐藏文件被开关连带丢弃、软链一律跳过 | `dir_compare.rs`、`dirCompareStore.ts`、`i18n` |
| DEF-18 | P2 | 已修复 | SSH 会话按空格光标不前进：钩子回显过滤器把末尾空格无限期缓冲 | `session/ssh.rs` |
| DEF-19 | P2 | 已修复 | 多个子 tab 各自操作后切回 tab 1，光标停在最后提示符上方 3~4 行 | `TerminalCanvas.vue`、`PaneView.vue`、`terminal/mod.rs`、`session/local.rs` |
| DEF-20 | P3 | 已修复 | 多行提示符下最后一条命令的输出竖线多画到提示符首行，折叠时也会吞掉提示符首行 | `TerminalCanvas.vue` |
| DEF-21 | P2 | 已修复 | SSH 连接远端后提示符处泄漏注入的 `__mt_uid()` 钩子命令原文（readline 折行长行回显） | `session/ssh.rs` |
| DEF-22 | P2 | 已修复 | 输入 `clear`/`cls` 后内容已清但左侧竖线未重绘，出现很长的竖线或长度错位 | `TerminalCanvas.vue`、`terminal/mod.rs` |
| DEF-23 | P1 | 已修复 | 设置页退出侧栏时 `selectPanel` 与页面 watcher 相互覆盖 | `panelStore.ts` |
| DEF-24 | P2 | 已修复 | 设置/反馈页期间布局快捷键或标题栏按钮可展开侧栏，退出后被旧快照覆盖 | `panelStore.ts`、`TitleBar.vue` |
| DEF-25 | P2 | 已修复 | 拖拽非激活面板到另一侧时原侧栏被无条件收起 | `panelStore.ts` |
| DEF-26 | P2 | 已修复 | 跨 pane 拖 tab 到另一 pane 的 tab 上 drop 被吞掉无移动 | `PaneView.vue`、`paneStore.ts` |
| DEF-27 | P2 | 已修复 | 单 tab pane 上拆分或拖到自身边缘无分屏且终端重挂载 | `paneStore.ts` |
| DEF-28 | P2 | 已修复 | 侧栏切换面板后旧面板自绘滚动条 thumb/监听器泄漏并可能残留 | `SidePanel.vue`、`overlayScrollbar.ts` |
| DEF-29 | P2 | 已修复 | 侧栏双轴滚动容器只有竖向自绘滚动条，横向不可见也不可拖 | `SidePanel.vue` |
| DEF-30 | P2 | 已修复 | 标题栏全局 Ctrl+B 系列快捷键无输入框守卫，输入中触发布局切换 | `TitleBar.vue` |
| DEF-31 | P2 | 已修复 | 切换主标签主机后子标签栏溢出箭头状态不刷新 | `tabBarScroll.ts`、`PaneView.vue` |
| DEF-32 | P2 | 已修复 | 重启后丢失上次保存的非 sessions 侧栏面板，右栏常被关闭 | `panelStore.ts` |
| DEF-33 | P2 | 已修复 | 从标题栏应用菜单打开命令中心后关闭，焦点无法归还终端 | `CommandCenter.vue`、`TitleBar.vue` |
| DEF-34 | P2 | 已修复 | dock 拖拽缺少 pointercancel/lostpointercapture，状态与 ghost 卡死 | `ActivityBar.vue`、`SidePanel.vue`、`App.vue` |
| DEF-35 | P2 | 已修复 | StatusTips 淡出期间池变化/页面隐藏后提示透明可达 30 秒 | `StatusTips.vue` |
| DEF-36 | P3 | 已修复 | fastTooltip 目标元素被移除后气泡残留或显示在左上角 | `fastTooltip.ts` |
| DEF-37 | P3 | 已修复 | 状态栏编码/语言上弹菜单可同时打开并重叠 | `StatusBar.vue` |
| DEF-38 | P3 | 已修复 | 分屏条拖拽未跟踪 pointerId/buttons，全局监听无卸载清理 | `App.vue` |
| DEF-39 | P3 | 已修复 | 标题栏手动拖拽兜底在异步 reject 晚于松手时监听与 `.dragging` 泄漏 | `TitleBar.vue` |
| DEF-40 | P3 | 已修复 | 按住 Esc 自动重复会连续关闭多层 `v-esc-close` 弹窗 | `escClose.ts` |
| DEF-41 | P1 | 已修复 | 编辑凭据认证主机切回手动密码失效 | `NewHostDialog.vue`、`sessionStore.ts` |
| DEF-42 | P2 | 已修复 | SftpPanel 切 tab/并发导航时列表响应乱序覆盖 | `SftpPanel.vue` |
| DEF-43 | P2 | 已修复 | DirComparePanel 删除失败仍清空选择集且列表残留 | `DirComparePanel.vue`、`dirCompareStore.ts` |
| DEF-44 | P2 | 已修复 | UpdateDialog 多次检查更新响应乱序覆盖 | `UpdateDialog.vue` |
| DEF-45 | P2 | 已修复 | NewHostDialog 选择已存凭据异步结果乱序覆盖 | `NewHostDialog.vue` |
| DEF-46 | P2 | 已修复 | SshKeysPanel 二次编辑凭据异步乱序/覆盖新建弹窗 | `SshKeysPanel.vue` |
| DEF-47 | P2 | 已修复 | SshKeysPanel 生成/导入/凭据弹窗缺少防重复提交 | `SshKeysPanel.vue` |
| DEF-48 | P1 | 已修复 | 群发栏可重复触发，且异步返回后清空新输入（含 IPC 失败未捕获） | `BroadcastBar.vue` |
| DEF-49 | P2 | 已修复 | BroadcastTargetDialog 失效目标 key 残留导致计数/确认错乱 | `BroadcastTargetDialog.vue` |
| DEF-50 | P2 | 已修复 | SftpPanel 双击/上级/回起始目录失败后保留失败路径 | `SftpPanel.vue` |
| DEF-51 | P1 | 已修复 | 命令补全带前导空格时写入错误后缀并污染命令与历史 | `TerminalCanvas.vue` |
| DEF-52 | P2 | 已修复 | 围字/双宽字符的 ANSI 背景块只铺一半宽度 | `TerminalCanvas.vue` |
| DEF-53 | P2 | 已修复 | 右键菜单打开时按 Esc 同时向 shell 发送 ESC 并清空行缓冲 | `TerminalCanvas.vue` |
| DEF-54 | P2 | 已修复 | 开启「选择即复制」后双击/三击选词选区不复制 | `TerminalCanvas.vue` |
| DEF-55 | P2 | 已修复 | 命令群发输入框回车未过滤 IME 组字（待探针确认） | `BroadcastBar.vue` |
| DEF-56 | P3 | 已修复 | IME 上屏的密码不会标记 passwordTyped，Enter 可能被替换为已存凭据 | `TerminalCanvas.vue` |
| DEF-57 | P3 | 已修复 | Ctrl+A 全选漏掉最后一列 | `TerminalCanvas.vue` |
| DEF-58 | P3 | 已修复 | `eventCombo` 用 Shift 后的 `e.key`，配置 Shift+数字/标点组合永不命中 | `shortcuts.ts` |
| DEF-59 | P3 | 已修复 | 历史前缀树容量截断后，删除高频项不会回补候选 | `historyTrie.ts` |
| DEF-60 | P3 | 已修复 | Git 提交气泡功能区回车未过滤 IME 组字（待探针确认） | `GitAiToast.vue` |
| DEF-61 | P3 | 已修复 | 断线会话仍可被文件面板/拖拽写入路径 | `TerminalCanvas.vue` |
| DEF-62 | P1 | 已修复 | 编译输出视口停在历史上方或 IME 组字态时 Ctrl+C 无法中断程序 | `TerminalCanvas.vue` |
| DEF-63 | P2 | 已修复 | 输入队列满时 Ctrl+C 被丢新策略静默丢弃 | `session/mod.rs`、`local.rs`、`ssh.rs` |
| DEF-64 | P1 | 已修复 | 右键菜单打开时 Esc 被捕获消费导致 `composing` 复位失效后全键盘无响应 | `TerminalCanvas.vue` |
| DEF-65 | P2 | 已修复 | 无组字态下 `keyCode=229` 吞掉 Enter/Backspace/方向键等非空格按键 | `TerminalCanvas.vue` |
| DEF-66 | P2 | 已修复 | AI 模式下组字态 Ctrl+C 既不退出 AI 也不发中断 | `TerminalCanvas.vue` |
| DEF-67 | P2 | 已修复 | 右键菜单外点击关闭后未归还终端焦点，后续按键无响应 | `TerminalCanvas.vue` |
| DEF-68 | P3 | 已修复 | 自定义快捷键与 shell 键位冲突时对应终端按键永不送达 | `shortcutConflicts.ts`、`SettingsPage.vue`、`i18n.ts` |
| DEF-69 | P2 | 已修复（待实机确认） | 新建会话（「+」/双击标签栏空白/双击 tab）未复用上一个标签的目录 | `paneStore.ts`、`PaneView.vue`、`sessionStore.ts` |
| DEF-70 | P1 | 已修复（待实机确认） | 文件管理跟踪路径错乱后列不出文件，点「重新定位」也不重新获取 | `TerminalCanvas.vue`、`SftpPanel.vue` |

登记基线：2026-12-18，`dev` 分支工作区（DEF-19 涉及位置行号以 2026-12-24 工作区为基线；DEF-23 起以 2026-12-25 评审清单核对时的代码为基线，评审原文中重复出现的 F-01~F-12 编号按组区分，其中「群发栏重复触发」两条已合并为 DEF-48）。

---

## 详情

### DEF-01（P1）未满屏回滚时，提示符下方留白区整片显示时间戳/行号

- 状态：已修复
- 发现：2026-12-18（用户报告：「左侧显示时间偶发错乱，屏幕提示符下面一直到底端都显示出时间，滚动的时候触发，偶发」）
- 影响范围：开启 `showTimestamps` 或 `showLineNumbers` 的本地与 SSH 会话；本地 ConPTY 会话叠加 DEF-04 的放大面
- 涉及位置：
  - `frontend/src/components/TerminalCanvas.vue` `draw()` 的 `inputRow` 计算（基线 :1193-1223，inputRow :1199）
  - `src/terminal/mod.rs` `TermState::snapshot()` 第二阶段 `line_times` 同步（基线 :990-1027，`new_bottom` :1004）
- 触发条件 / 复现步骤：
  1. 开启「显示时间」。
  2. `clear` 后执行 1-2 条短命令（或新建终端）：保证 `history_size ≥ 1` 且提示符下方有大片留白（`cursor_y < rows-1`，即未满屏）。
  3. 向上滚动滚轮 1 格，使 `display_offset` 进入 `1..=rows-2-cursor_y` 区间（提示符仍在视口内、其下方至少一行留白可见）。
- 实际 vs 预期：
  - 实际：提示符下方直到视口底端的所有空白行都画出 `[HH:MM:SS]`（开着行号时同时显示行号）。
  - 预期：从未写入内容的屏幕留白行不显示时间/行号，无论视口是否在实时底部。
- 根因（前后端耦合，两半都成立，需一并修）：
  1. 后端把「当前屏全部 rows 行（含光标下方从未写入的留白）」都视作已产生行：`snapshot()` 以 `total = history_size + rows` 为上界给 `line_times[0..total-1]` 填非零时间。`display_offset == 0` 时这些非零值仅被前端 `line.row <= cursor_y` 遮住，并未归零。
  2. 前端把 `display_offset > 0` 无条件等同「视口内全是真实内容行」：`inputRow = display_offset > 0 ? rows - 1 : cursor_y` 放开下界。坐标约定以 `snapshot()` 的 `window_top` 推导为准：屏上行 `r` 显示 grid `Line(r - display_offset)`，故光标屏上行 = `cursor_y + display_offset`；当视口底行 `Line(rows-1-display_offset)` 仍在光标行之下时，光标下方留白行（line_no ≤ total，时间已填）进入视口被画出。
  - 满屏会话（`cursor_y == rows-1`）数学上不触发（视口底行必在光标行之上，可见的全是真实内容行）——这就是「偶发」的来源：只有未满屏（clear 后 / 短输出 / 刚拉高窗口 / DEF-04 残留空白历史）且滚动偏移落在上述区间时可见。
- 修复方向：
  - 前端：`inputRow` 统一为「光标在当前视口内的屏上行，滚出视口底时钳到底」——`Math.min(snapshot.rows - 1, snapshot.cursor_y + snapshot.display_offset)`。`offset=0` 时退化为现有行为；同时天然覆盖 6e3d02a 之前的回归（旧式 `cursor_y - display_offset` 量纲错乱导致「回看时仅顶部一段有行号」）。
  - 后端：打标上界改为「已写入内容行」——`new_bottom = history_size + cursor_y + 1`（光标行 line_no），光标下方留白行保持 0；光标下移 / 内容滚动推入历史时自然补标。
  - 注意：DEF-02 / DEF-03 与本条同源（`line_times` 与 grid 的同步模型缺陷），建议一次重构统一解决；`TerminalCanvas.vue` 中多处 `cursor_y - display_offset` 表达式与注释（基线 :97、:1332）符号与上述约定相反，均在 `display_offset === 0`（或 offset>0 即隐藏）分支内消费故未显性出错，触碰该区域时须以 `+` 约定为准并顺带校正注释。
- 验收标准：
  - AC1：`clear` 后短输出（未满屏）向上滚动 `1..=history_size` 行，提示符之下所有留白行无时间/行号；滚回底部（offset=0）行为不变。
  - AC2：满屏回滚（`history_size ≥ rows`）向上滚动任意偏移，整屏历史行号/时间正常，不回归「仅顶部一段」问题。
  - AC3：后端单测：rows=24 仅写入 3 行时，`snapshot()` 中 row 4..23 的 `timestamp == 0`；`display_offset=1..3` 时对应留白行仍为 0。
- 修复记录：
  - 根因确认：两半都成立。后端旧 `snapshot()` 以 `total = history_size + rows` 为上界给光标下方留白行也打了时间戳；前端 `inputRow = display_offset > 0 ? rows - 1 : cursor_y` 回看时无条件放开下界，让这些留白行进入视口后被画出。
  - 实际改动落点：`src/terminal/mod.rs` `snapshot()` 第二阶段把打标上界改为 `history_size + cursor_y + 1`（光标行 line_no），留白行保持 0；`frontend/src/components/TerminalCanvas.vue` `draw()` 的 `inputRow` 改为 `Math.min(rows-1, cursor_y + display_offset)`，按 `window_top` 推导的坐标约定统一实底/回看两种情形，并同步注释（原 `-` 号表述一并校正）。
  - 验证：AC3 由后端单测 `blank_lines_below_cursor_have_no_timestamp` 覆盖（rows 拉高后未满屏 + 回看 1..2 格，留白行 line_no 时间戳恒为 0），通过；AC1（clear 后短输出向上滚动）与 AC2（满屏回滚行号正常）需实机确认——检查点：开「显示时间」后 `clear` + 1~2 条短命令，上滚时提示符下方留白无时间/行号；满屏 `ls -l` 后上滚任意偏移，整屏历史行号/时间正常且不回归「仅顶部一段」。

- 状态：已修复
- 发现：2026-12-18（代码审读）
- 影响范围：输出总行数超过 `scrollbackLines + rows` 的长会话（本地与 SSH）；同时污染按 `mark.ts !== line.timestamp` 校验行身份的字符高亮（`TerminalCanvas.vue` 基线 :1241）
- 涉及位置：`src/terminal/mod.rs` `TermState::snapshot()` 第二阶段（基线 :995-1018）
- 触发条件：会话回滚达到配置上限后再产生任何新输出。
- 实际 vs 预期：
  - 实际：满回滚后所有新输出行复用历史时间戳，时间永久停在上限打满那一刻；隔数分钟执行的命令仍显示旧时间。
  - 预期：新输出行携带当前到达时间。
- 根因：`history_size` 被 `max_scroll_limit` 钳住后 `total = history_size + rows` 恒定 → `line_times.len() > total` 永假（不再 drain 头部）且 `new_bottom > prev_max_line_no` 永假（不再给新行打标）。grid 内部行随滚动旋转（ring buffer rotate），`line_times` 与内容的对应关系在满回滚后既不淘汰也不推进。
- 修复方向：放弃「以 `total` 长度差为判据」的同步模型；维护累计滚入历史的单调计数（或在 feed 前后对比绝对行推进量），满回滚后按推进量同步 drain 头部并给新行打标。与 DEF-01 / DEF-03 一并重构。
- 验收标准：
  - AC1：后端单测：history=20、rows=24，写入 100 行后再写入新行，最后一行 `timestamp` 为当前时间，早于它的行保持原值。
  - AC2：实机：满回滚会话静置数分钟后执行命令，新行时间正确。
- 修复记录：
  - 根因确认：`history_size` 被 `max_scroll_limit` 钳住后 `total` 恒定，`line_times.len() > total` 与 `new_bottom > prev_max_line_no` 永假，满回滚后既不淘汰也不打标；ring buffer 只 rotate，公开 API 不暴露推进行数。
  - 实际改动落点：`src/terminal/mod.rs` 新增 `pending_newlines`（`apply_bytes` 统计本批 `\n`，清屏帧与重放不计）；`snapshot()` 满回滚分支（`offset==0 && history_size>=上限`）以换行数为推进量近似：`line_times` 头部 drain k 行、末 k 行打当前时间，使时间戳随内容左移；`replaying` 标志使编码重放不触发该补偿。
  - 权衡：alacritty ring buffer 的 rotate 行数无公开 API，采用换行数近似——实时底部每个 `\n` 基本对应一行滚动，常规场景准确；自动换行（无 `\n`）的极少数行可能少打一行时间。
  - 验证：AC1 由单测 `full_scrollback_new_lines_get_fresh_timestamps` 覆盖（history=20、rows=24、写 100 行后再写 `FRESH`，末行时间戳晚于旧值、倒二行保留旧值），通过；AC2 需实机确认——检查点：满回滚会话静置数分钟后执行命令，新行显示当前到达时间。

- 状态：已修复
- 发现：2026-12-18（代码审读）
- 影响范围：有回滚历史的主屏会话进入 / 退出 alt-screen 的场景（本地与 SSH）
- 涉及位置：`src/terminal/mod.rs` `TermState::snapshot()`（基线 :965-1027，第二阶段未按 `is_alt` 分流）
- 触发条件：`history_size > 0` 时进入 alt-screen。
- 实际 vs 预期：
  - 实际：进入 alt 瞬间当前 grid 切为 inactive grid（`history_size == 0`）→ `total` 骤降为 rows → `drain` 清空主屏全部 `line_times`；退出 alt 后 history 恢复 → `resize(total, 0)` 全部填 0，历史时间戳永久丢失。
  - 预期：主屏历史行时间戳跨 alt-screen 进出保持不变。
- 根因：`snapshot()` 未按 `is_alt` 跳过第二阶段 `line_times` 同步；alt grid 与主 grid 共用同一份 `line_times`，而二者的 `total` 量纲完全不同。
- 修复方向：`is_alt` 时跳过 drain / resize / 打标，可见行 `timestamp` 一律回 0（前端 alt-screen 本就不画 gutter，无可见影响）；与 DEF-01 / DEF-02 一并重构。
- 验收标准：后端单测：产生历史 → feed `ESC[?1049h` → snapshot 断言 `line_times` 未被清空；feed `ESC[?1049l` 后历史行 `timestamp` 保持原值。
- 修复记录：
  - 根因确认：`snapshot()` 第二阶段未按 `is_alt` 分流，进 alt 时活动 grid 切为 `history_size==0` 的次屏，`total` 骤降触发 drain 清空主屏 `line_times`；退出后 `resize(total,0)` 全 0。
  - 实际改动落点：`src/terminal/mod.rs` `snapshot()` 第二阶段在 `is_alt` 时整体跳过同步、可见行时间戳保持 0（前端 alt 本就不画 gutter），并清零 `pending_newlines`；主屏 `line_times` / `prev_max_line_no` 跨 alt 进出原样保留。
  - 验证：AC 由单测 `alt_screen_keeps_primary_history_timestamps` 覆盖（产生历史 → `ESC[?1049h` 断言 `is_alt` 且 alt 期间时间戳为 0 → `ESC[?1049l` 断言历史行数与逐行时间戳不变），通过；无实机项。

- 状态：已修复
- 发现：2026-12-18（代码审读；判定收紧源自 c51e0cb）
- 影响范围：本地 ConPTY 会话（PowerShell / CMD / Git Bash / WSL）——SSH 会话无 ConPTY 启动清屏，不涉及
- 涉及位置：`src/terminal/mod.rs` `TermState::discard_startup_blank_history()`（基线 :740-772）
- 触发条件 / 复现步骤：ConPTY 启动帧 `ESC[2J` 与 shell 首段输出（提示符文本）落在同一输出包内到达（或启动产生 ≥2 行空白历史）；此时「整屏全空白」前置条件不成立，清理窗口被永久错过。复现：新建本地 shell tab，不输入任何内容，滚动条已出现（存在 1 行空白历史），向上滚动 1 格即触发 DEF-01（整屏下方冒时间）。
- 实际 vs 预期：
  - 实际：刚打开终端即有 1 行空白历史残留，构成 DEF-01 的最易触发面。
  - 预期：启动残留的纯空白历史不保留，滚动条不出现。
- 根因：`discard_startup_blank_history` 要求 `hist == 1` 且整屏全空白才清理；`ESC[2J` 与提示符同包到达时画面已有内容，条件永不满足。
- 修复方向：在「会话尚未收到非空白有效输出」的阶段（可用首帧有效内容标记）放宽为 `hist ≤ 2` 且被清行均为纯默认空白即清理；清理后依赖 snapshot 的长度差同步收敛 `line_times` / `prev_max_line_no`（需验证该自愈路径）。
- 验收标准：
  - AC1：后端单测：一次 feed `[2J + 提示符文本]` 后 `history_size == 0`。
  - AC2：实机：新建 PowerShell / CMD / Git Bash tab，不输入任何内容，滚动条不出现；向上滚动无任何空白历史露出。
- 修复记录：
  - 根因确认：`discard_startup_blank_history` 要求 `hist == 1` 且整屏全空白；`ESC[2J` 与提示符同包到达时可见区已有提示符文本，「整屏全空」永不成立，清理窗口被永久错过。
  - 实际改动落点：`src/terminal/mod.rs` 新增 `seen_real_output`（`apply_bytes` 以 `visible_text_len > 200` 区分启动提示符与真实命令输出）；`discard_startup_blank_history` 放宽为 `hist ≤ 2`、历史行纯默认空白、`offset==0` 且尚未收到真实输出，去掉「可见区全空」前置条件。清理后由 `snapshot()` 的 `total` 长度差同步 drain `line_times` / 下调 `prev_max` 自愈。
  - 权衡：以可见文本量 200 字节区分启动提示符与命令输出；极长多行提示符可能误判为真实输出而错过一次清理（仅保留一行空白历史，不影响其它正确性）。启动阶段清理会让行号前移，但此时行号尚未被命令粗体/搜索引用，且时间戳按 `total` 差同步收敛。
  - 验证：AC1 由单测 `startup_blank_history_cleared_with_prompt_in_same_frame` 覆盖（`ESC[2J` + 同包提示符 → `history_rows==0`、提示符保留、行号从 1 起），护栏由 `startup_cleanup_window_closes_after_real_output` 覆盖，均通过；AC2 需实机确认——检查点：新建 PowerShell / CMD / Git Bash tab 不输入任何内容，滚动条不出现、上滚无空白历史露出。

- 状态：已修复
- 发现：2026-12-18（代码审读）
- 影响范围：所有会话；主要后果是让视口停在 `display_offset = 1..N` 而用户以为已到底，使 DEF-01 的错乱画面持续可见且不自愈
- 涉及位置：
  - `frontend/src/components/TerminalCanvas.vue`：`onWheel`（基线 :3705-3734）、`scrollToTrackY`（:3756-3771）、`scrollToPrompt`（:2228-2237）、rAF `pendingScroll` 冲刷（:1407-1414）、`scrollbarThumb`（:855-866）
  - `src/session/mod.rs`：`term_scroll` / `term_scroll_to`（基线 :1350-1367）
- 触发条件 / 复现步骤：①拖动滚动条落点近底但差几像素松手；②回看历史中直接打字（`scroll_to(0)` 与在途 `term_scroll(+delta)` 竞争）；③触控板惯性滚动多滚/少滚几像素；④极矮窗口下拖滚动条。
- 实际 vs 预期：
  - 实际：①视口停在 offset=1..N（`target = round(history * (1-ratio))` 无近底吸附）；②后到的旧 `term_scroll(+delta)` 可覆盖先发的 `scroll_to(0)`（三个滚动入口均为 fire-and-forget invoke，Tauri command 并发抢 `term.lock()`，先后顺序不确定）；③微偏残留 offset 后，grid 在 `display_offset != 0` 时随新输出持续抬高 offset，视口不自动回底；④极矮窗口 `trackH = viewH - 24` 可为负（ratio 虽被 clamp，thumb 覆盖整条轨道，拖拽手感异常）。
  - 预期：近底操作收敛到 offset=0；滚动命令执行顺序确定。
- 修复方向：①`ratio ≥ 0.995`（或距底 ≤ 4px）吸附 `target = 0`；②滚动命令改走会话内有序通道（对齐 `input_rx` / `resize_rx` 的串行消费模型），保证 `scroll_to` 与相对滚动的次序；③`onWheel` 在 `history_rows === 0` 时短路不发 IPC；④`trackH ≤ 0` 保护。
- 验收标准：
  - AC1：实机：滚动条拖到底松手，诊断日志 `SNAP off=0`。
  - AC2：实机：回看历史中直接打字，视口回底且不被在途滚动拉回历史。
  - AC3：单测（有序通道落地后）：乱序 scroll / scroll_to 请求按提交序执行。
- 修复记录：
  - 根因确认：三个滚动入口均为 fire-and-forget invoke，Tauri command 并发抢 `term.lock()`，`scroll_to(0)` 可被在途相对滚动覆盖；滚动条 `target = round(history*(1-ratio))` 无近底吸附；`history_rows==0` 仍发 IPC；极矮窗口 `trackH = viewH - thumb.h` 可为负。
  - 实际改动落点：
    - 后端 `src/session/mod.rs`：新增 `ScrollRequest`（Delta/To），`SessionHandle` 加 `scroll_tx`，`term_scroll` / `term_scroll_to` 改为向同一 FIFO 通道投递；`src/session/local.rs` 与 `src/session/ssh.rs` 各建 `scroll_rx`，在主循环 select! 中按提交序逐个应用到 TermState。
    - 前端 `TerminalCanvas.vue`：`onWheel` 在无历史或已到底时短路不发 IPC；`scrollToPrompt` 回底前清空 `pendingScroll`；`scrollToTrackY` 近底吸附（`ratio≥0.995 → target=0`）并把 `trackH` clamp 到 ≥1；`scrollbarThumb` 轨道长度 clamp 到非负。
  - 权衡：滚动请求走 mpsc 通道（容量 64），满时 `try_send` 返回错误由前端 warn——极端高频滚轮可能丢一次请求，但不再产生竞态；滚动仍置 dirty 由 tick 统一推快照，不额外发事件。
  - 验证：AC3 由单测 `scroll_requests_execute_in_submission_order` 覆盖（Delta(5)→To(0)→Delta(2) 按序执行，最终 offset=2），通过；`cargo clippy` 零 warning、前端 build 通过。AC1/AC2 需实机确认——检查点：①滚动条拖到底松手，诊断日志 `SNAP off=0` 且视口贴底；②回看历史中直接打字，视口回底且不被在途滚轮拉回历史。

### DEF-06（P2）resize/reflow 错位 line_times；回看历史时 resize 扰动视口

- 状态：已修复（子项 1/3 为缓解，详见修复记录）
- 发现：2026-12-18（代码审读）
- 影响范围：回看历史或存在折行内容时改窗口尺寸（拖拽 / 最大化 / 开关侧栏 / Ctrl+滚轮缩放字号）；本地有 ConPTY 整屏重绘兜底，SSH 场景更脆
- 涉及位置：`src/terminal/mod.rs` `TermState::resize()`（基线 :396-430，SU 序列 :412）、`snapshot()` 第二阶段（:995-1002）；底层 `alacritty_terminal 0.24.2` `grid/resize.rs` 的 `grow_lines` / `shrink_lines` / `grow_columns` / `shrink_columns`
- 触发条件 / 分项与置信度：
  1. 【已确认·代码审读】`line_times` 仅按 `len` 与 `total` 差值做头部 drain / 尾部 resize，而 reflow 会合并 / 拆分行、`history_size` 增减并非「纯头部淘汰」→ resize 后可见行时间戳与行内容错位（与行号语义脱钩）。
  2. 【待探针确认】回看历史（`display_offset > 0`）时窗口变高：`grow_lines` 已执行 `display_offset.saturating_sub(lines_added)`，随后 `resize()` 喂入 `CSI pulled S` 会在 offset≠0 时把 offset 再 `+pulled`；`0 < from_history < lines_added` 时可能把错误行推入历史 / 顶部造出空白历史行（SSH 无 ConPTY 重绘兜底，风险更高）。
  3. 【已确认·代码审读】回看历史时窗口变宽（折行合并）→ `history_size` 变小并把 `display_offset` 钳回 ≤ 新历史 → 提示符被拉回视口内，直接落入 DEF-01 触发窗口。
- 实际 vs 预期：
  - 实际：resize 后时间戳整体错位行；SSH 场景回看历史中缩放可能出现空白历史行 / 视口跳变。
  - 预期：resize 后时间戳仍按内容行对齐；回看历史时 resize 不额外搬动视口。
- 修复方向：①`line_times` 同步与 grid 行身份解耦（与 DEF-01/02/03 同一重构）；②`resize()` 的 SU 回推仅在实时底部（offset==0）执行，offset>0 时跳过或先与用户确认交互语义；③先写探针（参照 `probe_reflow_dup` 写 `probe_resize_scrolled`）复现子项 2 后再定修复。
- 验收标准：按分项在修复立项时各自补充；子项 2 复现前不进入修复。
- 修复记录：
  - 子项2（先复现再修，已修）：探针 `resize_while_scrolled_does_not_double_advance_offset` 先复现——回看 offset=6 时把窗口从 4 行拉高到 8 行，grow_lines 应把 offset 调到 2，实际仍为 6。根因：`resize()` 的 SU 回推不区分 offset，回看时 grow_lines 已下调 offset，SU 再 `+pulled` 二次抬升，把错误行推入历史 / 顶部造出空白行。落点：`src/terminal/mod.rs` `resize()` 把 `pulled` 改为仅 `display_offset==0` 时计算，offset>0 时为 0；探针转为回归断言（after=2、顶部内容行仍在视口）通过。
  - 子项1（缓解，非完全解耦）：DEF-01/02/03 重构已让 `line_times` 按 `total` 长度差整体左移 / 右移，与 reflow 后 `line_no` 语义一致；但折行合并时「哪一行内容存活」无法从 alacritty 公开 API 追踪，合并行的时间戳可能取到邻近值，属已知边缘失真（降级为 P3）。
  - 子项3（由 DEF-01 修复缓解）：回看时窗口变宽使 `history_size` 减少、`display_offset` 被 alacritty 钳回，提示符可能进入视口；DEF-01 修复后留白行不再画时间/行号，视觉错乱已消除，视口钳制是 alacritty 合理行为予以保留。
  - 验证：`cargo test terminal::probe` 20 passed（含子项2回归探针）、`cargo clippy --all-targets --all-features -- -D warnings` 零 warning。需实机确认：回看历史时拖拽 / 最大化窗口，视口不跳到错误行、顶部不冒空白历史行；resize 后历史行号/时间无整片错位。

### DEF-07（P2）SSH 会话 resize 与字节解析时序与本地会话相反，cursor_y 与提示符行脱节

- 状态：已修复
- 发现：2026-12-18（代码审读）
- 影响范围：仅 SSH 会话
- 涉及位置：`src/session/ssh.rs` `session_task` 的 `resize_rx` 分支（基线 :1139-1143）与 16ms tick（:1145-1174）；对照 `src/session/local.rs` `term_task` 的正确时序（:954-990）
- 触发条件：SSH 会话收到 resize 的同时 / 紧前有在途远端输出（高频输出中拖拽窗口、开关侧栏、切 tab 后补 resize）。
- 实际 vs 预期：
  - 实际：`resize_rx` 分支不排空 `pty_out` 直接 `window_change` + `st.resize()`，且 tick 内先 `st.resize` 再 `pty_out.drain()`——与本地「先解析已缓冲字节（旧尺寸）→ 再 resize」的顺序铁律相反。旧尺寸输出按新尺寸解析 → 折行 / 光标错位 → 远端按错误 DSR 回执重画提示符，`cursor_y` 与真实提示符行脱节；此时即使 `display_offset == 0`，前端 `inputRow = cursor_y` 也会把提示符下方到 cursor_y 的空行全部画上时间（DEF-01 的另一触发面）。
  - 预期：与本地会话同一时序：tick 内先 drain 已缓冲字节，再 `window_change` + resize。
- 修复方向：对齐 `local.rs`：`resize_rx` 分支只投递，tick 内统一「drain → resize」，本地 / SSH 同构。
- 验收标准：
  - AC1：实机：SSH 会话高频输出（如 `cat` 大文件）中连续拖拽窗口，无光标漂移 / 多余提示符行。
  - AC2：顺序逻辑以单测覆盖（drain 与 resize 的相对次序断言）。
- 修复记录：
  - 根因确认：`resize_rx` 分支 await `window_change` 后立即 `st.resize()`，tick 内又先 `st.resize()` 再 `pty_out.drain()`，与本地「先解析已缓冲字节（旧尺寸）→ 再 resize」铁律相反；旧尺寸输出按新尺寸解析导致折行 / 光标错位。
  - 实际改动落点：`src/session/ssh.rs` 新增 `apply_buffered_and_resize`（先 feed 全部缓冲、后 resize），供主循环与单测共用；`resize_rx` 分支改为只发 `window_change` + 登记 `pending_resize`；tick 内 drain 两批（resize 前二次排空，覆盖 window_change 后到达的旧尺寸字节）后统一调用 helper 应用 resize。OSC 扫描与钩子回显剔除在两批 drain 间共用同一闭包，root 身份上报语义不变。
  - 验证：AC2 由单测 `ssh_output_is_fed_before_resize` 覆盖（旧尺寸 2 行下 feed 3 行 → history=2；反序先 resize 则 history=0，顺序可区分），通过；`cargo clippy --all-targets --all-features -- -D warnings` 零 warning。AC1 需实机确认——检查点：SSH 会话高频输出（如 `cat` 大文件）中连续拖拽窗口 / 开关侧栏，无光标漂移与多余提示符行。

### DEF-08（P3）编码切换重放后，清屏点之后行的时间戳被改写为重放时刻

- 状态：已修复
- 发现：2026-12-18（代码审读）
- 影响范围：输出量超 `RAW_REPLAY_LIMIT`（2MiB）后切编码、且重放序列含真清屏帧的会话
- 涉及位置：`src/terminal/mod.rs` `set_encoding()`（基线 :319-347）、`record_raw` / `raw_out`（:50-54、:643-652）、`reset_after_clear`（:806-813）
- 触发条件：切编码重放路径上命中 `is_clear_redraw`（或 UI 清屏序列进 parser）→ `reset_after_clear()` 清空 `line_times` / `prev_max` → 重放继续喂入的行在快照时被按「重放时刻」整体重新打标。
- 实际 vs 预期：
  - 实际：切编码后，原清屏点之后各行的到达时间全部变为「切换编码那一刻」，丢失原到达时间分布。
  - 预期：切编码只改变字符解码，不改变行时间语义。
- 修复方向：重放期间暂停 `line_times` 打标（重放专用标志），重放完成后按现存 grid 行数对齐，保持重放前各行原时间戳；仅对重放前已丢失（超出 2MiB 截断）的部分按既有「截断丢弃」语义处理。
- 备注：`discard_startup_blank_history` 的 `clear_history()` 不同步 `line_times` / `prev_max`——经 snapshot 的长度差同步可自愈，此处仅记录该时序依赖，不单独立项；后续重构 DEF-01/02/03 的同步模型时一并覆盖。
- 验收标准：后端单测：含清屏帧的输出流切编码前后，同一条内容的 `timestamp` 不变。
- 修复记录：
  - 根因确认：切编码重放路径命中 `is_clear_redraw` 时 `reset_after_clear()` 清空 `line_times` / `prev_max`，重放继续喂入的行按「切换编码那一刻」重新打标。
  - 实际改动落点：`src/terminal/mod.rs` 在 DEF-01/02/03 重构中新增 `replaying` 标志（`set_encoding` 重放期间置位）；本项让 `reset_after_clear()` 在重放期间保留 `line_times` / `prev_max`（`clear_history()` 照常执行以保证画面按新编码重绘正确），`apply_bytes` 重放期间不累加 `pending_newlines` 以免触发满回滚补偿；重放后由 `snapshot()` 按 `total` 差对齐行数。
  - 验证：AC 由单测 `encoding_switch_keeps_timestamps_across_clear_frame` 覆盖（含真清屏帧的输出流切 GBK 前后逐行 `timestamp` 一致、标记行 timestamp 不变），通过；无实机项。备注中的 `discard_startup_blank_history` 时序依赖已在 DEF-01/02 同步模型重构中覆盖。

### DEF-09（P2）新建子标签「沿用当前目录」取值不稳：取不到就回家目录、alt-screen 与嵌套 SSH 场景识别失败

- 状态：已修复（子项 3/4 为缓解，详见修复记录）
- 发现：2026-12-18（用户报告：「新打开的子 tab 自动跳转到同一主机当前激活 tab 的所在路径感觉有缺陷，偶发跳转不正确或不跳，好像我如果前一个会话打开了类似 opencode 交互的窗体，然后就识别不了了，或者二次 ssh 到其他主机好像也可能存在问题」）
- 影响范围：开启 `newTabInheritCwd`（默认 true）时，点「+」新建子标签的起始目录；右键「复制」与双击 tabbar 空白不受影响（前者沿用创建时 cwd，后者固定家目录）。Git Bash / WSL / SSH 全量依赖前端 cd 跟踪；cmd / PowerShell / pwsh 额外叠加 `session_cwd` 进程 cwd。
- 涉及位置（基线 2026-12-18）：
  - `frontend/src/components/PaneView.vue`：`createSubTab`（:265-284）、`prepareNewSubTab`（:246-256）
  - `frontend/src/stores/paneStore.ts`：`resolveLiveCwd`（:643-655）、`duplicateTab`（:667-696，cwdOverride 语义 :686）
  - `frontend/src/stores/termRegistry.ts`：`PEB_CWD_SHELLS`（:379）、`sessionCwd` Map 与 `setSessionCwd` / `getSessionCwd`（:382-393）
  - `frontend/src/components/TerminalCanvas.vue`：`rememberHistoryLine`（:3126-3156）、`extractCdTarget`（:2986-2994）、`advanceCdBase`（:3347-3379）、Enter 提交（:2480-2517）、`readInputSpan`（:1583-1611）
  - `src/session/mod.rs`：`process_cwd`（:84-102）、Tauri 命令 `session_cwd`（:1236-1241）；`src/session/local.rs`：`process_cwd` / `win_cwd`（:1078-1214）
- 触发条件 / 复现步骤（按子项）：
  1. 【已确认·代码审读】`cd` 走复合命令：在任意 shell 执行 `cd /some/path && <任意命令>`（`:`、管道、重定向、反引号同样），再点「+」。
  2. 【已确认·代码审读】cd 由非「用户手敲的独立 cd 行」触发：脚本内 `cd`、交互式 TUI（opencode 等 alt-screen 程序）内部切换、文件面板导航后再点「+」。
  3. 【待探针确认】cmd / PowerShell / pwsh 下先打开 opencode 类 TUI、退出（或未退出）后点「+」，对比此时 `session_cwd` 返回值与 `getSessionCwd` 值。
  4. 【待探针确认】本地 shell → SSH 到主机 A → 在 A 内再次 SSH 到主机 B（二次 SSH），在 B 里 `cd` 后点「+」，观察新 tab 连的是 A 还是 B、起始目录是哪台机器的路径。
- 实际 vs 预期：
  - 实际：偶发跳到家目录（「不跳」）、跳到上一次被跟踪的旧目录（「跳错」）；嵌套 SSH 时把 B 的路径传给连 A 的新 tab，路径在 A 不存在。
  - 预期：加号新建的 tab 起始目录等于点击那一刻源会话提示符所在的当前目录；取不到时行为明确（回退到源 tab 创建时 cwd 或明确告知用户），不静默回家。
- 根因（四个子项独立或叠加）：
  1. 【已确认】**取不到即回家，是「不跳」的直接来源**。`resolveLiveCwd` 末行 `return getSessionCwd(sid) || ""`；空串经 `duplicateTab` 的 `cwdOverride || undefined` 变成 `cwd: undefined`，后端 `spawn_local_session` 走 `default_shell_cwd()`（家目录）。这是 7f340bd / AICHANGELOG 2026-12-14 的明确设计取舍（「取不到一律回家目录，不回退旧目录」），但与用户「沿用当前路径」的预期冲突，且让所有跟踪盲区都表现为「不跳」。
  2. 【已确认】**cd 跟踪只认行首独立 cd 命令**。`extractCdTarget` 用 `/^(?:cd|chdir|pushd|set-location|sl)\b/` 匹配，且行内含分号、`&`、管道、重定向或反引号时整行放弃；`cd X && cmd` 这类最常见的复合写法永远不进 `sessionCwd`。Git Bash / WSL / SSH 完全依赖这条链路（进程 cwd 不随 chdir 变化，`sftp_cwd` 也只回远端 home），因此这些会话在复合 cd 后必然跳到旧目录或家目录。
  3. 【已确认机制，opencode 的具体表现待探针确认】**PEB 进程 cwd 无条件优先，且 alt-screen 下输入捕获与目录跟踪脱钩**。`resolveLiveCwd` 对 PEB_CWD_SHELLS 无条件优先 `session_cwd`（后端读 shell 进程 PEB / `/proc/<pid>/cwd`），只有 invoke 失败或空串才回退 `getSessionCwd`。而交互式 TUI 作为子进程运行：其内部目录切换不回写父 shell 的 PEB，也不产生能被 `extractCdTarget` 识别的独立 cd 行；同时 `rememberHistoryLine` / `markSubmittedCommand` 在 Enter 时被调用但不判断 `snapshot.is_alt`（`readInputSpan` 无 alt 守卫，读的是 TUI 画面而非 shell 提示符），`lineBuf` 会被 TUI 按键污染，后续真实 cd 的 `gridLine === lineBuf` / `startsWith` 校验失败而漏跟踪。两路目录都停在进入 TUI 前的值，表现为「识别不了」。
  4. 【待探针确认】**嵌套 SSH 的 sessionId/hostId 错配**。`resolveLiveCwd` 对 SSH 用 `getSessionCwd(sid)`（sid 是外层 tab 的会话），嵌套 SSH 中在 B 上的 cd 被记到 A 的 session 名下；`duplicateTab` 复制的却是 A 的 `hostId` / `ssh` 连接参数，于是新 tab 在 A 上尝试进入 B 的路径，失败后落家目录。`advanceCdBase` 对本地 `/mnt/...` 直接置空 `cdBaseDir`（:3357-3361），也会放大 WSL 场景的丢目录。
- 修复方向：
  - 统一「当前目录」真值源：PEB 进程 cwd 与前端 cd 跟踪冲突时，优先取「最近一次有效 cd 跟踪值」，并给 `sessionCwd` 加时间戳/来源标记；`session_cwd` 成功时只更正（不无条件覆盖）明显早于跟踪值的结果。若要根治 TUI 内部目录，需引入 OSC 7 目录上报（shell 集成），属新能力，另行立项。
  - `extractCdTarget` 放宽复合命令：从 `cd X && cmd` 中提取首个 cd 段；仅对无法确定语义的分隔符放弃，并补单测。
  - Enter / `rememberTypedText` 在 `snapshot.is_alt === true` 时跳过 `rememberHistoryLine` / `markSubmittedCommand`，TUI 期间不污染 `lineBuf`。
  - `resolveLiveCwd` 取不到时回退到 `tab.cwd`（源 tab 创建时目录）而不是空串/家目录，并在 UI/日志中说明；若坚持「回家」需用户确认该取舍。
  - 嵌套 SSH：目录按「会话 + 当前实际连接主机」联合记录（或在检测到 session 内二次 ssh 时重置/标记跟踪源），新 tab 的 cwd 与目标主机匹配后才能使用。
  - 修复必须保留双击空白固定家目录、右键复制沿用创建时 cwd 的既有语义。
- 验收标准：
  - AC1：`cd /tmp && echo ok` 后点「+」，新 tab 起始目录为 `/tmp`（不再是家目录/旧目录）；Git Bash / WSL / SSH 各测一遍。
  - AC2：完全没敲过 cd 的会话点「+」，新 tab 起始目录等于源 tab 当前提示符目录（PEB 类读进程 cwd；其余用可靠回退），不再静默回家。
  - AC3：打开 opencode 类 alt-screen TUI、在其中切换目录后退出/未退出点「+」，新 tab 目录与源会话提示符目录一致；TUI 期间的输入不进命令历史、`lineBuf` 不被污染。
  - AC4：本地 → SSH A → SSH B，在 B 里 cd 后点「+」，新 tab 连到 B 且起始目录为 B 中 cd 的目录；若产品上不支持解析嵌套 SSH，则行为为「明确回退到 A 的家目录且不报错」。
  - AC5：回归：双击 tabbar 空白仍固定家目录；右键「复制」仍沿用源 tab 创建时 cwd。
- 修复记录：
  - 子项1（取不到即回家，已修）：`paneStore.ts` `resolveLiveCwd` 末行由 `getSessionCwd(sid) || ""` 改为 `tracked?.path ?? tab.cwd ?? ""`，取不到时回退源 tab 创建时目录而非静默回家；`duplicateTab` 的 `cwdOverride` 语义不变，双击空白仍传 null（家目录）、右键复制仍省略第三参（沿用创建时 cwd）。
  - 子项2（复合 cd 不跟踪，已修）：`TerminalCanvas.vue` `extractCdTarget` 不再因 `&&` / `;` 整行放弃，而是按 `&&`/`;` 取首段识别 cd；管道 / 重定向 / 反引号仍放弃（子 shell 或语义不确定）。
  - 子项3（PEB 优先 + alt-screen 污染，已修/缓解）：`termRegistry.ts` `sessionCwd` 改存 `{ path, at }`，新增 `getSessionCwdInfo` / `clearSessionCwd`；`resolveLiveCwd` 仅在跟踪值陈旧（>2s）时才用 PEB 进程 cwd 更正，否则信任最近一次有效 cd；`readInputSpan` / `rememberHistoryLine` 在 `snapshot.is_alt` 时直接返回，TUI 期间不读画面、不记命令、不污染 `lineBuf`（`markSubmittedCommand` 原已有 alt 守卫）。TUI 内部自行切目录无法跟踪（需 OSC 7，另行立项），属残留限制。
  - 子项4（嵌套 SSH，缓解为明确回退）：`rememberHistoryLine` 检测到提交 `ssh <host>` 即 `clearSessionCwd`，旧外层主机目录不再沿用到内层；AC4 按缺陷文件允许取「明确回退到 A 的家目录且不报错」这一退化（前端无法可靠解析嵌套 SSH 目标主机）。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；沿用既有 `duplicateTab` 分支逻辑保证 AC5。AC1-AC4 需实机确认——检查点：①`cd /tmp && echo ok` 后点「+」落 `/tmp`（Git Bash/WSL/SSH 各测）；②没敲过 cd 的会话点「+」落源会话提示符目录、不回家；③opencode 类 TUI 期间输入不进历史、退出后点「+」目录一致；④本地→SSH A→SSH B 后在 B cd 再点「+」，明确回退到 A 的家目录且不报错。AC5：双击空白仍家目录、右键复制仍沿用创建时 cwd。

### DEF-10（P2）Alt+L 采用 cd 候选后回车丢失命令粗体

- 状态：已修复
- 发现：2026-12-18（用户报告：「我输入了cd  然后弹出提示，我输入alt+l 选择，都显示的粗体，在我输入回车之后，变成不是粗体了」）
- 影响范围：Windows 本地的 Git Bash / WSL / CMD / PowerShell 会话，候选文本被 Enter 后的跨平台路径改写（`planPathAdapt`）或模糊 cd（`cdFuzzyMatch`，默认关闭）改写的命令；其他平台/未触发改写的命令不受影响。
- 涉及位置：
  - `frontend/src/components/TerminalCanvas.vue`：`markSubmittedCommand`、`replaceSubmittedCommandMark`（新增）、`planPathAdapt`、`PathAdaptPlan`、`parseFuzzyCdArg`、`FuzzyCdPlan`、`planFuzzyCd`、Enter 提交分支
  - `frontend/src/stores/termRegistry.ts`：`removeCommandSpans`（新增）、`addCommandSpans`、`getCommandSpans`
- 触发条件 / 复现步骤：
  1. 在 Git Bash 输入 `cd ` 弹出历史候选（候选为 `cd E:\...` 这类 Windows 绝对路径），按 `Alt+L` 采用，当前行显示粗体；
  2. 按回车执行；
  3. 观察命令回显行（或上滚回看）是否仍为粗体。CMD/PowerShell 采用 `/c/...` 候选同理；开启 `cdFuzzyMatch` 后手敲 `cd <目录片段>` 命中改写同理。
- 实际 vs 预期：
  - 实际：采用后输入行显示粗体；回车执行、终端按改写后的命令回显后，该命令不再是粗体。
  - 预期：命令被执行并显示在终端中时仍为粗体。
- 根因（代码审读确认触发链路；用户当时选中的候选是否命中改写需实机确认）：输入阶段当前行粗体按 `lineBuf`（候选全文）+ 前缀匹配（`partial=true`）实时绘制，所以采用后能看到粗体。Enter 时旧实现先按改写前原文登记 `CommandSpan`，随后 `planPathAdapt` / `planFuzzyCd` 用退格改写参数并回车，最终回显文本与登记文本不一致；`drawCommandBold` 对已提交命令要求 `rowSubText(c0,c1)` 严格等于 `text`，不匹配即整段不画，粗体消失。
- 修复方向：登记粗体段时使用「改写后最终回显文本」；改写结果在提交时未知的（模糊 cd 异步解析）在命中后覆盖旧段；同时保持严格校验不变。
- 验收标准：
  - AC1：Git Bash 采用 `cd E:\...` 路径候选后回车，命令行为改写后的 `/e/...` 且整段保持粗体；CMD/PowerShell 采用 `/c/...` 候选回车同理。
  - AC2：开启 `cdFuzzyMatch` 手敲 `cd <目录片段>` 命中目录改写后，回显的真实目录命令保持粗体；未命中/超时按原文回车仍正常。
  - AC3：回归：普通候选（未改写）Alt+L + Enter、手输命令、历史上下键召回与连续切换历史命令的粗体不受影响。
  - AC4：长命令在终端列宽处折行时（含改写后长度变化）各折行段均按最终文本登记与绘制。
- 修复记录：
  - 根因确认：代码链路确认「Enter 后改写命令行参数」会导致旧登记原文与最终回显不一致，严格校验失败而丢失粗体；用户报告场景是否正是路径改写候选需按 AC1 实机核对。
  - 实际改动落点：
    - `TerminalCanvas.vue`：`PathAdaptPlan` / `FuzzyCdPlan` 增加 `finalText`，按实际写入 PTY 的退格后内容（原命令前缀 + 空格 + 新参数，保留 CMD `/d` 与含空白参数引号）生成最终回显文本；`markSubmittedCommand` 增加 `overrideText` 并返回定位信息（`SubmittedCommandMark`）；Enter 分支在算出 `pathPlan` 后登记，路径改写直接按 `finalText` 登记，模糊 cd 初始按原文登记、命中后由 `replaceSubmittedCommandMark` 移除旧段并按 `finalText` 重新登记。
    - `termRegistry.ts`：新增 `removeCommandSpans`，按旧原文切出的行号清除后再登记新段，避免折行残段重叠。
  - 权衡：`drawBoldRange` 的严格相等校验保留，作为行号复用/内容被改写后的安全阀；未新增依赖或 Rust 改动；模糊 cd 解析失败或超时仍发原文回车、保留原登记，不改变既有提交语义。
  - 验证：`npm.cmd --prefix ./frontend run build`（vue-tsc 零 error、vite 构建成功）通过；AC1-AC4 需实机确认——检查点：①Git Bash 输入 `cd ` 后 Alt+L 采用 `cd E:\...` 候选并回车，执行后命令行仍为粗体；②CMD/PowerShell 采用 `/c/...` 候选回车同理；③开启 `cdFuzzyMatch` 手敲 `cd <目录片段>` 回车命中改写后仍为粗体；④不触发改写的普通候选 Alt+L + Enter、手输命令、历史上下键连续切换与超宽折行命令粗体正常。

### DEF-11（P2）非全屏 TUI（top）按 q 退出后折叠最后一条命令，输出末行留在折叠提示外

- 状态：已修复
- 发现：2026-12-18（来源：用户报告，附截图）
- 影响范围：折叠功能；最后一条命令之前运行过非 alt-screen 的全屏类 TUI（如 `top` 在 TERM 不支持 alternate screen 的会话/SSH 远端），并在其中按过可打印键（如 `q` 退出）后立即折叠。
- 涉及位置：
  - `frontend/src/components/TerminalCanvas.vue`：`beginInput`（登记日 2516 行）、`handleSnapshotFoldTransitions`（登记日 1608 行）
- 触发条件 / 复现步骤：
  1. 在终端执行 `top`（非 alt-screen 形态，退出后最后一屏内容留在滚动区）；
  2. 在 top 里按 `q` 退出，回到 shell 提示符，不要输入任何命令；
  3. 折叠 `top` 这条命令，观察被隐藏区间的末尾。
- 实际 vs 预期：
  - 实际：`已折叠 N 行` 下方残留 top 输出的最后一行（如 `19 root rt … migration/0`），其余行正常折叠。
  - 预期：从命令行到提示符之上的所有 top 输出行全部折叠，折叠提示行下方直接是提示符。
- 根因：`top` 非全屏运行时光标停在它输出的末行。按 `q` 走可打印字符分支，`beginInput()` 只校验「在实时底部」就把该行登记为输入起点 `inputStartLineNo`；折叠收尾 `foldTailEndLine` 用 `inputStartLineNo - 1` 保护当前输入行，隐藏区间因此被截到末行之前，末行留在折叠提示外。alt-screen 进出也没有复位输入起点，次屏行号还会串到主屏。
- 修复方向：输入起点只在该行确实是提示符行时登记；alt-screen 进出时清空输入起点跟踪。
- 验收标准：
  - AC1：非全屏 `top` 里按 `q` 退出后不输入命令直接折叠，提示符上方所有输出行都被折叠，折叠提示行下方直接是提示符。
  - AC2：正常 shell 里输入自动折行的长命令时，折叠最后一条历史命令不会吞掉当前输入的首行（`foldTailEndLine` 保护仍有效）。
  - AC3：在 alt-screen TUI（如 opencode）里按键退出后折叠，行为与 AC1 一致，不受次屏行号影响。
  - AC4：回归：普通命令粗体、候选、历史召回与折叠/展开不受影响。
- 修复记录：
  - 根因确认：截图与代码链路一致——残留行正是 top 输出末行（光标所在行），`inputStartLineNo` 被该行污染后折叠收尾少折一行。
  - 实际改动落点：`TerminalCanvas.vue` `beginInput` 增加 `snap.is_alt` 与 `atPromptLine()` 判定（非提示符行的 TUI 按键不再登记输入起点）；`handleSnapshotFoldTransitions` 在 alt-screen 进出时调用 `resetInputTracking()`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error、vite build 成功）通过；AC1-AC4 需实机确认——检查点：①按复现步骤折叠后，提示符上方无残留输出行；②输入超宽命令（自动折行）后折叠上一条命令，当前输入首行不被折叠；③alt-screen TUI 按键退出后折叠正常；④普通命令粗体/候选/历史召回与折叠展开回归正常。

### DEF-12（P2）在非全屏 TUI 里按过键后，执行的下一条命令折叠无反应

- 状态：已修复
- 发现：2026-12-18（来源：用户报告）
- 影响范围：折叠功能；任意在本会话里按过可打印键的非 alt-screen 前台程序（`top`、`less`、`man` 的交互键等）之后执行的第一条及后续命令（缓冲在新提示符首个字符处重新累积，但污染前缀已在）。
- 涉及位置：
  - `frontend/src/components/TerminalCanvas.vue`：可打印字符分支的 `beginInput()` / `lineBuf += e.key`（登记日 3807 行）、`readInputSpan`（登记日 2641 行）、`markSubmittedCommand`（登记日 2590 行）、`groupHeaderValid` / `computeFoldLayout`（登记日 1082 / 1093 行）
- 触发条件 / 复现步骤：
  1. 执行 `top`（非 alt-screen 形态），在 top 里按 `q` 退出；
  2. 折叠刚执行的 `top`（正常折叠）；
  3. 执行 `ss`（输出较多），再折叠 `ss` 这条命令。
- 实际 vs 预期：
  - 实际：右键菜单「折叠当前命令」可点击但画面无任何变化；命令历史里该命令被记成 `qss`。启动后直接执行 `ss` 再折叠则正常。
  - 预期：`ss` 的输出被收拢为「└ 已折叠 N 行」，命令历史记录为 `ss`。
- 根因：可打印字符分支无条件把按键累加进 `lineBuf`（命令行键入缓冲）。`top` 里按 `q` 使缓冲残留 `q`；随后在提示符输入 `ss`，缓冲变为 `qss`。Enter 提交时 `readInputSpan()` 的①前缀校验（画面 `ss` 不以缓冲 `qss` 开头）与②锚点查找（画面找不到 `qss`）同时失败，`markSubmittedCommand` 退回按键缓冲文本，按 `qss` 在命令首字符处登记命令段。折叠时 `groupHeaderValid` 用 `rowSubText(sp.c0, sp.c1) !== sp.text` 校验命令头，画面是 `ss`、登记是 `qss` → 判为失效（行号复用/内容被改写），`computeFoldLayout` 走 `stale` 分支 `unfoldGroup` 静默取消折叠，视觉上就是「点了没反应」。DEF-11 只收紧了输入起点登记，没有处理同一按键对键入缓冲的污染。
- 修复方向：键入缓冲只在「确实是 shell 命令行输入」时写入——已有输入起点（同一条命令继续输入）或本次按键在提示符行建立了起点；前台程序/TUI 里的按键不再进入缓冲。
- 验收标准：
  - AC1：`top` → `q` 退出 → 折叠 top 正常 → 执行 `ss` → 折叠 ss 立即收拢为「└ 已折叠 N 行」。
  - AC2：启动后直接执行 `ss` 折叠仍正常（无回归）。
  - AC3：`top` 里按 `q` 后执行命令，命令历史记录为 `ss` 而非 `qss`。
  - AC4：回归：普通输入、Tab/shell 侧补全、方向键召回历史、IME 上屏的命令入库与粗体登记不变。
- 修复记录：
  - 根因确认：按复现链路推演，`q` 残留使登记文本与画面文本不一致，折叠在 `computeFoldLayout` 的 `stale` 分支被取消；用户确认「重启后仍复现」，排除旧构建因素，同时确认「启动后直接执行 ss 正常」，与缓冲仅在同会话按键后受污染一致。
  - 实际改动落点：`TerminalCanvas.vue` `beginInput` 改为返回布尔（是否属于命令行输入，含「已有起点」与「刚在提示符行建立起点」两种情况）；可打印字符分支改为 `if (beginInput()) { bufferStale = false; lineBuf += e.key; refreshSuggest(); }`，非提示符位置的按键不再写入键入缓冲。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error、vite build 成功）通过；AC1-AC4 需实机确认——检查点：①按复现步骤折叠 ss 立即收拢且折叠提示行下方直接是提示符；②新开终端直接跑 ss 折叠正常；③命令历史/候选里不再出现 `qss` 这类拼串；④Tab 补全、历史召回粗体、IME 中文输入入库正常。

### DEF-13（P2）Linux 本地 bash 会话模糊 cd 基准目录失准，`cd R` 匹配不到 RustWork

- 状态：已修复
- 发现：2026-12-20（来源：用户报告「我进入 Workspace 目录下，里面有 RustWork，我输入 cd R 回车没有进入 RustWork」，实际报 `bash: cd: R: 没有那个文件或目录`）
- 影响范围：开启 `cdFuzzyMatch`（用户配置已开启）的本地会话；Linux / macOS 上的 bash / zsh 等非 CMD / PowerShell shell——旧实现只对 cmd / powershell 取进程 cwd。SSH 会话与 Windows 的 Git Bash / WSL 仍走推算与 shell 类型限定，不在本次修复面。
- 涉及位置：`frontend/src/components/TerminalCanvas.vue`：`resolveCdBase`、新增 `IS_WIN`；`src/session/local.rs`：`process_cwd`（unix 分支已存在，读 `/proc/<pid>/cwd`）
- 触发条件 / 复现步骤：
  1. 新开本地 bash 标签，其 shell 实际起始目录与 `props.cwd` / `local_cwd()` 推算基准不一致（或先 `cd ~/Workspace` 这类含 `~` 的路径）；
  2. 进入目标目录的父目录（如 `/home/kermit/Workspace`）；
  3. 输入 `cd <目录首字母>` 回车。
- 实际 vs 预期：
  - 实际：bash 执行原始 `cd R`，报「没有那个文件或目录」；若推算基准恰有同字母目录（如 `myterm/resources`）则会跳进错误目录。
  - 预期：模糊匹配命中 `RustWork` 并改写为 `cd RustWork` 后回车。
- 根因：`resolveCdBase` 只在 `shellClass` 为 cmd / powershell 时调用 `session_cwd`，bash 完全依赖 `advanceCdBase` 的按键推算；推算中 `~` 按「会话起始目录」展开（shell 的 `~` 是 HOME）、`cd -` 固定回起始目录，且基准初值取 `props.cwd || local_cwd()` 未必等于 shell 实际起始目录。基准偏离后 `local_list` 列的是别处目录，`fuzzy_cd_pick` 无命中 → `planFuzzyCd` 返回 null → 发原文回车，表现为命令根本没生效。后端 `process_cwd` 的 unix 分支本已可读 `/proc/<pid>/cwd`，仅前端未调用。
- 修复方向：本地会话统一优先取进程真实 cwd，取不到再回退推算；Windows 的 Git Bash / WSL 因 PEB 返回 Windows 路径与 bash 视图不一致，保持按 shell 类型限定。
- 验收标准：
  - AC1：Linux 本地 bash 新标签 `cd Workspace` 后输入 `cd R` 回车，命中 `RustWork` 并进入。
  - AC2：`cd ~/Workspace` 后再 `cd R` 同样命中（不再依赖 `~` 推算）。
  - AC3：在 `myterm` 目录输入 `cd R` 进入 `resources`（真实 cwd 生效，而非报错）。
  - AC4：Windows CMD / PowerShell 模糊 cd 不回归；Git Bash / WSL 行为不变。
- 修复记录：
  - 根因确认：代码链路确认 bash 分支从不调用 `session_cwd`；用户现象「原文执行并报错」与「基准目录失准导致无命中、不改写」一致。
  - 实际改动落点：`TerminalCanvas.vue` 新增 `IS_WIN`（`navigator.platform`）；`resolveCdBase` 查询条件改为 `!!props.sessionId && !props.ssh && (!IS_WIN || cls === "cmd" || cls === "powershell")`，命中后直接以进程 cwd 为基准。
  - 权衡：每次 Enter 多一次 `session_cwd` IPC（原 cmd / powershell 已如此，Linux 读 `/proc` 开销极小）；SSH 远端 shell 无同步 cwd 查询，维持推算，属残留限制。
  - 验证：`npm --prefix ./frontend run build` 通过；AC1-AC4 需实机确认——检查点：①新标签 `cd Workspace` 后 `cd R` 进入 RustWork；②`cd ~/Workspace` 后 `cd R` 同样命中；③在 myterm 目录 `cd R` 进入 resources；④Windows CMD / PowerShell、Git Bash 行为不变。

### DEF-14（P2）文件穿梭只剩一个子标签时，× 点了没有反应

- 状态：已修复
- 发现：2026-12-20（来源：用户报告「文件穿梭的最后一个子tab无法关闭，应该改成和正常的会话tab行为一致」）
- 影响范围：文件穿梭面板的子标签条；任意子标签数量为 1 的情况（含刚打开面板、逐个关到只剩一个）。
- 涉及位置：`frontend/src/stores/dirCompareStore.ts`：`closeTab`；`frontend/src/components/DirComparePanel.vue`：`closeTab`、`defineEmits`；`frontend/src/components/PaneView.vue`：`<DirComparePanel>` 监听。
- 触发条件 / 复现步骤：
  1. 打开文件穿梭面板，使其只有一个子标签；
  2. 点击该子标签右侧的 ×。
- 实际 vs 预期：
  - 实际：画面无变化，子标签仍在，× 形同失效；用户只能去关整个「文件穿梭」主标签。
  - 预期：与会话标签一致——关掉最后一个即关掉容器，主标签关闭、窗格回退到其他标签或欢迎页。
- 根因：`dirCompareStore.closeTab` 把「关掉最后一个子标签」处理成「补一个空白标签」，`tabs` 长度恒 ≥1，被关的标签随即被空白标签顶替，视觉上等于没有关闭。
- 修复方向：关闭动作返回「是否为最后一个」，由面板通知 `PaneView` 复用会话标签的关闭路径；store 侧仍保留空白标签以维持「至少一个子标签」的不变量。
- 验收标准：
  - AC1：只剩一个子标签时点 ×，「文件穿梭」主标签关闭，窗格回退到其他标签，没有其他标签时回到欢迎页。
  - AC2：存在多个子标签时点 × 只关闭当前子标签，其余子标签与连接不受影响。
  - AC3：关闭后重新打开文件穿梭，显示空白子标签，不复用旧连接。
- 修复记录：
  - 根因确认：代码链路确认 `closeTab` 的「补空白标签」分支必然生效，`activeTabId` 也指向新空白标签，故 × 无可观察效果。
  - 实际改动落点：`dirCompareStore.closeTab` 返回 `closedLast`（`next.length === 0`），仍 `push(createTab())`；`DirComparePanel` 新增 `emit("close-panel")` 并在 `closedLast` 为真时抛出；`PaneView` 以 `@close-panel="closeTabAndSession(t)"` 复用会话标签关闭逻辑（含空窗格收缩与欢迎标签补位）。
  - 验证：`npm --prefix ./frontend run build` 通过（vue-tsc 零 error）；AC1-AC3 需实机确认——检查点：①只剩一个子标签点 ×，主标签消失且窗格回退正确；②多个子标签时逐个关闭只减当前项、连接正常回收；③重开面板为空白子标签。

### DEF-15（P2）文件穿梭复制完成后目标侧列表不刷新，成功提示与目录内容不一致

- 状态：已修复
- 发现：2026-12-20（用户报告：「文件穿梭，我选择了一个文件夹，同步到右侧，现在显示复制成功了，结果右侧显示没有更新，我实际进入到文件夹查看，发现只复制过去文件夹中的一个文件」）
- 影响范围：文件穿梭面板的任意穿梭/复制；目标侧正在显示该目录时必现（本机与远端目标都受影响）。
- 涉及位置：`frontend/src/stores/dirCompareStore.ts`：`shuttle`、`onDone`、`onError`、`browse`（基线 commit 4443a17）。
- 触发条件 / 复现步骤：
  1. 左右两栏各自选好端点并进入具体目录；
  2. 在源侧勾选一个目录（或若干文件），点中间穿梭按钮复制到另一侧；
  3. 观察目标侧列表与提示文案。
- 实际 vs 预期：
  - 实际：右下提示「已复制 N 个文件」，目标侧列表仍是复制前的内容；用户再手动进入同名目录，看到的内容与提示数量对不上。
  - 预期：复制结束（成功或失败）后目标侧列表自动重新列目录，提示与目录内容一致。
- 根因：`onDone` / `onError` 只更新 `progress` 与提示，从未重新列目标侧目录，目标侧条目仍是复制前的快照；用户再点开的往往是快照里的旧同名目录。「只复制了一个文件」的观感还叠加两点：同名冲突/非普通文件被后端计入 `skipped`，但完成提示只显示复制数、不显示跳过数（置信度：刷新缺失为确定根因；「一个文件」的计数差异待用户按新提示复测确认）。
- 修复方向：穿梭时记录目标侧、端点与目标路径；完成/失败事件回来后用 `keepNotice` 静默刷新目标侧；递归展开阶段跳过的软链/隐藏项计入完成事件 `skipped`，并在提示中显示跳过数量。
- 验收标准：
  - AC1：穿梭目录/文件后，目标侧列表自动出现新内容，无需手动回车或重新进入目录。
  - AC2：自动刷新不清空「已复制 N 个文件」提示。
  - AC3：存在跳过项（隐藏项、软链、同名冲突、非普通文件）时提示为「已复制 N 个文件，跳过 M 个（隐藏项、同名冲突或非普通文件）」。
  - AC4：传输失败时同样刷新目标侧，失败提示保持为常驻错误。
- 修复记录：
  - 根因确认：代码链路确认 `onDone` / `onError` 无任何列目录调用，`browse` 只在用户导航时触发；另外展开阶段跳过的隐藏/软链项未计入 `skipped`，完成提示无法解释「目录里还有文件却没复制」。
  - 实际改动落点：`dirCompareStore.ts` 新增 `TabRuntime.transferTarget`（目标侧/端点/路径），`shuttle` 写入、`onDone` / `onError` 通过 `refreshAfterTransfer` 调用 `browse(..., { keepNotice: true })`；`browse` 增加 `keepNotice` 选项；`i18n` 补 `dirCompare.shuttleDoneSkipped`（中/英）；`dir_compare.rs` 的 `ExpandedPaths` 新增 `skipped` 并把展开阶段的软链/隐藏项计入 `done.skipped`。
  - 附带：`src/dir_compare.rs` 补 `expand_dirs_collects_nested_local_files` 单测（临时目录覆盖顶层文件、子目录、隐藏文件与隐藏目录，验证隐藏开关开/关的收集结果与跳过计数），排除「目录展开只收到一个文件」的后端可能。
  - 验证：`cargo test dir_compare` 6 项通过；`cargo clippy --all-targets --all-features -- -D warnings` 通过；`npm --prefix ./frontend run build` 通过；AC1-AC4 需实机确认——检查点：①复制含子目录的文件夹后右栏立即出现新目录；②提示不消失；③隐藏文件/同名冲突被跳过时提示带跳过数；④断开远端制造失败后右栏仍刷新且错误提示常驻。
  - 后续变更：DEF-17 起隐藏项与软链不再被跳过（隐藏项始终复制、软链建链或实体化），本条目 AC3 中的「隐藏项」已由 DEF-17 取代，`shuttleDoneSkipped` 文案随之改为「悬空/成环链接或同名冲突」。

### DEF-16（P2）文件穿梭删除非空目录失败，提示「目录不为空」

- 状态：已修复
- 发现：2026-12-20（用户报告：「右侧选择后点击删除，提示删除失败，目录不为空需要递归删除」）
- 影响范围：文件穿梭面板的删除操作；选中的目录内只要含任意条目即失败（本机与远端目标都受影响）。
- 涉及位置：`src/local_fs.rs`：`local_remove`；`src/sftp.rs`：`sftp_remove`；`frontend/src/stores/dirCompareStore.ts`：`remove`（基线 commit 4443a17）。
- 触发条件 / 复现步骤：
  1. 在文件穿梭任一侧进入一个含文件/子目录的目录；
  2. 勾选其中某个目录，点中间删除按钮并确认；
  3. 观察提示与目录是否被删除。
- 实际 vs 预期：
  - 实际：提示「删除失败：删除目录失败（目录需为空）」，目录仍在。
  - 预期：目录连同其中的文件与子目录一起删除；确认弹窗提前说明这一点。
- 根因：`local_remove` 用 `fs::remove_dir`、`sftp_remove` 用 `remove_dir`，都只支持空目录；面板没有递归删除能力。
- 修复方向：删除命令增加 `recursive` 开关（默认关闭，保持文件管理面板「空目录才可删」语义）；文件穿梭传 `true`，本地走 `remove_dir_all`，远端递归「先删子项再删目录」，软链只删链接本身。
- 验收标准：
  - AC1：本机与远端两侧删除非空目录成功，删除后该条目从列表消失、重新进入确认已不存在。
  - AC2：文件管理面板（SFTP 面板）删除非空目录仍失败并提示目录需为空（原语义未被改变）。
  - AC3：目录内软链只删除链接本身，不跟随删除链接目标。
  - AC4：删除失败（无权限等）时提示常驻并显示具体原因。
- 修复记录：
  - 根因确认：两条删除命令都直接调用 `remove_dir`，无递归分支。
  - 实际改动落点：`local_remove(path, recursive: Option<bool>)` 改为 async，删除逻辑抽成 `remove_path` 并放入 `spawn_blocking`（`recursive=true` 用 `fs::remove_dir_all`）；`sftp_remove(session_id, path, recursive: Option<bool>)` 新增 `remove_remote_tree`（`read_dir` → 子项递归/删文件 → `remove_dir`）；`dirCompareStore.remove` 两个分支均传 `recursive: true`；确认文案改为「目录会连同其中的所有内容一起删除」；`local_fs.rs` 补 `local_remove_recursive_deletes_non_empty_directory` 单测（非递归失败、递归成功后目录不存在）。
  - 验证：`cargo test local_fs` 15 项与 `cargo test dir_compare` 6 项通过；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`npm --prefix ./frontend run build` 通过；AC1-AC4 需实机确认——检查点：①任一侧删除含子目录的目录成功且列表更新；②文件管理面板删除非空目录仍报「目录需为空」；③含软链的目录删除后链接目标保留；④只读目录删除失败时提示带系统原因。

### DEF-17（P1）文件穿梭漏复制隐藏项与软链

- 状态：已修复
- 发现：2026-12-20（用户报告：「隐藏文件或软链接的文件需要原样复制过去呀，如果系统一个是 linux 另一个是 windows 的时候，需要将软链接也复制过去，最差也得复制过去一个链接指向的实体文件呀」）
- 影响范围：文件穿梭面板的目录递归复制；源目录内含 `.` 开头/Windows 隐藏属性条目，或含软链（文件链、目录链）时结果不完整（本机与远端两侧均受影响）。
- 涉及位置：`src/dir_compare.rs`：`expand_dirs`、`transfer_one`、`run_transfer`（基线 commit 4443a17）。
- 触发条件 / 复现步骤：
  1. 源侧勾选一个含隐藏文件（如 `.env`）或软链的目录；
  2. 点中间穿梭按钮复制到另一侧；
  3. 对比目标目录内容。
- 实际 vs 预期：
  - 实际：隐藏项在「显示隐藏文件」关闭时被后端连同跳过；软链一律跳过，只在完成提示的 `skipped` 里留一个数字；指向目录的软链在顶层被选中时还会被当普通文件打开而报错。
  - 预期：隐藏项无论如何都复制（开关只管展示）；软链在同平台且目标端能建链时原样重建为软链，跨平台或建链不可用时退化为复制链接指向的实体内容（目录链递归整棵目录）；悬空/成环链接计跳过且不中断。
- 根因：`expand_dirs` 用 `include_hidden` 与 `entry.is_symlink` 两个条件直接 `continue`，没有任何建链或实体化分支；前端还把源侧显示开关当作 `includeHidden` 传给后端，把「是否显示」与「是否复制」耦合在一起。
- 修复方向：移除 `includeHidden`；`expand_dirs` 改为按目标端能力分两种软链模式（保留 / 实体化），隐藏项始终包含；新增软链探测、建链、冲突与回退链路；完成事件增加 `links`。
- 验收标准：
  - AC1：源目录内的隐藏文件与隐藏目录（含其中内容）无论显示开关如何都出现在目标侧。
  - AC2：同平台且目标端支持建链时，目标侧得到同名、同目标字符串的软链。
  - AC3：本机↔远端穿梭时软链落地为实体内容；指向目录的链接递归复制整棵目录。
  - AC4：目标端建链探测失败（权限/服务端不支持）时整批软链退化为实体复制。
  - AC5：悬空链接、成环或超过 16 层的链接链计入 `skipped`，不中断整批复制。
  - AC6：完成提示区分四种组合：仅文件、文件+软链、文件+跳过、文件+软链+跳过。
- 修复记录：
  - 根因确认：`expand_dirs` 中 `if entry.is_symlink || (!include_hidden && entry.hidden) { skipped += 1; continue; }`，无任何链接重建或实体化路径；`run_transfer` 把顶层 `rel_paths` 无条件当普通文件 push。
  - 实际改动落点：`dir_compare.rs` 新增 `LinkMode` / `LinkSpec` / `TransferEntry`、`link_mode_for`（同端同类 + 探测通过才保留）、`resolve_link_path` / `normalize_path_components`（字符串级消解 `..`）、`read_link_spec`、`collect_link_entry`、`probe_link_support`、`create_link` / `create_local_link`、`remove_existing`、`path_exists`、`confirm_overwrite`（抽出冲突决策）、`copy_content`（原 `transfer_one` 的内容复制分支）、`transfer_link`（建链失败按类型分流：文件链回退复制内容、目录链计跳过）；`expand_dirs` 同时接收 `rel_paths` 与 `dir_paths` 并按 LSTAT 重新分类顶层项，隐藏项无条件收集，`Follow` 模式下指向目录的链接把目标当子树继续展开（`MAX_LINK_DEPTH = 16` 打断成环）；`DirCompareTransferDone` 增加 `links`；`DirCompareTransferParams` 删除 `include_hidden`。
  - 前端：`dirCompareStore.ts` 移除 `includeHidden` 入参、`TransferDonePayload` 增加 `links`、新增 `transferDoneMessage` 四选一模板；`i18n` 中/英新增 `dirCompare.shuttleDoneLinks`、`dirCompare.shuttleDoneLinksSkipped` 并把 `shuttleDoneSkipped` 的括号说明改为「悬空/成环链接或同名冲突」。
  - 验证：`cargo test dir_compare` 7 项（Windows 上跳过 `#[cfg(unix)]` 的软链展开用例）通过；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`npm --prefix ./frontend run build` 通过；AC1-AC6 需实机确认——检查点：①关闭「显示隐藏文件」后穿梭含 `.env` 的目录，目标侧仍有该文件；②本机→本机穿梭软链后目标侧为链接且指向同一目标；③本机 Windows→Linux 主机穿梭软链后落地为实体文件/目录；④Linux 主机→本机 Windows 穿梭软链同上；⑤创建 `loop -> .` 后穿梭，任务完成不卡死且提示带跳过数；⑥四种提示组合分别出现。

### DEF-18（P2）SSH 会话按空格光标不前进：钩子回显过滤器把末尾空格无限期缓冲

- 状态：已修复
- 发现：2026-12-20（用户报告：「我输入了cd没有幽灵提示，继续输入空格，开始有幽灵提示，但是光标的位置感觉不太对，还跟cd连在一起呢」；随后：「输入一个空格之后，在cd后面还有一个闪烁的光标，在空格后面感觉还有一个不闪的光标」）
- 影响范围：默认开启 root 预警（`warnRoot: true`）时建立的全部 SSH 会话；敲空格后终端随即空闲的场景。表现为画布光标停在空格所在格（闪烁），提示层补画的光标（不闪）在其右侧一格；此前该现象表现为幽灵提示「粘在 cd 后面」。
- 涉及位置：`src/session/ssh.rs`：`HookEchoFilter::feed`、`ssh_session_task` 的 `prepare` 闭包（基线 commit 5e0b272）。
- 触发条件 / 复现步骤：
  1. 开启 root 预警（默认开启），SSH 连接一台 Linux 主机；
  2. 提示符处输入 `cd`，再按一次空格；
  3. 观察光标是否右移一格；此时输入 `Mu` 可见空格其实是生效的，但敲空格当下光标不动。
- 实际 vs 预期：
  - 实际：空格回显被过滤器挂起，终端状态里的光标停在 `d` 后面；幽灵提示按缓冲推算落在空格之后，于是同屏出现两枚光标（一闪烁一常亮）。
  - 预期：空格回显即时进入终端状态，光标前进一格；提示层补画的光标与之重合。
- 根因：`HookEchoFilter` 的匹配目标 `ROOT_HOOK_CMD` 以空格开头。`feed` 在未进入匹配时遇到与 `target[0]` 相同的字节（即任何空格）会置 `matched = 1` 且**不输出**，等下一个字节到达才判定失配、把空格补回。用户敲空格时远端只回显这一个空格、之后通道空闲，字节永远等不到后续输出 → 终端状态与快照都不前进；而 `remaining` 只有整段回显命中才递减，正常连接后仍有余量，过滤器长期处于匹配状态。空格本身不可见，用户感知为「光标没动」。
- 修复方向：给回显过滤加时间窗，窗口内保留跨包匹配能力，过期后一律直通并补回滞留前缀。
- 验收标准：
  - AC1：root 预警开启的 SSH 会话里，按空格后画布光标立即右移一格，不再出现两枚光标。
  - AC2：注入钩子的回显仍被剔除（连接瞬间不刷出注入命令原文）。
  - AC3：回显被拆包时仍能跨包剔除（窗口内）。
  - AC4：窗口过期瞬间若仍有滞留前缀，该前缀原样出现在输出里，不静默丢字节。
- 修复记录：
  - 根因确认：`HookEchoFilter` 字段 `target` 首字节为空格（`ROOT_HOOK_CMD` 以 `" __mt_uid(){"` 开头），`feed` 的 `else if b == self.target[0] { self.matched = 1; }` 分支不输出该字节，且无超时补齐机制。本地会话无此过滤器，故只在 SSH 复现。
  - 实际改动落点：`src/session/ssh.rs` 的 `HookEchoFilter` 新增 `until: Instant` 与 `WINDOW = 3s`（钩子在连接后约 120ms 注入，回显紧随其后，3s 覆盖慢链路）；`feed` 入口判断窗口过期时，先把 `matched` 滞留的前缀原样补回，再置 `remaining = 0` 直通。新增单测 `hook_echo_filter_passes_trailing_space_after_window`、`hook_echo_filter_flushes_pending_on_expiry`。
  - 配套前端：`TerminalCanvas.vue` 的提示层锚点改为「画面文本定位的已输入内容末尾」（`typedEndCol`），不再只信快照光标，回显落后时提示不会粘在已输入文字上（见 AICHANGELOG 同日条目）。
  - 验证：`cargo test session::ssh` 15 项通过（含 2 项新增）；`cargo clippy --all-targets --all-features -- -D warnings` 零警告；`cargo fmt --check` 通过；`npm --prefix ./frontend run build` 通过。AC1/AC2 需实机确认——检查点：①root 预警开启的 SSH 会话按空格光标立即右移、只出现一枚光标；②连接瞬间不出现注入钩子的命令原文；③连续输入 `cd Mu` 等字符回显正常、幽灵提示逐格右移。

### DEF-19（P2）多子 tab 操作后切回 tab 1，光标停在最后提示符上方 3~4 行

- 状态：已修复（2026-12-24）
- 发现：2026-12-24（来源：用户报告「多个子 tab 各自操作后切回子 tab 1，光标出现在最后提示符上方 3~4 行（错乱）」）
- 影响范围：同一窗格内存在多个子标签时；本地 ConPTY 会话（Git Bash 等）与 SSH 会话均需验证。后台 tab 保持挂载（`v-show` 隐藏不销毁），切回时暴露；开启折叠与未开启折叠均需覆盖。
- 涉及位置：
  - `frontend/src/components/PaneView.vue`：多 tab 模板 `v-show` 全挂载（:617-642）
  - `frontend/src/components/TerminalCanvas.vue`：`fitCanvas`（:683-743，隐藏态 `w<20||h<20` 提前 return、`changed` 判定、`sinceMount > 300`）、`scheduleResize`（:641-676）、`watch(() => props.active)`（:6660-6680，切回时默认 `sendResize=true` 重测）、`ResizeObserver`（:6494-6500）、`onWindowResize`（:6153-6155）、`onGlobalKeydown`（:5943-5953，每个已挂载实例都注册一份全局缩放）、字号/gutter 监听（:824-837）、`session-output` 监听（:6518-6588）、`handleSnapshotFoldTransitions`（:1937-1994）、`draw()` 光标绘制（:2762-2798）、`cursorScreenRow()`（:1721-1734）、非折叠 `inputRow` 坐标约定（:2529）
  - `src/terminal/mod.rs`：`TermState::resize`（:499-541）、`heal_resize_remnant`（:559-670）、`heal_cursor_desync`（:681-742）、`is_prompt_tail`（:85-87）、`take_dirty` 自愈强制推送（:975-1001）、`snapshot()`（:1036-1176）、`RESIZE_*` 常量（:30-37）、`TermSnapshot` 坐标注释（:1267）
  - `src/session/local.rs`：`term_task` tick 时序（:971-1084）
  - `src/session/mod.rs`：`SessionRegistry::resize` 同尺寸忽略（:188-212）
  - `src/session/ssh.rs`：SSH tick 的 `apply_buffered_and_resize` / 延迟 resize（:1199-1251，与 DEF-07 同源）
- 触发条件 / 复现步骤：
  1. 同一 pane 打开至少 2 个子 tab（优先本地 Git Bash），在 tab 1 留下提示符位于底部；
  2. 切到其他 tab 操作（执行命令、折叠输出、切换目录等）；期间若发生任一使 tab 1 本地几何或字号过期的变化更易触发：调整窗口尺寸、分屏/拖动分隔条、开关侧栏/面板、切换显示行号/时间、Ctrl+0/+/− 缩放；或 tab 1 后台持续有输出；
  3. 切回 tab 1，观察光标块位置。
  排查要求：复现前开启 `enableDiagnostics`，保留 `cursor-trace.log`，重点核对切回前后 `RESIZE_SENT` / `RESIZE_CMD` / `RESIZE_GRID` / `RESIZE_NOOP` / `SCREEN_AFTER_RESIZE` / `SCREEN_AFTER_REPAINT` / `RESIZE_HEAL_*` / `SNAP` / `REPLY_WRITE` 事件序列。
- 实际 vs 预期：
  - 实际：切回 tab 1 后光标块停在最后提示符所在行上方约 3~4 行（错乱），提示符末尾没有光标。
  - 预期：光标回到 tab 1 最后一个提示符末尾，切换子 tab 不改变会话光标位置。
- 根因（分已确认事实与待探针确认项）：
  1. 已确认（代码审读）：后台 tab 的 `TerminalCanvas` 持续运行，隐藏期间 `display:none` 使 `fitCanvas` 直接 return（:689），本地 `cols/rows` 不会随窗口/侧栏/分屏/字号/gutter 变化更新；切回时 `watch(active)` 以默认 `sendResize=true` 重测（:6676-6679），若 `changed=true` 且距挂载 >300ms，80ms 后下发 `resize_session`。后端 `resize()` 触发 ConPTY/远端 PTY 尺寸变更与整屏重绘，并打开 800ms 自愈窗口（`RESIZE_HEAL_WINDOW`）；Git Bash 的 readline 在 SIGWINCH + DSR 回执后重画提示符，是仓库已记录的「光标停在提示符上方」已知失败模式。
  2. 已确认（代码审读）：仓库已有的 `heal_cursor_desync`（:681-742）其 `tail_row - cur_row <= 4` 与「上方 3~4 行」数值吻合，但判定过严且只执行一次：光标行与下方最近非空行都必须**精确等于单个** `$`/`#`/`%`/`>`（`is_prompt_tail` :85-87），常见 Git Bash 整串提示符（如 `user@host MINGW64 ~ $`）不满足，直接 return 不自愈；且仅在 resize 后 800ms 窗口内、最后一次输出静默 ≥48ms 后由 `take_dirty` 强制推一帧执行一次（`heal_checked` :578），重绘输出晚到即永久错过。因此一旦脱节，会保持错位直到下次 resize。
  3. 待探针确认（主候选触发链）：切回 tab 1 触发的 `resize_session` → PTY 重绘 → 后端 grid 光标落后于提示符 3~4 行，且因上述自愈条件不满足而未被纠正。若 `cursor-trace.log` 出现 `RESIZE_SENT`/`RESIZE_CMD`（非 `RESIZE_NOOP`）→ `RESIZE_GRID` → `SCREEN_AFTER_RESIZE`/`SCREEN_AFTER_REPAINT`，随后无 `RESIZE_HEAL_CURSOR`，或 `SNAP` 中 `cy` 比末行提示符小 3~4 行，即可定案。
  4. 待探针确认（次候选）：若日志全程无任何 resize/heal 事件且 `SNAP` 的 `cy` 与画面提示符一致，则排除后端 grid 脱节，转而核查前端折叠视图映射（`cursorScreenRow` / `virtOfLine` / `foldViewTop` 与 `rows` 是否临时不一致）或 `cursor_y` 与 `lines.row` 其他来源；当前审读未发现折叠态能单独稳定产生「上方 3~4 行」的必然路径（离开底部时 `cursorScreenRow` 返回 -1 不绘制，几何变化会取消折叠），暂列待确认。SSH 会话按 `session/ssh.rs` 的延迟 resize 路径单独对照日志。
  5. 附带发现（相关隐患，待确认是否参与本现象）：非折叠光标坐标 `snapshot.cursor_y - snapshot.display_offset`（:2767、`cursorScreenRow` :1732，前端字段注释 :112 与后端 `TermSnapshot` 注释 :1267 同）与后端真实约定「屏上行 = `cursor_y + display_offset`」（`inputRow` :2529 与 DEF-01 已确认）符号相反；目前被 `cursorVisible = display_offset === 0`（:2770）掩盖，但 `inputStartRow` / `readInputSpan` / `syncLineBufFromGrid` / `markSubmittedCommand`（:2960、:3072、:3123、:3038）同样使用减号，回看历史时输入跟踪行号可能取错。
- 修复方向：
  - 触发侧：避免切 tab 时用隐藏期间过期的本地几何对 PTY 发冗余 resize（隐藏期间记录真实容器尺寸/字号变化，或切回仅在真实尺寸确有变化时同步）；收敛全局缩放/gutter 配置在隐藏 tab 上的副作用，防止切回触发 SIGWINCH。
  - 自愈侧：放宽 `heal_cursor_desync` 对真实提示符文本的识别（识别带路径/主机名的提示符末尾而非仅单字符），在窗口内允许重试，不只依赖一次 800ms 判定；从根上消除后端 grid 光标与画面提示符脱节。
  - 顺带校正非折叠光标与输入跟踪的 `display_offset` 坐标符号（`+` 约定），并同步注释。
- 验收标准：
  - AC1：同一 pane 开 2~3 个子 tab，在其他 tab 正常操作（运行命令、折叠、切换）后切回 tab 1，光标始终停在 tab 1 最后提示符末尾；连续往返 5 次无漂移、不出现光标在提示符上方 3~4 行。
  - AC2：在 tab 2 活动期间改变窗口尺寸/侧栏/分屏比例/字号/行号开关后再切回 tab 1，光标与提示符对齐（不发生脱节，或脱节被自愈回到提示符末尾）。
  - AC3：开启 `enableDiagnostics` 复现后，`cursor-trace.log` 能定位触发事件；修复后切 tab 在几何未变时不再出现 `RESIZE_CMD`/`RESIZE_GRID`，出现 resize 时也必有对齐结果。
  - AC4：本地 Git Bash / CMD / PowerShell 与 SSH 会话均不出现该现象；不回归 DEF-01（回看历史留白行号/时间）、DEF-06（回看 resize 视口）、DEF-07（SSH resize 时序）。
  - AC5：折叠视图下切回 tab 行为正确：实时底部光标位置准确，非实时底部按既有规则不绘制，不出现错位光标。
- 修复记录：
  - 根因确认：代码审读与单测复现确认主链为候选 1+2+5：① 隐藏 tab 期间 `fitCanvas` 对 `display:none` 零尺寸直接 return，本地 `cols/rows` 不更新；切回激活时按过期几何 net 变化发 `resize_session`，后端 resize 打开 800ms 自愈窗口并触发 PTY/readline 重绘；② `heal_cursor_desync` 只认单字符 `$`/`#`/`%`/`>`，无法识别完整 Git Bash / PowerShell / CMD 提示符，且 `heal_checked` 在窗口内只置一次、晚到的重绘帧静默后不再强制推帧重试；③ 非折叠光标与输入跟踪使用 `cursor_y - display_offset`，与后端真实约定 `+` 相反。候选 3 的探针日志因现场未保留未定案；候选 4 折叠路径审读未发现独立稳定触发链，维持不处理；本次两侧修复覆盖上述已确认链路。
  - 实际改动落点（`src/terminal/mod.rs`）：新增 `prompt_tail_char` / `looks_like_windows_path` / `is_prompt_line`（单字符提示符尾 + 完整 Git Bash/WSL、PowerShell `PS C:\...>`、CMD `C:\...>`、`[user@host ...]` 提示符，拒绝 `echo $`、`if (a >` 等普通输出）与 `screen_row_used_cols`（按显示列定位提示符末尾，兼容宽字符）；`heal_resize_remnant` 场景 2 按同尾字符匹配旧提示符残影，入口统一跳过回看历史（`display_offset != 0`）与 alt-screen 并标记已判定避免反复强制推帧，`heal_cursor_desync` 支持完整提示符、同尾字符兼容（旧位置单字符 `$` / 新位置完整提示符）与显示列定位；`apply_bytes` 收到新输出复位 `heal_checked`，窗口内晚到帧静默后由 `take_dirty` 再强制推一帧重试；修正 `TermSnapshot.cursor_y` 注释为 `y = cursor_y + display_offset`；新增 6 个单测 `prompt_line_detection_covers_common_shells_without_matching_output`、`heal_cursor_desync_moves_cursor_to_full_gitbash_prompt`、`heal_cursor_desync_covers_powershell_and_cmd_prompts`、`heal_cursor_desync_retries_after_late_output_within_window`、`heal_prompt_tail_remnant_clears_single_tail_above_full_prompt`、`heal_cursor_desync_ignores_real_output_scrolled_alt_expired_and_far`。
  - 实际改动落点（`frontend/src/components/TerminalCanvas.vue`）：非折叠光标与输入跟踪的 `cursor_y - display_offset` 全部校正为 `cursor_y + display_offset`（`cursorScreenRow`、`draw`、`beginInput`、`markSubmittedCommand`、`readInputSpan`、`syncLineBufFromGrid`、`updateHintPos`、Enter 分支与 `TermSnapshot` 字段注释），与 `snapshot.lines` 窗口行号映射同源；隐藏 tab 在 `applyZoom` 仅更新字号度量、零尺寸 `fitCanvas` 直接跳过不提前发 resize，切回激活时以本地 `cols/rows` 与真实几何做一次净比较，几何未变不发 `resize_session`；修正 `FIT changed` 诊断日志输出旧值（`prevCols/prevRows`）。
  - AC 验证结果：
    - AC1：单测 `heal_cursor_desync_moves_cursor_to_full_gitbash_prompt` / `heal_cursor_desync_covers_powershell_and_cmd_prompts` 验证完整提示符脱节（光标在上方 4 行）清残影并回到末行末尾；连续 5 次往返需实机确认。
    - AC2：单测 `heal_cursor_desync_retries_after_late_output_within_window` / `heal_prompt_tail_remnant_clears_single_tail_above_full_prompt` 覆盖窗口内晚到重绘帧重试与单字符残影清理；隐藏 tab 尺寸/字号/gutter 变化后切回的净比较由前端构建校验，实机需确认。
    - AC3：隐藏 tab 零尺寸跳过测量、激活时仅净变化才 `scheduleResize`，几何未变不发 `resize_session`；未见实机 `cursor-trace.log`，实机确认切 tab 日志不出现多余 `RESIZE_CMD`/`RESIZE_GRID` 且出现 resize 时终态对齐。
    - AC4：单测 `prompt_line_detection_covers_common_shells_without_matching_output` 与 `heal_cursor_desync_ignores_real_output_scrolled_alt_expired_and_far` 验证普通输出、窗口过期、回看历史、alt-screen、超距均不误清理/误移光标且不持续强制推帧；回归 DEF-01/06/07 由全量单测与既有逻辑未改保障，本地各 shell 与 SSH 需实机确认。
    - AC5：折叠态 `cursorScreenRow` 与 `handleSnapshotFoldTransitions` 既有路径未改；全量前端 `vue-tsc` 通过，折叠切回实时底部/非实时底部行为需实机确认。
  - 验证命令：`cargo fmt --all -- --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`（零 warning）、`cargo test --no-default-features`（156 passed / 0 failed / 3 ignored，含新增 6 项）、`npm --prefix ./frontend run build`（vue-tsc 零 error）均通过。
  - 需实机确认检查点：① 同 pane 开 2~3 个子 tab 往返操作 5 次，tab 1 光标始终在最后提示符末尾；② tab 2 活动期间改窗口/侧栏/分屏/字号/行号后切回，光标对齐或自愈；③ 开 `enableDiagnostics` 切 tab 且几何未变时日志无 `RESIZE_CMD`/`RESIZE_GRID`；④ 本地 Git Bash/CMD/PowerShell 与 SSH 会话均无该现象且 DEF-01/06/07 不回归；⑤ 折叠视图实时底部光标准确、非实时底部不绘制光标。

### DEF-20（P3）多行提示符下最后一条命令输出竖线长度错误

- 状态：已修复（2026-12-24）
- 发现：2026-12-24（来源：用户报告折叠树形风格左侧输出竖线长度异常，附 Git Bash 截图）
- 影响范围：未开启折叠或开启折叠均受影响，使用双行提示符（如 Git Bash 默认 `user@host UCRT64 /path` + 下一行 `$`）时，最后一条命令的输出竖线会多画一行到当前提示符首行；折叠最后一条命令时隐藏区也会包含提示符首行。
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` 的 `foldTailEndLine`（最后一条命令输出/隐藏区间终点）、`drawLineMarker` 输出行竖线绘制、`computeFoldLayout` / `outputRangeOfGroup` 调用方。
- 根因确认：最后一条命令输出区间终点使用 `foldTailEndLine(cursorLn)`，只做了 `cursorLn - 1` 与 `inputStartLineNo - 1` 保护；对于双行提示符，光标在第二行 `$` 时 `cursorLn - 1` 正好指向提示符首行，该行被当作上一条命令的输出（未输入时 `inputStartLineNo` 为 -1），导致竖线画到提示符首行、折叠隐藏到提示符首行。诊断日志只记录 resize/光标事件且本机 `~/.myterm/cursor-trace.log` 为 2026-12-16 旧日志，本问题为纯前端折叠区间计算，不依赖日志。
- 修复记录：
  - 实际改动落点：`TerminalCanvas.vue` 新增 `looksLikePromptHeader`（识别 `user@host` + 环境/路径、`PS C:\...`、`[user@host ...]` 等双行提示符首行）与 `promptHeaderStartAbove`（在当前提示符输入行/输入起点上方按 `wrapped` 链向上拼接判定提示符首行）；`foldTailEndLine` 在原有输入起点保护基础上再排除提示符首行（支持提示符首行自动折行）。
  - 验证：`npm --prefix ./frontend run build`（`vue-tsc` 零 error）通过。需实机确认：① Git Bash 双行提示符执行 `ls` 后，最后一条命令左侧竖线止于输出最后一行，不再画到新提示符首行；② 折叠该命令时不吞掉提示符首行，展开后显示完整；③ 单行提示符（PowerShell/CMD/一行 bash）与其他命令块竖线长度保持正常；④ 长命令/长提示符自动折行时竖线与折叠区间无少画或错折。

### DEF-21（P2）SSH 连接后提示符处泄漏注入的 `__mt_uid()` 钩子命令原文

- 状态：已修复（2026-12-24）
- 发现：2026-12-24（来源：用户报告「通过 SSH 连接远程的红帽机器，连接成功之后提示符后显示出了注入的 `__mt_uid()` 函数的内容」）
- 影响范围：默认开启 root 预警（`warnRoot: true`）时新建的 SSH 会话；远端 shell（bash / zsh readline）回显时长命令超过终端列宽或回显被折行处理。本地会话不注入钩子，故只在 SSH 复现。
- 涉及位置：`src/session/ssh.rs` 的 `HookEchoFilter::feed`（基线 commit `979f042` 附近）。
- 触发条件 / 复现步骤：
  1. 保持默认开启 root 预警，通过 SSH 连接一台远端 Linux 主机（提示符已就绪或登录启动较慢均可）；
  2. 观察连接完成后的提示符区域，是否出现 `__mt_uid(){ [ "${UID:-0}" -eq 0 ] && printf ...` 原文；
  3. 本地可用 GNU bash 在伪终端中注入同一 `ROOT_HOOK_CMD`（`script` 捕获原始字节）复核。
- 实际 vs 预期：
  - 实际：注入钩子命令的原文被回显在终端提示符处，过滤失效。
  - 预期：连接瞬间不显示注入命令原文；提示符与后续输出正常，无残留空白行。
- 根因：`HookEchoFilter` 只按 `ROOT_HOOK_CMD` 连续原始字节匹配；远端 readline 回显超过终端列宽的长行时，会在折行处插入 `\r` 并在新行重印该行末字符（本地复现捕获形如 `...printf\rf ... fi\ri\r\n`），字节序列不再连续，过滤器失配后把已缓冲前缀与折行噪声原样放行，整段函数原文显示在提示符处。
- 修复方向：匹配时识别并跳过 readline 折行噪声（`\r` + 重印末字符）而不推进匹配进度；失配时原样回放已缓冲的原始字节；完整命中后同样吞掉末尾折行残留与行尾。
- 验收标准：
  - AC1：root 预警开启的 SSH 连接完成后，提示符处不出现 `__mt_uid` 函数原文或残片；提示符正常显示。
  - AC2：不同终端列宽（长命令折成多行）下都完整剔除回显；回显被拆到多个 PTY 包时同样成立。
  - AC3：普通输出中偶然以空格开头、含折行符/换行、或与目标前缀部分相同的正文原样显示，不误吞。
  - AC4：DEF-18 不回归：连接后按空格光标立即右移，窗口过期后空格/滞留前缀原样输出。
- 修复记录：
  - 根因确认：本地用 MSYS GNU bash 5.3 + `script` 捕获原始 PTY 字节复现：列宽 400 时回显为连续原文（旧过滤器可命中）；列宽 80/40 时 readline 每隔一行插入 `\r` 并重印末字符，旧过滤器失配并把函数原文输出到终端，与用户 RHEL 现象一致。
  - 实际改动落点：`src/session/ssh.rs` 的 `HookEchoFilter` 新增 `pending: Vec<u8>` 保存候选回显的原始字节、`after_cr` 标记折行 `\r`、`after_match_cr`/`dup_swallowed` 处理完整命中后的收尾折行残留；`feed` 在匹配期间跳过 `\r` 及其后一个等于已匹配末字符的重印字符（不推进 `matched`），失配时把 `pending` 原样写回输出后再处理当前字节，窗口过期时也补回原始 `pending`；`complete_echo` 统一收尾。保留原 MAX_ECHOES=4、3s 窗口与跨包匹配。
  - 新增单测：`hook_echo_filter_drops_readline_wrapped_echo`（整包与 5 字节小包跨包、含收尾重印）、`hook_echo_filter_readline_wrap_on_repeated_char`（折行点落在 `;;` 连续同字符处）、`hook_echo_filter_restores_wrap_noise_on_mismatch`（失配原样回放折行噪声）。
  - 验证：`cargo fmt --all -- --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test --no-default-features`、`npm.cmd --prefix ./frontend run build` 全部通过；`cargo test session::ssh` 18 项通过（含新增 3 项）。AC1-AC3 需实机确认——检查点：① root 预警开启，连接红帽等 Linux 主机后提示符处不再出现 `__mt_uid` 函数内容；② 缩窄终端宽度重连，折行回显仍不泄漏；③ 连接后正常输出、输入命令、按空格及回车正常；④ 关闭 root 预警时不注入、无异常。

### DEF-22（P2）输入 `clear`/`cls` 后左侧竖线未重绘，出现很长的竖线或长度错位

- 状态：已修复（2026-12-24）
- 发现：2026-12-24（来源：用户报告「输入 clear 或 cls 的时候，内容清理了，但是左侧的竖线没有重绘，导致显示很长的竖线或竖线长度不对」）
- 影响范围：本地 Git Bash / CMD / PowerShell 与 SSH 会话，未开启折叠或开启折叠均受影响；仅 UI 快捷键/右键清屏正常（其显式清理了前端登记）。
- 涉及位置：
  - `frontend/src/components/TerminalCanvas.vue`：`markSubmittedCommand`、`clearScreen`、`handleSnapshotFoldTransitions`、`session-output` 监听、`drawLineMarker` / `foldTailEndLine`
  - `frontend/src/stores/termRegistry.ts`：`commandSpans` / `commandGroups` / `foldedGroups`、`clearCommandSpans`
  - `src/terminal/mod.rs`：`TermState::reset_after_clear`、`TermSnapshot`
- 触发条件 / 复现步骤：
  1. 执行若干命令，使左侧出现命令输出竖线；
  2. 在 shell 里输入 `clear` 或 `cls` 并回车（非 UI 清屏快捷键）；
  3. 观察清屏后的新提示符区域与后续第一条命令的输出竖线。
- 实际 vs 预期：
  - 实际：屏幕内容已清空，但左侧残留一条很长的竖线（贯穿清屏刷屏区至新提示符），或清屏后第一条命令的输出竖线只画到旧命令组边界而提前截断；旧字符高亮与折叠状态也会错位。
  - 预期：清屏后按绝对行号登记的竖线/折叠/高亮全部撤销，新提示符区无竖线；后续命令按新行号重新正确绘制竖线。
- 根因：命令组与粗体段按绝对 `line_no` 登记在 `termRegistry.ts`，而 UI 清屏入口 `clearScreen()` 才调 `clearCommandSpans` / `clearAllCharMarks`；shell 的 `clear`/`cls` 走 PTY 输出，前端只在 `historyShrank` 时 `cancelFoldsForSession`（仅取消折叠、不删命令组）。清屏帧未被后端 `is_clear_redraw` 识别时（SSH 远端 `clear`、分包到达、无逐行刷屏变体），`line_no` 不归零，旧 `clear` 命令组仍校验通过，其输出区间终点 `foldTailEndLine(cursorLn)` 随新光标延伸，把整屏刷屏区画成一条长竖线；即使行号归零，残留旧命令组也会截断新命令的输出区间。
- 修复方向：清屏必须有权威信号通知前端撤销按行号登记的画布状态，且覆盖后端未识别清屏帧的场景；不改动后端 ED2/ED3 降级与回滚历史语义。
- 验收标准：
  - AC1：本地 Git Bash / CMD / PowerShell 执行 `clear`/`cls` 后，新提示符区无残留竖线；随后执行 `ls` 竖线从命令行下一直画到输出末行、不提前截断。
  - AC2：SSH 会话执行 `clear` 后同样无残留长竖线，后续命令竖线长度正常。
  - AC3：开启折叠与字符高亮后执行 `clear`/`cls`，旧折叠与高亮不贴到新画面；UI 清屏快捷键行为不回归。
  - AC4：`clear -x` 等保留回滚历史的命令不误清旧命令组；普通输出不触发清屏代次递增。
- 修复记录：
  - 根因确认：代码审读确认前端 `clearCommandSpans` / `clearAllCharMarks` 只在 UI `clearScreen()`、断线重连与会话卸载时调用；`handleSnapshotFoldTransitions` 的 `historyShrank` 分支只调 `cancelFoldsForSession`（仅 `unfoldAllGroups`）。`drawLineMarker` 的 `outEnd` 对最后一条命令组取 `foldTailEndLine(cursorLn)`，旧组未撤销时竖线被拉到新光标；行号归零后旧组则截断新命令输出区间。
  - 实际改动落点：
    - `src/terminal/mod.rs`：`TermState` 新增 `clear_seq: u32`，在 `reset_after_clear()` 中自增，`TermSnapshot` 透出 `clear_seq`，作为清屏的权威信号；新增单测 `clear_seq_advances_only_on_clear`（普通输出不递增、清屏重绘帧与 UI 清屏递增）。
    - `frontend/src/components/TerminalCanvas.vue`：`TermSnapshot` 接口补 `clear_seq`；抽 `clearRegistrationsForClear(sid)` 统一清 `lineBuf`、输入跟踪、字符高亮、命令组/粗体段、折叠视图与取行缓存，`clearScreen()` 复用；`session-output` 监听按 `clear_seq` 变化调用；`markSubmittedCommand` 用 `isClearCommand`（首词 `clear`/`cls`，排除 `-x` 保留回滚的变体）在提交时提前清理，覆盖 SSH 与分包清屏帧等后端未识别的场景；会话换绑时复位 `lastClearSeq`。
  - 约束与权衡：不改后端 ED2/ED3 降级与回滚历史策略，不新增 IPC/命令/配置/依赖；`clear`/`cls` 提交即撤销旧登记，若命令本身执行失败（如未安装 `clear`），旧命令竖线与折叠会提前消失，需下一条命令重新登记，属不影响终端内容的轻微观感代价。
  - 验证：`rustfmt --check src/terminal/mod.rs`、`cargo check`、`cargo clippy --target-dir target/check --all-targets --all-features -- -D warnings`（零 warning）、`cargo test --no-default-features --target-dir target/check`（160 passed / 0 failed / 3 ignored，含新增 `clear_seq_advances_only_on_clear`）、`npm --prefix ./frontend run build`（vue-tsc 零 error）均通过。需实机确认：AC1-AC3 检查点——① 本地 Git Bash / CMD / PowerShell 执行 `clear`/`cls` 后无残留长竖线，随后 `ls` 竖线完整；② SSH `clear` 后同样正常；③ 折叠与字符高亮在清屏后不贴错行；④ `clear -x` 保留旧命令竖线，UI 清屏快捷键不回归。

### DEF-23（P1）设置页退出侧栏时 `selectPanel` 与页面 watcher 相互覆盖
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：设置/反馈/文件穿梭页激活期间点击侧栏面板图标或走命令中心打开面板
- 涉及位置：`frontend/src/stores/panelStore.ts` `watch(() => pane.activeTabKind)`（基线 :279-294）、`selectPanel`（基线 :328-355）
- 触发条件 / 复现步骤：设置/反馈/文件穿梭页激活时，点击不在进入页面前可见侧快照上的侧栏图标（如原左栏可见/右栏隐藏，在设置页点「快速命令」）。
- 实际 vs 预期：实际 `selectPanel` 同步切回终端并显示目标侧栏，随后默认 pre watcher 按 `sidebarBeforePage` 恢复，把目标栏压回隐藏或换回旧侧栏，`rest` 为空走 `closeActiveTab()` 时同样被覆盖；预期显示所点面板。
- 根因：页面退出恢复依赖默认异步 watcher，`selectPanel` 先同步写入显隐，快照恢复无条件覆盖；代码路径已确认。
- 修复方向：把「退出页面→恢复快照」与「用户主动选择面板」统一到同一入口/同一次同步流程，避免异步快照覆盖。
- 验收标准：AC1 设置页点非快照侧栏图标后目标侧栏可见且目标面板激活；AC2 仅剩页面 tab 时点侧栏图标退出页面并展开目标栏；AC3 常规切回终端的快照恢复不回归。
- 修复记录：
  - 根因确认：`selectPanel` 同步展开目标侧栏后，`watch(() => pane.activeTabKind)`（默认 pre）才按 `sidebarBeforePage` 恢复显隐，覆盖本次选择。
  - 实际改动落点：`frontend/src/stores/panelStore.ts` `selectPanel` 在退出页面型标签前，按 `target.dockSide` 同步修正 `sidebarBeforePage` 对应侧为 true，使 watcher 的恢复结果与用户点选一致。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 设置页点「快速命令」后右栏展开且左栏保持原显隐；② 仅剩页面 tab 时点侧栏图标退出并展开目标栏；③ 不点侧栏直接切回终端时仍按进入前快照恢复。

### DEF-24（P2）设置/反馈页期间布局快捷键或标题栏按钮可展开侧栏，退出后被旧快照覆盖
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：主区页面型 tab 激活期间的侧栏显隐控制
- 涉及位置：`frontend/src/stores/panelStore.ts` `watch(activeTabKind)`（基线 :279-294）、`toggleRightSidebar`（基线 :363-378）；`frontend/src/components/TitleBar.vue`（基线 :44-55、:310-332）
- 触发条件 / 复现步骤：设置页激活时按 `Ctrl+B` / `Ctrl+Shift+B` / `Ctrl+Alt+B`，或点击标题栏侧栏按钮。
- 实际 vs 预期：实际 `Ctrl+B` 直接翻转 `showLeftSidebar`，侧栏与设置页并存；退出页面时 watcher 又按 `sidebarBeforePage` 覆盖用户刚做的显隐选择；预期页面期保持独占收起且退出后尊重用户选择。
- 根因：页面期显隐只有一次性快照，没有持续 invariant 守卫；代码路径已确认。
- 修复方向：页面型 tab 激活期间统一约束侧栏显隐与快照更新规则，布局快捷键/按钮与退出恢复共用同一策略。
- 验收标准：AC1 页面 tab 激活期间按 Ctrl+B / 点标题栏按钮不与侧栏并存；AC2 退出页面后显隐与用户页面期最后选择一致；AC3 未做页面期操作时的快照恢复不回归。
- 修复记录：
  - 根因确认：页面期显隐只有进入时的一次性快照，`showLeftSidebar` / `showRightSidebar` 为裸 `ref`，标题栏按钮与 Ctrl+B 系列可直接写 true，退出时 watcher 再按旧快照覆盖。
  - 实际改动落点：`frontend/src/stores/panelStore.ts` 把两侧栏显隐改为带 `isPageTab(pane.activeTabKind)` 守卫的 computed（内部 `leftSidebarVisible` / `rightSidebarVisible` 保存真实值），页面期拒绝所有外部展开写入，退出时恢复快照不受干扰。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 设置页按 Ctrl+B / Ctrl+Alt+B / 点标题栏侧栏按钮，侧栏仍收起；② 切回终端后按进入前快照恢复；③ DEF-23 中页面期点侧栏图标仍可主动退出页面并展开目标栏。

### DEF-25（P2）拖拽非激活面板到另一侧时原侧栏被无条件收起
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：ActivityBar / SidePanel 标题栏拖拽 dock
- 涉及位置：`frontend/src/stores/panelStore.ts` `dockPanel`（基线 :385-411，:406-410）
- 触发条件 / 复现步骤：左栏显示「连接管理(sessions)」，把左侧未激活的「搜索(search)」图标拖到右侧松手。
- 实际 vs 预期：实际 `dockPanel` 激活右侧 search 同时把 `oldVisible` 置 false，原左栏及仍 active 的 sessions 消失；预期原侧栏保持可见。
- 根因：`dockPanel` 未判断被拖面板在旧侧是否 active/可见，直接 `oldVisible=false; newVisible=true`；代码路径已确认。
- 修复方向：仅当旧侧在拖走后没有 active 面板时才收起旧侧栏。
- 验收标准：AC1 拖走非激活面板后原侧栏及其 active 面板仍可见；AC2 拖走旧侧唯一 active 面板时旧侧收起；AC3 目标侧展开并激活被拖面板。
- 修复记录：
  - 根因确认：`dockPanel` 无视旧侧剩余 active 面板，固定执行 `oldVisible.value = false`。
  - 实际改动落点：`frontend/src/stores/panelStore.ts` `dockPanel` 改按 `panels.value.some(p => p.dockSide === oldSide && p.active)` 判断，仅旧栏已无 active 面板时才收起旧侧栏，新栏始终展开并激活被拖面板。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 左栏 sessions active 时把 search 拖到右侧，左栏仍可见；② 拖走旧栏唯一 active 面板时旧栏收起；③ 目标栏展开并显示被拖面板。

### DEF-26（P2）跨 pane 拖 tab 到另一 pane 的 tab 上 drop 被吞掉无移动
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：多分屏场景下 tab 拖拽重排/移动
- 涉及位置：`frontend/src/components/PaneView.vue` `.t-tab` `@drop.stop`（基线 :590）、`onTabDrop`（基线 :305-308）；`frontend/src/stores/paneStore.ts` `dropOnTab`（基线 :1367-1373）
- 触发条件 / 复现步骤：拖动 pane A 的 tab，松手到 pane B 的 `.t-tab` 上。
- 实际 vs 预期：实际 `@drop.stop` 阻止冒泡到 pane-body 的 `@drop.prevent`，`dropOnTab` 先清空 `dragPayload` 再因 `fromPaneId !== targetPaneId` 直接 return，tab 不移动（dragover 期间目标 pane 还显示高亮）；预期移动到 pane B 或重排。
- 根因：跨 pane 分支清理与校验顺序有误，且 `.stop` 截断 pane 级 drop 兜底；代码路径已确认。
- 修复方向：跨 pane 落到 tab 上时委托 pane 级移动/分屏处理，或不在校验前清空 `dragPayload`。
- 验收标准：AC1 拖 pane A tab 到 pane B tab 上后 tab 出现在 pane B；AC2 同 pane 内拖到另一 tab 上仍按原顺序重排；AC3 放置指示与 `dragPayload` 正确清理。
- 修复记录：
  - 根因确认：`dropOnTab` 在跨 pane 判断前先清空 `dragPayload`，且 `.t-tab` 的 `@drop.stop` 截断冒泡，导致 pane 级 drop 兜底也拿不到载荷。
  - 实际改动落点：`frontend/src/stores/paneStore.ts` `dropOnTab` 仅在同 pane 分支提前清载荷；跨 pane 时把 `dropHint` 设为 `{ paneId: targetPaneId, edge: "center" }` 并复用 `dropOnPane(targetPaneId)` 完成移动，再清理 `dragPayload`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 拖 pane A tab 到 pane B tab 上后 tab 出现在 pane B；② 同 pane 重排不变；③ 拖拽高亮与载荷正确清理。

### DEF-27（P2）单 tab pane 上拆分或拖到自身边缘无分屏且终端重挂载
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：仅含一个 tab 的 pane 的右键拆分与拖到自身边缘分屏
- 涉及位置：`frontend/src/stores/paneStore.ts` `splitTab`（基线 :1263-1272）、`dropOnPane`（基线 :1353-1360）、`takeTab` / `removeLeaf`（基线 :403-415、:176-184）
- 触发条件 / 复现步骤：某 pane 只有一个 tab，右键该 tab →「向右/向下拆分」；或把唯一 tab 拖到本 pane 边缘。
- 实际 vs 预期：实际 `insertSplit` 先建 `[旧 leaf, newLeaf]`（两者共享 tab 引用），随后 `takeTab` 摘走旧 leaf 唯一 tab，`removeLeaf` 收缩 split 只剩 `newLeaf`；无第二个 pane，旧 leaf 销毁导致 PaneView/TerminalCanvas 重挂载、本地视图状态丢失；预期出现两个分屏 pane。
- 根因：先插入 split 再从源 leaf 摘 tab，源 leaf 为空时自动收缩把 split 吞掉；缺单 tab 分屏保留策略；代码路径已确认。
- 修复方向：单 tab 分屏时保留原 leaf 并新建空 leaf（或复制会话），避免自动收缩吞掉 split；或明确单 tab 不允许拆分并禁用入口。
- 验收标准：AC1 单 tab pane 右键向右/向下拆分后形成两个可见 pane 且不重建原终端画布；AC2 单 tab 拖到自身边缘行为一致；AC3 多 tab pane 拆分与空 leaf 收缩不回归。
- 修复记录：
  - 根因确认：`splitTab` / `dropOnPane` 先 `insertSplit` 再从源 leaf `takeTab`，源 leaf 仅 1 个 tab 时 `removeLeaf` 收缩 split，导致只剩新 leaf 且原画布重挂载。
  - 实际改动落点：`frontend/src/stores/paneStore.ts` `splitTab` 与 `dropOnPane` 边缘分支在源 leaf 仅剩 1 个 tab 时插入空 leaf 并保留原 leaf 的 tab（不调 `takeTab`），活动 pane 保留在原 leaf；多 tab 分支维持原有拆分语义。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 单 tab 右键向右/向下拆分形成两个 pane 且原终端本地滚动/输出不丢；② 单 tab 拖到自身边缘行为一致；③ 多 tab 拆分与关闭空 leaf 收缩不回归。

### DEF-28（P2）侧栏切换面板后旧面板自绘滚动条 thumb/监听器泄漏并可能残留
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：侧栏内切换面板（panel.id 变但 SidePanel 根 div 复用）
- 涉及位置：`frontend/src/components/SidePanel.vue`（基线 :123-166、:171-180）；`frontend/src/lib/overlayScrollbar.ts`（基线 :52-83、:183-193）
- 触发条件 / 复现步骤：在左栏会话/搜索/文件管理间切换；尤其旧面板列表滚动条可见且鼠标悬停其上时切走。
- 实际 vs 预期：实际旧滚动容器卸载后 cleanup 不执行，thumb 仍挂在宿主 `panelEl` 上；悬停时隐藏节点不触发 `pointerleave`，`hovered` 保持 true，thumb 以 opacity 1 覆盖新面板右侧；旧 observer/监听器继续持有废节点；预期随面板卸载清理。
- 根因：清理只在 `panelEl` 变化/组件卸载时执行，MutationObserver 只增不减；代码路径已确认。
- 修复方向：以 `panel.id` 变化或容器移除作为清理触发点，并在 `attachOverlayScrollbar` 中监听目标移除/校验 `isConnected`。
- 验收标准：AC1 切换面板后新面板右侧无旧 thumb 残留；AC2 旧容器相关监听器与 MutationObserver 全部释放；AC3 侧栏收起再展开、组件卸载时清理不回归。
- 修复记录：
  - 根因确认：`scrollbarCleanups` 只在 `panelEl` 引用变化或组件卸载时执行，MutationObserver 只增不减；同侧切面板时根 div 复用，旧容器的 thumb 与监听器未释放。
  - 实际改动落点：`frontend/src/components/SidePanel.vue` 把 `scrollbarCleanups` 改为 `{ el, fn }` 列表，新增 `cleanupDetachedScrollbars()` 在每次 DOM 变更时清理已脱离或不再属于当前根节点的容器；新增 `watch(() => panel.value?.id)` 在切换面板时重建自绘层。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 悬停旧面板滚动条时切换面板，新面板右侧无旧 thumb；② 侧栏收起再展开、组件卸载无残留 thumb 与监听器；③ 正常滚动条显隐不回归。

### DEF-29（P2）侧栏双轴滚动容器只有竖向自绘滚动条，横向滚动条不可见也不可拖
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：侧栏内容同时横向与纵向溢出（`.panel-content { overflow: auto }`、宽表格/长路径）
- 涉及位置：`frontend/src/components/SidePanel.vue` `attachScrollbars`（基线 :126-140）、非 scoped 原生滚动条透明化样式（基线 :465-490）
- 触发条件 / 复现步骤：任一侧栏内容横向溢出。
- 实际 vs 预期：实际 `scrollY` 为真时只用 `scrollY ? "vertical" : "horizontal"` 二选一挂载 overlay，同时全局 CSS 将原生 `::-webkit-scrollbar-thumb` 与 `scrollbar-color` 透明化，横向滚动条不可见也无法点击；预期双轴都有可见可拖滚动条。
- 根因：方向选择未覆盖双轴 `overflow: auto`；代码路径已确认。
- 修复方向：同时挂载横向与竖向 overlay（或仅有单轴时隐藏原生滚动条、双轴时保留原生可见性）。
- 验收标准：AC1 双轴溢出容器横向与竖向滚动条均可见可拖；AC2 仅竖向溢出时外观与当前一致；AC3 横向滚动不影响面板宽度与点击命中。
- 修复记录：
  - 根因确认：`attachScrollbars` 用 `scrollY ? "vertical" : "horizontal"` 二选一；`overlayScrollbar.ts` 的单键 `osbAttached` 幂等标记也阻止同容器挂两层。
  - 实际改动落点：`frontend/src/lib/overlayScrollbar.ts` 把幂等标记改为按方向独立（`osbAttachedV` / `osbAttachedH`）；`frontend/src/components/SidePanel.vue` `attachScrollbars` 对 `scrollY`、`scrollX` 分别挂载自绘层，竖向仍挂侧栏根、横向挂容器自身。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 侧栏宽表格/长路径双轴溢出时横竖两条均可见可拖；② 仅竖向溢出外观不变；③ 横向滚动与点击命中正常。

### DEF-30（P2）标题栏全局 Ctrl+B 系列快捷键无输入框守卫，输入中触发布局切换
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：搜索框、设置输入框、tab 重命名框、新建主机弹窗等输入控件聚焦时
- 涉及位置：`frontend/src/components/TitleBar.vue` `onMenuKeydown`（基线 :41-58）；`frontend/src/App.vue` 捕获阶段 `isTypingTarget`（基线 :192）；`frontend/src/lib/shortcuts.ts`（基线 :79-84）
- 触发条件 / 复现步骤：任一输入控件聚焦时按 `Ctrl+B` / `Ctrl+Shift+B` / `Ctrl+Alt+B` / `Ctrl+,`。
- 实际 vs 预期：实际 App.vue 捕获阶段通过 `isTypingTarget` 放行，事件冒泡到 TitleBar 的 window bubble `onMenuKeydown`（无 `isTypingTarget`/`defaultPrevented` 检查），仍切换侧栏/活动栏或打开设置页；预期输入控件中不触发全局布局快捷键。
- 根因：`onMenuKeydown` 未复用 `isTypingTarget` 且监听挂在 window 冒泡阶段；代码路径已确认。
- 修复方向：在 `onMenuKeydown` 入口复用 `isTypingTarget` 与 `defaultPrevented` 检查，并沿用捕获阶段约定。
- 验收标准：AC1 输入框聚焦时 Ctrl+B / Ctrl+Shift+B / Ctrl+Alt+B / Ctrl+, 均不触发布局变化或打开设置页；AC2 终端 IME 聚焦时上述快捷键仍生效；AC3 非输入态标题栏快捷键行为不回归。
- 修复记录：
  - 根因确认：TitleBar `onMenuKeydown` 挂在 window 冒泡阶段且无 `isTypingTarget` / `defaultPrevented` 检查，App.vue 捕获阶段放行后仍被其处理。
  - 实际改动落点：`frontend/src/components/TitleBar.vue` 引入 `isTypingTarget`，在 `onMenuKeydown` 入口对 `e.defaultPrevented || isTypingTarget(e.target)` 直接 return。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 搜索/设置/重命名/新建主机输入框聚焦时按 Ctrl+B 系列与 Ctrl+, 无布局变化；② 终端 IME 聚焦时仍生效；③ 非输入态行为不变。

### DEF-31（P2）切换主标签主机后子标签栏溢出箭头状态不刷新
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：同一 pane 内通过标题栏主机标签切换主机的子标签栏
- 涉及位置：`frontend/src/lib/tabBarScroll.ts`（基线 :43-50、:95-100）；`frontend/src/components/PaneView.vue`（基线 :488-493）
- 触发条件 / 复现步骤：同一 pane 中主机 A 有多个 tab（溢出），主机 B 只有 1 个 tab；通过标题栏主机标签切换主机。
- 实际 vs 预期：实际 `contentKey` 拼的是全部 `node.tabs` 而非过滤后的 `barTabs`，切主机后字符串不变；`activeKey` watch 只调 `revealActiveTab` 不调 `updateScrollHints`，固定宽度 tabbar 的 ResizeObserver 不触发；结果 A→B 后溢出箭头残留、B→A 且 active 已在可视区时箭头不出现；预期按当前 `barTabs` 重算。
- 根因：`contentKey` 未包含 activeHostKey/过滤后列表，activeKey 变更未刷新溢出状态；代码路径已确认。
- 修复方向：让 `contentKey` 反映当前可见 `barTabs`，并在 activeKey 变化时重算 `updateScrollHints`。
- 验收标准：AC1 A→B（单 tab）后左右溢出箭头均隐藏；AC2 B→A（多 tab）后按需显示箭头且激活 tab 可见；AC3 同主机内切换与新增/关闭 tab 不回归。
- 修复记录：
  - 根因确认：`contentKey` 只拼全部 `node.tabs` 而未包含活动主机键；`activeKey` watch 只调 `revealActiveTab`，激活标签已可见时不触发 scroll 事件，箭头状态不刷新。
  - 实际改动落点：`frontend/src/components/PaneView.vue` `contentKey` 加入活动标签的 `store.hostKeyOf(active)`；`frontend/src/lib/tabBarScroll.ts` `activeKey` watch 在 `revealActiveTab()` 后同步调用 `updateScrollHints()`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 多 tab 主机 A→单 tab 主机 B 后溢出箭头隐藏；② B→A 后箭头与激活 tab 可见性正确；③ 同主机切换与 tab 增删不回归。

### DEF-32（P2）重启后丢失上次保存的非 sessions 侧栏面板，右栏常被关闭
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：固定会话后重启恢复布局
- 涉及位置：`frontend/src/stores/panelStore.ts` `applyLayout`（基线 :491-508）、`loadLayout`（基线 :528-535）
- 触发条件 / 复现步骤：保持右栏「快速命令/命令历史/资源监控」或左栏「文件管理/搜索/SSH 密钥」可见，配置固定会话后重启应用。
- 实际 vs 预期：实际 `loadLayout` 启动执行 `applyLayout` 时尚无活动会话，`isPanelEnabled` 对依赖终端的面板返回 false，`panel.active = !!entry.active && isPanelEnabled(...)` 清掉 active，随后 `if (!activeRightPanel) showRightSidebar=false` 关闭右栏；之后 pinned 恢复终端不会重新应用布局；预期还原上次布局。
- 根因：恢复时按「当前无终端」过滤 active，且不延迟/重试到会话恢复后；代码路径已确认。
- 修复方向：布局恢复与会话恢复解耦（延迟到会话就绪或延迟过滤/重试应用），或区分「启动暂不可用」与「布局不合法」。
- 验收标准：AC1 固定会话重启后右栏上次 active 面板与显隐保持；AC2 左栏非 sessions 面板同样恢复；AC3 无会话且无固定连接时不凭空出现空侧栏。
- 修复记录：
  - 根因确认：`applyLayout` 在启动瞬间按 `isPanelEnabled` 过滤清掉依赖终端的 active 面板，并随即收起无 active 面板的右栏；pinned 恢复终端后不会重放布局。
  - 实际改动落点：`frontend/src/stores/panelStore.ts` 引入 `pendingLayoutActivation`，`applyLayout` 中对已保存但当前不可用的 active 面板暂缓激活并记录目标显隐；`watch(() => pane.activeSessionId)` 在会话就绪后补激活一次（只补一次，不覆盖后续用户操作），仍保持无会话时不显示空侧栏。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 固定会话重启后右栏上次面板与显隐恢复；② 左栏非 sessions 面板恢复；③ 无固定连接启动不出现空侧栏。

### DEF-33（P2）从标题栏应用菜单打开命令中心后关闭，焦点无法归还终端
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：应用菜单 → 命令中心入口
- 涉及位置：`frontend/src/components/CommandCenter.vue` `open` / `close` / `runItem`（基线 :120-151）；`frontend/src/components/TitleBar.vue` `openCommandCenter`（基线 :84-87、:278）
- 触发条件 / 复现步骤：点击左上角应用菜单 →「命令中心」，按 Esc 或点遮罩关闭后直接打字。
- 实际 vs 预期：实际 `open()` 同步记录 `restoreFocus = document.activeElement`（仍挂载的 `.tb-menu-item` 按钮），`menuOpen=false` 后该按钮被移除；关闭时 `restoreFocus.focus()` 对脱离 DOM 的节点无效，`inputEl.blur()` 后焦点落到 body，终端收不到键；预期焦点回到终端/前一有效焦点。
- 根因：保存了即将被 v-if 卸载的菜单项，恢复时未校验 `isConnected` 且无终端焦点回退；代码路径已确认。
- 修复方向：恢复焦点前校验 `isConnected`，无效时回退聚焦活动终端 IME 承载层；或在菜单项卸载后延迟记录焦点。
- 验收标准：AC1 应用菜单打开命令中心并 Esc 关闭后直接输入可送达终端；AC2 点遮罩关闭与执行条目后焦点回退正常；AC3 从终端快捷键打开命令中心并关闭仍归还终端焦点。
- 修复记录：
  - 根因确认：`open()` 同步记录仍挂载的 `.tb-menu-item`，`menuOpen=false` 后该按钮被 v-if 卸载；`close()` 对脱离 DOM 的按钮调用 `focus()` 无效，焦点落 body。
  - 实际改动落点：`frontend/src/components/CommandCenter.vue` 新增 `visibleImeEl()` 查找可见终端 IME 承载层；`close()` 与 `runItem()` 在 `restoreFocus` 已脱离 DOM 时回退聚焦可见终端。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 应用菜单打开命令中心并 Esc 关闭后直接输入送达终端；② 点遮罩与执行条目后焦点回退正常；③ 终端快捷键打开/关闭不回归。

### DEF-34（P2）dock 拖拽缺少 pointercancel/lostpointercapture，状态与 ghost 卡死
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：ActivityBar 图标与 SidePanel 标题栏的拖拽 dock
- 涉及位置：`frontend/src/components/ActivityBar.vue`（基线 :94-135、:220-223）；`frontend/src/components/SidePanel.vue`（基线 :73-112、:185-187）；`frontend/src/App.vue`（基线 :350-357、:400-419）
- 触发条件 / 复现步骤：拖拽活动栏图标或侧栏标题超过阈值后发生 `pointercancel`（触屏/笔手势取消、系统抢占、捕获丢失）。
- 实际 vs 预期：实际组件只监听 `pointerup`，`dragging` 保持 true、`.dragging` 样式卡住；因未派发 `dock-drag-end`，App.vue 的 `draggingGhost` 不被清（全局 `pointerup` 只清 `dockHint`），ghost 停在最后位置，此后悬停图标继续移动 ghost/高亮；预期取消拖拽并清理 ghost/高亮/状态。
- 根因：缺少 `pointercancel`/`lostpointercapture` 收尾，`draggingGhost` 清理只依赖自定义 `dock-drag-end`；代码路径确认，具体触发时机需实机探针。
- 修复方向：补 `pointercancel` / `lostpointercapture` 统一收尾事件，全局 `pointerup`/`pointercancel` 也清 ghost 与高亮。
- 验收标准：AC1 模拟 pointercancel 后 `.dragging`、ghost、dockHint 全部清理且不改 dockSide；AC2 后续悬停图标不再移动残留 ghost；AC3 正常拖拽 dock 不回归。
- 修复记录：
  - 根因确认：ActivityBar / SidePanel 只监听 `pointerup`，`pointercancel` 或捕获丢失时 `dragging` 卡 true 且不派发 `dock-drag-end`；App.vue 全局 `pointerup` 只清 `dockHint` 不清 `draggingGhost`。
  - 实际改动落点：`frontend/src/components/ActivityBar.vue` 与 `SidePanel.vue` 新增 `onIconPointerCancel` / `onHeaderPointerCancel` 并绑定 `pointercancel` / `lostpointercapture`，取消时派发 `dock-drag-cancel`；`frontend/src/App.vue` 监听 `dock-drag-cancel` 复用 `onDockDragEnd()`，且全局 `pointerup` 一并清 `draggingGhost`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 拖拽中触发 pointercancel 后 `.dragging`、ghost、高亮全部清理且 dockSide 不变；② 后续悬停不再移动残留 ghost；③ 正常拖拽 dock 不回归。

### DEF-35（P2）StatusTips 淡出期间池变化/页面隐藏后提示透明可达 30 秒
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：状态栏提示轮换（showTips / 可见性变化 / 切换活动会话）
- 涉及位置：`frontend/src/components/StatusTips.vue` `schedule` / `rotate` / `watch(pool)`（基线 :137-181）
- 触发条件 / 复现步骤：每 30 秒轮换进入 240ms 淡出（`tipVisible=false`，`swapTimer` 待执行）时，切换活动会话导致 pool 变化、改设置，或最小化/切后台触发 `visibilitychange`。
- 实际 vs 预期：实际 `watch(pool)`/`onVisibilityChange` 调 `schedule()` → `stopTimers()` 清掉 `swapTimer`，`apply` 不执行，`tipVisible` 保持 false，文本 opacity 0，要等下一次 30 秒 rotate 才恢复；预期继续轮换且提示可见。
- 根因：`schedule`/`stopTimers` 无条件清 `swapTimer`，而 `tipVisible` 复位只写在被清掉的 `apply` 中；代码路径已确认。
- 修复方向：在 `schedule()` 中先完成挂起的淡出切换（或复位 `tipVisible`），再决定是否暂停/重排计时器。
- 验收标准：AC1 淡出窗口内切换会话/改设置，提示在 240ms 内恢复可见且内容为新池条目；AC2 淡出窗口内最小化再恢复后提示正常显示；AC3 hover 暂停与 30s 常规轮换不回归。
- 修复记录：
  - 根因确认：`schedule()` 无条件 `stopTimers()` 清掉待执行的 `swapTimer`，而 `tipVisible = true` 只写在被清掉的 `apply` 中。
  - 实际改动落点：`frontend/src/components/StatusTips.vue` `schedule()` 在 `stopTimers()` 前记录 `fading = swapTimer !== undefined`，清计时器后立即执行 `nextTip()` 并复位 `tipVisible = true`，再按暂停状态重排 30s 轮换。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 淡出窗口内切会话/改设置，提示立即恢复可见且为新池条目；② 淡出窗口内最小化恢复后提示可见；③ hover 暂停与常规轮换不回归。

### DEF-36（P3）fastTooltip 目标元素被移除后气泡残留或显示在左上角
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：所有带 `title` 并走 `fastTooltip` 委托的 tab/按钮/列表项
- 涉及位置：`frontend/src/lib/fastTooltip.ts`（基线 :68-80、:95-111、:116-131）
- 触发条件 / 复现步骤：悬停带 title 元素，在 120ms 定时器触发前或气泡已显示后，由快捷键或异步刷新移除该元素（如 Ctrl+W 关 tab、切侧栏面板、列表刷新）。
- 实际 vs 预期：实际元素移除不触发 `pointerout`，指针不动也不会 `pointerover` 新元素，`hide()` 不被调用；未触发定时器时仍用已脱离元素的 `getBoundingClientRect()` 显示气泡（坐标 0,0 左上角），已显示时气泡停留原位；预期目标断开连接即隐藏。
- 根因：仅有外部事件驱动隐藏，timer 回调与显示期未校验 `current?.isConnected`；代码路径已确认。
- 修复方向：timer 回调与显示期校验 `target.isConnected`（必要时用 MutationObserver 监听目标移除），断开即 `hide()`。
- 验收标准：AC1 悬停不足 120ms 即移除目标，不出现左上角气泡；AC2 气泡显示后移除目标，气泡立即隐藏且 `title` 状态还原；AC3 正常悬停/移出不回归。
- 修复记录：
  - 根因确认：隐藏仅由 pointerout/外部交互事件驱动，定时器回调与显示期未检查 `current?.isConnected`。
  - 实际改动落点：`frontend/src/lib/fastTooltip.ts` 定时器回调先校验 `target.isConnected` 否则 `hide()`；`installFastTooltip` 增加 `MutationObserver` 监听 `document.body` 子节点变更，在 `current` 脱离 DOM 时调用 `hide()` 还原 title。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 悬停不足 120ms 关 tab，不出现左上角气泡；② 显示后目标被移除，气泡立即消失且 title 还原；③ 正常悬停/移出不回归。

### DEF-37（P3）状态栏「编码/语言」上弹菜单可同时打开并重叠
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：状态栏编码与语言菜单（含键盘操作）
- 涉及位置：`frontend/src/components/StatusBar.vue` `useStatusMenu` / `toggleEncodingMenu` / `toggleLanguageMenu`（基线 :67-129、:204-228）
- 触发条件 / 复现步骤：键盘聚焦「编码」按钮按 Enter 打开菜单，Tab 到「语言」按钮按 Enter。
- 实际 vs 预期：实际 `toggleLanguageMenu` 不关闭 `encMenu`；编码菜单的关闭监听只响应外部 `pointerdown` 与 Esc，两个 `useStatusMenu` 实例互不感知，两菜单同位置叠放；预期同时只保留一个菜单。
- 根因：两个菜单实例缺少互斥协调；代码路径已确认。
- 修复方向：打开任一菜单时先关闭另一个（或在 `useStatusMenu` 间注册互斥回调）。
- 验收标准：AC1 编码菜单打开后打开语言菜单，编码菜单关闭；AC2 反向操作同样互斥；AC3 外部点击与 Esc 关闭行为不回归。
- 修复记录：
  - 根因确认：`useStatusMenu` 两个实例互不感知，打开语言菜单时不关闭编码菜单，且编码菜单的关闭监听只响应外部 pointerdown 与 Esc。
  - 实际改动落点：`frontend/src/components/StatusBar.vue` `useStatusMenu` 增加 `onBeforeOpen` 回调，编码与语言菜单分别传入关闭对方的回调。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 编码菜单打开后打开语言菜单，编码菜单关闭；② 反向同样互斥；③ 外部点击与 Esc 关闭不回归。

### DEF-38（P3）分屏条拖拽未跟踪 pointerId/buttons，右键也可起拖且全局监听无卸载清理
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：App.vue 左右分割条拖拽调宽、多指针/触摸笔场景、HMR 重复挂载
- 涉及位置：`frontend/src/App.vue`（基线 :322-357、:422-429）
- 触发条件 / 复现步骤：触摸/笔与鼠标同时操作，或拖拽期间出现第二指针 move/up；右键按下分屏条拖动；HMR/重复挂载场景。
- 实际 vs 预期：实际 `onGlobalPointerMove`/`Up` 不校验 `pointerId`/`e.buttons`，第二指针 move 按同一 `splitterStartX` 跳算宽度、任意指针 up 即终止；`onSplitterPointerDown` 不校验 `e.button`，右键也能起拖；window 上 pointermove/up/cancel 与 dock 事件在 setup 顶层注册，无 `onUnmounted` 移除；预期仅跟踪起始 `pointerId` 与主键并按生命周期解绑。
- 根因：拖拽状态未绑定 pointerId/按钮，全局监听未纳入生命周期；代码路径已确认。
- 修复方向：记录起始 pointerId 并在 move/up 中过滤、仅主键起拖、在 `onUnmounted` 对称移除全局监听。
- 验收标准：AC1 右键按分屏条不起拖；AC2 拖拽期间第二指针 move/up 不影响宽度也不终止拖拽；AC3 组件卸载后无残留全局监听。
- 修复记录：
  - 根因确认：`onGlobalPointerMove`/`Up` 未校验 pointerId，`onSplitterPointerDown` 未校验 `e.button`，window 监听在 setup 顶层注册且无 `onUnmounted` 清理。
  - 实际改动落点：`frontend/src/App.vue` 新增 `activeSplitterPointerId`，仅主键起拖并在 move/up 中按 pointerId 过滤，新增 `onUnmounted` 对称移除 7 个 window 监听（含 DEF-34 的 `dock-drag-cancel`）。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 右键按分屏条不起拖；② 第二指针 move/up 不影响宽度也不终止拖拽；③ 卸载/重复挂载不残留全局监听。

### DEF-39（P3）标题栏手动拖拽兜底在异步 reject 晚于松手时监听与 `.dragging` 泄漏
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：Tauri 原生 `startDragging()` 失败时的手动拖拽兜底
- 涉及位置：`frontend/src/components/TitleBar.vue` `beginManualDrag` / `onDragStart` / `onDragEnd` / `onUnmounted`（基线 :166-169、:176-184、:207-247）
- 触发条件 / 复现步骤：`startDragging()` Promise 在鼠标已松开后才 reject（`beginManualDrag` 在 catch 中执行，此时 mouseup 已过去）；或手动拖拽期间组件卸载。
- 实际 vs 预期：实际 `dragging=true` 且 document 上永久保留 `mousemove`/`mouseup` 监听、`.dragging` 类不除；之后任何鼠标移动都按旧起点调用 `setPosition`，直到下一次 mouseup；预期已松手则不起手动拖拽或立即收尾。
- 根因：`beginManualDrag` 未检查 `e.buttons`/是否已 mouseup，`onUnmounted` 未执行 `onDragEnd`；代码路径确定，原生 reject 时序待探针确认。
- 修复方向：进入手动拖拽前校验按键仍按下，并在 `onUnmounted` 调用 `onDragEnd` 对称清理。
- 验收标准：AC1 模拟 reject 晚于 mouseup 时不启动手动拖拽、无残留监听与 `.dragging`；AC2 手动拖拽期间卸载组件清理监听；AC3 正常原生拖拽与兜底拖拽不回归。
- 修复记录：
  - 根因确认：`beginManualDrag` 未检查 `e.buttons`，异步 reject 晚于 mouseup 时仍挂 `mousemove`/`mouseup` 监听；`onUnmounted` 未调用 `onDragEnd`。
  - 实际改动落点：`frontend/src/components/TitleBar.vue` `beginManualDrag` 入口在 `e.buttons === 0` 时直接 return；`onUnmounted` 调用 `onDragEnd()` 对称清理 document 监听与 `.dragging`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认（原生 reject 时序待探针）——检查点：① reject 晚于 mouseup 不启动手动拖拽、无残留监听；② 拖拽中卸载清理监听；③ 正常原生与兜底拖拽不回归。

### DEF-40（P3）按住 Esc 自动重复会连续关闭多层 `v-esc-close` 弹窗
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：同时打开两层及以上 `v-esc-close` 弹窗
- 涉及位置：`frontend/src/lib/escClose.ts` `onKeydown`（基线 :24-33）
- 触发条件 / 复现步骤：同时打开两层 `v-esc-close` 弹窗，按住 Esc 不放。
- 实际 vs 预期：实际每次 keydown repeat 都取栈顶并关闭，第一层关闭后下一次 repeat 立即关闭下一层，违背「一次 Esc 只关最上层」；预期忽略 `e.repeat` 或同一次按键序列只处理一次。
- 根因：`onKeydown` 未判断 `e.repeat`；代码路径已确认。
- 修复方向：在 `onKeydown` 忽略 `e.repeat`，并在关闭时阻止同次 keydown 继续传播。
- 验收标准：AC1 两层弹窗打开时按住 Esc 仅关闭最上层；AC2 松开再按 Esc 才关闭下一层；AC3 单次 Esc 关闭行为与输入法组字守卫不回归。
- 修复记录：
  - 根因确认：`onKeydown` 未判断 `e.repeat`，按住 Esc 的每次自动重复都取栈顶关闭一层。
  - 实际改动落点：`frontend/src/lib/escClose.ts` `onKeydown` 入口增加 `e.repeat` 过滤。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 两层弹窗按住 Esc 仅关最上层；② 松开再按才关下一层；③ 单次 Esc 与输入法组字守卫不回归。

### DEF-41（P1）编辑凭据认证主机切回手动密码失效
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：编辑 `authMethod=credential` 的 SSH 主机并手动修改密码
- 涉及位置：`frontend/src/components/NewHostDialog.vue`（基线 :62-67、:253-266、:282-283、:349-383）；`frontend/src/stores/sessionStore.ts`（基线 :535、:573-579）；`src/session/mod.rs`（基线 :1025-1040）
- 触发条件 / 复现步骤：编辑 authMethod=credential 的 SSH 主机，直接在密码框输入新密码，或点凭据标签 × 清除后输入新密码并保存/连接。
- 实际 vs 预期：实际保存后仍为 credential 且旧 `credentialId` 保留，连接继续解析旧凭据密码；预期清除凭据或手动输入后切回 password、清空旧 `credentialId` 并使用新密码。
- 根因：`authMethod` 内部态仍为 `"credential"`；输入处理未实现界面注释声称的「开始输入自动切回手动模式」；`updateHost` 对 `undefined` 不覆盖旧 `credentialId`；代码路径已确认。
- 修复方向：密码框输入/清除凭据标签时同步重置 `authMethod`/`selectedCredentialId`/`savePasswordAsCredential`，编辑载荷显式传空 `credentialId` 以清除旧引用。
- 验收标准：AC1 编辑凭据认证主机仅改密码后保存，主机变为 password 认证且连接使用新密码；AC2 点 × 清除凭据标签后保存不再引用旧凭据；AC3 继续选择已存凭据并编辑的既有流程不回归。
- 修复记录：
  - 根因确认：`authMethod` 内部态停留在 `credential`，密码框输入未解除 `selectedCredentialId`；`saveHost` 载荷在非凭据模式下传 `credentialId: undefined`，`updateHost` 不覆盖旧值。
  - 实际改动落点：`frontend/src/components/NewHostDialog.vue` 新增 `onPasswordInput`（绑定密码框 `@input`）与 `clearCredentialRef`（绑定 × 按钮），在用户手输或清除凭据标签时切回 `password` 模式并清空 `selectedCredentialId` / `savePasswordAsCredential`；`saveHost` 载荷在非凭据模式下显式传 `credentialId: ""` 以清除旧引用。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 编辑凭据认证主机仅输入新密码保存后主机为密码认证且连接使用新密码；② 点 × 清除凭据标签后保存不再引用旧凭据；③ 继续选择已存凭据并编辑回写仍正常。

### DEF-42（P2）SftpPanel 切 tab/并发导航时列表响应乱序覆盖
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：远端列目录较慢时切换活动终端 tab 或快速双击目录/上级/刷新
- 涉及位置：`frontend/src/components/SftpPanel.vue` `refresh`（基线 :344-360）、`syncWithActiveTab`（基线 :489-544）、`commitPathInput`（基线 :617-646）、`locateToTerminalCwd`（基线 :374-416）
- 触发条件 / 复现步骤：远端 `list` 较慢时切换活动终端 tab，或快速双击目录/上级/刷新产生多个并发请求。
- 实际 vs 预期：实际旧响应晚到后覆盖新 tab/新目录的 `entries`、清空 `selected`、写入 `error` 并提前结束 `loading`；预期丢弃过期响应，只让最新请求控制当前会话列表与状态。
- 根因：`syncWithActiveTab` 有 `syncSeq` 守卫，但其调用的 `refresh()` 无请求序号/会话校验；`commitPathInput` 的 catch/finally 与 `locateToTerminalCwd` 失败路径也无会话守卫；代码路径已确认。
- 修复方向：为所有列目录入口统一请求序号与会话 id 校验，过期响应全部丢弃，finally 仅由最新请求复位 loading。
- 验收标准：AC1 慢响应期间切 tab，旧 tab 返回不覆盖新 tab 列表/选中/错误/loading；AC2 快速连续导航仅最后一次结果生效；AC3 切换会话导致的失败不污染新会话。
- 修复记录：
  - 根因确认：`syncWithActiveTab` 的 `syncSeq` 未下沉到 `refresh()`，旧会话的列目录响应晚到后无条件写 `entries`/`selected`/`error`/`loading`；`commitPathInput` 与 `locateToTerminalCwd` 的失败路径也无会话守卫。
  - 实际改动落点：`frontend/src/components/SftpPanel.vue` 新增 `refreshSeq` 并在 `refresh()` 的结果/异常/finally 处校验序号与 `sessionId`；`syncWithActiveTab` 开始时递增 `refreshSeq` 使上一会话响应失效；`commitPathInput` catch/finally 与 `locateToTerminalCwd` 失败路径补会话校验。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 慢列目录期间切 tab，旧返回不覆盖新 tab；② 快速双击目录/刷新仅最后结果生效；③ 切会话导致的失败不污染新会话。

### DEF-43（P2）DirComparePanel 删除失败仍清空选择集且列表残留
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：文件穿梭删除选中项（本地或远端）
- 涉及位置：`frontend/src/components/DirComparePanel.vue` `deleteOn` / `deleteSelected`（基线 :318-356）；`frontend/src/stores/dirCompareStore.ts` `remove`（基线 :757-798）
- 触发条件 / 复现步骤：删除选中项时后端 `local_remove` / `sftp_remove` 失败（权限不足、文件占用、部分成功部分失败）。
- 实际 vs 预期：实际 store `remove` 捕获异常后正常 resolve，面板 `.then(clearSelectionOn)` 无条件清空勾选；且条目列表仅在全部成功后过滤，已删条目残留；预期失败保留选择并同步/刷新列表。
- 根因：`remove` 吞异常返回 `Promise<void>`，调用方把 resolve 当成功；代码路径已确认。
- 修复方向：`remove` 返回成功/失败结果或上抛错误，调用方按结果清理选择；部分失败后刷新该侧目录以同步真实状态。
- 验收标准：AC1 单条删除失败后保留该项勾选并提示失败；AC2 多条部分成功失败后列表刷新，已删消失、未删保留且勾选保留未删项；AC3 全部成功时清空选择与提示行为不回归。
- 修复记录：
  - 根因确认：`dirCompareStore.remove` 捕获异常后正常 resolve `<void>`，`DirComparePanel` 的 `.then(clearSelectionOn)` 把 resolve 当成功；列表仅在全部成功后过滤，部分删除的条目残留。
  - 实际改动落点：`frontend/src/stores/dirCompareStore.ts` `remove` 改为返回 `Promise<boolean>`，catch 中先 `browse(..., { keepNotice: true })` 刷新该侧列表再提示失败并返回 false；`frontend/src/components/DirComparePanel.vue` `deleteOn` / `deleteSelected` 仅在返回 true 时清空对应侧选择集。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 单条删除失败保留勾选并提示；② 部分成功失败后列表刷新且未删项保留勾选；③ 全部成功仍清空选择与提示。

### DEF-44（P2）UpdateDialog 多次检查更新响应乱序覆盖
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：检查更新请求未返回时关闭并重新打开弹窗触发第二次检查
- 涉及位置：`frontend/src/components/UpdateDialog.vue` `check`（基线 :89-111）、`watch(showUpdateDialog)`（基线 :145-160）
- 触发条件 / 复现步骤：检查请求未返回时关闭并重新打开弹窗，触发第二次 `check()`。
- 实际 vs 预期：实际较早的慢请求晚返回后覆盖较新的 `info`/`state`/`errText`；预期只接受最近一次检查的结果。
- 根因：`check()` 无请求序号或取消机制，每次打开直接并发发起；代码路径已确认。
- 修复方向：给 `check()` 加单调递增序号，仅最新序号可写入结果与状态；或在弹窗关闭时忽略在途结果。
- 验收标准：AC1 先发慢请求后发快请求，快请求结果保持不被慢请求覆盖；AC2 关闭弹窗期间的过期结果不写状态；AC3 单次检查成功/失败提示不回归。
- 修复记录：
  - 根因确认：`check()` 无请求序号，关闭重开弹窗并发起多次 `check_update` 时，较早慢响应晚到覆盖较新 `info`/`state`/`errText`。
  - 实际改动落点：`frontend/src/components/UpdateDialog.vue` 新增 `checkSeq`，`check()` 在成功与 catch 分支校验序号，仅最新请求写入状态；`close()` 递增序号使在途结果失效。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 慢请求后发快请求，结果保持快请求；② 关闭弹窗期间过期结果不写状态；③ 单次检查成功/失败提示不回归。

### DEF-45（P2）NewHostDialog 选择已存凭据异步结果乱序覆盖
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：新建/编辑主机弹窗的已存密码下拉选择
- 涉及位置：`frontend/src/components/NewHostDialog.vue` `pickCredential`（基线 :78-89）、编辑回填（基线 :152-203）、下拉模板（基线 :410）
- 触发条件 / 复现步骤：快速先后选择凭据 A/B；或 `credential_get` 未返回时关闭重开/切换编辑主机；或 A 失败前已选 B。
- 实际 vs 预期：实际晚到的 A 响应覆盖当前密码和空用户名；A 失败时 catch 清掉当前选中的 B；预期选择/上下文变化后丢弃旧响应。
- 根因：`await ks.getCredential(id)` 后无请求令牌或当前选择校验；代码路径已确认。
- 修复方向：以递增请求令牌 + 当前 `selectedCredentialId`/弹窗打开态校验响应，过期响应与过期失败均忽略。
- 验收标准：AC1 快速选 A 后选 B，仅 B 的密码/用户名生效；AC2 A 失败不影响已选 B；AC3 关闭重开弹窗后旧响应不回填。
- 修复记录：
  - 根因确认：`pickCredential` 在 `await ks.getCredential(id)` 后无请求令牌或当前选择校验，晚到的旧响应与旧 catch 都会覆盖当前状态。
  - 实际改动落点：`frontend/src/components/NewHostDialog.vue` 新增 `credentialPickSeq`，`pickCredential` 成功与 catch 分支校验序号、弹窗打开态与当前 `selectedCredentialId`；弹窗打开/切换编辑目标 watch 递增序号作废旧请求。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 快速选 A 后选 B 仅 B 生效；② A 失败不影响已选 B；③ 关闭重开或切换编辑主机后旧响应不回填。

### DEF-46（P2）SshKeysPanel 二次编辑凭据异步乱序/覆盖新建弹窗
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：密码库二次编辑与新建凭据弹窗
- 涉及位置：`frontend/src/components/SshKeysPanel.vue` `openCredEdit` / `openNewCred` / `confirmCred`（基线 :145-190）
- 触发条件 / 复现步骤：快速点击不同凭据编辑按钮；或点击编辑后在其 `credential_get` 返回前打开「新建凭据」。
- 实际 vs 预期：实际迟到响应覆盖 `editingCredId`/`credId`/`credUser`/`credPw`，显示或保存错误凭据，甚至把新建弹窗变成编辑旧凭据；预期最后一次操作生效。
- 根因：`openCredEdit` 异步返回后未校验请求令牌或弹窗/编辑态是否变化；代码路径已确认。
- 修复方向：为编辑打开请求加令牌并在 await 后校验弹窗仍为同一编辑态；打开新建弹窗时递增令牌令旧请求失效。
- 验收标准：AC1 快速点两个凭据编辑仅后者回填；AC2 编辑请求未回时点新建，弹窗保持新建态不被旧响应改写；AC3 正常二次编辑回填与保存不回归。
- 修复记录：
  - 根因确认：`openCredEdit` 在 `await ks.getCredential(id)` 后无条件写编辑态字段，`openNewCred` / `closeCredModal` 不与在途请求互锁。
  - 实际改动落点：`frontend/src/components/SshKeysPanel.vue` 新增 `credEditSeq`，`openCredEdit` 在 await 后校验序号；`openNewCred` 与 `closeCredModal` 递增序号作废旧请求。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 快速点两个编辑仅后者回填；② 编辑请求未回时点新建仍保持新建态；③ 正常二次编辑回填与保存不回归。

### DEF-47（P2）SshKeysPanel 生成/导入/凭据弹窗缺少防重复提交
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：SSH 密钥生成、私钥导入、密码库新建/编辑弹窗
- 涉及位置：`frontend/src/components/SshKeysPanel.vue` `confirmGen` / `confirmImport` / `confirmCred`（基线 :114-143、:179-190）、弹窗按钮（基线 :258-279、:313-315、:350-352）
- 触发条件 / 复现步骤：生成弹窗输入框快速按两次 Enter；导入或凭据弹窗双击确定/重复 Enter。
- 实际 vs 预期：实际并发调用 `key_generate`/`key_import`/`credential_create`；先完成请求重置 `busy=false`，后一失败覆盖成功提示；预期忙态拦截重复提交并统一禁用入口。
- 根因：提交函数无 `ks.busy` 守卫，仅生成按钮绑定了 `:disabled`；代码路径已确认。
- 修复方向：三个提交入口统一以组件级提交锁与 `ks.busy` 守卫拦截重复调用，按钮同步禁用。
- 验收标准：AC1 快速连按 Enter/双击确定只发出一次 IPC；AC2 提交中按钮禁用且不会相互覆盖结果提示；AC3 正常失败后允许重试。
- 修复记录：
  - 根因确认：`confirmGen` / `confirmImport` / `confirmCred` 均无 `ks.busy` 或组件级提交锁，输入框 Enter 直接绕过按钮 `:disabled`。
  - 实际改动落点：`frontend/src/components/SshKeysPanel.vue` 新增 `submitting` 提交锁，三个提交函数在入口拦截并在 finally 释放；生成/导入/凭据确认按钮同步绑定 `:disabled`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 快速连按 Enter/双击确定只发一次 IPC；② 提交中按钮禁用、提示不互相覆盖；③ 失败后 finally 释放锁可重试。

### DEF-48（P1）群发栏可重复触发，且异步返回后清空新输入（IPC 失败未捕获）
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对；评审清单两组重复提出，已合并）
- 影响范围：命令群发输入栏（`BroadcastBar.vue`）
- 涉及位置：`frontend/src/components/BroadcastBar.vue` `sendBroadcast`（基线 :26-42）、模板（基线 :53-63）
- 触发条件 / 复现步骤：输入命令后在 `broadcast_command` 返回前再次按 Enter 或双击 ▶；或等待期间用户继续输入下一条命令；或 IPC 失败。
- 实际 vs 预期：实际无在途锁，同一 `broadcastInput` 被多次调用导致命令在所有目标 PTY 重复执行；`broadcastInput.value = ""` 位于 await 之后，把等待期间新输入一并清掉；IPC 失败产生未捕获 rejection 且无提示；预期同一时刻只允许一次发送、发送时快照本次内容并清空（保留期间新输入）、失败给出提示。
- 根因：发送状态未锁定，清空时机放在 await 之后且未做快照，未捕获 Promise rejection；代码路径已确认。
- 修复方向：加发送中锁并在 await 前快照/清空本次文本，发送按钮与回车在途禁用，catch 提示失败；另补 IME 组字判断（见 DEF-55）。
- 验收标准：AC1 在途期间重复 Enter/点击不会重复发送；AC2 发送后立即清空本次内容且等待期间新输入保留；AC3 IPC 失败有错误提示且无未捕获 rejection；AC4 空输入不发送。
- 修复记录：
  - 根因确认：`sendBroadcast` 无在途锁、`broadcastInput.value = ""` 在 `await` 之后、且 `session.broadcastCommand` 的 rejection 未捕获。
  - 实际改动落点：`frontend/src/components/BroadcastBar.vue` 新增 `sending` 锁与 `showSendTip`，在 await 前快照并清空本次文本、按钮在途禁用，catch 显示 `broadcast.sendFailed` 提示并 finally 释放锁；`frontend/src/lib/i18n/{zh,en}-dialogs.ts` 补失败文案。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC4 需实机确认——检查点：① 慢群发期间连按 Enter/点 ▶ 仅发送一次；② 发送后立即清空且等待期间新输入保留；③ IPC 失败显示提示且无控制台未捕获异常；④ 空输入或无目标不发送。

### DEF-49（P2）BroadcastTargetDialog 失效目标 key 残留导致计数/确认错乱
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：群发目标选择弹窗
- 涉及位置：`frontend/src/components/BroadcastTargetDialog.vue` `selected` / `selectedCount` / `confirm`（基线 :88-131、:175-177）
- 触发条件 / 复现步骤：选择某已打开会话为群发目标后关闭该源终端 tab，再打开群发目标弹窗。
- 实际 vs 预期：实际列表无勾选项但 `selectedCount` 仍统计失效 key，确认按钮可用；确认时只按当前候选生成 targets，静默丢弃失效目标，仅剩失效项时提交空列表；预期选中集只统计当前有效候选。
- 根因：`selected` 直接由旧 `broadcastTargets` key 初始化，未与 `openSessions`/`managedHosts` 求交；代码路径已确认。
- 修复方向：初始化与计算 `selectedCount` 时先把 `selected` 限定在当前候选 key 集合内，确认时同步清理旧 `broadcastTargets`。
- 验收标准：AC1 源 tab 关闭后重开弹窗，勾选数为实际有效候选数、确认按钮按有效数置灰/可用；AC2 仅剩失效目标时确认按钮不可用；AC3 有效目标勾选/取消不回归。
- 修复记录：
  - 根因确认：`selected` 直接由旧 `broadcastTargets` 的 key 初始化，未与 `openSessions` / `managedHosts` 求交，`selectedCount` 统计失效 key。
  - 实际改动落点：`frontend/src/components/BroadcastTargetDialog.vue` 新增 `validKeys` 计算，`selected` 初始化过滤失效 key，`selectedCount` 只统计当前有效候选。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 源 tab 关闭后重开弹窗勾选数为有效候选数；② 仅剩失效目标时确认按钮不可用；③ 有效目标勾选/取消不回归。

### DEF-50（P2）SftpPanel 双击/上级/回起始目录失败后保留失败路径
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：文件管理面板目录导航（双击目录、上级、回起始目录）
- 涉及位置：`frontend/src/components/SftpPanel.vue` `onDblClick` / `goUp` / `goHome`（基线 :576-607）、`refresh`（基线 :344-360）、`commitPathInput`（基线 :611-646）
- 触发条件 / 复现步骤：双击无权限或已删除目录，或从可读目录点击上级/回起始目录后目标不可访问。
- 实际 vs 预期：实际先改 `currentPath` 再刷新，失败后路径栏停在新路径、列表被清空并显示错误；预期列目录失败保持原目录与原列表（与路径输入提交失败回滚一致）。
- 根因：导航先乐观写 `currentPath`，`refresh()` 失败不回滚且清空 `entries`；代码路径已确认。
- 修复方向：导航先试探列目录成功后再提交 `currentPath`（复用 `commitPathInput` 的校验后切换语义），失败保留原目录与原列表并提示。
- 验收标准：AC1 双击不可访问目录失败后路径栏与列表维持原状并提示错误；AC2 上级/回起始目录不可访问时同样回滚；AC3 正常导航与刷新不回归。
- 修复记录：
  - 根因确认：`onDblClick` / `goUp` / `goHome` 先乐观写 `currentPath` 再 `refresh()`，失败不回滚且清空 `entries`。
  - 实际改动落点：`frontend/src/components/SftpPanel.vue` 新增 `navigateTo(path)`，先列目录成功再提交 `currentPath`/`entries`/`selected`，失败保留原目录与原列表并提示，且校验会话 id 与 `refreshSeq`；三个导航入口统一改走 `navigateTo`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 双击无权限/已删除目录失败后路径栏与列表不变并提示；② 上级/回起始目录不可访问时同样回滚；③ 正常导航与刷新不回归。

### DEF-51（P1）命令补全在带前导空格时写入错误后缀并污染命令与历史
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：提示符后带前导空格输入部分命令时的历史/目录/参数候选补全（幽灵提示、Alt+L / → / Alt+Enter / Alt+N）
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `refreshSuggest`（基线 :4040）、`ghostText`（基线 :3586）、`acceptItem`（基线 :4141）、`acceptAndSubmitSuggest`（基线 :4191）
- 触发条件 / 复现步骤：在提示符后输入若干空格再输入部分命令（如 `  gi`），使用历史候选（如 `git status`）。
- 实际 vs 预期：实际匹配用 `lineBuf.trimStart()`，但幽灵续写与采用按 `item.command.slice(lineBuf.length)` 计算，因 `lineBuf` 长度含前导空格，写入 `git status` 第 4 位之后内容（如 `status`），屏幕变为 `gi status`（缺 t），`lineBuf` 却被替换为完整 `git status`，回车提交/历史与实际执行不一致；预期幽灵续写与采用后缀都基于 `trimStart()` 后已输入长度，屏幕、缓冲、实际命令一致。
- 根因：前缀匹配裁剪了前导空白，后缀偏移量未同步裁剪；代码路径已确认。
- 修复方向：统一以 `prefix = lineBuf.trimStart()` 的长度计算后缀切片，且保持 `lineBuf` 与真实输入行一致（或拒绝前导空格参与历史补全）。
- 验收标准：AC1 `  gi` 采用 `git status` 后屏幕与 PTY 实际执行一致；AC2 幽灵文字预览与采用结果一致；AC3 Alt+Enter 提交与命令历史登记内容一致；AC4 无前导空格的补全不回归。
- 修复记录：
  - 根因确认：历史匹配用 `lineBuf.trimStart()`，而 `ghostText` / `acceptItem` / `acceptAndSubmitSuggest` 用含前导空格的 `lineBuf.length` 裁后缀；目录与参数候选的 command 也以含前导空格的 `lineBuf` 构造。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` 新增 `suggestBaseLen()` / `leadingInputSpaces()`，幽灵文字与两处采用统一按去前导空白长度裁后缀并保留前导空白写回 `lineBuf`；`buildCdDirSuggestions` 与 `buildArgSuggestions` 的调用改以去前导空白前缀构造候选 command。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC4 需实机确认——检查点：① 输入 `  gi` 采用 `git status` 后屏幕与 PTY 均为 `  git status`；② 幽灵文字与采用结果一致；③ Alt+Enter 提交与历史登记一致；④ 无前导空格与 cd/参数补全不回归。

### DEF-52（P2）围字/双宽字符的 ANSI 背景块只铺一半宽度
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：带非默认背景色的 CJK/全角字符（如 `printf '\e[41m中文\e[0m'`、带底色 `ls --color` 中文文件名、状态行）
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `drawLine` 背景绘制（基线 :873-878）与 `hasWide` 分支（基线 :890-900）
- 触发条件 / 复现步骤：输出带非默认背景色的 CJK/全角字符。
- 实际 vs 预期：实际 `fillRect(startX, rowY, run.text.length * cellW, cellH)` 按 UTF-16 码元数算宽度，'中' 的 `.length` 为 1 但占 2 格，背景只覆盖前半格；预期背景宽度按显示列数（宽字符 2 格）计算，与 `hasWide` 分支的 x 推进一致。
- 根因：背景尺寸用字符串长度而非显示列宽；代码路径已确认。
- 修复方向：背景宽度按 run 的显示列宽求和（宽字符计 2），可与 `hasWide` 判定共用一次遍历或缓存列宽。
- 验收标准：AC1 纯中文带背景输出底色铺满每个汉字两格且无错位；AC2 中英混排带背景输出底色与字符对齐；AC3 纯 ASCII 绘制性能不回归（热路径零额外分配）。
- 修复记录：
  - 根因确认：`drawLine` 背景宽度用 `run.text.length * cellW`（UTF-16 码元数），而 `hasWide` 分支按显示列宽推进 x。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` `drawLine` 将 `hasWide` 判定前移，背景宽度在含宽字符时按显示列宽求和（宽字符计 2），纯 ASCII 仍走 `length * cellW` 零额外遍历。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① `printf '\e[41m中文\e[0m'` 底色铺满两格/字；② 中英混排底色与字符对齐；③ 纯 ASCII 输出与滚动性能不回归。

### DEF-53（P2）右键菜单打开时按 Esc 会同时向 shell 发送 ESC 并清空行缓冲
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：终端内容右键菜单打开期间的 Esc 键
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `onGlobalKeydown`（基线 :6140-6152、:6163）、`onKeydown` Escape 分支（基线 :4699-4708）、`onCompositionEnd`（基线 :4833）、右键菜单焦点（基线 :6108）
- 触发条件 / 复现步骤：终端有内容时右键打开上下文菜单，按 Esc 关闭菜单。
- 实际 vs 预期：实际捕获阶段 `onGlobalKeydown` 只调用 `closeCtxMenu()`，未 `preventDefault`/`stopPropagation`；事件继续到已聚焦的 IME 承载层，`onKeydown` 走 Escape 分支清空 `lineBuf` 并最终 `sendKey()` 把 Escape 发给 PTY（清掉 shell 当前输入/打断 TUI）；预期 Esc 仅在菜单打开时关闭菜单，不产生任何终端输入。
- 根因：全局菜单关闭逻辑未消费事件，也未在 IME 键盘处理入口短路；代码路径已确认。
- 修复方向：菜单打开时捕获阶段 `preventDefault` + `stopPropagation` 消费 Esc，或由 IME 入口检查菜单态直接短路。
- 验收标准：AC1 右键菜单打开时按 Esc 仅关闭菜单，shell 当前输入与行缓冲不变；AC2 top/vim 等 TUI 中右键菜单 Esc 不打断程序；AC3 菜单未打开时 Esc 正常送终端与清行缓冲不回归。
- 修复记录：
  - 根因确认：捕获阶段 `onGlobalKeydown` 只调用 `closeCtxMenu()` 未消费事件，Esc 继续到达 IME 承载层触发清行缓冲与 `sendKey()`。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` `onGlobalKeydown` 仅在 `ctxMenu.value` 非空时 `preventDefault()` + `stopPropagation()` 并关闭菜单；菜单未打开时 Esc 行为不变。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 右键菜单打开时按 Esc 仅关菜单、shell 输入不变；② TUI 中右键菜单 Esc 不打断程序；③ 菜单关闭时 Esc 正常送终端。

### DEF-54（P2）开启「选择即复制」后，双击/三击选词选区不复制
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：开启 `copyOnSelect` 时的双击选词与三击选行手势
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `onMouseDown`（基线 :6506-6515）、`onMouseUp`（基线 :6613-6624）
- 触发条件 / 复现步骤：设置开启 `copyOnSelect`，双击选中单词或三击选中整行后松开鼠标。
- 实际 vs 预期：实际 `e.detail === 2/3` 分支只设置 `selection`，未置 `selecting = true`；`onMouseUp` 的 `copyOnSelect` 复制逻辑只在 `if (selecting)` 内执行；拖拽选择可正常复制；预期任何形成有效选区的选择手势在松手时都触发选择即复制。
- 根因：复制触发条件绑定了拖拽专用状态 `selecting`，未覆盖双击/三击；代码路径已确认。
- 修复方向：把 `copyOnSelect` 判断提到 `selecting` 分支外，以「松开时存在非零选区且本次为选择手势」为条件，或让双击/三击也标记待复制状态。
- 验收标准：AC1 开启 copyOnSelect 后双击选词松手即复制该词；AC2 三击选行松手即复制整行；AC3 纯单击（零宽选区）不复制、关闭开关时不自动复制、拖拽选择不回归。
- 修复记录：
  - 根因确认：`onMouseUp` 的 `copyOnSelect` 复制只在 `if (selecting)` 内，而 `e.detail === 2/3` 分支只设置 `selection` 不置 `selecting`。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` `onMouseUp` 新增 `else if (e.detail >= 2 && selection && cfg.config.copyOnSelect) copySelection()`，不复用拖拽态 `selecting` 以免松手后移动鼠标误扩展选区。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 开启 copyOnSelect 双击选词复制；② 三击选行复制；③ 单击不复制、关闭开关不自动复制、拖拽选择不回归。

### DEF-55（P2）命令群发输入框回车未过滤 IME 组字
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：中文输入法在命令群发输入框确认候选时
- 涉及位置：`frontend/src/components/BroadcastBar.vue` 模板（基线 :61）
- 触发条件 / 复现步骤：中文输入法输入群发命令时按 Enter 确认候选/上屏。
- 实际 vs 预期：实际 `@keydown.enter.exact.prevent="sendBroadcast"` 无 `e.isComposing`/`keyCode===229` 判断，组字确认阶段的 Enter 也会触发发送并阻止输入法上屏，可能把未完成拼音当作命令群发出去；预期 IME 组字阶段 Enter 交给输入法，仅在非组字状态发送。
- 根因：键盘事件处理未检查组合态；代码路径确定，WebView2 + 中文输入法的具体事件序列待探针确认。
- 修复方向：改为显式 keydown 处理函数，先判断 `e.isComposing || e.keyCode === 229` 直接放行，并与 DEF-48 的发送锁统一。
- 验收标准：AC1 中文输入法选词回车不上屏为群发命令、不发送；AC2 上屏后非组字回车正常发送；AC3 英文直接输入回车发送不回归。
- 修复记录：
  - 根因确认：`@keydown.enter.exact.prevent` 无条件拦截 Enter，未区分 `e.isComposing` / `keyCode === 229`。
  - 实际改动落点：`frontend/src/components/BroadcastBar.vue` 新增 `onEnter(e)`，组字态与带修饰键组合直接放行，普通回车 `preventDefault()` 后调用 `sendBroadcast()`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认（WebView2 + 中文输入法事件序列待探针）——检查点：① 选词回车正常上屏且不发送；② 上屏后非组字回车发送；③ 英文输入回车发送不回归。

### DEF-56（P3）IME 上屏的密码不会标记 passwordTyped，Enter 可能被替换为已存凭据
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：sudo 等密码提示出现密码候选时使用中文/日文输入法上屏密码
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `onCompositionEnd`（基线 :4844-4868）、`onImeInput`（基线 :4897）、`onKeydown` 密码候选分支（基线 :4613）
- 触发条件 / 复现步骤：sudo 等密码提示出现候选时，使用中文/日文输入法把密码上屏，然后按 Enter。
- 实际 vs 预期：实际 `onCompositionEnd` 路径漏掉 `if (passwordCandidates.value.length) passwordTyped = true;`，`onImeInput` 又因 `imeInputGuardUntil` 丢弃紧随 input，`passwordTyped` 仍为 false，Enter 进入候选采用分支，用已存密码替换用户手输内容；预期任何方式手输字符（含 IME 上屏）后 Enter 交还终端，不采用候选覆盖。
- 根因：密码候选分支的「用户已输入」状态在 compositionend 路径未同步；代码路径已确认。
- 修复方向：在 `onCompositionEnd` 有文本上屏时同步设置 `passwordTyped = true`（与 `onImeInput` 一致）。
- 验收标准：AC1 IME 上屏密码后按 Enter 直接提交手输内容、不替换为凭据密码；AC2 未手输时 Enter 采用候选的既有行为不回归；AC3 普通命令 IME 输入不回归。
- 修复记录：
  - 根因确认：`onCompositionEnd` 漏设 `passwordTyped`，紧随的 `input` 又被 `imeInputGuardUntil` 丢弃，Enter 进入候选采用分支。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` `onCompositionEnd` 有文本上屏时同步 `if (passwordCandidates.value.length) passwordTyped = true;`，与 `onImeInput` 一致。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① IME 上屏密码后 Enter 提交手输内容；② 未手输 Enter 采用候选不回归；③ 普通命令 IME 输入不回归。

### DEF-57（P3）Ctrl+A 全选漏掉最后一列
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：终端全选快捷键及其后的复制/高亮
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `selectAll`（基线 :4378）、`rowSubText`（基线 :4960-4972）、三击整行（基线 :6507）
- 触发条件 / 复现步骤：终端末行第 `cols-1` 列有字符时按全选快捷键，再复制。
- 实际 vs 预期：实际全选设置 `ec: cols - 1`，但选区终点是排他列（`rowSubText` 在 `col >= c1` 时停止，三击整行用 `ec: snapshot.cols`），末行最后一列字符不会被复制，选区高亮也少一格；预期全选包含整行所有列，末行终点应为 `snapshot.cols`。
- 根因：全选终点按包含式误写为 `cols - 1`；代码路径已确认。
- 修复方向：把全选终点改为 `cols`，与三击整行和排他列约定一致。
- 验收标准：AC1 末行最后一列有字符时 Ctrl+A 后复制包含该字符；AC2 选区高亮覆盖到最后一列；AC3 非末行与宽字符行选区不回归。
- 修复记录：
  - 根因确认：全选终点 `ec: cols - 1` 按包含式书写，而 `rowSubText` / 选区高亮按排他列处理，末行最后一列被排除。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` 全选分支终点改为 `ec: cols`（与三击整行一致）。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 末行最后一列有字符时 Ctrl+A 复制包含该字符；② 高亮覆盖到最后一列；③ 非末行与宽字符行选区不回归。

### DEF-58（P3）`eventCombo` 用 Shift 后的 `e.key`，配置 Shift+数字/标点组合永不命中
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：配置中使用 Shift+数字/标点的快捷键（如 `Ctrl+Shift+,`）及非美式键盘布局
- 涉及位置：`frontend/src/lib/shortcuts.ts` `normalizeKey` / `eventCombo` / `comboMatches`（基线 :25-28、:53-62、:70-76）
- 触发条件 / 复现步骤：在设置中把快捷键配成 `Shift+1`、`Ctrl+Shift+,` 等，或按 Shift 切标点。
- 实际 vs 预期：实际按下 `Ctrl+Shift+,` 时 `e.key` 为 `<`，`eventCombo` 得到 `Ctrl+Shift+<`；配置归一化为 `Ctrl+Shift+Comma`，两者不相等，快捷键静默失效（字母组合不受影响）；预期 Shift+数字/标点按物理键位/未 Shift 字符归一化，与配置一致。
- 根因：事件侧取 `e.key`（已应用 Shift 映射）而未用 `e.code` 或未 Shift 基础键；代码逻辑确认，实机键值取决于键盘布局。
- 修复方向：事件侧结合 `e.code`（`Key*`/`Digit*`/`Comma` 等）推导未 Shift 主键名，保持与 `normalizeCombo` 同一命名空间。
- 验收标准：AC1 `Ctrl+Shift+,` 与 `Shift+1` 等配置按对应物理键触发；AC2 字母组合与 `Ctrl+Shift+P` 不回归；AC3 非美式布局下可按键位命中。
- 修复记录：
  - 根因确认：`eventCombo` 取 `e.key` 已被 Shift 改写，与 `normalizeCombo` 的未 Shift 主键名不匹配。
  - 实际改动落点：`frontend/src/lib/shortcuts.ts` 新增 `CODE_BASE_KEY`，`eventCombo` 在 `e.shiftKey` 时按 `e.code` 还原物理主键再归一化。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① `Ctrl+Shift+,` / `Shift+1` 按物理键命中；② `Ctrl+Shift+P` 等字母组合不回归；③ 非美式布局按键位命中。

### DEF-59（P3）历史前缀树容量截断后，删除高频项不会回补候选
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：同一前缀下历史命令超过 `SUGGEST_CAP=16` 时删除靠前条目
- 涉及位置：`frontend/src/lib/historyTrie.ts` `SUGGEST_CAP`（基线 :18）、`remove`（基线 :34-45）、`placeHit`（基线 :88-98）
- 触发条件 / 复现步骤：同一前缀（如 `git`/`cargo`）下历史命令超过 16 条，在历史面板删除或批量删除其中靠前条目后继续输入该前缀。
- 实际 vs 预期：实际建树时每个节点只保留前 16 条，排名 17+ 的条目未进入任何节点；`remove` 只从现有 `hits` 删除，不把被截断条目补位，删除后补全候选变少甚至漏掉仍存在的历史命令，直到重建树（重启/清空/空闲全量重建）；预期删除后剩余历史中仍有足够候选按频度补全。
- 根因：基于容量截断的节点无法在删除时回填；代码路径确认，触发需前缀下超过 16 条命令。
- 修复方向：在节点保留按频度排序的全量键索引（或删除后从全量历史/排序索引回填被截断条目），维持查询 O(前缀长度) 与内存上限。
- 验收标准：AC1 同前缀 >16 条时删除前 3 条，后续 `suggest` 由第 17+ 条按频度补位至上限；AC2 删除不存在的条目不影响候选；AC3 常规插入/排序/大小写不敏感不回归。
- 修复记录：
  - 根因确认：建树时 `placeHit` 将每节点 `hits` 截断到 16，排名第 17+ 条目未进树，`remove` 无法补位。
  - 实际改动落点：`frontend/src/lib/historyTrie.ts` 节点保留全量有序 `hits`，`placeHit` 取消截断，`suggest` 输出按 `min(limit, SUGGEST_CAP)` 截断。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；Node 直接加载 `historyTrie.ts` 验证 20 条同前缀条目删除前 3 条后 `suggest("git ", 16)` 返回 16 条且包含第 19 条补位，无重复、无已删项，删除不存在条目不改变候选。AC1-AC3 需实机确认——检查点：① 历史面板删除高频条目后输入前缀按频度补位至上限；② 删除不存在条目不影响候选；③ 常规插入/排序/大小写不敏感不回归。

### DEF-60（P3）Git 提交气泡功能区回车未过滤 IME 组字
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：Git 提交信息 AI 气泡的功能号输入框
- 涉及位置：`frontend/src/components/GitAiToast.vue` 输入框（基线 :50）
- 触发条件 / 复现步骤：在功能号输入框用中文输入法输入并按 Enter 确认候选。
- 实际 vs 预期：实际 `@keydown.enter.stop.prevent="gitAi.generate()"` 无 `isComposing` 判断，会把候选确认回车当作生成提交信息，并阻止输入法上屏；预期组字回车只交给输入法，非组字回车才触发生成。
- 根因：与 DEF-55 同类的 IME 组合态缺失判断；代码路径确定，WebView2 中文输入法事件序列待探针确认。
- 修复方向：显式 keydown 处理函数先判断 `e.isComposing || e.keyCode === 229` 放行，再 `stop.prevent` 触发生成。
- 验收标准：AC1 中文输入法选词回车不触发生成且文字正常上屏；AC2 上屏后非组字回车触发生成；AC3 英文直接输入回车不回归。
- 修复记录：
  - 根因确认：`@keydown.enter.stop.prevent` 未区分 IME 组字态，候选确认回车被拦截并触发生成。
  - 实际改动落点：`frontend/src/components/GitAiToast.vue` 新增 `onIssueEnter`，`isComposing`/`keyCode===229` 直接放行，否则阻止默认与冒泡后调用 `gitAi.generate()`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 中文输入法选词回车不上屏被拦截、不触发生成；② 上屏后回车触发生成；③ 英文直接输入回车不回归。

### DEF-61（P3）断线会话仍可被文件面板/拖拽写入路径
- 状态：已修复
- 发现：2026-12-25（代码审读 / 评审清单核对）
- 影响范围：SSH 会话断开（显示重连遮罩）时的路径插入/拖放
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `insertPaths` / `onPathInsert` / `onPathDrop`（基线 :5927-5973）、`onKeydown` 断线守卫（基线 :4303）
- 触发条件 / 复现步骤：SSH 会话断开时，从文件面板触发「插入路径」或把文件拖到该终端区域。
- 实际 vs 预期：实际 `insertPaths` / `onPathInsert` / `onPathDrop` 未检查 `props.disconnected`，仍调用 `beginInput`/`write_session` 并可能滚回视口；键盘入口 `onKeydown` 有断线守卫但路径入口没有；预期断线态下忽略一切输入注入，直到重连成功。
- 根因：输入守卫只加在键盘处理，未覆盖事件/拖拽注入路径；代码路径确认（影响有限：后端会话已无则写入失败，但前端缓冲/状态被推进）。
- 修复方向：把 `props.disconnected` 守卫前移到 `insertPaths`，与键盘入口保持一致（AI 输入行也按断线态决定）。
- 验收标准：AC1 断线时文件面板插入路径与拖拽路径均不触发 `write_session`、不改变输入跟踪/视口；AC2 重连恢复后路径插入正常；AC3 键盘断线守卫不回归。
- 修复记录：
  - 根因确认：断线守卫只加在 `onKeydown`，`insertPaths` 这条事件/拖拽注入路径缺少同一检查。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` `insertPaths` 入口增加 `props.disconnected` 判断，`onPathInsert` / `onPathDrop` 统一受守。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC3 需实机确认——检查点：① 断线时文件面板插入路径与拖拽路径均不写入终端、不改变输入跟踪/视口；② 重连恢复后路径插入正常；③ 键盘断线守卫不回归。

### DEF-62（P1）编译输出视口停在历史上方或 IME 组字态时 Ctrl+C 无法中断程序
- 状态：已修复
- 发现：2026-12-25（用户反馈 `mvn clean package` 编译中按 Ctrl+C 无反应，代码审读定位）
- 影响范围：大量输出期间（如 Maven 编译）的中断信号；中文输入法组字态下的所有终端按键
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `onKeydown`（基线 :4312-4335、:4711-4720、:4757-4765）
- 触发条件 / 复现步骤：① 跑 `mvn clean package`，向上滚动查看编译日志后按 Ctrl+C；② 中文输入法处于组字态（或 `composing` 未收到 compositionend / WebView2 报 `keyCode=229` 且 `e.key="Process"`）时按 Ctrl+C。
- 实际 vs 预期：实际 ① 视口停在历史上方，`onKeydown` Ctrl+C 分支未 `scrollToPrompt()`，中断后不再有新输出带回底部，画面无变化，观感等同无反应；② 组字守卫 `if (composing) return` / `(isComposing || keyCode===229)` 直接吞掉 Ctrl+C，`0x03` 不写 PTY，且后端 `handle_input` 也只认单字符键名。预期两种场景都能可靠下发 `0x03` 并回到提示符。
- 根因：中断信号与普通文本输入共用组字守卫；视口回底只对方向键等行编辑键做了，Ctrl+C/Esc 遗漏；代码路径已确认，WebView2 具体事件序列需实机探针。
- 修复方向：Ctrl+C 从组字守卫豁免并复位卡住的 `composing`、按物理键位 `KeyC` 兜底并把 `key` 归一化为 `"c"`；Ctrl+C/Esc 分支补 `scrollToPrompt()`。
- 验收标准：AC1 编译输出向上翻看后按 Ctrl+C，视口回到提示符且前台进程中断；AC2 中文输入法组字态下按 Ctrl+C 仍能发出 `0x03` 中断前台程序且无残留组字态；AC3 组字态下普通拼音输入与中文上屏不回归；AC4 `Ctrl+Shift+C` 复制与常规 Ctrl+C 不回归。
- 修复记录：
  - 根因确认：`onKeydown` 组字守卫在 `composing` / `keyCode=229` 时先于所有控制键 return，且 `sendKey` 直接透传 `e.key`（组字态可能为 `"Process"`，Rust `key_event_to_bytes` 返回 None）；另 Ctrl+C/Esc 分支缺 `scrollToPrompt()`，视口停历史上方时看不到中断结果。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` 新增 `isInterrupt`（按 `Ctrl+C` 与 `KeyC` 物理键位兜底），组字态命中中断时复位 `composing` 并放行，229/isComposing 守卫豁免中断，`sendKey` 对中断归一化为 `key: "c"`，Ctrl+C/Esc 分支补 `scrollToPrompt()`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。AC1-AC4 需实机确认——检查点：① `mvn clean package` 期间向上滚屏后按 Ctrl+C 回到提示符并中断；② 中文输入法组字中按 Ctrl+C 中断成功；③ 组字输入中文与 `Ctrl+Shift+C` 复制不回归。

### DEF-63（P2）输入队列满时 Ctrl+C 被丢新策略静默丢弃
- 状态：已修复
- 发现：2026-12-25（Ctrl+C 无反应专项审读）
- 影响范围：本地 PTY / SSH 会话在高频输入或后台 task 阻塞时的中断信号
- 涉及位置：`src/session/mod.rs` `SessionRegistry::send_input`（:163）、`handle_input`（:1191）；`src/channel.rs` `CHANNEL_CAP=256`（:14）；`src/session/local.rs` `term_task` 输入分支（:1086）；`frontend/src/components/TerminalCanvas.vue` `sendKey`（:4757-4765）
- 触发条件 / 复现步骤：`input_tx`（容量 256）因大量在途输入或 `term_task` 同步 `writer.write_all` 阻塞而填满时按 Ctrl+C。
- 实际 vs 预期：实际 `try_send` 丢新直接丢弃 `0x03`，`handle_input` 返回 Err 被前端 `.catch(() => {})` 静默吞掉，Ctrl+C 无反应且无任何提示；预期中断信号不被普通输入挤出，至少有一条优先通道保证送达。
- 根因：普通输入与中断信号共用容量 256 的丢新队列，且前端吞掉 IPC 失败；代码路径已确认，实机触发需构造队列饱和场景。
- 修复方向：给 `SessionHandle` 增加容量 1 的中断专用通道，`0x03` 在 `input_tx` 满时走该通道并由后台 task 优先写出（热路径避免 Vec clone）；或至少把 IPC 失败反馈给用户。
- 验收标准：AC1 构造 `input_tx` 饱和后发送 `0x03`，后台仍写出 `0x03`；AC2 常规输入顺序与零 clone 不回归；AC3 本地与 SSH 会话均适用。
- 修复记录：
  - 根因确认：`SessionRegistry::send_input` 把所有字节统一 `input_tx.try_send`（容量 256，丢新），`0x03` 与普通输入共队列；队列饱和时 IPC 返回 Err 被前端 `.catch(() => {})` 静默吞掉。
  - 实际改动落点：`src/session/mod.rs` `SessionHandle` 新增 `interrupt_tx: Sender<()>`（容量 1），`send_input` 对 `bytes == [0x03]` 走该通道，Full 视为已有中断在途（重复 Ctrl+C 幂等送达）；`src/session/local.rs` 与 `src/session/ssh.rs` 的后台循环改为 `biased` select 并优先消费 `interrupt_rx`，本地写 `&[0x03]`、SSH 写 `Cursor::new([0x03u8])`，热路径无 Vec clone。
  - 验证：`cargo fmt --all -- --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test --no-default-features`（163 passed）通过；新增单测 `session::tests::interrupt_bypasses_full_input_queue` 验证输入队列满时 `0x03` 送达、重复 Ctrl+C 幂等、普通输入仍丢新。需实机确认：AC1 高频输出/大量在途输入时 Ctrl+C 仍能中断；AC2 常规输入顺序不回归；AC3 本地与 SSH 会话均生效。

### DEF-64（P1）右键菜单打开时 Esc 被捕获消费，导致 `composing` 复位失效后全键盘无响应
- 状态：已修复
- 发现：2026-12-25（Ctrl+C 无反应专项审读，关联 DEF-53 修复的交互风险）
- 影响范围：IME 组字态下打开终端右键菜单并按 Esc 关闭的场景
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `onGlobalKeydown`（:6182-6188，DEF-53 新增 `stopPropagation`）、`onKeydown` `isDismissKey` 复位（:4318-4331）与 `if (composing) return`（:4341）
- 触发条件 / 复现步骤：中文输入法处于组字态时调出终端右键菜单，按 Esc 关闭菜单，随后继续输入或按回车。
- 实际 vs 预期：实际捕获阶段 `onGlobalKeydown` 消费 Esc 并 `stopPropagation`，`onKeydown` 的 `isDismissKey` 复位不执行，`composing` 保持 true，后续所有按键（除 DEF-62 已豁免的 Ctrl+C）都被组字守卫吞掉，表现为全键盘无响应；预期 Esc 关菜单的同时复位组字态。
- 根因：DEF-53 的菜单 Esc 消费与 IME 组字态复位共用同一按键但分别位于捕获/冒泡阶段，互不感知；代码路径已确认，实机触发时机需探针。
- 修复方向：在 `onGlobalKeydown` 消费 Esc 时同步复位 `composing`（与 `isDismissKey` 共用同一复位逻辑），或让 `onKeydown` 在菜单打开时也能收到 Esc 的复位信号。
- 验收标准：AC1 组字态打开右键菜单按 Esc 后，中文输入与回车正常响应；AC2 DEF-53「Esc 只关菜单不向 shell 发 ESC」不回归；AC3 常规组字 Esc 取消不回归。
- 修复记录：
  - 根因确认：DEF-53 将菜单 Esc 在捕获阶段 `preventDefault/stopPropagation` 消费，冒泡阶段 `onKeydown` 的 `isDismissKey` 复位不执行，`composing` 持续为 true，后续按键被组字守卫吞掉。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` 抽出 `resetImeComposing(reason)` 供 Esc / Alt+H / Ctrl+C 与菜单 Esc 共用；`onGlobalKeydown` 菜单 Esc 分支在消费 Esc 前若 `composing` 为真则调用 `resetImeComposing("ctx_menu_esc")`，并同步清空 IME 承载层与组字守卫计时。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 组字态打开右键菜单按 Esc 后中文输入与回车正常；AC2 Esc 只关菜单不向 shell 发 ESC；AC3 常规组字 Esc 取消不回归。

### DEF-65（P2）无组字态下 `keyCode=229` 吞掉 Enter/Backspace/方向键等非空格按键
- 状态：已修复
- 发现：2026-12-25（Ctrl+C 无反应专项审读）
- 影响范围：中文输入法开启但未实际组字时的终端键盘输入
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `onKeydown`（:4343-4346）
- 触发条件 / 复现步骤：微软拼音等输入法在「无组字」状态下给 Enter / Backspace / 方向键等打上 `keyCode=229` 或 `isComposing=true` 时按键。
- 实际 vs 预期：实际守卫仅对空格做例外，其余按键一律 return，表现为「回车/退格/方向键无反应」；预期只吞真实组字期间的按键，控制键与编辑键仍可达 shell。
- 根因：以 `keyCode=229` 作为组字判据过宽，而组件 `composing` 才是权威标记；代码路径已确认，具体输入法事件序列待探针（DEF-55/DEF-60 同属此类）。
- 修复方向：以 `composing` 为主判据，对 `keyCode=229` 且非组字态的控制键/编辑键放行（或按 `e.code` 与 `isComposing` 组合精确判定）。
- 验收标准：AC1 输入法无组字态下 Enter/Backspace/方向键正常送达终端；AC2 真实拼音组字不干扰输入法候选窗；AC3 中文上屏不回归。
- 修复记录：
  - 根因确认：`onKeydown` 组字守卫仅对空格豁免 `isComposing || keyCode === 229`，微软拼音等输入法在「无组字」状态下给控制/编辑键打 229 时一律 return，按键到不了 `sendKey`。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` 以 `composing` 为权威判据，无真实组字且命中 229/isComposing 时仅放行空格、Enter、Backspace、Delete、Tab、Escape、Home/End/PageUp/PageDown 与方向键；组字候选期 `"Process"`/`"Unidentified"` 等仍交还输入法，Ctrl+C 中断豁免不变。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 无组字态下 Enter/Backspace/方向键送达终端；AC2 真实拼音组字候选窗不受干扰；AC3 中文上屏不回归。

### DEF-66（P2）AI 模式下组字态 Ctrl+C 既不退出 AI 也不发中断
- 状态：已修复
- 发现：2026-12-25（Ctrl+C 无反应专项审读）
- 影响范围：AI 辅助输入行激活且中文输入法组字态时的中断信号
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `onAiKeydown`（:3533-3575，Ctrl+C 判定 :3567-3575）与 `onKeydown` `aiActive` 分支（:4362 附近）
- 触发条件 / 复现步骤：进入 AI 模式，中文输入法组字中（WebView2 报 `e.key="Process"` / `keyCode=229`）按 Ctrl+C。
- 实际 vs 预期：实际 `onAiKeydown` 先 `preventDefault/stopPropagation`，Ctrl+C 判定用 `e.key.toLowerCase() === "c"` 未命中 `"process"`，也不发 `0x03`，表现为 Ctrl+C 完全无反应；预期退出 AI 模式（与正常 Ctrl+C 一致）或发出中断。
- 根因：DEF-62 的 `isInterrupt`/`KeyC` 兜底只加在普通终端 `onKeydown`，AI 模式提前劫持了键盘且仍只按 `e.key` 判定；代码路径已确认。
- 修复方向：让 `onAiKeydown` 复用中断判定（`e.code === "KeyC"` 兜底），组字态 Ctrl+C 时复位 `composing` 并走 AI 退出。
- 验收标准：AC1 AI 模式组字态按 Ctrl+C 退出 AI 输入行且无残留组字态；AC2 普通 AI 模式 Ctrl+C 退出不回归；AC3 AI 输入行中文输入与上屏不回归。
- 修复记录：
  - 根因确认：`onKeydown` 组字态命中中断时已复位 `composing` 并进入 `onAiKeydown`，但 AI 模式 Ctrl+C 判定仍只看 `e.key.toLowerCase() === "c"`，组字态 WebView2 报 `"Process"`/`"Unidentified"` 时未命中，既不退出 AI 也不发 `0x03`。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` `onAiKeydown` Ctrl 分支新增 `e.code === "KeyC"` 物理键位兜底，命中中断时若 `composing` 为真调用 `resetImeComposing("ai_ctrl_c")`，再按既有逻辑 `dismissReply()` / `ai.close()`。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 AI 模式组字态 Ctrl+C 退出 AI 输入行且无残留组字态；AC2 普通 AI 模式 Ctrl+C 退出不回归；AC3 AI 输入行中文输入与上屏不回归。

### DEF-67（P2）右键菜单外点击关闭后未归还终端焦点，后续按键无响应
- 状态：已修复
- 发现：2026-12-25（Ctrl+C 无反应专项审读）
- 影响范围：终端右键菜单打开后点击菜单外非聚焦区域
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `closeCtxMenu`（:6155-6164）、`onGlobalPointerDown`（:6165-6170）、菜单项点击后的焦点归还（:6209-6212）
- 触发条件 / 复现步骤：打开终端右键菜单，点击菜单外的空白区域 / 状态栏等非聚焦元素关闭菜单，然后直接打字或按 Ctrl+C。
- 实际 vs 预期：实际菜单项点击路径显式 `imeEl.value?.focus()` 归还焦点，但菜单外点击只调 `closeCtxMenu()` 不放回焦点，焦点可能落到 body，后续按键到不了绑定在 `.term-ime` 的 `onKeydown`，表现为全部按键无反应；预期关闭菜单后焦点回到终端 IME 承载层。
- 根因：焦点归还只写在菜单项点击分支，未统一到菜单关闭入口；代码路径已确认，WebView2 点击非聚焦元素的实际焦点落点需实机探针。
- 修复方向：在 `closeCtxMenu()` 或 `onGlobalPointerDown` 关闭菜单后统一归还 IME 焦点（仅当菜单确曾打开且点击目标不属于其它输入控件）。
- 验收标准：AC1 菜单外点击关闭后直接打字/Ctrl+C 可送达终端；AC2 点击其它输入框关闭菜单时不抢走该输入框焦点；AC3 菜单项点击后的焦点归还与 Esc 关闭不回归。
- 修复记录：
  - 根因确认：`ctxPaste` / `finishFoldMenu` 等菜单项点击路径显式 `imeEl.value?.focus()`，但 `onGlobalPointerDown` 菜单外关闭只调 `closeCtxMenu()`，焦点随菜单卸载回落到 BODY，后续按键到不了 `.term-ime` 上的 `onKeydown`。
  - 实际改动落点：`frontend/src/components/TerminalCanvas.vue` `onGlobalPointerDown` 在关闭菜单前检查落点是否命中可聚焦控件（`input`/`textarea`/`select`/`button`/`a[href]`/`[contenteditable]`/`[tabindex]`）；非可聚焦落点时 `setTimeout(..., 0)` 延后一帧，仅在 `document.activeElement` 为空或 BODY 时归还 IME 承载层焦点，避免抢走点击目标的默认聚焦。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 菜单外点击空白/状态栏后直接打字与 Ctrl+C 可送达终端；AC2 点击其它输入框关闭菜单时不抢焦点；AC3 菜单项点击与 Esc 关闭的焦点行为不回归。

### DEF-68（P3）自定义快捷键与 shell 键位冲突时对应终端按键永不送达
- 状态：已修复
- 发现：2026-12-25（Ctrl+C 无反应专项审读）
- 影响范围：用户在设置页把应用快捷键改成与常用 shell 控制键相同的组合
- 涉及位置：`frontend/src/App.vue` `onGlobalShortcut`（:192-264，捕获阶段）、`frontend/src/components/TerminalCanvas.vue` `onKeydown` 配置化快捷键段（:4367-4399）、`src/config.rs` `ShortcutConfig`（:71-97）
- 触发条件 / 复现步骤：把 `shortcuts.copy` 改成 `Ctrl+C`（或把 `closeTab` 改成 `Ctrl+D`、`clearScreen` 改成 `Ctrl+L` 等），在终端中按该组合。
- 实际 vs 预期：实际应用快捷键优先于终端字节透传，对应 `0x03` / `0x04` 等永不写入 PTY，表现为「Ctrl+C 中断无反应」；默认配置（`copy=Ctrl+Shift+C`）无此问题，预期设置在检测到占用 shell 保留控制键时给出警告或阻止。
- 根因：配置化快捷键与终端透传共用命名空间且无冲突校验；代码路径已确认。
- 修复方向：设置页保存/合并快捷键时对保留终端控制键（如 `Ctrl+C`/`Ctrl+D`）做冲突提示，或在配置文档中明确该行为；不改动默认透传优先级。
- 验收标准：AC1 把 copy 配为 `Ctrl+C` 时设置页给出明确冲突提示；AC2 默认配置下 Ctrl+C 仍为 SIGINT、Ctrl+Shift+C 仍为复制；AC3 其它自定义快捷键不受影响。
- 修复记录：
  - 根因确认：配置化快捷键与终端字节透传共用命名空间，现有 `detectShortcutConflicts` 只检测应用内重复绑定，未把 `Ctrl+C` 等 shell 控制键纳入冲突判据。
  - 实际改动落点：`frontend/src/lib/shortcutConflicts.ts` 新增 `SHELL_RESERVED_ID` / `SHELL_RESERVED_COMBOS`（排除默认已占用的 `Ctrl+L`/`Ctrl+W` 与硬编 `Ctrl+B`），`buildShortcutEntries` 加入伪条目供行内提示取展示名，`detectShortcutConflicts` 仅在已配置/固定动作命中保留键时附加该伪条目，不制造固定项之间的误报；`SettingsPage.vue` 增 shell 保留键说明；`i18n.ts` 增中英文案与冲突气泡描述；`ShortcutConflictToast.vue` 更新说明；`docs/KEYMAP.md` 补「已知冲突与可调点」第 8 条。
  - 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；Node 直接加载 `shortcutConflicts.ts` 验证默认配置冲突数为 0，把 `copy` 配为 `Ctrl+C`、`closeTab` 配为 `Ctrl+D` 时分别返回 `[{combo:"Ctrl+C",ids:["copy","fixed:shellKeys"]}]` 与 `Ctrl+D` 冲突。需实机确认：AC1 设置页改键为 `Ctrl+C` 时输入行红框与提示即时出现；AC2 默认配置无冲突气泡且 Ctrl+C 仍为 SIGINT、Ctrl+Shift+C 仍为复制；AC3 其它自定义快捷键不受影响。

### DEF-69（P2）新建会话未复用上一个同主机标签的目录

- 状态：已修复（待实机确认）
- 发现：2026-12-26（用户实机反馈：点「+」、双击标签栏空白、双击 tab 新建都没有复用之前标签的目录）
- 影响范围：本地 shell（尤其 unix bash）与 SSH 新建会话的起始目录
- 涉及位置：`frontend/src/stores/paneStore.ts` `resolveLiveCwd`（:652 起）、`frontend/src/components/PaneView.vue` `createSubTab` / `onTabTitleDblClick`、`frontend/src/stores/sessionStore.ts` `openHostNewTab`
- 触发条件 / 复现步骤：unix（Linux/macOS）本地 bash 标签里用 `z` / `pushd` / 脚本内 `cd` 或不经过前端跟踪的方式换目录，然后点「+」；或任意标签双击 tab 标题（`tabDoubleClickAction=duplicate`）、双击标签栏空白。
- 实际 vs 预期：实际 ① `resolveLiveCwd` 只对 PEB 类 shell（cmd / powershell / pwsh）现查 `session_cwd`，unix bash 没有前端跟踪值就返回空串 → 新会话回家目录；② 双击 tab 走 `openHostNewTab`，此前完全不传 cwd；③ 双击标签栏空白硬编码 `null` 回家目录。预期三者都进入上一个标签的当前目录。
- 根因：`session_cwd` 在 unix 上由 `local.rs::process_cwd` 读 `/proc/<pid>/cwd`，shell 就是 PTY 子进程，本就是真值源，但前端按「PEB shell 白名单」判定是否采信，漏掉 unix 本地 shell；另外两个新建入口未接入统一目录解析。
- 修复方向：unix 本地会话直接采信 `session_cwd`；Windows 保留 PEB 新鲜度规则、非 PEB 类 shell 以跟踪值优先；双击 tab / 双击标签栏空白统一走 `resolveLiveCwd`，SSH 仍只用跟踪值。
- 验收标准：AC1 Linux bash 标签换目录后点「+」→ 新标签在同一目录；AC2 双击 tab 标题 → 新标签在同一目录；AC3 双击标签栏空白 → 新标签在同一目录；AC4 关闭 `newTabInheritCwd` 后三者回退旧行为（沿用创建时目录 / 家目录）；AC5 Windows Git Bash / WSL 下 `cd` 跟踪值的优先级不回归；AC6 SSH 主机行为不变（跟踪值 > 主机默认进入路径 > 登录目录）。
- 修复记录：
  - 根因确认：代码路径已确认；`session_cwd` → `SessionRegistry::process_cwd` → `local::process_cwd(pid)` 在 `#[cfg(unix)]` 下读 `/proc/<pid>/cwd`，而 `resolveLiveCwd` 的条件是 `PEB_CWD_SHELLS.has(tab.shell)`。
  - 实际改动落点：`paneStore.ts` `resolveLiveCwd` 改为本地会话一律现查 `session_cwd`，unix 直接采用、Windows 按 PEB 白名单 + `CWD_TRACK_STALE_MS` 取舍；新增 `IS_WINDOWS`（`navigator.platform`，与 `SftpPanel.vue` 同口径）；`PaneView.vue` `createSubTab` 让双击标签栏空白与「+」统一取 `resolveLiveCwd`（仅标题语义不同），`onTabTitleDblClick` 改为先解析该 tab 当前目录再调用 `openHostNewTab(host, cwd)`；`sessionStore.ts` `openHostNewTab` 增加可选 `cwdOverride` 参数（覆写 > 主机记忆 > 后端默认路径）；同步 `config.rs` / `configStore.ts` / `i18n.ts` 中该项设置说明。
  - 验证：Rust 仅注释改动；`npm --prefix ./frontend run build` 在本环境无法执行（无 Node）。需实机确认 AC1–AC6，重点看 Linux bash 上「+」与双击 tab / 双击空白是否都进入上一个标签目录，以及 Windows Git Bash 下 `cd` 后新建仍进 cd 目录。
  - 平台适配核对（2026-12-26）：
    - Linux / macOS 本地 shell：Linux 走 `/proc/<pid>/cwd`（unix 分支实现在 `src/session/local.rs` `process_cwd`）✅；macOS 无 `/proc`，`process_cwd` 返回 `None`，退回「cd 跟踪值 → tab.cwd」，与 Git Bash 同口径 ⚠️。
    - Windows cmd / PowerShell / pwsh：命中 `PEB_CWD_SHELLS`，PEB 进程 cwd 随 `cd` / `Set-Location` 变化，按 2s 新鲜度与跟踪值取舍，行为与改动前一致 ✅；`admincmd` / `adminpowershell` 提升权限后可能读不到 PEB，自动回落跟踪值 ✅。
    - Windows Git Bash：MSYS2 不把 `chdir` 同步到 Win32 进程 cwd，跟踪值优先（`advanceCdBase` 已把 `/c/x` 转成 `C:/x`，start_dir 的 `is_dir` 校验可通过）；无跟踪值时才用进程 cwd（≈tab.cwd）兜底 ✅。未跟踪的切换（`z`、别名、`cd $(...)`）仍不生效 ⚠️。
    - Windows WSL（`wsl-<distro>`）：跟踪值是 Linux 绝对路径，但启动只走 `wsl.exe -d <distro>` + `Command::cwd(Windows 路径)`，`is_dir` 校验必然失败并回落默认目录 → 无法复用 ❌，需后端改为传 `wsl --cd <Linux 路径>`。
    - SSH：远端 shell cwd 无法查询（SFTP 通道只能拿登录目录），仅靠 `cd` 跟踪；普通 `cd ~/x` 可继承，`z` / 别名 / `cd $(...)` / 脚本内 cd / `cd a && cd b` 不继承 ⚠️；嵌套 ssh 已在检测到 `ssh ` 时同时清 `sessionCwd` 与 `hostCwd`，避免内层路径污染外层主机记忆 ✅（本轮补充）。

### DEF-70（P1）文件管理跟踪路径错乱后列不出文件，点「重新定位」也不重新获取

- 状态：已修复（待实机确认）
- 发现：2026-12-26（用户反馈：「文件管理的跟踪路径有时候错乱（出现了一个错误的路径），然后无法显示文件，点击重新定位也没有重新获取当前路径的内容展示」；本轮代码审读确认问题仍在）
- 影响范围：开启「文件管理跟随终端目录」时的 cd 跟踪链路；Linux/macOS 本地 shell、Windows Git Bash / WSL、SSH 受影响最重（这些会话没有可采信的进程 cwd 兜底），cmd / PowerShell 靠 `session_cwd` 多数情况下能自救
- 涉及位置：`frontend/src/components/TerminalCanvas.vue` `rememberHistoryLine` / `advanceCdBase` / `resolveCdBase`；`frontend/src/components/SftpPanel.vue` `syncWithActiveTab` / `locateToTerminalCwd` / `onSessionCwd` / `resolveCdPath` / `applyPath`
- 触发条件 / 复现步骤：① 在终端 `cd 一个不存在的目录`（shell 报错、cwd 未变），随即切走再切回文件管理面板；② 面板里手动双击导航到 A，终端在同一会话里 `cd 子目录`（基准不同）；③ 面板关闭期间连续几次相对路径 cd 后重新打开；④ Linux 上 `cd /mnt/xxx` 或 `cd /a`
- 实际 vs 预期：实际 ① cd 失败后 `sessionCwd` 仍被推进到不存在的路径，面板重新打开时 `currentPath` 直接等于该值、列目录失败 → 列表空白、顶部路径错乱；② `onSessionCwd` 用面板当前目录当相对基准，解析出错误目录且列目录成功时会把错值回写 `sessionCwd`，覆盖终端侧正确值；③ 面板重放 `pendingCwdTarget` 时基准已不是 cd 发生时的目录，同样跳到错目录；④ 面板与终端都不区分平台，Linux 上 `/mnt/x` 被判成 WSL 路径（不跟随、基准被清空）、`/x` 被改写成 `X:/`。此时点「重新定位」：命中「与当前目录相同」或取不到跟踪值就提前 return，一次列目录请求都不发 → 按钮毫无反应。预期：错误目标不写进跟踪记录；面板拿到不可访问目录时回退会话起始目录；「重新定位」总能重新展示当前目录内容
- 根因：① `advanceCdBase` 只按字面拼接、不校验目录是否存在（注释里把「cd 失败」当成无害）；② 跟随事件发的是用户敲的原始参数，由面板按自己的 `currentPath` 二次解析，两个基准不同步时必然算错并回写 `sessionCwd`；③ `syncWithActiveTab` 无条件采信 `getSessionCwd`，列目录失败不回退；④ `locateToTerminalCwd` 在 `path === currentPath` 或无跟踪值时提前 return，且不重新列目录；⑤ Git Bash / WSL 的路径改写未按平台收口。另外 `resolveCdBase` 读进程 cwd 的 IPC 可能晚于 shell 执行 cd，拿到「已切换后」的目录再套一次相对目标会拼出双份路径，这解释了「有时候」才发作
- 修复方向：cd 结果先校验存在再提交；跟随事件改发已校验的绝对目录；面板采用记住目录前容错、失败回退起始目录；定位按钮去掉提前 return 并回退 home；平台规则按 `IS_WINDOWS_HOST` / `IS_WIN` 收口
- 验收标准：AC1 `cd 不存在的目录` 后切 tab 再回来，面板仍显示原目录且能列出文件；AC2 面板手动导航到 A 后终端 `cd 子目录`，面板跟到终端真实目录而非 A 下的同名目录；AC3 面板停在不可访问路径时点「重新定位」必重新列一次当前目录（或回退起始目录）并显示内容；AC4 Linux 上 `cd /mnt/data` 正常跟随，`cd /a` 不被改写成 `A:/a`；AC5 Windows Git Bash `cd /c/Users` 仍能跟随，WSL 行为不回归；AC6 cmd / PowerShell / SSH 的原有跟随不回归
- 修复记录：
  - 根因确认：五条触发链均在代码中确认为真实路径（详见上），非单点故障；「重新定位无反应」的直接原因是 `locateToTerminalCwd` 在 `path === currentPath.value` 时提前 return，而该 `path` 正是被写坏的那个跟踪值。
  - 实际改动落点：
    - `TerminalCanvas.vue` 新增 `cdDirExists`（SSH 走 `sftp_path_exists`、本地走 `local_path_exists`，wsl 会话与 IPC 异常放行）；`advanceCdBase` 改 async 并在提交前校验存在性，不存在则不推进基准、不写 `sessionCwd`，返回已提交的绝对目录；`rememberHistoryLine` 的跟随事件/`pendingCwdTarget` 改发该绝对目录；盘符与 `/mnt` 改写加 `IS_WIN` 限制；`submitOriginal` / `cancelCdChoice` 中重复的 `advanceCdBase` 调用合并进 `commitHistoryLine(target)`，避免异步化后同一目标被推两次。
    - `SftpPanel.vue` 新增 `IS_WIN`；`resolveCdPath` 的 Git Bash / WSL 规则只在 Windows 生效；`syncWithActiveTab` 列目录失败且路径不是起始目录时回退 `applyPath(start)`，本机非 Windows shell 也现查 `session_cwd`；`locateToTerminalCwd` 重写为「进程 cwd（本机 shell）→ pending → 跟踪值 → 当前目录」逐级尝试，成功后必列目录，全部不可访问时回退起始目录并给出提示；`onSessionCwd` 在目标等于当前目录时只清待处理记录、不重复列目录。
  - 验证：本环境无 Node，`npm --prefix ./frontend run build` 未能执行，需本机补跑（`vue-tsc` 零 error 门槛）；无 Rust 改动。需实机确认 AC1–AC6，重点检查点：① 在 bash 里 `cd 不存在的目录` 后切 tab 往返，文件面板路径与列表是否正常；② 面板双击进入子目录后，终端 `cd ..` / `cd 其它` 是否跟到终端真实目录；③ 把面板切到已删除目录或错乱路径后点「重新定位」，是否立即重新列出内容；④ Linux 下 `cd /mnt/...` 与 `cd /a` 的跟随行为。
