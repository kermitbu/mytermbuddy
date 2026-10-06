# 计划：设置改为主区独立页面（VSCode 风格）

## Context（背景）

当前 8 个面板（含「设置」）都走侧栏独占模式，设置页在右侧栏里只有一行占位文字，空间窄、放不下每个设置项的说明。用户希望像 VSCode 一样：点设置图标在**主区**打开一个独立页面（全宽），能完整展示设置项及其说明。

Phase 1 主区还是占位（Phase 2 才做真正的 Pane + Tab Bar），所以本方案做一个轻量的「主区页面」状态：设置页以整页形式替换主区占位内容，不引入 Tab Bar，避免与 Phase 2 的正式标签系统冲突。

## 改动方案

### 1. `frontend/src/stores/panelStore.ts` —— 增加「主区页面」类型面板

- `Panel` 接口新增字段 `openIn: "sidebar" | "page"`；`INITIAL_PANELS` 中仅 `settings` 为 `"page"`，其余 `"sidebar"`。
- 新增 state：`mainPage = ref<"settings" | null>(null)`（当前打开的主区页面，Phase 2 会被正式 Tab 系统替代）。
- `selectPanel(id)` 开头分支：`openIn === "page"` 时切换 `mainPage`（null ↔ 'settings'），并同步 `target.active`（驱动 Activity Bar 图标高亮），**不触碰侧栏显隐**，提前 return。
- `activeLeftPanel` / `activeRightPanel` 过滤条件追加 `p.openIn !== "page"`，防止 settings.active=true 时被侧栏渲染。
- `dockPanel(id, ...)` 开头：`openIn === "page"` 直接 return（设置不可拖拽 dock）。
- 导出 `mainPage`。

### 2. 新建 `frontend/src/components/SettingsPage.vue` —— 设置页面

- 顶部标题行：标题「设置」+ 右侧关闭按钮（×，F5/Ctrl+Tab 类快捷键体系之外，Esc 也可关闭）。
- VSCode 风格设置列表，按分组展示，每项包含：名称 + 控件 + **一行灰色说明文字**。Phase 1 占位分组：
  - 外观：主题（下拉）、界面字号（数字输入）
  - 终端：光标样式（下拉：块状/竖线/下划线）、回滚行数（数字输入）
  - 连接：连接超时秒数（数字输入）、保活间隔（数字输入）
- 值存组件内 `reactive`（纯 UI 占位；Phase 7 接真实配置持久化）。
- 样式沿用现有 Catppuccin 配色变量（#1e1e2e/#313244/#45475a/#cdd6f4/#a6adc8/#89b4fa），复用 SessionPanel 弹窗的控件风格。

### 3. `frontend/src/components/MainArea.vue` —— 挂载设置页

- 模板最外层分支：`mainPage === 'settings'` 时渲染 `<SettingsPage />`（占满主区），否则维持现有会话占位内容。
- `panel-content` 不变，SidePanel 无需改动。

### 4. 无需改动但已确认的文件

- `ActivityBar.vue`：点击已走 `store.selectPanel`，分支在 store 内处理；图标高亮由 `panel.active` 驱动，自动生效。
- 拖拽设置图标：`dockPanel` 早退，无 dock 效果（ghost 拖拽预览仍会出现，结束后自动清除，可接受）。

## 验证

1. `npm run build`（vue-tsc + vite build）通过。
2. 手动验证（dev 环境刷新即可，无需重启 Tauri）：
   - 点活动栏设置图标 → 主区显示设置页（全宽、带分组与说明），图标高亮；再点一次或点 × / Esc → 关闭回到会话占位。
   - 右侧栏其余面板（资源监控等）开合行为不变；设置图标不可拖拽换边。
   - 左侧栏会话管理不受影响。
