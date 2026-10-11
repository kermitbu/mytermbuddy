//! MyTerm —— 主入口
//!
//! Phase 3 职责：在 Phase 2 的 tokio runtime 装配之上，接入终端业务模块：
//! `channel`（每 pane 独立 channel 对、容量 256、方向性丢弃策略）、
//! `terminal`（alacritty_terminal::Term 封装 + grid 游程快照 + 按键映射纯函数）、
//! `session`（本地 PTY 会话 + SessionRegistry + Tauri commands）。
//! 本文件只做装配（模块声明 + State 注入 + command 注册），业务逻辑不进本文件。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod channel;
mod session;
mod terminal;

use std::sync::Arc;
use tauri::Manager;
use tokio::runtime::Runtime;

fn main() {
    // 日志初始化（debug 构建 Debug+，release 仅 Warn+）
    #[cfg(debug_assertions)]
    env_logger::builder()
        .filter_level(log::LevelFilter::Debug)
        .init();
    #[cfg(not(debug_assertions))]
    env_logger::builder()
        .filter_level(log::LevelFilter::Warn)
        .init();

    // 全局唯一多线程 tokio runtime（Phase 2 引入），PTY/Term 后台任务共享
    let runtime = Arc::new(Runtime::new().expect("failed to create tokio runtime"));

    tauri::Builder::default()
        .manage(runtime)
        .manage(session::SessionRegistry::new())
        .manage(session::SessionManager::new())
        .setup(|app| {
            // setup 阶段注入 AppHandle 并种子本地 shell 主机：此时 Tauri 已就绪，
            // 可安全克隆 handle 供后续事件推送；本地 shell 检测为同步调用，无阻塞风险。
            let handle = app.handle().clone();
            let manager = app.state::<session::SessionManager>();
            manager.set_app(handle);
            manager.seed_local_shells(&session::local::detect_local_shells());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            session::create_session,
            session::create_ssh_session,
            session::local::detect_local_shells,
            session::handle_input,
            session::write_session,
            session::resize_session,
            session::close_session,
            session::list_sessions,
            session::set_host_group,
            session::add_host,
            session::remove_host,
            session::create_broadcast,
            session::close_broadcast,
            session::broadcast_command,
            session::term_scroll,
            session::term_scroll_to,
            session::term_search_buffer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
