# 已知问题（待处理）

> 用途：记录**已定位但尚未修复**的问题，避免调查结论丢失。修复并验证后，再按仓库约定把改动写入 `AICHANGELOG.md`。

---

## ISSUE-001 SSH 会话放大窗口后终端不重排 / 不扩容

- **状态**：已定位根因，**待修复**（需能连上测试机 138 才能验证）
- **记录日期**：2026-10-12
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

### 修复方向（待实施）

`src/session/ssh.rs` → `ssh_session_task`，让 resize 分支同时做两件事：

```rust
// resize：既通知远端 PTY，也重排本地 Term（resize 内部会置 dirty → 下一 tick 推快照）
Some((cols, rows)) = resize_rx.recv() => {
    let _ = write_half.window_change(cols as u32, rows as u32, 0, 0).await;
    term_state.lock().expect("term state poisoned").resize(cols, rows);
}
```

tick 分支里的 `try_recv` 排空可保留作兜底（`TermState::resize` 幂等），也可移除；
**要点是不能再出现「只有一路更新、且只更新单侧」**。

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
- 2026-10-12：为定位本问题曾加过的临时诊断代码（`diag_log` command、前端 `diag()` 转发、`TermState::resize` 日志）
  已全部移除，相关文件已恢复原状。
