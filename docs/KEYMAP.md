# MyTerm 快捷键清单

> 用途：盘点当前所有快捷键，便于规划后续调整。
> 三类区分很重要：
> - **可配置**：在「设置 → 快捷键」里改，存于 `configStore.shortcuts`（键名为 `ShortcutConfig`）。
> - **硬编**：写死在源码里，设置页改不了，要改需动代码。
> - **仅提示（Shell）**：不是 MyTerm 的键，是 Bash/Zsh/PowerShell/CMD 自己的键；MyTerm 只在标题栏命令中心轮换提示里展示，应用不拦截、不可配置。

---

## 一、应用级全局快捷键（可配置）

配置键名与默认值（来源 `frontend/src/stores/configStore.ts` 的 `DEFAULT_CONFIG.shortcuts`）：

| 功能 | 配置键名 | 默认键位（多组合用 `,` 分隔，任一命中即触发） | 绑定位置 | 触发作用域 |
|------|----------|----------------------------------------------|----------|------------|
| 打开设置 | `openSettings` | `Ctrl+,` | `App.vue` 窗口捕获 | 终端聚焦时 |
| 搜索终端内容 | `search` | `Ctrl+Shift+F`, `Alt+F` | `App.vue` 窗口捕获 | 终端聚焦时 |
| 呼出命令中心 | `commandPalette` | `Ctrl+Shift+P` | `CommandCenter.vue` 窗口捕获 | 全局（菜单内再按一次关闭；标题栏搜索框点击亦可展开） |
| 新建终端 | `newTerminal` | `Ctrl+Shift+T`, `Alt+N` | `App.vue` 窗口捕获 | 终端聚焦时 |
| 关闭当前标签 | `closeTab` | `Ctrl+W`, `Alt+Q` | `App.vue` 窗口捕获 | 终端聚焦时 |
| 下一个标签 | `nextTab` | `Ctrl+Tab`, `Ctrl+PgDn` | `App.vue` 窗口捕获 | 终端聚焦时 |
| 上一个标签 | `prevTab` | `Ctrl+Shift+Tab`, `Ctrl+PgUp` | `App.vue` 窗口捕获 | 终端聚焦时 |

> 标签切换为**全局跨分屏**：把所有 pane 的 tab 按视觉顺序（左→右、上→下）串成一条序列，到当前 pane 末尾会进入下一个 pane 的标签，全局末尾/开头循环相连（分屏下按 `Ctrl+Tab` 可依次走到所有 pane 的 tab）。
| 复制终端选区 | `copy` | `Ctrl+Shift+C`, `Ctrl+Insert`, `Alt+C` | `TerminalCanvas.vue` 终端内 | 终端聚焦时 |
| 粘贴到终端 | `paste` | `Ctrl+Shift+V`, `Shift+Insert`, `Alt+V` | `TerminalCanvas.vue` 终端内 | 终端聚焦时 |
| 清屏（清空回滚） | `clearScreen` | `Ctrl+Shift+K`, `Ctrl+L` | `TerminalCanvas.vue` 终端内 | 终端聚焦时 |
| 全选终端内容 | `selectAll` | `Ctrl+Shift+A` | `TerminalCanvas.vue` 终端内 | 终端聚焦时 |
| 缩放终端字号 | —（硬编，不可配置） | `Ctrl+=`/`Ctrl++`（放大）· `Ctrl+-`（缩小）· `Ctrl+0`（恢复设置值） | `TerminalCanvas.vue` 窗口捕获 | 全局（焦点不在终端也生效，与 Ctrl+滚轮一致） |

说明：
- 配置值为空串表示**禁用**该快捷键。
- 复制/粘贴/清屏/全选的键位与上面共用同一套配置键名，但由终端组件在终端内捕获处理（不是窗口级）。
- 输入框聚焦（含命令中心输入框）时不触发全局快捷键；**终端 IME 承载层例外**，终端聚焦时快捷键照常生效。
- `Alt+F` 是应用级搜索快捷键，会覆盖 Bash/Zsh 中「右移一个单词」的 shell 键位；需要该编辑键时可在设置里把 `search` 改成不含 `Alt+F` 的组合。

---

## 二、应用级硬编全局快捷键（不可在设置里改）

来源：`frontend/src/App.vue` 的 `onGlobalShortcut`。

| 功能 | 键位 | 修饰限制 | 备注 |
|------|------|----------|------|
| 切换时间戳显示 | `Alt+T` | 仅 `Alt`（不响应 `Ctrl/Shift/Meta+Alt+T`） | 终端聚焦时生效；输入框聚焦时不触发 |

> 此快捷键目前**不在** `ShortcutConfig` 里，设置页看不到、改不了。若要纳入可配置体系，需把它加入 `ShortcutConfig` 接口与默认值（见文末「可调点」）。

---

## 三、命令中心（标题栏搜索）内快捷键

来源：`frontend/src/components/CommandCenter.vue`。

| 键 | 作用 |
|----|------|
| `↑` / `↓` | 移动选中项 |
| `Enter` | 执行选中项 |
| `Esc` | 关闭命令中心 |

---

## 四、命令中心（Ctrl+Shift+P / 搜索框点击）内快捷键

来源：`frontend/src/components/CommandCenter.vue`。

| 键 | 作用 |
|----|------|
| `↑` / `Alt+K` | 上移选中 |
| `↓` / `Alt+J` | 下移选中 |
| `Enter` / `Alt+L` | 执行选中项 |
| `Esc` / `Alt+H` | 关闭面板 |
| `Ctrl+Shift+P` | 面板已开时再按一次关闭 |

> **`Alt+L` 已统一为「提示选择」**：命令中心内 `Alt+L` = 执行选中项；终端历史提示内 `Alt+L` = 采用当前候选（与 `→`/`Tab` 等效，补到输入行不执行）。原全局 `Alt+L`（切换行号）已撤销，不再抢占该键——行号仍可在标题栏菜单或设置页开关。

---

## 五、终端内命令历史候选列表（弹出补全）内快捷键

来源：`frontend/src/components/TerminalCanvas.vue`（终端 IME 承载层，只在候选列表弹出时生效；命令中心输入框聚焦时不触发）。

| 键 | 作用 |
|----|------|
| `↑` / `Alt+K` | 上移选中 |
| `↓` / `Alt+J` | 下移选中 |
| `→` / `Tab` / `Alt+L` | 采用当前候选（补到输入行，**不**执行） |
| `Enter` | 直接提交已输入内容（**不**执行候选） |
| `Alt+Enter` | 采用并立即执行选中候选 |
| `Alt+1`…`Alt+8` | 直接采用并立即执行对应编号候选 |
| `Esc` / `Alt+H` | 关闭候选列表 |
| `Del` | 从命令历史中删除这一条 |

> 说明：`Alt+H/J/K/L` 与「左 / 下 / 上 / 右」方向键（vim 风格）等效，列表收起后这些键交还终端。与命令面板不同，本列表的 `Enter` 不执行候选、只提交当前输入；要执行可先 `→`/`Tab`/`Alt+L` 采用再回车，或用 `Alt+Enter` / `Alt+1`…`Alt+8` 一步执行。候选按出现顺序排列，每条右侧显示 `Alt+N` 编号徽标（最多 8 条），编号与按键一一对应。可在「设置 → 终端 → 命令历史提示方式」选择「无提示」以完全禁用本功能。

---

## 六、Shell 快捷键（仅提示，应用不拦截、不可配置）

来源：`frontend/src/statusTips.ts`。MyTerm 只在标题栏命令中心轮换提示里，按**当前会话 shell** 展示这些键（Bash 会话只看 Bash 提示，PowerShell 会话只看 PowerShell 提示……）。显示时会**动态剔除与 MyTerm 应用快捷键冲突**的组合（例如 `Ctrl+W` 因被关标签占用，Bash 提示会注明）。

### Bash / Readline（34 条，provider=`Bash`）

**光标移动**：`Ctrl+A` 行首 · `Ctrl+E` 行尾 · `Ctrl+B`/`Ctrl+F` 左右移一字符 · `Alt+B`/`Alt+F` 左右移一单词 · `Ctrl+X Ctrl+X` 行首↔光标跳转
**删除/剪切/粘贴**：`Ctrl+U` 删到行首（Zsh 则是删整行）· `Ctrl+K` 删到行尾 · `Ctrl+W` 删前一词（MyTerm 默认用它关标签）· `Alt+D` 删后一词 · `Ctrl+Y` 粘贴最近删除(yank) · `Ctrl+_`/`Ctrl+X Ctrl+U` 撤销 · `Ctrl+T` 交换前两个字符 · `Alt+T` 交换前两个单词
**历史搜索/复用**：`Ctrl+R` 反向增量搜历史 · `Ctrl+S` 正向搜（需先 `stty -ixon`）· `Ctrl+G` 退出搜索 · `Ctrl+P`/`Ctrl+N` 上/下条历史 · `Alt+.`/`Esc .` 插入上条最后参数 · `Ctrl+O` 执行并调下一条
**历史扩展（输入即展开）**：`!!` 上条完整命令 · `!$` 上条末参数 · `!*` 上条全部参数 · `!git` 最近 git 开头命令 · `!git:p` 只打印 · `^old^new` 替换执行
**进程/终端**：`Ctrl+C` 中断(SIGINT) · `Ctrl+Z` 挂起 · `Ctrl+D` 删字符/空行 EOF · `Ctrl+L` 清屏（MyTerm 默认用它清屏并清回滚）· `Ctrl+S`/`Ctrl+Q` 暂停/恢复输出(XON/XOFF)
**补全/杂项**：`Tab` 补全·双击列出候选 · `Alt+?` 列出补全候选 · `Ctrl+V` 原样输入下一特殊键 · `Ctrl+X Ctrl+E` 用 `$EDITOR` 编辑命令

### Zsh（4 条，provider=`Zsh`，仅 zsh 会话展示）
`Ctrl+U` 删整行（bash 只删到行首）· `Alt+Q` 暂存当前行 · `Ctrl+X Ctrl+E` 用编辑器写命令 · `Esc` 进入 vi 命令模式（需 `bindkey -v`）

### PowerShell（6 条，provider=`PowerShell`，仅 PowerShell 会话展示）
`Tab`/`Ctrl+Space` 补全菜单 · `F2` 复制上条到光标 · `F3` 重跑上一条 · `F7` 历史列表 · `F8` 历史循环补全 · `Alt+F7` 清空历史

### CMD / DOSKEY（7 条，provider=`CMD`，仅 CMD 会话展示）
`F7` 历史弹窗 · `F8` 前缀历史补全 · `F3` 重跑上一条 · `F2` 复制到指定字符 · `F1` 逐字符回放上条 · `Esc` 清空当前行 · `Alt+F7` 清空历史

---

## 六、已知冲突与可调点（规划参考）

1. **`Alt+T` 全局语义抢了 Bash 的 `Alt+T`**：终端聚焦时按 `Alt+T`，全局 `onGlobalShortcut` 在捕获阶段拦截，切换时间戳；因此 Bash 提示里写的「`Alt+T` 交换两个单词」在 MyTerm 终端内实际送不到 shell。要么接受这个覆盖，要么把 `Alt+T` 改成别的修饰键，要么把时间戳快捷键改成可配置让用户自己避开。
2. ~~**`Alt+L` 双语义**~~：已修复——`Alt+L` 不再全局切换行号，统一为终端「采用候选」/命令中心「执行选中项」的提示选择键（见第四节注与第五节）。
3. **`Ctrl+L` 与 `Ctrl+W` 被应用占用**：MyTerm 已把 `Ctrl+L`（清屏）、`Ctrl+W`（关标签）纳入应用快捷键，Bash 提示里这两条会动态注明/过滤，不会误导用户去用送不到的键。
4. **`openSettings: "Ctrl+,"` 解析已修复**：逗号同时是「多组合分隔符」和「按键本身」，解析层已特判（`splitCombos` 把组合内 `+` 后的逗号改写为 `+Comma`）。改值时仍建议用 `Ctrl+,` 写法，不要写成 `Ctrl+Comma`（会与 `mergeShortcuts` 的逗号追加逻辑冲突）。
5. **硬编项建议纳入可配置**：`Alt+T`（切换时间戳）仍硬编码在 `App.vue`，若后续想让用户改键，把它加进 `ShortcutConfig`（`configStore.ts` 的接口 + `DEFAULT_CONFIG.shortcuts`），并在 `App.vue` 改用 `comboMatches` 匹配即可，与现有 11 项走同一套持久化。
6. **远端 SSH 的 shell 识别**：远端会话前端拿不到真实 shell，统一按 `Bash` 展示提示。若要精准，需要后端在 `session-list` 回传 shell 字段（`normalizeShell` 已支持 `pwsh/powershell/cmd/zsh/fish`）。

---

## 附：相关源码位置

- 配置默认值与合并：`frontend/src/stores/configStore.ts`（`DEFAULT_CONFIG.shortcuts`、`mergeShortcuts`）
- 组合键解析/匹配：`frontend/src/shortcuts.ts`（`normalizeCombo`、`comboMatches`、`splitCombos`、`isTypingTarget`）
- 全局监听：`frontend/src/App.vue`（`onGlobalShortcut`：closeTab/nextTab/prevTab/openSettings/search/newTerminal + 硬编 Alt+T 切换时间戳）
- 终端内绑定：`frontend/src/components/TerminalCanvas.vue`（copy/paste/clearScreen/selectAll）
- 命令中心：`frontend/src/components/CommandCenter.vue`（Ctrl+Shift+P 与标题栏搜索框点击共用，已合并原命令面板）
- 命令中心：`frontend/src/components/CommandCenter.vue`
- Shell 提示数据：`frontend/src/statusTips.ts`（`BASH_SEEDS`/`ZSH_TIPS`/`POWERSHELL_TIPS`/`CMD_TIPS`）
