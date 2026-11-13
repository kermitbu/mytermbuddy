# MyTerm 开发协作规约总纲（Conventions）

> 本文件集中沉淀与 AI 编码助手协作时形成的开发规约，并作为入口**索引**既有详细规范。
> **优先级**：本文件与 `../docs/CODING_STANDARD.md` 等冲突时，以母规约（`../docs/CODING_STANDARD.md`）为准；本文件补充的「快捷键冲突二次确认」「Git 工作流」等协作约定为本次新增，二者互补。
> 详细技术规范见下方索引（均已统一移至 `docs/`，本总纲因与 AI 协作强相关而留在 `.agent/`），本文件不重复其条款，仅提炼与协作最相关的约定。

---

## 1. 规约索引

| 文件 | 内容 |
|------|------|
| `../docs/CODING_STANDARD.md` | Rust 与通用 AI 助手行为约束：总则 13 条、架构扩展、性能红线、注释规范（**母规约**） |
| `../docs/TS_CODING_STANDARD.md` | 前端 TS/Vue 专属补充：性能硬约束、响应式、Canvas 绘制、克隆决策等 |
| `../docs/KEYMAP.md` | 快捷键映射权威文档（含「已知冲突与可调点」） |
| `../docs/PROMPT_TEMPLATE.md` | 迭代开发指令模板：项目身份、产品形态、上下文占位 |
| `../docs/AICHANGELOG.md` | AI 变更记录：每次非平凡改动置顶追加 |

> 详细规约文件已统一移至 `docs/`（见上表）。本总纲 `conventions.md` 因与 AI 编码助手协作强相关而留在 `.agent/`，作为跨规约的「工作流总纲 + 索引」，不重复各规约条款。

---

## 2. Git 与分支工作流

- 开发在 **`dev`** 分支进行；一个任务完成（含验证通过）后，**自动 `git commit` 并 `git push origin dev`**（除非用户另有要求）。
- 提交信息：简明中文标题 + 必要时 `-m` 正文，说明动机与约束；正文中立、不夸大。
- **禁止**：改 `master`/`main`、force-push、改写历史、未经确认执行跨仓库 / 破坏性命令（如 `rm -rf`、删远程分支）。

---

## 3. 交付门槛与验证（源自 CODING_STANDARD §0、TS §0）

- 代码必须可校验：
  - Rust：`cargo check --no-default-features`（及 `cargo clippy -- -D warnings`）。
  - 前端：`npm --prefix ./frontend run build`（内含 `vue-tsc`，**0 error 为硬门槛**，warning 允许但须说明）。
- 提交前确保 IDE 诊断 0 条；存在报错先修复再交付，不得带着 error / warning 提交。
- 无法自动化验证的实机行为（终端渲染、快捷键、Tauri 原生窗口 / 拖拽）在 `AICHANGELOG`（位于 `docs/AICHANGELOG.md`）的「验证」项注明「需用户实机确认」，并列出具体检查点。

---

## 4. 变更记录（AICHANGELOG）

- 每次**非平凡**改动（新增功能 / 改行为 / 调结构 / 改依赖或配置语义）须在 `../docs/AICHANGELOG.md` **置顶**加一条，含四段：背景/动机、关键改动点（文件 + 简述）、约束与权衡、验证；条目间仅空一行。
- 纯格式化、拼写修正、注释微调可不记。

---

## 5. 文档与引用同步

- 涉及以下任一改动时，必须同步更新对应文档 / 代码注释，避免文档与实现脱节：
  - 快捷键 → `../docs/KEYMAP.md`（权威）+ 相关组件注释；
  - 命令 / 设置项 / 菜单文案 → `frontend/src/components/SettingsPage.vue` + `statusTips.ts` + 组件注释；
  - 组件删除 / 重命名 → 清理所有 `import`、模板挂载点、引用注释（参考「合并命令面板」时清理 `CommandPalette` 的全过程）。

---

## 6. 快捷键规约（重点）

- **权威文档**：`../docs/KEYMAP.md` 是快捷键的唯一权威来源；任何快捷键（含硬编在 `App.vue` 捕获阶段的）都须在其中登记。
- **两类快捷键**：
  1. **可配置**：定义在 `src/stores/configStore.ts` 的 `ShortcutConfig` + `DEFAULT_CONFIG.shortcuts`，经 `comboMatches` 匹配，设置页可改（默认 11 项：`newTerminal` / `closeTab` / `nextTab` / `prevTab` / `openSettings` / `search` / `copy` / `paste` / `clearScreen` / `selectAll` / `commandPalette`）。
  2. **硬编**：目前仅 **`Alt+T` 切换时间戳**，写在 `App.vue` 的 `onGlobalShortcut`（window 捕获阶段），不在配置体系；建议后续纳入 `ShortcutConfig` 让用户可改。
- **【强制】冲突二次确认**：在新增 / 修改 / 删除**任一**快捷键（可配置或硬编）之前，**必须先核对 `../docs/KEYMAP.md` 与当前会话 shell 的默认键位**（Bash/Readline、Zsh、PowerShell、CMD，由 `statusTips.ts` 动态过滤 / 注明）。若新键位会与下列任一项冲突，必须**先用 `ask_followup_question` 与用户二次确认**后再动手：
  - 现有应用快捷键（`Ctrl+W` 关标签、`Ctrl+L` 清屏、`Ctrl+Shift+P` 命令中心、`Alt+T` 时间戳、命令中心内 `Alt+H/J/K/L` 导航等）；
  - 当前 shell 仍在使用的默认键位（如 Bash `Alt+T` 交换单词、`Ctrl+R` 历史搜索等，会被 MyTerm 拦截而送不到 shell）。
- 改动快捷键后必须：① 更新 `../docs/KEYMAP.md` 对应表格 / 说明；② 在 `AICHANGELOG` 记录；③ 若触及「已知冲突」段落，相应更新或标注已修复。
- 硬编快捷键若与 shell 默认键位冲突（如 `Alt+T`），在解决前应于 `../docs/KEYMAP.md` 第六节「已知冲突与可调点」登记，**不得悄悄改掉**；该段是冲突的「账本」，定期回顾是否纳入可配置。

---

## 7. 通用 AI 协作纪律（源自 CODING_STANDARD §0，提炼）

- **一次只做一件事**：单次迭代只解决一个问题，不顺手重构无关代码、不擅自加依赖、不自动扩散改签名。
- **不臆造 API**：不确定 Rust crate / Vue / Pinia / Tauri API 时先查源码或文档。
- **非必要不创建文件**：优先在现有文件加函数 / 组件；模块被 3+ 文件引用才抽独立文件。
- **注释默认中文、详细且解释「为什么」**：禁止「保持历史行为」「兼容历史」等以历史为由的措辞；变更须记 `AICHANGELOG`。
- **沟通语言**：中文。
- **不要删除 `.codebuddy/` 目录**（项目数据，非临时缓存）。
