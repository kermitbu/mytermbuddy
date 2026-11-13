# TS / Vue 前端代码规约

> 本文件是 `CODING_STANDARD.md` 的前端专属补充。总则（可校验、注释中文、详细注释、一次只做一件事、非必要不创建文件、前后端边界、AICHANGELOG）以母规约为准，本文件细化 TypeScript + Vue 3 + Pinia + Canvas 2D + Tauri IPC 的规则。
> 母规约第 9.6/9.7/9.8 节的性能红线（channel 容量、rAF 跳过、Canvas 禁用抗锯齿、snapshot `markRaw`、禁止深度 watch 等）在本文件直接复用并扩展，冲突时以母规约为准。

本项目追求 Xshell/WindTerm 级别的终端渲染速度，前端布局层（Vue 响应式 + DOM + Canvas）是渲染链路的一环，**性能硬约束是不可违反的红线**，优先级高于可读性、便利性、短期交付速度。

---

## 0. 交付门槛（AI 必须遵守）

1. **代码必须可校验**：前端交付前须通过 `npm run build`（`vue-tsc --noEmit` 类型检查零 **error**），**error 是硬门槛，必须修复**。**warning 允许存在**，但须在 PR/AICHANGELOG 逐条说明「已知非问题（如 vue-tsc 模板推导 false positive）」或登记到 `.vue-tsc-ignore` 清单；**禁止为消 warning 写 `// @ts-ignore` / `const _unused = xxx` 这类垃圾代码**（见第 2 节）。ESLint 待引入（`@vue/eslint-config-typescript`，见 2.1），引入后 `npm run lint` 同样零 error 为硬门槛。
2. **不臆造 API**：不确定 Vue/Pinia/Tauri/@tauri-apps API 的签名、行为、版本差异时，先查 `npm run docs`/`node_modules` 源码/`grep -r`，不得编造看似合理的 API。`invoke` 的 command 名与参数结构必须与 Rust 端 `tauri::command` 签名**严格匹配**（Tauri 会做序列化校验，字段名 camelCase 约定一致）。
3. **注释默认中文**（术语/标识符保留英文）；详细注释，组件顶部用 `/** */` 说明职责、props、emit 语义。详见第 8 节。
4. **一次只做一件事**：粒度是**功能/bug 级别**，不是改动行数。单次迭代只解决一个问题，不顺手重构无关代码、不擅自加依赖、不自动扩散改签名。一个性能 bug 的修复方案可跨多文件一次交付，但 commit 应按关注点拆分（第 1.10 节性能 checklist 是同一迭代内的自检清单，不要求拆 PR）。
5. **非必要不创建文件**：能在现有 `.vue`/`.ts` 里加一个组件/函数就不要新建文件；一个模块被 3+ 文件引用才抽独立文件。
6. **技术栈版本基线（对齐 `package.json` 依赖）**：Vue ≥ 3.5（`<script setup>`、`defineProps<T>`、`shallowRef`/`triggerRef`、`watch` 批处理）、Pinia ≥ 4、`@tauri-apps/api` ≥ 2（**Tauri v2**，其 `invoke`/`listen`/`Window` API 与 v1 不兼容）、TypeScript ≥ 5.7、vue-tsc ≥ 2。本规约中依赖特定版本的条款会标注；升级跨大版本须先评估并记 AICHANGELOG。

---

## 1. 性能硬约束（红线）

任何阶段不得违反，发现性能问题**立即修复**，不得留"后续优化"。（本节为红线清单，与第 0 节交付门槛、第 12 节 DoD 自检配合使用；第 13 节给出反例/正例。）

### 1.1 响应式系统禁止拖慢渲染
1. **大数组/快照用 `markRaw` / `shallowRef` / `shallowReactive`**：Canvas 收到的 snapshot（grid 数据、脏行 diff）、大尺寸会话列表、终端缓冲**禁止**直接放进 `reactive`/`ref`（会触发深层 Proxy 包装，每帧 get/set 代理开销显著）。用 `markRaw(snapshot)` 包裹后存入 store，Canvas 直接引用原始对象。
2. **禁止深度 `watch`**：**禁止**对 snapshot、grid、session 列表做 `watch(() => state.x, ..., { deep: true })`。深层 watch 遍历整个数组触发响应式，开销大。改成浅比较（`watch(() => state.version)` 计数驱动）或事件驱动（`app.emit("term-output")` → 前端监听后 rAF 合并）。
3. **computed 返回大对象要谨慎**：computed 应保持纯函数、可缓存；避免在 computed 里返回每次都重建的大数组/大对象（依赖一变就重建）。大状态用 `shallowRef` + 手动 `.triggerRef()` 或版本号驱动。**`.triggerRef()` 调用点必须与对应 `shallowRef` 定义在同一个模块/组合函数内**，禁止跨模块手动 trigger（否则维护者无法知晓谁会触发更新）。
4. **markRaw 后响应式元数据单独暴露**：`markRaw` 使整对象失活响应式。若其中部分字段（如 `version`、`timestamp`）需驱动 `computed`/`watch`，不要整对象转回 `reactive`，而是把该元数据用单独的 `ref` 暴露（见 13.1 示例）。

### 1.2 rAF 批量绘制与增量更新
1. **高频更新合并到 rAF**：终端输出、滚动、resize、拖拽位移等高频事件，在监听器里只记录脏标记/累加数据，**真正绘制只在 `requestAnimationFrame` 回调里做**，且每帧至多一次。例如滚轮滚动累积进 `pendingScroll`，rAF 每帧合并成一次 IPC。
2. **rAF 回调入口检查脏标记**：第一件事判断"是否有新 snapshot / 是否有脏区"，没有则直接 `return`，**禁止**每帧 `clearRect` + 全量重画。
3. **rAF 回调内禁止大对象分配**：禁止在回调里 `new` 大数组/大对象、`JSON.parse`/`structuredClone`、字符串拼接产生大对象（这些会触发 major GC 抖动）。**小对象字面量允许**——如 `const { x, y } = e` 解构出的坐标对，JS 引擎对短生命周期小对象有 nursery 代优化，不构成性能问题。大缓冲（网格/typed array）在组件外或 `onMounted` 一次性预分配，回调内只读写。

### 1.3 IPC 聊天抑制（对齐母规约 9.5）
1. **终端输出/滚动等高频 IPC 必须前端合并**：默认后端攒 **16ms 或 ≥4KB** 推一次；该阈值**可按场景覆盖**（如文件传输、日志流节奏与终端输出不同），覆盖时须在注释中说明原因。前端若还需二次处理（如滚动累积），同样用 rAF 合并（60/s → ≤1 invoke/帧）。
2. **禁止**每个字符/每像素单独 `invoke`；**禁止**在主线程同步循环里串行发大量 IPC。
3. **invoke 参数类型严格匹配 Rust**：字段名、类型（number/string/boolean/数组）必须一致，避免 Tauri 序列化失败或隐式转换。

### 1.4 Canvas 绘制约束（对齐母规约 9.7）
1. **禁用抗锯齿**：初始化 context 后立即 `ctx.imageSmoothingEnabled = false`。终端像素字体不需要抗锯齿。
2. **Canvas DOM 加 containment**：Canvas 元素 CSS 用 `contain: paint layout;`（隔离重排/重绘，不向外扩散）。`will-change` 用标准值 `will-change: transform`（提示合成层）；注：`will-change: contents` 为非标准/实验值（仅 Firefox 支持），不推荐作为通用写法。
3. **TerminalCanvas 用 `v-show` 不用 `v-if`**：`v-if` 切换会销毁/重建 Canvas 节点（开销 ~10ms），`v-show` 仅 `display:none` 保留节点。
4. **只画脏行/脏区**：快照带 `display_offset`/`dirty` 信息，按脏行局部重绘，不整屏重画。

### 1.5 内存与监听清理（易漏红线）
1. **`onUnmounted` 必须对称清理**：组件里 `addEventListener`（window/document/element）、`setInterval`、`requestAnimationFrame` 句柄、`ResizeObserver`、`IntersectionObserver`、`MutationObserver`、自定义事件总线监听，在 `onUnmounted` 中全部移除/cancel。
2. **句柄必须存变量**：定时器/动画/observer 的返回值存到 `let`/`ref`，销毁时 `clearInterval`/`cancelAnimationFrame`/`.disconnect()`，禁止匿名注册无法取消。
3. **拖拽监听挂 window**：`pointerdown` 后 `setPointerCapture` + 在 `window` 上挂 `pointermove`/`pointerup`，`pointerup` 中移除，避免拖拽丢事件与泄漏。

### 1.6 克隆与拷贝决策（对齐母规约 9.1/9.2）
前端同样禁止无脑拷贝：
1. **热路径零拷贝**：rAF 回调、grid 遍历、滚动计算、终端输出攒包循环里**禁止** `JSON.parse/stringify`、`structuredClone`、大数组 `.map`/`.slice`/扩展运算符产生新大对象、Pinia `$state` 深拷贝。
2. **决策顺序**：引用传递 → 浅拷贝（必要时）→ 转移（一次性消费、不可变）→ 深拷贝（最后手段）。
3. **大对象传引用**：跨组件 props 传大数组/对象用 `markRaw` 或 `readonly` 引用，禁止层层 `.clone()`/`.map()` 复制。
4. **拷贝前自问**（同母规约 9.10）：源用完还会用吗（能 move 就不拷）？目标能接受引用吗？数据大且共享多吗（用 `shallowRef`/单例）？都不行才拷，并注释原因。

### 1.7 `v-if` vs `v-show`（对齐母规约 9.8）
1. **频繁切换**用 `v-show`（终端画布、主区面板、群发栏）——不销毁 DOM。
2. **非频繁/一次性**用 `v-if` 懒加载（设置页、SSH 密钥、各类弹窗）——减少初始 DOM 节点数，加速首屏。

### 1.8 列表渲染与 key
1. **`v-for` 必须稳定 `:key`**：可变列表禁止用 `index` 当 key（会导致状态错乱/复用错误）。用业务唯一 id。
2. **大数据列表虚拟滚动**：会话/文件树/命令历史等可能上千条时，用虚拟滚动（只渲染可视区），禁止一次性渲染全部节点。
3. **避免模板内大列表重渲染**：列表项用 `v-memo`/`shallowRef` 数据源减少 diff 开销。

### 1.9 样式与重排（reflow）约束
1. **避免强制同步布局**：不要连续读 `offsetWidth/clientHeight/scrollTop` 再写样式（触发同步 reflow）。批量读→批量写，或读后下一帧写。
2. **动画用 `transform`/`opacity`**：走 GPU 合成，避免 `top/left/width/height` 触发重排。拖拽分割条用 `transform` 或仅改宽度变量（`--left-width`）。
3. **大量节点 `contain` 隔离**：侧栏/主区/状态栏各自 `contain`，避免一处变更引发全局重排。

### 1.10 性能审查 checklist（写完逐条核对，规则详见各节，不重复列内容）
- [ ] 热路径无大对象分配/深拷贝（1.1 / 1.2.3 / 1.6）
- [ ] 高频更新已合并到 rAF，每帧至多一次绘制（1.2）
- [ ] 大对象/快照 `markRaw` + `shallowRef`，`triggerRef` 同模块（1.1.3/1.1.4）
- [ ] 无 `{ deep: true }` watch 在大数组上（1.1.2）
- [ ] Canvas 禁抗锯齿 + `contain` + `v-show`（1.4）
- [ ] `onUnmounted` 清理所有监听/定时器/observer/rAF（1.5）
- [ ] `v-if`/`v-show` 选型正确（频繁→v-show）（1.7）
- [ ] `v-for` 稳定 key，大数据虚拟滚动（1.8）

> 本清单只引用章节，规则以对应节为准；改规则时同步此处编号即可，避免两处内容漂移。

---

## 2. 类型系统纪律

1. **strict 模式**：`tsconfig.json` `strict: true`、`noUnusedLocals`、`noUnusedParameters`、`noImplicitAny`、`noFallthroughCasesInSwitch`。**禁止 `any`**：接口层/热路径/store 返回零 `any`；确需放宽时用 `unknown` + 类型收窄，并注释原因。**Vue SFC 未用变量**：`<script setup>` 中仅供模板引用的变量由 vue-tsc 识别为已用，不会被 `noUnusedLocals` 误报；ESLint 侧须用 `@vue/eslint-config-typescript`（vue-eslint-parser）识别模板引用，避免误报。**禁止为消未用报错写 `// @ts-ignore`、`const _unused = xxx` 或整文件 `eslint-disable`**——确属未用应直接删除，或用约定前缀（如 `_`）配合 `varsIgnorePattern` 配置。
2. **显式接口/类型**：Tauri command 的入参、返回、事件 payload 用显式 `interface`/`type`，字段名与 Rust serde 结构（camelCase）逐字段一致。
3. **组件 props/emits 显式**：`defineProps<T>({...})` / `defineEmits<{...}>()` 用泛型显式类型，禁止 `defineProps({ x: null })` 丢类型。
4. **Pinia store 返回显式**：`defineStore` 返回的 state/actions/getters 逐个具名导出，**禁止**用隐式返回类型（如 `Pick<...>`）导致字段被类型收窄掉（曾出现 `activeTabIsBroadcast` 未导出被 `vue-tsc` 判不存在）。
5. **字面量联合代替魔法字符串**：面板 id（`PanelId`）、tab 类型、事件名用 `type X = "a" | "b"` 联合，禁止散落字符串字面量。

---

## 3. 状态管理与架构边界（对齐母规约 0.11/0.12）

1. **`App.vue` 只做布局装配**：只放 `<ActivityBar>/<SidePanel>/<MainArea>/<StatusBar>` 等结构与拖拽逻辑，业务逻辑（面板开关、会话、广播）进 Pinia store 或 composable。
2. **单一数据源**：布局/面板/会话/广播状态集中在对应 store；组件只读 store + 派发 action，**禁止**组件内私自维护会与其它组件冲突的副本状态。
3. **跨组件通信走 store 或事件**：全局弹窗用 Pinia 状态 + `<Teleport to="body">`；`window` 自定义事件按 `event_name` 分类型（如 `term-output`、`dock-drag-move`），新增类型不修改现有分发逻辑（对齐母规约 1.4）。
4. **前端不持有 Term 引用**：终端字节流/绘制只在 Canvas；DOM 只做布局。禁止在前端 store/组件里存 Rust Term/PTY 对象。
5. **store action 单一职责**：一个 action 只做一件事（如 `selectPanel` 只管面板开关），**禁止**在一个 action 里混入无关逻辑（对齐母规约 1.6 command 单一职责）。
6. **`Host` 不含 ssh 连接对象，打开 SSH 必须显式构造**：`Host` 聚合类型只存展示/分组元数据（address/user/password/port/hostType/group），**不含** `ssh` 连接对象字段。凡走 `pane.openTerminalForHost` 的「打开主机 / 新建会话」入口（分组树双击、右键「打开」、新建连接确认后开 tab），SSH 主机必须显式构造 `ssh: { host, port, user, password, group, displayName }` 再传入；**严禁**直接透传 `Host` 实例（否则 `tab.ssh` 为空，后端回退本地 shell 如 PowerShell，而非建 SSH 连接）。本地主机传 `shell`。此边界是类型系统刻意设计，违反即静默退化为本地终端。

---

## 4. 组件规范

1. **组件顶部职责注释**：`<script setup>` 顶部 `/** */` 说明组件职责、props 语义、emit 事件语义、典型使用场景。
2. **职责单一**：一个组件只解决一类 UI 问题；公共组件被 3+ 引用才抽（对齐 0.4）。
3. **高频事件节流**：`pointermove`/`scroll`/`input`/`resize` 必须 throttle/debounce 或 rAF 合并；拖拽用 pointer capture + window 监听（见 1.5）。
4. **模板表达式简洁**：模板里禁止写复杂逻辑/方法调用（重计算移 `computed`/`watch`）；`v-if` 条件用已算好的布尔。
5. **弹窗层叠**：全局弹窗用 `<Teleport to="body">`，避免父级 `backdrop-filter`/`transform` 创建层叠上下文把下拉/弹窗困住（曾出现标题栏下拉被侧栏盖住，靠提升 z-index 解决）。
6. **基础可访问性（a11y）**：Canvas 终端画布天然不可访问，但周围 UI（按钮、菜单、设置页、弹窗）须基本键盘可达与语义标注——可交互元素用原生 `<button>`/`<input>` 而非 `<div @click>`；必要的 `role`/`aria-label`/`tabindex` 补上；主流程（菜单、设置、弹窗开关）支持键盘操作（Tab 聚焦 / Enter 触发 / Esc 关闭）。
7. **弹窗/Modal 必须全局挂载，不依赖面板挂载时机**：新建/编辑/设置等弹窗组件在 `App.vue` 挂载一次（`<Teleport to="body">`），显隐由对应 store 布尔（如 `showNewHostDialog`）控制；**禁止**把弹窗 DOM 放进只在特定面板/侧栏可见时才挂载的组件（如 `SessionPanel`）。调用方按钮只置该布尔，**禁止**为「让弹窗能渲染」去切换侧栏/布局可见性（曾发生标题栏「新建连接」被迫先开「连接管理」侧栏、再点又关的联动 bug，根因就是弹窗寄生在侧栏组件内）。多个入口（标题栏菜单、面板分区头）共用同一全局弹窗，行为一致。

---

## 5. 异步与 IPC

1. **invoke 集中封装**：所有 `invoke` 调用放进 store 或 `src/api` 模块，统一 `try/catch` → 失败 toast，禁止在组件里裸 `invoke` 散落。
2. **invoke 参数严格匹配**：command 名、字段名、类型与 Rust 端一致（见 1.3）。
3. **不阻塞主线程**：重计算（大列表过滤、文本搜索）放 rAF 分片或后续 Web Worker；禁止同步大循环卡 UI（终端文本搜索 Phase 9 需后端缓冲，前端不串行扫全量）。
4. **Promise 必须处理 reject**：`await` 必 `try/catch` 或 `.catch`；未处理 reject 一律上报（console.warn 或 toast），**禁止**空 catch。
5. **IPC 失败兜底**：关键操作（如广播 `create_broadcast`）失败要有本地兜底（仍按本地目标执行），不让功能因单点 IPC 失败整体失效。

---

## 6. 错误处理

1. **三层**（对齐母规约 5.1）：Rust command 返回 `Result` → 前端 `invoke` `.catch` toast；后台错误经 Tauri event 推前端；UI 事件监听失败有兜底。
2. **前端不吞异常**：事件回调/`invoke`/定时器里异常至少 `console.warn` 或上报，禁止空 `catch {}`。
3. **输入校验**：前端 `invoke` 前对长度/非空做基本校验（如广播命令 ≤4KB），与 Rust 端校验双层兜底。

---

## 7. 命名规范（对齐母规约 4）

1. **TS**：`camelCase` 变量/函数，`PascalCase` 类型/接口/类/组件，`UPPER_SNAKE_CASE` 常量，`kebab-case` 文件名/事件名。
2. **store action 动词开头**：`selectPanel`/`openBroadcastTab`/`clearBroadcastTargets`；getter 名词（`activeLeftPanel`/`broadcastTargetCount`）。
3. **事件名语义化**：`term-output`、`dock-drag-move`、`broadcast-input`；禁止 `data`/`update` 等无意义名。
4. **类型名带领域前缀**避免冲突：`SessionInfo`/`BroadcastMember`/`PanelId`。

---

## 8. 注释规范（对齐母规约 0.4/0.5）

1. **JSDoc 中文**：公共函数/store action 用 `/** */` 含**意图、参数、返回、边界条件、性能注意、典型调用示例**；私有复杂逻辑用 `//` 解释「为什么」。
2. **解释为什么而非做了什么**；描述默认/兼容用中性表述，**禁止**使用「保持历史行为」「兼容历史行为」「向后兼容旧行为」等以「历史」为由的措辞。
3. **性能敏感处必注**：热路径、rAF 回调、大对象引用处写清为什么这样写（如 `markRaw` 原因、`shallowRef` 原因）。

---

## 9. 测试规范（对齐母规约 16 前端）

1. **Vitest + Vue Test Utils**：组件测试覆盖 Canvas 绘制快照、键盘映射、snapshot diff 正确性、store action 行为、组件交互。
2. **store 单测**：对 `selectPanel`/`setBroadcastTargets` 等纯逻辑 action 做状态迁移断言（如设置页退出恢复）。
3. **交付门槛**：`npm run build` 零 TS error 为硬门槛；`npm run lint` 零 error。

---

## 10. 格式化与 lint

1. **ESLint（待引入，见 2.1）**：引入后 `npm run lint` 零 error；当前类型门槛起步于 `npm run build`（`vue-tsc --noEmit` 零 error，已包含在 build 脚本中）。
2. **允许的例外**：极少处 `any`/`eslint-disable` 须**代码旁注释原因**，禁止全局宽松规则（如 `/* eslint-disable */` 整文件）。
3. **Prettier/格式化**：统一缩进、引号、分号（与项目 `.editorconfig`/eslint 配置一致），提交前格式化。
4. **构建产物与包体积**：依赖**按需引入**（如 `lodash` 用 `lodash-es` 单函数、图标按需 import），禁止全量引入；重组件/路由用动态 `import()` 代码分割。Tauri 桌面端包体积不如 Web 敏感，但首屏 JS 应有预算（目标：首屏主包 < 500KB gzip），超预算须在 AICHANGELOG 注明原因。

---

## 11. AICHANGELOG（对齐母规约 14）

- 前端非平凡改动（新增功能、改行为、调结构、改依赖/配置语义、Bug 修复）同样须在 `AICHANGELOG.md` 置顶追加一条，格式与意图复用机制见母规约第 14 节。
- 新条目置顶、空一行、无 `---` 分隔线；写明背景/动机、关键改动点、约束与权衡。

---

## 12. 交付检查清单（前端 DoD）

- [ ] `npm run build`（`vue-tsc`）零 error（0.1 / 10.1）；`npm run lint` 零 error（ESLint 引入后）
- [ ] 无 `any`（或已注释原因）；`strict` 通过（2.1）
- [ ] 热路径无大对象分配/深拷贝；高频更新 rAF 合并（1.1 / 1.2 / 1.6）
- [ ] 大对象 `markRaw`/`shallowRef`；`triggerRef` 同模块；无深度 watch（1.1.2 / 1.1.3 / 1.1.4）
- [ ] Canvas 禁抗锯齿 + `contain` + `v-show`（1.4）
- [ ] `onUnmounted` 清理所有监听/定时器/observer/rAF（1.5）
- [ ] store action 单一职责；组件无业务私状态副本（3.1 / 3.2 / 3.5）
- [ ] `v-if`/`v-show` 选型正确；`v-for` 稳定 key（1.7 / 1.8）
- [ ] invoke 参数与 Rust 严格匹配；失败有兜底（5.2 / 5.5）
- [ ] 非平凡改动已记 AICHANGELOG（11）

> 规则以对应节为准，本清单仅引用；改规则时同步编号即可，避免两处内容漂移。

---

## 13. 反例 / 正例

### 13.1 响应式大对象（❌ vs ✅）
```ts
// ❌ 大快照进 reactive，深层 proxy 每帧开销
const state = reactive({ snapshot: bigGridSnapshot });
// ✅ markRaw + shallowRef，Canvas 直接引用原始对象
const snapshot = shallowRef<GridSnapshot>(markRaw(bigGridSnapshot));
// ✅ markRaw 使整对象失活响应式；需响应式的元数据单独用 ref 暴露，避免整对象转回 reactive
const snapshotVersion = ref(0); // 驱动 computed/watch，Canvas 改完 snapshot 后 snapshotVersion.value++
```

### 13.2 rAF 内分配（❌ vs ✅）
```ts
// ❌ 每帧 new 数组 + map，触发 GC 抖动
function frame() {
  const lines = state.rows.map((r) => r.cells); // 每帧分配
  draw(lines);
  requestAnimationFrame(frame);
}
// ✅ 缓冲在组件外预分配（typed array 零初始化更可预测，适合终端网格数据），回调只读写
const buf = new Uint8Array(COLS * ROWS);
function frame() {
  if (!dirty) return;            // 无脏直接跳过
  fillBuffer(buf, state);        // 原地写，零分配
  drawBuffer(buf);
  dirty = false;
  rafId = requestAnimationFrame(frame);
}
onUnmounted(() => cancelAnimationFrame(rafId));
```

### 13.3 监听泄漏（❌ vs ✅）
```ts
// ❌ 挂载全局监听，组件销毁不清理
window.addEventListener("pointermove", onMove);
// ✅ 对称清理
onMounted(() => window.addEventListener("pointermove", onMove));
onUnmounted(() => window.removeEventListener("pointermove", onMove));
```

### 13.4 深度 watch 大列表（❌ vs ✅）
```ts
// ❌ 深度 watch 遍历整个会话列表，每帧 ~ms 级开销
watch(() => sessionStore.sessions, render, { deep: true });
// ✅ 版本号浅触发，数据就地更新
watch(() => sessionStore.rev, render);
```

### 13.5 IPC 聊天（❌ vs ✅）
```ts
// ❌ 每个字符单独 invoke
for (const ch of text) await invoke("send_input", { ch });
// ✅ 攒一批一次性发（后端追加 CR 执行）
await invoke("broadcast_command", { broadcastId, input: text });
```

### 13.6 v-if 频繁切换画布（❌ vs ✅）
```vue
<!-- ❌ 切换销毁重建 Canvas，~10ms 卡顿 -->
<TerminalCanvas v-if="active" />
<!-- ✅ 仅隐藏，保留节点 -->
<TerminalCanvas v-show="active" />
```
