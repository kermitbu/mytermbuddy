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

登记基线：2026-12-18，`dev` 分支工作区（DEF-19 涉及位置行号以 2026-12-24 工作区为基线）。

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
