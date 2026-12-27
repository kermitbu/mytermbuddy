<p align="center">
  <img src="icons/icon.png" width="96" height="96" alt="MyTermBuddy" />
</p>

<h1 align="center">MyTermBuddy</h1>

<p align="center">基于 Tauri 2 + Rust + Vue 3 的桌面终端工作台</p>

<p align="center">
本地 Shell · SSH · SFTP · 分屏 · 命令群发 · 资源监控 · 主题化界面
</p>

| 项目 | 说明 |
| --- | --- |
| 当前版本 | 1.0.0 |
| 应用标识 | `com.mytermbuddy.terminal` |
| 核心栈 | Tauri 2.12 · Rust 2021 · Vue 3.5 · TypeScript · Pinia · Vite 7 |
| 终端内核 | alacritty_terminal 0.24（VT 解析）· portable-pty 0.8（本地 PTY）· russh 0.62（SSH） |
| 主要平台 | Windows 10/11、Linux；macOS 可构建 |
| 数据存储 | 完全本地：`~/.mytermbuddy/`（配置、SQLite、加密凭据） |

---

## 简介

MyTermBuddy 是一款面向开发者与运维人员的桌面终端工具。它把「本地 Shell、SSH 远程会话、文件传输、批量运维」收敛到同一个窗口，采用 VSCode 风格的三栏布局与命令中心，终端由 Rust 后端解析 VT 序列、Vue 前端以 Canvas 2D 绘制。

所有配置与数据保存在本机，密码、私钥、known_hosts 等敏感信息使用 ring AEAD 加密落盘，不经网络外发。

## 功能特性

### 终端

- 本地 Shell 自动探测：Windows PowerShell、PowerShell 7、CMD、Git Bash、WSL 各发行版；已安装项才会出现在列表中。
- Canvas 2D 渲染，默认 10000 行回滚；支持行号、时间戳、光标样式与闪烁、终端字号（`Ctrl+=` / `Ctrl+-` / `Ctrl+0`、`Ctrl+滚轮`）。
- 用户主动输入的命令以粗体显示，命令输出保持常规字重；滚动回看历史时更容易定位每次执行的命令。
- 多窗格分屏：标签拖到窗格边缘即分屏，支持左右 / 上下布局，分割条比例可拖动。
- 标签管理：重命名、复制、自定义标签色、跨窗格拖拽移动。
- 终端内容搜索：支持区分大小写、全词、正则，范围覆盖完整回滚缓冲区，命中项可跳转定位。
- 命令历史补全：可选幽灵提示（默认，行内补全最佳候选，`↑↓` 仍可循环切换）、列表提示（高亮当前候选，`Alt+1`…`Alt+9` 直接执行）或关闭，在设置页「终端 → 命令提示方式」切换。
- 复制自动去除尾随空白、关闭运行中会话二次确认等行为均可配置。

### SSH 与主机管理

- 认证方式二选一：**密码** 或 **密钥**（仅允许从密钥库选择，支持导入已有私钥）。
- 密钥库：生成 ed25519 或 RSA 4096 密钥对，私钥加密存储，永不跨 IPC 明文回传。
- 主机分组树：多级嵌套、拖拽移动 / 嵌套 / 排序；「本地环境」分组由本机 Shell 自动生成，禁止删除。
- 主机支持自定义图标与颜色、复制为新主机、右键快捷操作、分组删除时按需迁移或一并删除。
- 连接参数可配：端口、连接超时、SSH 保活间隔、X11 转发（Windows 下配合用户自行安装的 X Server，如 VcXsrv）。
- 断线的远程主机会在连接树中保留节点并以红点标识，便于快速重连。

### 文件管理

- 本地与 SFTP 双分支，界面与交互完全对称；文件面板自动跟随当前活动终端的目录。
- 常用操作：浏览、进入路径、上传、下载、新建目录 / 文件、重命名、删除。
- 文件列表展示修改时间与 Nerd Font 文件类型图标，长文件名横向滚动不换行。
- Windows 下可在应用内弹出与资源管理器一致的系统右键菜单，支持「用 MyTermBuddy 打开」目录（写入 HKCU，无需管理员权限）。

### 效率工具

- **命令群发**：勾选多台主机后在一个网格视图内并行执行同一命令，每块使用独立会话实时回显，互不干扰。
- **命令中心**（`Ctrl+Shift+P`）：统一搜索并执行命令、主机、会话与历史命令。
- **快速命令**：分组管理常用命令，支持录制快捷键直接发送，数据持久化在 SQLite。
- **命令历史**：完整时间线、按日期折叠、只展示最近 30 天、支持批量删除。
- **资源监控**：跟随活动终端——本地会话用 sysinfo 采集本机，SSH 会话通过独立 exec channel 采集远端 `/proc` 与 `df`，展示 CPU、内存、磁盘、负载与开机时长。
- **固定连接**：收藏会话与所在目录，应用重启后自动恢复。

### 界面与外观

- 内置 7 套主题：Catppuccin Latte（默认）、Catppuccin Mocha / Macchiato / Frappé、Dracula、LazyVim (Tokyo Night)、高对比度。
- 活动栏、左侧栏、右侧栏均可拖拽停靠，支持一键收起三栏（`Alt+F1`）。
- 状态栏中间轮换展示与当前活动会话匹配的快捷键提示（各条等频轮换），并自动过滤与应用快捷键冲突的键位。
- 随包分发 AdwaitaMono Nerd Font，目标机无需额外安装图标字体。
- 全局快捷键可在设置页修改；所有弹窗支持 `Esc` 关闭。

## 技术栈

| 层次 | 技术选型 |
| --- | --- |
| 应用框架 | Tauri 2.12（Rust 后端 + WebView 前端） |
| 终端内核 | alacritty_terminal（VT 解析）、portable-pty（本地 PTY）、russh / russh-sftp（SSH / SFTP） |
| 本地存储 | rusqlite（hosts、命令历史、快速命令）、YAML（应用配置）、ring AEAD（凭据加密） |
| 前端框架 | Vue 3.5 `<script setup>` + TypeScript + Pinia + Vite 7 |
| 终端渲染 | Canvas 2D + 自绘滚动条与选择区 |
| 原生能力 | 单实例、剪贴板、文件选择弹窗、系统右键菜单、外部浏览器打开链接 |

## 目录结构

```
mytermbuddy/
├── src/                        Rust 后端
│   ├── main.rs                 Tauri 入口与 command 注册
│   ├── config.rs               配置读写、数据目录与便携模式解析
│   ├── session/                会话管理（本地 PTY / SSH / 群发）
│   ├── terminal/               VT 引擎封装与键位编码
│   ├── hosts.rs                主机持久化
│   ├── secrets.rs              密码 / 私钥 / known_hosts 加密存储
│   ├── key_manager.rs          SSH 密钥生成与密钥库
│   ├── sftp.rs / local_fs.rs   远程与本地文件操作
│   ├── monitor.rs              远端资源采集
│   ├── history.rs              命令历史（SQLite）
│   ├── quick_commands.rs       快速命令（SQLite）
│   ├── pinned.rs               固定连接持久化
│   └── shell_integration.rs    Windows 资源管理器集成与系统右键菜单
├── frontend/                   Vue 前端
│   ├── src/components/         界面组件（终端、面板、对话框等）
│   ├── src/stores/             Pinia 状态（pane / session / config / …）
│   ├── src/lib/                快捷键、命令封装、滚动条等工具
│   ├── src/theme/              主题、图标与字体定义
│   └── src/assets/fonts/       随包分发的 Nerd Font 及许可文件
├── resources/blesh/            Git Bash 增强脚本（可选启用）
├── icons/                      应用图标
├── tauri.conf.json             Tauri 配置（窗口、构建、打包）
├── Cargo.toml                  Rust 依赖与 release 优化配置
└── package.json                Tauri CLI 入口
```

## 环境要求

| 依赖 | 版本 / 说明 |
| --- | --- |
| Rust | stable 工具链（MSVC toolchain） |
| Node.js | ≥ 20.19（推荐 22 LTS），随附 npm |
| Windows | Windows 10/11 + WebView2 运行时 + MSVC Build Tools |
| macOS | Xcode Command Line Tools（已编译，未验证运行） |
| Linux | WebKitGTK 4.1 与 GTK3 开发库 |

Linux 构建依赖（Debian / Ubuntu 系）：

```bash
sudo apt install libcairo2-dev pkg-config libglib2.0-dev libatk1.0-dev \
  libpango1.0-dev libgtk-3-dev libsoup-3.0-dev \
  libjavascriptcoregtk-4.1-dev libwebkit2gtk-4.1-dev
```

## 快速开始

Tauri 配置与 Rust 工程位于仓库根目录，前端工程位于 `frontend/`，Tauri CLI 需从根目录启动。

### 1. 安装依赖

```bash
# 根目录：安装 Tauri CLI
npm install

# 前端目录：安装 Vue / Vite 等依赖
npm --prefix ./frontend install
```

### 2. 开发运行

```bash
npm run tauri dev
```

该命令会依次编译 Rust 后端、启动 Vite 开发服务器（`http://localhost:52173`）并弹出应用窗口。前端改动热更新，Rust 改动自动重新编译。

仅调试前端界面（无原生能力）：

```bash
npm --prefix ./frontend run dev
```

> 不要在 `frontend/` 下直接执行 `cargo run` 或 `cargo tauri`：前者不会拉起开发服务器，后者需要另装 Rust 版 CLI。

### 3. 生产构建

```bash
npm run tauri build
```

产物位置：

```
target/release/mtb.exe                 自包含可执行程序
target/release/bundle/                    msi / nsis 安装包（Windows）
```

前端资源会被编入二进制，运行时不依赖 Node、Rust 或前端目录，目标机仅需 WebView2 运行时（Windows 10/11 通常已预装）。

### 4. 免安装（绿色）版

`target/release/mtb.exe` 本身就是免安装可执行文件。若在 exe 同级创建 `.config` 目录后再运行，应用进入便携模式：配置、数据库、固定列表与加密凭据全部写在 `.config` 内，整个目录可拷到 U 盘随身携带。

```
MyTermBuddy/
├── mtb.exe
└── .config/          # 首次运行后自动生成 config.yaml、mytermbuddy.db、secrets 等
```

普通安装版也可以在「设置 → 系统集成 → 数据目录」里指定自定义数据目录（重启后生效）；绿色版该选项固定为 exe 同级 `.config`，不允许修改。

如需静态链接 C 运行库（在 Bash 中执行）：

```bash
cargo clean
RUSTFLAGS="-C target-feature=+crt-static" npm run tauri build
```

### 5. 单项校验

```bash
# 前端类型检查 + 构建
npm --prefix ./frontend run build

# Rust 编译检查与静态分析
cargo check
cargo clippy -- -D warnings
```

## 配置与数据

默认数据目录为 `~/.mytermbuddy/`；若可执行程序同级存在 `config.yaml`，则进入便携模式，优先使用该目录（便于绿色分发）。

| 文件 / 目录 | 内容 |
| --- | --- |
| `config.yaml` | 应用设置（主题、字号、快捷键、终端行为、X11 配置等） |
| `mytermbuddy.db` | SQLite：主机、命令历史、快速命令、界面布局、固定连接快照、数据版本标记（`PRAGMA user_version`） |
| `secrets/` | 加密后的密码、私钥、known_hosts |
| `skills/` | 用户技能（Markdown）：AI 模式每次请求自动加载并注入提示词 |

首次启动会自动创建目录与默认配置。手写 `config.yaml` 越界数值会在加载时收敛到安全范围。

**自定义技能**：在数据目录（默认 `~/.mytermbuddy/`，便携模式为可执行程序所在目录）下建 `skills/`，放入 `<技能名>/SKILL.md` 或单文件 `<技能名>.md` 即可，无需重启：

```markdown
---
name: k8s 排障
description: 定位 Pod 异常时使用
---
1. 先 kubectl describe pod 看 Events
2. 再看 kubectl logs --previous
```

frontmatter 的 `description` 用于让 AI 判断何时套用，正文写具体步骤与约束；name 缺省时取目录名/文件名。
读取失败或目录不存在不影响 AI 对话；技能过多时按名称排序取前 20 个，单技能正文 4000 字符、总注入 12000 字符封顶。

## 常用快捷键

| 快捷键 | 功能 |
| --- | --- |
| `Ctrl+Shift+P` | 命令中心 |
| `Ctrl+Shift+T` / `Alt+N` | 新建会话（当前主机下新开；无活动主机时开本地终端） |
| `Ctrl+W` / `Alt+Q` | 关闭当前标签 |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 下一个 / 上一个主标签（标题栏按主机分组） |
| `Ctrl+Right` / `Ctrl+Left` | 下一个 / 上一个子标签（当前主机内的会话，分屏时也适用） |
| `Ctrl+Shift+F` / `Alt+F` | 搜索终端内容 |
| `Ctrl+Shift+C` / `Ctrl+Insert` | 复制选区 |
| `Ctrl+Shift+V` / `Shift+Insert` | 粘贴 |
| `Alt+,` | 打开设置 |
| `Ctrl+B` / `Ctrl+Shift+B` / `Ctrl+Alt+B` | 切换主侧栏 / 活动栏 / 辅助侧栏 |
| `Alt+F1` | 一键收起或恢复三栏 |
| `Alt+Shift+S/F/Q/D/C/H/M/E` | 切换会话 / 文件 / 搜索 / SSH 密钥 / 快速命令 / 命令历史 / 资源监控 / 文件穿梭 |

完整键位（含终端内导航与 Shell 自带快捷键）可在应用内「设置 → 快捷键」查看与修改。

## 平台说明与已知限制

- Windows 10/11 与 Linux 已实际验证；macOS 可完成编译，但尚未验证运行。
- X11 转发需要用户自行安装 X Server（如 VcXsrv），应用不内置、不代为安装。
- 资源管理器右键集成、应用内系统右键菜单仅支持 Windows。
- 应用为单实例运行：重复启动时会把目录参数转交给已运行实例并新开标签。
- SSH 相关功能使用 ring 作为加密后端，构建时无需 NASM。

## 参与开发

1. 从 `main` 切出功能分支，保持改动聚焦、单次提交只做一件事。
2. 提交前至少通过：`npm --prefix ./frontend run build`、`cargo check`、`cargo clippy -- -D warnings`。
3. 行为或交互有变化时，在提交信息中说明动机、影响范围与验证方式。
4. 使用 AI 编码助手参与开发时，先阅读仓库根目录 `AGENTS.md`；编码规范在 `.agents/skills/`，项目知识在 `.agents/knowledge/`。

## 致谢

MyTermBuddy 的实现建立在以下开源项目之上：

- [Tauri](https://tauri.app/)：跨平台桌面应用框架
- [Alacritty](https://github.com/alacritty/alacritty)：`alacritty_terminal` VT 解析与终端状态模型
- [portable-pty](https://github.com/wez/wezterm)：跨平台伪终端
- [russh](https://github.com/Eugeny/russh) / [russh-sftp](https://github.com/AspectUnk/russh-sftp)：SSH 与 SFTP 客户端
- [Vue.js](https://vuejs.org/) / [Pinia](https://pinia.vuejs.org/) / [Vite](https://vitejs.dev/)：前端框架与构建工具
- [ble.sh](https://github.com/akinomyoga/ble.sh)：Git Bash 增强脚本（`resources/blesh`）
- [Nerd Fonts](https://www.nerdfonts.com/) 与 AdwaitaMono Nerd Font：终端图标字体（SIL OFL 1.1，许可文件见 [frontend/src/assets/fonts](frontend/src/assets/fonts)）

## 许可证

本项目采用[木兰宽松许可证，第 2 版](http://license.coscl.org.cn/MulanPSL2)（MulanPSL-2.0），全文见 [LICENSE](LICENSE)。
