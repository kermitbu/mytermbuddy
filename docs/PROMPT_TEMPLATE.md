# MyTerm 迭代开发指令模板

> 每次迭代时拷贝本模板，填好占位字段，作为 AI 助手的上下文输入。

---

## 一、项目身份

| 字段     | 值                                                                                                                  |
| -------- | ------------------------------------------------------------------------------------------------------------------- |
| 项目名   | MyTerm                                                                                                              |
| 定位     | VSCode 级跨平台终端 IDE（布局体验对齐 VSCode，终端渲染速度对齐 WindTerm）                                           |
| 产品形态 | Activity Bar（左侧大 icon）+ 可拖拽侧边面板（文件管理/登录历史/设置，可拖到右侧）+ 主区多 tab + 拖拽分屏 + 终端面板 |
| 语言     | Rust (edition 2021) + TypeScript（前端）                                                                            |
| 后端     | Rust：alacritty_terminal::Term + russh + portable-pty + tokio                                                       |
| UI 框架  | **Tauri 2.x** + Vue 3（Composition API + `<script setup>`）+ Pinia                                          |
| 终端渲染 | **Canvas 2D**（前端）+ Rust 后端攒 grid 输出（不走 DOM，不走 xterm.js）                                       |
| 明确禁用 | xterm.js DOM 渲染、Electron、eframe/egui                                                                            |
| 性能目标 | 终端渲染帧率与 WindTerm 同级（单 pane 连续刷大文件 ≥ 50fps）                                                       |

### 产品形态说明（AI 必须理解）

#### 状态 A：VSCode 独占模式（默认）— 左栏显示选中的那个面板，右栏也只显示选中的那个

```
╔══════════════════════════════════════════════════════════════════════════════════════════════════════════╗
║  MyTerm  ●                                                                                   ▼ ■ ✕          ║  ← 标题栏
╠════╦═══════════════════════════╦═══════════════════════════════════════════╦══════════════════════════════╣
║    ║                           ║                                           ║                              ║
║ 📂 ║  📂 会话管理               ║  ┌─ Pane 1 ──────────────────────────────┐  ║ 💻 资源监控                    ║
║ ✓  ║  ───────────────────────  ║  │ ┌─ Tab Bar ────────────────────────┐ │  ║ ────────────────────────────║
║    ║  ── 主机列表 ────────── │  │ │ [终端1 bash] ×  [终端2 ssh] +    │ │  ║ CPU  ████░░░░  42%             ║
║ 📁 ║  ✓ 🖥️ local    (localhost) 2║  │ └─────────────────────────────────┘ │  ║ MEM  ██████░░  63%  12.6GB/20GB║
║    ║  ✓ 🖥️ server-01 (10.0.1.5) 4║  │ ┌───────────────────────────────────┐ │  ║ DISK ███░░░░░  28%  280GB/1TB   ║
║ ⚡ ║  ● 🖥️ server-02 (10.0.2.8) 1║  │ │                                   │ │  ║ NET  ↓ 12MB/s  ↑ 3MB/s         ║
║    ║  ✕ 🖥️ server-03 (10.0.3.12)║  │ │  Canvas 2D 绘制区（占满 Pane）   │ │  ║                              ║
║ 🐚 ║  ⚙ 📋 dev-server  (未连)   ║  │ │  $ echo hello                   │ │  ║ （右栏独占）                  ║
║    ║  ⚙ 📋 prod-01    (未连)   ║  │ │  hello                          │ │  ║  Activity Bar 点哪个icon      ║
║ 🔑 ║  ───────────────────────  ║  │ │  $ tail -f access.log            │ │  ║  右栏就显示那个面板            ║
║    ║  ── server-01 会话 ──── │  │ │  ...                            │ │  ║  当前选中：💻 资源监控          ║
║    ║  ▼ 选中主机，切换下方面板│  │ │                                 │ │  ║                              ║
║    ║    ├─ bash ✓  [活动 pane1] │  │ │  Rust Term grid → Canvas 绘制   │ │  ║                              ║
║ ⚙️ ║    ├─ tail -f access.log ✓ │  │ │  批量攒包 16ms / ≥ 4KB          │ │  ║                              ║
║    ║    ├─ kubectl logs ⏳     ║  │ └───────────────────────────────────┘ │  ║                              ║
║ 💻 ║    └─ top ✓               ║  └──────────────────────────────────────┘  ║                              ║
║ ✓  ║                           ║                                           ║                              ║
╚════╩═══════════════════════════╩═══════════════════════════════════════════╩══════════════════════════════╝
 ▲              ▲                               ▲                                     ▲
 │              │                               │                                     │
 └ Activity Bar └ 左栏（独占一个面板）           └ 主区（每个 Pane 结构如下）            └ 右栏（独占一个面板）
   (7 个 icon)    当前选中 dockSide='left' 的                                          当前选中 dockSide='right' 的
                  那个 icon 对应的面板                                                  那个 icon 对应的面板
                  宽度可拖拽调                                                          宽度可拖拽调

  Pane 层级（从上到下）：
  ┌─ Pane（容器，Vue DOM 组件）
  │  ├─ Tab Bar（Vue DOM 组件：[bash] × [ssh] +）
  │  ├─ Canvas 2D（<canvas> 元素：终端字符全部画在这里）
  │  └─ （可选）状态条（Vue DOM 组件：行数/列数/编码）
  └───────────────────────────────
  Canvas 2D 占满 Pane 内部终端显示区域，**所有终端字符都画在 Canvas 上，没有 DOM 终端文字**

 Activity Bar 交互：
 - 点击 dockSide='left' 的 icon → 左栏切换到该面板（独占）
 - 点击 dockSide='right' 的 icon → 右栏切换到该面板（独占）
 - 点击已选中的 icon → 收起对应栏（栏变窄或隐藏）
 - 可以同时有左栏选中 + 右栏选中（Activity Bar 上可以同时有两个高亮 icon）

 面板 dock 切换（两种方式）：
 - 方式 A：面板右上角 ⬅️➡️ 按钮 → 一键切换 dock 边
 - 方式 B：拖拽 Activity Bar icon 到另一栏区域 → 该面板 dockSide 改变
 - 或拖拽面板标题区跨栏 → dockSide 改变（docking 规则见状态 B）
```

#### 状态 B：拖拽 dock 过程（面板从左栏拖到右栏）

```
  Activity Bar    左栏（当前：📂会话）         主区                              右栏（当前：💻资源）
 ┌────┐         ┌──────────────────┐      ┌──────────────────────────┐      ┌──────────────────┐
 │ 📂 │ ✓       │ 📂 会话管理       │      │ [bash] [ssh] [zsh]        │      │ 💻 资源监控       │
 │    │         │ 🖥️ local ✓       │      │ ──────────────────────── │      │ CPU ████ 42%     │
 │ 📁 │ 待拖    │ 🖥️ ssh 01 ⏳      │      │                          │      │ MEM ██████ 63%   │
 │    │         │                  │      │  Canvas 2D 绘制区          │      │                  │
 │ ⚡ │         │                  │      │  Rust Term grid            │      │                  │
 │    │         │                  │      │                          │      │                  │
 │ 🐚 │         │                  │      │                          │      │ ╔══════════════╗  │
 │    │         │                  │      │                          │      │ ║📁 文件管理    ║  │ ← 半透明副本
 │ 🔑 │         │                  │      │                          │      │ ║ ├─ home/     ║  │    跟随鼠标
 │    │         │                  │      │                          │      │ ╚══════════════╝  │
 │ 🔌 │         │                  │      │                          │      │    目标栏高亮    │
 │    │         │                  │      │                          │      └──────────────────┘
 │ ⚙️ │         └──────────────────┘      └──────────────────────────┘
 │ 💻 │ ✓
 └────┘

  拖拽动作：
  ① Activity Bar 上 📁 icon（当前 dockSide='left'）→ pointerdown 开始拖拽
     或面板标题区 pointerdown 开始拖拽
  ② 拖拽过程中显示半透明面板副本跟随鼠标（Pointer Events + setPointerCapture）
  ③ 目标栏高亮提示（右栏区域出现蓝色边框）
  ④ 松手时判断（只改 dockSide，不改变当前选中面板）：
     - 鼠标在窗口左半 + x < 左栏右边界 → dockSide 保持 'left'
     - 鼠标在窗口右半 + x > 右栏左边界 → dockSide 改为 'right'
     - 鼠标在主区 → 取消拖拽
  ⑤ 松手后如果 dockSide 改了 + 该面板在当前 dockSide 的状态改为 active → 更新左栏/右栏显示
```

#### 状态 C：拖拽完成后（📁 文件管理从左栏 dock 到右栏）

```
╔══════════════════════════════════════════════════════════════════════════════════════════════════════════╗
║  MyTerm                                                                                                     ║
╠════╦═══════════════════════════╦═══════════════════════════════════════════╦══════════════════════════════╣
║    ║                           ║                                           ║                              ║
║ 📂 ║  📂 会话管理               ║  [终端1 bash] [终端2 ssh-server] [终端3 zsh] ║ 📁 文件管理                    ║
║ ✓  ║  ───────────────────────  ║  ──────────────────────────────────────    ║ ────────────────────────────║
║    ║  ── 主机列表 ────────── │  │                                           ║ ├─ ssh-server-01/             ║
║ 📁 ║  ✓ 🖥️ local    (localhost) 2║  ┌─ Pane 1 ──────────────────────────────┐  ║ │  ├─ home/                    ║
║ ✓  ║  ✓ 🖥️ server-01 (10.0.1.5) 4║  │  Canvas 2D 绘制区                      │  ║ │  ├─ etc/                     ║
║    ║  ● 🖥️ server-02 (10.0.2.8) 1║  │  Rust Term grid → Canvas               │  ║ │  └─ var/                     ║
║ ⚡ ║  ✕ 🖥️ server-03 (10.0.3.12)║  │  批量攒包 16ms / ≥ 4KB                 │  ║ ├─ ssh-server-02/             ║
║    ║  ⚙ 📋 dev-server  (未连)   ║  └──────────────────────────────────────┘  ║ └─ local/                     ║
║ 🐚 ║  ⚙ 📋 prod-01    (未连)   ║                                           ║                              ║
║    ║  ───────────────────────  ║                                           ║ （右栏现在显示 📁 文件管理） ║
║ 🔑 ║  ── server-01 会话 ──── │  │                                           ║  💻 资源监控被切走了          ║
║    ║  ▼ 选中主机，切换下方面板│  │                                           ║  要回去再点 Activity Bar 💻    ║
║ 🔌 ║    ├─ bash ✓  [活动 pane1] │  │                                           ║                              ║
║    ║    ├─ tail -f access.log ✓ │  │                                           ║                              ║
║ ⚙️ ║    ├─ kubectl logs ⏳     ║                                           ║                              ║
║    ║    └─ top ✓               ║                                           ║                              ║
║ 💻 ║                           ║                                           ║                              ║
╚════╩═══════════════════════════╩═══════════════════════════════════════════╩══════════════════════════════╝

  变化对比状态 A：
  - 📁 文件管理 dockSide 从 'left' 变成了 'right'
  - Activity Bar 上 📁 icon 现在有**两个高亮**（因为 dock 在右栏了，但右栏当前选中它）
  - 右栏的 💻 资源监控被切走了（Activity Bar 💻 还是高亮，但右栏显示 📁）
  - 左栏没有变化（还是 📂 会话管理独占）
  - 要切回 💻 资源监控 → 再点一下 Activity Bar 💻 icon
```

#### 面板数据结构（Vue Pinia store，纯文字描述）

Panel store 是**纯前端**，零 Rust 依赖。核心字段：

- **Panel 接口**：7 个面板，每个包含 id（固定标识）、icon、title、dockSide（'left' 或 'right'，独立决定 dock 哪边）、active（该 icon 当前是否被点击选中）、openIn（'sidebar'=侧栏独占面板；'tab'=主区标签页，复用标题栏顶层「主机标签」，显示期间收起两侧栏、不可 dock 到侧栏；设置面板为 tab 型）
- **全局状态**：panels 列表（固定 7 个）、leftWidth（左栏宽度可拖拽调整，默认 280px）、rightWidth（右栏宽度默认 320px）、hidden（Set，完全隐藏的面板 id，Activity Bar icon 不显示）
- **当前显示逻辑**：左栏显示 panels 中 dockSide='left' 且 active=true 且 openIn='sidebar' 的那一个；右栏显示 panels 中 dockSide='right' 且 active=true 且 openIn='sidebar' 的那一个；**左栏和右栏各自最多显示 1 个面板**（独占）；openIn='tab' 的面板（设置）复用标题栏顶层标签：pane 树里有一个 `kind: "settings"` 的 tab（`paneStore.openSettingsTab`，已存在则只激活），不在 pane 子标签栏出现，激活期间两侧栏收起、退出时恢复进入前的显隐
- **动作**：selectPanel（点击 Activity Bar icon：tab 型面板打开/激活主区的设置 tab；sidebar 型面板把同 dockSide 的其他面板设为 inactive，目标面板设为 active，如果目标已经 active 则收起对应栏）、dockPanel（拖拽 icon 到另一栏，只改 dockSide，不改 active；tab 型不可 dock）、hide/show（隐藏/显示面板，Activity Bar icon 消失/出现）、setWidth（拖拽分割条时实时更新）

面板内容需要 invoke Rust（比如文件树 ls、SSH 密钥列表、资源监控数据），但面板的 dock 位置、显示隐藏、当前选中、栏宽度全部纯前端管理。

#### 会话存储结构（双层面板：主机列表 + 会话详情）

**会话管理面板采用 VSCode 风格双层面板布局：上半部分主机列表（紧凑行）、下半部分选中主机的会话详情。两层之间有可拖拽分割条。**

```
┌─ 会话管理 ───────────────────────┐
│ ── 主机列表 ─────────────────── │  ← 上层（紧凑行，每行一个主机）
│ 每行格式：状态icon + 主机名 + 地址 + badge(会话数)
│ ✓ 🖥️ local    (localhost)        2   ← ✓ 已连接，badge=活跃会话数
│ ✓ 🖥️ server-01 (10.0.1.5)        4   ← 点击选中（高亮）
│ ● 🖥️ server-02 (10.0.2.8)        1   ← ● 正在连接（转圈动画）
│ ✕ 🖥️ server-03 (10.0.3.12)          ← ✕ 已断开（灰显，可点重连）
│ ⚙ 📋 dev-server  (未连)             ← ⚙ 预设 SSH 配置（还没连）
│ ⚙ 📋 prod-01    (未连)
│ ▲ 按状态分色；点击选中 → 下层切换 │
│ 双击主机 → 快速创建新会话          │
├──────────────────────────────────┤  ← 可拖拽分割条
│ ── server-01 会话 ────────────── │  ← 下层（选中主机的会话详情）
│   ├─ bash ✓  [活动 pane-1]        │
│   ├─ tail -f access.log ✓         │
│   ├─ kubectl logs -f ⏳          │
│   └─ top ✓                        │
│ ▲ 点击会话项 → 激活对应 Pane tab │
│ 会话行尾：pane 标识 + 关闭按钮    │
└──────────────────────────────────┘
```

**后端数据模型（Rust SessionManager 维护，前端通过 Tauri event 接收）：**

```
HostEntry（主机条目 — 上层主机列表的每一行）
  ├─ hostId：唯一标识（Rust 生成）
  ├─ hostType："local" | "ssh" | "preset"（预设 SSH 配置，未连）
  ├─ displayName：展示名（如 "server-01"）
  ├─ hostAddr：地址（如 "10.0.1.5" / "localhost"）
  ├─ status：✓ 已连接 / ● 正在连接 / ✕ 已断开 / ⚙ 预设未连
  ├─ sessionCount：活跃会话数（用于 badge 显示）
  ├─ lastConnectedAt：上次连接时间（断连时显示）
  └─ expanded：是否展开（前端 Pinia 控制折叠，不回写 Rust）

SessionInfo（会话条目 — 下层会话详情的每一行）
  ├─ sessionId：唯一标识
  ├─ hostId：归属哪个主机
  ├─ displayName：显示名（如 "bash" / "tail -f access.log"）
  ├─ status：✓ 活跃 / ⏳ 等待 / ✕ 断连 / ● 正在连接
  ├─ paneId：绑定到哪个 Pane（为空=还没分配）
  ├─ isActive：当前是否在 Pane 上显示为活动 tab
  └─ createdAt：创建时间

前端职责：渲染双层面板、处理主机点击选中/切换、处理会话项点击激活 Pane tab、分割条拖拽、折叠展开状态。
后端职责：SessionManager 维护 HostEntry + SessionInfo 列表、状态变更时通过 Tauri event 推送、管理 Term + PTY/SSH channel 生命周期。
```

#### 状态 D：主区分屏（两个 pane）— 侧栏保持各自独占

```
╔══════════════════════════════════════════════════════════════════════════════════════════════════════════╗
║  MyTerm                                                                                                     ║
╠════╦═══════════════════════════╦═══════════════════════════════════════════╦══════════════════════════════╣
║    ║                           ║                                           ║                              ║
║ 📂 ║  📂 会话管理               ║  ┌─ Pane 1 ──────────────┬─ Pane 2 ────────┐ ║ 💻 资源监控                    ║
║ ✓  ║  ───────────────────────  ║  │ ┌─ Tab Bar ─────────┐ │ ┌─ Tab Bar ─────┐ │ ║ ────────────────────────────║
║    ║  🖥️ local bash ✓          ║  │ │ [bash] ×     +     │ │ │ [ssh] ×     +  │ │ ║ CPU ████ 42%                   ║
║ 📁 ║  🖥️ ssh root@server-01 ⏳  ║  │ └─────────────────┘ │ └──────────────┘ │ ║ MEM ██████ 63%                 ║
║    ║                           ║  │ ┌─ Canvas 2D ─────┐ │ ┌─ Canvas 2D ─┐ │ ║                                ║
║ ⚡ ║                           ║  │ │ Canvas 2D        │ │ │ Canvas 2D     │ │ ║  （侧栏完全不受主区分屏影响） ║
║    ║  （左栏独占）              ║  │ │ Rust Term #1     │ │ │ Rust Term #2  │ │ ║  （右栏独占）                  ║
║ 🐚 ║                           ║  │ │ local PTY bash   │ │ │ SSH server-01 │ │ ║                                ║
║    ║                           ║  │ └─────────────────┘ │ └──────────────┘ │ ║                                ║
║ 🔑 ║                           ║  └───────────────────────┴────────────────┘ ║                                ║
║    ║                           ║   ▲ 分割条（可拖拽调宽度，纯前端 Vue）       ║                                ║
║ ⚙️ ║                           ║                                           ║                                ║
║    ║                           ║                                           ║                                ║
║ 💻 ║                           ║                                           ║                                ║
║ ✓  ║                           ║                                           ║                                ║
╚════╩═══════════════════════════╩═══════════════════════════════════════════╩══════════════════════════════╝
       主区分屏不影响侧栏：
       - 左栏/右栏保持各自独占显示
       - 每个 Pane 独立：Tab Bar（Vue DOM）+ Canvas 2D（终端显示）+ Rust Term 实例
       - 分割条是 Vue DOM 组件，纯前端
```

#### 状态 E：嵌套分屏（3 pane）— 侧栏保持各自独占

```
╔══════════════════════════════════════════════════════════════════════════════════════════════════════════╗
║  MyTerm                                                                                                     ║
╠════╦═══════════════════════════╦═══════════════════════════════════════════╦══════════════════════════════╣
║    ║                           ║ ┌─ Pane 1 ─────────┬─ Pane 2a ────────┐   ║                              ║
║ 📂 ║  📂 会话管理               ║ │ ┌─ Tab Bar ─────┐ │ ┌─ Tab Bar ─────┐ │   ║ 💻 资源监控                    ║
║ ✓  ║  ───────────────────────  ║ │ │ [bash] ×   +  │ │ │ [ssh] ×    +   │ │   ║ ────────────────────────────║
║    ║  🖥️ local bash ✓          ║ │ └───────────────┘ │ └──────────────┘ │   ║ CPU ████ 42%                   ║
║ 📁 ║  🖥️ ssh root@server-01 ⏳  ║ │ ┌─ Canvas 2D ──┐ │ ┌─ Canvas 2D ─┐ │   ║ MEM ██████ 63%                 ║
║    ║                           ║ │ │ Rust Term #1  │ │ │ Rust #2a    │ │   ║                                ║
║ ⚡ ║                           ║ │ │ local bash    │ │ │ SSH server  │ │   ║                                ║
║    ║                           ║ │ └───────────────┘ │ └──────────────┘ │   ║                                ║
║ 🐚 ║                           ║ └─────────────────┴────────────────┘   ║                                ║
║    ║                           ║ ┌─ Pane 2b ──────────────────────────┐   ║                                ║
║ 🔑 ║                           ║ │ ┌─ Tab Bar ─────────────────────┐ │   ║                                ║
║    ║                           ║ │ │ [zsh] ×    +                   │ │   ║                                ║
║ ⚙️ ║                           ║ │ └─────────────────────────────────┘ │   ║                                ║
║    ║                           ║ │ ┌─ Canvas 2D ────────────────────┐ │   ║                                ║
║ 💻 ║                           ║ │ │ Canvas 2D  Rust Term #2b         │ │   ║                                ║
║ ✓  ║                           ║ │ │ local zsh                       │ │   ║                                ║
║    ║                           ║ │ └─────────────────────────────────┘ │   ║                                ║
║    ║                           ║ └──────────────────────────────────────┘   ║                                ║
╚════╩═══════════════════════════╩═══════════════════════════════════════════╩══════════════════════════════╝
        嵌套结构（主区内部）：
        Pane 1  ──────┐
                      ├── Pane 2a (ssh) — 含独立 Tab Bar + Canvas 2D
        Pane 2 (右列) ─┤
                      └── Pane 2b (zsh) — 含独立 Tab Bar + Canvas 2D
        每个 Pane 独立：Tab Bar（Vue DOM）+ Canvas 2D（终端显示）+ Rust Term 实例
        侧栏完全不受主区分屏影响
```

#### 状态 F：Tab 拖出成新 pane（拖放动态）

```
  拖拽前                          拖拽中（拖 tab 到右边缘）              拖拽后（自动分屏）
 ┌──────────────┐              ┌──────────────┐              ┌────────────┬─────────────┐
 │ [bash] [ssh] │              │ [bash]  ➡️   │              │ [bash]    │   [ssh]     │
 │              │              │              │              │            │             │
 │   Pane 1     │   拖拽方向→  │   Pane 1     │              │  Pane 1    │  Pane 2     │
 │  Canvas 2D   │              │  Canvas 2D   │              │ Canvas 2D  │ Canvas 2D   │
 │  Rust Term   │              │  Rust Term   │              │ Rust Term  │ Rust Term   │
 │              │              │              │              │   (bash)   │   (ssh)     │
 └──────────────┘              └──────────────┘              └────────────┴─────────────┘
                                边缘高亮提示                     分割条出现
```

#### 数据流图（Rust 后端 → 前端 Canvas 2D）

```
┌─────────────────────────────────────────────────────────────────────────────┐
│  Rust tokio 线程池（后台 task）                                              │
│                                                                             │
│  ┌─ Pane 1 后台 task ──────────────────────────────────────────────────┐   │
│  │                                                                     │   │
│  │  portable-pty              std::sync::mpsc                        │   │
│  │  ┌───────────┐  read loop  ┌─────────────┐  try_recv  ┌──────────┐│   │
│  │  │ PTY child │────────────►│ backend_to_ │──────────► │          ││   │
│  │  │ bash/zsh  │  Vec<u8>    │ term_rx     │  Vec<u8>   │  Term    ││   │
│  │  └───────────┘             └─────────────┘             │ (grid)   ││   │
│  │                                                         └────┬─────┘│   │
│  │                                                              │      │   │
│  │                                                         grid 输出   │   │
│  │                                                              │      │   │
│  │                                                              ▼      │   │
│  │  ┌─ 16ms flush task ──────────────────────────────────────────────┐ │   │
│  │  │  定时器触发：遍历 Term grid 生成 snapshot，                    │ │   │
│  │  │  攒到 output_buf，满 4KB 或每 2 次 tick 时                     │ │   │
│  │  │  一次性 Tauri event emit 推给前端，然后清 buffer               │ │   │
│  │  │  （零 clone 攒包，用 extend / drain move 数据）                │ │   │
│  │  └───────────────────────────────────────────────────────────────┘ │   │
│  └─────────────────────────────────────────────────────────────────────┘   │
│                                                                             │
│  每 pane 独立一套：                                                         │
│  - 独立 portable-pty / russh 后台 task                                      │
│  - 独立 channel 对                                                          │
│  - 独立 Term 实例                                                           │
│  - 独立 16ms flush task                                                     │
└─────────────────────────────────────────────────────────────────────────────┘
                              │
                              │ Tauri event emit（批量，每 pane 独立 event）
                              ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│  Vue 前端                                                                    │
│                                                                             │
│  ┌─ TerminalCanvas.vue（每 pane 一个实例） ────────────────────────────┐   │
│  │  组件挂载时：订阅 Rust 推过来的 term-output 事件                  │   │
│  │  收到输出时：更新本地 reactive snapshot 数据                      │   │
│  │                                                                     │   │
│  │  requestAnimationFrame 循环：检查 snapshot 是否更新，             │   │
│  │  更新则直接调 Canvas 2D API 重绘所有 cell                         │   │
│  │                                                                     │   │
│  │  键盘输入：keydown 捕获后 invoke 调 Rust 后端写入 PTY stdin       │   │
│  └─────────────────────────────────────────────────────────────────────┘   │
│                                                                             │
│  ┌─ Activity Bar.vue ──┐   ┌─ SidePanel.vue ──┐   ┌─ DockManager.vue ──┐   │
│  │ 左侧大 icon 栏       │   │ 文件树/历史/设置  │   │ 拖拽布局管理       │   │
│  │ 纯前端，零 Rust 依赖 │   │ 纯前端，ls 需 invoke│   │ 纯前端 CSS 布局    │   │
│  └─────────────────────┘   └───────────────────┘   └─────────────────────┘   │
└─────────────────────────────────────────────────────────────────────────────┘

  关键数据流约束：
  ① 终端输出：PTY → Term → 攒 16ms / 4KB → Tauri event → Canvas 批量画（禁止每字符单独 invoke）
  ② 键盘输入：keydown → invoke('handle_input') → Rust key_event_to_bytes → ui_to_backend channel → PTY stdin
  ③ 文件树 ls：点击文件夹 → invoke('list_dir') → Rust std::fs / SFTP → 返回列表 → 前端渲染
  ④ 布局拖拽：纯前端 CSS + JS，**零 Rust 依赖**
```

布局可切换：

- Activity Bar icon → 点击切换侧边面板内容
- 侧边面板 → 拖拽到右侧 / 隐藏 / 浮动
- 主区 tab → 拖拽到边缘自动分屏（上下/左右）
- 分屏 pane → 拖拽可合并回单 pane
- tab 关闭 → 关闭对应后端 session

**核心架构约束**：

- 每个终端 pane = **一个 Rust Term 实例** + 一个独立 channel 对 + 一个独立 SessionHandle，**全部在 Rust tokio 线程池**里，不跨 JS/Rust 边界
- 终端输出**批量攒 16ms** 后一次性 invoke 给前端 Canvas，减少 IPC 次数
- 键盘输入前端捕获后直接 invoke 传 Rust，Rust 写入对应 pane 的 channel
- Activity Bar / 侧边面板 / dock / tab bar → **纯前端 DOM 组件**，零 Rust 依赖

---

## 二、架构铁律（任何迭代不得违反）

### 分层

```
┌──────────────────────────────────────────────────────────┐
│  Tauri 前端 (Vue 3 + TypeScript)                        │
│  ├── Activity Bar（左侧大 icon，CSS 布局）               │
│  ├── 侧边面板（文件树/历史/设置，可拖到右侧）            │
│  ├── Dock 布局管理器（drag-and-drop，纯前端）             │
│  ├── Tab Bar（多 tab 管理）                              │
│  └── TerminalCanvas（每 pane 一个 <canvas>，2D 绘制）    │
├──────────────────────────────────────────────────────────┤
│  Tauri IPC 层（#[tauri::command] invoke_handler）        │
│  ├── 前端 → Rust：键盘输入 / resize / session 操作       │
│  └── Rust → 前端：终端输出字节流（批量 invoke 或事件）   │
├──────────────────────────────────────────────────────────┤
│  Rust 后端模块                                           │
│  ├── session    SessionManager + SessionHandle trait     │
│  ├── terminal   alacritty_terminal::Term + grid 输出攒包 │
│  ├── backend    portable-pty / russh（tokio 线程池）     │
│  ├── channel    每 pane 独立一对 mpsc                    │
│  └── config     Arc<Config> 全局共享                     │
└──────────────────────────────────────────────────────────┘
```

### 必须遵守的约束

1. **每个 pane 独立 Term**：每个 pane 持有自己的 `alacritty_terminal::Term` 实例、自己的 channel 对、自己的 `SessionHandle`。Term 在 Rust tokio 线程池里（Tauri command handler 或 spawn 的 task），**不需要跨线程 Send**（Term 不是 Send，但 Tauri command 默认跑在 tokio 线程池，Term 可以安全持有）。
2. **终端输出批量攒包**：Term output 先攒进 `Vec<u8>`，**16ms 定时器触发**（或累计到 ≥4KB）后一次性 Tauri event 推给前端。**攒包前 Rust 内部先做行级脏标记**（维护 `dirty_rows: BitSet`，alacritty grid 每行一个标记），snapshot 只包含变化的行，不是整个 grid 100×30。**IPC 序列化用 `bincode`**（比 JSON 快 5-10x，体积小 60-80%）。**禁止**每个 ANSI 字符单独 invoke — IPC 开销会把终端渲染拖垮。
3. **Canvas 2D 直接绘制，不走 DOM**：前端 TerminalCanvas 拿到 Rust 推过来的 grid snapshot（或脏行 diff），直接调 `CanvasRenderingContext2D` API 画字符。**两层前端绘制优化（关键！cat 大文件刷屏也能 60fps）**：
   - **连续同色分块绘制**：一行里连续同背景色 cell 合一次 `fillRect`；连续同色同字重字符合一次 `fillText`。一行 100 个 cell 从约 200 次 API 调用降到 ≤6 次
   - **离屏滚动优化**：高频滚动时，用 `ctx.drawImage()` 把当前画布整体上移 N 行，只画新出现的几行。60fps 连续刷大文件零丢帧
   **禁止**用 xterm.js 的 DOM 渲染路径 — 性能差 2-3 倍。
4. **Tokio runtime 在 main 创建一次**，用 `tauri::Builder` 的 `invoke_handler` 注册 command，command 内部 `tokio::spawn` 后台任务。**禁止**在 command 内部 `Runtime::new()`。
5. **Rust 内部 channel 方向固定（每个 pane 独立一对）**：
   - `backend_to_term`：后端 PTY/SSH → Term，type `Vec<u8>`，**丢旧消息**（终端输出要最新），用 `std::sync::mpsc`（command handler 内 `try_recv`）
   - `ui_to_backend`：前端 invoke → 后端 PTY stdin，type `Vec<u8>`，**丢新消息**（用户输入要有序），用 `tokio::sync::mpsc`（后台 task `recv().await`）
   - **禁止**两个方向同类型 — `std::sync::mpsc::recv()` 会阻塞 tokio worker 线程
6. **前端键盘输入 → Rust invoke**：前端捕获 keydown/keypress，映射成字节后 `invoke("handle_input", { pane_id, bytes })` 传给 Rust。Rust 做 `key_event_to_bytes` 映射（标准 Ctrl+C/D/L... + 方向键 CSI 序列），再写入对应 pane 的 `ui_to_backend` channel。**key_event_to_bytes 是纯函数**，不做 I/O。
7. **activity bar / 侧边面板 / dock / tab bar → 纯前端**：这些布局组件用 Vue + CSS 实现，**不经过 Rust**。只有文件树的 `ls` / `stat` 操作 invoke Rust（本地 fs 或 SSH SFTP）。前端保持轻量，不承担终端渲染逻辑。
8. **前端不持有 Term 引用**：前端 Canvas 只负责"像素化 grid 输出"，不知道 Term、不知道 PTY、不知道 SSH。前端和 Rust 的唯一接口是：① invoke 调用 session 操作；② 订阅 Rust event 收终端输出字节流。
9. **架构扩展原则（7 条，任何迭代不得违反）**：
   - **Session trait 统一抽象**：LocalSession / SshSession / SFTP 都实现 `Session` trait，SessionManager 只持有 trait 对象，扩展新后端不用改 Manager 内部代码
   - **Renderer 与 Source 解耦**：`CanvasRenderer::snapshot(term)` 只从 alacritty Term 生成 snapshot，不关心数据来自 PTY 还是 SSH
   - **前端 TerminalCanvas 纯渲染**：不知道 PTY/SSH 区别，只消费 grid snapshot + 调用 `draw()`
   - **Tauri event 按 event_name 分类型**：`session.output` / `session.status` / `session.list` / `file-tree.ls` 各事件独立，前端按事件名分发到对应面板 store
   - **后端模块独立**：backend/ 目录 local.rs / ssh.rs / sftp.rs 各自一个文件，模块内私有、只通过 Session trait 暴露
   - **面板数据接口一个 command 一个功能**：会话面板 `list_sessions`、文件树 `list_files`、资源监控 `server_stats` — command 不做额外事情
   - **Config 统一反序列化**：`Arc<Config>` 全局共享，serde 反序列化一份 config.json，所有模块读同一份

---

## 三、迭代元信息（每次迭代填这里）

| 字段         | 内容                                         |
| ------------ | -------------------------------------------- |
| 阶段编号     | Phase N / 预计 M 阶段                        |
| 本次目标     | 一句话                                       |
| 涉及模块     | 前端（Vue 组件）/ Rust 后端模块              |
| 新增依赖     | 有 / 无（有则列 crate 名 + npm 包名 + 理由） |
| 预计输出文件 | 列出要新增/修改的文件路径                    |
| 前置条件     | 依赖上一阶段的什么产物                       |

---

## 四、预计 Phase 路线图

> 每个 Phase 开始时，只实现标注「新增依赖」明确列出的 crate / npm 包。其他依赖后续 Phase 按需引入。
> 顺序依据：**前端驱动，先搭完整 VSCode 布局骨架（Phase 1-2，零业务后端），再逐个接真实功能**（Phase 3+）。理由：Tauri 项目前端 Vue 是壳，后端 Rust 是引擎。壳没搭好，引擎没地方装；先搭骨架可快速验证布局，避免后端写一堆代码后布局改了又要返工。

| Phase       | 内容                                                     | 新增依赖                                    | 验收                                            |
| ----------- | -------------------------------------------------------- | ------------------------------------------- | ----------------------------------------------- |
| **1** | Tauri 空壳 + Vue 左中右三栏布局骨架（纯静态占位）+ Activity Bar 8 icon + Panel store（dockSide / active / leftWidth / rightWidth）+ 8 面板占位框 + 拖拽 dock（Activity Bar icon + 面板标题区可拖）+ 左/右栏分割条可拖拽调宽 | tauri, vite, vue, @tauri-apps/api, pinia | `cargo tauri dev` 弹出窗口，看到 Activity Bar 8 icon + 左中右三栏 + 点击 icon 切换面板 + 拖拽 dock 到另一栏 + 分割条可拖拽 |
| **2** | 主区 Pane 容器 + Tab Bar（Vue DOM）+ Canvas 2D 占位框（`<canvas>` 元素灰框）+ 多 pane 分屏（Vue Splitter，上下/左右）+ tab 拖拽分屏（tab 拖到 Pane 边缘自动分屏）+ tokio runtime 初始化（Arc<Runtime> 注入 Tauri State，还没实际用） | **无**（纯前端 Vue DOM 组件） | 看到 Pane 容器 + Tab Bar + Canvas 灰框 + 右键 tab 拆分上下/左右分屏 + tab 拖到边缘自动分屏；**视觉完整但 Canvas 还不画真实字符** |
| **3** | Rust 后端本地 PTY + alacritty_terminal::Term + Canvas 2D 真实字符绘制 + key_event_to_bytes 纯函数 + 16ms / ≥4KB 批量攒包推送 + Term grid → Canvas 遍历绘制 | alacritty_terminal, portable-pty | 单 pane 跑 bash，敲命令出输出，≥ 50fps，Ctrl+C / Ctrl+D 生效 |
| **4** | SessionManager（Rust 后端）+ 多会话管理（多 PTY 实例）+ 会话管理面板接真实数据（HostEntry + SessionInfo event 推送）+ 会话面板双层渲染（上主机列表 + 下会话详情）+ 命令群发（broadcast_command 批量写入多 PTY；面板勾选 + 底部群发输入框 + 主区自动分块网格视图 Phase 1 已布局）+ 快速命令面板分组管理（单级分组/折叠/新建/编辑/删除/快捷键录制与全局触发 Phase 1 已布局，Phase 4 接真实发送与 config 持久化，Phase 9 快捷键冲突收编） | **无**（Phase 3 已齐全） | 会话管理面板显示真实主机列表（✓●✕⚙ 状态）+ 点击会话激活对应 Pane tab + 勾选多台主机群发命令，主区分块网格实时显示各主机同步输出（≤3 台单行铺开，≥4 台按 √n 折行）+ 快速命令 ▶ 发送到活动终端 |
| **5** | SSH 会话（russh）+ 密码登录 + 主机列表 ●/✕ 状态联动 + SSH 会话显示在会话面板 | russh                                       | 新增 SSH tab，密码登录远程服务器，会话面板显示 SSH 主机 |
| **6** | SFTP 远程文件树（文件管理面板接真实数据）+ SSH 密钥管理面板（**上下两块**：上块=密钥列表，生成 ed25519/RSA / 导入 / 删除（提示绑定主机数）/ 行内显示算法徽标+指纹+绑定计数 / ⬆ 一键推送公钥到 authorized_keys；下块=凭据对库「用户名+密码」，WindTerm OneKey 模式：新建主机时选用、连接时未配置认证则自动提示选择；落盘加密存储）+ 资源监控面板（通过 SSH remote 执行 top/vmstat）。新建主机弹窗认证方式改为「凭据对 / 密钥」引用（替换 Phase 1 占位的明文密码字段） | **无**（russh 已在 Phase 5） | 文件树浏览远程目录 + 生成密钥→推送→密钥登录成功 + 新建凭据对→主机引用→连接自动填充 + CPU/MEM/DISK/NET 曲线（资源监控绑定当前活动具体会话，群发会话下隐藏，无具体会话时图标禁用） |
| **7** | Config 文件（serde 反序列化）+ 主题 + 字体大小 + shell 配置 + 快捷键配置 + **Dock「主题」入口**（打开主题切换，多套配色风格）+ 状态栏接入 config（编码/语言动态值；状态栏已在先行实现） | serde, serde_json, thiserror                | 启动加载 config.json，主题生效，Dock 主题入口可切换多套配色 |
| **8** | 终端滚动（alacritty_terminal scrollback）+ 文本选择（鼠标拖选 + Canvas 2D 绘制高亮）+ 复制粘贴（剪贴板 + 右键菜单） | 无                                          | 鼠标选中文本，Ctrl+C 复制                       |
| **9** | 快捷键绑定（全局 + 终端内）+ **搜索面板**（dock「搜索」入口 + 标题栏搜索框，VSCode 风格检索主窗体终端文本/滚动缓冲，列出匹配行与定位）+ 命令面板（Ctrl+Shift+P，搜索功能/命令）+ 会话历史（跨 pane 搜索 + 一键重执行） | 无 | dock「搜索」面板与标题栏搜索框可检索主窗体终端文本；Ctrl+Shift+P 打开命令面板 |

**规则**：每次只做一个 Phase；Phase 之间可以插入小的 bugfix / refactor，但不跨 Phase 提前实现。Phase 1-2 零业务后端（只有 Tauri 空壳和 Vue 布局骨架），Phase 3 才开始写第一个终端功能（本地 PTY）。

> 变更记录统一写在项目根目录 `AICHANGELOG.md`，PROMPT_TEMPLATE 不重复维护已完成阶段。

---

### 验收标准

- [ ] `cargo check` 无 warning
- [ ] `cargo clippy -- -D warnings` 零 warning
- [ ] `cargo tauri dev` 可启动且不 panic
- [ ] 手动验证步骤写在迭代结束回复里

### 明确**不做**的事

- [ ] 不实现真实终端（Canvas 2D 只画灰框，不接 PTY）
- [ ] 不实现 tokio runtime（Phase 2 才初始化）
- [ ] 不实现任何 Tauri command / event（Phase 2 开始）
- [ ] 不实现 SSH（Phase 5 才做）
- [ ] 不实现远程文件树（Phase 6 才做）
- [ ] 不实现配置文件（先用硬编码）

---

## 五、交付格式（AI 每次迭代结束必须输出）

```
### 修改清单
| 文件 | 变更类型 | 说明 |
|---|---|---|

### 运行验证
1. `cargo tauri dev` 后……
2. 看到……说明成功

### 验收结果
- [ ] cargo check 通过
- [ ] cargo clippy 通过（零 warning）
- [ ] cargo tauri dev 启动正常
- [ ] 手动验证通过 / 未通过（原因）
- [ ] AICHANGELOG.md 已追加本次记录

### 下一阶段建议
一句话说下 Phase N+1 应该做什么。
```

---

## 六、错误复现时必须提供

1. `cargo check` 完整输出
2. 相关文件路径 + 行号
3. 最小复现步骤（如果是运行时问题）
4. 依赖版本：`cargo tree -i <crate>` 输出

没有以上信息，不要尝试修 bug。


## 七、发现遗留的缺陷

1. ctrl+shift+tab 切换tab不生效；

2. 输入提示菜单在光标底部弹出的时候没有问题，在光标上面弹出来的时候，delete之后，弹窗的右上角位置没有变化，应该是不对的，如果在上面弹出来的话，应该是左下角或右下角保持不变；

3. 文件管理支持命令行进入某个文件夹
4. 文件管理也支持新tab进入某个文件夹
5. 文件管理支持横向滚动，单个文件不要换行，
6. 标题栏的高度应该再窄一些，可以保留现在的4/5的高度差不多
7. 文件管理显示的文件使用Nerd字体的图标来标注文件类型
8. 目录错乱
9. 输入内容（内容有一定的长度，比如超过半行，为了更好触发），然后拖拽窗口右侧改变窗体的宽度，导致内容有挤压自动重绘换行，之后再切换到全屏最大化，输入的内容变错乱了，还出现了重复的内容，排版也错误

10. 文件管理 需要加列名，每列左对齐
12. 主题风格增加一个lazyvim配色风格
13. 文件管理路径的输入框美化一下，可以仅底部有和横杠的那种，不要一个方正的输入框效果
14. 输入提示更智能一些，比如输入cd命令，提示内容有几种情况：
	1. 绝对路径串（目录存在）
	2. 相对路径串（当前目录存在）
	3. 相对路径串（当前目录不存在）
	4. 绝对路径串（目录不存在）
	如果是相对路径，但是目录还不存在，提示里面就不应该列出来
	如果是绝对路径，内容不存在也不应该列出来
	1，2应该按使用的频率排序后展示，3，4不应该被列出来(但3，4不能自动删除，因为可能是别的会话需要用到)
15. 完善快捷键
16. 文件管理的刷新按钮需要放到菜单里面，将刷新按钮的位置换成定位按钮，自动将文件管理的目录进入当前主窗口所在的目录
17. 提示词应该多说一些常用的，匹配当前正打开的tab页
