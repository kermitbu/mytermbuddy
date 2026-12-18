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
| DEF-01 | P1 | 待修复 | 未满屏回滚时提示符下方留白整片显示时间/行号 | `TerminalCanvas.vue`、`terminal/mod.rs` |
| DEF-02 | P1 | 待修复 | scrollback 满后新输出行时间戳永久冻结 | `terminal/mod.rs` |
| DEF-03 | P1 | 待修复 | 进 alt-screen 清空主屏历史行时间戳 | `terminal/mod.rs` |
| DEF-04 | P2 | 待修复 | 启动空白历史未清干净，刚开终端即可触发 DEF-01 | `terminal/mod.rs` |
| DEF-05 | P2 | 待修复 | 滚动多入口竞态、滚动条近底不吸附 | `TerminalCanvas.vue`、`session/mod.rs` |
| DEF-06 | P2 | 待修复 | resize/reflow 错位时间戳；回看历史时 resize 扰动视口 | `terminal/mod.rs` |
| DEF-07 | P2 | 待修复 | SSH resize 与字节解析时序与本地相反 | `session/ssh.rs` |
| DEF-08 | P3 | 待修复 | 编码切换重放后清屏点之后的时间戳被改写 | `terminal/mod.rs` |

登记基线：2026-12-18，`dev` 分支工作区。

---

## 详情

### DEF-01（P1）未满屏回滚时，提示符下方留白区整片显示时间戳/行号

- 状态：待修复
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
- 修复记录：（修复后填写）

### DEF-02（P1）scrollback 达到配置上限后，新输出行时间戳永久冻结

- 状态：待修复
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
- 修复记录：（修复后填写）

### DEF-03（P1）进入 alt-screen（vim/top/less）会清空主屏全部历史行时间戳

- 状态：待修复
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
- 修复记录：（修复后填写）

### DEF-04（P2）启动空白历史清理不彻底，刚打开终端即可触发 DEF-01

- 状态：待修复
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
- 修复记录：（修复后填写）

### DEF-05（P2）滚动多入口竞态 + 滚动条近底不吸附，视口残留 offset 放大 DEF-01

- 状态：待修复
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
- 修复记录：（修复后填写）

### DEF-06（P2）resize/reflow 错位 line_times；回看历史时 resize 扰动视口

- 状态：待修复（子项置信度见内）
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
- 修复记录：（修复后填写）

### DEF-07（P2）SSH 会话 resize 与字节解析时序与本地会话相反，cursor_y 与提示符行脱节

- 状态：待修复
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
- 修复记录：（修复后填写）

### DEF-08（P3）编码切换重放后，清屏点之后行的时间戳被改写为重放时刻

- 状态：待修复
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
- 修复记录：（修复后填写）
