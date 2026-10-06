//! MyTerm —— 主入口
//!
//! Phase 2 职责：Tauri 空壳 + 窗口启动 + tokio runtime 装配（Arc<Runtime> 注入 Tauri State）。
//! 本阶段 runtime 无实际消费者；Phase 3 起 command 通过 `tauri::State<Arc<Runtime>>`
//! 取用并 spawn PTY / 终端读写任务。业务逻辑按规范放独立 module，不进本文件。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;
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

    // Phase 2：多线程 tokio runtime 全局唯一实例。
    // Arc 包一层满足 Tauri managed state 的 Send + Sync + 'static 要求，
    // 后续所有异步任务共享该 runtime，避免各模块自建 runtime 开销。
    let runtime = Arc::new(Runtime::new().expect("failed to create tokio runtime"));

    tauri::Builder::default()
        .manage(runtime)
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
