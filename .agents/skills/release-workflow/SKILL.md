---
name: release-workflow
description: 项目发版流程自动化。当用户说「发版」「发布版本」「打版」「开始发版」并指定版本号（如 v0.8.0 或 0.8.0）时，应使用本技能完成版本号同步、变更履历生成、合并到 master、构建安装包、打 tag 并推送，最后通过 atomgit-mcp 在 AtomGit 创建 Release 并上传安装包。已内置 MyTermBuddy（Tauri 2 + Rust + Vue 3）项目预设，也支持适配其他项目。
---

# 发版流程

## 概述

把一次发版拆成可核对的十个步骤：解析版本 → 识别项目 → 前置检查 → 计划确认 → 同步版本号 → 生成发布说明 → 提交合并 → 构建产物 → 打 tag 推送 → 发布 Release → 输出总结。代码与 tag 由 git 推送，Release 与安装包附件由 `atomgit-mcp` 发布。核心原则是「先检查、再确认、后推送」，任何构建失败或不确定状态都中止，不带着问题发版。

## 触发与参数解析

从用户指令中提取目标版本号，例如「发版 v0.8.0」「发布 1.2.0」。

- 版本号必须匹配 `X.Y.Z` 或带预发布后缀（如 `1.0.0-beta.1`），允许 `v` 前缀。
- 用户未指定版本号时，先询问，不要自行推断。
- 区分两个用途：文件里写纯版本号 `0.8.0`，tag 用 `v0.8.0`。

## 步骤 1：识别项目并加载配置

检查当前仓库根目录是否含 `Cargo.toml` 且 `[package] name = "mytermbuddy"`，或 `tauri.conf.json` 的 identifier 为 `com.mytermbuddy.terminal`。

- 匹配 MyTermBuddy：使用 `scripts/bump_version.py` 的内置预设，其余参数参照 `references/project-config.md`。
- 不匹配：读取 `references/project-config.md` 了解配置格式，向用户确认版本文件清单、构建命令、产物路径和主分支名，生成临时 JSON 配置供 `--config` 参数使用。不要在未知项目上直接套用 MyTermBuddy 预设。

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
- 核对远程地址：`git -C <repo> remote get-url origin` 应指向 AtomGit（MyTermBuddy 为 `git@atomgit.com:kermit-buxk/mytermbuddy.git` 或同名 HTTPS 地址）。不一致时中止，让用户自行执行 `git remote set-url origin <AtomGit 地址>`，不要代为修改 remote 或 git config。
- 确认 `atomgit-mcp` 可用：能成功调用 `list_tags` 或 `get_latest_release` 即视为已连接。令牌与仓库信息就在 `tools/atomgit-mcp/.env.local`（`ATOMGIT_TOKEN` / `ATOMGIT_OWNER` / `ATOMGIT_REPO`，已被 git 忽略，MCP 启动时自动加载），先查这个文件即可判断，不要默认让用户去配置，也不要索要令牌明文。
- 当前会话未注册 `atomgit-mcp` 工具时，视为「工具未挂载」而非「未配置」：可直接用 stdio 启动 `tools/atomgit-mcp/dist/index.js`（工作目录为该目录，`dist` 缺失先 `npm run build`）调用同名工具，它读取的仍是 `.env.local`；只有当该文件缺 `ATOMGIT_TOKEN` 或调用返回 401/403 时，才需要用户处理凭据，其余情况不要因此提示用户重配 MCP 客户端。
- 既无工具、也无法本地启动（如缺 Node）时，才询问用户：中止发版，或仅推送代码与 tag、跳过 Release 发布。

## 步骤 3：发版计划确认

先运行 `scripts/collect_changes.py` 获取变更数量：

```bash
python <SKILL_DIR>/scripts/collect_changes.py --repo <repo>
```

向用户展示计划摘要并等待确认：

- 当前版本 → 目标版本，tag 名
- 将修改的版本文件清单（MyTermBuddy 为 8 个，含 `package-lock.json` 与 `frontend/package-lock.json`）
- 自上一个 tag 以来的提交数量与分类统计（仅用于评估改动范围，最终发布说明按步骤 5 整合撰写）
- 即将执行的操作序列：提交 → 合并 master → 构建 → 打 tag → 推送 master 与 tag → 通过 MCP 创建 Release 并上传安装包
- 远程仓库地址与 Release 归属：`<AtomGit 空间地址>/<仓库名>`（MyTermBuddy 为 `kermit-buxk/mytermbuddy`）

仅当用户明确说「直接推送」「无需确认」「全自动」时，才可跳过本次确认。推送是外部可见操作，默认必须确认。

## 步骤 4：同步版本号

先预览，再落盘：

```bash
python <SKILL_DIR>/scripts/bump_version.py <version> --root <repo> --dry-run
python <SKILL_DIR>/scripts/bump_version.py <version> --root <repo>
```

检查脚本输出的 JSON：

- `ok` 为 `true` 且每个文件的 `replacements` 符合预期时继续：普通版本文件为 1，两个 npm lock 为 2（顶层 `version` 与 `packages[""].version`）。
- 出现 `missing` 或 `no_match` 时中止，向用户报告具体文件，不要手工猜测修改。
- 其他项目改用 `--config <json>` 传入自定义配置。

## 步骤 5：生成发布说明

读取 `assets/RELEASE.template.md` 作为模板，用 `scripts/collect_changes.py` 的 JSON 输出填充动态占位符：

| 占位符 | 内容 |
| --- | --- |
| `{{PRODUCT}}` | 产品名，MyTermBuddy |
| `{{VERSION}}` | 纯版本号，如 `0.8.0` |
| `{{VERSION_TAG}}` | tag 名，如 `v0.8.0` |
| `{{DATE}}` | 当天日期，格式 `YYYY-MM-DD` |
| `{{IDENTIFIER}}` | 应用标识 |
| `{{PLATFORMS}}` | 主要平台描述 |
| `{{INTRO}}` | 一段话的产品简介 |
| `{{CHANGES}}` | 见下方「变更履历」规则 |
| `{{VERSION_NOTES}}` | 见下方「版本号说明」规则 |
| `{{INSTALLERS}}` | 本次实际产出的各平台安装包清单，见下方「安装包清单」规则 |

将结果写入仓库根目录的 `RELEASE.md`。

**发布说明范围**：只写「本版本相对上一版本的变化」，不要罗列产品现有功能、技术栈、平台支持或构建方式——这些属于 README 与文档。读者关心的是升级后自己会遇到什么不同。

**变更履历**：`collect_changes.py` 输出的提交列表与分类统计只是撰写素材，不能直接搬运或逐条转写。必须先读懂本次版本内的全部提交（必要时结合 `git show`、diff、`AICHANGELOG.md` 与 `.agents/knowledge/defects.md`），按「用户可见的功能 / 问题」重新整合，再按「新增 / 修复 / 优化 / 重构 / 其他」分类输出：

- **同一能力合并为一条**：本版本新加的功能，以及随后针对该功能的缺陷修复、交互调整、细节补丁，统一并入「新增」下的同一条目，描述该功能最终交付的完整形态，不再单独列「修复了某新功能的 xx 问题」。
- **修复只写既有问题**：只有针对上一个已发布版本就存在的缺陷的修复，才单独放进「修复」；判断不清时查看代码演进或 `defects.md` 记录确认，不要仅凭提交类型是 `fix` 就归类。
- **合并重复与过程性提交**：同一问题的多次修补、回退再实现、重命名、文档 / 测试 / 构建 / 依赖等过程性提交，不单独成条；若其最终结果对使用者无感知，则不出现在发布说明中，多个提交只描述一个最终效果。
- **以结果而非过程表述**：用中文自然语言说明最终交付了什么、对使用者的影响，不出现提交哈希、提交原文、分支或「再次修复」「补充修改」之类过程词。

每条以动词开头。没有对应分类时省略该段落；`commit_count` 为 0 时写明「本次无代码变更，仅版本迭代」。涉及升级影响（数据结构、存储位置、配置项变更）时必须单独写清，包括用户需要做的动作。

**版本号说明**：比较当前版本与目标版本，说明变化含义：

- 主版本号递增：存在重大重构或不兼容变更
- 次版本号递增：新增主要功能，保持兼容
- 修订号递增：问题修复或小调整
- 带预发布后缀：测试版，功能可能继续调整

写入 `RELEASE.md` 的「版本号说明」章节。不要写「保持历史行为」「兼容历史行为」这类表述。

**安装包清单**：按平台分组列出本次实际构建并上传的产物，Windows / Linux / macOS 都要覆盖；未构建的平台明确写「本次未提供，可在该平台按 README 从源码构建」，不能虚构文件名。常见命名参考：

| 平台 | 产物 |
| --- | --- |
| Windows（安装版） | `MyTermBuddy_<version>_x64-setup.exe`（NSIS）、`MyTermBuddy_<version>_x64_en-US.msi` |
| Windows（免安装） | `MyTermBuddy_<version>_x64_portable.zip`：解压即用，配置、数据库与凭据写在 exe 同级 `.config` |
| Linux | `mytermbuddy_<version>_amd64.deb`、`mytermbuddy_<version>_amd64.rpm` |

## 步骤 6：提交版本变更并合并到 master

提交版本号文件和发布说明：

```bash
git -C <repo> add Cargo.toml Cargo.lock package.json package-lock.json tauri.conf.json frontend/package.json frontend/package-lock.json README.md RELEASE.md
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

- `target/release/mtb.exe`
- `target/release/bundle/` 下的 msi / nsis 安装包

**打包免安装（绿色）版**：复制 `mtb.exe` 到临时目录，创建同级的 `.config/.keep` 占位文件（应用见到 `.config` 目录即进入便携模式，数据写在这里），再压缩为 `MyTermBuddy_<version>_x64_portable.zip` 放入 `target/release/bundle/portable/`：

```powershell
$stage = "target/release/bundle/portable/MyTermBuddy_<version>"
New-Item -ItemType Directory -Force -Path "$stage/.config" | Out-Null
Copy-Item target/release/mtb.exe "$stage/"
Set-Content "$stage/.config/.keep" ""
Compress-Archive -Path "$stage/*" -DestinationPath "target/release/bundle/portable/MyTermBuddy_<version>_x64_portable.zip" -Force
```

构建失败或产物缺失时中止，不打 tag、不推送，保留本地提交并向用户报告错误原文。其他项目按 `references/project-config.md` 中确认的构建命令与产物路径执行。

## 步骤 8：打 tag 并推送

```bash
git -C <repo> tag -a v<version> -m "MyTermBuddy v<version>"
git -C <repo> push origin master
git -C <repo> push origin v<version>
```

安全红线：

- 禁止 `git push --force` 及 force-with-lease 变体
- 禁止修改 git config
- 推送失败时保留本地 tag 与提交，报告失败原因，不要重试强制推送
- 其他项目把 `MyTermBuddy` 替换为实际产品名

## 步骤 9：发布 AtomGit Release 并上传安装包

推送成功后，通过 `atomgit-mcp` 建 Release 并挂载构建产物。MCP 只负责 Release 与附件，不替代 git 推送；顺序必须先推送 tag 再创建 Release。

1. 读取仓库根目录 `RELEASE.md` 全文作为 Release 说明（`body`）。
2. 收集产物：`target/release/bundle/nsis/*.exe`、`target/release/bundle/msi/*.msi` 与 `target/release/bundle/portable/*_portable.zip`，全部列出，不遗漏。
3. 调用 MCP：

   ```
   publish_release({
     tag_name: "v<version>",
     name: "MyTermBuddy v<version>",
     body: <RELEASE.md 内容>,
     release_status: <带预发布后缀用 "pre"，否则用 "latest">,
     refs: "master",
     files: [{ path: "<产物绝对路径>" }, ...]
   })
   ```

4. 检查返回：`steps` 包含标签与 Release 处理结果，`uploaded` 数量与本地待传产物一致，`errors` 为空。
5. 用 `get_release` 复核最终 `assets` 与本地文件名逐一对照。缺附件时只对缺失项调用 `upload_release_asset` 补传，不要重复上传已有附件（同名附件可能产生重复条目）。
6. 幂等性：标签已存在会被跳过，Release 已存在会走更新分支，说明会被覆盖为本次 `RELEASE.md`，重复执行不会新建版本。

规则：

- Release 创建失败时中止上传，保留已推送的 tag 与提交，报告错误原文与 HTTP 状态码。
- 部分附件上传失败时保留已成功的结果，列出失败文件并补传；不要因此回滚或重推 tag。
- MCP 客户端单次请求默认 60 秒超时，十几 MB 以上的安装包上传容易超时，而超时那一刻 Release 与附件通常已经建好。遇到超时不要重跑 `publish_release`，先 `get_release` 核对已有附件，再只对缺失项逐个 `upload_release_asset`，并把单次超时放宽到 10 分钟。
- 令牌只存在于 MCP 环境变量中，不要绕过 MCP 用 curl 直接调 `api.atomgit.com`，避免令牌进入命令历史与日志。

## 步骤 10：输出发版总结

向用户报告：

- 版本号、tag 名、当前 commit 短哈希
- 变更履历摘要与版本号说明
- 构建产物路径与安装包类型
- 推送结果（master 与 tag 各自成功与否）
- Release 结果：是否创建成功、附件清单与字节数、Release 页面链接（`https://atomgit.com/<owner>/<repo>/tags/v<version>`；注意是 `tags` 路由，`/releases/tag/...` 会 404）
- 未完成项：上传失败的文件、或用户选择跳过 Release 时的后续手动操作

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
| origin 不是 AtomGit | 中止，让用户自行 `git remote set-url`，不代为修改 remote |
| MCP 未连接 | 先查 `tools/atomgit-mcp/.env.local` 与工具是否挂载：未挂载时直接 stdio 启动 `dist/index.js` 调用同名工具；仅缺 `ATOMGIT_TOKEN` 时才需要用户处理凭据，其余不中止发版 |
| MCP 返回 401/403 | 令牌失效或权限不足，中止上传，提示重新生成 PAT 并重启 MCP |
| 附件上传部分失败 | 保留成功项，列出失败文件，用 `upload_release_asset` 补传 |
| Release 已存在 | `publish_release` 自动走更新分支，覆盖说明；无需手动删除 |

## 资源

- `scripts/bump_version.py`：版本号同步，内置 MyTermBuddy 预设，支持 `--dry-run` 和 `--config`
- `scripts/collect_changes.py`：变更履历素材收集，按 Conventional Commits 分类，输出 JSON；结果需按步骤 5「变更履历」规则整合，不直接作为发布说明
- `assets/RELEASE.template.md`：发布说明模板，动态部分用 `{{ }}` 占位符
- `references/project-config.md`：MyTermBuddy 项目预设、AtomGit 发布配置、自定义配置格式、安全红线
- `tools/atomgit-mcp/.env.local`：发版 MCP 的令牌与仓库配置（`ATOMGIT_TOKEN` / `ATOMGIT_OWNER` / `ATOMGIT_REPO`），已停用 git 跟踪，改动后无需重启客户端以外的手动步骤
- `tools/atomgit-mcp/README.md`：发版 MCP 的安装、环境变量与 MCP 客户端配置
