# MyTerm

VSCode 级终端 IDE（Tauri 2 + Rust + Vue 3）。

> 本文件为精简版，仅说明如何构建与运行。完整 README（功能、架构、各 Phase 说明）将在全部功能完成后统一生成。

## 环境要求

- Rust 工具链（stable）
- Node.js ≥ 18 与 npm
- 当前主要验证平台：Windows（Tauri 2 同时支持 macOS / Linux）

## 安装依赖

Tauri 配置（`tauri.conf.json`）与 Rust 工程在**项目根目录**，Tauri CLI 需从根目录启动。CLI 装在这里；前端依赖装在 `frontend/`：

```bash
# 根目录：安装 Tauri CLI
npm install
# 前端目录：安装 Vue / Vite 等
cd frontend
npm install
```

> 不要从 `frontend` 直接调裸 `cargo run` / `cargo tauri`：`cargo tauri` 需另装 Rust 版 CLI；裸 `cargo run` 不会拉起前端开发服务器，窗口里也读不到前端资源。

## 开发运行

一条命令完成「编译 Rust 后端 + 启动 Vite 开发服务器 + 弹出 Tauri 窗口」。在**项目根目录**执行：

```bash
npm run tauri dev
```

（在 `frontend/` 下执行 `npm run tauri dev` 也行，脚本会委托到根目录的 CLI。）

前端改动经 Vite HMR 热更新，Rust 改动触发 cargo 重新编译。首次会按 `tauri.conf.json` 的 `beforeDevCommand`（`npm --prefix ./frontend run dev`）拉起 Vite。

仅启动前端预览（不含原生窗口，窗口控制等能力不可用）：

```bash
cd frontend
npm run dev
```

## 生产构建（产出可用 exe）

在项目根目录执行：

```bash
npm run tauri build

# static build
cargo clean
RUSTFLAGS="-C target-feature=+crt-static" npm run tauri build --release
```

该命令先执行 `beforeBuildCommand`（构建前端到 `./frontend/dist`），再把前端资源编入二进制并编译 Rust，最终产物是**自包含的可执行程序**：

```
target/release/myterm.exe
```

直接双击即可运行，无需 Node / Rust / 前端文件，目标机只需 WebView2 运行时（Win10/11 一般已预装）。`bundle.active` 当前为 `false`，故不生成 `.msi` 安装包；需要安装包时把它改为 `true` 并装好 WiX / NSIS 即可。

## 仅校验前端

```bash
cd frontend
npm run build
```

该命令执行 `vue-tsc` 类型检查与 `vite build`，不产出原生程序。


## 依赖：
```
libcairo2-dev pkg-config libglib2.0-dev libatk1.0-dev libpango1.0-dev libgtk-3-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev libwebkit2gtk-4.1-dev
```

ble
starship
eza
bat 代替cat
delta   => git diff
zdiff3


