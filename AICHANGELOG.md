# AI 变更记录

本文件只保留最近 30 条记录（新条目置顶）。更早的记录按月归档在 `docs/changelog/`，内容零损失；需要查历史决策时先用下方「归档索引」定位月份，再只读那一个文件，不要整文件读取本文件。

## 2026-12-27 区分 SSH 面板的「密钥导入」与「密码导出」图标
- 背景 / 动机：两个按钮都用「托盘 + 箭头」造型（一个向下、一个向上），14px 下过于相似，容易点错。
- 关键改动点：`SshKeysPanel.vue` 密钥区块的「导入」改为「文件 + 向下箭头」（文档轮廓 + 折角 + 箭头入内），密码区块的「导出」改为「向上箭头 + 底线」，并移到「新建密码」右侧（与高频新建分开，减少误点）；两者形状不再对称，配合原有 tooltip 可一眼区分。
- 约束与权衡：仅改内联 SVG 路径，不动按钮布局、点击行为与交互逻辑；未引入图标库或新依赖；主机列表导出按钮的「托盘 + 向下箭头」与新导入图标也不再撞型。
- 知识同步：无（`frontend-map.md` 未描述到单个按钮图标粒度）。
- 验证：`vue-tsc` 零 error、`vite build` 通过。需实机确认：密钥区块导入按钮为文件图标、密码区块导出按钮为箭头 + 底线，二者在悬停显隐与禁用态（导出进行中）下均可辨认。

## 2026-12-27 终端右键「搜索」带入选中内容
- 背景 / 动机：选中终端内容后右键「搜索」只打开搜索面板，还需要手动粘贴一次；期望选中内容直接进搜索框并开始搜索。
- 关键改动点：`TerminalCanvas.vue` 把 `copySelection` 里拼选区的逻辑抽成 `selectedText()`（列选择 / 自动折行 / 折叠态规则不变，复制与搜索共用），复制改为「取文本 + 写剪贴板」；新增 `toSearchQuery`（去首尾空白、多行折成单空格——缓冲区搜索按行匹配，带换行必然搜不到）；`ctxSearch` 在打开面板前取选区文本，经 `requestPanelFocus("search", query)` 传入；`panelFocus.ts` 的请求结构与事件 detail 增加可选 `query`，`takePanelFocus` 返回 `{ focus, query? }`（CommandHistoryPanel 同步适配）；`SearchPanel.vue` 新增 `applyExternalQuery` 与带 detail 的聚焦处理，已挂载与异步挂载两条路径都能预填，预填直接赋给 `query` 由既有 150ms 防抖 watch 触发搜索。
- 约束与权衡：无选区时行为与原来完全一致（只聚焦不覆盖已有查询）；复用既有防抖搜索，不新增重搜入口；多行选区压成单空格是取舍（保留词序、不保留换行）；不改 IPC、存储、快捷键与菜单文案。
- 知识同步：`frontend-map.md` 补 `panelFocus.ts` 的 `query` 预填契约与 `SearchPanel.vue` 的预填路径。
- 验证：`vue-tsc` 零 error、`vite build` 通过。需实机确认：选中单行文本右键搜索 → 搜索框自动填入并出结果；未选中时右键搜索只聚焦、不覆盖已有查询；选中多行文本 → 以空格连接的短语进入搜索框；搜索面板未打开 / 已打开两种情形都能带入。

## 2026-12-27 子标签配色改为高对比方案（专用高饱和色板 + 铺满背景 + 自动前景）
- 背景 / 动机：上一版把标签色按 34% 掺进背景，配合原主题柔和色板，标签之间区分度不足；标签色的用途就是在标签条上快速区分会话，需要更强的对比。
- 关键改动点：`PaneView.vue` 新增标签专用色板 `TAG_SWATCHES`（红 / 橙 / 黄 / 绿 / 青 / 蓝 / 紫 / 粉 / 灰，高饱和、色相拉开）替换原先借用主题强调色的柔和色阶；新增 `srgbToLinear` 与 `tagForeground`，按标签色相对亮度（WCAG 阈值 0.179）自动取近黑 / 近白前景，写入 `--tab-tag-fg`；`tabStyle` 同时绑定颜色与前景，新增 `tabIconColor`（设色时图标跟随自动前景，避免纯色图标压在纯色背景上糊掉），`tabColor` 去掉已被覆盖的「自身颜色」分支；`tab-bar-shared.css` 背景掺色比例改为未选中 78%、悬停 90%、选中 100%（选中态纯色表示当前），关闭按钮颜色与悬停底也随自动前景。
- 约束与权衡：前景自动选色是为了让任意色值（含自定义取色）都保持可读，代价是设色标签的标题不再随主题的 fg/fg-muted 变化；未选中仍与标签栏底色混 22%，保留层次；色板改为标签专用后不再与主题强调色板共用（主题色板本身不动）；不改颜色存储格式与菜单交互。
- 知识同步：`frontend-map.md` 补 `PaneView` 标签色板与掺色比例、自动前景说明。
- 验证：`vue-tsc` 零 error、`vite build` 通过。需实机确认：不同标签设不同色后一眼可区分；未选中 / 悬停 / 选中三态层次清楚；黄色等亮色上标题为深色、蓝紫等暗色上为浅色；自定义取色（含纯黑 / 纯白）标题仍可读；清除颜色后恢复主题配色。

## 2026-12-27 修复子标签自定义颜色只染图标、不染标签背景
- 背景 / 动机：右键给子标签设颜色后只有前置图标变色，用户预期整块标签背景换色。根因是 `PaneView` 已把颜色写成 `--tab-tag-color` 变量，但 `tab-bar-shared.css` 从未消费它，只有图标用了内联 `color`。
- 关键改动点：`PaneView.vue` 的 `.t-tab` 增加 `has-tag-color` 类（`tabTagColor(tab) !== null` 时）；`tab-bar-shared.css` 新增三条规则，用 `color-mix` 把标签色掺进未选中 / 悬停 / 选中三态背景（34% / 42% / 30%）。
- 约束与权衡：不直接铺纯色——纯色会让标题在深 / 浅主题下都可能失去对比，掺色同时保住前景可读性；选中态底色与未选中底色不同，比例单独设定；色板悬停预览（`preview`）随背景上色即时可见；不改颜色存储、菜单与快捷键。
- 知识同步：无（`frontend-map.md` 对 `PaneView` 的「标签颜色色板」描述仍成立，未改结构或契约）。
- 验证：`vue-tsc` 零 error、`vite build` 通过。需实机确认：设色后整块标签背景变色；未选中 / 悬停 / 选中三态都能看出颜色且标题清晰；清除颜色后回到主题底色；浅色主题下同样可读。

## 2026-12-27 标题栏主机标签支持拖拽重排与右键关闭菜单
- 需求要点：标题栏主机标签页可左右拖拽调整顺序，并新增右键菜单「关闭 / 关闭其他标签页 / 关闭左侧标签页 / 关闭右侧标签页」；顺序仅本次运行期有效，关闭其他 / 左 / 右包含设置、欢迎、群发等视图标签。
- 关键改动点：`paneStore.ts` 新增 `hostTabOrder`（运行期顺序覆盖）与 `applyHostTabOrder`，`hostTabGroups` 在其后套用排序；新增 `moveHostTab(dragKey, targetKey, side)`（以当前渲染顺序重写顺序数组，未记录分组按自然顺序追加）与 `closeHostGroups(keys)`；`HostTabs.vue` 标签加 HTML5 拖拽（`draggable` 需 ≥2 个标签才开启，按鼠标落点左 / 右半边决定插入位置，来源标签半透明、目标用内阴影画 2px 插入线）、右键菜单（Teleport 到 body 避开标题栏窗口拖动区、按视口裁剪、Esc / 点击外部关闭）；菜单动作先 `activateHost` 被右键标签再批量关闭，欢迎标签不弹菜单（关掉会立即补回）；中英文案新增 `hostTabs.close` / `closeOthers` / `closeLeft` / `closeRight`。
- 约束与权衡：不持久化标签顺序（不改 layout / IPC / 存储，重启按会话顺序重新推导），无新依赖、无快捷键变更、无 Rust 改动；关闭分组统一走 `closeHostGroup`，终端 PTY 释放复用既有路径；`hostTabOrder` 里已关闭分组的残留 key 由排序时的存在性过滤忽略，无需额外清理。
- 知识同步：`frontend-map.md` 补 `TitleBar.vue` 主机标签交互与 `paneStore.ts` 顺序/批量关闭函数说明。
- 验证：`vue-tsc` 零 error、`vite build` 通过（本机无 `npm`，用随附 node 运行时执行）。需实机确认：AC1 拖动标签到另一标签右侧松手顺序改变且可连续调整；AC2 拖动中有插入线提示与来源半透明，拖到自身 / 空白处不改顺序；AC3 右键菜单四项、首 / 尾 / 唯一标签时对应项消失；AC4 「关闭」关掉该主机全部会话且 PTY 释放；AC5 「关闭其他」保留并激活目标标签、视图标签一并关闭；AC6 「关闭左侧 / 右侧」按标签条实际顺序生效；AC7 标签全关后回落到欢迎页；AC8 重启后顺序回到会话打开顺序；AC9 Esc / 点击外部关闭菜单且贴边不溢出。

## 2026-12-27 主机列表支持导出（JSON，含凭据明文）
- 需求要点：主机列表分区提供「导出」，把全部主机配置导出为 JSON 文件备份 / 迁移；按用户确认含密码、内联私钥、口令等凭据明文，格式为 JSON，入口放在主机列表标题栏。
- 关键改动点：`src/hosts.rs` 新增 `HostExport`（19 个 camelCase 表单字段，从 `secrets.rs` 迁入并改为 `pub(crate)`，密码库导出与本导出共用同一形态）、`format_host_export`（格式化 JSON，空列表返回空串）、`build_host_export`（`list_records` + `merge_secret_fields`，与 `host_list` 同口径，加密存储打不开时直接报错而非静默导出无密码备份）、命令 `host_export_json` / `host_export_save`；`src/secrets.rs` 删除本地 `HostExport` 与 `From` 实现、改引用上游；`src/main.rs` 注册两个命令；`frontend/src/stores/sessionStore.ts` 新增 `exportHostsJson` / `saveHostsExportJson`；`frontend/src/components/SessionPanel.vue` 主机列表标题栏加导出按钮（仅当存在远程 SSH 主机时显示，递归扫描分组树；只有本机 shell 条目不显示）+ 预览弹窗（明文警告、复制到剪贴板、保存为 `myterm-hosts.json`、关闭即清空预览）与底部瞬时提示；中英文案新增 9 个 `sessions.hostExport*` 键。
- 约束与权衡：不新增依赖（复用 `plugin-dialog` 保存对话框与 `write_clipboard_text`）、不改数据库表结构 / `config.yaml`、不加新快捷键、不做导入与导出口令加密；明文仅在预览弹窗内存驻留、关闭即清空且不落日志；导出范围比密码库导出更宽（全部主机、扁平数组、按分组 + 名称排序），两者字段形态保持一致以免日后漂移。
- 知识同步：`ipc-and-events.md` 补两个命令与 JSON 契约；`data-and-storage.md` 补主机列表导出说明；`frontend-map.md` 同步 `sessionStore.ts` 与 `SessionPanel.vue`。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings` 零告警；`cargo test hosts` 8 项、`cargo test secrets` 4 项通过（新增 `format_host_export_covers_all_fields_and_keeps_order`、`format_host_export_returns_empty_string_without_hosts`）；本机无 `npm`，改用随附 node 运行时执行 `node ./node_modules/vue-tsc/bin/vue-tsc.js`（零 error）与 `node ./node_modules/vite/bin/vite.js build`（通过）。需实机确认：AC1 点击主机列表标题栏导出按钮弹预览、标题与明文警告正确；AC2 数组长度等于主机总数、按分组 + 名称排序、19 个字段齐全；AC3 密码 / 内联私钥 / X11 cookie 分别落到 `password` / `keyData` / `x11Cookie`；AC4 保存默认名 `myterm-hosts.json` 且落盘可被 JSON 解析；AC5 复制内容与预览一致并提示条数；AC6 空列表只提示不弹窗；AC7 取消 / Esc / 点遮罩关闭后预览清空。

## 2026-12-27 删除「补全包含隐藏文件」设置项
- 需求要点：隐藏条目改由「末段是否以 `.` 开头」决定后，该开关只剩「空参是否列点目录」这点边际作用，按用户判断删除，不再提供无意义的配置项。
- 关键改动点：`src/config.rs` 删除 `suggest_hidden_files` 字段、默认值、注释模板行与格式化参数（旧 `config.yaml` 里的 `suggestHiddenFiles` 键按未知字段忽略，加载不报错、保存后不再写回）；`src/completion/mod.rs` 删除 `CompletionRequest.show_hidden` 与 `FallbackQuery.show_hidden`，兜底筛选改为 `include_hidden(query.query)`；`remote.rs` 的 `RankParams` 去掉该字段，排名统一用 `include_hidden(&params.query)`；`matcher::include_hidden(query)` 只按末段判定；前端删除 `configStore` 字段与默认值、`SettingsPage.vue` 设置行、中英文 i18n 两对键、`TerminalCanvas` 请求体的 `showHidden` 与 `CompletionRequest` 类型声明；`config.rs` 的模板断言同步删掉该行。
- 约束与权衡：IPC 字段直接删除、不留兼容层（前后端同版本自洽）；`rank_entries` 的 `show_hidden` 形参保留为底层通用过滤开关，取值统一由 `include_hidden` 决定；不改 `suggestMode`、排序与 frecency 记录。
- 知识同步：`data-and-storage.md` 去掉该字段；`architecture.md`、`frontend-map.md` 的隐藏判定描述改为「只看末段是否以 `.` 开头，无设置开关」。
- 验证：`cargo clippy --all-targets --all-features -- -D warnings` 零告警；`cargo test completion` 13 项通过（含 `include_hidden_follows_dot_prefix`）；`vue-tsc` + `vite build` 通过。需实机确认：AC1 设置页不再出现该项；AC2 带 `suggestHiddenFiles` 的旧 `config.yaml` 能正常加载、保存后键消失；AC3 `cd .c` 仍提示隐藏条目（本地 + SSH）；AC4 `cd ` 不含隐藏条目。

## 2026-12-27 cd 补全按末段是否以 `.` 开头纳入隐藏条目（本地 / SSH 一致）
- 需求要点：设置关闭时，只要输入的末段以 `.` 开头也要能补出点目录（`cd .co`、`cd ~/config/.`）；空参与普通前缀仍只列非隐藏条目，避免 `cd ` 的候选被 `.cache`、`.config` 挤占；本地与 SSH 远程一致；不影响回车执行与历史。
- 关键改动点：`src/completion/matcher.rs` 新增纯函数 `include_hidden(configured, query)`（设置开关打开，或末段以 `.` 开头即纳入）；`local.rs` 调用 `rank_entries` 与 `remote.rs` 构造 `RankParams.show_hidden` 时统一调用它（远程排名与 frecency 兜底共用同一取值）；`frontend/src/lib/i18n.ts` 中英文设置项描述补「末段以 `.` 开头仍会提示」；`matcher.rs` 新增单测 `include_hidden_needs_setting_or_dot_prefix`。
- 约束与权衡：IPC 字段结构未变，只扩展 `show_hidden` 的取值来源；不改 `cd .` / `cd ..` 的前端跳过逻辑、不改排序与 frecency 记录、不改设置默认值。
- 知识同步：`data-and-storage.md` 的 `suggestHiddenFiles` 字段含义、`architecture.md` 的 `completion/matcher.rs` 职责、`frontend-map.md` 的补全交互描述。
- 验证：`cargo test completion::matcher` 7 项通过（含新增 1 项）；`cargo clippy --all-targets --all-features -- -D warnings` 零告警；`vue-tsc` + `vite build` 通过。需实机确认：AC1 `cd .co` + Tab 出现 `.cargo/`、`.config/` 一类候选；AC2 `cd ~/config/.` 列出该目录下隐藏条目；AC3 `cd `、`cd Work` 不含 `.` 开头条目；AC4 设置打开「补全包含隐藏文件」后 `cd ` 含隐藏条目；AC5 SSH 会话重复 AC1 现象一致。

## 2026-12-27 Tab 采用目录候选后续接下一层补全（本地 / SSH 一致）
- 需求要点：`cd Workspace` 按 Tab 补成 `cd Workspace/` 后，浮层立刻列出该目录下的子目录候选，不再需要再敲一个字符才重新提示；本地与 SSH 远程表现一致；不按键不自动补 `/`；Esc / Alt+H 的关闭态语义与 Alt+Enter「采用并执行」不变。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 的 `acceptItem` 拆出续接分支——候选来自补全引擎、是目录且替换后的行以 `/` 结尾时，先清空上一层候选（防止防抖窗口内再按 Tab 用旧 token 区间重复采纳），再调用 `refreshSuggest()` 按新输入行重新请求；请求要等 150ms 防抖才发出，故先把 `engineActive`/`engineLoading` 挂上并 `updateHintPos()`，避免浮层整段消失再出现。历史命令、文件候选与 `acceptAndSubmitSuggest`（Alt+Enter / Alt+N）仍走 `dismissSuggest("accept")` 收起。后端与 IPC 未改，远程复用同一 `completion_complete` 链路。
- 约束与权衡：不改后端引擎、不改候选来源合并与排序、不新增快捷键（沿用 Tab / →）、不触碰 16ms 渲染热路径；续接后仍不进「关闭态」，Enter 依旧原样透传给 shell，不受候选列表拦截；目录为空时沿用既有「无候选」空态。
- 知识同步：`.agents/knowledge/frontend-map.md` 的 `TerminalCanvas` 补全交互描述补「采用目录候选后续接下一层、历史与文件候选仍收起」。
- 验证：本机无 `npm`，改用随附 node 运行时执行 `node ./node_modules/vue-tsc/bin/vue-tsc.js`（零 error）与 `node ./node_modules/vite/bin/vite.js build`（构建通过）；Rust 未改动。需实机确认：AC1 `cd Workspace` + Tab → 行变 `cd Workspace/` 并列出 GoWork/、PythonWork/、RustWork/、ShellWork/；AC2 接着 ↓ 选中并 → 采用后行变 `cd Workspace/PythonWork/`；AC3 进入无子目录的目录按 Tab 采纳后显示「无候选」且不残留旧候选；AC4 采用历史候选（`ls` → `ls -la`）后浮层照旧收起；AC5 目录候选按 Alt+Enter 采用并执行正常、无二次弹层；AC6 SSH 远程会话同上；AC7 Enter 提交与历史登记不回归。

## 2026-12-26 新增场景感知智能提示：本地/远程目录文件补全（fish 风格）
- 需求要点：覆盖本地与 SSH 远程的命令行上下文补全；`cd` 补目录，其它命令路径参数补文件+目录；fish 风格 ghost text + 下拉候选；远程需缓存秒回、SFTP 回源、超时降级与 cd 后预取；确认键位为「候选可见时 Tab 接管（公共前缀/采用），无候选透传 shell，Enter 保持提交」；ghost 模式同时展示幽灵与候选菜单；新增 `lru` 依赖；复用会话 russh 连接 + 常驻 SFTP 会话。
- 关键改动点：新增 `src/completion/{mod,matcher,frecency,local,remote}.rs`（`Completer` trait + 命令→补全器注册表；统一 `CompletionRequest/Response/Update`；matcher 路径拆解、前缀/子串/子序列/Levenshtein 排序、隐藏过滤与公共前缀；frecency 表 `completion_frecency` 持久化；远程按 `host_id:path` 的 `lru` 256 容量 + 30s TTL 缓存，复用会话 russh Handle 的常驻 SFTP 会话，缓存命中秒回 + 后台回源、未命中 300ms 超时 frecency 兜底、首屏 30 + 分片流式 `completion-updated`，cd 成功 `completion_prefetch` 预取一级子项）；`main.rs` 注入 `CompletionState` 并注册 3 个命令；`local_fs.rs` 暴露 `list_dir`/`cd_list_path`；`config.rs`/`configStore.ts`/`SettingsPage.vue`/i18n 新增 `suggestHiddenFiles` 并更新 `suggestMode` 说明；`TerminalCanvas.vue` 接入 150ms 防抖、requestId 竞态过滤、事件合并、候选图标/加载/空态、公共前缀与 Tab 接管、采纳记录 frecency、cd 后预取；`nerdIcons.ts` 新增 folder/file 图标；`docs/KEYMAP.md` 同步键位。
- 约束与权衡：新增 `lru = "0.16"`（纯 Rust 轻量库，替代更重的 moka）；不改动既有 `sftp_list` 文件管理通道，补全使用独立常驻 SFTP 会话；不改命令历史/密码提示/AI 模式/模糊 cd 逻辑；补全全部异步，不进入 16ms 渲染热路径；远端超时只取消等待不取消在途 SFTP 请求，失败摘除会话并重试一次；frecency 读时按次数 × 时间衰减实时算分。
- 知识同步：`architecture.md` 补 `completion/` 模块与远程缓存/会话池设计；`data-and-storage.md` 补 `completion_frecency` 表与 `suggestHiddenFiles`/`suggestMode` 说明；`ipc-and-events.md` 补 3 个命令与 `completion-updated` 事件及 `CompletionState` 注入；`frontend-map.md` 同步 TerminalCanvas 补全交互与前端类型；`docs/KEYMAP.md` 更新 Tab 接管与 ghost 模式。
- 验证：`cargo fmt -- --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test`（含 completion 12 项单测：matcher 6 / frecency 2 / mod 4）、`npm --prefix ./frontend run build` 全通过。需实机确认：AC1 本地 `cd /us` 出现 `/usr` 候选与幽灵；AC2 SSH `cd /us` 缓存命中秒回、回源事件刷新不闪烁；AC3 连续补全复用同一 SFTP 会话（日志/连接数）；AC4 远端 >300ms 降级显示历史并最终刷新；AC5 多次采用目录后重启仍排前；AC6 隐藏文件开关、Levenshtein 纠错、单候选直接补全、公共前缀生效；AC7 快速输入无旧结果覆盖、加载/空态可见；AC8 ↑↓/Tab/Esc/→ 与无候选 Tab 透传 shell 正常。

## 2026-12-26 密码库导出改为按凭据分组的 JSON 格式
- 背景/动机：v0.11.0 的密码库导出为兼容 XTerminal 的 `key=value` 文本，只含主机地址/端口/用户名/标题/备注，无法完整备份主机配置与敏感字段；用户要求改为 JSON，并包含添加主机时可填选的全部字段。
- 关键改动点：`src/secrets.rs` 移除 `xt_value` / `xt_line` / `format_xterminal_export` 与 `credential_export_xterminal`，新增 `HostExport`（19 个 camelCase 字段：`name`/`remark`/`group`/`address`/`port`/`username`/`hostType`/`authMethod`/`keyId`/`credentialId`/`password`/`keyData`/`keyPassphrase`/`defaultPath`/`x11Forwarding`/`x11Display`/`x11Cookie`/`icon`/`iconColor`）、`CredentialExport`（`name`/`username`/`password`/`hosts`）与 `format_json_export` / `build_json_export`，顶层数组按凭据名称排序，绑定 SSH 主机归入 `hosts`（未绑定为 `[]`），密码库为空返回空串，`credential_export_save` 落盘同一份 2 空格缩进 JSON；`build_json_export` 一次读盘解密 `credentials` 与 `host_credentials` 两个命名空间；`src/hosts.rs` 抽出 `pub(crate) merge_secret_fields` 供 `host_list` 与导出共用并公开 `HOST_SECRET_NS`；`src/main.rs` 注册 `credential_export_json`；`frontend/src/stores/sshKeysStore.ts` 改 `exportJson` / `saveExportJson`；`frontend/src/components/SshKeysPanel.vue` 保存对话框改默认名 `myterm-passwords.json` 与 `json` 过滤器，复制条数改按 JSON 顶层凭据项计数；中英文案去掉 XTerminal 表述并补明文警告涵盖私钥等敏感凭据；新增 3 项单测覆盖主机全字段/分组/未绑定、特殊字符转义与空库。
- 约束与权衡：无新增依赖（复用 `serde_json`）；不改数据库结构、凭据与主机存储/绑定逻辑，不新增 JSON 导入；导出含凭据与主机敏感字段明文，仍仅经弹窗二次确认与预览后交付剪贴板或所选文件，不写日志、不额外落盘为应用内文件；非 SSH 主机即使带 `credentialId` 也不计入绑定主机，`icon` 未设置时输出 `null`；`hostId`/`createdAt` 等非表单字段不导出。
- 知识同步：`.agents/knowledge/ipc-and-events.md` 更新命令清单与 JSON 导出契约；`.agents/knowledge/data-and-storage.md` 更新密码库导出说明；`.agents/knowledge/frontend-map.md` 同步 `sshKeysStore.ts` 与 `SshKeysPanel.vue` 职责。
- 验证：`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`（零 warning）、`cargo test --no-default-features`（含新增 3 项 `secrets` 单测，166 passed / 3 ignored）、`npm --prefix ./frontend run build`（vue-tsc 零 error）、`rustfmt --check` 通过。需实机确认：AC1 预览为合法 JSON 数组且按凭据名称排序；AC2 绑定一个/多个主机的凭据归入同一项且 19 个字段与主机配置及解密敏感值一致；AC3 未绑定凭据 `hosts` 为 `[]`；AC4 特殊字符解析后还原原值；AC5 复制内容与预览一致、保存默认名 `myterm-passwords.json` 且落盘可被 JSON 解析；AC6 空密码库仅提示且不开预览、关闭弹窗清空预览；AC7 中英文案无 XTerminal 表述、密码增删改与主机绑定不回归。

## 2026-12-26 终端右键新增「导出会话文字」
- 背景/动机：需要把某个会话的全部输出（含已滚出屏幕的历史）落到本地文件，便于留档、分享与离线检索；此前只能靠选区复制，拿到的只是可见屏。
- 关键改动点：`src/terminal/mod.rs` 新增 `build_export_text`（历史 + 可见逐行拼 UTF-8，跳过双宽占位格、裁行尾空白与整体尾部空行，直接拼进一个 String，避免逐行建 String 再 join 的二次拷贝）；`src/session/mod.rs` 新增注册表方法 `export_text`（短锁读 grid、锁外写盘）、命令 `session_export_text(sessionId, path)` 与返回体 `ExportTextResult { path, lines, bytes }`，写入走「同目录临时文件 + rename」，失败清理临时文件、不破坏同名旧文件；`src/main.rs` 注册命令；`frontend/src/components/TerminalCanvas.vue` 右键菜单在「搜索」后新增「导出会话文字…」，弹 `saveFileDialog`（默认名 `myterm-<会话名>-<时间戳>.txt`，txt 过滤器），取消不建文件不提示，成功/失败用左下角终端内轻提示展示；`zh-terminal.ts` / `en-terminal.ts` 补三组文案。
- 约束与权衡：无新增依赖（复用 `@tauri-apps/plugin-dialog` 与既有 `dialog:allow-save` 权限）；导出是点击触发的冷路径，允许一次性构建完整字符串，持锁范围与搜索面板 `term_search_buffer` 同口径（超大 scrollback 导出时该会话推送会短暂延后）；纯文本不带 ANSI 与行号（用户确认），不做仅可见屏、不做分卷；无新增快捷键。
- 知识同步：`ipc-and-events.md` 补 `session_export_text` 契约（返回体、原子写、权限）；`frontend-map.md` 的 `TerminalCanvas` 右键菜单补导出入口。
- 验证：`cargo check` 与 `cargo clippy --all-targets --all-features -- -D warnings` 通过；本环境无 Node，`npm --prefix ./frontend run build` 未执行，需有 Node 的环境补跑。需实机确认：AC1 右键出现该项、弹保存对话框且默认名带会话名与时间；AC2 导出文件为 UTF-8 纯文本、含已滚出屏幕的历史、无 ANSI 与行尾空格、无整体尾部空行；AC3 取消不建文件不报错；AC4 目录不可写 / 会话不存在时显示失败提示且无半成品文件；AC5 SSH 会话导出的是远端会话内容、文件存本机；AC6 原有右键项、诊断项显隐与快捷键不回归。

## 2026-12-26 光标诊断入口在未开启诊断时隐藏
- 背景/动机：终端右键菜单的「标记光标异常 / 导出光标诊断日志」常驻显示，但诊断开关默认关闭、此时前后端都不收集事件，点导出只会得到带说明的空文件，容易被误认为功能坏了。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 右键菜单把这两项连同上方分隔线包进 `v-if="cfg.config.enableDiagnostics"`，关闭诊断时整块不渲染；`frontend/src/lib/i18n.ts` 的诊断设置项说明补一句「开启后右键菜单才会出现这两项」。
- 约束与权衡：只改入口显隐，不动采集开关、环形缓冲与导出逻辑；显隐取自已加载的配置，运行时切换后下次打开菜单即生效，无需重启。
- 知识同步：无结构与接口变化，`.agents/knowledge/` 无需更新。
- 验证：本环境无 Node，未执行 `npm --prefix ./frontend run build`，需装有 Node 的环境补跑（vue-tsc 零 error 门槛）。需实机确认：AC1 诊断关闭时右键菜单既无这两项也无多余分隔线；AC2 设置里开启后菜单立即出现，标记与导出仍正常。

## 2026-12-26 修复文件面板跟踪路径错乱与「重新定位」失效（DEF-70）
- 背景/动机：用户反馈文件管理面板的跟踪路径有时变成一个错误路径，随后列不出文件，点「重新定位」也拿不回当前目录的内容。审读确认是 cd 跟踪链路多个缺陷叠加，不是单点。
- 根因：① `advanceCdBase` 只按字面拼接 cd 参数、不校验目录是否存在，`cd 不存在的目录` 也把 `sessionCwd` 推进到不存在的路径；② 跟随事件发的是用户敲的原始参数，面板按自己的 `currentPath` 二次解析，面板被手动导航过时必然算错，并把错值回写覆盖终端侧正确值；③ `syncWithActiveTab` 无条件采信记忆目录，列目录失败不回退，面板卡在空列表；④ `locateToTerminalCwd` 在「目标与当前目录相同」或无跟踪值时提前 return，一次列目录请求都不发；⑤ Git Bash / WSL 的路径改写（`/c/x`→`C:/x`、`/mnt/x` 丢弃）未按平台收口，Linux 上 `cd /mnt/...` 不跟随且基准被清空。另外 `resolveCdBase` 读进程 cwd 的 IPC 可能晚于 shell 执行 cd，拿到「切换后」目录再套相对目标会拼出双份路径，这解释了「有时候」才发作。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 新增 `cdDirExists`（SSH 走 `sftp_path_exists`、本地走 `local_path_exists`），`advanceCdBase` 改 async 并在提交前校验存在性，只把已校验的绝对目录写进 `sessionCwd` / `pendingCwdTarget` / 跟随事件；盘符与 `/mnt` 改写加 `IS_WIN` 限制；`submitOriginal` / `cancelCdChoice` 里重复的 `advanceCdBase` 合并进 `commitHistoryLine(target)`。`frontend/src/components/SftpPanel.vue` 新增 `IS_WIN`；`syncWithActiveTab` 列目录失败且路径不是起始目录时回退起始目录，本机非 Windows shell 也现查 `session_cwd`；`locateToTerminalCwd` 重写为「进程 cwd → pending → 跟踪值 → 当前目录」逐级尝试，成功必列目录、全部不可访问时回退起始目录并提示；`onSessionCwd` 目标等于当前目录时只清待处理记录，不重复列目录。
- 约束与权衡：每次 cd 多一次轻量 stat IPC（`local_path_exists` / `sftp_path_exists`，SSH 需开一次 SFTP 通道，cd 属低频操作）；WSL 的 Linux 路径无法用 Win32 stat 判定，跳过校验维持原推算口径；IPC 异常时放行校验，不因一次查询失败丢跟踪；面板列目录语义、快捷键与存储均未改动。
- 知识同步：`.agents/knowledge/defects.md` 登记 DEF-70（根因、落点、验收、验证）；`architecture.md` 的 cd 跟踪链路与 `frontend-map.md` 的 SftpPanel 职责同步。
- 验证：本环境无 Node，`npm --prefix ./frontend run build` 未执行，需在装有 Node 的环境补跑（vue-tsc 零 error 门槛）；无 Rust 改动。需实机确认：AC1 `cd 不存在目录` 后切 tab 往返面板仍正常列出内容；AC2 面板手动导航后终端 `cd` 跟随到终端真实目录；AC3 面板停在不可访问路径时点「重新定位」能重新列出内容；AC4 Linux 下 `cd /mnt/...` 与 `cd /a` 行为正常；AC5 Windows Git Bash / WSL 与 SSH 跟随不回归。

## 2026-12-26 修复新建会话未复用上一个标签目录（DEF-69）
- 背景：用户实机反馈点「+」、双击标签栏空白、双击 tab 标题新建的会话都没有进入上一个标签的目录。排查发现三处独立原因叠加。
- 根因：① `resolveLiveCwd` 只对 PEB 类 shell（cmd / powershell / pwsh）现查 `session_cwd`；unix 本地 shell 是 PTY 子进程，`/proc/<pid>/cwd` 本就是真值源，却被白名单排除，没有前端 cd 跟踪值时直接返回空串 → 回家目录；② 双击 tab 走 `openHostNewTab`，此前完全不传起始目录；③ 双击标签栏空白硬编码 `cwdOverride = null`（设计为家目录）。
- 关键改动点：`frontend/src/stores/paneStore.ts` `resolveLiveCwd` 改为本地会话一律现查 `session_cwd`：unix 直接采用、Windows 保留「PEB 白名单 + `CWD_TRACK_STALE_MS`」取舍（Git Bash / WSL 仍以跟踪值优先），并新增 `IS_WINDOWS` 平台判定；`frontend/src/components/PaneView.vue` 中双击标签栏空白与「+」统一走 `resolveLiveCwd`（只保留标题语义差异），`onTabTitleDblClick` 先解析该 tab 当前目录再 `openHostNewTab(host, cwd)`；`frontend/src/stores/sessionStore.ts` `openHostNewTab` 增加可选 `cwdOverride`（覆写 > 主机记忆 > 后端默认路径）。
- 约束与权衡：SSH 远端 cwd 仍无法现查，只用 cd 跟踪值；双击标签栏空白由「始终回家目录」改为与「+」同口径，设置项说明同步更新（`config.rs` 注释、`configStore.ts`、`i18n.ts` 中英）；「右键复制标签页」语义保持沿用创建时目录不变；无 IPC / 存储 / 依赖变更。嵌套 ssh 后额外清主机记忆（`clearHostCwd`），避免内层路径污染外层主机的新会话目录。
- 知识同步：`.agents/knowledge/defects.md` 登记 DEF-69（含根因、落点、验收、平台适配核对）；`architecture.md`「新会话起始目录」补 unix 现查口径与双击空白行为；`frontend-map.md` 的 `paneStore` / `sessionStore` 行同步。
- 验证：Rust 侧仅注释改动，无逻辑变更；`npm --prefix ./frontend run build` 本环境无 Node 无法执行，需在装有 Node 的环境执行。需实机确认：AC1 Linux bash 换目录后点「+」进同一目录；AC2 双击 tab 标题进同一目录；AC3 双击标签栏空白进同一目录；AC4 关闭 `newTabInheritCwd` 后三者回退旧行为；AC5 Windows Git Bash `cd` 后新建仍进 cd 目录；AC6 SSH 主机仍为「跟踪值 > 默认进入路径 > 登录目录」。

## 2026-12-26 新建会话自动继承同一主机的上次目录
- 需求要点：同一主机再开新会话时不再回到家目录/登录目录，而是进入该主机上次所在的目录；优先级为「上次目录 > 主机默认进入路径 > 登录默认目录」，显式指定目录的入口（文件面板「在新标签打开」、资源管理器右键打开）不受影响。
- 关键改动点：`frontend/src/stores/termRegistry.ts` 新增运行期 `hostCwd` 映射与 `getHostCwd`，`setSessionCwd` 增加可选 `hostId` 参数并顺带刷新该主机最近目录（与按会话的 `sessionCwd` 分离，tab 卸载不清、随进程结束失效）；`TerminalCanvas.vue` `advanceCdBase` 两处与 `pinnedStore.ts` PEB cwd 轮询补传 `hostId`；`paneStore.ts` `openDefaultTerminal` 与 `sessionStore.ts` `openHostNewTab` 取 `getHostCwd` 作为 `cwd` 传给 `create_session` / `create_ssh_session`（SSH 仅接受 POSIX 绝对路径，其余丢弃交给 `default_path` 兜底），并复用设置项 `newTabInheritCwd` 作为总开关；`i18n.ts` 该设置项说明改为覆盖全部新建入口。
- 约束与权衡：仅运行期记忆，不新增 SQLite 字段 / IPC / 依赖；本地 `cwd` 由 `create_session` 做 `is_dir` 校验，目录已删除时自动回退默认目录，不会导致新会话启动失败；SSH 目录只能来自前端 cd 跟踪与 PEB 轮询，TUI 内或脚本中切换目录可能滞后；复用既有 `newTabInheritCwd` 开关，避免新增第二个同类配置。
- 知识同步：`.agents/knowledge/architecture.md` 补「新会话起始目录」优先级数据流；`.agents/knowledge/frontend-map.md` 同步 `termRegistry` 的 `hostCwd`、`paneStore` / `sessionStore` 的继承职责；其余知识篇目无变更。
- 验证：`cargo check` 无 Rust 改动不涉及；前端 `npm --prefix ./frontend run build` 需在装有 Node 的环境执行（本次改动仅前端 TS/Vue）。需实机确认：AC1 SSH 主机 A 会话 `cd /var/log` 后关闭该 tab，双击 A 新开会话自动停在该目录；AC2 本地 Git Bash 会话 cd 后 Alt+N 新开会话落在该目录；AC3 无记录且配置了默认进入路径时进默认路径、路径无效时提示并停在登录目录；AC4 无记录且未配默认路径时进家目录/登录目录；AC5 文件面板「在新标签打开」与资源管理器右键仍用显式目录；AC6「+」、右键复制标签页与不同主机之间互不影响，关闭 `newTabInheritCwd` 后不再继承。

## 2026-12-25 新增/编辑主机弹窗改为两列紧凑排布
- 需求要点：主机弹窗字段较多且新增默认进入路径后行数过长，改为多列并排以降低纵向高度，所有字段仍一眼可见、无需切换标签或展开。
- 关键改动点：`frontend/src/components/NewHostDialog.vue` 弹窗宽度 440px→620px（带 `max-width` 防窄屏溢出），`.host-form` 改为两列 CSS Grid：IP+端口、用户名+主机名、分组+备注并排；认证、默认路径、X11 块、图标、颜色占整行；X11 明细展开后 DISPLAY 与 Cookie 亦并排。字段顺序与保存/回填逻辑不变。
- 约束与权衡：纯前端布局重构，不改主机数据模型、IPC 契约与快捷键；认证下拉、凭据条/下拉、分组下拉、图标网格、色板与 X11 折叠交互保持原样。
- 知识同步：`.agents/knowledge/frontend-map.md` 同步 `NewHostDialog.vue` 排布说明；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC7 新增/编辑各字段标签与输入正确对应、保存回填、密码/密钥切换、凭据下拉、分组下拉、图标/颜色与 X11 折叠区不回归，且弹窗在常见分辨率下无需滚动或仅少量滚动。

## 2026-12-25 主机支持配置 SSH 默认进入路径
- 需求要点：新增/编辑 SSH 主机可设置「默认进入路径」（绝对路径或 `~` 开头），连接成功后自动 `cd` 到该目录；路径不可达时给出终端提示并保留登录目录，显式 `cwd` 优先；仅 SSH 生效。
- 关键改动点：`src/hosts.rs` `hosts` 表新增 `default_path` 列与幂等迁移、`HostRecord.default_path`、读写/校验及 `default_path_for_conn` / `default_path_for_host`；`src/session/mod.rs` 在 `create_ssh_session` 按 `host_id` 直查默认路径注入 `SshConnectParams.default_path`（IPC 参数不变、所有 SSH 入口统一生效）；`src/session/ssh.rs` 抽出 `build_startup_cd_command` 做 POSIX 单引号转义、`~`→`$HOME` 展开、控制字符拒绝与失败提示；`frontend/src/stores/sessionStore.ts` 与 `NewHostDialog.vue` 增字段回填与保存，中英文案同步。
- 约束与权衡：不改动 `create_ssh_session` 的 20 个参数，避免扩散到固定连接恢复 / 文件面板新标签 / 群发会话等所有调用点；远端假定 POSIX shell；命令仅连接建立时一次性写入，不触达 16ms 热路径；SQL 参数化、路径转义防注入。
- 知识同步：`.agents/knowledge/data-and-storage.md` 补 `hosts.default_path` 说明；`.agents/knowledge/architecture.md` 补「SSH 启动目录」数据流；其余知识篇目无变更。
- 验证：`cargo fmt --all -- --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test --no-default-features`（含新增 `hosts::tests::default_path_query_and_legacy_column_migration`、`ssh::tests::startup_cd_command_escapes_and_expands_tilde`）、`npm --prefix ./frontend run build` 全通过。需实机确认：AC1 新增/编辑回填与重启保留；AC2 有效路径（含 `~`、空格）登录后 `pwd` 一致；AC3 无效路径有 `[MyTerm]` 提示且停在登录目录；AC4 文件面板「在新标签打开」显式 cwd 优先；AC5 本地主机与空路径不注入 cd；AC6 危险字符不注入。

## 2026-12-25 修复 DEF-68：自定义快捷键占用 shell 保留控制键时缺少冲突提示
- 背景/动机：应用快捷键优先于终端字节透传，用户把 `copy` 配成 `Ctrl+C`（或 `closeTab` 配成 `Ctrl+D`）时对应控制字节永不写入 PTY，而既有冲突检测只覆盖应用内重复绑定，设置页没有任何警告。
- 关键改动点：`frontend/src/lib/shortcutConflicts.ts` 新增 `SHELL_RESERVED_ID` / `SHELL_RESERVED_COMBOS`（`Ctrl+A/C/D/E/F/G/H/I/J/K/M/N/O/P/R/S/T/U/X/Y/Z/_`，排除默认已占用的 `Ctrl+L`/`Ctrl+W` 与硬编 `Ctrl+B`），`buildShortcutEntries` 加入伪条目供行内提示取展示名，`detectShortcutConflicts` 仅在已配置/固定动作命中保留键时附加该伪条目，不制造固定项之间的误报；`SettingsPage.vue` 增说明行；`i18n.ts` 增中英文案与冲突气泡描述；`ShortcutConflictToast.vue` 更新注释；`docs/KEYMAP.md` 补第 8 条已知冲突说明。
- 约束与权衡：只增加冲突提示，不改动默认快捷键或应用优先于终端透传的语义；默认配置不触发新提示，避免误报打扰；不新增 IPC / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-68 标注已修复并回填根因、落点与验证；`docs/KEYMAP.md` 同步保留键冲突说明；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；Node 直接加载 `shortcutConflicts.ts` 验证默认配置冲突数为 0，`copy=Ctrl+C` 与 `closeTab=Ctrl+D` 分别命中 `fixed:shellKeys`。需实机确认：AC1 设置页改键为 `Ctrl+C` 时即时红框与提示；AC2 默认配置无冲突气泡且 Ctrl+C/SIGINT 与 Ctrl+Shift+C/复制不回归；AC3 其它自定义快捷键不受影响。

## 2026-12-25 修复 DEF-67：右键菜单外点击关闭后未归还终端焦点
- 背景/动机：菜单项点击路径会显式把焦点还给 `.term-ime`，但菜单外点击（空白区/状态栏等非聚焦元素）只调 `closeCtxMenu()`，焦点随菜单卸载回落到 BODY，绑在 IME 承载层的 `onKeydown` 收不到后续按键。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` `onGlobalPointerDown` 关闭菜单前判断点击落点是否命中可聚焦控件（`input`/`textarea`/`select`/`button`/`a[href]`/`[contenteditable]`/`[tabindex]`）；非可聚焦落点时在下一宏任务且 `document.activeElement` 为空或 BODY 的条件下归还 IME 焦点，避免覆盖点击目标的默认聚焦。
- 约束与权衡：只在菜单确曾打开、且落点非可聚焦控件时补焦点；不改动菜单项点击、Esc 关闭及搜索面板的焦点移交逻辑；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-67 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 菜单外点击空白/状态栏后直接打字与 Ctrl+C 可送达终端；AC2 点击其它输入框关闭菜单时不抢焦点；AC3 菜单项点击与 Esc 关闭不回归。

## 2026-12-25 修复 DEF-66：AI 模式下组字态 Ctrl+C 既不退出 AI 也不发中断
- 背景/动机：DEF-62 在普通终端 `onKeydown` 加了 `KeyC` 物理键位兜底，但 AI 模式提前接管键盘，`onAiKeydown` 仍只按 `e.key.toLowerCase() === "c"` 判定 Ctrl+C；中文组字态 WebView2 报 `"Process"`/`"Unidentified"` 时无法命中，Ctrl+C 完全无反应。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` `onAiKeydown` 的 Ctrl 分支新增 `e.code === "KeyC"` 兜底识别中断，命中时若 `composing` 为真则调用 `resetImeComposing("ai_ctrl_c")`，再按既有逻辑收起回复或关闭 AI 输入行。
- 约束与权衡：只补中断判定与组字复位，AI 编辑、候选与 `Ctrl+V` 粘贴语义不变；不新增 IPC / 配置 / 快捷键 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-66 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 AI 模式组字态 Ctrl+C 退出 AI 输入行且无残留组字态；AC2 普通 AI 模式 Ctrl+C 退出不回归；AC3 AI 输入行中文输入与上屏不回归。

## 2026-12-25 修复 DEF-65：无组字态下 `keyCode=229` 吞掉 Enter/Backspace/方向键
- 背景/动机：微软拼音等输入法在「无组字」状态下也会给 Enter、Backspace、方向键等打上 `keyCode=229` 或 `isComposing=true`，而 `onKeydown` 仅对空格豁免，导致这些键全部被吞、表现为「按键无反应」。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 保持组件 `composing` 为组字权威标记；在无真实组字且命中 `isComposing || keyCode === 229` 时，放行空格、Enter、Backspace、Delete、Tab、Escape、Home/End/PageUp/PageDown 与方向键，组字候选期的 `"Process"`/`"Unidentified"` 等仍交还输入法；Ctrl+C 中断豁免不变。
- 约束与权衡：只放宽无组字态的控制/编辑键，避免把输入法候选键误发给 shell；不新增 IPC / 配置 / 快捷键 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-65 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 输入法无组字态下 Enter/Backspace/方向键正常送达终端；AC2 真实拼音组字不干扰候选窗；AC3 中文上屏不回归。

## 2026-12-25 修复 DEF-63：输入队列饱和时 Ctrl+C 被丢新策略静默丢弃
- 背景/动机：`SessionRegistry::send_input` 将 `0x03` 与普通输入共用容量 256 的丢新队列，编译高频输出或大量在途输入把队列填满时，Ctrl+C 直接被丢弃且 IPC 错误被前端静默吞掉。
- 关键改动点：`src/session/mod.rs` `SessionHandle` 新增容量 1 的 `interrupt_tx: Sender<()>`，`send_input` 对 `0x03` 走中断优先通道（Full 视为已有中断在途，重复 Ctrl+C 幂等）；`src/session/local.rs` 与 `src/session/ssh.rs` 后台循环改为 `biased` select 并优先消费 `interrupt_rx` 写出 `0x03`，普通输入仍走原 FIFO。
- 约束与权衡：只新增一条每会话容量 1 的控制通道，热路径零 clone、普通输入顺序不变；中断优先于在途普通文本写出，适合信号语义；不新增 IPC command / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-63 标注已修复并回填根因、落点与验证；`.agents/knowledge/architecture.md` 同步中断优先通道与输入链路说明；其余知识篇目无变更。
- 验证：`cargo fmt --all -- --check`、`cargo check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test --no-default-features`（163 passed，含新增 `session::tests::interrupt_bypasses_full_input_queue`）通过。需实机确认：AC1 队列饱和时 Ctrl+C 仍能中断；AC2 常规输入顺序不回归；AC3 本地与 SSH 会话均生效。

## 2026-12-25 修复 DEF-64：右键菜单 Esc 消费导致 IME 组字态卡住、全键盘无响应
- 背景/动机：DEF-53 为让 Esc 只关闭右键菜单而不向 shell 发 ESC，在 `onGlobalKeydown` 捕获阶段消费并 `stopPropagation`；若当时 IME 处于组字态，`onKeydown` 的 `isDismissKey` 复位不会执行，`composing` 保持 true，导致后续所有按键被组字守卫吞掉。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 抽出 `resetImeComposing(reason)` 统一复位 `composing`、`imeEndedAt`、`imeEndedStamp`、`imeInputGuardUntil` 与 IME 承载层 value；`onKeydown` 的 Esc / Alt+H / Ctrl+C 复位复用该函数；`onGlobalKeydown` 菜单 Esc 分支在消费 Esc 前同步调用 `resetImeComposing("ctx_menu_esc")`。
- 约束与权衡：仅统一组字复位入口，Esc 仍不向 shell 透传；不改变普通组字输入与 Ctrl+C 中断语义；不新增 IPC / 依赖 / 快捷键。
- 知识同步：`.agents/knowledge/defects.md` DEF-64 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 组字态打开右键菜单按 Esc 后中文输入与回车正常；AC2 Esc 只关菜单不向 shell 发 ESC；AC3 常规组字 Esc 取消不回归。

## 2026-12-25 终端新增编辑器式矩形列选择（Alt+左键拖拽）
- 需求要点：在终端画布增加类似编辑器的列/块选择，可跨行选中固定列区间并高亮、复制；触发为 `Alt+左键拖拽`，语义为矩形块选区，选中后仅做高亮与复制（不做不连续多列、批量替换或写入终端）。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 选区结构增 `column` 标记；`normSelection` 列模式按行列各自取最小/最大值；绘制、`copySelection`、`buildMarkInputs` 增列模式分支（每行固定 `[c0,c1)`、保留行内空格不裁行尾以维持列对齐、折行续行独立输出、折叠条与隐藏行不参与）；`onMouseDown` 识别 `Alt+左键`，`onMouseMove` 与 `snapColumnToChar` 吸附双宽字符边界；自动滚屏保留列焦点列；`Esc` 清除列选区。
- 约束与权衡：热路径沿用按行 `fillRect` 无额外分配，16ms flush 不变；无 IPC / 存储 / 配置 / 快捷键变更；`Alt+左键` 与既有 `Alt+…` 键盘组合、`Ctrl+左键` 链接跳转不冲突；TUI 鼠标上报态与滚动条命中带仍优先。
- 知识同步：`docs/KEYMAP.md` 补「Alt+左键拖拽 = 列选择」鼠标组合；`.agents/knowledge/frontend-map.md` 与 `architecture.md` 同步选区模型说明；`ipc-and-events.md` / `data-and-storage.md` 无影响。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；Node 校验宽字符吸附与切片（`snap(2)→1`、`snap(5)→4`，`[1,4)→"中b"` 无半字）。需实机确认：AC1 Alt+左键拖出矩形高亮且普通拖拽不回归；AC2 复制为逐行对应列段拼接、短行空串保留行分隔；AC3 双宽字符按显示列吸附不切半字；AC4 折行续行独立输出、折叠条与隐藏行不进入；AC5 普通拖拽/双击/三击/全选/Esc 清除列选择且 TUI 与链接优先级不回归。

## 2026-12-25 修复 DEF-62：编译输出滚屏或 IME 组字态下 Ctrl+C 无法中断
- 背景/动机：用户反馈 `mvn clean package` 编译中按 Ctrl+C 无反应。代码审读发现两个缺口：视口停在历史上方时 Ctrl+C 分支未滚回提示符，中断后画面无变化；IME 组字守卫在 `composing` / `keyCode=229` 时直接吞掉 Ctrl+C，且组字态 `e.key` 可能为 `"Process"` 导致后端 `key_event_to_bytes` 不映射 `0x03`。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` `onKeydown` 新增 `isInterrupt`（`Ctrl+C` 或 229/Process 时按物理键位 `KeyC` 兜底），组字态命中中断时复位 `composing` 并放行、229/isComposing 守卫豁免中断、`sendKey` 对中断归一化 `key: "c"` 确保后端映射 `0x03`；Ctrl+C/Esc 分支补 `scrollToPrompt()`。
- 约束与权衡：只改中断信号的相关守卫与回底，普通中文组字输入与 `Ctrl+Shift+C` 复制语义不变；不新增 IPC/配置/快捷键/依赖；输入队列满丢 `0x03` 与 ConPTY/JVM 子进程 SIGINT 语义另案记录。
- 知识同步：`.agents/knowledge/defects.md` DEF-62 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 `mvn clean package` 期间向上滚屏后按 Ctrl+C 回到提示符并中断；AC2 中文输入法组字态下按 Ctrl+C 发出 `0x03` 且无残留组字态；AC3 中文组字上屏与 `Ctrl+Shift+C` 复制不回归。

## 2026-12-25 修复 DEF-61：断线会话仍可被文件面板/拖拽注入路径
- 背景/动机：`onKeydown` 已有 SSH 断线守卫，但文件面板「插入路径」与拖拽路径经 `insertPaths` 注入时未检查 `props.disconnected`，仍会推进输入跟踪、AI 输入行并调用 `write_session`。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` `insertPaths` 入口增加 `props.disconnected` 守卫，与键盘入口一致；`onPathInsert` / `onPathDrop` 统一经此入口受益。
- 约束与权衡：只加入口守卫，不改重连换绑或路径引号规则；不新增依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-61 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 断线时文件面板插入路径与拖拽路径均不写入终端、不改变输入跟踪/视口；AC2 重连恢复后路径插入正常；AC3 键盘断线守卫不回归。

## 2026-12-25 修复 DEF-60：Git 提交气泡功能号输入框回车补 IME 组字守卫
- 背景/动机：`@keydown.enter.stop.prevent` 无 `isComposing` 判断，中文输入法选词回车被当成生成提交信息并阻止上屏。
- 关键改动点：`frontend/src/components/GitAiToast.vue` 新增 `onIssueEnter`，先判断 `e.isComposing || e.keyCode === 229` 直接放行，非组字回车才 `stopPropagation`/`preventDefault` 并调用 `gitAi.generate()`。
- 约束与权衡：只改功能号输入框的回车处理，按钮点击与其它交互不变；不新增依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-60 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 中文输入法选词回车不触发生成且文字正常上屏；AC2 上屏后回车触发生成；AC3 英文直接输入回车不回归。

## 2026-12-25 修复 DEF-59：历史前缀树删除高频项后不回补候选
- 背景/动机：每个节点建树时把 `hits` 截断到 `SUGGEST_CAP=16`，排名 17+ 的条目从未入树；删除靠前条目后无法补位，补全候选变少甚至漏掉仍存在的历史命令。
- 关键改动点：`frontend/src/lib/historyTrie.ts` 节点改为保留按 `useCount` 降序的全量候选索引，`placeHit` 去掉容量截断，`suggest` 在过滤后按 `min(limit, SUGGEST_CAP)` 截断；`remove` 从全量索引中移除后，排名靠后的条目自动按序补位。
- 约束与权衡：节点内存由每节点 16 条变为全量引用（最多 5000 条高频历史 × 命令长度），查询仍是 O(前缀长度)；不新增依赖、不改 store 接口。
- 知识同步：`.agents/knowledge/defects.md` DEF-59 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过；Node 直接加载 `historyTrie.ts` 验证 20 条同前缀条目删前 3 条后 `suggest` 返回 16 条（含第 19 条补位、无重复/无已删项）、删除不存在条目不影响候选。需实机确认：AC1 历史面板删除后输入前缀按频度补位；AC2/AC3 常规插入排序不回归。

## 2026-12-25 修复 DEF-58：Shift+数字/标点快捷键永不命中
- 背景/动机：`eventCombo` 直接使用 Shift 改写后的 `e.key`（如 `Ctrl+Shift+,` 得到 `<`），与配置归一化结果 `Ctrl+Shift+Comma` 不一致，导致此类组合键静默失效。
- 关键改动点：`frontend/src/lib/shortcuts.ts` 新增 `CODE_BASE_KEY` 物理键位映射，在 `eventCombo` 中当 `e.shiftKey` 时按 `e.code`（`Digit*`/`Comma`/`Period` 等）还原未 Shift 主键，再复用 `normalizeKey` 统一命名空间。
- 约束与权衡：只改事件侧主键推导，字母键与非 Shift 输入仍走 `e.key`；不新增依赖、不改配置存储格式。
- 知识同步：`.agents/knowledge/defects.md` DEF-58 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 `Ctrl+Shift+,` / `Shift+1` 等配置按键位命中；AC2 字母组合与 `Ctrl+Shift+P` 不回归；AC3 非美式布局按键位命中。

## 2026-12-25 修复 DEF-57：Ctrl+A 全选漏掉最后一列
- 背景/动机：全选终点 `ec: cols - 1` 与选区排他列约定不符，末行最后一列字符既不高亮也不进入复制文本。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` 全选分支终点改为 `ec: cols`，与三击整行一致。
- 约束与权衡：只改全选终点，不改选区映射与复制规则；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-57 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 末行最后一列字符被复制；AC2 高亮覆盖最后一列；AC3 非末行与宽字符行不回归。

## 2026-12-25 修复 DEF-56：IME 上屏密码标记 passwordTyped
- 背景/动机：`onCompositionEnd` 漏设 `passwordTyped`，紧随 `input` 被 `imeInputGuardUntil` 丢弃，密码候选出现时 IME 手输密码后按 Enter 会被已存凭据覆盖。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` `onCompositionEnd` 有文本上屏时同步 `if (passwordCandidates.value.length) passwordTyped = true;`，与 `onImeInput` 一致。
- 约束与权衡：只同步手输标记，不改候选筛选与 IME 输入防重；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-56 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 IME 上屏密码后 Enter 提交手输内容；AC2 未手输时采用候选不回归；AC3 普通命令 IME 输入不回归。

## 2026-12-25 修复 DEF-40：v-esc-close 忽略 Esc 自动重复
- 背景/动机：按住 Esc 自动重复时每次 keydown 都取栈顶关闭一层，导致一次按键连关多层弹窗。
- 关键改动点：`frontend/src/lib/escClose.ts` `onKeydown` 入口增加 `e.repeat` 过滤，一次按键只关最上层。
- 约束与权衡：只忽略重复事件，不改弹窗栈、输入法组字守卫与 `data-esc-ignore` 行为；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-40 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 两层弹窗按住 Esc 仅关最上层；AC2 松开再按才关下一层；AC3 单次 Esc 与组字守卫不回归。

## 2026-12-25 修复 DEF-39：标题栏手动拖拽兜底补松手与卸载守卫
- 背景/动机：原生 `startDragging()` 若在 mouseup 后 reject，`beginManualDrag` 仍设置 `dragging=true` 并挂永久 document 监听；组件卸载亦未清理。
- 关键改动点：`frontend/src/components/TitleBar.vue` `beginManualDrag` 在 `e.buttons === 0` 时直接返回；`onUnmounted` 调用 `onDragEnd()` 对称清理监听与 `.dragging`。
- 约束与权衡：只补守卫与卸载收尾，不改原生拖拽优先策略与手动拖拽坐标计算；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-39 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认（原生 reject 时序待探针）：AC1 reject 晚于松手不启动手动拖拽；AC2 拽中卸载清理监听；AC3 正常拖拽不回归。

## 2026-12-25 修复 DEF-38：分屏条拖拽跟踪 pointerId/主键并清理全局监听
- 背景/动机：分屏条拖拽未绑定 pointerId/button，右键可起拖、第二指针会跳算宽度或提前终止；App.vue 顶层注册的 window 监听无卸载清理。
- 关键改动点：`frontend/src/App.vue` 新增 `activeSplitterPointerId` 与主键校验，仅起始指针参与 move/up；新增 `onUnmounted` 对称移除全部 window 监听。
- 约束与权衡：只改拖拽输入守卫与生命周期清理，不改宽度收敛与 dock 高亮逻辑；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-38 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 右键不起拖；AC2 第二指针 move/up 不影响不终止拖拽；AC3 卸载后无残留监听。

## 2026-12-25 修复 DEF-37：状态栏编码/语言菜单互斥
- 背景/动机：编码与语言两个 `useStatusMenu` 实例互不感知，键盘打开一个后再打开另一个会同位置叠放。
- 关键改动点：`frontend/src/components/StatusBar.vue` `useStatusMenu` 增加 `onBeforeOpen` 回调，编码与语言菜单分别传入关闭对方的回调。
- 约束与权衡：只加互斥协调，不改菜单定位、外部点击与 Esc 关闭；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-37 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 编码打开后打开语言，编码关闭；AC2 反向互斥；AC3 外部点击与 Esc 关闭不回归。

## 2026-12-25 修复 DEF-36：fastTooltip 目标移除后气泡残留或落在左上角
- 背景/动机：元素被快捷键或异步刷新移除时不触发 `pointerout`，悬停气泡或延迟回调仍用脱离 DOM 的元素定位（0,0 左上角）或停留原位。
- 关键改动点：`frontend/src/lib/fastTooltip.ts` 定时器回调校验 `target.isConnected` 否则 `hide()`；`installFastTooltip` 增加 MutationObserver 在 `current` 脱离 DOM 时收起气泡并还原 title。
- 约束与权衡：MutationObserver 仅在 `current` 非空时做 O(1) 连接性判断，不触碰终端热路径；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-36 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 悬停不足 120ms 移除目标不出现左上角气泡；AC2 显示中移除目标气泡立即隐藏且 title 还原；AC3 正常悬停/移出不回归。

## 2026-12-25 修复 DEF-55：命令群发输入框回车补 IME 组字守卫
- 背景/动机：`@keydown.enter.exact.prevent` 无组字判断，中文输入法选词确认回车会触发群发且阻止上屏，可能把未完成拼音群发出去。
- 关键改动点：`frontend/src/components/BroadcastBar.vue` 新增 `onEnter(e)`，在 `e.isComposing || e.keyCode === 229` 或带修饰键时直接放行，普通回车才 `preventDefault()` 并调用 `sendBroadcast()`。
- 约束与权衡：保持原 Shift+Enter 换行与 exact 回车语义，不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-55 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认（WebView2 中文输入法待探针）：AC1 选词回车上屏不发送；AC2 非组字回车正常发送；AC3 英文输入回车不回归。

## 2026-12-25 修复 DEF-54：选择即复制未覆盖双击/三击选区
- 背景/动机：开启 `copyOnSelect` 后，双击选词与三击选行形成的选区不经过拖拽态 `selecting`，松手时不触发复制。
- 关键改动点：`frontend/src/components/TerminalCanvas.vue` `onMouseUp` 新增 `e.detail >= 2` 且存在选区时的 `copySelection()` 分支，不复用 `selecting` 以免松手后移动鼠标误扩展选区。
- 约束与权衡：只补选择即复制触发条件，不改选区高亮与手动复制；不新增 IPC / 配置 / 依赖。
- 知识同步：`.agents/knowledge/defects.md` DEF-54 标注已修复并回填根因、落点与验证；其余知识篇目无变更。
- 验证：`npm --prefix ./frontend run build`（vue-tsc 零 error）通过。需实机确认：AC1 双击选词松手即复制；AC2 三击选行即复制；AC3 单击不复制、开关关闭不复制、拖拽选择不回归。

## 归档索引

| 月份 | 条目数 | 文件 |
| --- | --- | --- |
| 2026-12 | 254 | [docs/changelog/2026-12.md](docs/changelog/2026-12.md) |
| 2026-11 | 288 | [docs/changelog/2026-11.md](docs/changelog/2026-11.md) |
| 2026-10 | 174 | [docs/changelog/2026-10.md](docs/changelog/2026-10.md) |

> 归档文件按月份包含该月较早的条目；主文件里同一月份仍可能有较新的条目。
