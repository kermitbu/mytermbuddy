---
name: release-workflow
description: 项目发版流程自动化。当用户说「发版」「发布版本」「打版」「开始发版」并指定版本号（如 v0.8.0 或 0.8.0）时，应使用本技能完成版本号同步、变更履历生成、合并到 master、构建安装包、打 tag 并推送。已内置 MyTerm（Tauri 2 + Rust + Vue 3）项目预设，也支持适配其他项目。
---

# 发版流程

## 概述

把一次发版拆成可核对的九个步骤：解析版本 → 识别项目 → 前置检查 → 计划确认 → 同步版本号 → 生成发布说明 → 提交合并 → 构建产物 → 打 tag 推送 → 输出总结。核心原则是「先检查、再确认、后推送」，任何构建失败或不确定状态都中止，不带着问题发版。

## 触发与参数解析

从用户指令中提取目标版本号，例如「发版 v0.8.0」「发布 1.2.0」。

- 版本号必须匹配 `X.Y.Z` 或带预发布后缀（如 `1.0.0-beta.1`），允许 `v` 前缀。
- 用户未指定版本号时，先询问，不要自行推断。
- 区分两个用途：文件里写纯版本号 `0.8.0`，tag 用 `v0.8.0`。

## 步骤 1：识别项目并加载配置

检查当前仓库根目录是否含 `Cargo.toml` 且 `[package] name = "myterm"`，或 `tauri.conf.json` 的 identifier 为 `com.myterm.app`。

- 匹配 MyTerm：使用 `scripts/bump_version.py` 的内置预设，其余参数参照 `references/project-config.md`。
- 不匹配：读取 `references/project-config.md` 了解配置格式，向用户确认版本文件清单、构建命令、产物路径和主分支名，生成临时 JSON 配置供 `--config` 参数使用。不要在未知项目上直接套用 MyTerm 预设。

确认 skill 脚本根目录：本文件所在目录。后续命令中的 `<SKILL_DIR>` 均指该目录。

## 步骤 2：前置检查

依次执行并检查：

```bash
git -C <repo> status --short --branch
git -C <repo> branch --show-current
git -C <repo> tag -l "v<version>"
git -C <repo> describe --tags --abbrev=0 2>/dev/null || true
```

判定规则：

- 工作区有未提交改动时，列出改动文件并询问用户如何处理（提交、暂存或中止）。不要自动 stash、reset 或 clean。
- 目标 tag 已存在时中止，提示用户换版本号或说明意图。
- 从 `Cargo.toml` 读取当前版本，目标版本必须大于当前版本；否则中止。
- 记录当前分支名：若不是 `master`，步骤 6 需要合并；若是 `master`，跳过合并。

## 步骤 3：发版计划确认

先运行 `scripts/collect_changes.py` 获取变更数量：

```bash
python <SKILL_DIR>/scripts/collect_changes.py --repo <repo>
```

向用户展示计划摘要并等待确认：

- 当前版本 → 目标版本，tag 名
- 将修改的版本文件清单（MyTerm 为 6 个）
- 自上一个 tag 以来的提交数量与分类统计
- 即将执行的操作序列：提交 → 合并 master → 构建 → 打 tag → 推送 master 与 tag
- 远程仓库地址

仅当用户明确说「直接推送」「无需确认」「全自动」时，才可跳过本次确认。推送是外部可见操作，默认必须确认。

## 步骤 4：同步版本号

先预览，再落盘：

```bash
python <SKILL_DIR>/scripts/bump_version.py <version> --root <repo> --dry-run
python <SKILL_DIR>/scripts/bump_version.py <version> --root <repo>
```

检查脚本输出的 JSON：

- `ok` 为 `true` 且每个文件的 `replacements` 为 1 时继续。
- 出现 `missing` 或 `no_match` 时中止，向用户报告具体文件，不要手工猜测修改。
- 其他项目改用 `--config <json>` 传入自定义配置。

## 步骤 5：生成发布说明

读取 `assets/RELEASE.template.md` 作为模板，用 `scripts/collect_changes.py` 的 JSON 输出填充动态占位符：

| 占位符 | 内容 |
| --- | --- |
| `{{PRODUCT}}` | 产品名，MyTerm |
| `{{VERSION}}` | 纯版本号，如 `0.8.0` |
| `{{VERSION_TAG}}` | tag 名，如 `v0.8.0` |
| `{{DATE}}` | 当天日期，格式 `YYYY-MM-DD` |
| `{{IDENTIFIER}}` | 应用标识 |
| `{{STACK}}` | 核心栈描述 |
| `{{PLATFORMS}}` | 主要平台描述 |
| `{{INTRO}}` | 一段话的产品简介 |
| `{{CHANGES}}` | 见下方「变更履历」规则 |
| `{{VERSION_NOTES}}` | 见下方「版本号说明」规则 |

将结果写入仓库根目录的 `RELEASE.md`。

**变更履历**：按 `collect_changes.py` 输出的 `groups` 分类，用中文自然语言撰写，不要直接罗列原始提交信息。分类顺序为「新增 / 修复 / 优化 / 重构 / 其他」。每条以动词开头，说明做了什么、对使用者的影响。没有对应分类时省略该段落；`commit_count` 为 0 时写明「本次无代码变更，仅版本迭代」。

**版本号说明**：比较当前版本与目标版本，说明变化含义：

- 主版本号递增：存在重大重构或不兼容变更
- 次版本号递增：新增主要功能，保持兼容
- 修订号递增：问题修复或小调整
- 带预发布后缀：测试版，功能可能继续调整

写入 `RELEASE.md` 的「版本号说明」章节。不要写「保持历史行为」「兼容历史行为」这类表述。

## 步骤 6：提交版本变更并合并到 master

提交版本号文件和发布说明：

```bash
git -C <repo> add Cargo.toml Cargo.lock package.json tauri.conf.json frontend/package.json README.md RELEASE.md
git -C <repo> commit -m "chore(release): 发布 v<version>"
```

若当前分支不是 `master`：

```bash
git -C <repo> checkout master
git -C <repo> merge <source_branch> --no-ff -m "chore(release): 合并 <source_branch> 以发布 v<version>"
```

合并冲突时立即停止，列出冲突文件并让用户解决；不要自动放弃任何一方的改动。当前分支已是 `master` 时跳过合并。

## 步骤 7：构建产物

在 `master` 上执行构建：

```bash
npm install
npm --prefix ./frontend install
npm run tauri build
```

依赖目录已存在时可跳过 `npm install`。构建后验证产物：

- `target/release/myterm.exe`
- `target/release/bundle/` 下的 msi / nsis 安装包

构建失败或产物缺失时中止，不打 tag、不推送，保留本地提交并向用户报告错误原文。其他项目按 `references/project-config.md` 中确认的构建命令与产物路径执行。

## 步骤 8：打 tag 并推送

```bash
git -C <repo> tag -a v<version> -m "MyTerm v<version>"
git -C <repo> push origin master
git -C <repo> push origin v<version>
```

安全红线：

- 禁止 `git push --force` 及 force-with-lease 变体
- 禁止修改 git config
- 推送失败时保留本地 tag 与提交，报告失败原因，不要重试强制推送
- 其他项目把 `MyTerm` 替换为实际产品名

## 步骤 9：输出发版总结

向用户报告：

- 版本号、tag 名、当前 commit 短哈希
- 变更履历摘要与版本号说明
- 构建产物路径与安装包类型
- 推送结果（master 与 tag 各自成功与否）
- 后续建议：将安装包上传到 Git 平台的 Release 页面、核对发布说明

## 异常处理

| 场景 | 处理 |
| --- | --- |
| 工作区不干净 | 列出改动，询问用户，不自动清理 |
| tag 已存在 | 中止，提示换版本号 |
| 版本未递增 | 中止，提示当前版本 |
| 版本同步脚本报错 | 中止，报告具体文件 |
| 合并冲突 | 中止，列出冲突文件 |
| 构建失败 | 中止，不打 tag 不推送，报告错误 |
| 推送被拒绝 | 保留本地状态，报告原因，不强制推送 |

## 资源

- `scripts/bump_version.py`：版本号同步，内置 MyTerm 预设，支持 `--dry-run` 和 `--config`
- `scripts/collect_changes.py`：变更履历收集，按 Conventional Commits 分类，输出 JSON
- `assets/RELEASE.template.md`：发布说明模板，动态部分用 `{{ }}` 占位符
- `references/project-config.md`：MyTerm 项目预设、自定义配置格式、安全红线
