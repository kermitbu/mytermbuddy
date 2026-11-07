//! 系统剪贴板（桌面原生实现）
//!
//! 终端粘贴不走 WebView 的 `navigator.clipboard`：那会触发 Chromium 的
//! 「http://localhost:52173 想要查看复制到剪贴板的文本和图像」网页式权限弹窗。
//! 这里用 tauri-plugin-clipboard-manager 在 Rust 侧直接读写系统剪贴板，
//! 前端只通过 invoke 取文本，不再有任何网页权限确认。

use tauri_plugin_clipboard_manager::ClipboardExt;

/// 读取系统剪贴板纯文本；剪贴板为空或非文本内容时返回空串。
#[tauri::command]
pub fn read_clipboard_text(app: tauri::AppHandle) -> Result<String, String> {
    app.clipboard()
        .read_text()
        .map_err(|e| format!("读取剪贴板失败：{e}"))
}

/// 写入系统剪贴板纯文本（终端「复制选区」使用，避免依赖网页 clipboard 权限）。
#[tauri::command]
pub fn write_clipboard_text(app: tauri::AppHandle, text: String) -> Result<(), String> {
    app.clipboard()
        .write_text(text)
        .map_err(|e| format!("写入剪贴板失败：{e}"))
}
