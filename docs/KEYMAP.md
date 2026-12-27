# MyTermBuddy 快捷键清单

> 用途：盘点当前所有快捷键，便于规划后续调整。按修饰键归类：`Alt+…` → `Ctrl+…` → `Ctrl+Shift+…` → 其它组合 → 面板/终端内导航 → Shell 自身键位。
> 三类区分很重要：
> - **可配置**：在「设置 → 快捷键」里改，存于 `configStore.shortcuts`（键名 `ShortcutConfig`）。
> - **硬编**：写死在源码里，设置页改不了，要改需动代码。
> - **仅提示（Shell）**：不是 MyTermBuddy 的键，是 Bash/Zsh/PowerShell/CMD 自己的键；MyTermBuddy 只在标题栏命令中心轮换提示里展示，应用不拦截、不可配置。

---

## 一、`Alt+…`（应用级）

| 键位 | 功能 | 类型 | 来源 / 作用域 |
|------|------|------|---------------|
| `Alt+F` | 搜索终端内容 | 可配置 `search`（与 `Ctrl+Shift+F` 并列） | `App.vue` 窗口捕获，终端聚焦时 |
| `Alt+N` | 新建终端 | 可配置 `newTerminal`（与 `Ctrl+Shift+T` 并列） | `App.vue` 窗口捕获，终端聚焦时 |
| `Alt+Q` | 关闭当前标签 | 可配置 `closeTab`（与 `Ctrl+W` 并列） | `App.vue` 窗口捕获，终端聚焦时 |
| `Alt+C` | 复制终端选区 | 可配置 `copy`（与 `Ctrl+Shift+C`/`Ctrl+Insert` 并列） | `TerminalCanvas.vue` 终端内 |
| `Alt+V` | 粘贴到终端 | 可配置 `paste`（与 `Ctrl+Shift+V`/`Shift+Insert` 并列） | `TerminalCanvas.vue` 终端内 |
| `Alt+F1` | 一键切换三栏（活动栏 Dock + 左右侧栏）：任一栏可见则全部隐藏，全隐藏则全部恢复 | 硬编（仅 `Alt`，按物理键位 `F1`） | `App.vue` 窗口捕获，终端聚焦时；输入框聚焦不触发 |
| `Alt+T` | 切换时间戳显示 | 硬编（仅 `Alt`，不响应 `Ctrl/Shift/Meta+Alt+T`） | `App.vue` 窗口捕获，终端聚焦时；输入框聚焦不触发 |
| `Alt+Shift+S/F/Q/D/C/H/M/E/I` | 切换对应 Dock 面板（会话 / 文件 / 搜索 / SSH 密钥 / 快速命令 / 命令历史 / 资源监控 / 文件穿梭 / 反馈） | 硬编固定映射 `PANEL_SHORTCUTS` | `panelStore.ts` 定义，`App.vue` 捕获阶段匹配 |
| `Alt+K` / `Alt+J` | 命令中心 / 历史候选中上移 / 下移 | 硬编（vim 风格） | `CommandCenter.vue`、`TerminalCanvas.vue` 候选列表内 |
| `Alt+L` | 命令中心执行选中项 / 终端采用当前候选（补到输入行不执行） | 硬编 | `CommandCenter.vue`、`TerminalCanvas.vue`；与原「切换行号」无关，行号改由设置页 / 终端右键菜单开关 |
| `Alt+H` | 关闭命令中心 / 关闭终端候选提示（保留已输入内容） | 硬编 | `CommandCenter.vue`、`TerminalCanvas.vue` |
| `Alt+Enter` | 采用并立即执行幽灵提示条目 | 硬编 | `TerminalCanvas.vue` 提示出现时 |
| `Alt+1`…`Alt+9` | 直接采用并立即执行对应编号候选 | 硬编（按物理键位 `Digit1-9`，只对实际存在的候选拦截） | `TerminalCanvas.vue` 候选列表内 |

说明：
- `Alt+F` 是应用级搜索快捷键，会覆盖 Bash/Zsh 中「右移一个单词」的 shell 键位；需要该编辑键时可在设置里把 `search` 改成不含 `Alt+F` 的组合。
- `Alt+T` 全局语义抢了 Bash 的「交换两个单词」，属已知冲突（见文末）。
- `Alt+F1` 只在终端/窗口聚焦时切换布局，不影响 shell 行编辑；按物理键位 `F1` 判定，中文输入法下也能命中。裸 `F1`（如 CMD 的逐字符回放上条）仍照常发给 shell。
- `Alt+C/V/H` 菜单访问键已取消；标题栏统一菜单已整体移除，点击左上角 logo 改为打开「关于」弹窗。

---

## 二、`Ctrl+…`（应用级）

| 键位 | 功能 | 类型 | 来源 / 作用域 |
|------|------|------|---------------|
| `Alt+,` | 打开设置 | 可配置 `openSettings` | `App.vue` 窗口捕获（解析已特判 `Alt+Comma` 写法；`Ctrl+,` 在 Windows 上常被输入法抢占，故默认改为 `Alt+,`） |
| `Ctrl+L` | 清屏（清空回滚） | 可配置 `clearScreen`（与 `Ctrl+Shift+K` 并列） | `TerminalCanvas.vue` 终端内 |
| `Ctrl+Tab` | 下一个主标签（标题栏主机标签页） | 可配置 `nextMainTab` | `App.vue` 窗口捕获，按主机分组切换 |
| `Ctrl+Right` | 下一个子标签（当前主机的会话标签） | 可配置 `nextTab` | `App.vue` 窗口捕获，限当前主机 |
| `Ctrl+Left` | 上一个子标签 | 可配置 `prevTab` | 同上 |
| `Ctrl+Insert` | 复制终端选区 | 可配置 `copy` | `TerminalCanvas.vue` 终端内 |
| `Ctrl+B` | 切换主侧栏显隐 | 硬编 | `TitleBar.vue` 全局 |
| `Ctrl+=` / `Ctrl++` | 放大终端字号 | 硬编 | `TerminalCanvas.vue` 窗口捕获，全局（焦点不在终端也生效） |
| `Ctrl+-` | 缩小终端字号 | 硬编 | 同上；范围 8–40px，与 `Ctrl+滚轮` 一致 |
| `Ctrl+0` | 恢复设置里的终端字号 | 硬编 | 同上 |
| 快速命令自定义键（如种子 `Ctrl+Alt+T` = 实时进程） | 直接发送对应命令到当前会话 | 硬编（用户在快速命令面板录制，存命令自身 `shortcut`） | `quickCommandStore.ts` 全局监听，输入框聚焦不触发 |

说明：
- 配置值为空串表示**禁用**该快捷键；输入框聚焦（含命令中心输入框）时不触发全局快捷键，终端 IME 承载层例外。
- `Ctrl+左键` 是鼠标组合、不占键盘快捷键：按住 Ctrl 悬停终端输出中的 URL 或本机绝对路径（`/...`、`~/...`、`C:\...`）显示主题色下划线与手型光标，`Ctrl+左键` 打开（URL 用系统默认浏览器；文件 / 目录用系统默认方式，`~` 展开到默认 shell 目录；不存在时仅控制台记录）。alt-screen 与鼠标上报模式不拦截，普通选区 / 右键 / 滚轮 / 复制语义不变。
- `Alt+左键拖拽` 是鼠标组合、不占键盘快捷键：在终端画布上拖出矩形列（块）选区，跨行按固定显示列区间 `[c0,c1)` 高亮；复制时逐行取该列段按换行拼接（短行输出空串并保留行分隔，不裁行尾空白以维持列对齐），复用「选择即复制」、复制快捷键与右键菜单「复制」。普通拖拽 / 双击 / 三击 / 全选 / Esc 均回到流式选区语义；TUI 鼠标上报态与滚动条命中带优先。
- `Ctrl+L` 与 `Ctrl+W` 被应用占用，Bash 提示里这两条会动态注明/过滤。
- 标签切换分两级：**主标签**＝标题栏按主机分组的标签页（`Ctrl+Tab` / `Ctrl+Shift+Tab`，切回该主机最近激活的会话）；**子标签**＝当前主机内的会话标签（`Ctrl+Right` / `Ctrl+Left`，分屏时同主机跨 pane 的标签也计入，只在当前主机内循环）。

---

## 三、`Ctrl+Shift+…`（应用级）

| 键位 | 功能 | 类型 | 来源 / 作用域 |
|------|------|------|---------------|
| `Ctrl+Shift+P` | 呼出命令中心（面板已开时再按一次关闭） | 可配置 `commandPalette` | `CommandCenter.vue` 窗口捕获，全局 |
| `Ctrl+Shift+F` | 搜索终端内容 | 可配置 `search`（与 `Alt+F` 并列） | `App.vue` 窗口捕获，终端聚焦时 |
| `Ctrl+Shift+T` | 新建终端 | 可配置 `newTerminal`（与 `Alt+N` 并列） | `App.vue` 窗口捕获，终端聚焦时 |
| `Ctrl+Shift+C` | 复制终端选区 | 可配置 `copy` | `TerminalCanvas.vue` 终端内（`Ctrl+C` 在终端是 SIGINT，故默认带 Shift） |
| `Ctrl+Shift+V` | 粘贴到终端 | 可配置 `paste` | `TerminalCanvas.vue` 终端内 |
| `Ctrl+Shift+K` | 清屏（清空回滚） | 可配置 `clearScreen`（与 `Ctrl+L` 并列） | `TerminalCanvas.vue` 终端内 |
| `Ctrl+Shift+A` | 全选终端内容 | 可配置 `selectAll` | `TerminalCanvas.vue` 终端内 |
| `Ctrl+Shift+Tab` | 上一个主标签（标题栏主机标签页） | 可配置 `prevMainTab` | `App.vue` 窗口捕获，按主机分组切换 |
| `Ctrl+Shift+B` | 切换活动栏显隐 | 硬编 | `TitleBar.vue` 全局 |

> 命令中心内再按 `Ctrl+Shift+P` 可关闭面板；其输入框聚焦时其它全局快捷键让位，仅此组合与面板内导航键生效。

---

## 四、其它组合（`Shift+…` / `Ctrl+Alt+…` 等）

| 键位 | 功能 | 类型 | 来源 / 作用域 |
|------|------|------|---------------|
| `Shift+Insert` | 粘贴到终端 | 可配置 `paste` | `TerminalCanvas.vue` 终端内 |
| `Ctrl+Alt+B` | 切换辅助侧栏显隐 | 硬编 | `TitleBar.vue` 全局 |
| `Ctrl+Alt+快速命令键`（种子 `Ctrl+Alt+T`） | 快速命令直触发 | 硬编（用户录制） | `quickCommandStore.ts` 全局 |

---

## 五、面板 / 终端内导航键（无修饰键或方向键）

### 命令中心（标题栏搜索，`Ctrl+Shift+P` 或点击搜索框）

来源：`frontend/src/components/CommandCenter.vue`。

| 键 | 作用 |
|----|------|
| `↑` / `Alt+K` | 上移选中 |
| `↓` / `Alt+J` | 下移选中 |
| `Enter` / `Alt+L` | 执行选中项 |
| `Esc` / `Alt+H` | 关闭面板 |
| `Ctrl+Shift+P` | 面板已开时再按一次关闭 |

### 终端内命令历史 / 场景感知补全提示（`suggestMode` 三选一）

来源：`frontend/src/components/TerminalCanvas.vue`（终端 IME 承载层，只在提示出现时生效；命令中心输入框聚焦时不触发）。设置页「终端 → 命令提示方式」对应 `config.yaml` 的 `suggestMode`：`ghost`（默认，行内幽灵文字 + 下拉候选同时展示，fish 风格）、`list`（仅候选列表）、`off`（关闭命令历史 / 目录 / 参数提示）。输入至少 2 个字符时出现：幽灵模式绘制当前最匹配的一条并同时列出候选菜单（cd 类命令敲下空格后只显示当前目录/当前输入路径下最匹配的子目录，不回退历史；只敲 `cd` 时不显示幽灵）；列表模式仅列出候选（最多 5 条）并高亮当前选中项。本地与 SSH 远程的 cd / 路径参数补全由 Rust 补全引擎异步返回（150ms 防抖，远程先缓存秒回再事件刷新），目录/文件以图标与颜色区分，带加载态与空结果态；隐藏条目按末段是否以 `.` 开头判定（`cd .co`、`cd ~/config/.` 提示，空参不列）。关闭模式不拦截下表中的命令提示按键；密码候选与 cd 并列目录选择不受 `suggestMode` 影响。

| 键 | 作用 |
|----|------|
| `↑` / `Alt+K` | 上移选中（幽灵模式与列表模式均可用，幽灵模式更新行内幽灵文字） |
| `↓` / `Alt+J` | 下移选中（幽灵模式与列表模式均可用，幽灵模式更新行内幽灵文字） |
| `Tab` | **候选可见时接管**：多候选先补全公共前缀，单候选或公共前缀已补全则采用选中项；无候选时仍透传给 shell 原生补全 |
| `→` / `Alt+L` | 采用当前提示条目（幽灵模式取幽灵项，列表模式取高亮项；补到输入行，**不**执行） |
| `Enter` | 直接提交已输入内容（**不**执行提示） |
| `Alt+Enter` | 采用并立即执行当前提示条目（幽灵模式取幽灵项，列表模式取高亮项） |
| `Alt+1`…`Alt+9` | 仅列表模式：直接采用并立即执行对应编号的列表候选 |
| `Esc` / `Alt+H` | 关闭提示（保留已输入内容） |
| `Del` | 仅列表模式：从命令历史中删除选中的列表项 |
| `Shift+PgUp` / `Shift+PgDn` | 本地翻页滚动回滚（不发给 shell） |

> `Alt+H/J/K/L` 与「左 / 下 / 上 / 右」方向键（vim 风格）等效，提示收起后这些键交还终端。与命令面板不同，这里的 `Enter` 不执行提示、只提交当前输入；要执行可先 `→`/`Alt+L` 采用再回车，或用 `Alt+Enter`（`Alt+数字` 仅列表模式）一步执行。列表右侧显示 `Alt+N` 编号徽标；幽灵模式下候选菜单与行内幽灵文字同时存在（取同一选中项），列表模式不绘制行内幽灵文字。`Tab` 仅在候选或幽灵提示可见时接管补全，无提示时保持 shell 原生 Tab 补全语义。

---

## 六、Shell 快捷键（仅提示，应用不拦截、不可配置）

来源：`frontend/src/statusTips.ts`。MyTermBuddy 只在标题栏命令中心轮换提示里，按**当前会话 shell** 展示这些键（Bash 会话只看 Bash 提示，PowerShell 会话只看 PowerShell 提示……）。显示时会**动态剔除与 MyTermBuddy 应用快捷键冲突**的组合（例如 `Ctrl+W` 因被关标签占用，Bash 提示会注明）。

### Bash / Readline（34 条，provider=`Bash`）

**光标移动**：`Ctrl+A` 行首 · `Ctrl+E` 行尾 · `Ctrl+B`/`Ctrl+F` 左右移一字符 · `Alt+B`/`Alt+F` 左右移一单词 · `Ctrl+X Ctrl+X` 行首↔光标跳转
**删除/剪切/粘贴**：`Ctrl+U` 删到行首（Zsh 则是删整行）· `Ctrl+K` 删到行尾 · `Ctrl+W` 删前一词（MyTermBuddy 默认用它关标签）· `Alt+D` 删后一词 · `Ctrl+Y` 粘贴最近删除(yank) · `Ctrl+_`/`Ctrl+X Ctrl+U` 撤销 · `Ctrl+T` 交换前两个字符 · `Alt+T` 交换前两个单词
**历史搜索/复用**：`Ctrl+R` 反向增量搜历史 · `Ctrl+S` 正向搜（需先 `stty -ixon`）· `Ctrl+G` 退出搜索 · `Ctrl+P`/`Ctrl+N` 上/下条历史 · `Alt+.`/`Esc .` 插入上条最后参数 · `Ctrl+O` 执行并调下一条
**历史扩展（输入即展开）**：`!!` 上条完整命令 · `!$` 上条末参数 · `!*` 上条全部参数 · `!git` 最近 git 开头命令 · `!git:p` 只打印 · `^old^new` 替换执行
**进程/终端**：`Ctrl+C` 中断(SIGINT) · `Ctrl+Z` 挂起 · `Ctrl+D` 删字符/空行 EOF · `Ctrl+L` 清屏（MyTermBuddy 默认用它清屏并清回滚）· `Ctrl+S`/`Ctrl+Q` 暂停/恢复输出(XON/XOFF)
**补全/杂项**：`Tab` 补全·双击列出候选 · `Alt+?` 列出补全候选 · `Ctrl+V` 原样输入下一特殊键 · `Ctrl+X Ctrl+E` 用 `$EDITOR` 编辑命令

### Zsh（4 条，provider=`Zsh`，仅 zsh 会话展示）
`Ctrl+U` 删整行（bash 只删到行首）· `Alt+Q` 暂存当前行 · `Ctrl+X Ctrl+E` 用编辑器写命令 · `Esc` 进入 vi 命令模式（需 `bindkey -v`）

### PowerShell（6 条，provider=`PowerShell`，仅 PowerShell 会话展示）
`Tab`/`Ctrl+Space` 补全菜单 · `F2` 复制上条到光标 · `F3` 重跑上一条 · `F7` 历史列表 · `F8` 历史循环补全 · `Alt+F7` 清空历史

### CMD / DOSKEY（7 条，provider=`CMD`，仅 CMD 会话展示）
`F7` 历史弹窗 · `F8` 前缀历史补全 · `F3` 重跑上一条 · `F2` 复制到指定字符 · `F1` 逐字符回放上条 · `Esc` 清空当前行 · `Alt+F7` 清空历史

---

## 七、已知冲突与可调点（规划参考）

1. **`Alt+T` 全局语义抢了 Bash 的 `Alt+T`**：终端聚焦时按 `Alt+T`，全局 `onGlobalShortcut` 在捕获阶段拦截切换时间戳；Bash 提示里的「交换两个单词」在 MyTermBuddy 终端内实际送不到 shell。要么接受覆盖，要么把 `Alt+T` 改成别的修饰键，要么把时间戳快捷键改成可配置。
2. ~~**`Alt+L` 双语义**~~：已修复——`Alt+L` 不再全局切换行号，统一为终端「采用候选」/命令中心「执行选中项」的选择键。
3. **`Ctrl+L` 与 `Ctrl+W` 被应用占用**：Bash 提示里这两条会动态注明/过滤，不会误导用户去用送不到的键。
4. **`openSettings` 默认值已从 `Ctrl+,` 改为 `Alt+,`**：`Ctrl+,` 在 Windows 上常被输入法（中英标点切换等）抢占，按不出来；`Alt+,` 在本应用与系统层均无冲突。旧配置里仍等于旧默认 `Ctrl+,` 的会在加载时自动迁移，用户自定义过的组合保持原样。解析注意：逗号同时是多组合分隔符与按键本身，解析层已特判（`splitCombos` 把组合内 `+` 后的逗号改写为 `+Comma`）；改值时建议用 `Alt+,`，不要写成 `Alt+Comma`。
5. **硬编项建议纳入可配置**：`Alt+T`（时间戳）、`Ctrl+B`/`Ctrl+Shift+B`/`Ctrl+Alt+B`（布局）、`Alt+Shift+…`（Dock 面板）均硬编码。若要让用户改键，需加入 `ShortcutConfig` 并改用 `comboMatches` 匹配。
6. **快速命令快捷键与全局键的冲突**：快速命令在全局阶段按录制键直接触发（如种子 `Ctrl+Alt+T`），录制时避开上表已占用组合；TODO(Phase 9) 收编进统一快捷键管理。
7. **远端 SSH 的 shell 识别**：远端会话前端拿不到真实 shell，统一按 `Bash` 展示提示；精准化需后端在 `session-list` 回传 shell 字段（`normalizeShell` 已支持 `pwsh/powershell/cmd/zsh/fish`）。
8. **自定义快捷键占用 shell 保留控制键**：设置页 / 启动冲突气泡会把 `Ctrl+C`、`Ctrl+D`、`Ctrl+Z`、`Ctrl+R` 等终端保留控制键与可配置快捷键的冲突标红提示（如把 `copy` 改成 `Ctrl+C` 时 `0x03` 永不写入 PTY）；默认配置不触发该提示，改动默认透传优先级不变。

---

## 附：相关源码位置

- 配置默认值与合并：`frontend/src/stores/configStore.ts`（`DEFAULT_CONFIG.shortcuts`、`mergeShortcuts`）
- 组合键解析/匹配：`frontend/src/shortcuts.ts`（`normalizeCombo`、`comboMatches`、`splitCombos`、`isTypingTarget`）
- 全局监听：`frontend/src/App.vue`（`onGlobalShortcut`：closeTab/nextTab/prevTab/openSettings/search/newTerminal、Dock 面板 `PANEL_SHORTCUTS`、硬编 `Alt+T`）
- 终端内绑定：`frontend/src/components/TerminalCanvas.vue`（copy/paste/clearScreen/selectAll、候选列表导航、缩放）
- 布局快捷键：`frontend/src/components/TitleBar.vue`（`Ctrl+B`/`Ctrl+Shift+B`/`Ctrl+Alt+B`）
- Dock 面板映射：`frontend/src/stores/panelStore.ts`（`PANEL_SHORTCUTS`）
- 命令中心：`frontend/src/components/CommandCenter.vue`（`Ctrl+Shift+P` 与标题栏搜索框点击共用）
- 快速命令直触发：`frontend/src/stores/quickCommandStore.ts`（`normalizeShortcutEvent`、`bindShortcutTrigger`）
- Shell 提示数据：`frontend/src/statusTips.ts`（`BASH_SEEDS`/`ZSH_TIPS`/`POWERSHELL_TIPS`/`CMD_TIPS`）
