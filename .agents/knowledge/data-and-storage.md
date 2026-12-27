# 数据与存储

## 数据目录解析

`config::resolve_data_dir(app)` 按以下优先级决定数据目录（配置文件、数据库、固定列表、加密机密共用同一目录）：

| 优先级 | 来源 | 判定条件 | 说明 |
| --- | --- | --- | --- |
| 1 | 便携（绿色）模式 | 可执行程序同级存在 `.config/` 目录；或兼容旧约定，同级存在 `config.yaml` | 设置页不可修改数据目录 |
| 2 | 自定义目录 | `app_config_dir/data-dir.txt` 记录了一个可用目录 | 设置页「系统集成 → 数据目录」写入，下次启动生效 |
| 3 | 默认目录 | 以上均不满足 | `~/.mytermbuddy` |

`data-dir.txt` 存放在 `app_config_dir` 而非数据目录，避免数据目录无法自记录。`set_data_dir` 只写记录文件，运行中不迁移数据。

## 数据文件清单

| 路径（相对数据目录） | 格式 | 写入方 | 内容 |
| --- | --- | --- | --- |
| `config.yaml` | YAML | `config.rs` | 应用配置；写临时文件再 rename，避免半截文件；字段全部 `#[serde(default)]` |
| `mytermbuddy.db` | SQLite | `db.rs` 共享连接 + `feedback.rs` | 业务数据，多表共存；旧文件名 `history.db` 首次打开前整体改名 |
| `secrets/secrets.bin` | 二进制密文 | `secrets.rs` | AES-256-GCM 加密的 JSON KV 映射 |
| `secrets/master.key` | 32 字节 | `secrets.rs` | 主密钥，与密文同目录保存 |
| `skills/` | Markdown | 用户维护 | AI 模式技能：`<技能名>/SKILL.md` 或 `<技能名>.md`，带 frontmatter `name` / `description` |
| `backup/data-<旧版本>-<时间戳>/` | 目录 | `config.rs` | 数据版本升级时归档的旧业务数据 |

1.0.0 起版本标记从独立的 `data.version` 文件并入 `mytermbuddy.db` 的 `PRAGMA user_version`（整数编码 `major*1_000_000 + minor*1_000 + patch`，0 视为旧库无标记），固定连接从 `pinned.json` 并入 `pinned_connections` 表；升级时旧文件随其它业务数据一并进入 `backup/`，无需迁移代码。
| `logs/` | 目录 | 日志/诊断 | 数据重置时保留 |
| `cursor-trace.log` | 文本 | `cursor_trace.rs` | 只在开启诊断并导出时写入 |

`secrets/` 的迁移兼容：0.9.0 起应用标识由 `com.myterm.app` 改为 `com.myterm.terminal`，`secrets.rs` 首次初始化时会把旧标识配置目录下的 `master.key` 与 `secrets.bin` 成对搬到当前数据目录，目标已存在 `secrets.bin` 时不覆盖。

## 数据版本升级

`main.rs` 在加载配置、打开数据库之前调用 `config::reset_data_if_outdated(app)`：

- 仅应用主版本（x）变化时触发；次版本（y）与补丁（z）变化沿用数据（各表 `ensure_schema` 会对旧库补列，配置文件有键迁移）。
- 业务数据（主机、历史、快速命令、固定连接、配置）移入 `backup/data-<旧版本>-<时间戳>/`，不直接删除。
- 版本标记存于 `mytermbuddy.db` 的 `PRAGMA user_version`，随业务库一并进入 `backup/`；`secrets/`、`logs/` 原地保留。
- 旧库 `user_version = 0`（含 ≤0.11.x 未写过该值的库）视为需要升级。

## SQLite 表归属

`db.rs::Db::open` 打开一次连接并由 `Mutex` 串行化访问，各模块在加载时自行建表：

| 表 | 模块 | 内容 |
| --- | --- | --- |
| `command_history` | `history.rs` | 命令历史：`command`、`session_id`、`shell`、`time`、`use_count`、`ai` 标记 |
| `hosts` | `hosts.rs` | 主机记录（旧库缺列时逐列 `ALTER TABLE` 补齐；含 SSH 默认进入路径 `default_path`） |
| `quick_command_groups` / `quick_commands` / `quick_command_meta` | `quick_commands.rs` | 快速命令分组、条目与元数据 |
| `ui_layout` | `layout.rs` | 单行界面布局快照（JSON） |
| `pinned_connections` | `pinned.rs` | 单行固定连接快照列表（JSON） |
| `completion_frecency` | `completion/frecency.rs` | 补全候选 frecency：`scope`（`local` / `remote:<host_id>`）、`kind`（`dir` / `file`）、`path`、`use_count`、`last_used`（毫秒时间戳），主键 `(scope, kind, path)`；读取时按次数 × 时间衰减实时算分 |
| `feedback_records` | `feedback.rs` | 本机反馈提交记录（`feedback.rs` 自行打开连接，取最近 50 条） |

降级策略：任一模块打开或建表失败时改用内存库（`Db::in_memory`），启动不阻塞，本次会话内功能可用、退出后数据不保留。

## 加密存储（`secrets.rs`）

- 算法：AES-256-GCM（`ring`），每条记录随机 12 字节 nonce，落盘格式 `nonce || ciphertext+tag`。
- 整体结构：`{ "<namespace>": { "<key>": <JSON Value> } }`，整份映射序列化后加密写入 `secrets.bin`。
- 命名空间：`credentials`（凭据对）、`keys`（SSH 私钥与元数据）、`known_hosts`、`ai`（AI API Key）等；前端通过 `secret_kv_*`、`credential_*`、`key_*` 命令访问。
- 读取失败或解密失败时按空映射处理并记日志；主密钥与 `secrets.bin` 必须成对存在，缺一导致无法解密。
- 日志与 IPC 禁止输出明文密码、私钥；前端只接收脱敏元数据，明文只在连接或使用瞬间按 id 取用。
- 密码库导出（`credential_export_json` / `credential_export_save`）按 JSON 格式输出：顶层数组按凭据名称排序，每项 `{ name, username, password, hosts }`，绑定 SSH 主机放入 `hosts`（含主机全部表单字段，主机自身敏感字段 `password`/`keyData`/`keyPassphrase`/`x11Cookie` 解密后一并导出；未绑定为 `[]`）；仅经用户二次确认与预览后交付剪贴板或所选 `.json` 文件，不额外落盘为应用内文件。
- 主机列表导出（`host_export_json` / `host_export_save`）输出扁平主机数组（按分组 + 名称排序，元素与密码库导出中的主机对象同形态、同样 19 个字段），`hosts` 表与加密 KV 都只是读取来源，不新增表 / 列 / 文件；同样只经预览弹窗交付剪贴板或所选 `.json` 文件。

## `config.yaml` 字段分组

顶层字段统一 camelCase（`#[serde(rename_all = "camelCase")]`，与前端 TS 一致），保存前做范围收敛：

| 分组 | 字段 |
| --- | --- |
| 外观与布局 | `theme`、`language`、`uiFontSize`、`terminalFontSize`、`showLineNumbers`、`showTimestamps`、`tabDoubleClickAction` |
| 终端行为 | `terminalFontSize`、`cursorStyle`、`cursorBlink`、`scrollbackLines`（默认 10000）、`copyTrimTrailing`、`copyOnSelect`、`confirmCloseRunning`、`followTerminalCwd`、`cdFuzzyMatch`、`shellEnhancement`、`suggestMode`（命令提示方式：`ghost` 默认行内幽灵 + 下拉候选同时展示 / `list` 仅候选列表 / `off` 关闭命令历史、目录、参数提示；非法值回落 `ghost`，不影响密码候选与 cd 并列目录选择）、``defaultShell`、`newTabInheritCwd`、`warnRoot`、`passwordPromptRules`（密码提示自定义正则列表，每行一条；空数组只用内置规则，会话启动时读取）、`contentHighlight`（内容高亮总开关，默认 true）、`contentHighlightRules`（内容高亮自定义规则 `{ pattern, color }` 列表，最多 32 条；颜色为色板名 `red`/`orange`/`yellow`/`green`/`cyan`/`blue`/`purple`/`pink` 或 `#rrggbb`，合法颜色在 sanitize 时转小写；非法正则前端忽略） |
| 连接 | `connectTimeoutSecs`、`keepaliveSecs` |
| 外部搜索 | `externalSearchUrl`（搜索引擎网址模板，`{q}` 为选中内容占位符；默认百度 `https://www.baidu.com/s?wd={q}`；空串或超过 1024 字符在 sanitize 时回落默认；是否 http(s) 且含 `{q}` 由前端判定，不合法时终端右键不显示「用 xxx 搜索」） |
| 效率功能 | `gitAiHintSeen` |
| 诊断与更新 | `enableDiagnostics`、`autoCheckUpdate` |
| AI | `ai.baseUrl`、`ai.model`、`ai.temperature`、`ai.maxTokens`、`ai.commitFormat`、`ai.commitIssue`；API Key 存于加密存储命名空间 `ai`，不写入 YAML |
| 快捷键 | `shortcuts.*`（见 `frontend-map.md` 与 `docs/KEYMAP.md`） |

加载时对旧默认值做定向迁移（字段仍等于旧默认值时才替换，用户自定义值保持不动）：子标签切换 `Ctrl+PgDn` / `Ctrl+PgUp` → `Ctrl+Right` / `Ctrl+Left`，打开设置 `Ctrl+,` → `Alt+,`。

## 前端本地存储

- 主题启动底色等轻量值通过 `theme/bootTheme.ts` 写入 `localStorage` / 启动脚本，避免启动闪色。
- 自定义终端标签颜色最近使用列表存 `localStorage`（最多 6 个）。
- 业务数据不写 `localStorage`，统一走 Rust 持久化。
