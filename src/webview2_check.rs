//! 启动前检测 Microsoft Edge WebView2 运行时是否安装。
//!
//! 背景：Tauri 的窗口完全依赖 WebView2。老系统（如 Win10 1809）或离线机器上若未安装
//! 运行时而直接双击 exe，WebView2 初始化会失败；GUI 进程没有控制台，用户只能看到
//! 程序「闪一下就没了」，无从判断原因。这里在创建任何窗口之前先查注册表，缺失时弹
//! 原生 MessageBox 并可直接打开官方下载页，给出明确反馈。

/// 启动前兜底检查：未安装 WebView2 时提示安装，然后退出。
/// 非 Windows 平台无需检查（编译为空实现）。
#[cfg(windows)]
pub fn ensure_runtime_or_exit() {
    if runtime_version().is_some() {
        return;
    }
    // 用户选择「是」才打开下载页；无论是否打开，当前进程都无法继续
    if prompt_install() {
        open_download_page();
    }
    std::process::exit(1);
}

#[cfg(not(windows))]
pub fn ensure_runtime_or_exit() {}

/// 读取 WebView2 运行时版本；未安装或版本为占位值（空 / 0.0.0.0）时返回 None。
///
/// WebView2 由 EdgeUpdate 安装，客户端 GUID 固定；x64 系统可能落在 WOW6432Node，
/// 也支持当前用户级安装，三处都查一遍以覆盖不同安装方式。
#[cfg(windows)]
fn runtime_version() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let candidates = [
        (
            HKEY_LOCAL_MACHINE,
            format!(r"SOFTWARE\WOW6432Node\{CLIENT}"),
        ),
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\{CLIENT}")),
        (HKEY_CURRENT_USER, format!(r"Software\{CLIENT}")),
    ];
    candidates
        .into_iter()
        .find_map(|(root, key)| read_pv(root, &key))
}

/// 读取指定注册表项下的字符串值 `pv`（WebView2 版本号）。
#[cfg(windows)]
fn read_pv(root: windows::Win32::System::Registry::HKEY, subkey: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};

    let sub = to_wide(subkey);
    let name = to_wide("pv");
    let mut buf = [0u16; 128];
    let mut bytes = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let chars = (bytes as usize / 2).min(buf.len());
    let version = String::from_utf16_lossy(&buf[..chars]);
    let version = version.trim_end_matches('\0').trim();
    if version.is_empty() || version == "0.0.0.0" {
        None
    } else {
        Some(version.to_string())
    }
}

/// 原生提示框：询问是否打开下载页，返回用户是否选择「是」。
#[cfg(windows)]
fn prompt_install() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONWARNING, MB_YESNO};

    let text = to_wide(
        "未检测到 Microsoft Edge WebView2 运行时，MyTermBuddy 无法启动。\n\n\
         是否现在打开官方下载页面安装？安装完成后请重新启动 MyTermBuddy。",
    );
    let caption = to_wide("MyTermBuddy");
    let result = unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_ICONWARNING | MB_YESNO,
        )
    };
    result == IDYES
}

/// 用系统默认浏览器打开 WebView2 官方下载页（Evergreen Bootstrapper）。
#[cfg(windows)]
fn open_download_page() {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    const URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
    let operation = to_wide("open");
    let url = to_wide(URL);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(url.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Rust 字符串转 UTF-16（带结尾 NUL），供 Win32 `PCWSTR` 使用。
#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
