# MyTerm 项目发版配置参考

本文件记录 MyTerm 项目的发版预设。发版流程本身是通用的，但每个项目的版本文件、构建命令、产物路径不同；遇到其他项目时，参照本节格式向用户确认配置。

## 项目标识

| 项 | 值 |
| --- | --- |
| 仓库 | `git@atomgit.com:kermit-buxk/myterm.git`（origin） |
| 产品名 | MyTerm |
| 应用标识 | `com.myterm.app` |
| 主分支 | `master`（唯一长期分支） |
| Tag 格式 | `v` + 语义化版本，如 `v0.8.0` |
| 发布说明文件 | `RELEASE.md`（仓库根目录） |

## 版本文件清单

版本号散落在 6 个文件，必须同步修改。`scripts/bump_version.py` 已内置以下规则：

| 文件 | 匹配模式 | 替换模板 |
| --- | --- | --- |
| `Cargo.toml` | `(?m)^version = "[^"]+"` | `version = "{version}"` |
| `package.json` | `"version":\s*"[^"]+"` | `"version": "{version}"` |
| `tauri.conf.json` | `"version":\s*"[^"]+"` | `"version": "{version}"` |
| `frontend/package.json` | `"version":\s*"[^"]+"` | `"version": "{version}"` |
| `README.md` | `\|\s*当前版本\s*\|\s*[^|]+\s*\|` | `\| 当前版本 \| {version} \|` |
| `Cargo.lock` | `(?s)(name = "myterm"\r?\nversion = ")[^"]+(")` | `\g<1>{version}\g<2>` |

`Cargo.lock` 只匹配 `name = "myterm"` 后的版本，避免误改依赖版本。

## 自定义项目配置

其他项目通过 `--config <json>` 传入配置，格式如下：

```json
{
  "project": "项目名",
  "version_files": [
    {
      "path": "相对仓库根目录的路径",
      "pattern": "Python 正则表达式，匹配旧版本号",
      "template": "替换文本，用 {version} 表示新版本号"
    }
  ]
}
```

注意：JSON 中反斜杠需要转义（如正则 `\d` 写成 `\\d`）；`template` 支持 `\g<1>` 形式的分组引用。

## 构建与产物

| 项 | 值 |
| --- | --- |
| 依赖安装 | `npm install` 与 `npm --prefix ./frontend install` |
| 构建命令 | `npm run tauri build` |
| 类型检查 | `npm --prefix ./frontend run build` |
| Rust 检查 | `cargo check`、`cargo clippy -- -D warnings` |
| 可执行文件 | `target/release/myterm.exe` |
| 安装包目录 | `target/release/bundle/`（msi / nsis） |

构建环境为 Windows + Git Bash。目标机仅需 WebView2 运行时。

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
