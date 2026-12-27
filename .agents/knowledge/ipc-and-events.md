# IPC 与事件

## Command 约定

- 声明：`#[tauri::command]`，函数名即前端 `invoke` 名称；返回值统一 `Result<T, String>`，错误文本直接作为前端提示展示。
- 注册：全部集中在 `src/main.rs` 的 `tauri::generate_handler![...]`，按模块分组声明。新增 command 必须同时注册，否则前端调用报 `not found`。
- 参数名：Rust 参数使用 snake_case，前端 `invoke("name", { sessionId })` 自动按 Tauri 2 规则映射为 camelCase；含嵌套结构体的参数与返回值使用 `#[serde(rename_all = "camelCase")]`，前后端字段名严格一致。
- 执行模型：遵守规范「command 必须 sync」约束，handler 内不 `.await`；耗时或异步操作 `spawn` 到注入的 `Arc<Runtime>` 后台任务，handler 立即返回；handler 与后台 task 禁止 `.unwrap()`。
- 前端调用：组件与 store 直接 `import { invoke } from "@tauri-apps/api/core"` 并统一捕获错误；不引入中间封装层，新增调用沿用所在 store 的现有写法。

## Command 分组（按模块）

| 模块 | 命令 |
| --- | --- |
| `ai.rs` / `git_ai.rs` | `ai_chat`、`ai_test`、`ai_git_commit_message` |
| `session/mod.rs` | `create_session`、`create_ssh_session`、`list_sessions`、`close_session`、`write_session`、`handle_input`、`resize_session`、`clear_session`、`set_session_encoding`、`session_cwd`、`term_scroll`、`term_scroll_to`、`term_search_buffer`、`session_export_text`、`term_fetch_lines`、`credential_fill_password`、`add_host`、`remove_host`、`set_host_group`、`create_broadcast`、`close_broadcast`、`broadcast_command` |

- `credential_fill_password(sessionId, credentialId)`：密码提示候选采用。后端从 `credentials` 命名空间取回明文密码，拼 `\r` 写入会话 stdin；返回值与事件都不含密码（明文不出后端）。凭据 id 非法 / 密码为空 / 会话不存在或输入队列满时返回错误。

- `term_fetch_lines(sessionId, lineNos)`：折叠视图补齐当前快照窗口外的行。`lineNos` 为 1-based 绝对行号（与快照 `line_no` 同源），越界行静默忽略，单次上限 `TERM_FETCH_LINES_MAX = 4096`（超限返回错误）；返回 `TermLines { session_id, lines: [{ line_no, runs, wrapped, timestamp }] }`（`wrapped` 优先取 alacritty `Flags::WRAPLINE`；Windows 本机会话另以 ConPTY 满行推断补标，前端据此把自动折行链当一条逻辑行着色）。只读 Term grid、不改滚动/脏状态。

- `session_export_text(sessionId, path)`：终端右键「导出会话文字」用。后端在短锁内遍历完整 grid（历史 + 可见）拼 UTF-8 纯文本（跳过双宽字符占位格、裁行尾空白与整体尾部空行，不含 ANSI），释放锁后再写盘；写入走「同目录临时文件 + rename」，失败清理临时文件、不破坏同名旧文件。返回 `ExportTextResult { path, lines, bytes }` 供提示。前端保存对话框需 `dialog:allow-save` 权限。
| `session/local.rs` | `detect_local_shells`、`detect_local_shells_deep`、`enable_shell_enhancement` |
| `secrets.rs` | `secret_kv_get`、`secret_kv_set`、`secret_kv_remove`、`secret_kv_list`、`credential_list`、`credential_create`、`credential_delete`、`credential_get`、`credential_export_json`、`credential_export_save` |

- `credential_create(id, username, password)`：新建或按 id 覆盖已存凭据；覆盖时保留既有 `bindings` 与 `created_at`，供密码库二次编辑用户名 / 密码复用，避免主机引用与创建时间丢失。`credential_get(id)` 按需取回明文密码，仅编辑弹窗临时内存持有。
- `credential_export_json()` / `credential_export_save(path)`：按 JSON 格式（2 空格缩进）导出密码库，顶层数组按凭据名称（id）排序，每项 `{ name, username, password, hosts }`；`hosts` 收集绑定该凭据的 SSH 主机（未绑定为 `[]`），每个主机对象包含添加/编辑主机弹窗全部 19 个字段：`name`、`remark`、`group`、`address`、`port`、`username`、`hostType`、`authMethod`、`keyId`、`credentialId`、`password`、`keyData`、`keyPassphrase`、`defaultPath`、`x11Forwarding`、`x11Display`、`x11Cookie`、`icon`、`iconColor`（不含 `hostId`/`createdAt`）。后端一次读盘解密 `credentials` 与 `host_credentials` 两个命名空间，主机敏感字段经 `hosts::merge_secret_fields` 合并（与 `host_list` 同口径）；密码库为空返回空串；`credential_export_save` 在后端直接写用户选定文件，明文不落日志。前端保存对话框需 `dialog:allow-save` 权限。
| `key_manager.rs` | `key_generate`、`key_import`、`key_list`、`key_get`、`key_delete`、`key_push` |
| `config.rs` | `get_config`、`set_config`、`reset_config`、`get_data_dir`、`set_data_dir` |
| `hosts.rs` / `history.rs` / `quick_commands.rs` | `host_list`、`host_save`、`host_remove`、`host_set_group`、`host_export_json`、`host_export_save`；`history_list`、`history_frequent`、`history_add`、`history_clear`、`history_remove`、`history_remove_many`；`quick_command_list`、`quick_command_save` |

- `host_export_json()` / `host_export_save(path)`：按 JSON 格式（2 空格缩进）导出主机列表，顶层为扁平主机数组，顺序即 `list_records` 的分组 + 名称排序；每个元素是 `hosts::HostExport`（与密码库导出中的主机对象同一形态、同样 19 个字段，不含 `hostId`/`createdAt`），敏感字段经 `hosts::merge_secret_fields` 从 `host_credentials` 命名空间解密后填入。加密存储打不开时直接返回错误（不静默导出成没有密码的备份）；主机列表为空返回空串；明文不落日志。前端保存对话框需 `dialog:allow-save` 权限。
| `layout.rs` / `pinned.rs` | `get_ui_layout`、`set_ui_layout`；`get_pinned_connections`、`set_pinned_connections` |
| `sftp.rs` | `sftp_list`、`sftp_read`、`sftp_write`、`sftp_mkdir`、`sftp_remove`、`sftp_rename`、`sftp_cwd`、`sftp_path_exists`、`sftp_edit_open`、`sftp_edit_resolve`、`sftp_edit_close`、`sftp_edit_list` |
| `local_fs.rs` | `local_cwd`、`local_list`、`local_drives`、`local_read`、`local_write`、`local_mkdir`、`local_remove`、`local_rename`、`local_path_exists`、`local_open`（用系统默认程序打开本地文件 / 目录；支持 `~` / `~/...` 展开到默认 shell 目录，展开后仍拒绝 NUL、`..` 与根/盘符路径，不存在返回错误由前端只记控制台）、`fuzzy_cd_candidates`（cd 模糊匹配：返回唯一最佳 1 条或最高分并列组，≤9 条，由前端决定静默改写还是弹层选择）、`cd_dir_names`（按 shell 翻译 POSIX/UNC 路径后列出 cd 目标目录的子目录名；SSH 分支复用 `sftp_list`） |
| `completion/mod.rs` | `completion_complete(request)`（异步；入参 `{ sessionId, line, cursor, isRemote, hostId, shell, cwd, showHidden, requestId }`，返回 `CompletionResponse { requestId, sessionId, kind, candidates, commonPrefix, directComplete, source, degraded, loading, tokenStart, tokenEnd }`；远程缓存命中立即返回 `source=cache, loading=true`，未命中最多等 300ms 后 `source=fallback, degraded=true, loading=true`，回源结果经 `completion-updated` 推送）、`completion_record_usage(isRemote, hostId, kind, path)`（frecency 落库）、`completion_prefetch(isRemote, sessionId, hostId, path)`（cd 成功后后台预取远程目录一级子项） |
| `sftp_endpoint.rs` | `sftp_prepare`、`sftp_release`（文件穿梭的临时 SFTP 连接，`ep_` 前缀） |
| `dir_compare.rs` | `dir_compare_transfer_start`、`dir_compare_transfer_cancel`、`dir_compare_transfer_resolve` |
| `monitor.rs` | `monitor_snapshot`、`local_monitor_snapshot` |
| `shell_integration.rs` | `shell_integration_status`、`set_shell_integration`、`take_open_directory`、`show_system_context_menu`、`show_open_with_dialog` |
| `clipboard.rs` | `read_clipboard_text`、`write_clipboard_text` |
| `feedback.rs` | `feedback_submit`、`feedback_capture`、`feedback_read_image`、`feedback_records` |
| `update.rs` | `check_update` |
| `cursor_trace.rs` | `trace_batch`、`trace_event`、`dump_cursor_trace`、`cursor_trace_path` |

## 事件清单

事件名只使用字母、数字与 `-` / `:` / `_`（Tauri v2 禁止 `.`）。每个 `listen` 在组件或 store 卸载时成对 `unlisten`。

| 事件名 | 方向（模块） | 载荷 | 订阅方 |
| --- | --- | --- | --- |
| `session-output` | `session/local.rs`、`session/ssh.rs` | 终端游程快照（`clear_seq` 为清屏代次，每次真正清屏递增；行含 `line_no` / `runs` / `wrapped` / `timestamp`，`wrapped` 为折行 / ConPTY 满行推断标记） | `TerminalCanvas.vue` |
| `session-ended` | `session/local.rs`、`session/ssh.rs` | `sessionId` 字符串 | `App.vue`、`RootWarningOverlay.vue` |
| `session-list` | `session/mod.rs` | 主机与会话列表快照 | `sessionStore.ts` |
| `ssh-connect-error` | `session/ssh.rs` | `{ session_id, message }` | `App.vue` |
| `root-alert` | `session/ssh.rs` | root 会话告警载荷 | `RootWarningOverlay.vue` |
| `password-prompt` | `session/local.rs`、`session/ssh.rs` | `PasswordPrompt { session_id, prompt }`：`prompt` 为命中提示的光标行文本，空串表示提示结束；只在命中 / 文本变化 / 结束时推送 | `TerminalCanvas.vue` |
| `x11-server-missing` | `session/ssh.rs` | X Server 地址字符串 | `X11MissingDialog.vue` |
| `sftp-edit` | `sftp.rs` | `EditEvent`：`kind`（`synced` / `conflict` / `remote_changed` / `error` / `stopped`）、`watch_id`、`session_id`、`remote_path`、`file_name`、`message` | `SftpPanel.vue` |
| `ai-stream` | `ai.rs` | 流式对话增量（60ms 冲刷） | `aiStore.ts` |
| `dir-compare-transfer-progress` | `dir_compare.rs` | 传输进度：`path`/`bytes`/`total` 描述当前文件，`files`（已完成文件数）、`links`（已建软链数）、`active`（并行传输中的条目数）、`totalFiles`（已发现条目数，边展开边增长，直到生产者结束才是最终值）、`moved`（累计已写字节，用于折算速度）、`phase`（`file` 传输中 / `skip` 跳过 / `copied` 单条目完成；`done` 只表示整批任务结束，由前端在 done 事件后写入） | `dirCompareStore.ts` |
| `dir-compare-transfer-conflict` | `dir_compare.rs` | 冲突待决 | `dirCompareStore.ts` |
| `dir-compare-transfer-done` | `dir_compare.rs` | 传输完成：`files`（按字节复制的文件数）、`links`（原样重建的软链数）、`skipped`（悬空/成环链接、同名冲突等）、`bytes`、`cancelled`；三者分开统计，前端据此组合提示 | `dirCompareStore.ts` |
| `dir-compare-transfer-error` | `dir_compare.rs` | 传输失败 | `dirCompareStore.ts` |
| `open-directory` | `main.rs`（单实例转交） | 目录路径字符串 | `App.vue` |
| `update-available` | `update.rs` | `UpdateInfo` | `App.vue` |
| `completion-updated` | `completion/remote.rs` | `CompletionUpdate`：`requestId`、`sessionId`、`kind`、`candidates`、`commonPrefix`、`source`、`degraded`、`loading`、`tokenStart`、`tokenEnd`、`append`（true=追加分片，false=替换候选）；回源/超时后按首屏 + 分片流式推送，末片 `loading=false` | `TerminalCanvas.vue` |

## 新增或修改 IPC 的检查清单

1. Rust 侧命令加 `#[tauri::command]` 并在 `src/main.rs` 的 `invoke_handler` 注册；事件确认名称合法并说明载荷结构。
2. 前端 `invoke` / `listen` 的字段名、可选性与 Rust `Serialize` / `Deserialize` 结构体逐字段核对；返回 `Result` 时处理错误分支。
3. 用户可见文案走 i18n 中英两份（`frontend/src/lib/i18n/` 对应分片），不在组件里写死中文。
4. 确认是否涉及依赖注册表状态：`main.rs` 已注入 `SessionRegistry`、`SessionManager`、`EditWatchRegistry`、`DirCompareRegistry`、`XServerManager`、`PendingOpenDirectory`、`CompletionState`；新增长任务注册表按同一模式 `.manage(...)` 并在任务结束时自摘除。
5. 同步更新本文件的事件 / 命令表，并在 `AICHANGELOG.md` 置顶记录改动。
