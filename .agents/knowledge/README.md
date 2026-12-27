# MyTermBuddy 知识库

本目录汇总 AI 编码助手完成任务所需的项目知识：模块边界、数据结构、IPC 契约、前端地图与开发流程。每篇文档对应一类问题，修改代码前先读对应篇目；文档与代码冲突时以代码为准，并回写本文档。

## 文档索引

| 文档 | 内容 | 适用场景 |
| --- | --- | --- |
| `architecture.md` | 技术栈、进程与线程模型、每个 pane 的终端数据流、Rust 模块职责表、前端分层 | 定位改动落点、理解跨模块调用关系 |
| `data-and-storage.md` | 数据目录解析优先级、数据文件清单、`config.yaml` 字段分组、SQLite 表归属、加密存储格式 | 改配置项、加持久化、排查数据目录问题 |
| `ipc-and-events.md` | Tauri command 注册方式与模块分组、event 清单与订阅方、新增 IPC 的检查清单 | 新增或修改 command / event |
| `frontend-map.md` | 布局模型、Pinia store 职责、组件清单、`lib/` 工具、i18n 分片、主题、快捷键机制 | 找前端文件、加界面文案、改交互 |
| `development-workflow.md` | 环境要求、常用命令、验证门槛、提交与变更记录、发版入口、已知工程陷阱 | 运行、验证、提交、发版 |
| `defects.md` | 已登记缺陷的现象、复现、根因与修复方向；修复后直接在原条目上标注状态与验证结果 | 修复已知缺陷、登记新缺陷 |

## 与其他文档的关系

| 文档 | 定位 |
| --- | --- |
| `AGENTS.md` | AI 入口：任务路由与硬约束摘要 |
| `.agents/skills/feature-delivery/` | 需求到交付流程（需求卡 → 设计 → 编码测试 → 收口） |
| `.agents/skills/mytermbuddy-coding-standard/` | 编码规范全文（Rust、Vue/TS） |
| `docs/KEYMAP.md` | 快捷键权威清单 |
| `AICHANGELOG.md` | 历史变更记录与决策背景 |
| `README.md` | 面向用户的功能、构建与配置说明 |
