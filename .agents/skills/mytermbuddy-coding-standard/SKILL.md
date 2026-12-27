---
name: mytermbuddy-coding-standard
description: Enforce MyTermBuddy repo coding standards for Rust backend and Vue/TS frontend. Use when writing, modifying, or reviewing any code in this repo, or when the user mentions 编码规范 / 代码规范 / coding standard. Do not use for docs-only edits with no code change.
---

# MyTermBuddy 编码规范（Rust + Vue/TS）

技术栈：Tauri 2.x + Vue 3 + Canvas 2D + Rust 后端（alacritty_terminal + russh + portable-pty + tokio）。
目标：Xshell/WindTerm 级终端渲染速度。**性能硬约束是不可违反的红线**，优先级高于可读性与交付速度。

完整规范在 `references/` 下，按需读取：

- `references/rust-standard.md` — Rust 后端完整规范（写/改任何 `.rs`、`Cargo.toml` 前必读）
- `references/frontend-standard.md` — TS/Vue 前端完整规范（写/改任何 `.vue`/`.ts`/`package.json` 前必读）

动代码前先读对应 reference；冲突时以 reference 原文为准。以下是必须内化的核心红线。

## 交付门槛（硬门槛）

- Rust：`cargo check` + `cargo clippy -- -D warnings` 零 warning，`cargo fmt --all` 已执行。
- 前端：`npm run build`（vue-tsc）零 **error**（warning 允许，须说明原因；禁止 `// @ts-ignore` / `const _unused = xxx` 垃圾代码）。

**每次改动后告警清零（强约束）**：每完成一次修改（不只交付前），都要重跑 Rust 的 `cargo check` 与 `cargo clippy --all-targets --all-features -- -D warnings`，输出必须零 error、零 warning。

- 禁止用 `-A <lint>` / `#[allow(...)]` 豁免现存告警来"假装清零"；告警要么修代码、要么删无用代码/依赖。
- 遇到基线（非本次改动引入）告警也必须顺手修掉，不能因为"不是我引入的"就保留或豁免——门禁只看当前工作树是否零告警。
- 唯一允许的例外是规范明确列出的少数 lint（`too_many_arguments`、`needless_doctest_main`），且必须在代码注释里写明豁免原因；禁止全局 `#![allow(clippy::all)]`。
- 若因工具链升级出现新 lint 告警，同样按上条修复，不得豁免。

## 行为约束（AI 默认习惯与本规范冲突时以本规范为准）

1. **一次只做一件事**：不顺手重构、不擅自加依赖、不自动扩散修改。旁边代码再丑也别动。
2. **先读后改**：修改前完整 Read 目标文件，输出「本次修改清单」（改哪些文件、改什么、为什么）。
3. **不臆造 API**：不确定 crate/npm 包签名先查源码或文档。Tauri command 签名与前端 invoke 参数**严格匹配**。
4. **非必要不创建文件**：能加函数就不新建文件；被 3+ 文件引用才拆独立文件。
5. **注释中文、尽可能详细**：公共 API 用 `///`/JSDoc 写意图、参数、返回、边界、性能、示例；私有复杂逻辑用 `//` 解释「为什么」。禁止「保持历史行为」类以历史为由的措辞。
6. **AICHANGELOG**：非平凡改动（新增功能/改行为/调结构/改依赖/Bug 修复）须在仓库根 `AICHANGELOG.md` 置顶插入一条（背景动机、关键改动、约束权衡，新条目置顶、条目间空一行、无分隔线）。
7. **快捷键改动**：先核对 `docs/KEYMAP.md` 与 shell 默认键位，冲突须与用户二次确认。
8. **新增依赖**：须说明必要性，`cargo tree -d` 查重复，维护活跃，用户确认后才改 Cargo.toml / package.json。禁止 `*` 版本号。

## 性能红线摘要（详见 references）

**Rust 侧**：
- **clone 决策顺序（强制按序）**：引用 → move → Arc（仅 >1KB 且共享 ≥2 次）→ clone。热路径（Term 输出攒包、grid 遍历、16ms flush）**零 clone**，禁 `format!` / `String::new()` / `Box::new()`，缓冲区必须 `Vec::with_capacity(N)`。
- **IPC 批量攒包**：终端输出攒 16ms 或 ≥4KB 一次性推前端，**禁止逐字符 invoke**（IPC ~5-10ms/次）；键盘输入单次 invoke 不 batch。
- **channel**：每个方向独立选型 — `backend_to_term` 用 `std::sync::mpsc` 丢旧（16ms flush 里 `try_recv`），`ui_to_backend` 用 `tokio::sync::mpsc` 丢新；容量硬限 256，禁无界通道。
- **Term 非 Send**：每个 pane 的 Term 只在它自己的后台 tokio task 里操作，禁止跨 task move。Term 用 `alacritty_terminal`，禁止自己解析 ANSI。
- **command 是 sync**：handler 内禁止 `.await`，异步操作 spawn tokio task；handler/后台 task 禁 `.unwrap()`。
- **架构边界**：所有后端实现统一 `Session` trait；后端模块独立文件互不直接调用；前端禁止持有 Term 引用，Rust 后端禁止操作 DOM。禁止 `eframe`/`egui`/`xterm.js`/`tracing`。

**前端侧**：
- snapshot/大数组用 `markRaw` + `shallowRef`（禁进 reactive/ref 深层 Proxy），`.triggerRef()` 与定义同模块；禁深度 `watch`。
- 高频更新（输出/滚动/拖拽）合并到 rAF，每帧至多一次；rAF 回调入口查脏标记，无脏直接 return；回调内禁大对象分配。
- Canvas：`imageSmoothingEnabled = false`；CSS `contain: paint layout;`；TerminalCanvas 用 `v-show` 非 `v-if`；连续同色分块绘制 + 离屏滚动（drawImage 上移）；行级脏行 diff 优先。
- `onUnmounted` 对称清理所有 addEventListener/setInterval/rAF/observer，句柄必须存变量。
- `v-for` 稳定 key（禁 index），大数据列表虚拟滚动。
- 弹窗全局挂载（App.vue + `<Teleport to="body">`，store 布尔控显隐），禁止寄生在面板组件内。
- `Host` 不含 ssh 字段：打开 SSH 主机必须显式构造 `ssh: {host, port, user, password, group, displayName}`，严禁透传 `Host`。
- `App.vue` 只做布局装配，业务进 Pinia store / composable；invoke 集中封装统一 catch；零 `any`。

## 交付前自检

按对应 reference 末尾的检查清单逐条核对（Rust 见 `rust-standard.md` 第 20 节，前端见 `frontend-standard.md` 第 12 节）；改完后 grep `.clone()` 逐个回答：热路径？能 move？能引用？数据大且共享多？都不行才 clone 并注释原因。
