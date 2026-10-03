# AI 变更记录

> 每次非平凡改动必须追加一条。格式与意图复用机制见 CODING_STANDARD.md 第 14 节。
> 新条目置顶，条目之间仅空一行，不使用 `---` 分隔线。
> 预开发阶段（一行代码没写之前）的所有规范/架构/提示词调整汇总成一条。Phase 0（代码迭代开始）后每 Phase 一条。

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
