//! Windows 资源管理器右键菜单集成，以及应用内弹出系统原生右键菜单。
//!
//! 注册集成只写当前用户注册表（HKCU），无需管理员权限：
//! - `Directory\shell\MyTermBuddy`：在文件夹本身上右键，参数 `%1` 为目录路径；
//! - `Directory\Background\shell\MyTermBuddy`：在文件夹空白处右键，参数 `%V` 为当前目录。
//!
//! 菜单项执行 `"<exe>" "<目录>"`，应用启动后由前端据此新建 tab 并切到该目录。
//! 应用内弹菜单由文件面板调用 `show_system_context_menu`：给定本地路径与屏幕坐标，
//! 借 Shell 的 `IContextMenu` 拿到与资源管理器一致的菜单并同步等待用户选择，
//! 选中项通过 `InvokeCommand` 执行（打开、复制路径、属性等由系统 / shell 扩展提供）。

#[cfg(windows)]
use std::process::Command;
use tauri::State;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 文件夹本体右键的注册表键（参数 %1 为该文件夹路径）
#[cfg(windows)]
const KEY_DIRECTORY: &str = r"HKCU\Software\Classes\Directory\shell\MyTermBuddy";
/// 目录空白处右键的注册表键
#[cfg(windows)]
const KEY_BACKGROUND: &str = r"HKCU\Software\Classes\Directory\Background\shell\MyTermBuddy";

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
/// 把右键传入的原始参数规范化成Windows 可判定的目录路径。
/// 注册表用 `"<exe>" "%V"`：不同 Windows 版本 / 目录形态下 `%V` 可能带多余引号、尾随空格
/// 或正斜杠（Git Bash 风格），直接 `Path::is_dir()` 会失败导致冷启动目录丢失。
/// 这里只做字符串规整（不去重、不解析相对路径），原样返回给前端用于建 tab。
fn normalize_directory_arg(raw: &str) -> String {
    let mut s = raw.trim().trim_matches('"').trim().to_string();
    // 文件资源管理器在部分场景把路径写成 file:///D:/... URI
    if let Some(rest) = s.strip_prefix("file:///") {
        // 按当前平台的分隔符还原：Windows 反斜杠，类 Unix 保持正斜杠
        s = rest.replace('/', std::path::MAIN_SEPARATOR_STR);
    }
    s
}

pub fn directory_arg(args: &[String]) -> Option<String> {
    args.iter().skip(1).find_map(|a| {
        if a.starts_with('-') {
            return None;
        }
        let normalized = normalize_directory_arg(a);
        if normalized.is_empty() || !std::path::Path::new(&normalized).is_dir() {
            return None;
        }
        Some(normalized)
    })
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
        // 目录项与背景项分别用 %1 / %V 作为目标路径；菜单文字统一为「在此目录打开 MyTermBuddy」
        for (key, arg, label) in [
            (KEY_DIRECTORY, "%1", "在此目录打开 MyTermBuddy"),
            (KEY_BACKGROUND, "%V", "在此目录打开 MyTermBuddy"),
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

/// 把文件面板路径规范化成 Windows Shell API 可解析的 Win32 反斜杠绝对路径。
///
/// 面板所有路径统一用 `/`（`normPath` 会把 `\` 替换），而 `std::path::Path::exists()`
/// 接受正斜杠、`SHParseDisplayName` 却可能返回 E_INVALIDARG（0x80070057）：
/// 这正是 Git Bash 会话下目录存在却弹不出菜单的典型表现。此外 Git Bash 的 `cd`
/// 参数可能留下 MSYS2 形态 `/c/...`，需先映射成 `C:/...` 再转反斜杠。
///
/// 纯字符串变换，不涉及 IO，便于单测覆盖盘符根、UNC、MSYS2 等形态。
#[cfg(any(windows, test))]
fn normalize_shell_path(raw: &str) -> String {
    let unified = raw.trim().replace('\\', "/");
    if let Some(rest) = unified.strip_prefix('/') {
        let bytes = rest.as_bytes();
        // MSYS2 盘符形态：`/c` 或 `/c/...` → `C:\` / `C:\...`
        if bytes.first().is_some_and(|c| c.is_ascii_alphabetic())
            && (bytes.len() == 1 || bytes[1] == b'/')
        {
            let drive = (bytes[0] as char).to_ascii_uppercase();
            return if bytes.len() == 1 {
                format!("{drive}:\\")
            } else {
                format!("{}:{}", drive, &rest[1..]).replace('/', "\\")
            };
        }
    }
    unified.replace('/', "\\")
}

/// 在应用内弹出 Windows 资源管理器的原生右键菜单（文件面板「系统右键菜单」入口）。
///
/// 参数：`path` 必须是本机存在的文件 / 目录绝对路径（仅本地会话可调用，SSH 远端路径无意义）；
/// `x` / `y` 是前端传来的 **CSS 像素** 坐标，相对 WebView 客户区左上角，内部按窗口缩放
/// 换算成物理像素后经 `ClientToScreen` 转成屏幕坐标。
///
/// 执行流程（全程同步阻塞，直到用户选中菜单项或点空白关闭）：
/// 1. `SHCreateItemFromParsingName` 把路径解析成 `IShellItem`；
/// 2. `IShellItem::BindToHandler(BHID_SFUIObject)` 取该对象的 `IContextMenu`；
/// 3. `CreatePopupMenu` + `QueryContextMenu` 让 shell 填充菜单项；
/// 4. `TrackPopupMenu(TPM_RETURNCMD)` 弹出并等待选择，返回被选命令 id（0 = 取消）；
/// 5. 用 `InvokeCommand` 执行该命令，`lpVerb` 按 shell 约定传 MAKEINTRESOURCEA(id - idcmdFirst)。
///
/// 为什么用 `BindToHandler` 而非 `SHGetDesktopFolder + GetUIObjectOf`：后者只返回文件系统
/// 的基础谓词（打开 / 剪切 / 删除等），会漏掉 `HKCU\Software\Classes\*\shell` 下注册的
/// 第三方静态谓词（如「用 VSCode 打开」「添加到压缩文件」「发送到」）；`IShellItem` 绑定
/// 走的是与资源管理器一致的命令提供链，实测能拿到完整菜单。
/// `QueryContextMenu` 传 `CMF_EXPLORE | CMF_CANRENAME`：前者带出「固定到快速访问 / 包含到库」
/// 等目录项，后者带出「重命名」。
///
/// 线程与 COM：`CoInitializeEx(APARTMENTTHREADED)` 在 Tauri 命令线程初始化 STA 单元，
/// Shell 的 COM 接口要求 STA；用 RAII guard 保证任何路径（含 `?` 提前返回）都配对
/// `CoUninitialize` / `DestroyMenu` / `CoTaskMemFree`，避免泄漏与菜单残留。
///
/// 非 Windows 平台直接返回错误，前端据会话类型与平台决定不渲染该菜单项。
#[tauri::command]
pub fn show_system_context_menu(
    path: String,
    x: i32,
    y: i32,
    window: tauri::Window,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::core::PCSTR;
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::{
            BHID_SFUIObject, IShellItem, SHCreateItemFromParsingName, CMF_CANRENAME, CMF_EXPLORE,
            CMINVOKECOMMANDINFO,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreatePopupMenu, DestroyMenu, TrackPopupMenu, SW_SHOWNORMAL, TPM_RETURNCMD,
        };

        let shell_path = normalize_shell_path(&path);
        if shell_path.is_empty() || !std::path::Path::new(&shell_path).exists() {
            return Err(format!(
                "路径不存在，无法打开系统菜单：{path} → {shell_path}"
            ));
        }

        /// COM 单元守卫：只有 CoInitializeEx 返回 S_OK 时才在本 guard 析构时配对反初始化；
        /// 返回 RPC_E_CHANGED_MODE（调用线程已是其它套间）时不能反初始化别人的单元。
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }

        /// 菜单守卫：确保错误路径也销毁弹出的菜单，避免菜单资源与句柄泄漏。
        /// IShellItem / IContextMenu 是 COM 引用计数对象，由 windows crate 的 RAII 自动释放，
        /// 无需手动 CoTaskMemFree（PIDL 已随 IShellItem 一起交给 shell 管理）。
        struct MenuGuard {
            hmenu: Option<windows::Win32::UI::WindowsAndMessaging::HMENU>,
        }
        impl Drop for MenuGuard {
            fn drop(&mut self) {
                if let Some(h) = self.hmenu.take() {
                    unsafe {
                        let _ = DestroyMenu(h);
                    }
                }
            }
        }

        unsafe {
            // Tauri 命令在线程池执行，每次调用的线程套间状态未知：显式初始化 STA。
            // S_FALSE 表示该线程已初始化为 STA，同样记下由本调用负责配对反初始化。
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if hr.is_err() {
                return Err(format!("初始化 COM 失败: {hr:?}"));
            }
            let _com = ComGuard(true);

            let hwnd = window
                .hwnd()
                .map_err(|e| format!("获取窗口句柄失败: {e}"))?;
            let scale = window.scale_factor().unwrap_or(1.0);
            // WebView 客户区 CSS 坐标 → 物理坐标 → 屏幕坐标（TrackPopupMenu 用屏幕坐标）
            let mut pt = POINT {
                x: ((x as f64) * scale).round() as i32,
                y: ((y as f64) * scale).round() as i32,
            };
            let _ = ClientToScreen(hwnd, &mut pt);

            let wide: Vec<u16> = shell_path
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let item: IShellItem =
                SHCreateItemFromParsingName(windows::core::PCWSTR(wide.as_ptr()), None)
                    .map_err(|e| format!("解析路径失败：{shell_path}（原始 {path}）: {e}"))?;
            let mut guard = MenuGuard { hmenu: None };

            // 走 IShellItem 的绑定链取 IContextMenu：与资源管理器一致，包含第三方静态谓词。
            let ctx: windows::Win32::UI::Shell::IContextMenu = item
                .BindToHandler(None, &BHID_SFUIObject)
                .map_err(|e| format!("获取系统菜单接口失败: {e}"))?;

            let hmenu = CreatePopupMenu().map_err(|e| format!("创建菜单失败: {e}"))?;
            guard.hmenu = Some(hmenu);
            ctx.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_EXPLORE | CMF_CANRENAME)
                .ok()
                .map_err(|e| format!("填充系统菜单失败: {e}"))?;

            // TPM_RETURNCMD：不自行分发命令，返回用户点击的 id 交由 InvokeCommand 执行。
            let cmd = TrackPopupMenu(hmenu, TPM_RETURNCMD, pt.x, pt.y, Some(0), hwnd, None);
            if cmd.0 <= 0 {
                return Ok(()); // 用户点了菜单外 / Esc，无操作
            }
            let info = CMINVOKECOMMANDINFO {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                fMask: 0,
                hwnd,
                // MAKEINTRESOURCEA：id 低 16 位按指针传递（verb = id - idcmdFirst）
                lpVerb: PCSTR::from_raw((cmd.0 - 1) as *const u8),
                lpParameters: PCSTR::null(),
                lpDirectory: PCSTR::null(),
                nShow: SW_SHOWNORMAL.0,
                dwHotKey: 0,
                hIcon: std::mem::zeroed(),
            };
            ctx.InvokeCommand(&info)
                .map_err(|e| format!("执行系统菜单命令失败: {e}"))?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, x, y, window);
        Err("系统右键菜单仅支持 Windows 本地文件".into())
    }
}

/// 前端挂载后取走首次启动携带的目录（只取一次，避免重复打开 tab）
#[tauri::command]
pub fn take_open_directory(state: State<'_, PendingOpenDirectory>) -> Option<String> {
    state.0.lock().ok().and_then(|mut v| v.take())
}

/// 弹出系统「打开方式」对话框（文件管理右键入口：默认程序无法识别的格式用它选软件打开）。
///
/// Windows 走 shell32 的 `SHOpenWithDialog`，与资源管理器「打开方式」完全一致：
/// 列出已安装应用 + 浏览本机程序；`OAIF_ALLOW_REGISTRATION` 允许勾选「始终使用此应用」
/// 注册默认关联（不传 `OAIF_REGISTER_DEFAULT`，绝不静默改默认），`OAIF_EXEC` 选完立即打开。
/// 对话框是模态的，命令线程阻塞等待直到用户关闭（与 show_system_context_menu 同模式）。
#[tauri::command]
pub fn show_open_with_dialog(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::{
            SHOpenWithDialog, OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO,
        };

        let shell_path = normalize_shell_path(&path);
        if shell_path.is_empty() || !std::path::Path::new(&shell_path).exists() {
            return Err(format!("路径不存在，无法打开：{path} → {shell_path}"));
        }

        /// COM 单元守卫：S_OK / S_FALSE 时在本 guard 析构时配对反初始化（同上函数）
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }

        unsafe {
            // Tauri 命令在线程池执行，线程套间状态未知：显式初始化 STA 并配对反初始化
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if hr.is_err() {
                return Err(format!("初始化 COM 失败: {hr:?}"));
            }
            let _com = ComGuard(true);

            let wide: Vec<u16> = shell_path
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let info = OPENASINFO {
                pcszFile: PCWSTR(wide.as_ptr()),
                // pcszClass 留空：按文件扩展名（而非 ProgID）确定候选应用列表
                pcszClass: PCWSTR::null(),
                oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
            };
            SHOpenWithDialog(None, &info).map_err(|e| format!("打开方式对话框失败: {e}"))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("「打开方式」仅支持 Windows 本地文件".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_arg_skips_flags_and_nonexistent_paths() {
        let args = vec![
            "mtb.exe".to_string(),
            "--dev".to_string(),
            "D:\\definitely-not-exist-xyz".to_string(),
            ".".to_string(),
        ];
        // "." 一定是存在目录；前面的选项与不存在路径都应被跳过
        assert_eq!(directory_arg(&args), Some(".".to_string()));
    }

    #[test]
    fn directory_arg_normalizes_quoted_and_uri_forms() {
        // 用当前工作目录（一定存在）构造「带引号」与「file:/// URI」形态，
        // 验证规范化后 is_dir() 能通过、返回值已去引号/反斜杠化。
        let cwd = std::env::current_dir()
            .expect("cwd")
            .to_string_lossy()
            .to_string();
        let forward = cwd.replace('\\', "/");
        let quoted = vec!["mtb.exe".to_string(), format!("\"{cwd}\"")];
        assert_eq!(directory_arg(&quoted), Some(cwd.clone()));
        let uri = vec!["mtb.exe".to_string(), format!("file:///{forward}")];
        assert_eq!(directory_arg(&uri), Some(cwd));
    }

    #[test]
    fn normalize_shell_path_converts_posix_and_msys_forms() {
        // 面板常规路径（正斜杠）→ 反斜杠，Shell API 才能稳定解析
        assert_eq!(
            normalize_shell_path("C:/Users/kermit/proj"),
            "C:\\Users\\kermit\\proj"
        );
        // Git Bash 的 MSYS2 盘符形态 → 标准盘符
        assert_eq!(normalize_shell_path("/c/Users/kermit"), "C:\\Users\\kermit");
        assert_eq!(normalize_shell_path("/d"), "D:\\");
        // 已规范化的路径幂等
        assert_eq!(
            normalize_shell_path("C:\\Users\\kermit"),
            "C:\\Users\\kermit"
        );
        // 非盘符的形态（如 UNC 前缀 /mnt）按普通路径转换，不误判为 MSYS2 盘符
        assert_eq!(normalize_shell_path("/mnt/c/Users"), "\\mnt\\c\\Users");
    }
}
