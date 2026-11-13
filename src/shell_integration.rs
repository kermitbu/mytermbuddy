//! Windows 资源管理器右键菜单集成。
//!
//! 只写当前用户注册表（HKCU），无需管理员权限：
//! - `Directory\shell\MyTerm`：在文件夹本身上右键，参数 `%1` 为目录路径；
//! - `Directory\Background\shell\MyTerm`：在文件夹空白处右键，参数 `%V` 为当前目录。
//!
//! 菜单项执行 `"<exe>" "<目录>"`，应用启动后由前端据此新建 tab 并切到该目录。

use std::process::Command;
use tauri::State;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 文件夹本体右键的注册表键（参数 %1 为该文件夹路径）
#[cfg(windows)]
const KEY_DIRECTORY: &str = r"HKCU\Software\Classes\Directory\shell\MyTerm";
/// 目录空白处右键的注册表键
#[cfg(windows)]
const KEY_BACKGROUND: &str = r"HKCU\Software\Classes\Directory\Background\shell\MyTerm";

/// 首次启动携带的目录参数：setup 阶段存入，前端挂载后调用 take_open_directory 取走
pub struct PendingOpenDirectory(pub std::sync::Mutex<Option<String>>);

impl PendingOpenDirectory {
    pub fn new(dir: Option<String>) -> Self {
        Self(std::sync::Mutex::new(dir))
    }
}

/// 从命令行参数中提取第一个「确实存在的目录」参数。
///
/// 右键菜单会把目录作为唯一参数传入；跳过选项参数（以 `-` 开头），
/// 避免把 dev 模式或未来命令行参数误判成目录。
pub fn directory_arg(args: &[String]) -> Option<String> {
    args.iter()
        .skip(1)
        .find(|a| !a.starts_with('-') && std::path::Path::new(a.as_str()).is_dir())
        .cloned()
}

/// 调用 reg.exe 执行注册表操作，失败时把 stderr 返回给前端便于提示
#[cfg(windows)]
fn run_reg(args: &[&str]) -> Result<(), String> {
    let out = Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("无法执行 reg: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
}

/// 查询右键菜单是否已注册（以目录键是否存在为准）
#[tauri::command]
pub fn shell_integration_status() -> Result<bool, String> {
    #[cfg(windows)]
    {
        // reg query 成功即键存在；失败一般代表未注册（含键不存在/权限异常）
        let ok = Command::new("reg")
            .args(["query", KEY_DIRECTORY])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        Ok(ok)
    }
    #[cfg(not(windows))]
    {
        Ok(false)
    }
}

/// 启用/禁用资源管理器右键菜单（写当前用户注册表，幂等）
#[tauri::command]
pub fn set_shell_integration(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        if !enabled {
            // 键不存在时 reg delete 会报错：忽略即可，保证重复关闭不报异常
            let _ = run_reg(&["delete", KEY_DIRECTORY, "/f"]);
            let _ = run_reg(&["delete", KEY_BACKGROUND, "/f"]);
            return Ok(());
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("获取程序路径失败: {e}"))?
            .display()
            .to_string();
        // 目录项与背景项分别用 %1 / %V 作为目标路径；菜单文字统一为「在此目录打开 MyTerm」
        for (key, arg, label) in [
            (KEY_DIRECTORY, "%1", "在此目录打开 MyTerm"),
            (KEY_BACKGROUND, "%V", "在此目录打开 MyTerm"),
        ] {
            let command_value = format!("\"{exe}\" \"{arg}\"");
            run_reg(&["add", key, "/ve", "/d", label, "/f"])?;
            run_reg(&["add", key, "/v", "Icon", "/d", exe.as_str(), "/f"])?;
            let command_key = format!("{key}\\command");
            run_reg(&["add", &command_key, "/ve", "/d", &command_value, "/f"])?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("资源管理器右键集成仅支持 Windows".into())
    }
}

/// 前端挂载后取走首次启动携带的目录（只取一次，避免重复打开 tab）
#[tauri::command]
pub fn take_open_directory(state: State<'_, PendingOpenDirectory>) -> Option<String> {
    state.0.lock().ok().and_then(|mut v| v.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_arg_skips_flags_and_nonexistent_paths() {
        let args = vec![
            "myterm.exe".to_string(),
            "--dev".to_string(),
            "D:\\definitely-not-exist-xyz".to_string(),
            ".".to_string(),
        ];
        // "." 一定是存在目录；前面的选项与不存在路径都应被跳过
        assert_eq!(directory_arg(&args), Some(".".to_string()));
    }
}
