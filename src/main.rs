//! MyTerm —— 主入口
//!
//! Phase 1 职责：Tauri 空壳 + 窗口启动 + 加载 Vue 前端。
//! 零业务后端：没有 PTY、没有 Term、没有 Session、没有 tokio spawn。
//! Tokio runtime 在 Phase 2/3 才初始化。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Phase 1：初始化 env_logger（release 默认只 WARN+）
    #[cfg(debug_assertions)]
    env_logger::builder()
        .filter_level(log::LevelFilter::Debug)
        .init();
    #[cfg(not(debug_assertions))]
    env_logger::builder()
        .filter_level(log::LevelFilter::Warn)
        .init();

    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
