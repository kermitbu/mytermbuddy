# AI 变更记录

> 每次非平凡改动必须追加一条。格式与意图复用机制见 CODING_STANDARD.md 第 14 节。
> 新条目置顶，条目之间仅空一行，不使用 `---` 分隔线。
> 预开发阶段（一行代码没写之前）的所有规范/架构/提示词调整汇总成一条。Phase 0（代码迭代开始）后每 Phase 一条。

## 2026-10-06 Phase 2：主区 Pane 容器 + Tab Bar + Canvas 灰框占位 + 多 pane 分屏 + tokio runtime 装配

**性质**：Phase 2 迭代（纯前端布局层 + Rust 装配，无业务后端、无 Tauri command/event）。

**动机**：落实 PROMPT_TEMPLATE 阶段表 Phase 2——把主区从 Phase 1 占位升级为 VSCode 式 pane/tab 工作区，并预置 Phase 3 起所有异步任务依赖的 tokio runtime，为接 PTY 留好装配位。

**改动**：
1. `stores/paneStore.ts`（新增）：pane 二叉树模型（PaneLeaf=容器+tabs / PaneSplit=方向+ratio+双子）；actions 覆盖 openSessionTab（会话选中联动，已有 tab 激活不重复开）、activatePane/activateTab、closeTab（空 leaf 自动收缩树）、splitTab（右键拆分）、setSplitRatio（分割条拖拽）、tab 拖拽分屏（beginTabDrag/dragOverPane/dropOnPane：中心=移动 tab，四边 25% 区域=边缘分屏）。树形变化用不可变重建（节点数小，成本可忽略），单 leaf 内 tab 增删用就地 mutate；dropHint 为跨 pane 实例的单一放置指示状态。
2. `components/PaneView.vue`（新增）：递归渲染 pane 树——split 分支输出双子树 + 可拖拽分割条（pointer capture，按方向换算占比，clamp 0.15~0.85）；leaf 分支输出 TabBar（点击激活 / × 关闭 / HTML5 拖拽 / 右键「向右拆分/向下拆分」菜单）+ Canvas 2D 灰框占位（contain: paint，居中提示文案，Phase 3 替换真实绘制）+ 放置指示遮罩。右键菜单 Teleport 到 body，全局关闭监听随实例卸载清理。
3. `components/MainArea.vue`：占位分支替换为 pane 工作区（优先级保持 设置页 > 群发分块 > pane）；watch 会话选中 → `paneStore.openSessionTab`（immediate，启动即开 s1 的 tab）；树空显示空态占位。
4. `src/main.rs` + `Cargo.toml`：新增 tokio（rt-multi-thread）依赖，`Arc<Runtime>` 经 `.manage()` 注入 Tauri State，本阶段无消费者（Phase 3 command 经 `tauri::State<Arc<Runtime>>` 取用）。

**约束与权衡**：insertSplit 保持非空签名（调用方以局部变量收窄根节点，避免 `PaneNode | null` 在递归处污染 children 元组类型）；tab 拖拽依赖 tauri.conf.json `dragDropEnabled: false`（勿回退）；群发视图/设置页打开时 pane 区域被覆盖属预期。

**验证**：`npm run build` 通过（vue-tsc + vite，66 modules）；`cargo check` / `cargo clippy -- -D warnings` 零 warning。

## 2026-10-06 规划：Phase 6 SSH 密钥面板功能集定稿（密钥列表 + 凭据对库上下两块）

**性质**：预开发规划（仅 PROMPT_TEMPLATE，无代码改动）。

**动机**：讨论 SSH 密钥面板是否需要会话式分组折叠——结论是不需要（密钥数量级小，业界均为平铺，信息密度优先）；用户进一步提出参照 WindTerm OneKey，把面板分为上（密钥）/下（凭据对）两块。

**定稿内容**（写入 Phase 6 行与验收标准）：
1. 密钥列表（上块）：生成 ed25519/RSA / 导入 / 删除（提示绑定主机数）/ 行内算法徽标 + 指纹 + 绑定计数 / ⬆ 一键推送公钥到 authorized_keys。
2. 凭据对库（下块）：用户名+密码 独立成库（OneKey 模式），新建主机时选用、连接时未配置认证自动提示选择；落盘加密存储。
3. 新建主机弹窗认证方式改为「凭据对 / 密钥」引用，替换 Phase 1 占位的明文密码字段。
4. 验收标准：生成密钥→推送→密钥登录成功；新建凭据对→主机引用→连接自动填充。

## 2026-10-06 新增：快速命令快捷键（录制/展示/全局触发）+ 命令二次编辑

**性质**：新功能 UI（Phase 1 占位数据）。

**动机**：用户要求新建命令时可设置快捷键、已有命令可二次编辑、列表中在名称前显示快捷键方便直用。

**改动**：
1. `quickCommandStore.ts`：`QuickCommand` 增加 `shortcut` 字段；导出 `normalizeShortcutEvent`（修饰键顺序固定 Ctrl+Alt+Shift+Meta，录制与全局匹配共用同一规则）；`ensureGroup` 抽出供新建/编辑共用；新增 `updateCommand`（编辑）；新增 `bindShortcutTrigger`（全局 keydown 匹配 → 占位发送 + 广播 `quick-command-triggered` 事件；输入框聚焦时不拦截；TODO Phase 9 收编统一快捷键管理并处理与标题栏快捷键冲突）。
2. `QuickCommandsPanel.vue`：命令行名称前显示快捷键徽标（等宽字体蓝描边）；hover 操作加「编辑」（铅笔），弹窗改为新建/编辑二合一（标题/按钮文案随 editingId 切换）；快捷键录制输入（点击聚焦后按组合键即录制，Esc 清除，× 清空按钮）；监听全局触发事件显示提示。
3. `App.vue`：挂载时调用 `bindShortcutTrigger()` 一次（面板开合不影响快捷键生效）。
4. 种子数据：「实时进程 top」预置 Ctrl+Alt+T 演示。

**验证**：`npm run build` 通过（vue-tsc + vite build，61 modules；修复工具栏新建按钮将 PointerEvent 传入可选参的类型错误）。

## 2026-10-06 新增：快速命令面板分组管理（分组/折叠/新建/删除）+ 侧栏样式抽取共享

**性质**：新功能 UI（Phase 1 占位数据）+ 重构。

**动机**：用户要求快速命令面板像会话面板一样支持新建、分组、折叠。

**改动**：
1. 重构：抽取 `side-panel-shared.css`（分区头/折叠箭头/条目/工具按钮/弹窗/分组下拉），SessionPanel 与 QuickCommandsPanel 通过 `<style scoped src>` 共享，SessionPanel 样式块瘦身约 200 行（视觉零变化）。
2. 新增 `quickCommandStore.ts`：单级分组 + 折叠 + 命令 CRUD；新建命令时分组可填可选（填新名自动建组、名称缺省取命令首词）；删除分组时组内命令上移到未分组（不丢数据）；▶ 发送为 Phase 4 占位（TODO 标注写入活动 pane PTY）。
3. 新增 `QuickCommandsPanel.vue`：分组行（点击折叠 + 计数 + hover 删除）、命令行（名称 + 等宽字体命令预览 + hover 发送/删除，depth 缩进）、折叠所有与分组折叠联动、新建命令/分组弹窗复用共享样式；展示行在 computed 中扁平化（分组行 + 命令行单循环渲染，避免模板重复）。
4. `SidePanel.vue`：quick-commands 面板接 QuickCommandsPanel，占位 fallback 清理。
5. PROMPT_TEMPLATE Phase 4 任务行与验收标准同步（快速命令分组管理 + ▶ 发送）。

**验证**：`npm run build` 通过（vue-tsc + vite build，61 modules）。

## 2026-10-06 新增：命令群发主区自动分块视图（不复用会话 pane）

**性质**：新功能 UI（Phase 1 占位数据）。

**动机**：群发后各主机执行结果不同，需要并排直接对比。用户要求勾选目标后主区自动分块（2→左右、3→左中右、4→田字），不复用现有会话 pane。

**改动**：
1. `sessionStore.ts`：新增 `broadcastTargetHosts`（目标主机列表计算属性，主区按此渲染）、`lastBroadcast`（最近群发命令）；`broadcastCommand` 群发时回填 `lastBroadcast`，TODO 标注 Phase 4 改为订阅各主机输出事件回填。
2. `MainArea.vue`：新增群发分块视图（优先级：设置页 > 群发视图 > 会话占位）——CSS Grid 布局，`≤3 台单行铺开（2→左右、3→左中右），≥4 台按 ceil(√n) 列折行（4→田字）`；每块 = 主机头部（绿点 + 名称 + 「群发目标」徽标）+ 独立滚动输出区，未群发显示「等待群发命令…」，群发后回显 `$ 命令` + 占位说明；勾选变动实时增减分块，全部取消自动退出视图。
3. `SessionPanel.vue`：群发提示文案改为「结果见主区分块（Phase 4 接实时输出）」。
4. PROMPT_TEMPLATE Phase 4 任务行与验收标准同步（分块网格 + 折行规则）。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：命令群发分区改为勾选目标后才出现

**性质**：交互调整，纯前端。

**动机**：用户反馈群发分区应按需出现——未勾选任何目标时不显示，避免常驻占位。

**改动**（SessionPanel.vue）：第四段「命令群发」加 `v-if="session.broadcastTargetCount > 0"`，勾选≥1 台已连接主机才渲染，全部取消勾选自动消失；标题计数简化为恒显「已选 N 台」（不再有「未选目标」分支）。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 新增：会话管理面板「命令群发」（UI 布局，Phase 4 接真实执行）

**性质**：新功能 UI（Phase 1 占位数据）。

**动机**：用户需要同时向多个窗口会话执行相同命令。经讨论定名「命令群发」，位置集成在会话管理面板（不新增活动栏 icon），真实执行依赖 PTY 故写入 PROMPT_TEMPLATE Phase 4 任务行。

**改动**：
1. `sessionStore.ts`：新增 `broadcastTargetIds`（目标主机 Set，整体替换赋值保证响应式）、`toggleBroadcastTarget`、`broadcastTargetCount`（勾选中且仍已连接的主机数，掉线自动剔除）、`broadcastCommand`（Phase 1 占位，返回送达数，TODO 标注 Phase 4 invoke broadcast_command）。
2. `SessionPanel.vue`：第二段「已连接主机」每行新增群发勾选框（独立于行选中，@click.stop）；面板底部新增吸底「命令群发」分区——标题行右侧显示目标计数、输入框（回车群发）+ ▶ 发送按钮，未选目标时禁用；群发后绿色提示 2.5s（计时器随组件卸载清理）；该分区纳入「折叠所有」联动。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：「文件」菜单改名「会话(S)」并接访问键

**性质**：文案 + 交互调整，纯前端。

**动机**：用户要求「文件」菜单改名为「会话(S)」——终端软件以会话为中心，「文件」不符合产品语义。

**改动**（TitleBar.vue）：菜单名改为「会话(S)」（菜单内「新建连接…」条目沿用）；`onMenuKeydown` 增加 Alt+S 访问键弹出/收起该菜单，与标注的 (S) 名实相符。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 修复：标题栏下拉菜单被侧栏遮挡

**性质**：Bug 修复，纯前端。

**动机**：用户反馈左侧栏显示时，标题栏下拉菜单跑到侧栏背面看不到。

**根因**：`.titlebar` 的 `backdrop-filter` 形成独立层叠上下文，内部下拉菜单的 `z-index: 10000` 被困在该上下文中；侧栏在 DOM 中靠后且同样有 `backdrop-filter`，整层绘制在标题栏之上。

**改动**（TitleBar.vue）：`.titlebar` 增加 `position: relative; z-index: 100`，整体提升标题栏层叠层级，下拉菜单随上下文浮于侧栏之上。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：标题栏布局开关按钮胶囊化并放大

**性质**：样式调整，纯前端。

**动机**：用户要求右侧布局开关按钮（≡◧◨）加大，且 hover 效果参照左侧菜单的胶囊化样式。

**改动**（TitleBar.vue）：`.tb-layout-btn` 与 `.tb-win-btn` 拆分——布局开关改为 32px 胶囊（border-radius 6px、字号 16→18px、宽 42px）；窗口控制按钮保持 Windows 惯例的通高热区不变；两者共用 hover 背景色不变。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：菜单胶囊化选中态 + 下拉菜单快捷键

**性质**：样式 + 交互增强，纯前端。

**动机**：用户反馈菜单（文件/编辑/视图/帮助）hover/选中态上下贴边太满，希望圆角括住文字即可；并要求下拉菜单项增加快捷键提示。

**改动**（TitleBar.vue）：
1. `.tb-menu-btn` 从 44px 通高改为 30px 胶囊（border-radius 6px + 垂直居中留白），hover/active 括住文字不再贴边。
2. `MenuItem` 新增 `shortcut` 字段，下拉项右侧置灰右对齐显示快捷键提示；新增全局 keydown（Phase 9 快捷键体系前的最小实现）：Ctrl+B 主侧栏 / Ctrl+Alt+B 辅助侧栏 / Ctrl+Shift+B 活动栏 / Ctrl+, 首选项（先匹配 Alt/Shift 组合避免 Ctrl+B 截胡）。
3. 「首选项」从 Phase 7 占位改为真实动作——打开主区设置页。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：撤销标题文字，加大菜单字体与右侧按钮

**性质**：视觉调整，纯前端。

**动机**：用户澄清「MyTerm」应用名称文字是此前刻意移除的（设计意图：仅 logo + 菜单，不放标题文字），上一轮补标题文字属于误判；真实诉求是菜单字体和右侧布局/窗口按钮大小要与 44px 栏高匹配。

**改动**（TitleBar.vue）：移除 `.tb-title`（模板与样式，意图复用：标题栏不放应用名文字）；菜单按钮字号维持 14px；右侧布局按钮（≡◧◨）与窗口按钮（—▢✕）字号 13px → 16px、宽度 38px → 46px。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 修复：标题栏补应用名称文字并加大字号

**性质**：视觉补全，纯前端。

**动机**：用户反馈标题栏变高后标题字体没变大。排查发现标题栏此前只渲染 logo + 菜单，应用名称文字一直缺失；菜单字号 12→13px 变化过小不明显。

**改动**（TitleBar.vue）：logo 右侧新增 `<span class="tb-title">MyTerm</span>`（16px 加粗，与组件注释「logo + 标题 + 菜单栏」的设计对齐）；菜单按钮字号 13px → 14px。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：标题栏加高 35px → 44px，更舒展

**性质**：视觉调整，纯前端。

**动机**：用户反馈标题栏太窄、观感憋屈小气。

**改动**（TitleBar.vue，仅样式）：`.titlebar` 与菜单/布局/窗口按钮高度 35px → 44px；字号 12px → 13px；logo 18px → 22px；按钮 padding、分隔符与间距同步放大；下拉菜单 `top` 对齐 44px。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：设置图标固定到活动栏最底部（VSCode 风格）

**性质**：视觉顺序调整，纯前端。

**动机**：用户要求设置（dock）图标放到活动栏最下面，与 VSCode 齿轮位于底部一致。

**改动**：`panelStore.ts` 的 `INITIAL_PANELS` 数组中 `settings` 移至末位（数组顺序即 Activity Bar 图标渲染顺序），注释补充「settings 固定最底部」约定。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 同步：PROMPT_TEMPLATE.md 对齐连接状态移除与设置主区页面

**性质**：文档同步（总纲与代码现实对齐）。

**动机**：连接状态面板移除后总纲未更新；且设置改为主区独立页面后总纲的 Panel 接口描述也已过时。

**改动**（PROMPT_TEMPLATE.md）：
1. 布局图 Activity Bar 列移除 🔌 图标（保留行位置避免破坏对齐），「8 个 icon」→「7 个 icon」。
2. 面板数据结构：Panel 接口改为 7 个面板并补充 `openIn` 字段说明（settings 为 page 型）；全局状态补 `mainPage`；显示逻辑与动作描述对齐 store 现实现（selectPanel page 分支、dockPanel 命名、page 型不可 dock）。
3. Phase 6 任务行：移除「连接状态面板」及验收标准中的「SSH 延迟/带宽」（其载体面板已删）。

**验证**：文档改动，无代码影响。

## 2026-10-06 移除：删除「连接状态」面板（信息冗余）

**性质**：面板精简，纯前端。

**动机**：用户反馈连接状态面板没啥用——主机的连接状态在「会话管理」列表（绿/灰点）和「已连接主机」分段中已完整展示，独立面板信息重复。

**改动**：面板从 8 个精简为 7 个。删除 `panelStore.ts` 中 `connection-status` 的 PanelId 定义与 INITIAL_PANELS 条目、`icons.ts` 图标、`SidePanel.vue` 占位分支，同步修正各文件「8 个」注释为「7 个」。TypeScript 的 `Record<PanelId, ...>` 约束保证无遗漏引用。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：启动时不再默认显示资源监控

**性质**：初始状态调整，纯前端。

**动机**：用户反馈应用刚打开时右栏就显示「资源监控」，但此时还未连接任何主机，展示无意义。

**改动**：`panelStore.ts` 的 `INITIAL_PANELS` 中 `resource-monitor` 的 `active` 初始值由 `true` 改为 `false`。启动时仅左栏显示「会话管理」；需要时点活动栏图标手动打开（Phase 4 连接真实主机后可由连接事件驱动展开）。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 调整：设置页打开期间收起两侧栏，关闭时恢复

**性质**：交互调整，纯前端。

**动机**：用户反馈设置页显示时，右栏「资源监控」等主机相关页面仍同时显示，观感冲突。设置页应独占主区视野。

**改动**：`panelStore.ts` 的 `selectPanel` page 分支增强——打开主区页面时快照两侧栏显隐（`sidebarVisibleBeforePage`，模块内普通变量无需响应式）并收起左右栏；关闭页面时按快照恢复。分割条随 `v-if` 条件自动隐藏。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 新增：设置改为主区独立页面（VSCode 风格），支持设置项说明

**性质**：功能结构调整 + 新增设置页（Phase 1 占位数据），纯前端。

**动机**：用户提出设置不应打开侧栏，应像 VSCode 一样在主区打开独立 Tab 页，空间更全，能容纳每个设置项的说明文字。

**改动**：
1. `panelStore.ts`：`Panel` 接口新增 `openIn: "sidebar" | "page"`，仅 `settings` 为 `"page"`；新增 state `mainPage`（当前打开的主区页面，Phase 2 由正式 Tab 系统替代）。`selectPanel` 对 page 型面板改为切换 `mainPage` 开合并同步图标高亮，不触碰侧栏；`activeLeftPanel/activeRightPanel` 过滤掉 page 型面板（防止 settings.active 时被侧栏渲染）；`dockPanel` 对 page 型早退（设置不可拖拽 dock）。导出 `mainPage`。
2. 新建 `SettingsPage.vue`：标题行（设置 + × 关闭）+ 分组设置列表（外观/终端/连接），每项含名称、控件、一行灰色说明；值存组件内 reactive（Phase 7 接真实配置）；Esc 键与再次点击活动栏图标也可关闭。
3. `MainArea.vue`：`mainPage === 'settings'` 时整页渲染 `<SettingsPage />`，否则维持原会话占位。

**验证**：`npm run build` 通过（vue-tsc + vite build，55 modules）。

## 2026-10-06 修复：点击侧栏面板标题栏不再收起整个侧栏

**性质**：交互修复，纯前端。

**动机**：用户反馈左右侧栏的标题栏被点击时整栏自动关闭，不符合预期。根因是面板标题区的纯点击接入了 `panelStore.selectPanel` 切换逻辑，而该逻辑对「已激活面板」的行为是收起整栏（此行为本意只属于 Activity Bar 图标）。

**改动**：`SidePanel.vue` 移除标题区 `@click="onHeaderClick"` 及该函数；标题区仅保留拖拽 dock 能力（pointerdown/move/up + didDrag 阈值判定），纯点击不触发任何行为。收起/展开侧栏唯一入口为 Activity Bar 图标点击（行为不变）。同步更新脚本头部与模板注释。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 调整：移除主机项的抓取/抓取中光标，恢复普通指针

**性质**：视觉微调（光标样式），纯前端。

**动机**：用户反馈光标样式不必更换，普通指针即可。

**改动**：`GroupTree.vue` 删除 `.sp-item[draggable="true"]` 的 `cursor: grab` 与 `:active` 的 `cursor: grabbing` 两条规则；悬停主机项恢复 `.sp-item` 原有的 `cursor: pointer`，与第二、三段列表项一致。拖动过程中操作系统/浏览器渲染的「移动」光标属原生 HTML5 拖拽行为，页面无法自定义为纯箭头，保持不变。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 修复：Tauri 窗口内拖拽主机光标变禁止、无法放置（根因在窗口配置）

**性质**：环境配置修复（非前端代码问题）。

**动机**：用户在 Tauri 窗口里真实鼠标拖拽主机到「测试环境」，移到目标分组时光标变圆圈禁止、松手未移动。此前 Playwright + Chromium（浏览器环境）验证均通过，说明前端逻辑本身正确，问题出在 Tauri 运行环境。

**根因**：`tauri.conf.json` 窗口配置未设 `dragDrop`，Tauri v2 默认 `true`（文件拖入支持）。Windows 上 Tauri 接管 WebView2 的拖放目标处理器后，页面内 HTML5 拖拽（dragover preventDefault / drop 事件）失效——dragstart 有虚影但任何位置都不允许放置。

**改动**：`tauri.conf.json` 主窗口增加 `"dragDropEnabled": false`（本项目的 Tauri v2 配置字段名为 `dragDropEnabled`/`drag-drop-enabled`，而非文档里的 `dragDrop`——填错会被 build.rs 校验直接报 unknown field），把拖放控制权交还 WebView2。代价是 Tauri 层的文件拖入事件不再触发（Phase 1 未使用；将来如需拖文件进终端，可用页面内 HTML5 drop 的 `DataTransfer.files` 实现）。

**验证**：待用户重启应用（`tauri.conf.json` 变更需重启 tauri dev，热更新不生效）后真实拖拽确认。

## 2026-10-06 修复：拖拽主机结果不对——高亮残留与拖回原分组重排

**性质**：交互修复（Phase 1 占位数据），纯前端。

**动机**：用户反馈拖拽主机到分组后结果不对。分析定位两处缺陷：①拖拽高亮 `dragOverId` 是递归组件各实例私有 `ref`，悬停嵌套子分组时父分组高亮残留（父子同时高亮），落点在子分组后 `onDrop` 只清子实例、`dragend` 只清源实例，父实例蓝色高亮拖完仍挂在错误分组上，Esc 取消同样残留；②`moveHost` 无条件「先移除再追加」，把主机拖回自己所在分组会被重排到列表末尾。

**改动**：
1. `sessionStore.ts` 新增共享拖拽悬停状态 `dragOverGroupId` 与 `setDragOverGroup(id|null)`（单一数据源，所有递归实例读写同一份，进入子分组自动覆盖父高亮）；`moveHost` 开头增加判断——主机已直属于目标分组时直接返回（保留原位，跨层移入子孙分组不受影响）；导出二者。
2. `GroupTree.vue` 移除本地 `dragOverId`，高亮判断与读写全部改走 store；`@dragend` 改为 `session.setDragOverGroup(null)`，任意实例都能清干净全局高亮。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 调整：折叠/展开所有按钮支持两种状态切换

**性质**：功能 UI 微调（Phase 1 占位数据），纯前端。

**动机**：用户指出「折叠」与「展开」应算作同一操作的两种状态。原「折叠所有」按钮改为切换按钮：未全折叠时点击收起所有（三段分区 + 树内全部分组），已全折叠时点击展开所有；图标随状态在双 chevron-up / 双 chevron-down 间切换，`title` 同步「折叠所有 / 展开所有」。

**改动**：
1. `sessionStore.ts` 新增 `expandAllGroups()`（递归展开全部分组）与 `areAllGroupsCollapsed()`（仅判断树内分组是否全折叠，三段分区的折叠态在组件内合并）；导出二者。
2. `SessionPanel.vue` 以 `computed` 合并三段本地折叠态与 `session.areAllGroupsCollapsed()` 得到 `allCollapsed`，`toggleAll` 按状态调用展开/折叠；按钮 `v-if` 切换两种图标与提示文案。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 新增：分组支持「a/b/c」路径式多级嵌套

**性质**：功能增强（Phase 1 占位数据），纯前端。

**动机**：用户希望新建分组可直接用 `abc/def/hjk` 这样的「/」分隔路径一次性定义多级嵌套分组；新建主机的分组字段也沿用同一语法，主机归入路径最深处分组。

**改动**：
1. `sessionStore.ts` 新增 `ensureGroupPath(path)`：按 `/` 切分逐级在父级 `children` 中按名查找，缺失则新建，返回最深一层 `HostGroup`；同级重名归并、跨层允许同名。`createGroup(name)` 改为走 `ensureGroupPath`（整条路径已存在则无操作）。`createHost` 的分组定位改为 `ensureGroupPath(groupName)`，主机 push 进最深分组。移除不再使用的 `findGroup`（全局递归查找）。
2. `SessionPanel.vue` 新建分组弹窗标签改为「路径」、占位与说明提示支持 `/` 多级；新建主机弹窗分组输入框占位提示可用 `/` 多级；`modal-desc` 内 `code` 增加深色样式。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 新增：分组列表内拖拽主机到其他分组

**性质**：功能增强（Phase 1 占位数据），纯前端。

**动机**：用户希望在分组树里直接把主机拖到其它分组（含嵌套分组）中重新归类。

**改动**：
1. `sessionStore.ts` 新增 `findGroupById(groups, id)`（递归按 id 查分组）与 `moveHost(hostId, targetGroupId)`：先从原位置递归移除主机，再 push 进目标分组（跨层/嵌套均可）。导出 `moveHost`。
2. `GroupTree.vue` 主机项加 `draggable="true"` + `@dragstart`（写入 `text/host-id`、effectAllowed=move）；分组标题加 `@dragover`（preventDefault + dropEffect=move + 高亮）、`@dragleave`、`@drop`（读取 hostId 调 `moveHost`）。脚本引入 `ref` 管理 `dragOverId` 高亮态。
3. 样式：`.sp-group-title.drag-over` 高亮背景 + 左侧蓝条；`.sp-item[draggable]` 抓取/抓取中光标。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 调整：设置图标采用 VSCode 风格标准齿轮轮廓

**性质**：视觉微调（图标资源），纯前端。

**动机**：上一版齿轮中心孔过大、轮齿像射线，用户仍觉得不像设置齿轮，要求参考 VSCode。

**改动**：`frontend/src/components/icons.ts` 的 `settings` 路径替换为类 VSCode / Material 的标准「描边齿轮」——带轮齿的外圈轮廓 + 中心圆孔（单路径双子形），沿用外层 `fill:none; stroke:currentColor` 线描渲染，轮廓清晰、无太阳既视感。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 调整：设置图标由「太阳」改为真正的齿轮

**性质**：视觉微调（图标资源），纯前端。

**动机**：用户反馈活动栏「设置」图标当前是「小圆 + 八条长射线」，视觉上像太阳而非齿轮，要求换成齿轮样式。

**改动**：`frontend/src/components/icons.ts` 的 `settings` 路径由「圆心 r3 + 八条长射线」改为「本体圆 r6 + 八枚短粗轮齿（stroke-width 2.2）+ 中心填充孔 r2.5」，呈现标准 cog 轮廓。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 验证：拖拽移动主机——真机浏览器端到端确认

**性质**：验证（非改动代码逻辑；仅修正临时调试疏漏）。

**动机**：用户反馈拖拽到其它目录时光标变禁止、无法放置。为确认真实行为，用 Playwright + 真实 Chromium 加载构建产物，以原生 `DragEvent` 模拟「把 prod-web-01 从『生产环境』拖到『测试环境』」。

**结论**：
1. 光标问题已解决——`dragover` 的 `defaultPrevented === true`，说明放置目标正确 `preventDefault`，浏览器不会显示禁止图标。
2. 移动逻辑正确——`drop` 触发 `onDrop` → `moveHost`，等待 Vue 异步刷新后，目标分组确实包含该主机、源分组不再包含（`targetHasMoved=true / sourceStillHas=false`）。

**说明**：调试过程中一度误以为 `moveHost` 不生效，根因是加临时日志时漏写了 `removeFrom(hostGroups.value)` 调用，导致 `moved` 为空提前 return；恢复该调用后逻辑正常。已删除所有临时 `console.log` 与验证脚本、Playwright 依赖。

**验证**：`npm run build` 通过（vue-tsc + vite build）。

## 2026-10-06 修复：拖拽到目标分组时光标变禁止、无法放置

**性质**：交互修复（Phase 1 占位数据），纯前端。

**动机**：用户反馈拖到其它目录时光标变成禁止图标，拖拽无法完成。

**改动**：`GroupTree.vue` 移除 `onDragOver` 中「悬停即展开分组」的响应式状态写入——拖拽过程中 mutate store 会触发 DOM 重排/重渲染，浏览器在重排瞬间丢失当前放置目标，从而显示禁止光标。改为仅在落点时移动主机；同时把 `@dragover/@dragenter` 改为 `.prevent.stop`（确保每次都 `preventDefault`，且阻止冒泡到祖先），放置目标为整个 `.sp-group`（含主机列表区域）。嵌套分组用 `.stop` 防止落点误归父级。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 修复：拖拽放置目标过小、嵌套冒泡与高亮闪烁

**性质**：交互修复（Phase 1 占位数据），纯前端。

**动机**：用户反馈拖拽不好用——原放置目标仅为很细的分组标题条，难以对准；且进入嵌套子分组时高亮会误清、拖到非目标处不生效。

**改动**：`GroupTree.vue` 将 `@dragover/@drop/@dragleave` 从分组标题移到整个 `.sp-group` 容器（含主机列表区域），命中范围更大；用 `.stop` 阻止嵌套分组冒泡，确保落点归最内层分组；新增 `onGroupLeave` 以 `currentTarget.contains(relatedTarget)` 判断，仅在真正离开本分组时清除高亮（避免进入子分组时闪烁）；悬停即自动展开目标分组便于放入嵌套；主机项加 `@dragend` 清理残留高亮。高亮样式改为整块 `.sp-group.drag-over`（左侧蓝条 + 背景），标题同步提亮。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 新增：主机分组标题栏工具（新建分组 / 折叠所有）

**性质**：功能 UI 实现（Phase 1 占位数据），纯前端。

**动机**：用户要求在「主机分组」标题栏，除已有的「新建主机」外，再增加「新建分组」与「折叠所有」两个操作，便于批量整理与收起。

**改动**：
1. `sessionStore.ts` 新增 `createGroup(name)`：新建顶层分组，重名忽略；新增 `collapseAllGroups()`：递归把树内所有分组标记折叠。均导出。
2. `SessionPanel.vue` 标题栏按钮由单个「+」改为图标按钮组：新建分组（folder-plus）、折叠所有（双 chevron-up）、新建主机（plus），常驻显示且带 `title` 提示。
3. 新增「新建分组」弹窗（复用 modal 样式，仅一个名称输入，回车确认）；`collapseAll` 同时收起三段分区与树内所有分组。
4. 样式：原 `.sp-add` 改为 `.sp-tools`/`.sp-tool` 工具栏（图标按钮统一 14px 描边 SVG）。

**验证**：`npm run build` 通过（vue-tsc + vite build，52 modules）。

## 2026-10-06 新增：会话管理三段式面板（类 VSCode 资源管理器）

**性质**：功能 UI 实现（Phase 1 占位数据），纯前端。

**动机**：用户要求"会话管理"面板像 VSCode 资源管理器分三段——第一段主机分组、第二段已连接主机、第三段选中主机的会话（二级），且第三段选中后主窗体切换到该会话。

**改动**：
1. 新增 `frontend/src/stores/sessionStore.ts`：占位数据 `hostGroups`（环境分组→主机，含 `connected`）、`sessions`（hostId→会话）；选中态 `selectedHostId`（决定第三段）、`selectedSessionId`（主窗体跟随）；computed `connectedHosts / selectedHostSessions / selectedSession`；actions `selectHost / selectSession`。
2. 新增 `frontend/src/components/SessionPanel.vue`：三段式渲染——① 主机分组（可折叠，连接状态绿点）② 已连接主机列表 ③ 选中主机的会话列表（二级），点击高亮并联动 store。
3. `SidePanel.vue` 的 `sessions` 分支由双层占位改为 `<SessionPanel />`。
4. `MainArea.vue` 读 `session.selectedSession`：选中会话时显示"会话名 + 主机名"占位，否则提示去选择；占位图标复用 `getPanelIconSvg('sessions')` SVG（修复一处 import 路径 `./components/icons`→`./icons`）。

**验证**：`npm run build` 通过。

**说明**：当前为 Phase 1 占位（数据写死在 store 里）；Phase 4 由 Rust 推送真实主机/连接/会话覆盖即可，组件与 store 接口无需改动。

## 2026-10-06 调整：面板图标由 emoji 换成类 VSCode 线描 SVG

**性质**：UI 视觉调整，纯前端。

**动机**：用户要求 Activity Bar / 面板标题 / 拖拽预览的图标换成类似 VSCode 的线描图标，不使用 emoji。

**改动**：
1. 新增 `frontend/src/components/icons.ts`：8 个面板各对应一组 24x24 viewBox 描边 SVG 路径（`stroke="currentColor"`，颜色继承文字色），导出 `getPanelIconSvg(id)`。
2. `ActivityBar` / `SidePanel` / `App.vue（拖拽 ghost）` 的图标渲染由 `{{ panel.icon }}`（emoji）改为 `v-html="getPanelIconSvg(...)"`，并调整尺寸样式为 SVG（`:deep(.codicon)` 设 20/16/14px）。
3. 各图标近似：会话=终端窗、文件=文件夹、快速命令=闪电、历史=时钟、设置=齿轮、SSH 密钥=钥匙、连接状态=插头、资源监控=折线图。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：标题栏隐藏软件名，仅显示图标

**性质**：UI 微调用，纯前端。

**动机**：用户觉得标题栏显示 "MyTerm" 文字多余，希望只显示图标。

**改动**：`TitleBar.vue` 删除 `<span class="tb-title">MyTerm</span>` 及其 `.tb-title` 样式，仅保留左上角 app 图标（icon.png）。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：收起侧栏后 Activity Bar 图标仍高亮

**性质**：状态一致性 bug 修复，纯前端。

**动机**：用户反馈点击已选中的左侧 dock 图标（连点两次）后，侧栏收起（窗体关），但 Activity Bar 上的图标仍是选中（高亮）状态，视觉不一致。

**根因**：`selectPanel` 在"点击已 active 且栏可见的图标 → 收起该栏"分支（`panelStore.ts`）只置 `showLeftSidebar/showRightSidebar = false`，未把 `target.active` 置 `false`，故侧栏关了但图标保持高亮。

**改动**：收起分支同步 `target.active = false`，使"栏关闭 ↔ 图标不高亮"一致；再次点击同一图标仍走 else 分支重新激活并展开。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：分组改为递归树（多层嵌套 + 缩进 + 逐层折叠）

**性质**：UI 结构升级，纯前端。

**动机**：用户希望像文件夹一样看出层次关系、并支持多层嵌套。

**改动**：
1. `sessionStore.ts`：`HostGroup` 加 `children?: HostGroup[]`（递归）；分组折叠状态 `collapsedGroups` + `toggleGroup` + 递归 `findGroup` 下沉到 store；`createHost` 用 `findGroup` 按名归类（兼容多层）。
2. 新增 `GroupTree.vue`：递归组件，渲染任意层级分组树；分组标题带 chevron 可折叠，主机与子分组按 `depth` 递增 `paddingLeft`（每层 +14px）形成缩进层次；`defineOptions({ name: "GroupTree" })` 支持自引用。
3. `SessionPanel.vue`：第一段列表改用 `<GroupTree :groups="hostGroups" :depth="0" />`；移除组件内分组折叠逻辑（已在 store）。

**说明**：当前占位数据为一层，结构已支持多层嵌套；要产生子分组需后续在分组上提供「新建子分组」入口（本次未做）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：每个分组（HostGroup）可单独折叠

**性质**：UI 交互增强，纯前端。

**动机**：用户希望「主机分组」下的多个分组（如生产环境/测试环境）能各自独立折叠，而非只能整体折叠整个「主机分组」段。类 VSCode 每个文件夹单独收起。

**改动**：`SessionPanel.vue` 新增 `collapsedGroups`（按 group id 记录）与 `toggleGroup(id)`；每个 `.sp-group-title` 变为可点击行，左侧带 chevron（复用 `.sp-caret`，折叠 `rotate(90deg)`），点击 `toggleGroup` 切换该组主机列表 `v-show`；`.sp-group-title` 样式改为 flex 可点击行（hover 高亮标题与 caret）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：分组选择改为自定义深色下拉（弃用原生 datalist）

**性质**：UI 优化，纯前端。

**动机**：用户反馈原生 `datalist` 弹出的分组列表风格（系统/亮色）与 VSCode 深色主题不统一、很怪。

**改动**：`SessionPanel.vue` 弃用 `input + datalist`，改为自定义 combobox：`.group-combo` 内含可输入 `input` 与绝对定位 `.group-pop` 深色浮层（聚焦展开、失焦关闭、选项 `mousedown.prevent` 选中并关闭）；`.modal` 移除 `overflow:hidden` 以允许浮层溢出。保留可填可选语义。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机弹窗布局（描述 + 字段重排 + 密码字段）

**性质**：UI 优化，纯前端（密码为 Phase 1 占位）。

**动机**：用户希望弹窗加描述说明，且字段顺序按重要性排——IP 置顶、主机名沉底，并补上"密码"字段（"填 IP 和密码就能登录"）。

**改动**：
1. `SessionPanel.vue` 弹窗：标题下加 `.modal-desc` 说明文字；字段重排为 **IP → 用户 → 密码 → 端口 → 分组 → 主机名**（IP 最上、主机名最下，placeholder 标注可空）；新增密码行 `type="password"`。
2. `sessionStore.ts`：`Host` 接口加 `password?`；`createHost` 接收并存储 `password`（Phase 4 接入真实 SSH 时使用）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机弹窗端口框隐藏数字增减按钮

**性质**：UI 细节优化，纯前端。

**动机**：用户反馈端口数字框不应显示浏览器原生的上下增减按钮（spinner）。

**改动**：`SessionPanel.vue` 新增 `.modal-row input[type="number"]` 样式隐藏 spinner（`-webkit-appearance:none` + `-moz-appearance:textfield`），保留 `type="number"` 的数字输入语义。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机「分组」字段改为可填可选（combobox）

**性质**：UI 交互优化，纯前端。

**动机**：用户反馈分组不应限定为只能选已有分组，应既能选也能直接填新分组名。

**改动**：
1. `SessionPanel.vue` 弹窗「分组」由 `<select>` 改为 `<input list="host-group-list">` + `<datalist>`（原生 combobox）：可下拉选已有分组名，也可直接输入新名；状态 `hostGroupId` 改名 `hostGroupName`。
2. `sessionStore.ts` `createHost` 参数 `groupId` 改为 `groupName`：按分组名查找已有分组，命中则归入，未命中则新建分组（空名回落「默认分组」）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机改为居中弹窗（modal）而非内联表单

**性质**：UI 交互优化，纯前端。

**动机**：用户反馈点击「+」后弹出框体验更好，内联表单不够聚焦。

**改动**：`SessionPanel.vue`
- 移除列表内的 `.sp-create` 内联表单；状态 `creatingHost` 改名 `showHostDialog`，`startCreateHost` 改名 `openHostDialog`。
- 模板末尾用 `<Teleport to="body">` 渲染居中弹窗：半透明遮罩（点击遮罩关闭）+ 卡片「新建主机」，含主机名/分组(select)/地址/用户/端口 字段，回车确认、取消/确定按钮。
- 样式：删除 `.sp-create*` 系列，新增 `.modal-mask / .modal / .modal-title / .modal-body / .modal-row / .modal-actions .btn(.ok)`（VSCode 深色风格，确定按钮高亮蓝）。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：新建主机「+」按钮改为常驻显示

**性质**：UI 细节优化，纯前端。

**动机**：用户反馈 hover 才出现的「+ 新建主机」按钮不易发现，应一直显示。

**改动**：`SessionPanel.vue` `.sp-add` 移除 `opacity: 0` 与 `.sp-head:hover .sp-add { opacity: 1 }`，改为 `opacity: 1`（默认 `#a6adc8`），保留 `.sp-add:hover` 背景/前景高亮反馈。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：入口语义改为「新建主机」（连接即会话，会话随连接自动产生）

**性质**：UI 功能修正，纯前端（Phase 1 占位）。

**动机**：用户澄清本意是"新建主机"——多数终端软件里连接一台主机即等于创建一个会话；"已连接主机""活动会话"应由连接状态自动派生，不该手动新建会话。故把上轮的「+ 新建会话」入口改为「+ 新建主机」。

**改动**：
1. `sessionStore.ts`：`Host` 接口加 `address / user / port` 字段（为 Phase 4 真实连接预留）；`createSession` 改为 `createHost(payload)`，新建即 `connected: true`，并自动 push 一个默认 `bash` 会话（`sessions`），随即 `selectHost`+`selectSession` 切到该主机/会话——即"已连接主机"与"活动会话"自动出现。
2. `SessionPanel.vue`：「主机分组」段标题右侧加 VSCode 风格 `+`（新建主机），点击展开内联多行表单（主机名 / 分组选择 / 地址 / 用户 / 端口）；「会话」段原 `+` 与内联表单移除（会话不再手动新建）。

**说明**：Phase 1 仍为前端占位（新建即模拟已连接）；Phase 4 接入 Rust 时把 `createHost` 对接真实 SSH 连接即可，已连接主机与活动会话的逻辑无需改动。

**验证**：`npm run build` 通过。

**性质**：UI 功能补全，纯前端（Phase 1 占位）。

**动机**：用户反馈没有新建会话入口。当前项目为 Phase 1 纯前端占位（`main.rs` 无 PTY/Session/连接命令，`sessionStore` 全为占位数据），尚无真实 SSH 连接后端。

**改动**：
1. `sessionStore.ts` 新增 `createSession(name, hostId)`：在 `sessions` 生成一项（id 含时间戳+自增），并自动 `selectHost`+`selectSession` 切到新会话。
2. `SessionPanel.vue`「会话」段标题右侧加 VSCode 风格 `+` 按钮（hover 显示，`.sp-head:hover .sp-add`）；点击在列表顶部展开内联表单（会话名输入 + 已连接主机选择 + 确定/取消），回车或 ✓ 确认、✕ 取消。默认主机取当前选中的已连接主机，无则取首个。

**说明**：目前新建仅在前端 store 生成占位项，未真正建立 SSH 连接；待 Phase 4 接入 Rust 时把 `createSession` 对接真实连接即可。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：折叠指示器改为 VSCode 风格细 chevron

**性质**：UI 细节优化，纯前端。

**动机**：用户认为展开/折叠指示用 VSCode 的下箭头/右箭头 chevron 比实心三角（▾/▸）更精致。

**改动**：`SessionPanel.vue` 三段 caret 由字符 `▾/▸` 换成内联 SVG chevron（线条 `stroke`）；`.sp-caret` 样式为 16px 方块居中，`.sp-caret .chev` 加 `transform` 过渡，`.sp-caret.is-collapsed .chev` 折叠时 `rotate(90deg)`（朝下→朝右），并加 `.sp-head:hover .sp-caret` 高亮。

**验证**：`npm run build` 通过。

## 2026-10-06 调整：会话管理三段均可折叠（类 VSCode 资源管理器）

**性质**：UI 交互增强，纯前端。

**动机**：用户希望三段（主机分组 / 已连接主机 / 会话）能像 VSCode 资源管理器分区一样点击标题收起。

**改动**：`SessionPanel.vue` 把单一 `showGroups` 改为 `collapsed` 响应式对象（groups/connected/sessions 三段独立折叠）；每段标题点击 `toggle(key)` 切换展开/收起，左侧 caret 指示状态（▾ 展开 / ▸ 折叠）。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：双击标题栏不最大化（startDragging 吞掉 dblclick）

**性质**：交互 bug 修复，纯前端。

**动机**：上轮已加 `@dblclick="toggleMax"`，但双击标题栏仍不能最大化。

**根因**：`startDragging()` 须在 `mousedown` 同步调用，且会启动 OS 拖拽会话、吞掉随后的 `dblclick` 事件，导致容器 `@dblclick` 不触发。

**改动**：`onDragStart` 记录上次 mousedown 时间与坐标，若本次与上次间隔 <300ms 且位移 <8px（双击序列），跳过 `startDragging`，让浏览器正常派发 `dblclick` → `toggleMax`；普通单击拖拽只有一次 mousedown，不受影响。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：标题栏窗口控制按钮无响应 + 双击不最大化

**性质**：Tauri 配置缺失 + 交互补全，Rust 侧需重编。

**动机**：用户反馈标题栏最小化 / 最大化 / 关闭按钮点击无反应，双击标题栏也不能最大化。

**根因**：项目从未创建 Tauri 2 的 capabilities 文件。Tauri 2 默认拒绝所有 IPC 命令，`getCurrentWindow().minimize / toggleMaximize / close / startDragging` 的调用被静默 reject（Promise 不抛到 UI），故按钮全无反应；而纯前端布局按钮（改 store）正常。上一轮移除 `data-tauri-drag-region` 后，双击最大化从未自行实现。

**改动**：
1. 新增 `capabilities/default.json`：授权 `core:default` 及窗口 `allow-start-dragging / minimize / maximize / unmaximize / toggle-maximize / set-fullscreen / close`。
2. `tauri.conf.json` 主窗口显式 `label: "main"`，与 capability 的 `windows: ["main"]` 匹配。
3. `TitleBar.vue`：容器加 `@dblclick="toggleMax"` 实现双击最大化；`.tb-left` / `.tb-right` 加 `@dblclick.stop` 避免双击按钮时误触发最大化。

**验证**：前端 `npm run build` 通过。Rust 侧须重新编译（`cargo run` / `dev:all`）以使 capabilities 在 `generate_context!()` 编译期嵌入生效。

## 2026-10-06 修复：点击 dock 图标偶发无反应 / 误 dock 到对侧并关栏

**性质**：交互 bug 修复，纯前端。

**动机**：用户复现——① 点击"快速命令"首次无反应、再点才生效；② 点击"设置"后该面板被 dock 到左侧、右侧栏整栏关闭。

**根因**：`didDrag` 在 `pointermove` 中**任意微小移动**即置 `true`（无阈值），且 `pointerdown` 立即广播 `dock-drag-start`。点击图标时鼠标轻微抖动也会让 `didDrag=true`：
- `onIconPointerUp` / `onHeaderPointerUp` 据此误调 `dockPanelByX(panel, clientX≈ActivityBar 左区)` → `dockSideFromX` 判 `left`，把右侧面板误 dock 到左侧并关掉原右栏（现象②）；
- `onIconClick` / `onHeaderClick` 因 `didDrag=true` 跳过 `selectPanel`（现象①"无反应"），下次点击才因 `didDrag` 已复位而生效。

**改动**：`ActivityBar` / `SidePanel` 的 `pointerdown` 仅记录起点、不再立即广播 `dock-drag-start`；`pointermove` 增加 4px 阈值，仅当移动超过阈值才置 `didDrag=true` 并广播 `dock-drag-start`+`dock-drag-move`（纯点击不进入拖拽、不显示 ghost、不误 dock）。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：点击 Activity Bar 图标误触发 dock 关闭整栏

**性质**：交互 bug 修复，纯前端。

**动机**：用户反馈"启动后点击历史命令图标，资源监控窗口整栏关闭"。实际是单纯点击图标也会触发 dock 逻辑。

**根因**：`ActivityBar.onIconPointerUp` / `SidePanel.onHeaderPointerUp` 在 `pointerup` 时**无条件**调用 `store.dockPanelByX`，未判断本次是否真发生拖拽。单纯点击（未移动）也调用了它；点击位置落在 Activity Bar（左区域），`dockSideFromX` 判为 `left`，于是把原本 `right` 的面板 dock 到 `left`，并按 VSCode 风格关闭原右栏（`showRightSidebar = false`），表现为整栏消失。`onIconClick` / `onHeaderClick` 的 `didDrag` 去重只阻止了 `selectPanel`，没阻止 `dockPanelByX`。

**改动**：`onIconPointerUp` / `onHeaderPointerUp` 仅在 `didDrag`（真正发生过移动）时才调用 `dockPanelByX`；单纯点击只由 `onIconClick` / `onHeaderClick` 走 `selectPanel`（切换 active），不再误 dock、不再误关栏。

**验证**：`npm run build` 通过。

## 2026-10-06 修复：Rust 编译失败（tauri-build 版本与 tauri 对齐）

**性质**：构建修复，仅 Cargo 配置。

**动机**：`cargo run` 报 `cannot find function \`default_window_icon_from_app_icon_resource\` in module \`tauri::image\``，`generate_context!` 引用了 tauri-build 未生成的函数，整次编译失败、无法启动应用。

**根因**：tauri 与 tauri-build 的版本号已解耦。本工程 `tauri = "=2.12.1"`，而 crates.io / rsproxy 镜像中 `tauri-build` 最高仅 **2.7.1**（之后直接 `3.0.0-alpha.3`）；原 `tauri-build = "2"` 解析到 2.6.3，其 codegen 生成的函数名与 tauri 2.12.1 宏期望的不符。另：`bundle.icon` 必须含 `.ico`（Windows 上 `generate_context!` 需要嵌入图标资源），已补 `icons/icon.ico`。

**改动**：
- `tauri.conf.json` 的 `bundle.icon` 加入 `icons/icon.ico`。
- `Cargo.toml` 的 `tauri-build` 锁定为 `=2.7.1`（tauri 2.12.1 的配套 build 版本），镜像可获取。

**验证**：`cargo build` 成功（`Finished dev profile [unoptimized + debuginfo]`）。

**注意**：cargo 不允许用同一 registry 定义两个 source id，故 `[patch.crates-io]` 指向官方源的方案不可行；直接锁定 `tauri-build = "=2.7.1"` 即可对齐。

## 2026-10-06 修复：标题栏不可拖拽 + 拖走后原栏不隐藏

**性质**：交互 bug 修复，纯前端。

**动机**：上轮 VSCode 风格改完后用户反馈两点——① 自定义标题栏点击无法拖拽移动窗口；② 面板拖到右侧后左侧 dock 未隐藏。

**根因与改动**：
1. **标题栏拖不动**：`data-tauri-drag-region` 在当前 Tauri 2 / Windows 环境下未触发窗口拖拽。改为在 `TitleBar.vue` 标题栏容器 `@mousedown="onDragStart"`，主动调用 `@tauri-apps/api` 的 `getCurrentWindow().startDragging()`（仅 Tauri 环境生效）；所有按钮 / 下拉项保持 `@mousedown.stop` 阻止冒泡到标题栏，避免误触拖拽；移除失效的 `data-tauri-drag-region` 属性。
2. **拖走后原栏不隐藏**：拖拽释放时 `ActivityBar` / `SidePanel` 早已调用 `store.dockPanelByX`，但 `dockSideFromX` 要求指针必须落在"对侧侧栏像素区域"内才算 dock，落点在中部主区即返回 `null`（整次拖拽取消），导致 `dockPanel` 从未执行、原栏不隐藏。放宽判定：落点在中线右侧即判为 `right`（左侧同理），贴合"拖到右边"的直觉。

**验证**：`npm run build` 通过（`vue-tsc` + `vite build`）。

**注意**：标题栏拖拽仅在 Tauri 运行时生效；浏览器 vite 预览下 `startDragging` 被忽略。Activity Bar 上的面板 icon 始终保留（用于切回视图），拖走后消失的是对应侧栏（SidePanel）本身。

## 2026-10-06 VSCode 风格 UI 改进（拖走收起栏 + 半透明 dock + 自定义标题栏）

**性质**：交互/视觉重构，纯前端 + `tauri.conf.json` 一处。

**动机**：用户要求更贴近 VSCode 的三项改进。

**关键改动**：
1. **拖走后原栏隐藏（需求1）**：`panelStore` 新增 `showActivityBar` / `showLeftSidebar` / `showRightSidebar` 栏显隐状态；`activeLeftPanel` / `activeRightPanel` 由"自动激活第一个未隐藏面板"改为纯 computed（不再写 side effect）；`dockPanel` 拖到新栏后把旧栏 `showXSidebar=false`（收起）、新栏 `true`（展开）；`selectPanel` 点击已 active 且栏可见时收起该栏（VSCode：再点折叠侧栏）。
2. **统一半透明 dock 风格（需求2）**：`ActivityBar` 与 `SidePanel` 背景由 `#1e1e2e` 改为 `rgba(30,30,46,0.72)` + `backdrop-filter: blur(12px)`（VSCode 毛玻璃侧栏观感）。
3. **自定义标题栏（需求3）**：新增 `TitleBar.vue`——左侧 logo+标题+菜单栏（文件/编辑/视图/帮助），"视图"菜单含"切换活动栏/主侧栏/辅助侧栏"布局开关；右侧布局开关按钮（≡ ◧ ◨）+ 窗口控制（最小化/最大化/关闭，用 `@tauri-apps/api` 的 `getCurrentWindow`）。`App.vue` 布局改为 column（TitleBar 在上 + `.workbench` 横向容器在下），侧栏/活动栏 `v-show` 接入 `show*` 状态，splitter 的 `v-if` 同步。`tauri.conf.json` `decorations: true → false` 启用自定义标题栏（标题栏 `data-tauri-drag-region` 提供拖拽）。
4. **依赖**：`frontend` 安装 `@tauri-apps/api@2` 供窗口控制；标题栏按钮在浏览器 vite 预览（无 `__TAURI_INTERNALS__`）自动忽略窗口控制，避免报错。

**约束与权衡**：
- 窗口控制仅在 Tauri 运行时生效；`decorations=false` 后窗口边框/拖拽完全由自定义标题栏负责。
- `activeLeftPanel`/`activeRightPanel` 去掉 auto-activate 后，某栏无 active 面板即返回 `null` → 侧栏隐藏；点活动栏对应 icon 可重新展开（栏 `show*` 置 true）。
- 验证：`npm run build` 通过（`vue-tsc` + `vite build`）；`cargo build` 在 `decorations=false` 下重编成功（`Finished dev profile in 2.99s`）。

## 2026-10-06 拖拽 dock 增加跟随鼠标的 ghost 预览

**性质**：交互/视觉优化，纯前端。

**现象**：拖拽面板 dock 时只有到达目标栏才显示蓝色高亮，拖拽过程中看不到"拿起了什么"，缺少实时反馈。

**关键改动**：
1. 新增 `dock-drag-start` 事件：`ActivityBar` 的 icon `pointerdown`、`SidePanel` 的标题区 `pointerdown` 各广播一次（detail 含 `x, y, panelId`）；`dock-drag-move` 事件补充 `y` 坐标。
2. `App.vue` 维护 `draggingGhost`（panelId/x/y）+ `ghostPanel` computed；监听 `dock-drag-start/move/end`，渲染一个 `position: fixed`、`pointer-events: none` 的 `.drag-ghost` 预览卡片，跟随指针并偏移 14px 避免遮挡；落点蓝色高亮（`dockHint`）保留。
3. 源元素拖拽中半透明反馈：`.activity-icon.dragging`（opacity 0.35）、`.panel-header.dragging`（opacity 0.5 + 底色）。

**约束与权衡**：ghost 用 `transform: translate` 固定偏移 + `left/top` 跟随，拖拽时每帧更新；`pointer-events: none` 保证不拦截指针事件。`dockSideFromX` 仍只用 x 判定落点，不受影响。

**验证**：`npm run build` 通过（`vue-tsc` 类型检查 + `vite build` 均成功）。

## 2026-10-06 修复窗口内容"半屏"（`#root` 高度链断裂）

**性质**：布局缺陷修复，纯 CSS。

**现象**：应用窗口内容只渲染在顶部约 1/3，下方为大片黑底空白。

**根因**：`App.vue` 模板最外层为 `<div id="root">` 包裹层，但全局样式仅给 `html, body, #app` 设定了 `height: 100%`，遗漏 `#root`。于是高度链断裂：`#app`(100%) → `#root`(height auto) → `.app-layout`(`height: 100%` 相对 auto 失效)。`.app-layout` 退化为内容高度，仅渲染约面板内容高度，其余露出 `body` 的 `#11111b` 背景。

**关键改动**：`frontend/src/App.vue` 全局样式选择器 `html, body, #app` → `html, body, #app, #root`。

**约束与权衡**：保留 `#root` 包裹层（改动最小）；亦可去掉该层让 `.app-layout` 直挂 `#app`，但涉及模板结构改动，未采用。Vite HMR 即时生效。

## 2026-10-06 一条命令启动前后端（concurrently 包装）

**性质**：开发体验优化（仅脚本），零业务代码 / 零工程结构改动。

**背景/动机**：本工程 `tauri.conf.json` 位于根目录（非 Tauri 标准 `src-tauri/` 子目录），`@tauri-apps/cli` 的 `tauri dev` 因目录探测（`must contain a tauri.conf.json ... in any subfolder`）不可用；`cargo run` 也只编译运行 Rust，不会自动拉起 Vite。用户希望一条命令启动前后端。

**关键改动点**（`frontend/package.json`）：
1. 新增 devDependency `concurrently`。
2. scripts 新增：
   - `"rust": "cd .. && cargo run"`（切到工程根启动 Rust 后端）
   - `"dev:all": "concurrently -k -n vite,rust -c blue,green \"npm:dev\" \"npm:rust\""`（并行启动 Vite 与 Rust，任一方退出即杀掉全部）
3. 移除在非标准结构下不可用的 `"tauri"` 脚本（其 `tauri dev`/`tauri build` 均会因子目录探测失败）。

**用法**：
```bash
cd d:\RustWork\myterm\frontend
npm run dev:all
```

**约束与权衡**：
- `concurrently` 并行拉起 Vite 与 `cargo run`；因 `target/` 已缓存，Rust 端增量启动约秒级，窗口打开时 Vite（默认 5173）通常已就绪。
- 官方 `tauri dev` 会先等待 `beforeDevCommand`（前端）完成再启动 Rust，体验更稳；实现该体验需把工程迁移到标准 `src-tauri/` 结构（移动 Cargo.toml/build.rs/src/capabilities/icons/tauri.conf.json 到 `src-tauri/`，届时 conf 中既有的 `../frontend` 路径即正确）。属较大改动，按需另做。

## 2026-10-06 验证 `cargo build` 并修复两处工程级阻断

**性质**：验证 + 依赖/资源修复，无业务逻辑改动。

**背景/动机**：上一轮补齐 Tauri CLI 后，运行 `cargo build` 验证完整工具链，暴露两处阻断（均非工具链缺失，而是工程自身问题）。

**关键改动点**：
1. **缺失 `icons/icon.ico`**：`tauri-build` 生成 Windows 资源文件需 BMP 编码（3.00 格式）的 `icon.ico`，但 `icons/` 仅有 `icon.png`。先后用 `png-to-ico`、`to-ico` 生成的均为 PNG 压缩型 ICO，`rc.exe` 报 `RC2175 : not in 3.00 format`；最终用 Pillow（`python -c` 调 `PIL`）从 `icon.png` 生成标准 BMP 多尺寸 `icon.ico`（16/24/32/48/64/128/256），`rc.exe` 通过。
2. **传递依赖版本错配（无 `Cargo.lock`）**：`Cargo.toml` 精确锁 `tauri = "=2.11.0"`，但工程无 `Cargo.lock`，cargo 把传递依赖浮动到最新（codegen 2.7.1 / runtime-wry 2.11.3）。`generate_context!` 宏自 2.11.x 起生成对 `tauri::image::default_window_icon_from_app_icon_resource` 的调用，而该函数直到 **Tauri 2.12.x** 才在主 crate 的 `image` 模块引入，故 `tauri 2.11.x` 系列根本无法编译（`E0425`）。
   - 修复：`Cargo.toml` 中 `tauri = "=2.11.0"` → `"=2.12.1"`；`tauri-build = "=2.6.3"` → `"2"`（放开约束，cargo 选中兼容的 2.7.1）。`2.12.1` 为最新稳定 2.x 且含该函数。
3. **CLI 对齐**：`@tauri-apps/cli` 由 `2.11.0` 升到 `2.12.1`，与运行时版本一致。

**约束与权衡**：
- 升级 `tauri` 主依赖到 `2.12.1` 是使工程可编译的必要修复：原 `=2.11.0` 组合（缺 `Cargo.lock`）本身不可编译。若需严格回到 2.11.x，必须恢复与之兼容的旧 `Cargo.lock`（精确锁定 codegen/macros 旧版本），而非仅靠 `=2.11.0` 主 crate。
- `cargo build` 已生成并提交 `Cargo.lock`，建议保留以保证可复现构建。
- 验证结果：`cargo build` 成功（`Finished dev profile [unoptimized + debuginfo] target(s) in 1m 00s`）。

## 2026-10-06 开发基础环境就绪（Tauri CLI / 系统依赖核验）

**性质**：开发环境 / 工具链补齐，纯配置，零业务代码改动。

**背景/动机**：检查 Phase 1 运行环境时确认 `cargo tauri` CLI 缺失（执行 `cargo tauri dev` 报错 `no such command: tauri`），其余系统依赖齐全。

**关键改动点**：
1. 安装官方 npm 版 Tauri CLI `@tauri-apps/cli@2.11.0`（与工程锁定的 `tauri` 2.11.0 版本一致），为预编译二进制，比 `cargo install tauri-cli` 源码编译更快更稳。
2. `frontend/package.json` 新增该 CLI 为 devDependency，并在 scripts 增加 `"tauri": "tauri"`。此后 `npm run tauri dev` / `npm run tauri build` 等价 `cargo tauri dev` / `cargo tauri build`。

**约束与权衡**：
- 系统依赖已核验齐全，无需安装：MSVC 链接器（`C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64\link.exe`）、WebView2 Runtime（`C:\Program Files (x86)\Microsoft\EdgeWebView\Application\154.0.4258.53`）。
- 前端依赖此前已 `npm install`（`esbuild` postinstall 被 allowScripts 策略拦截，但二进制已随包自带，`npm run build` 实测通过）；`vue-tsc` 类型检查与 `vite build` 均成功。
- 验证：`node_modules/.bin/tauri --version` 输出 `tauri-cli 2.11.0`。
- 未采用 `cargo install tauri-cli`：在 Windows 上源码编译 CLI 需拉取并编译大量依赖（含可能触发 openssl-sys / perl 等构建工具问题），风险与耗时均高；npm 预编译版是 Tauri 官方提供的等价方案。

## 2026-10-06 Phase 1 修复 dock 拖拽缺陷（Activity Bar / 侧栏标题区不一致 + 高亮缺失）

**性质**：Phase 1 缺陷修复，纯前端，零新依赖、零 Rust 改动。

**背景/动机**：检查 Phase 1 验收时发现 4 处 dock 拖拽相关缺陷：① 侧边面板标题区只绑定 `selectPanel`，未实现「拖拽 dock 到另一栏」（验收明确要求「面板标题区可拖」）；② ActivityBar 拖拽结束仍会触发 `@click` 导致 `selectPanel` 误选中、状态反复；③ `dock-drag-move` 事件广播后无人消费，状态 B 要求的「目标栏高亮提示」未实现；④ 拖拽坐标只用窗口中线硬判，鼠标落在主区也强制归边，未实现「主区松手取消」。

**关键改动点**：
1. `panelStore.ts` 新增 `dockSideFromX(clientX)`（唯一坐标判定来源：左栏右边界 = Activity Bar 48px + leftWidth；右栏左边界 = innerWidth - rightWidth；中间主区返回 null 表示取消）与 `dockPanelByX(id, clientX)`（复用判定，主区不调用 dockPanel）。ActivityBar 与 SidePanel 标题区共用同一判定，行为一致。
2. `ActivityBar.vue` 改用 `store.dockPanelByX`；新增 `didDrag` 标志，拖拽中发生过移动则 `onIconClick` 跳过，避免拖拽结束误触 `selectPanel`；`pointerup` 广播 `dock-drag-end`。
3. `SidePanel.vue` 标题区从 `@pointerdown.capture="store.selectPanel(...)"` 改为完整 Pointer Events 拖拽（down/move/up + click 区分），复用 `store.dockPanelByX`；新增 `highlight` prop 接收高亮状态；根元素与标题区加 `dock-hint` 蓝色高亮（box-shadow 不影响布局）。
4. `App.vue` 监听 `dock-drag-move`（用 `store.dockSideFromX` 实时高亮目标栏）与 `dock-drag-end`（清高亮）；分割条 `pointerup` 顺带清高亮兜底；两处 `SidePanel` 传入 `:highlight`。

**约束与权衡**：
- 坐标判定放 store 而非组件内，保证 Activity Bar 与侧栏标题区两处拖拽行为一致，且主区取消逻辑只有一份事实来源。
- 高亮用 `box-shadow` 而非 `outline`/`border`，避免改变布局盒尺寸触发重排。
- `didDrag` 区分点击与拖拽是 Pointer Events 拖拽的常见去重手段，比单纯依赖 `click` 更稳（拖拽后浏览器仍会派发 click）。
- 未新增 composable 文件：两处拖拽逻辑短且各自需要 store/宽度，内联在组件内符合「非必要不新建文件」；若后续 Phase 2+ 拖拽模式增多再考虑抽 `useDockDrag`。
- 验证：`npm run build` 通过（vue-tsc 类型检查无 error，vite build 34 modules，dist 77KB JS + 3KB CSS）。

## 2026-10-05 Phase 1 — Tauri 空壳 + VSCode 左中右三栏布局骨架（完成）

**性质**：Phase 1 代码迭代完成。核心交付 — `cargo tauri dev` 跑通完整应用窗口弹出。

**背景/动机**：PROMPT_TEMPLATE Phase 1 定义的目标是 Tauri 空壳 + Vue 3 左中右三栏布局 + Activity Bar 8 icon + Panel store + 拖拽 dock + 分割条可拖拽调宽。Phase 1 零业务后端（没有 PTY、没有 Term、没有 Session、没有 tokio spawn），只有完整 UI 骨架和 Pinia 状态管理，为 Phase 2 接主区 Pane/Canvas 做容器准备。

**关键改动点**：

1. **Cargo.toml tauri 生态链精确锁定**：`tauri = "=2.11.0"`（MSRV 1.77.2，edition 2021）；`tauri-build = "=2.6.3"`（tauri 2.11.0 自身声明的兼容范围 `^2.6.0`，注意不是 `=2.11.0`）；子 crate 通过 `cargo update --precise` 强制锁定（tauri-runtime 2.11.3、tauri-runtime-wry 2.11.3、tauri-macros 2.6.3、tauri-utils 2.9.3）。原因：不锁的话 Cargo 会把 tauri-runtime/tauri-runtime-wry 拉到 2.12.1（内部 API 已不兼容 2.11.0），导致 `UnexpectedMenuKind` 等 19 个编译错误。
2. **tauri.conf.json 字段名修正**：WebView2 参数从 tauri 1.x 的 `additionalArguments`（数组）改为 tauri 2.x 的 `additionalBrowserArgs`（空格分隔的字符串）；`startDraggingEnabled` 和 `webviewUrlIsolation` 是 tauri 1.x 字段，2.x 已移除；`bundle.icon` 必须非空数组（空数组导致 proc macro panic），补 `icons/icon.png`。
3. **Linux Tauri 全套 dev 依赖安装**：`libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libvpx-dev libxdo-dev libatk1.0-dev libatk-bridge2.0-dev libpango1.0-dev libcairo2-dev libgdk-pixbuf2.0-dev libepoxy-dev libssl-dev build-essential`（运行时库已存在，缺的是 .pc 文件和头文件）。
4. **图标占位文件**：64×64 RGBA PNG（tauri::generate_context! 要求严格 RGBA，RGB 三通道会 panic）。
5. **环境链最终状态**：Node 24.21 + npm 11.19 + Rust 1.99.0 + tauri-cli 2.11.5（1.99 是 edition2024 支持的最低版本下限，之前 1.81 跑不过 dlopen2 0.8.2 edition2024）。
6. **前端 Vue 3 骨架（Phase 1 之前已创建）**：ActivityBar（8 icon + 拖拽 dock）+ SidePanel（左/右栏面板 + 双层会话占位）+ SplitBar（可视分割条）+ MainArea（占位"主区（终端区域）"）+ panelStore（Pinia store：INITIAL_PANELS 8 个固定面板、独占模式 selectPanel、dockPanel、hidePanel/showPanel）。
7. **构建验证结果**：`npm run build` 通过（34 modules，dist 76KB JS + 3KB CSS，Node 24 下 vue-tsc + vite 无 EBADENGINE 警告）；`cargo check` 通过；`cargo clippy -- -D warnings` 零 warning；`cargo tauri dev` 2m09s 编译完成 → 窗口弹出（运行时 GLib/libEGL/dconf 警告是 Linux webkit2gtk 权限问题，非致命）。

**约束与权衡**：

- **为什么不升级到 tauri 2.12.x 或 3.x**：2.12.x 内部子 crate（tauri-runtime、tauri-runtime-wry、tauri-macros）已升级到 edition2024，且 API 有不兼容变更（tauri 2.12.0 本身声明 MSRV 1.90）；3.x 是 alpha 阶段（3.0.0-alpha.2）且需要 MSRV 1.95，生产项目不能用 alpha。最终选 tauri 2.11.0 是稳定 release、MSRV 1.77.2、edition 2021、API 稳定的最低可用版本。
- **为什么精确锁定子 crate 版本**：tauri = "=2.11.0" 的 Cargo.toml 里声明的是 `tauri-runtime ^2.11.0`，Cargo 会拉到满足范围的最高版本（2.12.1），导致内部 API 不兼容。必须用 `cargo update --precise` 把整个生态链锁到与 tauri 2.11.0 同时发布的版本。
- **为什么 Node 24 下仍然用 vite 5.3**：Node 24 完全支持最新 vite（6.x），但当前 vite 5.3 build 已经稳定通过，没必要在 Phase 1 收尾阶段升级引入新变量。vite 5.3 的 CJS Node API deprecation 警告不影响构建产物。
- **为什么保留 tauri.conf.json 里的 WebView2 参数**：`--force-gpu-rasterization` 等 4 个参数强制 GPU 加速（CODING_STANDARD 9.7 硬约束），虽然 Linux 下可能因 /dev/dri 权限失效，但 Windows/Mac 上能生效；Linux 下 WebKit2GTK 也有独立的 GPU 渲染路径，参数保留有意义。
- **磁盘空间警告**：debug build 后 target/ 约 2.3G，/home 分区只剩约 2.3G（67G 总 / 62G 已用）。release LTO build 会更大，建议定期 `cargo clean` 或将 CARGO_TARGET_DIR 指向其他分区。

---

## 2026-10-03 预开发阶段 — 项目初始化 + 规范/架构/提示词三件套确立（汇总）

**性质**：预开发阶段，一行代码没写。所有改动集中在三份文档（PROMPT_TEMPLATE.md / CODING_STANDARD.md / AICHANGELOG.md）的反复打磨，从最初的 eframe 技术栈 → 最终确定 Tauri + Vue 3 + Canvas 2D 技术栈，从纯终端定位 → VSCode 级完整 IDE 布局。

**背景/动机**：用户一开始说"类似 WindTerm 的 Rust 终端"，几轮澄清后真实目标是 VSCode 级 IDE（activity bar + 可拖拽到左右侧的面板 + 多 tab + 拖拽分屏 + 远程文件树 + 资源监控 + SSH 密钥管理）。性能要求 Xshell/WindTerm 级别（cat 大文件也要 45fps+）。不能用 egui_term。后端 Rust 核心 100% 保留。

**关键改动点（按时间线）**：

1. **规范三件套创建**：PROMPT_TEMPLATE.md（团队迭代指令模板）+ CODING_STANDARD.md（Rust 编码规范）+ AICHANGELOG.md（变更记录）。CODING_STANDARD 总则 13 条（AI 铁律）+ 20 节（架构扩展原则 → clone 约束 → 性能硬约束 → Canvas 绘制约定 → 检查清单）。
2. **规范从原则升级为可执行约束**：clone 决策顺序 4 步（引用 → move → Arc → clone）+ 硬性禁止场景 + 成本速查表；Session trait 统一抽象 + 7 条架构扩展原则（加新后端不修改 SessionManager）。
3. **技术栈切换**：eframe/egui → Tauri 2.x + Vue 3 + Canvas 2D。后端 Rust 核心 100% 保留（alacritty_terminal + russh + portable-pty + tokio）。Canvas 2D 直接绘制终端（禁止 xterm.js DOM 渲染）。
4. **产品形态确立**：VSCode 级布局 — Activity Bar（8 个 icon：会话/文件/快速命令/命令历史/设置/SSH 密钥/连接状态/资源监控）+ 左中右三栏（独占模式，每个面板独立 dockSide 可拖拽切换）+ 主区 Pane（Tab Bar + Canvas 2D）+ 拖拽分屏。会话管理是双层面板（上层主机列表 + 下层选中主机的会话详情）。
5. **Canvas 批量绘制优化**：行级脏标记（dirty_rows: BitSet）+ bincode 二进制序列化 + 连续同色分块绘制（100 cell 从 200 次 API 降到 ≤6 次）+ 离屏滚动（drawImage 上移，60fps 连续刷大文件零丢帧）。
6. **全面性能硬约束 4 维度 17 条红线**：Rust 后端（channel 硬容量 256、Vec 预分配、热路径禁 format!/Box、spawn 数量上限、锁 ≤1ms）+ Tauri/WebView2（GPU 强制加速、禁透明/毛玻璃、rAF 无脏数据跳过、Canvas 禁抗锯齿）+ Vue/Pinia（markRaw snapshot、v-show 替 v-if、禁深度 watch、CSS containment）+ 构建（release profile 4 项参数、log max_level_warn、esbuild + 关 source map、包体积目标）。6 项性能基准测试（每 Phase DoD 必须跑）。
7. **Phase 路线图 9 个阶段，前端驱动顺序**：Phase 1（Tauri 空壳 + VSCode 布局骨架）→ Phase 2（主区 Pane + Tab Bar + Canvas 灰框 + 分屏 + tab 拖拽）→ Phase 3（本地 PTY + Term + Canvas 真实绘制）→ Phase 4（SessionManager + 会话面板接真实数据）→ Phase 5（SSH）→ Phase 6（SFTP + 密钥 + 连接状态 + 资源监控）→ Phase 7（Config + 主题）→ Phase 8（滚动 + 选择 + 复制粘贴）→ Phase 9（快捷键 + 命令面板）。Phase 1-2 零业务后端。
8. **PROMPT_TEMPLATE 清理**：删除代码片段（Pinia store interface 等）改为纯文字描述；删除"已完成阶段摘要"重复表格（变更记录统一写 AICHANGELOG）；清除"原/旧/之前"等历史对比措辞（预开发阶段不提过去版本）。

**约束与权衡**：

- **为什么 Tauri + Vue 而不是 eframe**：eframe 生态没有 activity bar、侧边面板可拖拽、VSCode 级 dock 布局的现成组件，全部自造轮子工作量 3-5 倍；但 Tauri 的终端渲染比 egui OpenGL 光栅化慢约 1.5 倍，弱机器差距略大。最终 Canvas 批量攒包策略 + 构建硬约束可缩小差距到 egui 的 80-90%。
- **为什么 Phase 1-2 先搭骨架后接后端**：Canvas 2D 要画在 Vue `<canvas>` 元素上，后端先写一堆代码时前端还没容器放，会导致返工；前端驱动可快速验证布局（改 CSS 比重写 Rust 快 10 倍）。
- **channel 硬容量 256 的值**：256 对应 16ms × 16KB/s 终端输出（极端 burst），满了丢消息比撑爆内存好 — 终端输出是实时流，丢几行比程序崩溃可接受。
- **spawn 数量上限**：活跃 pane × 2 + 3，严格限制防止 flush 循环里偷偷 spawn 导致线程爆炸。
- **性能基准 fps 目标 45fps**：60fps 是理想但弱机器达不到，45fps 是兼顾强弱机器的底线，弱机器 fallback 到 30fps 但不允许低于。
- **Canvas 连续同色分块绘制放前端 draw 阶段**：Rust 后端只负责输出 grid snapshot，分块逻辑在 CanvasRenderer 里统一处理，后端更简单；bincode 序列化 Phase 3 实现时前端需要 `@dao-xyz/borsh` 或类似库解码。
- **AICHANGELOG 汇总成一条**：15 条预开发记录全是规范调整，一行代码没写，汇总成"预开发阶段"更清晰；后续 Phase 0 开始写代码后，每 Phase 追加一条。

---

以下是汇总前的完整历史记录（保留供溯源）：

<details>
<summary>汇总前的完整历史（15 条）</summary>

## 2026-10-03 全面性能硬约束（4 个子节 + 17 条红线 + 6 项基准测试）
- 背景/动机：用户明确要求"要性能尽可能好"，当前规范里的性能约束只有 clone 决策顺序、Canvas 两层优化、IPC 批量攒包这几块，不成体系且不够硬。需要补齐 Rust 后端、Tauri/WebView2、Vue/Pinia、构建四个维度的可执行硬约束。
- 关键改动点：CODING_STANDARD 新增 9.6 Rust 后端硬约束（channel 硬容量 256、Vec 预分配、热路径禁 format!/Box、spawn 数量上限、Mutex try_lock）；9.7 Tauri/WebView2 硬约束（GPU 强制加速、禁透明/毛玻璃、rAF 无脏数据跳过、Canvas 禁抗锯齿）；9.8 Vue/Pinia 硬约束（markRaw snapshot、v-show 替 v-if、禁深度 watch、CSS containment）；9.9 构建硬约束（release profile 4 项参数、log max_level_warn、vite esbuild 压缩 + 关 source map、包体积目标）。总则新增第 13 条"性能硬约束优先级最高"。检查清单新增两组：性能硬约束红线（17 条逐项验证）+ 性能基准测试（6 项每 Phase DoD 必须跑）。
- 约束与权衡：channel 硬容量 256 的值怎么定？256 对应 16ms × 16KB/s 终端输出（极端 burst），满了丢消息比撑爆内存好 — 终端输出是实时流，丢几行比程序崩溃可接受；spawn 数量上限"活跃 pane × 2 + 3"的 +3 是给 SessionManager、Config watcher、flush timer，严格限制防止 flush 循环里偷偷 spawn 导致线程爆炸；性能基准测试的 fps 目标 45fps 是因为 60fps 是理想但弱机器达不到，45fps 是兼顾强弱机器的底线；弱机器 fallback 到 30fps 但不允许低于这个值。

## 2026-10-03 新增 Canvas 批量绘制优化 + 架构扩展原则
- 背景/动机：用户明确要求两点：① cat 大文件刷屏也要快，不能逐 cell 渲染；② 架构要利于扩展（加新后端/新面板不修改现有模块）。
- 关键改动点：PROMPT_TEMPLATE 架构铁律第 2 条加行级脏标记（dirty_rows: BitSet）+ bincode 二进制序列化；第 3 条加两层 Canvas 前端优化（连续同色分块绘制：100 cell 从 200 次 API 降到 ≤6 次；离屏滚动：ctx.drawImage 整体上移，60fps 连续刷大文件零丢帧）；新增第 9 条架构扩展原则 7 条（Session trait 统一抽象 + Renderer/Source 解耦 + TerminalCanvas 纯渲染 + Tauri event 按 event_name 分类型 + 后端模块独立 + command 单功能 + Config 统一反序列化）。CODING_STANDARD 新增第 1 节「架构扩展原则」7 个子节；第 14 节 Canvas 2D 绘制约定全文重写（两层优化 + 分块绘制示例 + 7 条性能约束）；后续章节编号全部后移一位（2→3, ..., 19→20）。
- 约束与权衡：连续同色分块绘制在 Rust 后端 snapshot 编码阶段做还是 Canvas 前端 draw 阶段做？选前端 draw 阶段做 — Rust 后端只负责输出 grid snapshot，分块逻辑在 CanvasRenderer 里统一处理，后端更简单；离屏滚动只在高频滚动检测触发时启用（避免平常小量输出时多一次 drawImage 开销）；bincode 作为 IPC 序列化格式的前提是前端能解 bincode（Phase 3 实现时需要 `@dao-xyz/borsh` 或类似库）。

## 2026-10-03 删除 PROMPT_TEMPLATE "已完成阶段摘要"重复表格
- 背景/动机：项目根目录已有 AICHANGELOG.md 作为唯一变更记录，PROMPT_TEMPLATE 里的"五、已完成阶段摘要"表格和 AICHANGELOG 重复维护，容易不同步。
- 关键改动点：删除 PROMPT_TEMPLATE.md 里的"五、已完成阶段摘要"整个章节（含 Phase/内容/验证方式/状态四列表格）；在 Phase 路线图章节末尾加一行说明（变更记录统一写 AICHANGELOG.md，PROMPT_TEMPLATE 不重复）；后续章节编号前移（原六→五、七→六、八→七）。
- 约束与权衡：AICHANGELOG.md 是唯一权威变更记录源，PROMPT_TEMPLATE.md 只保留 Phase 路线图（未来规划）和本次迭代目标，不记录历史完成情况；两边各司其职。

## 2026-10-03 Phase 路线图重排为前端驱动顺序
- 背景/动机：用户指出旧路线是后端驱动（Phase 1-2 先写 Tauri 壳 + 本地 PTY，Phase 4 才搭 Activity Bar + dock 布局），但 Canvas 2D 要画在 Vue 模板里的 `<canvas>` 元素上，后端先写一堆代码时前端还没容器放，会导致返工。
- 关键改动点：Phase 1 从"空壳 + tokio runtime"改为"完整 VSCode 布局骨架"（左中右三栏 + Activity Bar 8 icon + Panel store + 拖拽 dock + 分割条可拖拽），新增 pinia / @tauri-apps/api 依赖；Phase 2 从"本地 PTY + Term"改为"主区 Pane + Tab Bar + Canvas 2D 占位灰框 + 分屏 + tab 拖拽"（纯前端 Vue DOM 组件，零业务后端，tokio runtime 才初始化）；Phase 3 才开始写第一个终端功能（本地 PTY + Term + Canvas 真实绘制 + key_event_to_bytes + 批量攒包）；Phase 4 从"多 pane"改为"SessionManager + 会话面板接真实数据"；SSH 仍 Phase 5、Config Phase 7 不变。
- 约束与权衡：Phase 1-2 零业务后端（只有 Tauri 空壳和 Vue 布局骨架），Phase 3 才接第一个 Rust 功能；这样 Phase 1 结束就能看到完整 VSCode 级布局并快速调整，避免后端写一堆代码后布局改了又要返工；Tauri 的 Rust 后端在 Phase 1 只起空壳作用，Phase 2 才初始化 tokio runtime，Phase 3 才开始 invoke。

## 2026-10-03 会话管理改为双层面板（VSCode 文件+语法树样式）
- 背景/动机：用户之前要的"主机分组折叠树"（一个主机展开下面有会话）不符合预期，用户说类似 VSCode "文件树 + 语法树"的双层结构 — 上层紧凑主机列表、下层选中主机的会话详情。
- 关键改动点：状态 A 左栏从折叠树改双层面板（上层主机列表：✓●✕⚙ 状态 icon + 主机名 + 地址 + badge(会话数)；下层会话详情：选中主机的会话列表）；状态 C 左栏同步改双层；会话存储结构从 HostGroup（三层嵌套）改为 HostEntry（主机列表行）+ SessionInfo（会话行）双层；新增主机列表状态（●正在连接/✕已断开/⚙预设未连）、sessionCount badge、lastConnectedAt 字段。
- 约束与权衡：双层之间有可拖拽分割条（纯前端实现）；主机列表支持预设 SSH 配置（⚙ 未连状态，点击可快速连接）；HostEntry.status 的 sessionCount 是 Rust 后端实时计算的，前端只负责渲染；点击主机行切换下层会话列表（前端 Pinia 状态，不 invoke Rust），点击会话项才 invoke Rust 激活对应 Pane tab。

## 2026-10-03 修正 Pane / Canvas 2D 层级绘制
- 背景/动机：用户指出之前状态 A/D/E 里 Pane 和 Canvas 2D 的绘制不对 — Tab Bar 画在主区外面、Canvas 2D 画成一个独立小框嵌在 Pane 里但同时还有 DOM 终端文字，实际应该是 Canvas 2D 占满 Pane 内部终端显示区域、所有终端字符都画在 Canvas 上、没有 DOM 终端文字。
- 关键改动点：状态 A 主区 Pane 1 重构 — Tab Bar 画在 Pane 顶部（属于 Pane 内部）、Canvas 2D 画在 Tab Bar 下方占满整个 Pane 终端显示区域、删除了 Pane 里的 DOM 终端文字；新增「Pane 层级」列表（Pane 容器 > Tab Bar Vue DOM + Canvas 2D 元素 + 可选状态条）；状态 D 两个 Pane 各自加 Tab Bar + Canvas 2D 子结构；状态 E 三个 Pane 各自加 Tab Bar + Canvas 2D 子结构；每个 Pane 独立 Tab Bar（Vue DOM 组件）+ Canvas 2D（终端显示）+ Rust Term 实例。
- 约束与权衡：Canvas 2D 是 `<canvas>` 元素，和 Tab Bar 的 Vue DOM 并存；Canvas 2D 占满 Pane 内部终端显示区域（Tab Bar 以下、边框以内）；所有终端字符（$ echo hello 等）都画在 Canvas 上，不存在 DOM 终端文字；这个层级结构和 VSCode 的终端 panel 一致（Tab Bar 在顶部、终端内容区域占满剩余空间）。

## 2026-10-03 PROMPT_TEMPLATE 改为 VSCode 独占侧栏模式
- 关键改动点：状态 A 重画为 VSCode 独占模式（左栏当前选中 dockSide='left' 的那个面板、右栏当前选中 dockSide='right' 的那个面板、Activity Bar 上可以同时有两个高亮 icon）；状态 B（拖拽 dock 过程）重画（Activity Bar 上 icon 也可以作为拖拽起点、目标栏高亮提示、拖拽只改 dockSide 不改当前选中）；状态 C（拖拽完成）重画（📁 从 dockSide='left' 变 'right' 后右栏自动显示它、原来的 💻 被切走）；状态 D/E（分屏）同步加上左中右三栏背景，侧栏保持独占；面板数据结构：计算属性从 leftPanels/rightPanels（tab 列表）改为 activeLeftPanel/activeRightPanel（各自最多 1 个），active 字段语义改为"当前是否被点击选中、选中后该栏独占显示"；selectPanel 动作改为"把同 dockSide 的其他面板设为 inactive"。
- 约束与权衡：独占模式是 VSCode 的标准交互（Explorer/Search/Git/Debug 每个 icon 对应左栏一个面板，Extensions/Settings 等对应右栏），独占比多 tab 更清晰；Activity Bar 可以同时有两个高亮 icon（一个 dock 在左、一个 dock 在右），这是独占模式的自然结果；面板内容 invoke Rust 的逻辑不变，纯前端管理 dockSide/active/width/hidden。

## 2026-10-03 PROMPT_TEMPLATE 清除所有代码片段，改为纯文字描述
- 关键改动点：Pinia store TypeScript interface 代码块 → 纯文字描述（Panel 接口字段列表 + 全局状态 + 计算属性 + 动作）；删除状态 C 后面重复的旧 Pinia store 代码块；数据流图里 16ms flush task 的伪代码（`while interval.tick().await:`）→ 定时器触发描述；前端 TerminalCanvas.vue 的伪代码（`listen()` / `invoke('handle_input', ...)`）→ 组件生命周期 + requestAnimationFrame + 键盘输入描述；架构分层图和约束里的技术名词（`Vec<u8>`、`invoke`、`Canvas 2D API`）保留作为概念标识，不算代码。
- 约束与权衡：PROMPT_TEMPLATE 定位为「团队开发指令模板」，面向产品迭代阶段说明和 AI 助手的上下文输入，不应含具体实现代码；代码规范（CODING_STANDARD.md）和迭代目标（每次 Phase 开始时的详细 spec）才放代码示例；产品形态 ASCII 图、数据流 ASCII 图、面板清单表格、Pinia store 纯文字描述全部保留。

## 2026-10-03 PROMPT_TEMPLATE 补 8 个 Dock 面板清单 + 资源监控
- 背景/动机：用户明确了真正的 VSCode 级布局需求 — 不是"整个侧边面板从左拖到右"的两栏切换，而是每个面板独立维护 dockSide，形成左中右三栏并存。Activity Bar 上 📁→左栏、🐚→左栏、🌐→右栏、⚙️→右栏，随时可拖拽切换 dock 边。
- 关键改动点：状态 A 重写为左中右三栏布局（每个面板独立 dockSide，左栏 📁🐚、右栏 🌐⚙️ 各自 tab 切换）；新增状态 B（面板拖拽 dock 过程 — 半透明副本跟随鼠标、Pointer Events、setPointerCapture、松手时判断鼠标位置自动吸附）；新增状态 C（拖拽完成后对比状态 A，📁 从左栏 dock 到右栏）；新增面板数据结构（Vue Pinia store：Panel 接口含 dockSide: 'left'|'right'，leftPanels/rightPanels 计算属性过滤，纯前端零 Rust 依赖）；原分屏状态 C/D/E 重新编号为 D/E/F，且都加上左中右三栏背景（侧栏完全不受主区分屏影响）；docking 规则从 ExperienceRecall 提炼（维护 dockSide 状态 + Pointer Events + 松手吸附判断）。
- 约束与权衡：docking 机制用 Pointer Events（pointerdown/move/up + setPointerCapture）而不是 mousedown，因为 Pointer Events 统一鼠标/触控板/触屏输入，pointercapture 保证拖拽过程中不会因指针移出面板而丢事件；dockSide 判断逻辑：鼠标 x 坐标与窗口中线比较 + 边界阈值（面板宽度一半），主区范围内松手则取消拖拽面板回原位；侧栏宽度也是 Vue reactive（leftWidth/rightWidth），拖拽分割条实时更新，零 Rust 参与。

## 2026-10-03 技术栈切换 - eframe/egui → Tauri + Vue 3 + Canvas 2D
- 背景/动机：用户明确产品目标是 VSCode 级完整 IDE（activity bar + 可拖拽侧边面板 + 多 tab + 拖拽分屏），而非纯终端。eframe/egui 生态无法现成支撑 activity bar、侧边面板拖拽、VSCode 级 dock 布局，且弱机器上终端渲染性能差距明显。Tauri + Vue 前端 DOM 布局可直接复用成熟组件生态，Canvas 2D 直接绘制终端比 xterm.js DOM 渲染快 2-3 倍，后端 Rust 核心（alacritty_terminal + russh + portable-pty + tokio）100% 保留。
- 关键改动点：PROMPT_TEMPLATE.md 全文重写 — 技术栈行改为 Tauri 2.x + Vue 3 + Canvas 2D；产品形态图改为 VSCode 级布局（activity bar + 侧边面板可拖拽 + 主区 tab + 拖拽分屏 + Canvas 终端绘制区）；架构分层图重写为三层（Vue 前端 DOM + Tauri IPC + Rust 后端模块）；架构铁律 8 条重写（每 pane 独立 Term 在 Rust tokio 线程池、终端输出批量攒 16ms 后一次性推送前端、Canvas 2D 直接绘制不走 DOM、key_event_to_bytes 纯函数在 Rust 做映射、activity bar/dock/tab 纯前端实现）；Phase 路线图重写为 9 个 Phase（Tauri 壳 → 本地 PTY + Canvas → 多 pane 分屏 → activity bar + dock → SSH → 文件树 → Config → 滚动/选择 → 快捷键/命令面板）。CODING_STANDARD.md 全文重写 — 新增前端依赖清单（package.json）、前端命名规范、Canvas 2D 绘制约定取代原 egui Painter 约定、IPC 性能约束（9.5 节批量攒包规则）、Tauri command 规范、新增前端代码规范检查清单。
- 约束与权衡：Canvas 2D 终端渲染比 xterm.js DOM 快 2-3 倍，但比 egui OpenGL 光栅化慢约 1.5 倍（弱机器上差距略大），折中后 Canvas 批量攒包策略可缩小差距到 egui 的 80-90%；IPC 批量攒包是性能关键约束（每 16ms 或 ≥ 4KB 一次性推送），禁止每字符单独 invoke；Term 在 Rust tokio 线程池里不需要 Send（每个 pane 独立后台 task），简化了 Term 所有权管理；activity bar / dock / tab bar 纯前端实现，前端和 Rust 的唯一接口是 invoke（键盘输入）+ event（终端输出），职责边界清晰。

## 2026-10-03 PROMPT_TEMPLATE 重构 - 补产品形态 + Phase 路线图
- 背景/动机：产品定位之前模糊（"类似 WindTerm 的 Rust 实现"），用户明确了三个核心特性：VSCode 风格 dock（可拖拽到左右侧）、多 tab、拖拽分屏。需要让 AI 理解清楚形态和架构影响。
- 关键改动点：项目身份表新增产品定位三要素（dock + tab + 分屏）、新增「产品形态说明」ASCII 布局图 + 核心架构约束（每 pane 独立 Term + SessionHandle + channel）；架构分层图更新为 app + egui_dock + PaneManager 三层架构；约束 1/3/5/7 重写为多 pane 版本（channel 标注丢旧/丢新策略）；新增第 4 节「预计 Phase 路线图」共 9 个 Phase，明确每个 Phase 新增哪些依赖；后续章节编号同步。
- 约束与权衡：Phase 顺序设计 — Phase 3 多 tab 零新增依赖（Phase 2 已有 alacritty_terminal），Phase 4 分屏才引 egui_dock；SSH 延后到 Phase 6（核心功能稳定后再加网络层）；路线图不是承诺，实际迭代时可调整，但每次只做一个 Phase。

## 2026-10-03 规范审查 - 6 项修复 + 4 项增强
- 背景/动机：对 CODING_STANDARD.md 做完整审查，发现笔误、版本号矛盾、channel 丢弃策略未定义等问题，以及 Session trait 示例、快捷键映射、Config 规则等缺失。
- 关键改动点：🔴 修复 tauri_panic 笔误 → catch_unwind、修复「最新 stable」→ `^x.y.z` 版本号规则、明确 channel 满丢弃策略（backend_to_ui 丢旧 / ui_to_backend 丢新）；🟡 收窄 .to_owned() 禁止范围、标注 strip = true 平台限制、模块注释节改为引用第 11.3 节；🟢 新增第 6.4 节 Session trait 完整示例 + LocalSessionHandle impl、新增第 13.3 节快捷键与输入映射规则（Ctrl/方向键/Enter 等标准映射表 + 纯函数约束）、新增第 10.5 节 Config 模块规则（Arc<Config> + 禁止热更 + 禁止存敏感信息）、Painter 代码块补 Phase 4 优化路线图。
- 约束与权衡：channel 丢弃策略的选择依据终端语义 — 终端输出是时间序列（丢旧保新），用户输入是顺序敏感（丢新保旧）；Config 热更新延后到 Phase 2 之后，避免初始化阶段过度设计；快捷键映射 Phase 1-3 只覆盖可打印字符 + Ctrl + 方向键，F1-F12 等 F 键后续加。

## 2026-10-03 规范调整 - 删除 emoji 禁止 + 注释尽可能详细
- 背景/动机：用户反馈 Rust 规范不应限制 emoji（与 shell 脚本不同，Rust 代码注释里 emoji 不影响编译和渲染），同时要求注释尽可能详细（公共 API 文档要包含意图、参数、返回值、边界条件、线程安全、性能、示例）。
- 关键改动点：总则删除原第 7 条「禁止 emoji」，新增第 5 条「注释尽可能详细」并引用第 11 节；第 11 节重写为 5 个子节（公共 API 文档模板 + 私有函数注释 + 模块注释 + 代码旁注释强制点 + 纪律），附好/差对比示例；日志章节删除 emoji 禁止；检查清单 emoji 条目删除，注释条目扩展为 6 条；第 4.2 节改为引用第 11 节避免重复。
- 约束与权衡：emoji 限制从项目级规则中移除，不与 shell 脚本规范对齐（两者终端渲染场景不同）；注释详细度是硬约束，后续 AI 写公共函数必须按第 11.1 节模板输出文档注释。

## 2026-10-03 性能规范重构 - clone 约束从原则改为决策算法
- 背景/动机：用户反馈原 clone 约束（「热路径零 clone，冷路径能省则省」）是口号而非可执行规则，AI 在冷路径上仍可能无脑使用 clone。需要给出硬性决策顺序、禁止场景、成本参照和审查 checklist。
- 关键改动点：CODING_STANDARD.md 总则第 2 条改写为「clone 有成本，禁止无脑使用」并引用第 9 节；第 9 节全文重写，新增 4 步决策顺序（引用 → move → Arc → clone）、硬性禁止场景清单、成本速查表、Arc 适用边界（>1KB + 共享 ≥2 次才推荐）、clone 审查 checklist（grep `.clone()` 逐条验证）；检查清单新增「clone 审查」分组 4 条。
- 约束与权衡：Arc 原子引用计数有开销，设置了「>1KB + 共享 ≥2 次」阈值，避免小数据过度工程化；Copy 类型 clone 直接禁止（clippy 也会警告）；热路径零 clone 是硬红线，冷路径决策顺序是强约束但允许合理例外（需注释说明）。

## 2026-10-03 规范重构 - AICHANGELOG 格式从表格迁移到语义化条目
- 背景/动机：参考 shell-scripting-rules.md 规范风格，旧版简单表格只罗列文件，无法让后续模型理解「为什么改」。语义化条目格式要求写出背景/动机、关键改动点、约束与权衡，可被直接读取复用。
- 关键改动点：CODING_STANDARD.md 全文重写为总则置顶 + 技术规范 + AI 工作流 + 检查清单的结构；AICHANGELOG.md 格式从表格改为语义化条目；两条记录同步迁移。
- 约束与权衡：同时迁移了 Phase 0（文档创建）和本次重构两条记录，确保历史完整可追溯。

## 2026-10-03 Phase 0 新增项目文档三件套
- 背景/动机：项目从零开始，必须先确立团队开发指令、编码规范、变更记录机制，后续迭代遵循既定规则而不是每轮重新讨论。
- 关键改动点：创建 PROMPT_TEMPLATE.md（团队迭代指令模板）、CODING_STANDARD.md（Rust 编码规范）、AICHANGELOG.md（变更记录初始化）。
- 约束与权衡：最初版 CODING_STANDARD 写了硬编码文件树，后续用户指出不应限制文件结构，改为只约束行为和质量。

</details>
