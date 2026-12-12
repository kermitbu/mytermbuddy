# {{PRODUCT}} {{VERSION_TAG}} 发布说明

{{INTRO}}

| 项目 | 说明 |
| --- | --- |
| 版本 | {{VERSION}} |
| 发布日期 | {{DATE}} |
| 应用标识 | `{{IDENTIFIER}}` |
| 核心栈 | {{STACK}} |
| 主要平台 | {{PLATFORMS}} |

## 本次更新

{{CHANGES}}

## 版本号说明

{{VERSION_NOTES}}

## 终端体验

- 本地 Shell 自动探测：Windows PowerShell、PowerShell 7、CMD、Git Bash、WSL 各发行版；仅列出已安装项
- Canvas 2D 渲染，默认 10000 行回滚；支持行号、时间戳、光标样式与闪烁、字号快捷键（`Ctrl+=` / `Ctrl+-` / `Ctrl+0`、`Ctrl+滚轮`）
- 多窗格分屏：标签拖到窗格边缘即分屏，支持左右 / 上下布局，分割条比例可拖动
- 标签管理：重命名、复制、自定义标签色、跨窗格拖拽移动
- 内容搜索：区分大小写、全词、正则，范围覆盖完整回滚缓冲区，命中项可跳转定位
- 命令历史补全：列表 / 幽灵文本 / 关闭三种模式，`Alt+1`…`Alt+9` 可直接执行对应候选
- 复制自动去除尾随空白、关闭运行中会话二次确认等行为均可配置

## SSH 与主机管理

- 认证方式二选一：密码或密钥（仅允许从密钥库选择，支持导入已有私钥）
- 密钥库：生成 ed25519 或 RSA 4096 密钥对，私钥加密存储，永不跨 IPC 明文回传
- 主机分组树：多级嵌套、拖拽移动 / 嵌套 / 排序；「本地环境」分组由本机 Shell 自动生成，禁止删除
- 主机支持自定义图标与颜色、复制为新主机、右键快捷操作、分组删除时按需迁移或一并删除
- 连接参数可配：端口、连接超时、SSH 保活间隔、X11 转发（Windows 下配合用户自行安装的 X Server，如 VcXsrv）
- 断线的远程主机会在连接树中保留节点并以红点标识，便于快速重连

## 文件管理

- 本地与 SFTP 双分支，界面与交互完全对称；文件面板自动跟随当前活动终端的目录
- 常用操作：浏览、进入路径、上传、下载、新建目录 / 文件、重命名、删除
- 文件列表展示修改时间与 Nerd Font 文件类型图标，长文件名横向滚动不换行
- Windows 下可在应用内弹出与资源管理器一致的系统右键菜单，支持「用 MyTerm 打开」目录（写入 HKCU，无需管理员权限）

## 效率工具

- 命令群发：勾选多台主机后在一个网格视图内并行执行同一命令，每块使用独立会话实时回显，互不干扰
- 命令中心（`Ctrl+Shift+P`）：统一搜索并执行命令、主机、会话与历史命令
- 快速命令：分组管理常用命令，支持录制快捷键直接发送，数据持久化在 SQLite
- 命令历史：完整时间线、按日期折叠、只展示最近 30 天、支持批量删除
- 资源监控：跟随活动终端，本地会话采集本机、SSH 会话通过独立 exec channel 采集远端 `/proc` 与 `df`，展示 CPU、内存、磁盘、负载与开机时长
- 钉住连接：收藏会话与所在目录，应用重启后自动恢复

## 界面与外观

- 内置 7 套主题：Catppuccin Latte（默认）、Catppuccin Mocha / Macchiato / Frappé、Dracula、LazyVim (Tokyo Night)、高对比度
- 活动栏、左侧栏、右侧栏均可拖拽停靠，支持一键收起三栏（`Alt+F1`）
- 标题栏命令中心轮换展示当前 Shell 的快捷键提示，并自动过滤与应用快捷键冲突的键位
- 随包分发 AdwaitaMono Nerd Font，目标机无需额外安装图标字体
- 全局快捷键可在设置页修改；所有弹窗支持 `Esc` 关闭

## 技术栈

| 层次 | 技术选型 |
| --- | --- |
| 应用框架 | Tauri 2.12（Rust 后端 + WebView 前端） |
| 终端内核 | alacritty_terminal（VT 解析）、portable-pty（本地 PTY）、russh / russh-sftp（SSH / SFTP） |
| 本地存储 | rusqlite（hosts、命令历史、快速命令）、YAML（应用配置）、ring AEAD（凭据加密） |
| 前端框架 | Vue 3.5 `<script setup>` + TypeScript + Pinia + Vite 7 |
| 终端渲染 | Canvas 2D + 自绘滚动条与选择区 |
| 原生能力 | 单实例、剪贴板、文件选择弹窗、系统右键菜单、外部浏览器打开链接 |

## 平台与支持

- Windows 10/11 为主要验证平台；macOS 与 Linux 可完成构建，但尚未做完整功能回归
- X11 转发需要用户自行安装 X Server（如 VcXsrv），应用不内置、不代为安装
- 资源管理器右键集成、应用内系统右键菜单仅支持 Windows
- 应用为单实例运行：重复启动时会把目录参数转交给已运行实例并新开标签
- SSH 相关功能使用 ring 作为加密后端，构建时无需 NASM

## 获取与构建

```bash
npm install
npm --prefix ./frontend install
npm run tauri build
```

产物位置：

```text
target/release/myterm.exe              自包含可执行程序
target/release/bundle/                 msi / nsis 安装包（Windows）
```

前端资源会被编入二进制，运行时不依赖 Node、Rust 或前端目录，目标机仅需 WebView2 运行时（Windows 10/11 通常已预装）。
