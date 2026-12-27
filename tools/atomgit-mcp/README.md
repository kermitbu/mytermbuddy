# atomgit-mcp

AtomGit 发版 MCP 服务（stdio）。把「打标签 → 建 Release → 上传安装包」收敛成一次工具调用，让 AI 直接帮你把 MyTermBuddy 发布到 AtomGit。

## 前置条件

| 条件 | 说明 |
| --- | --- |
| Node.js >= 18 | 依赖内置 `fetch` 与 `AbortSignal.timeout`，本机验证版本 v24.22.1 |
| AtomGit 仓库 | MCP 只负责发版，不负责 `git push`；代码需先推到 AtomGit |
| 个人访问令牌（PAT） | 打开 [访问令牌页面](https://atomgit.com/setting/token-classic) 新建，勾选仓库读写权限 |

## 安装与构建

```bash
cd tools/atomgit-mcp
npm install
npm run build     # 产物：dist/index.js
```

日常改代码可直接 `npm run dev`（tsx 直跑源码，不需要先编译）。

## 环境变量

| 变量 | 必填 | 说明 |
| --- | --- | --- |
| `ATOMGIT_TOKEN` | 写操作必填 | AtomGit 个人访问令牌，只放在 MCP 配置的环境变量里，不要写进仓库 |
| `ATOMGIT_OWNER` | 可选 | 仓库所属空间地址，如 `kermitbuxk` |
| `ATOMGIT_REPO` | 可选 | 仓库路径，如 `mytermbuddy` |
| `ATOMGIT_API_BASE` | 可选 | 默认 `https://api.atomgit.com` |

`owner` / `repo` 也可以不配环境变量，改为每次工具调用时传参。

### 本地配置文件（推荐）

把变量写进 `tools/atomgit-mcp/.env.local`，MCP 启动时会自动加载（已存在的进程环境变量优先，该文件已被 git 忽略）：

```bash
ATOMGIT_TOKEN=你的个人访问令牌
ATOMGIT_OWNER=kermit-buxk
ATOMGIT_REPO=mytermbuddy
```

这样令牌只落在本地文件里，客户端 MCP 配置中不需要出现任何密钥。

## 配置到 MCP 客户端

在 Trae 的「设置 → MCP → 添加自定义 MCP」中粘贴下面这段（Claude Desktop 同理，写进 `claude_desktop_config.json` 的 `mcpServers`）：

```json
{
  "mcpServers": {
    "atomgit": {
      "command": "node",
      "args": ["/home/kermit/Workspace/RustWork/myterm/tools/atomgit-mcp/dist/index.js"]
    }
  }
}
```

需要在客户端里直接传变量而不是用 `.env.local` 时，再追加 `"env": { "ATOMGIT_TOKEN": "...", "ATOMGIT_OWNER": "...", "ATOMGIT_REPO": "mytermbuddy" }`。

Windows 下把 `args` 里的路径换成 `C:/.../tools/atomgit-mcp/dist/index.js` 这样的正斜杠形式，并确认 `node` 在 PATH 中（nvm 用户建议直接写 node.exe 的绝对路径）。

配好后在对话框里问「列出 atomgit 上的 release」，能返回数据即视为连通。

## 工具清单

| 工具 | 用途 |
| --- | --- |
| `list_tags` | 列出标签，确认版本号是否被占用 |
| `create_tag` | 在分支或提交上创建标签（`refs` 默认 `main`） |
| `delete_tag` | 删除标签，仅用于清理误发版本 |
| `list_releases` | 分页列出 Release |
| `get_release` | 按标签获取 Release 详情与附件列表 |
| `get_latest_release` | 获取最新 Release，无 Release 时返回 `null` |
| `create_release` | 创建 Release，`release_status` 可选 `latest` / `pre` |
| `update_release` | 更新标题、说明、发布状态；未传字段保持原值 |
| `upload_release_asset` | 上传单个本地文件为附件 |
| `download_release_asset` | 下载附件到本地，用于校验 |
| `delete_release_asset` | 按附件 ID 删除（注意不是文件名） |
| `publish_release` | 组合操作：确保标签 → 创建或更新 Release → 批量上传产物 |

## 典型发版流程

1. 推送代码与远端：

   ```bash
   git remote add atomgit https://atomgit.com/你的空间地址/mytermbuddy.git
   git push atomgit main
   ```

   克隆地址以仓库页面「Clone」弹窗给出的为准（SSH 场景需先在 AtomGit 配置 SSH 公钥）。标签可以让 MCP 自动创建，也可以手动 `git push atomgit --tags`。

2. 让 AI 调用一键发版：

   ```
   publish_release({
     tag_name: "v0.8.3",
     name: "MyTermBuddy 0.8.3",
     body: "本次更新说明……",
     release_status: "latest",
     files: [
       { path: "/home/kermit/Workspace/RustWork/myterm/target/release/bundle/nsis/MyTermBuddy_0.8.3_x64-setup.exe" }
     ]
   })
   ```

   返回 `steps`（执行轨迹）、`uploaded`（成功附件与字节数）、`errors`（失败明细）、`release`（最终 Release 详情）。

3. 首次发版建议先传 `release_status: "pre"` 验证链路，确认产物可下载后再改成 `latest`。

## 常见问题

| 现象 | 处理 |
| --- | --- |
| `缺少访问令牌` | 检查 MCP 配置的 `env.ATOMGIT_TOKEN`，改完重启 MCP |
| `HTTP 401 / 403` | 令牌过期或权限不足，重新生成并勾选仓库读写 |
| `HTTP 404` | 检查 `owner`/`repo` 拼写，以及仓库是否已推送到 AtomGit |
| 上传失败但 Release 已创建 | 用 `get_release` 查看已存在的附件，补传失败项即可，`publish_release` 可重复执行 |
| 标签已存在导致报错 | `publish_release` 会自动跳过；单独调 `create_tag` 时先 `list_tags` 确认 |
