# 架构

## 技术栈

| 层次 | 选型 |
| --- | --- |
| 应用框架 | Tauri 2.12（Rust 后端 + WebView 前端） |
| 终端内核 | `alacritty_terminal` 0.24（VT 解析与 grid）、`portable-pty` 0.8（本地 PTY）、`russh` 0.62 + `russh-sftp`（SSH / SFTP，加密后端 `ring`） |
| 本地存储 | `rusqlite`（多表共用 `mytermbuddy.db`）、`serde_yaml`（`config.yaml`）、`ring` AEAD（机密加密） |
| 前端 | Vue 3.5 `<script setup>` + TypeScript 5.7 + Pinia 4 + Vite 7 |
| 终端渲染 | Canvas 2D（`TerminalCanvas.vue`），自绘滚动条与选区（流式拖拽 + `Alt+左键拖拽` 矩形列选择） |
| 原生能力 | 单实例、剪贴板、文件选择弹窗、系统右键菜单、外部浏览器打开链接 |

## 进程与线程模型

- 进程：单个 Tauri 桌面进程，无边框主窗口（`tauri.conf.json`，标识 `com.mytermbuddy.terminal`，开发地址 `http://localhost:52173`）。
- 异步运行时：`main` 创建一个多线程 tokio `Runtime`，以 `Arc<Runtime>` 注入 Tauri State；后台任务通过 `spawn` / `spawn_blocking` 提交。
- 每个终端 pane 对应一个后端会话（`session_id`），持有：
  - 一套会话传输：本地 `portable-pty` 或远端 `russh` 连接；
  - 一个 `TermState`（封装 `alacritty_terminal::Term`、回滚 10000 行、脏标记、PTY 应答队列），只在所属会话的后台 task 内操作；
  - 一对通道（见 `src/channel.rs`）：后端输出 → Term 使用丢旧队列（终端输出取最新），前端输入 → PTY stdin 使用 `tokio::sync::mpsc`（容量 256，丢新，保证输入有序）；另有一条容量 1 的中断优先通道 `interrupt_tx`（仅 `0x03`，后台 `biased` select 优先写出，避免 Ctrl+C 被普通输入挤出，DEF-63）；
  - 一个 16ms tick 的 `term_task`（`FLUSH_INTERVAL_MS = 16`），在 tick 内排空输出队列、解析字节、合并 resize 请求、生成快照，有脏标记时 `emit("session-output", snapshot)`。

## 终端数据流

| 方向 | 链路 |
| --- | --- |
| 输出 | PTY / SSH 数据 → 丢旧队列 → 16ms tick 内 `feed_bytes` 解析进 Term → 有脏行时生成游程编码快照 → Tauri event `session-output` → `TerminalCanvas.vue` 监听写入本地缓冲 → rAF 内 Canvas 2D 绘制 |
| 输入 | `TerminalCanvas.vue` 捕获键盘（含输入法组合）→ `invoke` 写入会话（`write_session` / `handle_input`）→ 纯函数 `terminal/keys.rs` 把按键映射成终端字节 → 输入通道（`0x03` 走中断优先通道） → PTY stdin / SSH channel |
| SSH 启动目录 | `create_ssh_session` 按 `host_id` 从 `hosts.default_path` 读取默认进入路径 → shell 就绪后发一条安全转义的 `cd`（显式 `cwd` 优先，失败在终端提示且不中断连接）；「同主机新会话继承上次目录」由前端传入 `cwd`（见下条） |
| 新会话起始目录 | 优先级：显式 `cwd`（文件面板「在新标签打开」/ 资源管理器右键）> 当前标签 live cwd（「+」/ 双击标签栏空白 / 双击 tab，受设置项 `newTabInheritCwd` 控制）> 同主机上次目录（`termRegistry` 运行期 `hostCwd`）> 主机 `default_path`（仅 SSH）> shell / 登录默认目录；live cwd 口径：unix 本地 shell 直接读 `/proc/<pid>/cwd`（`session_cwd`），Windows 仅 cmd/PowerShell 类可信、Git Bash/WSL 用前端 cd 跟踪值；`create_session` 对本地 `cwd` 做 `is_dir` 校验，无效即回退默认目录 |
| 文件面板跟随目录 | 终端提交 cd → `TerminalCanvas` 按基准把目标折算成绝对目录，**先校验存在**（本地 `local_path_exists`、SSH `sftp_path_exists`，wsl 跳过）再写 `termRegistry.sessionCwd` → 派发 `SESSION_CWD_EVENT`（detail 是已校验的绝对目录，同时登记 `pendingCwdTarget` 供面板关闭期间补跳）→ `SftpPanel` 列目录成功才切换；面板打开时记住的目录不可访问则回退会话起始目录；「重新定位」按「进程 cwd（本机 shell）→ pending → 跟踪值 → 当前目录」逐级尝试，成功必重新列目录。Git Bash `/c/x`→`C:/x` 与 WSL `/mnt/x` 丢弃是 Windows 专属规则，Linux/macOS 的同名路径按真实目录处理 |
| 尺寸 | 前端 `resize_session` → 会话内合并为最终尺寸，在 tick 内先解析已缓冲字节再下发 resize，避免旧尺寸输出按新尺寸解析 |
| 渲染桥接 | Rust 返回游程快照（连续同色/同属性 cell 合并），前端 Canvas 按行分块绘制并做离屏滚动；Rust 不接触 DOM，前端不持有 Term |
| 命令输出折叠 | 纯前端虚拟视图：折叠只改屏幕可见行，不改后端缓冲。折叠态后端保持 `display_offset=0`，前端按命令组把隐藏区间替换成一行树形收拢提示（整屏内容左留 2 格标记区：命令行「－/＋」方框按钮、命令块输出行 `│` 竖线、收拢行 `└ 已折叠 N 行`）并按虚拟行号滚动；视口外历史行经 `term_fetch_lines` 按 1-based 绝对行号批量取回并缓存。清屏 / alt-screen / resize / 断线 / 换绑 / ring 行号复用自动取消折叠 |

性能红线（规范原文见 `.agents/skills/mytermbuddy-coding-standard/references/rust-standard.md` 与 `frontend-standard.md`）：

- 热路径（输出攒包、grid 遍历、16ms flush）零 clone；缓冲区预分配容量。
- IPC 按 16ms 或 ≥4KB 批量推送，禁止逐字符 invoke；键盘输入单次 invoke。
- 禁止自研 ANSI 解析，禁止 `xterm.js`；禁止在 Rust 模块中操作 DOM 或在前端持有 Term。

## Rust 模块职责（`src/`）

| 文件 | 职责 |
| --- | --- |
| `main.rs` | 入口：模块声明、插件注册（单实例 / 剪贴板 / 对话框 / opener）、State 注入、`setup`（配置加载、数据版本校验、数据库打开、种子 shell、启动更新检查）、`invoke_handler` 命令注册 |
| `channel.rs` | 每个 pane 的通道对实现，容量硬上限 256（`CHANNEL_CAP`）：后端→Term 丢旧、前端→后端丢新 |
| `terminal/mod.rs` | `TermState`：`alacritty_terminal::Term` 封装、字节喂入、resize、PTY 应答（DSR 等）、grid 游程快照（`snapshot` 与 `fetch_lines` 共用 `row_runs`）、按绝对行号取行、缓冲区搜索、脏标记 |
| `terminal/keys.rs` | 按键事件到终端字节序列的纯函数映射，不做 I/O |
| `password_prompt.rs` | 密码提示识别：内置正则（sudo / su / ssh / git / 中英文密码）与用户自定义规则编译为 `PromptMatcher`，供会话 tick 比对光标行；`PasswordPrompt` 事件载荷；非法自定义规则忽略并告警 |
| `session/mod.rs` | `SessionManager` + `SessionRegistry`：主机/会话列表状态、会话归属与群发、会话类 Tauri command、`session-list` 推送 |
| `session/local.rs` | 本地 PTY 会话：shell 探测（PowerShell / pwsh / CMD / Git Bash / WSL）、启动、16ms `term_task`、编码转换、shell 增强脚本注入、密码提示检测（`password-prompt`，与 SSH 侧同策略） |
| `session/ssh.rs` | SSH 会话（russh）：密码/密钥认证、known_hosts、保活、X11 转发、`root-alert` / `password-prompt` 与 `ssh-connect-error` 推送 |
| `sftp.rs` | 远端文件操作、远程编辑监视与自动同步（`conflict` / `synced` / `error` 事件） |
| `completion/mod.rs` | 场景感知补全引擎入口：`CompletionRequest` / `CompletionResponse` / `CompletionUpdate` 类型、`Completer` trait 与命令→Completer 注册表、`CompletionState`（frecency + 远程状态 + 注册表）、`completion_complete` / `completion_record_usage` / `completion_prefetch` 命令、frecency 历史兜底 |
| `completion/matcher.rs` | 补全纯函数层：按光标拆 token、路径拆解（`~` / 相对 / 盘符 / UNC）、隐藏过滤（`include_hidden`：末段以 `.` 开头时纳入隐藏条目）、前缀/子串/子序列/Levenshtein 打分、frecency 加权、公共前缀 |
| `completion/local.rs` | 本地目录/文件补全器：复用 `local_fs` 的 shell 路径翻译与目录列举，目录 I/O 放 `spawn_blocking`；cd 只补目录，其它命令的路径参数补文件+目录 |
| `completion/remote.rs` | 远程目录/文件补全器：复用 `SessionRegistry` 的 russh Handle，按会话懒建并复用常驻 SFTP 会话（`Arc<tokio::sync::Mutex<SftpSession>>`）；目录缓存按 `host_id:path` 用 `lru` 做 LRU + 30s TTL；缓存命中秒回 + 后台回源，未命中最多等 300ms 后 frecency 兜底，回源结果经 `completion-updated` 首屏 + 分片流式推送；cd 成功后后台预取新目录一级子项 |
| `completion/frecency.rs` | 补全 frecency 持久化（SQLite `completion_frecency` 表，`(scope, kind, path)` 主键，`local` / `remote:<host_id>` 隔离），读取时按次数 × 时间衰减分档算分 |
| `local_fs.rs` | 本机文件系统命令：列目录、读写、新建目录、改名、删除、打开、路径存在性、`local_drives`（Windows 盘符枚举），单文件传输上限 25MB |
| `config.rs` | `AppConfig` / `ShortcutConfig` / `AiConfig` 的 YAML 读写与数值收敛、数据目录解析（便携/自定义/默认）、数据版本升级与备份、旧库改名、`ConfigState` |
| `db.rs` | 全应用共享的 SQLite 连接（`Mutex<Connection>`，`busy_timeout` 5s），磁盘不可用时降级内存库 |
| `secrets.rs` | AES-256-GCM 加密 KV 存储（`<data_dir>/secrets/secrets.bin` + `master.key`），命名空间隔离（`credentials` / `keys` / `known_hosts` / `ai` 等），旧标识目录迁移 |
| `key_manager.rs` | SSH 密钥生成（ed25519、RSA 4096）、导入、删除、公钥推送 `authorized_keys` |
| `hosts.rs` | 主机持久化（SQLite `hosts` 表，含旧库补列迁移） |
| `history.rs` | 命令历史持久化（SQLite `command_history` 表） |
| `quick_commands.rs` | 快速命令分组与条目持久化（SQLite `quick_command_groups` / `quick_commands` / `quick_command_meta`） |
| `layout.rs` | 界面布局快照持久化（SQLite `ui_layout` 单行） |
| `pinned.rs` | 固定连接快照持久化（SQLite `pinned_connections` 单行） |
| `monitor.rs` | 资源监控：远端 SSH 采集与本地快照 |
| `dir_compare.rs` | 文件穿梭（双栏同步与穿梭）：边展开边传输（生产者遍历选中目录、有界队列 4096 条背压、无条目总数上限；隐藏项始终复制、软链按目标端建链能力保留或实体化）、批量/单文件流式传输（批量有界并行 4 路、冲突决策串行化）、进度与冲突事件、取消 |
| `sftp_endpoint.rs` | 按需建立无 PTY 的 SSH 连接供文件穿梭等 SFTP 操作复用（`ep_` 前缀临时会话，用完回收） |
| `ai.rs` | AI 模式：OpenAI 兼容 `/chat/completions` 流式对话、命令提示（`ai-stream` 事件，60ms 冲刷） |
| `skills.rs` | 用户技能加载：读取 `<data_dir>/skills/`，把技能描述与正文注入 AI 系统提示词 |
| `git_ai.rs` | 根据 `git commit` 暂存差异生成提交信息 |
| `feedback.rs` | 反馈：界面截图、本地反馈记录（`feedback_records` 表）、提交到 AtomGit |
| `update.rs` | 更新检查：读取 AtomGit Release 信息，启动后延迟检查并推送 `update-available` |
| `shell_integration.rs` | Windows 资源管理器右键集成（HKCU 两个 `Directory\shell\MyTermBuddy` 键）、系统原生右键菜单、启动目录参数解析；卸载态清理由 `installer/nsis-hooks.nsh` 的 NSIS 卸载钩子负责 |
| `webview2_check.rs` | 启动前检查 Microsoft Edge WebView2 运行时，缺失时提示并退出 |
| `clipboard.rs` | 系统剪贴板读写封装 |
| `cursor_trace.rs` | 诊断黑匣子：内存环形缓冲（`enableDiagnostics` 开关控制），导出时写 `cursor-trace.log` |

## 前端分层（`frontend/src/`）

| 路径 | 职责 |
| --- | --- |
| `App.vue` | 外壳装配：三栏布局、全局快捷键、全局弹窗与事件监听；业务逻辑放 store / lib |
| `components/` | 界面组件（终端 Canvas、面板、对话框、设置页等），清单见 `frontend-map.md` |
| `stores/` | Pinia 状态（`paneStore`、`sessionStore`、`configStore`、`panelStore` 等） |
| `lib/` | 快捷键、命令集合、i18n、状态栏提示、滚动条、诊断采集等工具 |
| `theme/` | 主题预设（CSS 语义变量 + 终端 16 色板）、启动主题、Nerd Font 图标映射与字体样式 |
| `assets/fonts/` | 随包分发的 Nerd Font 与许可文件 |

## 架构边界

- 所有会话后端统一走 `Session` 抽象；后端模块各自独立文件，模块之间不直接调用内部实现。
- 会话状态以 Rust `SessionManager` 为准，前端 `sessionStore` 只消费 `session-list` 等事件与 command 返回值。
- 布局状态（面板 dock 侧、显隐、宽度、主区 pane 树）由前端管理，`panelStore` 防抖后通过 `set_ui_layout` 写入 SQLite，启动时读回。
- 配置读取统一走 `ConfigState`，模块不各自解析 `config.yaml`。
