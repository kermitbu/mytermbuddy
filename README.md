# MyTerm

VSCode 级终端 IDE（Tauri 2 + Rust + Vue 3）。

> 本文件为精简版，仅说明如何构建与运行。完整 README（功能、架构、各 Phase 说明）将在全部功能完成后统一生成。

## 环境要求

- Rust 工具链（stable）
- Node.js ≥ 18 与 npm
- 当前主要验证平台：Windows（Tauri 2 同时支持 macOS / Linux）

## 安装依赖

```bash
cd frontend
npm install
```

## 开发运行

一条命令同时启动前端（Vite）与原生层（cargo）：

```bash
cd frontend
npm run dev:all
```

会弹出 Tauri 窗口；前端改动经 Vite HMR 热更新，Rust 改动触发 cargo 重新编译。

仅启动前端预览（不含原生窗口，窗口控制等能力不可用）：

```bash
cd frontend
npm run dev
```

## 生产构建

```bash
cd frontend
npm run build       # 构建前端到 frontend/dist（含 vue-tsc 类型检查）
cd ..
cargo tauri build   # 打包原生应用
```

也可分步执行：

```bash
cd frontend && npm run build
cargo build --release
```

## 仅校验前端

```bash
cd frontend
npm run build
```

该命令执行 `vue-tsc` 类型检查与 `vite build`，不产出原生安装包。
