# 开发流程

## 环境要求

| 依赖 | 版本 / 说明 |
| --- | --- |
| Rust | stable 工具链（Windows 使用 MSVC toolchain） |
| Node.js | ≥ 20.19（推荐 22 LTS），随附 npm |
| Windows | Windows 10/11 + Microsoft Edge WebView2 运行时 + MSVC Build Tools |
| Linux | WebKitGTK 4.1 与 GTK3 开发库（安装命令见 `README.md`） |
| macOS | Xcode Command Line Tools（可构建，未验证运行） |

首次安装依赖：

```bash
npm install
npm --prefix ./frontend install
```

## 常用命令

| 操作 | 命令 | 说明 |
| --- | --- | --- |
| 开发运行 | `npm run tauri dev` | 编译 Rust、启动 Vite（`http://localhost:52173`）并打开窗口 |
| 只调前端界面 | `npm --prefix ./frontend run dev` | 无原生能力 |
| 前端类型检查与构建 | `npm --prefix ./frontend run build` | 先 `vue-tsc` 再 `vite build`，交付前必跑 |
| Rust 编译检查 | `cargo check` | 交付前必跑 |
| Rust 静态分析 | `cargo clippy --all-targets --all-features -- -D warnings` | 零 warning |
| 前端打包 | `npm run tauri build` | 产物在 `target/release/`，安装包在 `target/release/bundle/`；Windows NSIS 安装包经 `tauri.conf.json` 的 `bundle.windows.nsis.installerHooks` 引入 `installer/nsis-hooks.nsh`，卸载时删除资源管理器右键集成注册项 |
| 单元测试 | `cargo test` | Rust 侧含 `#[cfg(test)]` 单测；前端无单测、无 lint 脚本 |

不要在 `frontend/` 目录执行 `cargo run` 或 `cargo tauri`：前者不启动开发服务器，后者需要额外安装 Rust 版 CLI。Tauri CLI 从仓库根目录启动。

## 验证与交付

1. 新功能、行为变更、交互重做先走 `.agents/skills/feature-delivery/SKILL.md`：碰撞出需求卡与可判定的验收标准，确认一次后连续完成设计、编码、测试；Bug 修复与纯文档微调直接做。
2. 改动前完整阅读目标文件，先输出修改清单（文件、改什么、为什么）。
3. 实现后执行上表对应验证命令，并逐条核对规范文档末尾的自检清单：
   - Rust：`.agents/skills/mytermbuddy-coding-standard/references/rust-standard.md` 第 20 节。
   - 前端：`.agents/skills/mytermbuddy-coding-standard/references/frontend-standard.md` 第 12 节。
4. 收口时核对设计阶段列出的 knowledge 影响清单，逐条确认已更新或确认无影响。
5. 非平凡改动在 `AICHANGELOG.md` 顶部插入记录，四段结构：背景/动机、关键改动点、约束与权衡、验证。
6. 纯文档改动用全文扫描核对引用路径与措辞，无需运行构建命令。
7. 提交信息使用简洁中文标题，必要时用正文补充动机与约束；不在未确认的情况下改写历史或强推。

## 文档同步清单

| 改动内容 | 必须同步的文档 |
| --- | --- |
| 快捷键（可配置或硬编） | `docs/KEYMAP.md`；触发快捷键的组件注释；`AICHANGELOG.md` |
| 设置项、菜单文案、面板文案 | `frontend/src/lib/i18n/` 中英两份对应分片；`SettingsPage.vue` |
| 命令 / 事件 / 数据表 | `.agents/knowledge/ipc-and-events.md` 或 `data-and-storage.md` |
| 模块职责或前端组件职责变化 | `.agents/knowledge/architecture.md` 或 `frontend-map.md` |
| 产品功能与构建方式变化 | `README.md` |
| 任何非平凡改动 | `AICHANGELOG.md`（置顶新条目） |

## 发版

发版流程封装在 `.agents/skills/release-workflow/SKILL.md`，触发词为「发版」「发布版本」「打版」「开始发版」加版本号。流程包含版本号同步（`scripts/bump_version.py`，同步 6 个文件）、发布说明（`scripts/collect_changes.py` + `assets/RELEASE.template.md`）、合并到 `master`、构建安装包、打 tag 推送、通过 `atomgit-mcp` 在 AtomGit 创建 Release 并上传附件。项目配置表在 `.agents/skills/release-workflow/references/project-config.md`。

## 已知工程陷阱

| 现象 | 原因 | 处理 |
| --- | --- | --- |
| `cargo fmt --all` 改动大量未修改文件 | 仓库存在未按 rustfmt 格式化的历史文件 | 只格式化本次改动的文件（如 `rustfmt src/foo.rs`），或格式化后还原无关文件，保持提交聚焦 |
| 前端 `invoke` 报错字段不匹配 | Tauri 2 将 snake_case 参数映射为 camelCase，Rust 结构体未加 `rename_all = "camelCase"` | 核对结构体序列化属性与 TS 接口字段逐项一致 |
| 事件监听无效 | Tauri v2 事件名不允许 `.` | 事件名只用字母、数字与 `-` / `_` / `:` |
| 修改 `config.yaml` 后配置不生效 | 旧默认值迁移逻辑或字段未加 `#[serde(default)]` | 新字段必须带默认值；盲改默认值时检查 `AppConfig::sanitize` 的迁移条件 |
| 切换应用标识后密码丢失 | 机密存储跟随数据目录，旧标识目录需迁移 | 新标识变更时在 `secrets.rs` 增加旧目录到 `migrate_legacy_secrets` 候选来源 |
| 数据被清空 | 仅应用主版本变化触发数据升级（次版本/补丁沿用） | 旧数据在 `backup/data-<版本>-<时间戳>/`，`secrets/` 保留；版本标记随旧库进 `backup/` |
| `.claude/skills` 或 `.trae/skills` 在克隆后失效 | 它们是本地 junction，已被 `.gitignore` 忽略 | 按 `.agents/README.md` 重新创建链接 |
| 群发或大量输出时卡顿 | 逐字符 IPC、热路径 clone、快照全量序列化 | 按性能红线使用 16ms 批量快照与游程编码，热路径零 clone |

## Git 工作流

- 长期分支为 `master`（发版配置 `references/project-config.md`）；提交前用 `git status` 确认改动范围只包含本任务文件。
- 不执行破坏性命令（`git reset --hard`、强推、删远程分支）与跨仓库操作，除非用户明确要求。
- 文档中引用的历史决策与改动原因可查 `AICHANGELOG.md` 对应日期条目；该文件只保留最近 30 条，更早的按月归档在 `docs/changelog/YYYY-MM.md`（主文件末尾有「归档索引」），查旧记录先看索引再只读对应月份文件，不要整文件读取。
