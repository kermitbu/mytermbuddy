# MyTermBuddy 项目发版配置参考

本文件记录 MyTermBuddy 项目的发版预设。发版流程本身是通用的，但每个项目的版本文件、构建命令、产物路径不同；遇到其他项目时，参照本节格式向用户确认配置。

## 项目标识

| 项 | 值 |
| --- | --- |
| 仓库 | `git@atomgit.com:kermit-buxk/mytermbuddy.git`（origin，发版以此为准） |
| AtomGit 空间地址 | `kermit-buxk`（MCP 的 `ATOMGIT_OWNER`） |
| AtomGit 仓库路径 | `mytermbuddy`（MCP 的 `ATOMGIT_REPO`） |
| Release 页面 | `https://atomgit.com/kermit-buxk/mytermbuddy/releases`，单版本为 `/tags/vX.Y.Z`（`/releases/tag/vX.Y.Z` 会 404） |
| 产品名 | MyTermBuddy |
| 应用标识 | `com.mytermbuddy.terminal` |
| 主分支 | `master`（唯一长期分支） |
| Tag 格式 | `v` + 语义化版本，如 `v0.8.0` |
| 发布说明文件 | `RELEASE.md`（仓库根目录） |

## 版本文件清单

版本号散落在 8 个文件，必须同步修改。`scripts/bump_version.py` 已内置以下规则：

| 文件 | 匹配模式 | 替换模板 | 替换次数 |
| --- | --- | --- | --- |
| `Cargo.toml` | `(?m)^version = "[^"]+"` | `version = "{version}"` | 全部 |
| `package.json` | `"version":\s*"[^"]+"` | `"version": "{version}"` | 全部 |
| `tauri.conf.json` | `"version":\s*"[^"]+"` | `"version": "{version}"` | 全部 |
| `frontend/package.json` | `"version":\s*"[^"]+"` | `"version": "{version}"` | 全部 |
| `package-lock.json` | `"version":\s*"[^"]+"` | `"version": "{version}"` | 2 |
| `frontend/package-lock.json` | `"version":\s*"[^"]+"` | `"version": "{version}"` | 2 |
| `README.md` | `\|\s*当前版本\s*\|\s*[^|]+\s*\|` | `\| 当前版本 \| {version} \|` | 全部 |
| `Cargo.lock` | `(?s)(name = "mytermbuddy"\r?\nversion = ")[^"]+(")` | `\g<1>{version}\g<2>` | 全部 |

`Cargo.lock` 只匹配 `name = "mytermbuddy"` 后的版本，避免误改依赖版本。

两个 npm lock 用 `count: 2` 限定替换范围：文件前两处 `version` 依次是顶层字段与 `packages[""].version`（都排在依赖清单之前），依赖自身的版本号不会被改。这两个字段属于 npm 的元数据，与 `package.json` 同步即可，不影响依赖树的解析。

## 自定义项目配置

其他项目通过 `--config <json>` 传入配置，格式如下：

```json
{
  "project": "项目名",
  "version_files": [
    {
      "path": "相对仓库根目录的路径",
      "pattern": "Python 正则表达式，匹配旧版本号",
      "template": "替换文本，用 {version} 表示新版本号",
      "count": 2
    }
  ]
}
```

注意：JSON 中反斜杠需要转义（如正则 `\d` 写成 `\\d`）；`template` 支持 `\g<1>` 形式的分组引用；`count` 可选，缺省表示替换所有匹配，用于 lock 一类「同一字段会命中多处」的文件。

## 构建与产物

| 项 | 值 |
| --- | --- |
| 依赖安装 | `npm install` 与 `npm --prefix ./frontend install` |
| 构建命令 | `npm run tauri build` |
| 类型检查 | `npm --prefix ./frontend run build` |
| Rust 检查 | `cargo check`、`cargo clippy -- -D warnings` |
| 可执行文件 | `target/release/mtb.exe` |
| 安装包目录 | `target/release/bundle/`（msi / nsis） |
| 免安装包 | `target/release/bundle/portable/MyTermBuddy_<version>_x64_portable.zip`（exe + 同级 `.config/.keep`，解压即用） |

构建环境为 Windows + Git Bash。目标机仅需 WebView2 运行时。

## AtomGit Release 发布（MCP）

发版最后一步通过 `tools/atomgit-mcp` 完成，不再手动上传安装包。

| 项 | 值 |
| --- | --- |
| MCP 服务 | `tools/atomgit-mcp`（stdio），配置见 `tools/atomgit-mcp/README.md` |
| 环境变量 | `ATOMGIT_TOKEN`、`ATOMGIT_OWNER=kermit-buxk`、`ATOMGIT_REPO=mytermbuddy` |
| 发布工具 | `publish_release`（组合：标签 → Release → 上传） |
| 复核工具 | `get_release`，用于核对最终 `assets` |
| 补传工具 | `upload_release_asset`，仅补传失败或缺失文件 |
| Release 标题 | `MyTermBuddy v<version>` |
| Release 说明 | 仓库根目录 `RELEASE.md` 全文（Markdown） |
| 发布状态 | 版本号带预发布后缀用 `pre`，否则 `latest` |
| 附件来源 | `target/release/bundle/nsis/*.exe`、`target/release/bundle/msi/*.msi`、`target/release/bundle/portable/*_portable.zip` |
| 幂等行为 | 标签已存在跳过创建；Release 已存在则更新说明，不新建版本 |

客户端里的工具名可能带服务前缀（如 `atomgit__publish_release`），以实际暴露的名字为准。

## 仓库现状（首次使用时）

- 仓库仅有 `初始版本`、`Initial commit` 两条提交，无任何 tag。
- `collect_changes.py` 在无 tag 时自动从根提交开始收集，能正常产出履历素材。
- 首个 tag 建立后，后续发版自动以最近的 tag 为起点。

## 安全红线

- 禁止 `git push --force` 及任何 force-with-lease 变体。
- 禁止 `git reset --hard`、`git clean -fd` 等破坏性命令。
- 禁止修改 git config。
- 合并前必须确认工作区无未提交改动；有改动时先让用户决定如何处理。
- 构建失败必须中止，不打 tag、不推送。
- 推送属于外部可见操作，默认需要先展示计划并获得确认；仅当用户明确说「直接推送 / 无需确认」时可跳过。
- AtomGit 令牌只放在 MCP 的环境变量里，不写进仓库、不放进命令行参数。
- 必须先推送 tag 再创建 Release，顺序不可颠倒。
- MCP 发布失败时保留已推送的 tag 与提交，不回滚、不强推。
- 发版以 AtomGit 为准；`origin` 若仍指向 Gitee 镜像，由用户自行执行 `git remote set-url origin <AtomGit 地址>`，agent 不代改 remote 或 git config。
- 不要绕过 MCP 用 curl 直接调用 `api.atomgit.com`，避免令牌进入命令历史与日志。
