# MyTermBuddy Rust 编码规范

> 本文在通用 Rust 编写规范基础上，补充「AI 编码助手行为约束」：凡与本规范冲突的 AI 默认习惯，一律以本规范为准。
> 技术栈：**Tauri 2.x** + Vue 3（前端 DOM 布局）+ Canvas 2D（终端绘制）+ Rust 后端（alacritty_terminal + russh + portable-pty + tokio）。

---

## 0. 总则（AI 必须遵守）

1. **代码必须可校验，每次改动后告警清零**：每完成一次修改（不只交付前），Rust 须通过 `cargo check` 与 `cargo clippy --all-targets --all-features -- -D warnings`，输出零 error、零 warning；前端须通过 `npm run build`（TypeScript 无 error）。禁止用 `-A <lint>` 或 `#[allow(...)]` 豁免现存告警来假装清零，基线告警也须修复，不得带着 warning 提交。详见第 17 节。
2. **clone 有成本，禁止无脑使用**：所有 clone 必须经过第 9 节的「决策顺序」校验，按引用 → move → Arc → clone 的顺序选方案。热路径（终端输出攒包循环、grid 遍历、每 16ms 定时 flush）**禁止**任何 `.clone()` / `.to_owned()`；冷路径里能引用就不 clone，能 move 就不 clone。详见第 9 节。
3. **不臆造 API**：不确定某 crate 的方法签名、trait 定义、feature flag 是否存在时，先查 `cargo doc --open` 或 `grep -r` 源码，不得编造看似合理的 API。Tauri invoke_handler 的 command 签名必须与前端 invoke 参数类型严格匹配（Tauri 会做序列化校验）。
4. **Rust 注释默认中文**（技术术语、标识符保留英文）；前端 Vue/TS 注释也用中文。
5. **注释尽可能详细**：公共函数/trait 的 `///` 文档须包含意图、参数说明、返回值、边界条件、线程安全/性能注意、典型调用示例；私有函数用 `//` 行注释解释复杂逻辑的「为什么」。前端 Vue 组件的 `<script setup>` 顶部用 `/** */` 块注释说明组件职责、props 含义、emit 事件语义。不要吝啬注释行数，宁可多写几行让后续协作者（包括未来的 AI）少猜。详见第 11 节。
6. **注释解释「为什么」而非「做了什么」**；描述默认值/兼容时用中性表述，**禁止**使用「保持历史行为」「兼容历史行为」「向后兼容旧行为」等以「历史」为由的措辞。
7. **每次非平凡改动须记录意图（供后续模型/协作者复用）**：新增功能、改变行为、调整结构、改依赖/配置语义，须在 `AICHANGELOG.md` 插入一条记录，写明**背景/动机（为什么改）**、**关键改动点（做了什么）**、**约束与权衡**。新条目置顶，条目间仅空一行。纯格式化、拼写修正、注释微调可不记。
8. **一次只做一件事**：单次迭代只解决一个问题。看到旁边一段代码"可以写得更好"但不在本次目标里的，**别动**。不得顺手重构、不得擅自加依赖、不得自动扩散修改签名波及所有调用点。
9. **AI 工作流与输出格式**：遵循第 17 节「思路 → 代码 → 说明」输出；需求不清先问 1-2 个关键问题，不猜测；自查发现问题直接修正后再交付。
10. **非必要不创建文件**：能在已有文件里加一个函数就不要新建文件；能加一个 module 就不要新建 crate；一个模块被三个以上文件引用时才考虑拆成独立文件。前端同理：能在现有 `.vue` 文件里加一个 component 就不要新建 `.vue`。
11. **禁止 lib.rs / main.rs 之外放逻辑**：Rust 入口文件只做装配（初始化 runtime、注册 Tauri command、启动主循环），业务逻辑放进 module。前端 App.vue 只做布局装配，业务逻辑放进 Pinia store 或 composable。
12. **前后端职责边界清晰**：Rust 后端只负责"字节流终端核心"（Term、PTY、SSH、channel），前端只负责"布局 + 像素绘制"（activity bar、dock、tab、Canvas 2D）。**禁止**前端持有任何 Term 引用、**禁止** Rust 后端操作 DOM、**禁止**用 xterm.js DOM 渲染终端。
13. **性能硬约束优先级最高**：本项目追求 Xshell/WindTerm 级别的终端渲染速度。第 9.6-9.9 节的所有性能硬约束是**不可违反的红线**，优先级高于代码可读性、高于开发便利性、高于短期交付速度。发现性能问题**立即修复**，不得留"后续优化"。每阶段 DoD 必须通过性能基准测试（见第 20 节检查清单）。
14. **快捷键改动若与现有键位冲突须二次确认**：新增 / 修改 / 删除任一快捷键（含 `App.vue` 捕获阶段硬编的，如 `Alt+T` 时间戳）前，必须先核对仓库根 `docs/KEYMAP.md` 与当前 shell 默认键位（Bash/Readline/Zsh/PowerShell/CMD）是否冲突；若会与现有应用快捷键或 shell 仍在使用的默认键位冲突，**必须先与用户二次确认**后再改。协作工作流与完整清单见仓库根 `AGENTS.md`「硬约束」与 `docs/KEYMAP.md`。

---

## 1. 架构扩展原则（任何迭代不得违反）

**核心目标**：添加新功能（如 WebDAV、Telnet、更多面板类型）时，不修改现有模块内部代码，只新增实现。

### 1.1 会话句柄统一抽象

所有会话后端（本地 PTY、SSH）统一收敛到「句柄 + 注册表」抽象：`SessionHandle`（输入通道、resize 通道、`Arc<Mutex<TermState>>`、可选子进程 / SSH 关闭信号）由 `SessionRegistry` 按 `session_id` 持有，`SessionManager` 只存主机 / 会话元数据并推送 `session-list`。command 层面向 handle 投递输入、调整尺寸、滚动、关闭，不感知底层是 `portable-pty` 还是 `russh` channel。扩展新后端（如 WebDAV / Telnet）应为 handle 补齐所需通道并新增独立模块，**不在 command 层加 `if` 分支**。SFTP、资源监控复用 `SessionRegistry` 里同一 SSH 连接的 russh Handle 开额外 channel，不另建连接。

### 1.2 Renderer 与 Source 解耦

`TermState::snapshot()` 只从 `alacritty_terminal::Term` 生成游程快照（`TermSnapshot`），不关心数据来自 PTY 还是 SSH。输出来源（PTY / SSH）与绘制侧（前端 Canvas 2D）之间唯一接口是 snapshot 数据结构，中间**禁止**再加一层与来源耦合的中间表示。

### 1.3 前端 TerminalCanvas 纯渲染

TerminalCanvas 组件不知道 PTY、不知道 SSH、不知道本地文件树。它只消费 grid snapshot + 调 Canvas 2D API 画。**任何**终端输出来源的 snapshot 都能用同一个 TerminalCanvas 画。

### 1.4 Tauri event 按 event_name 分类型

事件命名规则：全小写 kebab-case，形如 `{域}-{动作/内容}`，如：
- `session-output`（终端输出游程快照）
- `session-ended`（会话结束）
- `session-list`（会话列表全量快照）
- `sftp-edit`（远程编辑同步，载荷用 `kind` 字段区分 `synced` / `conflict` 等子类型）
- `dir-compare-transfer-progress`（文件穿梭进度）
- `update-available`（发现新版本）

**禁止使用 `.`**：Tauri v2 的 `EventName` 校验只允许字母、数字与 `-` `/` `:` `_`（见 `src/event/event_name.rs`）。带点号的事件名会让后端 `app.emit(...)` 直接返回 `Err(IllegalEventName)`（若调用处 `let _ =` 忽略则静默丢失），前端 `listen` 在 `plugin:event|listen` 命令侧反序列化失败，事件永不送达。同一域内区分多种子类型时，沿用「单一事件 + `kind` 字段」而非拆成多条事件或改点号命名。

前端按事件名分发到对应面板 store，**不混用**。新增面板只需加新 event_name，不修改现有事件分发逻辑。权威事件清单见 `.agents/knowledge/ipc-and-events.md`。

### 1.5 后端模块独立

`src/session/` 下每个后端一个文件（`local.rs` / `ssh.rs`），`mod.rs` 放 `SessionHandle`、`SessionRegistry`、`SessionManager` 与会话类 command。文件之间**禁止**直接互相调用内部函数，统一经 `SessionRegistry` 的 handle 间接交互。`src/sftp.rs` 等附属模块复用同一 SSH Handle，不修改 `local.rs` / `ssh.rs` 内部实现。

### 1.6 面板数据接口一个 command 一个功能

每个面板对应独立 Tauri command，command 只做一件事：
- 会话面板 → `list_sessions`（返回 HostEntry + SessionInfo 列表）
- 文件树 → `sftp_list(path)` / `local_list(path)`（返回指定目录的文件列表）
- 资源监控 → `monitor_snapshot(host_id)` / `local_monitor_snapshot()`（返回 CPU / MEM / DISK / NET）
- SSH 密钥 → `key_list`（返回本地密钥列表）

**禁止** command 内部混入额外逻辑（如 `list_sessions` 里偷偷做 `local_list`），composability 靠前端按顺序调用多个 command 实现。

### 1.7 Config 统一反序列化

`Arc<Config>`（`ConfigState`）全局共享，serde 反序列化一份 `config.yaml`（可执行文件同级优先，其次 `~/.mytermbuddy/`），所有模块读同一份。**禁止**各模块自己加载配置文件副本、**禁止**硬编码配置值散落在代码里；新增可配置项须加进 `config.yaml` 字段并在设置页暴露。

---

## 2. 模块文件头部注释

### Rust 端
每个 `.rs` 文件顶部**必须**有一行模块级文档注释（`//!`），一句话说明职责。子模块目录的 `mod.rs` 也要写 `//!` 说明本目录各子模块的分工边界。

**禁止**问候式或重复文件名的注释（如 `//! session module`）。

### 前端
每个 `.vue` 文件顶部**必须**有一行组件说明（`<!-- 组件职责：... -->`）；Pinia store 顶部用 `/** */` 块注释说明 store 管理什么状态；composable 顶部用 `/** */` 说明它封装了什么逻辑、返回什么。

---

## 3. Cargo.toml 与 crate 配置

### 2.1 Edition 与 profile

```toml
[package]
edition = "2021"
# version、author 按需填写

[profile.dev]
# dev profile 默认即可，不做特殊优化

[profile.release]
lto = true           # 链接时优化，release 构建减小体积
codegen-units = 1    # 优化更充分
opt-level = 3
strip = true         # 去除调试符号；需 GNU strip 工具链，Windows MSVC 默认不带
panic = "abort"      # panic 直接 abort，减小体积（Tauri 推荐）
```

### 2.2 依赖声明

版本号**禁止**用 `*`，明确写版本范围（`^x.y.z`）。跨平台依赖加 `target`：

```toml
[target.'cfg(unix)'.dependencies]
portable-pty = "^0.8"
```

### 2.3 核心依赖清单

| crate | 版本（示例） | 用途 |
|---|---|---|
| tauri | "^2.2" | 应用壳 + IPC + 窗口管理 |
| tauri-plugin-shell | "^2.0" | 调用本地 shell（启动 PTY） |
| alacritty_terminal | "^0.25" | Term 网格、ANSI 解析、滚动 |
| portable-pty | "^0.8" | 本地 PTY（Unix） |
| russh | "^0.51" | SSH 客户端 |
| tokio | "1"，启用 `rt-multi-thread` + `macros` | 后台异步 runtime |
| tokio-util | "0.7" | `sync::mpsc` 扩展（可选） |

辅助依赖：`anyhow`（main/初始化错误）、`thiserror`（内部错误类型）、`serde` + `serde_json`（配置）、`log` + `env_logger`（日志）、`parking_lot`（比 std::Mutex 快）。

**版本号规则**：初始化时查 crates.io 最新 stable，写 `^x.y.z` 精确格式；**禁止** `"*"`、`"latest"` 等 Cargo 无法识别的写法。更新依赖时重新查版本，不盲目升级。

**明确禁止**：`eframe` / `egui` / `egui_term`（架构铁律）、`tauri-plugin-terminal`（内部用 xterm.js，性能差）、`tracing`（与 `log` 功能重叠）。

### 2.4 新增依赖流程

1. 在迭代说明里写明：**crate 名 + 版本 + 必要性（已有依赖是否能覆盖）**
2. `cargo tree -d` 检查重复依赖
3. 新 crate 必须有活跃维护（最近 6 个月有 commit）
4. 等用户确认后再改 Cargo.toml

### 2.5 前端依赖清单（package.json）

| 包 | 作用 | 版本约束 |
|---|---|---|
| vue | 框架 | "^3.5" |
| @tauri-apps/api | Tauri 前端 invoke | "^2" |
| @tauri-apps/plugin-shell | shell 命令 | "^2" |
| pinia | 状态管理 | "^2" |
| vite | 构建工具 | "^5" |
| typescript | 类型检查 | "^5" |
| tailwindcss | 样式 | "^3" |

**明确禁止**：`xterm` / `xterm.js`（DOM 渲染性能差）、`electron`、`vite-plugin-electron`。

---

## 4. 命名规范

### Rust 端

| 类型 | 规则 | 示例 |
|---|---|---|
| crate / 模块 | `snake_case` | `backend`, `terminal` |
| 结构体 / enum / trait | `PascalCase` | `SessionManager`, `SessionError`, `SessionHandle` |
| 字段 / 函数 / 变量 | `snake_case` | `backend_to_term_rx`, `try_recv_output` |
| 常量 | `SCREAMING_SNAKE_CASE` | `DEFAULT_COLS`, `MAX_QUEUE_SIZE` |
| 布尔变量 | `is_` / `has_` / `can_` / `should_` 开头 | `is_connected`, `has_pending_input`, `should_flush` |
| channel 端点 | `{direction}_to_{side}_{tx,rx}` | `ui_to_backend_tx`, `backend_to_term_rx` |
| Tauri command | `snake_case`，动词开头 | `handle_input`, `create_session`, `resize_term` |
| trait 实现 | `{trait}{type}`，不重复 | `LocalSession`, `SshSession` |
| 临时变量 | 有语义，不用 `tmp`/`data`/`x` | `pending_bytes` 而不是 `tmp` |

### 前端（Vue/TypeScript）

| 类型 | 规则 | 示例 |
|---|---|---|
| Vue 组件文件 | `PascalCase.vue` | `TerminalPane.vue`, `ActivityBar.vue` |
| composable | `use{功能}.ts` | `useTerminal.ts`, `useDock.ts` |
| Pinia store | `{功能}.ts`（defineStore 用 id） | `defineStore('sessions', ...)` |
| 组件内 prop / emit | `camelCase` | `defineProps<{ paneId: string; cols: number }>()` |
| CSS class | `kebab-case`（Tailwind 除外） | `.terminal-canvas`, `.dock-panel` |
| 事件名（emit） | `kebab-case` 或 `camelCase` | `emit('pane-resize')` |

---

## 5. 函数与方法规范

### 4.1 Rust 函数签名原则

1. 参数超过 4 个时，考虑用 `impl Trait` 收窄输入或用配置结构体（但不要为了"好看"硬造 builder）。
2. **热路径函数参数优先用引用** `&T` / `&mut T`，避免按值传递大结构体。
3. 返回 `Result` 时用项目内部的 `SessionResult<T>` 或 `anyhow::Result<T>`，**禁止** `Box<dyn Error>` 作为公共 API。

### 4.2 文档注释（`///`）

公共函数 / trait / struct / enum **必须**有详细 `///` 文档注释，格式与内容要求见第 11.1 节。私有函数用 `//` 行注释，复杂逻辑必须写清楚「为什么」，见第 11.2 节。

### 4.3 Tauri command 规范

```rust
/// 前端调用：向指定 pane 发送键盘输入字节。
///
/// # 参数
/// - `pane_id`: 目标 pane 的唯一标识符（由前端 Tab 管理）。
/// - `bytes`: 键盘输入字节流（key_event_to_bytes 已映射后）。
///
/// # 返回
/// `Ok(())` 表示已写入 channel；`Err` 表示 pane 不存在或 channel 关闭。
///
/// # 性能
/// 此 command 每帧可能被调用多次（用户持续按键），内部必须 try_send 非阻塞。
#[tauri::command]
pub fn handle_input(state: State<'_, SessionState>, pane_id: String, bytes: Vec<u8>) -> SessionResult<()> {
    // ...
}
```

**约束**：
- command 内部**禁止** `.await`（Tauri command 默认是 sync）；要异步操作就 `spawn` 一个 tokio task，或用 `state` 里的 `SessionManager` 同步 try_send。
- command 签名里的 `State<'_, T>` 是 Tauri 注入的全局状态，用它访问 SessionManager。
- command 的返回类型必须能被 serde 序列化（Tauri 会自动反序列化）。

---

## 6. 错误处理

### 5.1 三个层级

| 层级 | 策略 | 示例 |
|---|---|---|
| **Tauri command handler** | 返回 `Result`，错误通过 Tauri invoke 的 Err 传回前端；前端 catch 后 toast 提示 | pane 不存在、channel 关闭 |
| **后台 tokio task** | `Result` 向上传，或发 error event 给前端；**禁止** panic 传播到主线程 | PTY 关闭、SSH 断开 |
| **初始化 / main** | `unwrap()` 可接受 — 启动失败就是硬错误 | Tauri 配置加载失败、端口被占 |

### 5.2 内部错误类型

```rust
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("PTY error: {0}")]
    Pty(#[from] portable_pty::Error),
    #[error("SSH error: {0}")]
    Ssh(String),
    #[error("channel closed")]
    ChannelClosed,
    #[error("pane not found: {0}")]
    PaneNotFound(String),
}

pub type SessionResult<T> = Result<T, SessionError>;
```

`anyhow::Result` 只在 main 和原型代码里用，业务代码返回类型统一用 `SessionResult`。

### 5.3 `unwrap` / `expect` 纪律

- command handler 和后台 task 里**禁止** `.unwrap()`。
- 初始化 / main 里允许 `.unwrap()`，但优先 `.expect("这里写明失败场景")`。
- 所有 `.unwrap()` 都必须有注释说明为什么这里不会 panic（比如"此处 channel 不可能关闭因为 handle 还在"）。

---

## 7. 异步与线程

### 6.1 线程模型

```
┌──────────────────────────┐    invoke      ┌──────────────────────────┐
│  前端主线程 (JS)          │ ──────────────► │  Tauri command handler   │
│  - requestAnimationFrame │                 │  - handle_input          │
│  - Canvas 2D 绘制        │ ◄────────────── │  - resize_term           │
│  - Activity Bar / Dock   │  events         │  (sync，跑 tokio worker) │
└──────────────────────────┘                └──────────┬───────────────┘
                                                        │ spawn
                                                        ▼
                                           ┌──────────────────────────┐
                                           │  Tokio 后台线程池         │
                                           │  - PTY read/write loop   │
                                           │  - SSH message loop      │
                                           │  - Term 处理 + 输出攒包   │
                                           │  - 16ms flush 定时器     │
                                           └──────────────────────────┘
```

### 6.2 核心约束

1. **Tokio runtime 在 main 创建一次**，传给 Tauri `Builder`。command handler 内用 `tauri::State` 获取全局状态（含 `Arc<Runtime>`）。**禁止**在 command 内部 `Runtime::new()`。
2. `backend` 模块跑 `tokio::spawn` 任务，**禁止**用 `std::thread::spawn` 混着 tokio 任务。
3. **Term 在 Rust 线程池里**：`alacritty_terminal::Term` 不是 Send，但它完全不需要 Send — 每个 pane 的 Term 实例只在它自己的后台 tokio task 里操作，不跨线程移动。**禁止**尝试把 Term move 到另一个 tokio task。
4. **channel 分方向选型 + 丢弃策略**（每个 pane 独立一对）：
   - `backend_to_term`：后台 PTY/SSH → Term，type `Vec<u8>`，**丢旧消息**（终端输出要最新），用 `std::sync::mpsc`（16ms flush task 内 `try_recv`）
   - `ui_to_backend`：command handler（前端 invoke）→ 后台 PTY stdin，type `Vec<u8>`，**丢新消息**（用户输入要有序），用 `tokio::sync::mpsc`（后台 task `recv().await`）
   - **禁止**两个方向同类型 — `std::sync::mpsc::Receiver::recv()` 会阻塞 tokio worker 线程
   - **丢弃策略**（channel 满时 try_send 返回 Err）：
     - `backend_to_term` 满 → **丢旧消息**（PTY 输出源源不断，旧字节过时了）
     - `ui_to_backend` 满 → **丢新消息**（用户输入要顺序执行）
5. **command handler 是 sync 函数**，内部**禁止** `.await`。要做异步操作（如 PTY 启动）就在 handler 里 `spawn` tokio task，handler 立即返回 `Ok` 表示请求已接收。
6. **Term 输出攒包 + 16ms flush 定时器**：后台 task 收到 Term 处理后的 grid diff，先攒进 `Vec<u8>`；一个独立的 `tokio::time::interval(Duration::from_millis(16))` task 触发 flush，一次性把攒好的输出推给前端（Tauri event 或 command 返回值）。**禁止**每个 ANSI 字符单独 invoke — IPC 序列化 + 拷贝开销会把终端渲染拖垮。

### 6.3 SessionHandle trait 完整示例

`SessionHandle` 是本地 PTY 和 SSH 的统一抽象，**核心设计是 handle 本身在 Rust 后台 task 里，command handler 只通过 channel 发请求**。

```rust
// ✅ Session trait（本地/SSH 共用）
use std::sync::mpsc;
use tokio::sync::mpsc as tokio_mpsc;

/// 终端会话句柄，持有 PTY 或 SSH channel 的写入端。
///
/// # 线程安全
/// `SessionHandle` 是 Send，可以 move 到 tokio task 里；方法是同步的，
/// channel 满时 try_send 直接返回 Err，不阻塞 tokio worker。
pub trait SessionHandle: Send {
    /// 向 PTY stdin 或 SSH channel 写入用户输入字节。
    /// channel 满时返回 Err，调用方决策丢新消息。
    fn send_input(&mut self, bytes: &[u8]) -> SessionResult<()>;

    /// 通知后端调整终端尺寸。
    fn resize(&mut self, cols: u16, rows: u16) -> SessionResult<()>;

    /// 优雅关闭。drop 内部 sender 触发后台 task 退出。
    fn close(self);
}

/// 本地 PTY 会话实现。
pub struct LocalSessionHandle {
    input_tx: tokio_mpsc::Sender<Vec<u8>>,
    resize_tx: tokio_mpsc::Sender<(u16, u16)>,
}

impl SessionHandle for LocalSessionHandle {
    fn send_input(&mut self, bytes: &[u8]) -> SessionResult<()> {
        // try_send 非阻塞；满时丢新消息
        let _ = self.input_tx.try_send(bytes.to_vec());
        Ok(())
    }

    fn resize(&mut self, cols: u16, rows: u16) -> SessionResult<()> {
        let _ = self.resize_tx.try_send((cols, rows));
        Ok(())
    }

    fn close(self) {
        drop(self.input_tx);
        drop(self.resize_tx);
        // sender drop 后后台 task 的 receiver 感知关闭并退出
    }
}
```

**设计要点**：
- trait 里**没有** Term — Term 属于 16ms flush task，Session 只管字节流。
- `SessionHandle::send_input` 签名是 `&mut self` + `&[u8]` — 直接传切片，调用方零 clone。
- `close(self)` 拿走所有权 — 防止 close 后还有调用。
- 返回 `SessionResult<()>` — command handler 里 match 后决定返回什么。

---

## 8. 日志规范

| 级别 | 用途 |
|---|---|
| `trace!` | 每个字符的收发（开发时用，发布前评估是否保留） |
| `debug!` | PTY 启动/关闭、SSH 连接状态、Term 尺寸变更、16ms flush 攒包大小 |
| `info!` | 应用启动/关闭、Tauri window 事件 |
| `warn!` | 非致命错误：断线尝试重连、channel 队列满、IPC 序列化失败 |
| `error!` | 致命错误：无法恢复的 backend 错误、PTY spawn 失败 |

**初始化**（main.rs）：
```rust
env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
    .format_timestamp_millis()
    .init();
```

**日志内容要求**：错误日志必须带上下文（如 `"PTY 关闭: cols={}, rows={}"`），禁止笼统的 `"error"` 或 `"failed"`。

---

## 9. 依赖管理

见第 2.2～2.5 节。补充：

- **禁止**同时引入功能重叠的 crate（如同时用 `log` 和 `tracing`）。
- `cargo update` 前先 `cargo tree -d`，有重复依赖先解释再决定是否接受。
- `Cargo.lock` 的变更只来自实际更新依赖时，禁止手动编辑。
- 前端 `package-lock.json` 同理，禁止手动编辑。

---

## 10. 性能与 clone 约束

### 9.1 clone 决策顺序（强制按序判断）

每次遇到数据传递、存储、共享时，**必须按以下 4 步顺序选方案**，跳过某一步时必须说明为什么（写在代码注释或迭代回复里）：

1. **第 1 步：能不能用引用？** — `fn foo(data: &[u8])` / `fn foo(data: &Config)` / `fn foo(data: &mut SessionState)`。引用传递零开销，永远是第一选择。
2. **第 2 步：能不能 move 所有权？** — 如果源数据用完不再用，直接 `process(input)` 而不是 `process(input.clone())`。Vec<String> 等堆分配类型 move 只是栈上转移指针，内部 buffer 不复制，O(1)。
3. **第 3 步：能不能用 Arc？** — 数据需要跨线程或多处共享时，用 `Arc<T>`。Arc 的 `.clone()` 只是引用计数 +1（O(1)），不碰数据本身。**但**：Arc 有原子引用计数开销，**仅当数据较大（> 1KB）且共享次数 ≥ 2 时才推荐**。
4. **第 4 步：最后才 clone** — 前 3 步都不适用时才用 clone。clone 是 O(n) 堆分配，成本最高。

### 9.2 硬性禁止场景

以下 clone 无论热路径冷路径，**一律禁止**：

- Copy 类型（`u8`、`bool`、`usize`、`f64`）的 `.clone()` — clippy 会警告 `clone_on_copy`。
- **热路径任何位置**：Term 输出攒包循环、grid cell 遍历、每 16ms flush task、`requestAnimationFrame` callback 里的前端代码 — 这些地方**零 clone**。
- 能 move 却 clone — 比如 `process(input.clone())` 且 `input` 后面不再用。
- 传参时目标 API 能接受 `&[u8]` / `&str` / `&T`，却先 clone 再传。
- **禁止**用 `String.to_owned()` / `String::from()` / `Vec::from(slice)` 等 `.clone()` 的"同义词"绕过"目标 API 能不能接受引用"的判断。但如果原始数据是 `&str`、目标 API 明确要 `String`（跨 channel 必须 Owned），`.to_owned()` 是正确做法。

### 9.3 成本速查表

| 操作 | 时间复杂度 | 额外开销 | 说明 |
|---|---|---|---|
| `Vec<u8>.clone()` | **O(n)** | 堆分配 + 拷贝所有字节 | PTY 输出字节流尤其贵 |
| `String.clone()` | **O(n)** | 堆分配 + 拷贝所有字节 | 同上 |
| `Arc<Vec<u8>>` 的 clone | **O(1)** | 原子引用计数 +1 | 不碰数据 |
| `&T` 引用传递 | **O(1)** | 栈上一个指针 | 零堆分配 |
| move 所有权 | **O(1)** | 栈上转移指针 | 内部 buffer 不复制 |
| Tauri IPC invoke | ~**5-10ms** | 序列化 + 跨进程边界 + 反序列化 | 比 clone 更贵，**必须批量攒包** |

### 9.4 Arc 适用边界

- **推荐用 Arc**：数据 > 1KB + 共享次数 ≥ 2（多个模块同时持有）+ 需要跨线程传递。项目里的典型用法：`Arc<Config>`（全局只读配置）。
- **不推荐用 Arc**：数据 < 100B（直接 clone 更快）、只共享 1 次（move 就行）、不跨线程（`Rc` 更快但不是 Send）。
- **禁止**用 `Arc<Vec<u8>>` 传 PTY 输出字节 — Vec 可以直接 move 跨 channel。

### 9.5 IPC 性能约束（本项目关键）

Tauri IPC 是本项目性能最大风险点，必须遵守：

1. **终端输出**：攒 16ms 或 ≥ 4KB 字节后**一次性**推给前端（用 Tauri `app.emit("term-output", payload)` event 或 command 返回值）。**禁止**每个字符单独 invoke。
2. **键盘输入**：command handler 是 sync + try_send，单次 invoke 开销 ~5ms 可接受（人类按键速度远低于此）。**禁止**键盘输入走 batch。
3. **Session 管理**：create/close/resize 属于低频操作，不需要 batch。
4. **文件树 ls**：一次性返回完整目录列表（前端递归懒渲染），**禁止**每文件单独 invoke。

### 9.6 Rust 后端硬约束

**任何阶段不得违反**，这些约束直接决定终端渲染速度上限：

1. **channel 硬容量上限**：每个 pane 的 `backend_to_term` 和 `ui_to_backend` 通道容量**硬限制**为 256。`backend_to_term`（丢旧）：满了 try_send 失败直接丢最旧消息，防止 PTY 瞬间大量输出撑爆内存；`ui_to_backend`（丢新）：满了 try_send 失败直接丢最新。**禁止**无界通道（`Vec::new()` 动态扩容）。
2. **Vec 预分配**：所有临时缓冲区必须 `Vec::with_capacity(N)`，禁止让它在热路径里频繁扩容：
   - flush buffer → `Vec::with_capacity(4096)`（≥ 4KB 触发）
   - snapshot buffer → `Vec::with_capacity(cols * rows * 24)`（每个 cell 预估 24 字节，按 grid 尺寸预分配）
   - PTY 读取 buffer → `Vec::with_capacity(4096)`（和 PTY read 块大小匹配）
3. **热路径禁止 format! 和 String::new()**：flush task 循环、PTY 读取循环、grid 遍历里**禁止**任何 `format!` / `String::new()` / `format_args!` / `println!`。需要日志用 `log::trace!` 并确保 release 构建 trace 级别关闭（见第 9.9 节构建约束）。
4. **热路径禁止 Box 分配**：flush task 和 PTY 读取循环里**禁止** `Box::new()` / `Box::pin()`。动态数据结构预分配或用栈上固定大小数组（`[u8; 4096]`）。
5. **tokio spawn 数量上限**：后台同时运行的 tokio task 数量 = 活跃 pane 数 × 2（PTY read + flush timer）+ 3（SessionManager + Config watcher + 预留）。**禁止**在 flush 循环或 PTY read 回调里 `tokio::spawn` 新 task。
6. **Mutex 替换为 try_lock 或 RwLock**：锁竞争是终端输出高频路径的定时炸弹。持有锁超过 1ms 立即重构，改成无锁设计（如 channel 传递所有权）。

### 9.7 Tauri / WebView2 硬约束

前端壳层的性能下限，任何阶段不得降级：

1. **WebView2 强制 GPU 加速**：`tauri.conf.json` 的 `app.windows[0].webviewUrl` 对应启动参数加 `--force-gpu-rasterization`，**禁止**让 WebView2 退化到 CPU 软件光栅化（弱机器 fallback）。
2. **WebView2 禁用后台功能**：启动参数加 `--disable-background-networking` + `--disable-default-apps` + `--disable-smooth-scrolling`。平滑滚动终端里没用反而有渲染开销。
3. **窗口禁用透明和毛玻璃**：`transparent: false`、`decorations: true`（或自定义但**禁止** CSS `backdrop-filter: blur()`）。透明窗口让 WebView2 每帧做 alpha 合成，性能下降 30%。
4. **rAF 无脏数据立即跳过**：`requestAnimationFrame` 回调入口第一行检查"是否有新 snapshot"，没有直接 `return`。**禁止**每帧都 clearRect + 重画。
5. **Canvas 禁用抗锯齿**：初始化 Canvas context 后立即 `ctx.imageSmoothingEnabled = false`。终端像素字体不需要抗锯齿，开启反而让每帧多一次子像素插值计算。

### 9.8 Vue / Pinia 硬约束

前端布局层的性能约束，防止 Vue 响应式系统拖慢 Canvas：

1. **snapshot 数据用 markRaw 包装**：Canvas 收到的 snapshot（grid 数据、脏行 diff）是大数组，**禁止**放进 Vue 的 reactive/ref 里（会触发深层 Proxy 包装，每帧 get/set 代理开销 ~2ms）。用 `markRaw(snapshot)` 包裹后再存入 store，Canvas 直接引用。
2. **大对象禁止 v-if 频繁切换**：TerminalCanvas 组件**禁止**在父组件里用 `v-if` 控制显示隐藏，用 `v-show`（display:none，不销毁 DOM 节点）。Canvas 销毁重建开销 ~10ms。
3. **activity bar / 侧栏面板用 v-if**：非频繁切换的面板（设置、SSH 密钥）用 `v-if` 懒加载，减少初始 DOM 节点数量。
4. **禁止深度 watch**：**禁止**对 snapshot、grid、session 列表做 `watch(() => state.snapshot, ..., { deep: true })`。深层 watch 遍历整个数组触发响应式，每帧开销 ~5ms。改成浅比较或事件驱动。
5. **Canvas DOM 元素加 CSS containment**：Canvas 元素的 CSS 必须包含 `contain: paint; will-change: contents;`。告诉浏览器这是独立绘制区域，重排/重绘不向外扩散。
6. **弹窗全局挂载（对齐前端 TS 规约 §4.7）**：新建/编辑/设置等 Modal 在 `App.vue` 挂载一次（`Teleport to="body"`），显隐由 store 布尔控制；禁止寄生在只在侧栏可见时才挂载的面板组件内；调用方不得为渲染弹窗而切换侧栏/布局（曾出现标题栏「新建连接」与侧栏联动的 bug）。
7. **打开 SSH 主机必须显式构造连接对象（对齐前端 TS 规约 §3.6）**：`Host` 不含 `ssh` 字段，走 `openTerminalForHost` 时 SSH 主机须构造 `ssh:{host,port,user,password,group,displayName}`，严禁透传 `Host`（否则回退本地 shell）。

### 9.9 构建硬约束

release 构建的性能下限，任何阶段不得放松：

1. **Rust release profile**（`Cargo.toml`）：
   ```toml
   [profile.release]
   opt-level = 3
   lto = true
   codegen-units = 1
   strip = true      # 符号剥离，包体积小 + 加载快
   panic = "abort"    # 崩溃直接 abort，不展开 unwinding
   ```
   **禁止**在 release profile 里降 opt-level（opt-level = 1/2）或关 lto。
2. **日志 release 级别强制 Warn**：`Cargo.toml` 里 `log` crate 的 release feature 必须是 `max_level_warn`：
   ```toml
   log = { version = "0.4", features = ["max_level_warn"] }
   ```
   **禁止** release 里开 trace/debug 级别（每帧 flush 循环里的 trace! 开销极大）。
3. **Tauri release 关 devtools**：`tauri.conf.json` 的 `app.withGlobalShortcuts(false)` + `builder.with_devtools(false)`（或直接不调）。WebView2 devtools 注入调试钩子，每帧多一次性能采样。
4. **前端 vite 生产构建**：`vite.config.ts` 里 `build.minify = 'esbuild'` + `build.cssMinify = true` + `build.sourcemap = false` + `build.target = 'es2020'`。**禁止** release 带 source map（体积大 + eval 解析慢）。
5. **包体积目标**：release 构建后，Rust 二进制 ≤ 8MB + 前端资源 ≤ 3MB + WebView2 runtime 共享。**禁止**依赖大体积库（如 chart.js 2MB+、完整 lodash）。

### 9.10 clone 审查 checklist

写完代码后，**grep `.clone()` 逐个检查**，每一个都要能回答：

- [ ] 这是热路径吗？（Term 攒包 / grid 遍历 / 16ms flush / requestAnimationFrame）→ 如果是，**删除**
- [ ] 源数据用完还会用吗？→ 如果**不会**，改成 **move**（第 2 步）
- [ ] 目标 API 能接受 `&T` / `&[u8]` 吗？→ 如果**能**，改成**引用**（第 1 步）
- [ ] 数据大且共享次数多吗？→ 如果**是**，考虑 **Arc**（第 3 步）
- [ ] 以上都不行，为什么必须 clone？→ 在代码旁写注释说明原因

### 9.11 完整示例

```rust
// ❌ 违反第 2 步：能 move 却 clone
fn handle(input: Vec<u8>) { ... }
handle(pending_bytes.clone());  // pending_bytes 后面不再用

// ✅ 正确：直接 move
handle(pending_bytes);

// ❌ 违反第 1 步：目标 API 能接受 &[u8] 却 clone
fn parse(data: &[u8]) { ... }
parse(raw_bytes.clone());  // raw_bytes 本身就是 Vec<u8>

// ✅ 正确：传切片引用
parse(&raw_bytes);

// ❌ 违反第 9.2 条禁止场景：热路径里 clone
fn flush_task(state: &mut TermState) {
    let mut output = Vec::new();
    while let Ok(bytes) = state.backend_to_term_rx.try_recv() {
        output.extend(bytes.clone());  // ❌ 热路径里 clone PTY 输出
    }
}

// ✅ 正确：直接 extend（bytes 是 Vec<u8>，extend 会 move 内部数据）
fn flush_task(state: &mut TermState) {
    let mut output = Vec::new();
    while let Ok(bytes) = state.backend_to_term_rx.try_recv() {
        output.extend(bytes);  // ✅ move，零分配
    }
}
```

---

## 11. 安全

- **SSH 连接**：密码走环境变量或交互输入，**禁止**硬编码到代码里。日志里不打印完整密码或私钥片段。
- **PTY 路径**：禁止通过环境变量或命令行参数注入任意路径；路径须校验为合法文件路径。
- **channel 满处理**：见第 6.2 节丢弃策略。**禁止**在任何线程阻塞等待 channel 腾空位。
- **panic 边界**：后台 tokio task 里的 panic 会被 tokio 捕获并传播到 JoinHandle，**必须**在 spawn 后对 JoinHandle 加 `catch_unwind` 或在 task 内部用 `std::panic::catch_unwind(|| { ... })` 包裹业务逻辑，防止整个进程崩溃。command handler 里的 panic Tauri 会捕获并转成前端 invoke Err。
- **IPC 数据校验**：前端 invoke 传过来的 `pane_id`、`bytes` 等参数在 command handler 内**必须校验**（非空、长度上限），禁止直接信任前端输入。

---

## 12. 注释与文档

> 对应总则第 5 条「注释尽可能详细」。

### 11.1 Rust 公共 API 文档（`///`）

- 每个 `pub fn`、`pub trait`、`pub struct`、`pub enum` **必须**有 `///` 文档注释。
- 文档结构：**意图说明** → **参数说明**（每个参数含义和约束）→ **返回值说明** → **边界条件/线程安全/性能注意**（如适用）→ **典型调用示例**。
- Tauri command 的文档注释**必须**说明调用方（前端哪个组件 invoke）、性能要求（能否 batch）。

### 11.2 私有函数注释

- 私有函数用 `//` 行注释，但**复杂逻辑**（线程同步、channel 满处理、IPC 攒包策略、热路径里的非直觉操作）必须写 `//` 多行块注释解释「为什么这样写」。
- 简单的 getter/setter 可以省略注释，但如果命名不直观还是要写一行说明。

### 11.3 模块注释（`//!`）

- 每个 `.rs` 文件顶部**必须**有一行 `//!` 模块注释，一句话说明职责。
- 子模块目录的 `mod.rs` 也要写 `//!`，说明本目录各子模块的分工边界。

### 11.4 前端注释

- 每个 `.vue` 文件顶部**必须**有 `<!-- 组件职责：一句话说明 -->`。
- `<script setup>` 里复杂的响应式计算（如 grid snapshot 生成逻辑）必须写 `/** */` 块注释说明算法。
- Pinia store / composable 顶部用 `/** */` 说明它管理什么状态、依赖什么 invoke。

### 11.5 代码旁注释

以下位置**必须**在代码旁写注释：
- 所有 `.unwrap()` / `.expect()`（说明为什么这里不会 panic）
- 所有 `unsafe` 块（说明为什么 safe、风险边界在哪）
- 所有 `#[allow(clippy::xxx)]`（说明为什么豁免这条 lint）
- 所有非直觉的性能优化（如「这里用 drain 替代 clone」「攒 16ms 再 flush」）
- 所有 channel 满时的丢弃策略
- 所有 Tauri IPC 调用（说明为什么需要这个 invoke、为什么不 batch 或为什么要 batch）

### 11.6 纪律

- 改动行为时**同步更新注释**；不写与代码矛盾的过期注释。
- **禁用以「历史」为由的措辞**：描述默认值、兼容性时用中性表述。
- 临时注释掉的代码不要提交；确需保留须说明原因。`TODO` 格式：`// TODO: 说明`。

---

## 13. alacritty_terminal 使用约定

### 12.1 初始化

```rust
let mut term = Term::new(
    term_config,     // alacritty_terminal::term::Config
    &event_proxy,    // 用空 EventProxy，我们自己处理事件
    size,            // 初始窗口尺寸
);
```

### 12.2 读取 grid 输出

Term 处理 PTY 字节后，我们遍历 grid 拿到每个 cell 的内容，**生成一个紧凑的 snapshot**（Rust 后端直接编码成前端能反序列化的格式），推给 Canvas：

```rust
fn snapshot_grid(grid: &Grid<IndexedCell>) -> Vec<CellSnapshot> {
    let mut out = Vec::with_capacity(grid.rows() * grid.cols());
    for row in 0..grid.rows() {
        for col in 0..grid.cols() {
            if let Some(cell) = grid.cell(Point::new(row, col)) {
                out.push(CellSnapshot {
                    row: row as u16,
                    col: col as u16,
                    glyph: cell.c,
                    fg: cell.fg.into_u32(),  // 转 RGB
                    bg: cell.bg.into_u32(),
                });
            }
        }
    }
    out
}
```

### 12.3 禁止事项

- **不要**自己解析 ANSI escape sequence — Term 已经做了。
- **不要**手动滚动 grid — Term 内部维护。
- **不要**把 Term move 到另一个 tokio task — Term 不是 Send。
- **不要**让前端持有 Term 引用 — 前端只收 snapshot，调 Canvas API 画。

---

## 14. Canvas 2D 绘制约定（终端渲染层）

### 14.1 原则：Canvas API 批量画，不走 DOM + 两层绘制优化

前端 TerminalCanvas 组件收到 Rust 推过来的 grid snapshot（或脏行 diff），**直接调 Canvas 2D API 画字符**。**两层关键优化（cat 大文件刷屏也能 60fps）**：

**第一层 — Rust 后端：行级脏标记 + 二进制序列化**：
- 维护 `dirty_rows: BitSet`（alacritty grid 每行一个标记），16ms 定时器触发时只推变化的行，不是整个 grid 100×30
- IPC 序列化用 `bincode`（比 JSON 快 5-10x，体积小 60-80%）

**第二层 — Canvas 前端：连续同色分块绘制 + 离屏滚动**：
- **连续同色分块绘制**：一行里连续同背景色 cell 合一次 `fillRect`；连续同色同字重字符合一次 `fillText`。一行 100 个 cell 从约 200 次 API 调用降到 ≤6 次
- **离屏滚动优化**：高频滚动时，用 `ctx.drawImage()` 把当前画布整体上移 N 行，只画新出现的几行。60fps 连续刷大文件零丢帧

连续同色分块绘制示例（一行 `"hello   world"`，背景全黑、前景全白、中间有 3 个空格）：
```
笨方案：11 个 cell → 22 次 API 调用（每 cell 一次 fillRect + 一次 fillText）
优化后：
  1. fillRect 整行黑背景    ← 1 次
  2. fillText("hello")      ← 1 次（连续同色同字重）
  3. fillRect(空格背景)     ← 1 次（连续空格合并）
  4. fillText("world")      ← 1 次
  = 4 次 API 调用，比 22 次快 5 倍
```

**禁止**用 xterm.js 的 DOM 渲染路径；**禁止**逐 cell 独立 `fillRect` + `fillText`（不做分块）；**禁止**每帧重新创建 Canvas context。

### 14.2 性能约束

1. **requestAnimationFrame 驱动**：TerminalCanvas 的绘制循环由 `requestAnimationFrame` 驱动，每帧检查是否有新 snapshot（Vue 的 reactive ref 或 queue 检测）。
2. **跳过完全相同的 cell**：如果 snapshot 和上一帧完全一致，直接跳过绘制（不要 clearRect + 重画）。
3. **行级 diff 优先**：Rust 后端推脏行 diff 时，前端只重画变化的行，不重画整个 grid。
4. **高频滚动检测**：短时间内（如 200ms）连续收到大量新行 → 自动启用离屏滚动优化（drawImage 上移）。
5. **字体缓存**：`ctx.font` 设置后缓存 Font 对象，不每帧重建。
6. **Canvas 尺寸 = Term grid 尺寸 × 单 cell 像素宽高**：resize 时一次性 `canvas.width = cols * cellWidth`，不频繁调整。
7. **snapshot 序列化格式统一用 bincode**：前端收到后用 `bincode` 反序列化（或 Rust 端直接编码成前端能读的二进制 + 自定义解码），**禁止** IPC 里用 JSON 传 snapshot 字节流。

### 14.3 快捷键与输入映射规则

**核心原则**：键盘事件在**前端捕获**（`keydown` / `keypress`），**映射逻辑在 Rust 后端**（`key_event_to_bytes` 纯函数），command handler 做 invoke。

前端捕获：
```typescript
// TerminalCanvas.vue
window.addEventListener('keydown', (e) => {
    // 阻止默认行为（如 Ctrl+C 不触发浏览器复制）
    if (isTerminalKey(e)) e.preventDefault();
    invoke('handle_input', {
        pane_id: currentPane.value.id,
        // 传原始 key code + modifiers，Rust 做映射
        key: e.key,
        code: e.code,
        shift: e.shiftKey,
        ctrl: e.ctrlKey,
        alt: e.altKey,
    });
});
```

Rust 映射（纯函数）：
```rust
/// 键盘事件 → 终端字节序列。纯函数，无副作用。
pub fn key_event_to_bytes(key: &str, code: &str, shift: bool, ctrl: bool, alt: bool) -> Vec<u8> {
    // Ctrl+C → [0x03]，Ctrl+D → [0x04]，方向键 → CSI 序列...
    // 完整映射表见 Phase 2 实现
}
```

**约束**：
- `key_event_to_bytes` 是**纯函数**，只根据输入参数输出 Vec<u8>，**禁止**内部调 channel 或存状态。
- 可打印字符（字母数字符号）直接 `key.as_bytes().to_vec()`，单字符 to_vec 开销可接受。
- F1-F12、PageUp/Down、Home/End 的 CSI 序列在 Phase 3 前可以不实现。

---

## 15. AICHANGELOG.md 机制（意图复用）

> 对应总则第 7 条。

### 14.1 规则

- **文件位置**：仓库根目录 `AICHANGELOG.md`（不存在则新建）。
- **何时记**：新增功能、改变行为、调整结构、改依赖/配置/错误语义等**非平凡改动**。纯格式化、拼写、注释微调可不记。
- **谁来记**：每次迭代结束时，AI 必须追加一条；Bug 修复也必须记（包括根因和修复方式）。

### 14.2 格式（语义化、置顶、无分隔线）

```markdown
## 2026-10-03 Phase 1 新增 Cargo init + Tauri 空壳
- 背景/动机：项目从零开始，必须先建立可编译运行的基线。技术栈从 eframe/egui 切换到 Tauri + Vue 3，后端 Rust 核心保留。
- 关键改动点：Cargo.toml 声明 tauri 依赖；前端 vite + vue 空窗口；main.rs 初始化 tokio runtime 后调用 tauri::Builder。
- 约束与权衡：暂不引入 alacritty_terminal 和 portable-pty，先跑通 Tauri 壳 + Vue 前端 + tokio runtime 生命周期。
```

### 14.3 格式要求

- 新条目始终**置顶**。
- 条目之间仅空一行，**不使用** `---` 分隔线。
- 日期格式 `YYYY-MM-DD`。
- 条目标题：`## 日期 Phase/类型 一句话标题`。

---

## 16. 测试规范

### Rust 端
直接用内置 `#[test]` + `mod tests`。Tauri command 的测试可以用 `tauri::test`。

- **必须覆盖场景**：正常路径、空输入、错误路径（channel 关闭、PTY 断开、SSH 拒绝）、边界（Term 尺寸 0x0、grid 滚动到顶/底）。
- `cargo clippy -- -D warnings` 在交付前必须通过。

### 前端（Vue/TS）
用 Vitest + Vue Test Utils。

- 组件测试覆盖：Canvas 绘制快照匹配、键盘事件映射、snapshot diff 正确性。
- `npm run build` 无 TypeScript error。

---

## 17. 格式化与 lint

### rustfmt
`cargo fmt --all`，默认配置即可。

### clippy
`cargo clippy --all-targets --all-features -- -D warnings` — warning 零容忍。

**每次改动后必须清零**：每完成一次修改就重跑本命令，输出必须零 error、零 warning，不能以「交付前再查」为由跳过。

- 禁止 `-A <lint>`（含 `-A clippy::xxx`）与 `#[allow(...)]` 用来绕过现存告警；正确做法是修代码、删无用代码/依赖。
- 基线告警（非本次引入）同样必须修掉；工具链升级新增的 lint 告警同样修，不得豁免。
- 唯一允许的例外：`too_many_arguments`（构造函数参数多但拆 builder 更糟）、`needless_doctest_main`（示例代码有 `fn main`），且必须在代码里注释豁免原因。**禁止**全局 `#![allow(clippy::all)]`。

### 前端
`npm run lint`（ESLint）+ `npm run build`（TypeScript 类型检查）。零 error。

---

## 18. AI 工作流与输出格式

> 对应总则第 9 条。

### 17.1 思考流程（严格执行，不可跳过）

1. **复述需求**：用 1-2 句话确认未误解。
2. **分析约束**：项目当前状态（已完成哪些 Phase、模块结构）、技术栈限制（Term 非 Send、channel 方向、热路径禁止 clone、IPC 必须批量攒包）。
3. **设计方案**：多方案时简要对比后选最优。
4. **自我质疑**：写码前问「空值、Term 跨线程、channel 满、clone 开销、热路径分配、panic 边界、IPC 序列化开销」等潜在问题。
5. **写代码**。
6. **自查**：逻辑正确性与边界情况各检查一次，跑 `cargo check` / `cargo clippy` / `npm run build`。

### 17.2 修改前必须做的事

1. **先读后改**：对要修改的文件，先用 Read 工具完整阅读最新内容，再动手 Edit。
2. **说明意图**：修改前输出"本次修改清单"：要改哪些文件、每个文件改什么、为什么改。
3. **一次只改必要文件**：与当前目标无关的代码不动。

### 17.3 输出格式

先给简短【思路】，再给【代码/文件变更】，最后给【说明】（关键设计决策、约束与权衡、后续建议）。

### 17.4 沟通风格

简洁直接；不确定就说不确定，不编造；需求不清先问 1-2 个关键问题，不猜测；对「能不能/可不可以」类可行性问题只做可行性分析，不改代码。

---

## 19. 建议 commit message

单一提交原则：一次提交只表达一个改动意图。格式：

```
<type>(<scope>): <subject>

<body>
```

| type | 说明 |
|---|---|
| `feat` | 新功能（Phase N 验收通过后） |
| `fix` | bug 修复 |
| `refactor` | 不改变行为的代码重组 |
| `perf` | 性能优化（减少 clone、减少 IPC 次数、批量攒包） |
| `chore` | 构建、依赖、脚本变更 |
| `docs` | 文档更新 |
| `frontend` | 前端 Vue/TS 变更 |

---

## 20. 检查清单（AI 红线）

### Rust 编译与 lint
- [ ] `cargo check` 通过，无 error
- [ ] `cargo clippy --all-targets --all-features -- -D warnings` 通过，零 error、零 warning
- [ ] 未用 `-A <lint>` / `#[allow(...)]` 豁免现存告警（规范列明的例外除外且已注释原因）
- [ ] `cargo fmt --all` 已执行
- [ ] `cargo tauri dev` 启动后不 panic

### 前端构建
- [ ] `npm run build` 通过，无 TypeScript error
- [ ] 无 xterm.js DOM 渲染代码
- [ ] Canvas 2D API 直接绘制

### 热路径性能
- [ ] Term 输出攒包循环里**无** `.clone()` / `.to_owned()`（热路径零 clone）
- [ ] Grid snapshot 生成里**无** clone（用 move / extend）
- [ ] 16ms flush 定时 task 里**无** clone
- [ ] Channel 分方向选型（backend_to_term 用 std::sync::mpsc，ui_to_backend 用 tokio::sync::mpsc）

### clone 审查（逐条 grep `.clone()` 验证）
- [ ] 无 Copy 类型 clone（clippy 会报 `clone_on_copy`）
- [ ] 无「能 move 却 clone」场景
- [ ] 无「能引用却 clone」场景
- [ ] 所有 clone 都经过第 9.1 节决策顺序校验

### IPC 性能（本项目关键）
- [ ] 终端输出走批量攒包（16ms 或 ≥ 4KB 后一次性推送）
- [ ] 键盘输入走单次 invoke（不 batch）
- [ ] 无每个字符单独 invoke 终端输出

### 性能硬约束红线（第 9.6-9.9 节逐条验证）
- [ ] 所有 channel 容量硬限制为 256（无界通道禁止）
- [ ] 热路径里无 `format!` / `String::new()` / `Box::new()` / `Box::pin()`
- [ ] 热路径里所有 Vec 缓冲区用 `Vec::with_capacity(N)` 预分配
- [ ] 后台 tokio task 数量 ≤ 活跃 pane × 2 + 3（flush/PTY/session/config/预留）
- [ ] 所有 tokio::spawn 不在 flush 循环或 PTY 回调里
- [ ] 锁持有时间 ≤ 1ms（Mutex 竞争 → 改无锁）
- [ ] WebView2 启动参数含 `--force-gpu-rasterization` + `--disable-background-networking`
- [ ] 窗口 transparent=false + 禁止 backdrop-filter 毛玻璃
- [ ] Canvas context 初始化立即 `ctx.imageSmoothingEnabled = false`
- [ ] rAF 回调入口有脏数据检查（无新 snapshot 立即 return）
- [ ] snapshot 大数组用 `markRaw` 包装（不进 Vue reactive）
- [ ] TerminalCanvas 用 v-show（不是 v-if）
- [ ] 无深度 watch（`deep: true`）
- [ ] Rust release profile 含 `opt-level = 3` + `lto = true` + `strip = true` + `panic = "abort"`
- [ ] log crate release feature = `max_level_warn`（无 trace/debug）
- [ ] vite release 含 `minify: esbuild` + `sourcemap: false`
- [ ] 依赖体积控制（Rust 二进制 ≤ 8MB，前端资源 ≤ 3MB）

### 性能基准测试（每 Phase DoD 必须跑）
- [ ] `cat /dev/urandom | head -c 10M` 连续刷 10MB，Canvas 渲染 **≥ 45fps**（弱机器 ≥ 30fps）
- [ ] 100×30 grid（3000 cell）**单帧 Canvas 绘制耗时 ≤ 8ms**
- [ ] SSH 按键回显延迟 **≤ 20ms**（invoke + PTY 往返）
- [ ] 3 pane 同时刷大文件，整体 fps **≥ 单 pane 的 80%**（线性降级验证）
- [ ] 空闲状态 CPU 占用 **≤ 2%**（rAF 正确跳过无脏数据帧）
- [ ] release 构建内存占用（单 pane 空闲）**≤ 100MB**

### 架构约束
- [ ] Tauri command handler 里没有 `.await`
- [ ] tokio task 里没有跨线程 move Term
- [ ] Tokio runtime 在 main 创建一次
- [ ] 没有引入 `eframe` / `egui` / `egui_term` / `xterm.js`

### 错误处理
- [ ] command handler 和后台 task 里没有 `.unwrap()`
- [ ] 所有 `.unwrap()` 都有注释说明为什么不会 panic
- [ ] 后台 tokio task 的 panic 被正确捕获

### 代码质量
- [ ] 新增依赖已声明且版本明确
- [ ] 每个 Rust 文件顶部有 `//!` 模块注释
- [ ] 公共函数 / trait 有详细 `///` 文档
- [ ] Tauri command 签名与前端 invoke 参数严格匹配
- [ ] 每个 Vue 文件顶部有组件职责注释
- [ ] 所有 `.unwrap()` / `unsafe` / `#[allow(...)]` 都有代码旁注释

### AICHANGELOG
- [ ] 非平凡改动已记录
- [ ] 新条目置顶，无 `---` 分隔线
- [ ] 未使用「保持历史行为」等措辞

### 纪律
- [ ] 单次迭代只解决一个问题，未顺手重构无关代码
- [ ] 修改前先完整 Read 目标文件再 Edit
