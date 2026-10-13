# 已知问题（待处理）

> 用途：记录**已定位但尚未修复**的问题，避免调查结论丢失。修复并验证后，再按仓库约定把改动写入 `AICHANGELOG.md`。

---

## ISSUE-001 SSH 会话放大窗口后终端不重排 / 不扩容

- **状态**：**代码已修复**，待连测试机 138 实机复验
- **记录日期**：2026-10-12
- **修复日期**：2026-10-12
- **影响面**：仅 **SSH 会话**；本地 shell 会话（PowerShell/CMD/GitBash/WSL）**正常**

### 现象

- 连接测试机 138（SSH）后，放大窗口（含最大化）：已有内容维持原尺寸不重排；后续输入命令的输出仍按放大前的宽度排版。
- 本地 shell 会话放大窗口后行为正确：已有内容按新宽度重排，后续输出按新宽度排版。

### 复现步骤

1. 通过 SSH 连接 138，打开一个终端 tab；
2. 执行几条命令，让输出超出一屏；
3. 放大窗口 / 最大化；
4. 观察：画面停留在旧网格，后续输出仍按旧宽度换行。

### 根因

位置：`src/session/ssh.rs` → `ssh_session_task`（约 215–264 行）。

`resize_rx` 被**两处同时消费**，且每一处都只更新「一侧」：

1. **select! 的 resize 分支**（约 229–232 行）：
   只调用 `write_half.window_change(cols, rows, 0, 0)` —— 通知**远端** PTY 改窗口尺寸，
   **不重设本地 `TermState`，也不置 dirty**。
2. **tick 分支**（约 240–242 行）：
   `while let Ok((cols, rows)) = resize_rx.try_recv() { st.resize(cols, rows) }`
   —— 只重设**本地** `TermState`，**不通知远端**。

`resize_session` 到达时，`ssh_session_task` 通常正阻塞在 `select!` 上（两次 tick 之间），
此刻**只有 resize 分支就绪**，于是消息几乎总是被 (1) 取走：

- 本地 `TermState` 网格尺寸未变、`dirty` 未置位；
- 下一 tick 的 `take_dirty()` 返回 `false` → **不推送新快照**；
- 前端 `snapshot` 一直停留在旧网格 → 画面按旧宽度渲染。

因为**本地网格宽度决定显示换行宽度**，所以「已有内容不重排」与「新命令输出仍按旧宽度排版」是同一个原因。

### 为何本地会话正常（对照组）

- `src/session/mod.rs` → `SessionRegistry::resize`（约 93–112 行）：同步调 `master.resize`（改 PTY）+ `resize_tx.try_send`（通知 Term task）。
- `src/session/local.rs` → `term_task`（约 325–381 行）：select 的 resize 分支里**同时**执行 `state.lock().resize(cols, rows)`（改本地 Term）。

即 PTY 与本地 Term 两侧在同一路径上一起更新，状态一致，所以本地无此问题。
SSH 侧缺的正是「同一分支里同时改远端 + 本地」这一步。

### 修复实施记录（2026-10-12，已按以下方向落地）

1. `src/session/ssh.rs` → `ssh_session_task` resize 分支：`window_change` 通知远端后，
   同一分支内 `term_state.lock()...resize(cols, rows)` 重排本地 Term（resize 内部置 dirty，
   下一 tick 推快照）——本地与远端两侧在同一路径上一起更新，与本地会话 `term_task` 行为对齐。
   tick 分支的 `try_recv` 排空保留作兜底（`TermState::resize` 幂等，重复应用无副作用）。
2. `src/session/mod.rs` → `SessionRegistry::resize`：改为「先 `resize_tx.try_send` 保证 Term 侧
   一定收到消息，PTY `master.resize` 失败仅作为错误返回，不提前 return」。
3. `frontend/src/components/TerminalCanvas.vue` → `scheduleResize`：`invoke("resize_session")`
   的 `.catch` 由静默吞掉改为 `console.warn` 记录会话 id 与错误，保留可观测线索。

验证方式（138 可用后，同下方步骤）。

### 顺带发现（非本次现象根因，建议一并修）

1. `src/session/mod.rs` → `SessionRegistry::resize`：
   `master.resize(...)?` 失败会**提前 return，跳过 `resize_tx.try_send`**，
   导致「PTY 改失败时本地 Term 也不重排」。建议改为「先保证 Term 侧一定收到消息，再上报 PTY 错误」。
2. `frontend/src/components/TerminalCanvas.vue` → `scheduleResize`：
   `invoke("resize_session", ...).catch(() => {})` **静默吞掉所有错误**，
   导致这类问题没有任何可观测线索。建议至少 `console.warn` 记录。

### 验证方式（138 可用后）

- 修复后：SSH 连 138 → 开终端 → 输出超过一屏 → 放大窗口 →
  已有内容应按新宽度重排，后续命令输出按新宽度排版。
- 如需再次插桩，可在三处临时加 `[diag]` 日志定位：
  `SessionRegistry::resize`（命令是否到达）、SSH resize 分支（远端/本地是否都改了）、
  `TermState::resize`（新旧尺寸），并把前端 `invoke` 的结果转发到 Rust 日志。

### 相关代码位置

- `src/session/ssh.rs`：229–232（resize select 分支）、240–242（tick 的 try_recv）、158–169（`request_pty` 初始尺寸）
- `src/session/mod.rs`：93–112（`SessionRegistry::resize`）
- `src/session/local.rs`：325–381（`term_task`）
- `frontend/src/components/TerminalCanvas.vue`：181–190（`scheduleResize`）、192–220（`fitCanvas`）

### 附注

- 2026-10-11 的 `d0d9d96` 修的是**另一个问题**（最大化/还原后终端失焦无法输入），与本题无关。
- 2026-10-13 探针实证（alacritty `Term` 直接喂字节重放）：放大（grow）时 `Grid::grow_lines` 会把
  `min(新增行数, history)` 行历史拉回可见区并同步裁剪、`display_offset` 下移——100 行输出 24→60 行：
  history 77→41、滚动 offset 3→41 正常；30 行输出 24→60 行：history 7→0（内容已全部可见，无历史可滚，
  属终端正确行为）。即后端 resize/滚动链路本身健康；若 138 实机复验仍「无法滚动」，先区分是否为
  「放大后内容已装下、无历史可滚」的场景，而非代码缺陷。

---

## ISSUE-002 会话结束 / 连接失败的 UI 反馈缺失（自动关 tab 为临时替代）

- **状态**：已定位，**暂不修**（需「会话已结束」状态视图设计，见下方修复方向）
- **记录日期**：2026-10-13
- **影响面**：本地 shell 退出（`exit`）、SSH 断连、SSH 连接失败（密码错误/主机不可达）三类场景

### 现象/背景

2026-10-13 修僵尸会话时，对「后端会话终结」采取了下策：后端 emit `session-ended`，前端直接关闭对应 tab
（见 AICHANGELOG 2026-10-13 条）。两个体验缺口：

1. SSH 瞬时断连也会关 tab，最后画面内容（可能含错误信息）直接丢失；
2. SSH 连接失败时错误原因只进 Rust 日志，前端仅看到 tab 关闭、主机状态置灰，用户看不到可读的失败原因。

### 修复方向

- `TermTab` 增加 `ended?: boolean`（或 TerminalCanvas 增加 ended 覆盖层），后端 `session-ended` 载荷
  扩展为 `{ sessionId, reason? }`；连接失败时把 error 字符串经事件透传，前端在终端区展示。
- 由用户决定是否手动关闭已结束的 tab（VSCode 即保留「终端已退出」tab），而非当前的无提示自动关闭。

---

