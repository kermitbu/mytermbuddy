# MyTermBuddy AI 协作入口

MyTermBuddy 是基于 Tauri 2 + Rust + Vue 3 的桌面终端工作台（本地 Shell、SSH、SFTP、分屏、命令群发、资源监控、文件穿梭）。本文件是 AI 编码助手的统一入口：按任务路由到对应规范与知识文档，并列出不可违反的硬约束。细则以被引用的文档为准。

## 任务路由

| 任务 | 先读 |
| --- | --- |
| 用户提出新需求、新功能想法、含糊的改进诉求 | `.agents/skills/feature-delivery/SKILL.md` |
| 写或改 Rust 后端（`src/**/*.rs`、`Cargo.toml`） | `.agents/skills/mytermbuddy-coding-standard/references/rust-standard.md` |
| 写或改前端（`frontend/src/**`、`frontend/package.json`） | `.agents/skills/mytermbuddy-coding-standard/references/frontend-standard.md` |
| 了解模块划分、线程模型、终端数据流 | `.agents/knowledge/architecture.md` |
| 查数据目录、`config.yaml` 字段、SQLite 表、加密存储 | `.agents/knowledge/data-and-storage.md` |
| 新增或修改 Tauri command / event | `.agents/knowledge/ipc-and-events.md` |
| 定位前端 store、组件、i18n、主题、快捷键 | `.agents/knowledge/frontend-map.md` |
| 运行、验证、提交、发版、避坑 | `.agents/knowledge/development-workflow.md` |
| 新增或修改快捷键前核对键位 | `docs/KEYMAP.md` |
| 执行发版 | `.agents/skills/release-workflow/SKILL.md` |
| 修复已登记缺陷、登记/排查新缺陷 | `.agents/knowledge/defects.md` |
| 查历史决策与改动原因 | `AICHANGELOG.md` |

## 交付门槛

| 范围 | 命令 | 门槛 |
| --- | --- | --- |
| Rust | `cargo check`、`cargo clippy --all-targets --all-features -- -D warnings` | 每次改动后零 error、零 warning；禁止 `-A` / `#[allow]` 豁免现存告警（规范列明例外除外且须注释原因），基线告警也须修复；本次改动文件已格式化 |
| 前端 | `npm --prefix ./frontend run build` | `vue-tsc` 零 error |

无法自动验证的实机行为（终端渲染、快捷键、原生窗口 / 拖拽）在 `AICHANGELOG.md` 的「验证」项注明需用户实机确认，并列出检查点。

## 硬约束

1. **需求先行**：新功能、行为变更、交互重做先走 `feature-delivery`，产出需求卡（目标、用户可见行为、非目标、可判定的验收标准）并取得用户确认后再动手；Bug 修复与纯文档微调不适用。
2. **一次只做一件事**：不顺手重构、不擅自加依赖、不扩散修改无关代码。
3. **先读后改**：完整阅读目标文件后再改；改前给出本次修改清单（文件、改什么、为什么）。
4. **性能红线**：终端热路径（输出攒包、grid 遍历、16ms flush）零 clone；IPC 按 16ms 或 ≥4KB 批量推送；每个 pane 的 Term 只在所属后台 task 内操作。完整条款见 `mytermbuddy-coding-standard`。
5. **快捷键**：新增、修改、删除快捷键前核对 `docs/KEYMAP.md` 与 shell 默认键位；有冲突先与用户确认。改完同步 `docs/KEYMAP.md`。
6. **AICHANGELOG**：非平凡改动（新增功能、改行为、调结构、改依赖、修 Bug）在仓库根 `AICHANGELOG.md` 顶部插入一条，含背景/动机、关键改动点、约束与权衡、验证；新条目置顶，条目间空一行，无分隔线。该文件只保留最近 30 条，超出部分按月份归档到 `docs/changelog/YYYY-MM.md` 并更新主文件末尾的「归档索引」；查历史只读主文件顶部，或按索引只读对应月份文件，禁止整文件读取。
7. **知识同步**：设计阶段列出预计影响的 `.agents/knowledge/` 篇目，交付前逐条核对；行为或结构变了而知识库未同步，视为未交付完成。
8. **注释**：中文，解释意图与「为什么」；公共 API 写参数、返回、边界；禁止「保持历史行为」类措辞。
9. **依赖**：新增依赖先说明必要性并取得用户确认；禁止 `*` 版本号。
10. **缺陷标注**：修复 `.agents/knowledge/defects.md` 已登记缺陷时，直接在原条目上标注（状态、根因确认、修复落点、验证结果），条目保留不删除、不另开文档；登记新缺陷按该文件模板追加并更新索引。

## 目录导航

| 路径 | 内容 |
| --- | --- |
| `AGENTS.md` | 本文件，AI 统一入口 |
| `.agents/skills/` | AI 技能唯一源头（`feature-delivery`、`mytermbuddy-coding-standard`、`release-workflow`） |
| `.agents/knowledge/` | 项目知识库（架构、数据、IPC、前端地图、开发流程、缺陷登记） |
| `.agents/README.md` | `.agent` 目录说明与各 IDE 技能链接创建方法 |
| `docs/KEYMAP.md` | 快捷键权威文档 |
| `AICHANGELOG.md` | AI 变更记录（最近 30 条；更早的按月归档在 `docs/changelog/`） |
| `README.md` | 面向用户的项目说明、构建与数据目录 |
| `src/` | Rust 后端（Tauri 入口、会话、终端、存储、功能模块） |
| `frontend/` | Vue 3 + TypeScript 前端（组件、Pinia store、i18n、主题） |
| `tools/` | 辅助工具（含 `atomgit-mcp`） |
| `capabilities/`、`resources/`、`icons/`、`gen/` | Tauri 权限、内置资源、图标、生成文件 |

`.agents/skills/` 是 Agent Skills 的跨工具标准位置：ZCode、Codex 等原生扫描该目录；`.claude/`、`.trae/`、`.cursor/` 通过本地 junction 指向它，均已被 `.gitignore` 忽略，不随 git 同步（克隆后按 `.agents/README.md` 重建）。
