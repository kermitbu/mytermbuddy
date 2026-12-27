//! config —— 应用配置（config.yaml）读写
//!
//! 职责：
//! - 启动时加载 YAML 配置，缺失/损坏则用默认值并补写一份可编辑模板；
//! - 提供 `get_config` / `set_config` / `reset_config` 三个 command，设置页据此读写；
//! - 对数值项做范围收敛（sanitize），避免手改 config.yaml 写出极端值拖垮终端。
//!
//! 路径优先级：
//! 1. 可执行程序同级 `config.yaml`（便携/绿色版，随包分发配置）；
//! 2. 用户目录 `~/.mytermbuddy/config.yaml`（默认；首次启动自动创建目录与文件）。
//!
//! 数据文件：全应用共用的 SQLite 文件名也定义在这里（与配置文件同目录），
//! 并负责把旧文件名整体改名，保证升级后所有表与数据完整保留。
//!
//! 设计取舍：
//! - YAML 字段沿用 camelCase，与前端 TS 命名一致，IPC 无需字段名转换；
//! - 所有字段带 `#[serde(default)]`，用户只写关心的字段即可，升级后新增字段自动补默认值；
//! - 保存采用「写临时文件 + rename」，避免进程中断留下半截文件。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};

/// 配置文件文件名（YAML）
const CONFIG_FILE: &str = "config.yaml";
/// 全应用共用的 SQLite 数据文件名（多张表按模块隔离，不与任何单表耦合）
pub const DB_FILE: &str = "mytermbuddy.db";
/// 旧版数据文件名（首次升级时整体改名，保留其中所有表与数据）
const LEGACY_DB_FILE: &str = "history.db";
/// 默认用户配置目录（`~/.mytermbuddy`）
const APP_DIR: &str = ".mytermbuddy";
/// 便携（绿色）模式数据目录名：可执行程序同级的 `.config`，
/// 配置文件、数据库、固定列表与加密机密统一放这里，整包可随 U 盘带走。
const PORTABLE_DIR: &str = ".config";
/// 自定义数据目录记录文件（存于 app_config_dir）：
/// 数据目录自身不能存「数据目录在哪」，否则形成循环依赖。
const DATA_DIR_FILE: &str = "data-dir.txt";
/// 当前应用版本（Cargo.toml 的 version，形如 `1.0.0`）
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
/// 旧版数据版本标记文件名（≤0.11.x 用文本文件记录版本；升级 1.0.0 时随旧数据进 backup）
const LEGACY_DATA_VERSION_FILE: &str = "data.version";
/// 旧版固定连接快照文件名（≤0.11.x 用 JSON 文件；升级 1.0.0 时随旧数据进 backup）
const LEGACY_PINNED_FILE: &str = "pinned.json";
/// 清空数据时保留的条目：备份 / 日志 / 机密文件（便携模式下可能与数据同目录）。
/// 版本标记已并入 `mytermbuddy.db` 的 PRAGMA user_version，随业务库一起备份，不再单独保留。
const DATA_RESET_KEEP: &[&str] = &["backup", "logs", "secrets", "secrets.bin", "master.key"];

/// 回滚行数默认值（与 terminal 模块的历史常量保持一致）
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

/// 外部搜索引擎默认网址模板（百度）：`{q}` 由前端替换为终端选中内容。
/// 默认非空，保证右键「用 xxx 搜索」在用户未做任何配置时即可用。
pub const DEFAULT_EXTERNAL_SEARCH_URL: &str = "https://www.baidu.com/s?wd={q}";

/// 旧版子标签快捷键默认值（拆分主/子标签前 Ctrl+Tab 走的是这一组；
/// 随后一度改成 Ctrl+PgDn / Ctrl+PgUp，因 WebView 里不生效再改为 Ctrl+Right / Ctrl+Left）：
/// 加载配置时整串命中即迁移为新默认值，见 `AppConfig::sanitize`。
const LEGACY_NEXT_TABS: [&str; 2] = ["Ctrl+Tab,Ctrl+PgDn", "Ctrl+PgDn"];
const LEGACY_PREV_TABS: [&str; 2] = ["Ctrl+Shift+Tab,Ctrl+PgUp", "Ctrl+PgUp"];

/// 旧版「打开设置」默认值。`Ctrl+,` 在 Windows 上常被输入法（中英标点切换等）
/// 或浏览器级快捷键抢占，实测按不出设置页，故默认改为 `Alt+,`；加载配置时
/// 整串仍等于旧默认值才迁移，用户自定义过的组合保持原样（见 `AppConfig::sanitize`）。
const LEGACY_OPEN_SETTINGS: &str = "Ctrl+,";

/// 快捷键配置（值均为归一化字符串，如 `Ctrl+Shift+P`；空字符串表示禁用该快捷键）
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShortcutConfig {
    /// 打开命令面板
    pub command_palette: String,
    /// 打开搜索面板
    pub search: String,
    /// 新建本地终端 tab
    pub new_terminal: String,
    /// 复制选区（终端内 Ctrl+C 是 SIGINT，故复制默认用 Ctrl+Shift+C）
    pub copy: String,
    /// 粘贴
    pub paste: String,
    /// 清屏（清空可见区与回滚历史后向 shell 发送 Ctrl+L 重绘提示符）
    pub clear_screen: String,
    /// 关闭当前标签
    pub close_tab: String,
    /// 下一个主标签（标题栏主机标签页）
    pub next_main_tab: String,
    /// 上一个主标签（标题栏主机标签页）
    pub prev_main_tab: String,
    /// 下一个子标签（当前主机内的会话标签）
    pub next_tab: String,
    /// 上一个子标签（当前主机内的会话标签）
    pub prev_tab: String,
    /// 全选当前终端可见区域
    pub select_all: String,
    /// 打开设置（默认 Alt+,；Ctrl+, 在 Windows 上常被输入法抢占）
    pub open_settings: String,
    /// 唤起 AI 模式输入栏
    pub ai_mode: String,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            command_palette: "Ctrl+Shift+P".into(),
            search: "Ctrl+Shift+F,Alt+F".into(),
            new_terminal: "Ctrl+Shift+T,Alt+N".into(),
            copy: "Ctrl+Shift+C,Ctrl+Insert,Alt+C".into(),
            paste: "Ctrl+Shift+V,Shift+Insert,Alt+V".into(),
            clear_screen: "Ctrl+Shift+K,Ctrl+L".into(),
            close_tab: "Ctrl+W,Alt+Q".into(),
            next_main_tab: "Ctrl+Tab".into(),
            prev_main_tab: "Ctrl+Shift+Tab".into(),
            next_tab: "Ctrl+Right".into(),
            prev_tab: "Ctrl+Left".into(),
            select_all: "Ctrl+Shift+A".into(),
            open_settings: "Alt+,".into(),
            ai_mode: "Alt+I".into(),
        }
    }
}

/// AI 助手配置（OpenAI 兼容协议）。
///
/// API Key 属于敏感信息，单独存放在加密的 secrets 存储（命名空间 `ai`），
/// 不写入 config.yaml，避免配置文件被同步/备份时泄露。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiConfig {
    /// 接口根地址：填到 `/v1` 即可，调用时自动追加 `/chat/completions`；
    /// 本地服务（Ollama / LM Studio 等）也可填 `http://127.0.0.1:11434/v1`。
    pub base_url: String,
    /// 模型名（如 gpt-4o-mini、qwen2.5-coder、llama3.1 等）
    pub model: String,
    /// 采样温度，范围 0-2（越低越稳定）
    pub temperature: f32,
    /// 单次回复最大 token，0 表示不传该字段（部分本地服务要求必填）
    pub max_tokens: u32,
    /// git commit 提交信息格式模板：`{msg}` = AI 生成的信息，`{id}` = 功能号（工单号）；
    /// 留空或缺少 `{msg}` 时由前端兜底（见 `formatCommitMessage`）。
    pub commit_format: String,
    /// 功能号默认值：AI 提交气泡里预填、可改；留空时模板中的 `{id}` 连同空括号一并清理
    pub commit_issue: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            // 接口地址默认留空：由用户按所用服务商填写，设置页输入框给出示例提示
            base_url: String::new(),
            // 模型名同样默认留空：不同服务商模型名不同，设置页给示例占位
            model: String::new(),
            temperature: 0.2,
            max_tokens: 1024,
            commit_format: "{msg}".into(),
            commit_issue: String::new(),
        }
    }
}

/// 内容高亮自定义规则：对匹配片段按指定颜色着色（前端渲染层叠加，不改文本）。
///
/// 内置类别（日志级别 / 数字 / 时间戳等）在前端硬编码，这里只补充用户自定义场景，
/// 与 `password_prompt_rules` 同思路：非法正则由前端匹配侧忽略，不阻断保存。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ContentHighlightRule {
    /// 正则表达式（前端按大小写不敏感编译，在界面线程执行）
    pub pattern: String,
    /// 颜色：色板名（red / orange / yellow / green / cyan / blue / purple / pink，前端按主题
    /// 明暗取对应变体，保证深浅主题下都可读）或自定 `#rrggbb`；其它取值在 sanitize 时丢弃
    pub color: String,
}

/// 应用配置（config.yaml 的完整结构）
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    /// 主题 id（dracula / mocha / macchiato / frappe / latte / high-contrast）
    pub theme: String,
    /// 界面语言（zh-CN / en-US；当前仅影响状态栏展示文案）
    pub language: String,
    /// 界面字号（px，侧栏/标签页等 UI 文本）
    pub ui_font_size: u16,
    /// 终端字号（px）
    pub terminal_font_size: u16,
    /// 光标样式：block / bar / underline
    pub cursor_style: String,
    /// 光标是否闪烁
    pub cursor_blink: bool,
    /// 每个会话的回滚历史行数上限
    pub scrollback_lines: usize,
    /// SSH 连接超时（秒）
    pub connect_timeout_secs: u64,
    /// SSH 保活间隔（秒）。语义：0 = 不主动保活，连接是否断开由服务器的空闲策略决定；
    /// -1 = 永久保持（客户端定期发心跳，且永不主动断开）；>0 = 每隔 N 秒发一次心跳，
    /// 连续多次无响应才判定连接失效。默认 0，不在默认路径上改变连接行为。
    pub keepalive_secs: i64,
    /// 「新建终端」默认 shell id（powershell / pwsh / cmd / gitbash）
    pub default_shell: String,
    /// 终端左侧显示绝对行号
    pub show_line_numbers: bool,
    /// 终端左侧显示每行到达时间
    pub show_timestamps: bool,
    /// 复制时去掉每行行尾空白（终端习惯）
    pub copy_trim_trailing: bool,
    /// 鼠标选中终端文本后是否自动复制到剪贴板（选择即复制，默认开启）。
    /// 关闭后仅停止自动复制，右键菜单「复制」与复制快捷键仍可手动复制。
    pub copy_on_select: bool,
    /// 关闭仍在运行的会话 tab 时二次确认
    pub confirm_close_running: bool,
    /// 终端执行 cd 类命令后，文件管理面板自动切到新目录（校验目录可访问才切换）
    pub follow_terminal_cwd: bool,
    /// cd 模糊跳转：Enter 提交时把单段相对目录名按「前缀 → 子串 → 首字符相同的子序列 → 任意子序列」
    /// 逐级放宽匹配到当前目录的子目录
    pub cd_fuzzy_match: bool,
    /// 终端 Shell 增强（ble.sh）：新建 bash 会话（Windows 的 Git Bash / Linux-macOS 的 bash）时
    /// 自动 source ble.sh，提供语法高亮 / 补全增强
    pub shell_enhancement: bool,
    /// 命令提示方式：ghost（行内幽灵提示 + 下拉候选同时展示，默认）/ list（仅候选列表）/
    /// off（关闭命令提示）。关闭不影响密码候选与 cd 模糊并列目录选择；非法值回落 ghost。
    pub suggest_mode: String,
    /// 诊断日志（前后端黑匣子）：默认关闭，开启后才收集（前端 ct() 事件 + 后端
    /// 窗口缩放 / PTY 流等埋点），排查光标错位、换屏渲染等问题用
    pub enable_diagnostics: bool,
    /// 双击 tab / 连接树会话节点的行为：none（无动作）/ duplicate（复制开新 tab，默认）/ rename（进入重命名）
    pub tab_double_click_action: String,
    /// 新建会话时是否沿用当前标签的当前工作目录（默认 true），覆盖「+」/双击标签栏空白/
    /// 双击 tab/双击主机/Alt+N/命令面板等全部新建入口：
    /// true 时用源会话 live cwd（或该主机本次运行期最近目录）作为新会话起始目录，取不到则不指定（回家目录）；
    /// false 时保持原行为，沿用源 tab 创建时记录的 cwd（SSH 回退主机默认进入路径）。
    pub new_tab_inherit_cwd: bool,
    /// X11 转发用的本机 X Server（vcxsrv.exe）完整路径；空串表示启动时自动探测、
    /// 未找到则留空并由 X11 运行时提示用户安装。MyTermBuddy 不随包分发该 GPL 二进制。
    pub x11_xserver_path: String,
    /// SSH 会话处于 root 时在界面四周显示红色光晕预警（默认开启）。
    /// 关闭后不探测远端身份、不注入 shell 钩子，前端也不渲染光晕。
    pub warn_root: bool,
    /// 密码提示自定义匹配规则：每行一条正则（编译时统一大小写不敏感）。
    /// 内置规则已覆盖 sudo / su / ssh / git 与中文「密码 / 口令」提示，这里只补充特殊场景；
    /// 空列表 = 仅用内置规则。会话启动时读取，修改后对新开终端生效。
    pub password_prompt_rules: Vec<String>,
    /// 终端内容智能配色总开关（默认开启）：对日志级别 / 数字 / 时间戳 / IP / 路径等
    /// 做「只染默认前景单元格」的语义着色；已有 ANSI 颜色的输出保持原色不被覆盖。
    /// 纯前端渲染层实现，关闭后立即恢复原色。
    pub content_highlight: bool,
    /// 内容高亮自定义规则：每条「正则 + 颜色」，命中片段按颜色重涂；
    /// 优先级高于内置类别。非法正则由前端忽略，非法颜色在 sanitize 时丢弃。
    pub content_highlight_rules: Vec<ContentHighlightRule>,
    /// 「git commit 时 AI 辅助」提示是否已使用过：用过一次后不再自动弹气泡（默认 false）。
    pub git_ai_hint_seen: bool,
    /// 启动后自动检查更新：默认开启；发现新版本时弹窗提醒，关闭后仍可手动检查。
    pub auto_check_update: bool,
    /// 外部搜索引擎网址模板（含 `{q}` 占位符）：终端右键「用 xxx 搜索」用它拼查询地址，
    /// 交系统浏览器打开。是否是合法 http(s) 模板由前端判定（不合法时右键不展示该项）。
    pub external_search_url: String,
    /// AI 助手（OpenAI 兼容协议）
    pub ai: AiConfig,
    /// 快捷键配置
    pub shortcuts: ShortcutConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: "latte".into(),
            language: "zh-CN".into(),
            ui_font_size: 13,
            terminal_font_size: 14,
            cursor_style: "bar".into(),
            cursor_blink: true,
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            connect_timeout_secs: 10,
            keepalive_secs: 0,
            default_shell: "powershell".into(),
            show_line_numbers: false,
            show_timestamps: false,
            copy_trim_trailing: true,
            copy_on_select: true,
            confirm_close_running: true,
            follow_terminal_cwd: true,
            cd_fuzzy_match: false,
            shell_enhancement: false,
            suggest_mode: "ghost".into(),
            enable_diagnostics: false,
            tab_double_click_action: "duplicate".into(),
            new_tab_inherit_cwd: true,
            x11_xserver_path: String::new(),
            warn_root: true,
            password_prompt_rules: Vec::new(),
            content_highlight: true,
            content_highlight_rules: Vec::new(),
            git_ai_hint_seen: false,
            auto_check_update: true,
            external_search_url: DEFAULT_EXTERNAL_SEARCH_URL.into(),
            ai: AiConfig::default(),
            shortcuts: ShortcutConfig::default(),
        }
    }
}

impl AppConfig {
    /// 收敛数值范围，保证手改 config.yaml 也不会产生不可用配置
    pub fn sanitize(&mut self) {
        self.ui_font_size = self.ui_font_size.clamp(10, 24);
        self.terminal_font_size = self.terminal_font_size.clamp(8, 40);
        // 回滚 1000 ~ 100000 行：低于 1000 几乎不可用，高于 100000 单会话内存过大
        self.scrollback_lines = self.scrollback_lines.clamp(1_000, 100_000);
        self.connect_timeout_secs = self.connect_timeout_secs.clamp(1, 300);
        // 保活：-1 = 永久保持，0 = 不主动保活，正数按秒；上限 3600 秒（60 分钟）
        self.keepalive_secs = self.keepalive_secs.clamp(-1, 3600);
        if !matches!(self.cursor_style.as_str(), "block" | "bar" | "underline") {
            self.cursor_style = "bar".into();
        }
        // 命令提示方式：未知值回落到 ghost（默认只显示行内幽灵提示）
        if !matches!(self.suggest_mode.as_str(), "ghost" | "list" | "off") {
            self.suggest_mode = "ghost".into();
        }
        // 双击行为：未知值回落到 duplicate（安全默认）
        if !matches!(
            self.tab_double_click_action.as_str(),
            "none" | "duplicate" | "rename"
        ) {
            self.tab_double_click_action = "duplicate".into();
        }
        // X Server 路径护栏：超过 1024 字符视为手改误填，清空回落到自动探测
        if self.x11_xserver_path.trim().len() > 1024 {
            self.x11_xserver_path.clear();
        }
        // 外部搜索引擎模板：去首尾空白；空串或超长（手改误填）回落默认百度模板，
        // 保证右键「用 xxx 搜索」始终有可用地址。是否 http(s) / 是否含 `{q}` 由前端判定
        // 并就地提示，后端不改写，避免用户编辑到一半的值被强制覆盖。
        self.external_search_url = self.external_search_url.trim().to_string();
        if self.external_search_url.is_empty() || self.external_search_url.chars().count() > 1024 {
            self.external_search_url = DEFAULT_EXTERNAL_SEARCH_URL.into();
        }
        // 密码提示自定义规则：去首尾空白、丢弃空行；条数与单条长度设上限，
        // 避免手改 config.yaml 塞入超长正则拖慢 16ms tick 内的匹配。
        self.password_prompt_rules = std::mem::take(&mut self.password_prompt_rules)
            .into_iter()
            .map(|rule| rule.trim().to_string())
            .filter(|rule| !rule.is_empty() && rule.chars().count() <= 256)
            .take(32)
            .collect();
        // 内容高亮自定义规则：正则去空白、颜色收敛为小写且须为色板名或 #rrggbb；
        // 条数与单条长度上限与密码提示规则一致，避免超长正则拖慢前端逐行匹配
        self.content_highlight_rules = std::mem::take(&mut self.content_highlight_rules)
            .into_iter()
            .filter_map(|mut rule| {
                rule.pattern = rule.pattern.trim().to_string();
                rule.color = rule.color.trim().to_lowercase();
                if rule.pattern.is_empty()
                    || rule.pattern.chars().count() > 256
                    || !is_valid_rule_color(&rule.color)
                {
                    return None;
                }
                Some(rule)
            })
            .take(32)
            .collect();
        // AI 配置：去空白；地址留空表示未配置（提交时提示用户先填写），超长视为误填清空
        self.ai.base_url = self.ai.base_url.trim().to_string();
        self.ai.model = self.ai.model.trim().to_string();
        let ai_default = AiConfig::default();
        if self.ai.base_url.chars().count() > 1024 {
            self.ai.base_url.clear();
        }
        if self.ai.model.chars().count() > 128 {
            self.ai.model.clear();
        }
        if !self.ai.temperature.is_finite() {
            self.ai.temperature = ai_default.temperature;
        }
        self.ai.temperature = self.ai.temperature.clamp(0.0, 2.0);
        self.ai.max_tokens = self.ai.max_tokens.min(32_768);
        // 提交信息格式 / 功能号：去掉首尾空白；格式留空时回落到默认 `{msg}`（等于不改写 AI 信息）
        self.ai.commit_format = self.ai.commit_format.trim().to_string();
        if self.ai.commit_format.is_empty() {
            self.ai.commit_format = AiConfig::default().commit_format;
        }
        self.ai.commit_issue = self.ai.commit_issue.trim().to_string();
        // 快捷键语义迁移：旧版 nextTab/prevTab 指「pane 内的终端标签」，默认
        // Ctrl+Tab / Ctrl+Shift+Tab。新版拆成主标签（标题栏主机标签页）与
        // 子标签（当前主机内的会话标签）：Ctrl+Tab 让给主标签，子标签一度用
        // Ctrl+PgDn / Ctrl+PgUp（WebView 里不生效），现改为 Ctrl+Right / Ctrl+Left。
        // 只有整串仍等于历史默认值时才替换，用户自定义过的组合（哪怕含 Ctrl+Tab）
        // 保持原样，由设置页冲突提示兜底。
        if LEGACY_NEXT_TABS
            .iter()
            .any(|v| self.shortcuts.next_tab == *v)
        {
            self.shortcuts.next_tab = ShortcutConfig::default().next_tab;
        }
        if LEGACY_PREV_TABS
            .iter()
            .any(|v| self.shortcuts.prev_tab == *v)
        {
            self.shortcuts.prev_tab = ShortcutConfig::default().prev_tab;
        }
        // 打开设置：旧默认 Ctrl+, 在 Windows 上被输入法抢占，迁移到 Alt+,
        if self.shortcuts.open_settings == LEGACY_OPEN_SETTINGS {
            self.shortcuts.open_settings = ShortcutConfig::default().open_settings;
        }
    }

    /// 生成带详细注释的 YAML 文本（首次创建与每次保存都用它，保证配置文件始终可自解释）。
    /// 注释只说明用途/取值范围，数值直接取当前配置。
    pub fn to_commented_yaml(&self) -> String {
        format!(
            r#"# ============================================================
# MyTermBuddy 配置文件
# 路径优先级：可执行程序同级 .config 目录（绿色版）> 设置页指定的数据目录 > 用户目录 ~/.mytermbuddy/config.yaml
# 设置页的修改会自动写回本文件并保留以下注释；手工修改后重启应用生效。
# ============================================================

# 配色主题，可选：latte（默认，浅色） | mocha | macchiato | frappe | dracula | high-contrast
theme: {theme}

# 界面语言，可选：zh-CN | en-US（当前仅影响状态栏文案）
language: {language}

# 界面字号（px），侧栏/标签栏等 UI 文本，范围 10-24
uiFontSize: {ui_font_size}

# 终端字号（px），范围 8-40；运行时可 Ctrl+滚轮 / Ctrl+± 临时缩放
terminalFontSize: {terminal_font_size}

# 光标样式，可选：block（方块）| bar（竖线）| underline（下划线）；非法值回落 bar
cursorStyle: {cursor_style}

# 光标是否闪烁（仅当前活动终端显示光标）
cursorBlink: {cursor_blink}

# 每个终端 tab 的回滚缓冲区行数，范围 1000-100000（超出后最早的输出被淘汰）
scrollbackLines: {scrollback_lines}

# SSH 连接超时（秒），范围 1-300
connectTimeoutSecs: {connect_timeout_secs}

# SSH 保活间隔（秒）：0 = 不主动保活（由服务器空闲策略决定），-1 = 永久保持，正数 = 心跳间隔；范围 -1~3600
keepaliveSecs: {keepalive_secs}

# 「新建终端」默认 shell，可选："" (跟随系统) | powershell | pwsh | cmd | gitbash | wsl-<发行版名>
defaultShell: {default_shell}

# 终端左侧显示绝对行号（vim/top 等全屏程序自动隐藏）
showLineNumbers: {show_line_numbers}

# 终端左侧显示每行输出时间（HH:MM:SS，全屏程序自动隐藏）
showTimestamps: {show_timestamps}

# 复制终端选区时去掉每行行尾空白
copyTrimTrailing: {copy_trim_trailing}

# 鼠标选中终端文本后是否自动复制到剪贴板（选择即复制，默认开启）。
# 关闭后仅停止自动复制，仍可用右键菜单「复制」或复制快捷键手动复制。
copyOnSelect: {copy_on_select}

# 关闭仍有前台进程的 tab 时二次确认
confirmCloseRunning: {confirm_close_running}

# 终端执行 cd / Set-Location 后，文件管理面板自动切到新目录（目录可访问才切换）
followTerminalCwd: {follow_terminal_cwd}

# cd 模糊跳转：false=关闭（默认，终端保持原生 cd 语义）；true=提交单条 cd / Set-Location 时，
# 若目标不是当前目录下真实存在的子目录，按四级逐级放宽的规则匹配子目录并改写命令进入：
# 前缀 → 子串 → 首字符相同的子序列 → 任意子序列，某一级命中候选就不再放宽，
# 如 `cd action` 匹配到 `dev_action`。
# 只处理不含路径分隔符的单段目录名；多个候选同等匹配时不改写，避免猜错目录。
cdFuzzyMatch: {cd_fuzzy_match}

# 终端 Shell 增强（ble.sh）：新建 bash 会话（Windows 的 Git Bash / Linux、macOS 的 bash）自动
# source ble.sh（语法高亮 / 补全增强）；zsh / fish 等其它 shell 不支持。
# 开启后这些会话的补全与行内提示由 ble.sh 提供，应用自带的命令历史 / 目录候选浮层不再显示。
# 需将 blesh 放到内置资源 resources/blesh，或 ~/.local/share/blesh、~/blesh 等常见路径。
shellEnhancement: {shell_enhancement}

# 命令历史 / 目录提示方式，可选：ghost（行内幽灵提示 + 下拉候选同时展示，默认）| list（仅候选列表）| off（关闭命令提示）
# 幽灵模式仍可用 ↑↓ / Alt+J·K 循环切换候选，候选可见时 Tab 接受选中项；关闭后密码候选与 cd 并列目录选择不受影响；非法值回落 ghost
suggestMode: {suggest_mode}

# 诊断日志（前后端黑匣子）：false=关闭（默认，零开销，不收集任何事件）；true=记录前端事件
# 与后端窗口缩放 / PTY 流等埋点，用于排查光标错位等渲染问题。
# 开启后于终端右键菜单「导出光标诊断日志」获取文件。
enableDiagnostics: {enable_diagnostics}

# 双击 tab 标题或连接树会话节点的行为：none=无动作；duplicate=为同一主机开新会话 tab（默认）；
# rename=进入重命名；改名入口始终保留在右键菜单里，不受此项影响。
tabDoubleClickAction: {tab_double_click_action}

# 新建会话时是否沿用当前标签的当前工作目录（默认 true），覆盖「+」/双击标签栏空白/
# 双击 tab/双击主机/Alt+N/命令面板等全部新建入口：
# true=用源会话当前目录（或该主机本次运行期最近目录）作为新会话起始目录，取不到则不指定（回家目录）；
# false=沿用源标签创建时记录的目录（SSH 回退主机默认进入路径）。
newTabInheritCwd: {new_tab_inherit_cwd}

# X11 转发使用的本机 X Server（vcxsrv.exe）完整路径；MyTermBuddy 不内置该 GPL 程序。
# 留空 = 不指定固定路径；启用 X11 的 SSH 连接若无法使用会提示安装。
# 可在设置页「X11 转发」分组填写。
x11XserverPath: {x11_xserver_path}

# SSH 会话处于 root 时在界面四周显示红色光晕预警（默认 true）。
# 关闭后不探测远端身份、不注入 shell 钩子，预警光晕也不显示。
# 仅影响新建立的连接；会话内 su - / sudo -i 无法可靠感知。
warnRoot: {warn_root}

# 密码提示自定义匹配规则：每行一条正则（编译时统一按大小写不敏感处理）。
# 终端光标行命中时弹出「已保存密码」候选列表，选中后由后端直接写入，前端不接触明文。
# 内置规则已覆盖 sudo / su / ssh / git 与中文「密码 / 口令」提示，这里只补充特殊场景；
# 留空 `[]` = 仅使用内置规则。会话启动时读取，修改后对新开终端生效。
passwordPromptRules: {password_prompt_rules}

# 终端内容智能配色（默认 true）：对日志级别（error/warn/info/debug）、数字与十六进制、
# 时间戳 / IP / 路径等做语义着色，便于扫读定位；只染「无 ANSI 显式颜色」的单元格，
# ls / git diff 等彩色输出保持原色；vim/top 等全屏程序自动禁用。false = 完全关闭。
contentHighlight: {content_highlight}

# 内容高亮自定义规则：每条「正则 + 颜色」，命中片段按颜色显示，优先级高于内置类别。
# 正则按大小写不敏感编译、在界面线程执行（请避免 (a+)+ 这类易回溯爆炸的写法）；
# 非法正则会被忽略（设置页会标出）。颜色为色板名（red | orange | yellow | green | cyan |
# blue | purple | pink，按主题明暗自动取变体）或 #rrggbb。留空 `[]` = 仅使用内置类别。
contentHighlightRules: {content_highlight_rules}

# 「git commit 时 AI 辅助」气泡是否已使用过：false=下次提交仍会提示（默认），
# true=使用过一次 AI 生成提交信息后不再自动提示。
gitAiHintSeen: {git_ai_hint_seen}

# 启动后自动检查更新：true（默认）=应用启动后旁路检查 AtomGit 最新 Release，
# 发现新版本时弹窗提醒；false=不自动检查，仍可在应用菜单中手动「检查更新」。
# 检查失败只写日志，不影响启动与其它功能。
autoCheckUpdate: {auto_check_update}

# 外部搜索引擎网址模板：终端选中文本后右键「用 xxx 搜索」，在系统浏览器打开结果页。
# 模板里的 {{q}} 会替换为选中内容（多行压成一行、超过 1000 字符截断）。
# 必须是 http(s) 地址且包含 {{q}}，否则终端右键不显示该项；默认百度。
externalSearchUrl: {external_search_url}

# AI 助手（OpenAI 兼容协议）：按 AI 快捷键（默认 Alt+I）唤起底部输入栏，
# 用自然语言描述需求，AI 返回命令后可选择执行或插入到终端。
# API Key 不写入本文件，请在应用内「AI 设置」页填写（加密保存在本机）。
ai:
  # 接口根地址：填到 /v1 即可，调用时自动追加 /chat/completions；
  # 留空表示未配置，需在应用内 AI 设置中填写；本地服务可填 http://127.0.0.1:11434/v1（Ollama）等
  baseUrl: {ai_base_url}
  # 模型名（如 gpt-4o-mini、qwen2.5-coder、llama3.1 等）；留空表示未配置，需在 AI 设置中填写
  model: {ai_model}
  # 采样温度，范围 0-2（越低越稳定）
  temperature: {ai_temperature}
  # 单次回复最大 token，0 = 不传该字段（部分本地服务要求必填）
  maxTokens: {ai_max_tokens}
  # git commit 提交信息格式：{{msg}} = AI 生成的信息，{{id}} = 功能号（工单号）
  # 例：{{msg}} [{{id}}]；留空按 {{msg}} 处理
  commitFormat: {ai_commit_format}
  # 功能号默认值（AI 提交气泡里预填、可改）；留空则不追加
  commitIssue: {ai_commit_issue}

# 快捷键：格式为「修饰键+键」，修饰键 Ctrl/Shift/Alt，键名可为字母、F1-F12 等；
# 空字符串 "" 表示禁用该快捷键（终端内 Ctrl+C 是中断信号，故复制默认 Ctrl+Shift+C）
shortcuts:
  # 打开命令面板
  commandPalette: {sc_command_palette}
  # 聚焦侧栏搜索面板
  search: {sc_search}
  # 新建会话（当前主机下新开；无活动主机时开本地终端）
  newTerminal: {sc_new_terminal}
  # 复制终端选区
  copy: {sc_copy}
  # 粘贴到终端
  paste: {sc_paste}
  # 清屏（清空可见区与回滚历史后向 shell 发送 Ctrl+L 重绘提示符）
  clearScreen: {sc_clear_screen}
  # 关闭当前终端标签
  closeTab: {sc_close_tab}
  # 切换到下一个主标签（标题栏按主机分组的标签页）
  nextMainTab: {sc_next_main_tab}
  # 切换到上一个主标签
  prevMainTab: {sc_prev_main_tab}
  # 切换到当前主机的下一个子标签（pane 内的会话标签）
  nextTab: {sc_next_tab}
  # 切换到当前主机的上一个子标签
  prevTab: {sc_prev_tab}
  # 全选当前终端可见区域
  selectAll: {sc_select_all}
  # 打开设置面板（Ctrl+, 在 Windows 上易被输入法抢占，默认改用 Alt+,）
  openSettings: {sc_open_settings}
  # 唤起 / 退出 AI 模式输入栏
  aiMode: {sc_ai_mode}
"#,
            theme = yaml_quoted(&self.theme),
            language = yaml_quoted(&self.language),
            ui_font_size = self.ui_font_size,
            terminal_font_size = self.terminal_font_size,
            cursor_style = yaml_quoted(&self.cursor_style),
            cursor_blink = self.cursor_blink,
            scrollback_lines = self.scrollback_lines,
            connect_timeout_secs = self.connect_timeout_secs,
            keepalive_secs = self.keepalive_secs,
            default_shell = yaml_quoted(&self.default_shell),
            show_line_numbers = self.show_line_numbers,
            show_timestamps = self.show_timestamps,
            copy_trim_trailing = self.copy_trim_trailing,
            copy_on_select = self.copy_on_select,
            confirm_close_running = self.confirm_close_running,
            follow_terminal_cwd = self.follow_terminal_cwd,
            cd_fuzzy_match = self.cd_fuzzy_match,
            shell_enhancement = self.shell_enhancement,
            suggest_mode = yaml_quoted(&self.suggest_mode),
            enable_diagnostics = self.enable_diagnostics,
            tab_double_click_action = yaml_quoted(&self.tab_double_click_action),
            new_tab_inherit_cwd = self.new_tab_inherit_cwd,
            x11_xserver_path = yaml_quoted(&self.x11_xserver_path),
            warn_root = self.warn_root,
            password_prompt_rules = yaml_string_list(&self.password_prompt_rules),
            content_highlight = self.content_highlight,
            content_highlight_rules = yaml_rule_list(&self.content_highlight_rules),
            git_ai_hint_seen = self.git_ai_hint_seen,
            auto_check_update = self.auto_check_update,
            external_search_url = yaml_quoted(&self.external_search_url),
            ai_base_url = yaml_quoted(&self.ai.base_url),
            ai_model = yaml_quoted(&self.ai.model),
            ai_temperature = self.ai.temperature,
            ai_max_tokens = self.ai.max_tokens,
            ai_commit_format = yaml_quoted(&self.ai.commit_format),
            ai_commit_issue = yaml_quoted(&self.ai.commit_issue),
            sc_command_palette = yaml_quoted(&self.shortcuts.command_palette),
            sc_search = yaml_quoted(&self.shortcuts.search),
            sc_new_terminal = yaml_quoted(&self.shortcuts.new_terminal),
            sc_copy = yaml_quoted(&self.shortcuts.copy),
            sc_paste = yaml_quoted(&self.shortcuts.paste),
            sc_clear_screen = yaml_quoted(&self.shortcuts.clear_screen),
            sc_close_tab = yaml_quoted(&self.shortcuts.close_tab),
            sc_next_main_tab = yaml_quoted(&self.shortcuts.next_main_tab),
            sc_prev_main_tab = yaml_quoted(&self.shortcuts.prev_main_tab),
            sc_next_tab = yaml_quoted(&self.shortcuts.next_tab),
            sc_prev_tab = yaml_quoted(&self.shortcuts.prev_tab),
            sc_select_all = yaml_quoted(&self.shortcuts.select_all),
            sc_open_settings = yaml_quoted(&self.shortcuts.open_settings),
            sc_ai_mode = yaml_quoted(&self.shortcuts.ai_mode),
        )
    }
}

/// 字符串统一输出为 YAML 双引号标量：空串与含特殊字符的值都不会产生解析歧义
fn yaml_quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// 字符串列表渲染为 YAML 块列表；空列表输出 `[]`（单行，避免留下空行）。
fn yaml_string_list(values: &[String]) -> String {
    if values.is_empty() {
        return "[]".to_string();
    }
    let mut out = String::new();
    for value in values {
        out.push_str("\n  - ");
        out.push_str(&yaml_quoted(value));
    }
    out
}

/// 内容高亮规则的颜色是否合法：`#rrggbb`，或前端 `RULE_SWATCHES` 定义的 8 个色板名之一
/// （red / orange / yellow / green / cyan / blue / purple / pink）。色板名对应的具体色值
/// 由前端按主题明暗解析，这里只做白名单校验，避免保存前端无法解析的名字。
fn is_valid_rule_color(color: &str) -> bool {
    if let Some(hex) = color.strip_prefix('#') {
        return hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    matches!(
        color,
        "red" | "orange" | "yellow" | "green" | "cyan" | "blue" | "purple" | "pink"
    )
}

/// 内容高亮规则渲染为 YAML 块列表（每条 pattern/color 两个字段）；空列表输出 `[]`
fn yaml_rule_list(rules: &[ContentHighlightRule]) -> String {
    if rules.is_empty() {
        return "[]".to_string();
    }
    let mut out = String::new();
    for rule in rules {
        out.push_str("\n  - pattern: ");
        out.push_str(&yaml_quoted(&rule.pattern));
        out.push_str("\n    color: ");
        out.push_str(&yaml_quoted(&rule.color));
    }
    out
}

/// 配置状态：文件路径 + 内存中的当前配置
pub struct ConfigState {
    path: PathBuf,
    config: Mutex<AppConfig>,
}

/// 解析持久化数据目录（配置文件、数据库、固定列表、加密机密共用同一策略）：
/// 1. 便携（绿色）模式：可执行程序同级存在 `.config` 目录时优先，数据全部落在该目录；
/// 2. 自定义目录：设置里指定过路径且可用时使用；
/// 3. 默认：用户目录下 `~/.mytermbuddy`。
pub fn resolve_data_dir(app: &AppHandle) -> PathBuf {
    if let Some(dir) = portable_data_dir() {
        return dir;
    }
    if let Some(dir) = custom_data_dir(app) {
        return dir;
    }
    default_data_dir(app)
}

/// 便携模式判定：exe 同级 `.config` 目录存在即启用（绿色包出厂附带该目录）。
/// 兼容早期约定——exe 同级直接放 `config.yaml` 时，仍把 exe 目录当作数据目录。
fn portable_data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let portable = dir.join(PORTABLE_DIR);
    if portable.is_dir() {
        return Some(portable);
    }
    if dir.join(CONFIG_FILE).is_file() {
        return Some(dir.to_path_buf());
    }
    None
}

/// 自定义数据目录：路径记录在 app_config_dir 的 `data-dir.txt`。
/// 目录不存在时尝试创建，创建失败则忽略记录（回退默认），避免配错路径后无法启动。
fn custom_data_dir(app: &AppHandle) -> Option<PathBuf> {
    let record = app.path().app_config_dir().ok()?.join(DATA_DIR_FILE);
    let raw = std::fs::read_to_string(record).ok()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let dir = PathBuf::from(raw);
    if dir.is_dir() {
        return Some(dir);
    }
    match std::fs::create_dir_all(&dir) {
        Ok(_) => Some(dir),
        Err(e) => {
            log::warn!("自定义数据目录不可用（{raw}）：{e}，回退默认目录");
            None
        }
    }
}

/// 默认数据目录：`~/.mytermbuddy`
fn default_data_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .home_dir()
        .map(|home| home.join(APP_DIR))
        // home_dir 极端失败时退回相对目录，至少保证程序可运行
        .unwrap_or_else(|_| PathBuf::from(APP_DIR))
}

/// 是否处于便携（绿色）模式：数据固定在可执行程序旁，设置页不允许改路径
pub fn is_portable_mode() -> bool {
    portable_data_dir().is_some()
}

/// 数据目录信息：设置页展示当前路径与来源
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataDirInfo {
    /// 当前生效的数据目录（绝对路径）
    pub path: String,
    /// 便携（绿色）模式：路径固定为 exe 同级 `.config`，不可修改
    pub portable: bool,
    /// 是否为用户在设置里指定的自定义路径
    pub custom: bool,
}

/// 读取当前数据目录信息（设置页初始化用）
#[tauri::command]
pub fn get_data_dir(app: AppHandle) -> DataDirInfo {
    let custom = portable_data_dir().is_none() && custom_data_dir(&app).is_some();
    DataDirInfo {
        path: resolve_data_dir(&app).display().to_string(),
        portable: is_portable_mode(),
        custom,
    }
}

/// 设置自定义数据目录：空字符串表示恢复默认（`~/.mytermbuddy`）。
/// 只写记录文件，真正的切换在下次启动生效，避免运行中迁移到一半的状态。
#[tauri::command]
pub fn set_data_dir(app: AppHandle, path: String) -> Result<DataDirInfo, String> {
    if is_portable_mode() {
        return Err("当前为绿色版，数据目录固定在可执行文件旁的 .config，不可修改".into());
    }
    let record = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("无法定位配置目录：{e}"))?
        .join(DATA_DIR_FILE);
    let trimmed = path.trim();
    if trimmed.is_empty() {
        std::fs::remove_file(&record).ok();
        return Ok(get_data_dir(app));
    }
    let dir = PathBuf::from(trimmed);
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建目录失败：{e}"))?;
    if let Some(parent) = record.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败：{e}"))?;
    }
    std::fs::write(&record, trimmed).map_err(|e| format!("写入数据目录记录失败：{e}"))?;
    Ok(get_data_dir(app))
}

/// 解析配置文件路径：数据目录 + `config.yaml`
fn resolve_config_path(app: &AppHandle) -> PathBuf {
    resolve_data_dir(app).join(CONFIG_FILE)
}

/// 旧数据文件整体改名（纯函数，便于单测）：新文件已存在时不动，避免覆盖较新的数据。
/// 返回是否执行了改名。
fn migrate_db_file(dir: &Path) -> Result<bool, String> {
    let legacy = dir.join(LEGACY_DB_FILE);
    let current = dir.join(DB_FILE);
    if current.exists() || !legacy.exists() {
        return Ok(false);
    }
    std::fs::rename(&legacy, &current).map_err(|e| {
        format!(
            "把 {} 改名为 {} 失败: {e}",
            legacy.display(),
            current.display()
        )
    })?;
    Ok(true)
}

/// 启动时把旧版数据文件改成通用名；必须在打开任何数据库连接之前调用。
/// 同一目录内 rename 是原子操作，`command_history` / `hosts` 等表与数据完整保留。
pub fn migrate_database_file(app: &AppHandle) {
    match migrate_db_file(&resolve_data_dir(app)) {
        Ok(true) => log::info!("数据文件已改名为 {DB_FILE}"),
        Ok(false) => {}
        Err(e) => log::warn!("数据文件改名失败: {e}"),
    }
}

/// 把 `x.y.z` 编码成 SQLite `PRAGMA user_version` 的 32 位整数：
/// `major * 1_000_000 + minor * 1_000 + patch`（三个段均 < 1000，最大不超过 2^31-1）。
/// 解析失败返回 Ok(0)，由调用方按「无标记」处理。
fn encode_data_version(version: &str) -> Result<i32, String> {
    let (major, minor, patch) =
        parse_semver(version).ok_or_else(|| format!("非法版本号: {version}"))?;
    if major >= 2_147 || minor >= 1_000 || patch >= 1_000 {
        return Err(format!("版本号超出 user_version 编码范围: {version}"));
    }
    Ok((major * 1_000_000 + minor * 1_000 + patch) as i32)
}

/// 把 `PRAGMA user_version` 解码回 `x.y.z`；0 表示旧库从未写过标记。
fn decode_data_version(v: i32) -> Option<String> {
    if v <= 0 {
        return None;
    }
    let u = v as u64;
    Some(format!(
        "{}.{}.{}",
        u / 1_000_000,
        (u / 1_000) % 1_000,
        u % 1_000
    ))
}

/// 只读打开 `mytermbuddy.db` 读取 `user_version` 作为上次运行版本。
/// 数据库不存在、未写过标记（0）或打开失败时返回 None（均按需要升级处理）。
/// 只读方式避免为了读版本而写盘或触发建表，读出的连接会立即关闭。
pub(crate) fn read_data_version(dir: &Path) -> Option<String> {
    let path = dir.join(DB_FILE);
    if !path.exists() {
        return None;
    }
    let conn =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .ok()?;
    let v: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .ok()?;
    decode_data_version(v)
}

/// 把当前版本写入已打开数据库连接的 `user_version`。
fn write_data_version(conn: &rusqlite::Connection) -> Result<(), String> {
    let v = encode_data_version(APP_VERSION)?;
    conn.pragma_update(None, "user_version", v)
        .map_err(|e| format!("写入数据版本标记失败: {e}"))
}

/// 短暂打开 `mytermbuddy.db` 写入当前版本标记后关闭。
/// 只在数据校验通过（兼容或清理成功）时调用：清理失败则保留旧标记，
/// 下次启动继续尝试，避免旧库被误当成新数据使用。
fn write_data_version_to_db(dir: &Path) -> Result<(), String> {
    let conn = rusqlite::Connection::open(dir.join(DB_FILE))
        .map_err(|e| format!("打开数据库写入版本标记失败: {e}"))?;
    write_data_version(&conn)
}

/// 解析 `x.y.z`（容忍 `-beta.1` / `+build` 之类的后缀），失败返回 None
fn parse_semver(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.trim().split('.');
    let major = parts.next()?.trim().parse().ok()?;
    let minor = parts.next()?.trim().parse().ok()?;
    let patch = parts
        .next()
        .unwrap_or("0")
        .split(['-', '+'])
        .next()?
        .trim()
        .parse()
        .ok()?;
    Some((major, minor, patch))
}

/// 数据是否可沿用：只有主版本 `x` 变化才算不兼容要清空，次版本 `y` 与补丁 `z`
/// 变化都沿用数据（各表 `ensure_schema` 会对旧库补列，配置文件有键迁移，故 y 可向后兼容）。
/// 版本号解析失败的标记一律视为不兼容。
fn data_version_compatible(stored: &str, current: &str) -> bool {
    match (parse_semver(stored), parse_semver(current)) {
        (Some(a), Some(b)) => a.0 == b.0,
        _ => false,
    }
}

/// 是否属于本应用的数据文件（便携模式下数据目录就是程序目录，只能按名单清，
/// 绝不能碰 exe / DLL / 资源文件）
fn is_data_artifact(name: &str) -> bool {
    name == CONFIG_FILE
        || name == DB_FILE
        || name == LEGACY_DB_FILE
        || name == LEGACY_PINNED_FILE
        || name == LEGACY_DATA_VERSION_FILE
        || name.starts_with("mytermbuddy.db-") // WAL / SHM / journal
        || name.starts_with("history.db-")
        || name.starts_with("config.yaml.") // 写盘临时文件
}

/// 清空数据目录（纯函数，便于单测）：把除保留项以外的条目移到
/// `backup/data-<旧版本>-<时间戳>/`，移动失败时退回直接删除。返回处理的条目数。
/// 只移不删：用户回退旧版本时仍能从 backup 找回主机与历史。
/// `owned_dir=false`（便携模式）时只处理 `is_data_artifact` 命中的条目。
fn clear_data_dir(dir: &Path, old_version: Option<&str>, owned_dir: bool) -> Result<usize, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(iter) => iter,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("读取 {} 失败: {e}", dir.display())),
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let tag = old_version
        .map(|v| format!("v{v}"))
        .unwrap_or_else(|| "legacy".to_string());
    let backup = dir.join("backup").join(format!("data-{tag}-{stamp}"));
    let exe = std::env::current_exe().ok();
    let mut handled = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if DATA_RESET_KEEP.contains(&name_str.as_ref()) {
            continue;
        }
        if !owned_dir && !is_data_artifact(&name_str) {
            continue;
        }
        let from = entry.path();
        // 兜底：任何情况下都不动正在运行的可执行文件
        if exe.as_ref().is_some_and(|p| *p == from) {
            continue;
        }
        // 优先整体移入备份目录（同一分区 rename 是原子操作，快且不丢数据）
        if std::fs::create_dir_all(&backup).is_ok()
            && std::fs::rename(&from, backup.join(&name)).is_ok()
        {
            handled += 1;
            continue;
        }
        let removed = if from.is_dir() {
            std::fs::remove_dir_all(&from)
        } else {
            std::fs::remove_file(&from)
        };
        match removed {
            Ok(()) => handled += 1,
            Err(e) => return Err(format!("清理 {} 失败: {e}", from.display())),
        }
    }
    Ok(handled)
}

/// 启动时校验数据版本：与上次运行的应用版本**主版本不同**（含旧版本没有标记文件）
/// 就清空配置 / 数据库 / 固定列表等全部业务数据，只保留加密机密（密码、SSH 私钥、known_hosts）。
/// 次版本 `y` 与补丁 `z` 变化都沿用数据，只刷新标记。
///
/// 必须在 `ConfigState::load` 与业务模块打开数据库连接之前调用：否则旧库已被打开，
/// 清理后连接仍指向被移走的文件，后续写入会落到备份里。
/// 本函数只读读取 `user_version` 判定，写标记时短暂打开、写完立刻关闭，不持有跨清理的连接。
/// 返回是否执行了清理。
pub fn reset_data_if_outdated(app: &AppHandle) -> bool {
    let dir = resolve_data_dir(app);
    let stored = read_data_version(&dir);
    if stored
        .as_deref()
        .is_some_and(|old| data_version_compatible(old, APP_VERSION))
    {
        // 次版本/补丁差异（0.10.1 → 0.11.0）沿用数据，顺手把标记刷到当前版本
        if let Err(e) = write_data_version_to_db(&dir) {
            log::warn!("{e}");
        }
        return false;
    }
    // 数据目录可能尚未创建（全新安装）：先建目录，避免版本标记写不进去
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log::warn!("数据版本校验：创建目录失败（跳过清理）: {e}");
        return false;
    }
    let old = stored.unwrap_or_else(|| "旧版".to_string());
    // 便携模式（数据在 exe 同级）不做清理备份，避免绿色包体积翻倍
    let portable = portable_data_dir().as_deref() == Some(dir.as_path());
    match clear_data_dir(&dir, Some(old.as_str()), !portable) {
        Ok(0) => log::info!("应用版本 {old} → {APP_VERSION}：无历史数据需要清理"),
        Ok(n) => log::warn!(
            "应用版本 {old} → {APP_VERSION}（主版本变化）：已清空 {n} 项旧数据\
             （主机/历史/快速命令/固定/配置），密码与密钥保留，旧数据已备份到 backup/"
        ),
        Err(e) => {
            // 清理失败不写版本标记：下次启动继续尝试，避免旧库被当成新数据使用
            log::warn!("数据版本不匹配，但清理数据目录失败（继续启动）: {e}");
            return false;
        }
    }
    // 便携模式正是靠「exe 同级存在 config.yaml」判定：清空后必须立刻补回默认模板，
    // 否则下次启动会退回 ~/.mytermbuddy，绿色版就地失效
    if portable && !dir.join(CONFIG_FILE).exists() {
        if let Err(e) = std::fs::write(
            dir.join(CONFIG_FILE),
            AppConfig::default().to_commented_yaml(),
        ) {
            log::warn!("便携模式补写默认配置失败: {e}");
        }
    }
    if let Err(e) = write_data_version_to_db(&dir) {
        log::warn!("{e}");
    }
    true
}

/// 解析 config.yaml 文本，并把旧版保活键迁移为新键。
///
/// 保活间隔的单位从分钟改为秒后，旧键 `keepaliveMinutes` 不再被 serde 识别；
/// 若直接反序列化，用户已经设置的有效值会静默回落为 0。这里在反序列化前先做键迁移，
/// 让升级后的连接仍按用户设置的间隔发送心跳。
///
/// # 返回
/// `(配置, 是否迁移了旧键)`；`migrated = true` 时调用方应把配置回写到磁盘，
/// 否则旧键会一直留在文件里，每次启动都要重新迁移。
///
/// # 错误
/// YAML 语法错误、顶层不是映射或字段类型不匹配时返回 serde 错误，由调用方回退默认配置。
fn parse_config_yaml(text: &str) -> Result<(AppConfig, bool), serde_yaml::Error> {
    let mut value: serde_yaml::Value = serde_yaml::from_str(text)?;
    let migrated = migrate_legacy_keepalive(&mut value);
    let config = serde_yaml::from_value(value)?;
    Ok((config, migrated))
}

/// 把 YAML 映射里的旧键 `keepaliveMinutes` 就地换算为 `keepaliveSecs`。
///
/// - 新键已存在时以新键为准，不迁移（避免覆盖用户手改的新值）；
/// - `-1` 是「永久保持」的哨兵值，原样保留，不参与 ×60 换算；
/// - 旧值不是整数时放弃迁移，由 serde 的 `default` 补 0。
///
/// 返回是否真的写入了新键。
fn migrate_legacy_keepalive(value: &mut serde_yaml::Value) -> bool {
    let Some(map) = value.as_mapping_mut() else {
        return false;
    };
    let new_key = serde_yaml::Value::String("keepaliveSecs".into());
    if map.contains_key(&new_key) {
        return false;
    }
    let legacy_key = serde_yaml::Value::String("keepaliveMinutes".into());
    let Some(minutes) = map.get(&legacy_key).and_then(serde_yaml::Value::as_i64) else {
        return false;
    };
    let secs = if minutes < 0 {
        -1
    } else {
        minutes.saturating_mul(60)
    };
    map.remove(&legacy_key);
    map.insert(new_key, serde_yaml::Value::from(secs));
    true
}

impl ConfigState {
    /// 加载配置：文件缺失（首次启动）或解析失败 → 用默认值，并补写一份可编辑模板
    pub fn load(app: &AppHandle) -> Self {
        let path = resolve_config_path(app);
        let (mut config, need_write) = match std::fs::read_to_string(&path) {
            Ok(text) => match parse_config_yaml(&text) {
                Ok((c, migrated)) => (c, migrated),
                Err(e) => {
                    log::warn!("config: 解析 {} 失败，回退默认配置: {e}", path.display());
                    (AppConfig::default(), true)
                }
            },
            Err(_) => (AppConfig::default(), true),
        };
        // 快捷键语义迁移会改写 shortcuts 的值：记录前后差异，命中时立即回写，
        // 否则旧值一直留在 config.yaml 里，每次启动都要再迁移一遍。
        let shortcuts_before = config.shortcuts.clone();
        config.sanitize();
        let shortcuts_migrated = config.shortcuts.next_tab != shortcuts_before.next_tab
            || config.shortcuts.prev_tab != shortcuts_before.prev_tab
            || config.shortcuts.open_settings != shortcuts_before.open_settings;
        let state = Self {
            path,
            config: Mutex::new(config.clone()),
        };
        // 首次启动 / 损坏恢复 / 快捷键迁移：写出 config.yaml（失败不阻断启动）
        if need_write || shortcuts_migrated {
            if let Err(e) = state.write(&config) {
                log::warn!("config: 配置写入失败（不影响本次运行）: {e}");
            }
        }
        state
    }

    /// 当前回滚行数（供 create_session / SSH 建 Term 时读取）
    pub fn scrollback_lines(&self) -> usize {
        self.config
            .lock()
            .map(|c| c.scrollback_lines)
            .unwrap_or(DEFAULT_SCROLLBACK_LINES)
    }

    /// 当前是否启用 Shell 增强（ble.sh）：新建 Git Bash 会话据此自动 source ble.sh
    pub fn shell_enhancement(&self) -> bool {
        self.config
            .lock()
            .map(|c| c.shell_enhancement)
            .unwrap_or(false)
    }

    /// 当前 SSH 保活间隔（秒）：0 = 不主动保活，-1 = 永久保持，正数 = 心跳间隔。
    /// 建连时由 `client_config` 直接换算为 russh 的 keepalive 参数；锁中毒时回落到 0（与默认一致）。
    pub fn keepalive_secs(&self) -> i64 {
        self.config.lock().map(|c| c.keepalive_secs).unwrap_or(0)
    }

    /// 当前是否开启诊断日志（cursor-trace 黑匣子）：启动加载配置时同步到收集开关
    pub fn enable_diagnostics(&self) -> bool {
        self.config
            .lock()
            .map(|c| c.enable_diagnostics)
            .unwrap_or(false)
    }

    /// 当前主题 id（启动时同步原生窗口底色用）
    pub fn theme_id(&self) -> String {
        self.config
            .lock()
            .map(|c| c.theme.clone())
            .unwrap_or_else(|_| "latte".into())
    }

    /// 当前 X Server 完整路径（空串表示未配置/自动探测）
    pub fn x11_xserver_path(&self) -> String {
        self.config
            .lock()
            .map(|c| c.x11_xserver_path.clone())
            .unwrap_or_default()
    }

    /// 当前 AI 配置快照（HTTP 请求前复制，避免在 await 期间持有锁）
    pub fn ai_config(&self) -> AiConfig {
        self.config.lock().map(|c| c.ai.clone()).unwrap_or_default()
    }

    /// 当前是否启用 root 权限预警（光晕 + 远端身份探测）。
    /// 只在新建 SSH 连接时读取；缺失/锁异常时回退到默认值 true（与 AppConfig::default 一致）。
    pub fn warn_root(&self) -> bool {
        self.config.lock().map(|c| c.warn_root).unwrap_or(true)
    }

    /// 当前密码提示自定义规则（会话启动时读取一次；锁异常时按「无自定义规则」处理）。
    pub fn password_prompt_rules(&self) -> Vec<String> {
        self.config
            .lock()
            .map(|c| c.password_prompt_rules.clone())
            .unwrap_or_default()
    }

    /// 当前是否开启启动自动检查更新（默认 true，锁异常时按默认开启处理）
    pub fn auto_check_update(&self) -> bool {
        self.config
            .lock()
            .map(|c| c.auto_check_update)
            .unwrap_or(true)
    }

    /// 启动时后台探测到本机 VcXsrv 后自动填入配置：仅当当前为空时写入并落盘，
    /// 不覆盖用户在设置页的显式配置（含特意留空的情形之外的普通空值）。
    /// 仅 Windows 有 VcXsrv 探测调用，其他平台不编译以避免 dead_code 告警。
    #[cfg(target_os = "windows")]
    pub fn fill_x11_xserver_path(&self, path: &str) {
        if path.is_empty() {
            return;
        }
        let updated = {
            let Ok(mut config) = self.config.lock() else {
                return;
            };
            if !config.x11_xserver_path.trim().is_empty() {
                return;
            }
            config.x11_xserver_path = path.to_string();
            config.clone()
        };
        if let Err(e) = self.write(&updated) {
            log::warn!("config: 自动填入 X Server 路径失败（不影响运行）: {e}");
        }
    }

    /// 原子写：先写临时文件再 rename，避免留下半截 YAML
    fn write(&self, config: &AppConfig) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
        let text = config.to_commented_yaml();
        let tmp = self.path.with_extension("yaml.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("写入配置失败: {e}"))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("替换配置失败: {e}"))?;
        Ok(())
    }
}

/// 启动底色：主题 id → 该主题的界面底色（`frontend/src/theme.ts` 的 `THEMES[].ui.base`）。
///
/// 窗口由 `tauri.conf.json` 静态创建、底色在编译期固化，拿不到运行时主题；setup 读完
/// `config.yaml` 后用它同步一次 `set_background_color`，避免浅色 / 高对比度主题启动时
/// 先闪一段默认深色。新增主题或修改 `ui.base` 时必须同步这里（运行期仍以 theme.ts 为准）。
pub fn boot_background_color(theme_id: &str) -> &'static str {
    match theme_id {
        "dracula" => "#282a36",
        "high-contrast" => "#000000",
        "ink-night" => "#121417",
        "forbidden-city" => "#1b1210",
        "latte" => "#eff1f5",
        "porcelain" => "#f2f6f9",
        "ink-wash" => "#f4f1ea",
        _ => "#11111b", // mocha / 未知 id（与前端 getTheme 的回退一致）
    }
}

/// 读取当前配置
#[tauri::command]
pub fn get_config(state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    state
        .config
        .lock()
        .map(|c| c.clone())
        .map_err(|_| "配置状态锁损坏".to_string())
}

/// 保存配置：收敛范围 → 落盘 → 更新内存（落盘成功才更新，避免 UI 与磁盘不一致）。
/// 诊断开关实时生效：同步到 cursor_trace 的收集开关，设置页勾选后立即开始/停止记录。
#[tauri::command]
pub fn set_config(state: State<'_, ConfigState>, mut config: AppConfig) -> Result<(), String> {
    config.sanitize();
    state.write(&config)?;
    crate::cursor_trace::set_enabled(config.enable_diagnostics);
    let mut guard = state
        .config
        .lock()
        .map_err(|_| "配置状态锁损坏".to_string())?;
    *guard = config;
    Ok(())
}

/// 恢复默认配置并落盘（默认关闭诊断日志，同步收集开关）
#[tauri::command]
pub fn reset_config(state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    let config = AppConfig::default();
    state.write(&config)?;
    crate::cursor_trace::set_enabled(config.enable_diagnostics);
    let mut guard = state
        .config
        .lock()
        .map_err(|_| "配置状态锁损坏".to_string())?;
    *guard = config.clone();
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_clamps_out_of_range_values() {
        let mut c = AppConfig {
            ui_font_size: 100,
            terminal_font_size: 1,
            scrollback_lines: 10,
            connect_timeout_secs: 0,
            keepalive_secs: -5,
            cursor_style: "bogus".into(),
            suggest_mode: "bogus".into(),
            ..Default::default()
        };
        c.sanitize();
        assert_eq!(c.ui_font_size, 24);
        assert_eq!(c.terminal_font_size, 8);
        assert_eq!(c.scrollback_lines, 1_000);
        // 超时至少 1 秒，避免 0 导致立即失败
        assert_eq!(c.connect_timeout_secs, 1);
        // 保活下限是 -1（永久保持），比 -1 更小的值收敛到 -1
        assert_eq!(c.keepalive_secs, -1);
        c.keepalive_secs = 99999;
        c.sanitize();
        // 上限 3600 秒（60 分钟）：再长已经失去「短于 NAT 回收时间」的意义
        assert_eq!(c.keepalive_secs, 3600);
        assert_eq!(c.cursor_style, "bar");
        assert_eq!(c.suggest_mode, "ghost");
    }

    #[test]
    fn sanitize_content_highlight_rules() {
        // 默认开启且无自定义规则：老配置缺字段时 serde default 自动补全
        let def = AppConfig::default();
        assert!(def.content_highlight);
        assert!(def.content_highlight_rules.is_empty());

        let mut c = AppConfig {
            content_highlight_rules: vec![
                ContentHighlightRule {
                    pattern: "  kube.*failed  ".into(),
                    color: "#FF4D4F".into(),
                },
                // 空正则与非法颜色都应被丢弃，防止手改 config.yaml 塞入脏数据
                ContentHighlightRule {
                    pattern: String::new(),
                    color: "#22d36b".into(),
                },
                // 非法颜色（既非 #rrggbb 也非色板名）同样丢弃
                ContentHighlightRule {
                    pattern: "token".into(),
                    color: "rgb(1,2,3)".into(),
                },
                ContentHighlightRule {
                    pattern: "\ttimeout  ".into(),
                    color: "BLUE".into(),
                },
                // 不在色板白名单内的名字同样丢弃（前端无法解析成主题色）
                ContentHighlightRule {
                    pattern: "foo".into(),
                    color: "chartreuse".into(),
                },
            ],
            ..Default::default()
        };
        c.sanitize();
        assert_eq!(c.content_highlight_rules.len(), 2);
        // 正则去首尾空白、颜色统一小写
        assert_eq!(c.content_highlight_rules[0].pattern, "kube.*failed");
        assert_eq!(c.content_highlight_rules[0].color, "#ff4d4f");
        assert_eq!(c.content_highlight_rules[1].pattern, "timeout");
        assert_eq!(c.content_highlight_rules[1].color, "blue");
    }

    #[test]
    fn commented_yaml_round_trips_content_highlight_rules() {
        let cfg = AppConfig {
            content_highlight_rules: vec![ContentHighlightRule {
                pattern: "kube.*failed".into(),
                color: "#ff4d4f".into(),
            }],
            ..Default::default()
        };
        let text = cfg.to_commented_yaml();
        assert!(text.contains("contentHighlight: true"));
        // 生成的块列表必须能被 serde_yaml 原样读回（注释与缩进不破坏结构）
        let parsed: AppConfig = serde_yaml::from_str(&text).unwrap();
        assert_eq!(parsed.content_highlight, cfg.content_highlight);
        assert_eq!(parsed.content_highlight_rules, cfg.content_highlight_rules);
    }

    #[test]
    fn parse_config_migrates_legacy_keepalive_minutes() {
        // 旧键按分钟记录，迁移后换算成秒
        let (c, migrated) = parse_config_yaml("keepaliveMinutes: 2\n").expect("YAML 应可解析");
        assert!(migrated);
        assert_eq!(c.keepalive_secs, 120);

        // -1 是「永久保持」的哨兵值，不参与 ×60 换算
        let (c, migrated) = parse_config_yaml("keepaliveMinutes: -1\n").expect("YAML 应可解析");
        assert!(migrated);
        assert_eq!(c.keepalive_secs, -1);

        // 新键已存在时以新键为准，旧键不再覆盖
        let (c, migrated) =
            parse_config_yaml("keepaliveMinutes: 2\nkeepaliveSecs: 30\n").expect("YAML 应可解析");
        assert!(!migrated);
        assert_eq!(c.keepalive_secs, 30);
    }

    #[test]
    fn sanitize_migrates_legacy_open_settings() {
        // 旧默认 Ctrl+, 整串命中 → 迁移为 Alt+,（Windows 上 Ctrl+, 常被输入法抢占）
        let mut c = AppConfig::default();
        c.shortcuts.open_settings = "Ctrl+,".into();
        c.sanitize();
        assert_eq!(c.shortcuts.open_settings, "Alt+,");

        // 用户自定义过的组合原样保留，不被迁移覆盖
        let mut custom = AppConfig::default();
        custom.shortcuts.open_settings = "Ctrl+,,Ctrl+Shift+,".into();
        custom.sanitize();
        assert_eq!(custom.shortcuts.open_settings, "Ctrl+,,Ctrl+Shift+,");
    }

    #[test]
    fn sanitize_migrates_legacy_tab_shortcuts() {
        // 两代旧默认值整串命中 → 迁移为「主标签 Ctrl+Tab / 子标签 Ctrl+Right、Ctrl+Left」
        for (legacy_next, legacy_prev) in [
            ("Ctrl+Tab,Ctrl+PgDn", "Ctrl+Shift+Tab,Ctrl+PgUp"),
            ("Ctrl+PgDn", "Ctrl+PgUp"),
        ] {
            let mut c = AppConfig::default();
            c.shortcuts.next_tab = legacy_next.into();
            c.shortcuts.prev_tab = legacy_prev.into();
            c.sanitize();
            assert_eq!(c.shortcuts.next_tab, "Ctrl+Right");
            assert_eq!(c.shortcuts.prev_tab, "Ctrl+Left");
        }
        let def = AppConfig::default();
        assert_eq!(def.shortcuts.next_main_tab, "Ctrl+Tab");
        assert_eq!(def.shortcuts.prev_main_tab, "Ctrl+Shift+Tab");

        // 用户自定义过的组合（哪怕含 Ctrl+Tab）原样保留，靠设置页冲突提示兜底
        let mut custom = AppConfig::default();
        custom.shortcuts.next_tab = "Ctrl+Tab,Alt+1".into();
        custom.sanitize();
        assert_eq!(custom.shortcuts.next_tab, "Ctrl+Tab,Alt+1");
    }

    #[test]
    fn sanitize_ai_config_keeps_empty_base_url_and_clamps() {
        // 空地址保持为空（由用户手动填写）；空模型回落默认；温度与 token 收敛到安全范围
        let mut c = AppConfig {
            ai: AiConfig {
                base_url: "   ".into(),
                model: String::new(),
                temperature: 9.0,
                max_tokens: 1_000_000,
                commit_format: String::new(),
                commit_issue: String::new(),
            },
            ..Default::default()
        };
        c.sanitize();
        assert!(c.ai.base_url.is_empty());
        assert!(c.ai.model.is_empty());
        assert_eq!(c.ai.temperature, 2.0);
        assert_eq!(c.ai.max_tokens, 32_768);

        // NaN 温度不能进入请求体；超长地址视为误填清空
        c.ai.temperature = f32::NAN;
        c.ai.base_url = "x".repeat(1025);
        c.sanitize();
        assert!(c.ai.temperature.is_finite());
        assert!(c.ai.base_url.is_empty());

        // 提交信息格式：首尾空白去掉，整串空白回落默认 `{msg}`；功能号同样去空白
        c.ai.commit_format = "   ".into();
        c.ai.commit_issue = "  ABC-123  ".into();
        c.sanitize();
        assert_eq!(c.ai.commit_format, "{msg}");
        assert_eq!(c.ai.commit_issue, "ABC-123");
    }

    #[test]
    fn partial_yaml_fills_defaults() {
        // 只写主题字段：其余字段应自动补默认值（serde default）
        let cfg: AppConfig = serde_yaml::from_str("theme: latte\n").unwrap();
        assert_eq!(cfg.theme, "latte");
        assert_eq!(cfg.terminal_font_size, 14);
        assert_eq!(cfg.shortcuts.command_palette, "Ctrl+Shift+P");
        assert!(
            cfg.warn_root,
            "root 预警默认开启，旧配置缺字段时应补默认值 true"
        );
        assert_eq!(cfg.suggest_mode, "ghost");
        // 旧 config.yaml 缺外部搜索字段：自动补默认百度模板，右键菜单开箱可用
        assert_eq!(cfg.external_search_url, DEFAULT_EXTERNAL_SEARCH_URL);
    }

    #[test]
    fn sanitize_external_search_url() {
        // 去首尾空白后保留用户模板
        let mut c = AppConfig {
            external_search_url: "  https://example.com/s?q={q}  ".into(),
            ..AppConfig::default()
        };
        c.sanitize();
        assert_eq!(c.external_search_url, "https://example.com/s?q={q}");
        // 空串与超长（手改 config.yaml 误填）回落默认模板，避免右键菜单无可用地址
        c.external_search_url.clear();
        c.sanitize();
        assert_eq!(c.external_search_url, DEFAULT_EXTERNAL_SEARCH_URL);
        c.external_search_url = "x".repeat(2048);
        c.sanitize();
        assert_eq!(c.external_search_url, DEFAULT_EXTERNAL_SEARCH_URL);
    }

    #[test]
    fn commented_yaml_is_parseable() {
        // 生成的带注释模板必须仍能被反序列化（注释不破坏 YAML 结构），且值取自当前配置
        let cfg = AppConfig::default();
        let text = cfg.to_commented_yaml();
        assert!(text.contains("# 配色主题"));
        assert!(text.contains("terminalFontSize: 14"));
        // paste 默认值是多组合键，断言完整值（不要写死单组合，否则默认改动即误报）
        assert!(text.contains(&format!("  paste: \"{}\"", cfg.shortcuts.paste)));
        assert!(text.contains("shellEnhancement: false"));
        assert!(text.contains("suggestMode: \"ghost\""));
        assert!(text.contains("cdFuzzyMatch: false"));
        assert!(text.contains("warnRoot: true"));
        assert!(text.contains(&format!(
            "externalSearchUrl: \"{}\"",
            DEFAULT_EXTERNAL_SEARCH_URL
        )));
        assert!(text.contains("baseUrl: \"\""));
        assert!(text.contains(&format!("  aiMode: \"{}\"", cfg.shortcuts.ai_mode)));
        let back: AppConfig = serde_yaml::from_str(&text).unwrap();
        assert_eq!(back.theme, cfg.theme);
        assert_eq!(back.terminal_font_size, cfg.terminal_font_size);
        assert_eq!(back.shortcuts.paste, cfg.shortcuts.paste);
        assert_eq!(back.shortcuts.ai_mode, cfg.shortcuts.ai_mode);
        assert_eq!(back.warn_root, cfg.warn_root);
        assert_eq!(back.ai.base_url, cfg.ai.base_url);
        assert_eq!(back.ai.model, cfg.ai.model);
        assert_eq!(back.external_search_url, cfg.external_search_url);
    }

    #[test]
    fn quoted_scalar_escapes_special_chars() {
        // 空串与含引号/反斜杠的路径不应破坏 YAML
        let cfg = AppConfig {
            default_shell: "C:\\Program Files\\x\"y".into(),
            ..AppConfig::default()
        };
        let back: AppConfig = serde_yaml::from_str(&cfg.to_commented_yaml()).unwrap();
        assert_eq!(back.default_shell, cfg.default_shell);
    }

    #[test]
    fn migrate_db_file_renames_legacy_and_keeps_content() {
        // 进程内唯一临时目录，避免与其它用例相互干扰
        let dir = std::env::temp_dir().join(format!("mytermbuddy-db-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join(LEGACY_DB_FILE);
        let current = dir.join(DB_FILE);
        let _ = std::fs::remove_file(&current);
        std::fs::write(&legacy, b"sqlite-data").unwrap();

        assert!(migrate_db_file(&dir).unwrap());
        assert!(!legacy.exists());
        assert_eq!(std::fs::read(&current).unwrap(), b"sqlite-data".to_vec());

        // 新文件已存在时不改名，也不覆盖较新的数据
        std::fs::write(&current, b"new-data").unwrap();
        std::fs::write(&legacy, b"old-data").unwrap();
        assert!(!migrate_db_file(&dir).unwrap());
        assert_eq!(std::fs::read(&current).unwrap(), b"new-data".to_vec());

        let _ = std::fs::remove_file(&legacy);
        let _ = std::fs::remove_file(&current);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn clear_data_dir_moves_data_and_keeps_secrets() {
        // 版本不一致清空：业务数据（含旧版本标记与固定列表）进 backup，机密 / 日志原地保留
        let dir = std::env::temp_dir().join(format!("mytermbuddy-data-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(CONFIG_FILE), "theme: latte\n").unwrap();
        std::fs::write(dir.join(DB_FILE), b"db").unwrap();
        std::fs::write(dir.join(format!("{DB_FILE}-wal")), b"wal").unwrap();
        std::fs::write(dir.join(LEGACY_DB_FILE), b"legacy").unwrap();
        std::fs::write(dir.join(LEGACY_PINNED_FILE), "[]").unwrap();
        std::fs::write(dir.join(LEGACY_DATA_VERSION_FILE), "0.7.9\n").unwrap();
        std::fs::write(dir.join("secrets.bin"), b"cipher").unwrap();
        std::fs::write(dir.join("master.key"), [0u8; 32]).unwrap();
        std::fs::create_dir_all(dir.join("logs")).unwrap();

        // 自有目录：除保留项外全部清走（含旧版 data.version 与 pinned.json）
        assert_eq!(clear_data_dir(&dir, Some("0.7.9"), true).unwrap(), 6);
        assert!(!dir.join(CONFIG_FILE).exists());
        assert!(!dir.join(DB_FILE).exists());
        assert!(!dir.join(LEGACY_PINNED_FILE).exists());
        assert!(!dir.join(LEGACY_DATA_VERSION_FILE).exists());
        assert!(dir.join("secrets.bin").exists());
        assert!(dir.join("master.key").exists());
        assert!(dir.join("logs").exists());
        // 旧数据可回滚：备份目录里应能找到数据库、配置与旧版标记文件
        let backup = std::fs::read_dir(dir.join("backup"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(backup.join(DB_FILE).exists());
        assert!(backup.join(CONFIG_FILE).exists());
        assert!(backup.join(LEGACY_DATA_VERSION_FILE).exists());

        // 便携模式（数据目录 = 程序目录）：只清名单内的数据文件，别的东西一律不动
        let portable = dir.join("portable");
        std::fs::create_dir_all(&portable).unwrap();
        std::fs::write(portable.join(DB_FILE), b"db").unwrap();
        std::fs::write(portable.join(LEGACY_PINNED_FILE), "[]").unwrap();
        std::fs::write(portable.join("mtb.exe"), b"exe").unwrap();
        std::fs::write(portable.join("WebView2Loader.dll"), b"dll").unwrap();
        assert_eq!(clear_data_dir(&portable, None, false).unwrap(), 2);
        assert!(!portable.join(DB_FILE).exists());
        assert!(portable.join("mtb.exe").exists());
        assert!(portable.join("WebView2Loader.dll").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn data_version_roundtrip_via_user_version() {
        assert_eq!(encode_data_version("1.0.0").unwrap(), 1_000_000);
        assert_eq!(encode_data_version("0.11.0").unwrap(), 11_000);
        assert_eq!(encode_data_version("1.2.3-beta.1").unwrap(), 1_002_003);
        assert!(encode_data_version("garbage").is_err());
        assert!(encode_data_version("3000.0.0").is_err());
        assert_eq!(decode_data_version(0), None);
        assert_eq!(decode_data_version(-1), None);
        assert_eq!(decode_data_version(1_000_000).as_deref(), Some("1.0.0"));
        assert_eq!(decode_data_version(11_000).as_deref(), Some("0.11.0"));
        assert_eq!(decode_data_version(1_002_003).as_deref(), Some("1.2.3"));

        let dir = std::env::temp_dir().join(format!("mytermbuddy-data-version-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 无数据库 → None
        assert_eq!(read_data_version(&dir), None);
        // 数据库存在但 user_version 未写（0）→ None
        let conn = rusqlite::Connection::open(dir.join(DB_FILE)).unwrap();
        assert_eq!(read_data_version(&dir), None);
        // 写当前版本后可读回
        write_data_version(&conn).unwrap();
        drop(conn);
        assert_eq!(read_data_version(&dir).as_deref(), Some(APP_VERSION));
        // 写旧版本后可读回
        let conn = rusqlite::Connection::open(dir.join(DB_FILE)).unwrap();
        conn.pragma_update(None, "user_version", 11_000).unwrap();
        drop(conn);
        assert_eq!(read_data_version(&dir).as_deref(), Some("0.11.0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn data_version_compatible_only_keeps_same_major() {
        // 主版本相同：次版本与补丁差异都沿用数据
        assert!(data_version_compatible("0.8.3", "0.8.4"));
        assert!(data_version_compatible("1.2.0-beta.1", "1.2.0"));
        assert!(data_version_compatible("0.8.9", "0.9.0"));
        assert!(data_version_compatible("0.10.1", "0.11.0"));
        // 主版本变化：清空
        assert!(!data_version_compatible("0.9.0", "1.0.0"));
        assert!(!data_version_compatible("1.2.3", "2.0.0"));
        // 旧标记无法解析（例如旧版写的是纯数字）：按不兼容处理
        assert!(!data_version_compatible("1", "0.8.3"));
        assert!(!data_version_compatible("garbage", "0.8.3"));
    }
}
