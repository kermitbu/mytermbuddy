//! config —— 应用配置（config.yaml）读写（Phase 7）
//!
//! 职责：
//! - 启动时加载 YAML 配置，缺失/损坏则用默认值并补写一份可编辑模板；
//! - 提供 `get_config` / `set_config` / `reset_config` 三个 command，设置页据此读写；
//! - 对数值项做范围收敛（sanitize），避免手改 config.yaml 写出极端值拖垮终端。
//!
//! 路径优先级：
//! 1. 可执行程序同级 `config.yaml`（便携/绿色版，随包分发配置）；
//! 2. 用户目录 `~/.myterm/config.yaml`（默认；首次启动自动创建目录与文件）。
//!
//! 设计取舍：
//! - YAML 字段沿用 camelCase，与前端 TS 命名一致，IPC 无需字段名转换；
//! - 所有字段带 `#[serde(default)]`，用户只写关心的字段即可，升级后新增字段自动补默认值；
//! - 保存采用「写临时文件 + rename」，避免进程中断留下半截文件。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

/// 配置文件文件名（YAML）
const CONFIG_FILE: &str = "config.yaml";
/// 默认用户配置目录（`~/.myterm`）
const APP_DIR: &str = ".myterm";

/// 回滚行数默认值（与 terminal 模块的历史常量保持一致）
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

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
    /// 清屏（发送 Ctrl+L）
    pub clear_screen: String,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            command_palette: "Ctrl+Shift+P".into(),
            search: "Ctrl+Shift+F".into(),
            new_terminal: "Ctrl+Shift+T".into(),
            copy: "Ctrl+Shift+C".into(),
            paste: "Ctrl+Shift+V".into(),
            clear_screen: "Ctrl+Shift+K".into(),
        }
    }
}

/// 应用配置（config.yaml 的完整结构）
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    /// 主题 id（mocha / macchiato / frappe / latte / high-contrast）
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
    /// SSH 保活间隔（秒，0=禁用）
    pub keepalive_secs: u64,
    /// 「新建终端」默认 shell id（powershell / pwsh / cmd / gitbash）
    pub default_shell: String,
    /// 终端左侧显示绝对行号
    pub show_line_numbers: bool,
    /// 终端左侧显示每行到达时间
    pub show_timestamps: bool,
    /// 复制时去掉每行行尾空白（终端习惯）
    pub copy_trim_trailing: bool,
    /// 关闭仍在运行的会话 tab 时二次确认
    pub confirm_close_running: bool,
    /// 快捷键配置
    pub shortcuts: ShortcutConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: "mocha".into(),
            language: "zh-CN".into(),
            ui_font_size: 13,
            terminal_font_size: 14,
            cursor_style: "block".into(),
            cursor_blink: true,
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            connect_timeout_secs: 10,
            keepalive_secs: 30,
            default_shell: "powershell".into(),
            show_line_numbers: false,
            show_timestamps: false,
            copy_trim_trailing: true,
            confirm_close_running: true,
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
        self.keepalive_secs = self.keepalive_secs.min(600);
        if !matches!(self.cursor_style.as_str(), "block" | "bar" | "underline") {
            self.cursor_style = "block".into();
        }
    }
}

/// 配置状态：文件路径 + 内存中的当前配置
pub struct ConfigState {
    path: PathBuf,
    config: Mutex<AppConfig>,
}

/// 解析配置文件路径：
/// 1. 便携模式：可执行程序同级存在 `config.yaml` 时优先（绿色版可随包分发配置）；
/// 2. 默认：用户目录下 `~/.myterm/config.yaml`。
fn resolve_config_path(app: &AppHandle) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let portable = dir.join(CONFIG_FILE);
            if portable.is_file() {
                return portable;
            }
        }
    }
    app.path()
        .home_dir()
        .map(|home| home.join(APP_DIR).join(CONFIG_FILE))
        // home_dir 极端失败时退回当前工作目录，至少保证程序可运行
        .unwrap_or_else(|_| PathBuf::from(CONFIG_FILE))
}

impl ConfigState {
    /// 加载配置：文件缺失（首次启动）或解析失败 → 用默认值，并补写一份可编辑模板
    pub fn load(app: &AppHandle) -> Self {
        let path = resolve_config_path(app);
        let (mut config, need_write) = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_yaml::from_str::<AppConfig>(&text) {
                Ok(c) => (c, false),
                Err(e) => {
                    log::warn!("config: 解析 {} 失败，回退默认配置: {e}", path.display());
                    (AppConfig::default(), true)
                }
            },
            Err(_) => (AppConfig::default(), true),
        };
        config.sanitize();
        let state = Self {
            path,
            config: Mutex::new(config.clone()),
        };
        // 首次启动 / 损坏恢复：自动创建目录并写出 config.yaml（失败不阻断启动）
        if need_write {
            if let Err(e) = state.write(&config) {
                log::warn!("config: 初始写入失败（不影响本次运行）: {e}");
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

    /// 原子写：先写临时文件再 rename，避免留下半截 YAML
    fn write(&self, config: &AppConfig) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
        let text = serde_yaml::to_string(config)
            .map_err(|e| format!("序列化配置失败: {e}"))?;
        let tmp = self.path.with_extension("yaml.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("写入配置失败: {e}"))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("替换配置失败: {e}"))?;
        Ok(())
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

/// 保存配置：收敛范围 → 落盘 → 更新内存（落盘成功才更新，避免 UI 与磁盘不一致）
#[tauri::command]
pub fn set_config(state: State<'_, ConfigState>, mut config: AppConfig) -> Result<(), String> {
    config.sanitize();
    state.write(&config)?;
    let mut guard = state.config.lock().map_err(|_| "配置状态锁损坏".to_string())?;
    *guard = config;
    Ok(())
}

/// 恢复默认配置并落盘
#[tauri::command]
pub fn reset_config(state: State<'_, ConfigState>) -> Result<AppConfig, String> {
    let config = AppConfig::default();
    state.write(&config)?;
    let mut guard = state.config.lock().map_err(|_| "配置状态锁损坏".to_string())?;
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
            cursor_style: "bogus".into(),
            ..Default::default()
        };
        c.sanitize();
        assert_eq!(c.ui_font_size, 24);
        assert_eq!(c.terminal_font_size, 8);
        assert_eq!(c.scrollback_lines, 1_000);
        // 超时至少 1 秒，避免 0 导致立即失败
        assert_eq!(c.connect_timeout_secs, 1);
        assert_eq!(c.cursor_style, "block");
    }

    #[test]
    fn partial_yaml_fills_defaults() {
        // 只写主题字段：其余字段应自动补默认值（serde default）
        let cfg: AppConfig = serde_yaml::from_str("theme: latte\n").unwrap();
        assert_eq!(cfg.theme, "latte");
        assert_eq!(cfg.terminal_font_size, 14);
        assert_eq!(cfg.shortcuts.command_palette, "Ctrl+Shift+P");
    }

    #[test]
    fn yaml_roundtrip_keeps_fields() {
        // 默认配置 → YAML → 反序列化，字段应完全一致（camelCase 命名与嵌套 shortcuts 均覆盖）
        let cfg = AppConfig::default();
        let text = serde_yaml::to_string(&cfg).unwrap();
        let back: AppConfig = serde_yaml::from_str(&text).unwrap();
        assert_eq!(back.theme, cfg.theme);
        assert_eq!(back.terminal_font_size, cfg.terminal_font_size);
        assert_eq!(back.shortcuts.paste, cfg.shortcuts.paste);
        assert!(text.contains("terminalFontSize"), "YAML 键应为 camelCase");
    }
}
