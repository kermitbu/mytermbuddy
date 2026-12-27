//! MyTermBuddy —— 主入口
//!
//! 职责：在 tokio runtime 装配之上，接入终端业务模块：
//! `channel`（每 pane 独立 channel 对、容量 256、方向性丢弃策略）、
//! `terminal`（alacritty_terminal::Term 封装 + grid 游程快照 + 按键映射纯函数）、
//! `session`（本地 PTY 会话 + SessionRegistry + Tauri commands）。
//! 本文件只做装配（模块声明 + State 注入 + command 注册），业务逻辑不进本文件。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod channel;
mod clipboard;
mod completion;
mod config;
mod cursor_trace;
mod db;
mod dir_compare;
mod feedback;
mod git_ai;
mod history;
mod hosts;
mod key_manager;
mod layout;
mod local_fs;
mod monitor;
mod password_prompt;
mod pinned;
mod quick_commands;
mod secrets;
mod session;
mod sftp;
mod sftp_endpoint;
mod shell_integration;
mod skills;
mod terminal;
mod update;
mod webview2_check;

use std::sync::Arc;
use tauri::{Emitter, Manager};
use tokio::runtime::Runtime;

fn main() {
    // 启动前兜底：未安装 WebView2 运行时直接提示并退出。
    // 否则窗口创建会失败，而 GUI 进程无控制台，用户只能看到程序「闪一下消失」。
    webview2_check::ensure_runtime_or_exit();

    // 日志初始化（debug 构建 Debug+，release 仅 Warn+）
    #[cfg(debug_assertions)]
    env_logger::builder()
        .filter_level(log::LevelFilter::Debug)
        .init();
    #[cfg(not(debug_assertions))]
    env_logger::builder()
        .filter_level(log::LevelFilter::Warn)
        .init();

    // reqwest 启用了 rustls-no-provider：必须在创建 Client 前装好进程级加密后端，
    // 否则 Client::builder().build() 直接 panic，异步命令永不返回（前端表现为一直
    // "正在检查…"直到超时）。选 ring 与 russh 保持一致，避开 aws-lc-rs 的 NASM 依赖；
    // 若已被其它组件安装过会返回 Err，忽略即可。
    #[allow(deprecated)] // ring provider 仅提示不支持后量子算法，本项目有意沿用
    let _ = rustls::crypto::ring::default_provider().install_default();

    // 全局唯一多线程 tokio runtime，PTY/Term 后台任务共享。
    // 启动优化：`Runtime::new()` 默认按 CPU 核数创建十几个 OS 线程，属冷启动固定开销；
    // 本项目重活（PTY 读、shell 深度探测）都在 spawn_blocking 池，异步 worker 固定 4 个足够。
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("failed to create tokio runtime"),
    );

    tauri::Builder::default()
        // 临时诊断：记录主窗口的尺寸/缩放变化，用于定位「双击最大化先超出屏幕再回缩」。
        // 写入诊断黑匣子（cursor-trace.log），与前端日志同一时间线。
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            // Linux 任务栏/坞图标：窗口首次完成映射（Resized/Focused）后把应用图标写入
            // _NET_WM_ICON。deepin 等定制 GTK 的 gtk_window_set_icon 不会同步该属性，
            // 开发模式又没有 .desktop 文件可用，否则任务栏会显示默认占位图标。
            #[cfg(target_os = "linux")]
            {
                static ICON_SET: std::sync::atomic::AtomicBool =
                    std::sync::atomic::AtomicBool::new(false);
                if matches!(
                    event,
                    tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(_)
                ) && !ICON_SET.swap(true, std::sync::atomic::Ordering::Relaxed)
                {
                    set_x11_window_icon(window);
                }
            }
            match event {
                tauri::WindowEvent::Resized(size) => {
                    let scale = window.scale_factor().unwrap_or(1.0);
                    let maxed = window.is_maximized().unwrap_or(false);
                    cursor_trace::log(
                        "rust",
                        format!(
                            "WIN_RESIZED w={} h={} scale={scale:.2} max={maxed}",
                            size.width, size.height
                        ),
                    );
                }
                tauri::WindowEvent::ScaleFactorChanged {
                    scale_factor,
                    new_inner_size,
                    ..
                } => {
                    cursor_trace::log(
                        "rust",
                        format!(
                            "WIN_SCALE factor={scale_factor:.2} inner={}x{}",
                            new_inner_size.width, new_inner_size.height
                        ),
                    );
                    // 跨缩放倍率的显示器换屏（如 125% → 200%）后，WebView2 的内容区域可能
                    // 仍按旧 scale 计算边界：网页只渲染在窗口左上角一部分（200% 时正好一半
                    // 宽高），其余露出空底色，观感即「设置/主题等页面居左、只占一半宽度」。
                    // 等 DPI 切换稳定后用 1px 微调触发一次 WM_SIZE，强制 wry 按新 scale
                    // 重算 webview bounds；最大化/全屏时不干预，避免扰动系统管理的布局。
                    let win = window.clone();
                    let size = *new_inner_size;
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(80));
                        if win.is_maximized().unwrap_or(false)
                            || win.is_fullscreen().unwrap_or(false)
                        {
                            return;
                        }
                        let _ = win.set_size(tauri::PhysicalSize::new(size.width, size.height + 1));
                        std::thread::sleep(std::time::Duration::from_millis(80));
                        let _ = win.set_size(tauri::PhysicalSize::new(size.width, size.height));
                        cursor_trace::log(
                            "rust",
                            format!("WIN_SCALE_NUDGE {}x{}", size.width, size.height),
                        );
                    });
                }
                _ => {}
            }
        })
        // 单实例必须最先注册：资源管理器右键再次唤起时，把目录参数转交已运行实例，
        // 避免弹出第二个窗口（首次启动的目录参数走下面的 PendingOpenDirectory）
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
            if let Some(dir) = shell_integration::directory_arg(&argv) {
                let _ = app.emit("open-directory", dir);
            }
        }))
        .manage(runtime)
        // 剪贴板插件：终端粘贴/复制走系统原生剪贴板（无 WebView 网页权限弹窗）
        .plugin(tauri_plugin_clipboard_manager::init())
        // 原生文件选择弹窗：设置页选择 X Server 可执行文件
        .plugin(tauri_plugin_dialog::init())
        // 用系统默认浏览器打开外部链接（X11 安装指引里的官方下载页）
        .plugin(tauri_plugin_opener::init())
        .manage(session::SessionRegistry::new())
        .manage(session::SessionManager::new())
        // 「编辑中」远程文件的自动同步任务注册表（文件管理右键编辑入口）
        .manage(sftp::EditWatchRegistry::new())
        // 文件穿梭任务注册表：下发取消/冲突决策，任务结束自摘除
        .manage(dir_compare::DirCompareRegistry::new())
        // 本机 X Server 生命周期（X11 转发需要时按需拉起用户已安装的 VcXsrv，进程退出时 Drop 回收）
        .manage(session::ssh::XServerManager::new())
        .manage(shell_integration::PendingOpenDirectory::new(
            shell_integration::directory_arg(&std::env::args().collect::<Vec<_>>()),
        ))
        .setup(|app| {
            // 启动耗时埋点：dev 控制台可见，开启「诊断日志」时同时写入 cursor-trace.log；
            // setup 在主线程同步执行，这些数字直接反映窗口显示前的阻塞成本
            let boot = std::time::Instant::now();
            let boot_log = |label: &str| {
                let ms = boot.elapsed().as_millis();
                log::debug!("boot: {label} +{ms}ms");
                cursor_trace::log("boot", format!("{label} +{ms}ms"));
            };
            // 诊断日志：启动时即创建/清空 cursor-trace.log 并实时追加，
            // 用户随时能在数据目录找到文件，不依赖任何导出动作。
            cursor_trace::init(app.handle());
            boot_log("trace-init");
            // 窗口尺寸收敛：无边框窗口若比屏幕工作区还高，最大化时高度反而会变小，
            // 观感就是「先超出屏幕、再缩回一点」。按当前显示器工作区夹取（留 60px 余量），
            // 保证还原态完整可见，且最大化时宽高都单调变大。此时窗口尚未显示，无闪烁。
            if let Some(window) = app.get_webview_window("main") {
                if let (Ok(Some(monitor)), Ok(size)) =
                    (window.current_monitor(), window.inner_size())
                {
                    let work = monitor.work_area().size;
                    let (max_w, max_h) = (
                        work.width.saturating_sub(60),
                        work.height.saturating_sub(60),
                    );
                    if size.width > max_w || size.height > max_h {
                        let w = size.width.min(max_w);
                        let h = size.height.min(max_h);
                        let _ = window.set_size(tauri::PhysicalSize::new(w, h));
                        let _ = window.center();
                        cursor_trace::log(
                            "rust",
                            format!("WIN_CLAMP {w}x{h} work={}x{}", work.width, work.height),
                        );
                    }
                }
            }
            // setup 阶段注入 AppHandle 并种子本地 shell 主机：此时 Tauri 已就绪，
            // 可安全克隆 handle 供后续事件推送。setup 在主线程同步执行、返回前窗口不显示，
            // 故这里只允许纯内存 / 少量文件读取，外部进程探测一律放到后台任务。
            let handle = app.handle().clone();
            let rt = app.state::<Arc<Runtime>>().inner().clone();
            // 清理上次运行遗留的远程编辑工作副本：递归删目录可能很慢，放阻塞池，
            // 不占用 setup 主线程（窗口显示前的时间）
            let cleanup_app = app.handle().clone();
            rt.spawn_blocking(move || sftp::cleanup_edit_copies(&cleanup_app));
            boot_log("cleanup-scheduled");
            // 数据版本校验：应用 x/y 变化（含旧版本无标记）就清空主机/历史/快速命令/固定/配置，
            // 仅保留 secrets 目录里的密码、SSH 私钥与 known_hosts；必须在加载配置、打开数据库之前执行
            config::reset_data_if_outdated(app.handle());
            boot_log("data-reset");
            // 加载 config.yaml（主题/字号/回滚/快捷键等），供设置页与各 command 读取。
            // 放在 setup 内注册 State，是因为配置路径解析依赖 AppHandle（获取用户主目录）。
            let config_state = config::ConfigState::load(app.handle());
            boot_log("config-load");
            // 诊断日志收集开关：以 config.yaml 的 enableDiagnostics 为准（默认关闭）。
            // 此前启动早期的 WIN_CLAMP 等埋点在关闭状态下会被丢弃（预期行为）。
            cursor_trace::set_enabled(config_state.enable_diagnostics());
            // 窗口底色由 tauri.conf.json 静态固化，这里按 config.yaml 的主题同步一次：
            // WebviewWindow 会同时改 window 层与 webview 层，浅色主题启动不再先闪默认深色。
            let boot_hex = config::boot_background_color(&config_state.theme_id());
            if let Some(window) = app.get_webview_window("main") {
                match boot_hex.parse::<tauri::utils::config::Color>() {
                    Ok(color) => {
                        if let Err(e) = window.set_background_color(Some(color)) {
                            log::warn!("设置启动底色失败（不影响运行）: {e}");
                        }
                    }
                    Err(e) => log::warn!("启动底色解析失败（不影响运行）: {e}"),
                }
            }
            app.manage(config_state);
            // 数据文件统一为 mytermbuddy.db：打开任何连接前把已有的 history.db 整体改名，
            // command_history / hosts 等表与数据完整保留
            config::migrate_database_file(app.handle());
            // 一个 mytermbuddy.db 由四个模块共用：统一打开一次连接后注入，
            // 省掉启动期重复打开文件与重复建表；磁盘不可用时整体降级为内存库
            let shared_db = {
                let opened = db::Db::open(app.handle()).unwrap_or_else(|e| {
                    log::warn!("db: {e}，改用内存数据库");
                    db::Db::in_memory().expect("内存数据库初始化失败")
                });
                std::sync::Arc::new(opened)
            };
            boot_log("db-open");
            // 命令历史与主机配置共用 mytermbuddy.db（一个文件、多张表）；建表失败时降级为内存库
            let history_state =
                history::HistoryState::load(shared_db.clone()).unwrap_or_else(|e| {
                    log::warn!("history: {e}，改用内存数据库");
                    history::HistoryState::in_memory().expect("内存数据库初始化失败")
                });
            app.manage(history_state);
            let host_state = hosts::HostState::load(shared_db.clone()).unwrap_or_else(|e| {
                log::warn!("hosts: {e}，改用内存数据库");
                hosts::HostState::in_memory().expect("内存数据库初始化失败")
            });
            app.manage(host_state);
            // 快速命令与历史/主机共用 mytermbuddy.db；磁盘不可用时降级内存库，不阻塞启动
            let quick_state = quick_commands::QuickCommandState::load(shared_db.clone())
                .unwrap_or_else(|e| {
                    log::warn!("quick_commands: {e}，改用内存数据库");
                    quick_commands::QuickCommandState::in_memory().expect("内存数据库初始化失败")
                });
            app.manage(quick_state);
            // 界面布局（dock 停靠侧 / 侧栏显隐与宽度 / 面板归属）同样落在 mytermbuddy.db
            let layout_state = layout::LayoutState::load(shared_db.clone()).unwrap_or_else(|e| {
                log::warn!("layout: {e}，改用内存数据库");
                layout::LayoutState::in_memory().expect("内存数据库初始化失败")
            });
            app.manage(layout_state);
            // 固定连接快照（pinned_connections 表）同样落在 mytermbuddy.db
            let pinned_state = pinned::PinnedState::load(shared_db.clone()).unwrap_or_else(|e| {
                log::warn!("pinned: {e}，改用内存数据库");
                pinned::PinnedState::in_memory().expect("固定连接内存数据库初始化失败")
            });
            app.manage(pinned_state);
            // 场景感知补全引擎：frecency 表与 history/hosts 共用 mytermbuddy.db，远程缓存/会话池懒初始化
            let completion_state = completion::CompletionState::load(shared_db.clone())
                .unwrap_or_else(|e| {
                    log::warn!("completion: {e}，改用内存数据库");
                    let mem_db =
                        std::sync::Arc::new(db::Db::in_memory().expect("内存数据库初始化失败"));
                    completion::CompletionState::load(mem_db).expect("补全引擎内存数据库初始化失败")
                });
            app.manage(completion_state);
            boot_log("db-schemas");
            let manager = app.state::<session::SessionManager>();
            manager.set_app(handle);
            // 快速 seed（PowerShell / CMD / pwsh / 标准路径 Git Bash）：纯 stat，零 spawn
            manager.seed_local_shells(&session::local::detect_local_shells());
            boot_log("shell-seed");
            // 旁路深度检测：搜索 Git Bash 非标路径 + 枚举 WSL 发行版，完成后再 seed 并推送 session-list。
            // 该检测会同步 spawn 进程（where/reg/wsl），必须走 tokio runtime 的 spawn_blocking 阻塞池
            // （第 6.2 节约束：禁止 std::thread::spawn 混着 tokio 任务），不占用 worker、不阻塞窗口显示。
            let deep_app = app.handle().clone();
            rt.spawn_blocking(move || {
                let deep = session::local::detect_local_shells_deep();
                if !deep.is_empty() {
                    let mgr = deep_app.state::<session::SessionManager>();
                    mgr.seed_local_shells_and_notify(&deep);
                }
            });
            // 后台自动探测本机 VcXsrv（仅 Windows）：命中则填入配置（仅当留空），供 X11 转发直接使用；
            // 未找到则配置保持空，真正启用 X11 时由前端弹安装指引。探测含环境变量/目录 stat，
            // 同样放 spawn_blocking，不阻塞窗口显示。
            #[cfg(target_os = "windows")]
            {
                let x11_app = app.handle().clone();
                rt.spawn_blocking(move || {
                    if let Some(path) = session::ssh::XServerManager::detect_vcxsrv_path(&x11_app) {
                        let cfg = x11_app.state::<config::ConfigState>();
                        cfg.fill_x11_xserver_path(&path.to_string_lossy());
                    }
                });
            }
            // 旁路自动检查更新：延迟执行、不阻塞启动；设置关闭或检查失败时静默，
            // 发现新版本通过 update-available 事件让前端弹窗提醒。
            update::spawn_startup_check(app.handle().clone(), &rt);
            boot_log("setup-done");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ai::ai_chat,
            ai::ai_test,
            git_ai::ai_git_commit_message,
            session::create_session,
            session::create_ssh_session,
            session::local::detect_local_shells,
            session::local::detect_local_shells_deep,
            session::local::enable_shell_enhancement,
            cursor_trace::trace_batch,
            cursor_trace::trace_event,
            cursor_trace::dump_cursor_trace,
            cursor_trace::cursor_trace_path,
            session::handle_input,
            session::write_session,
            session::resize_session,
            session::set_session_encoding,
            session::close_session,
            session::clear_session,
            session::list_sessions,
            session::session_cwd,
            session::set_host_group,
            session::add_host,
            session::remove_host,
            session::create_broadcast,
            session::close_broadcast,
            session::broadcast_command,
            session::term_scroll,
            session::term_scroll_to,
            session::term_search_buffer,
            session::session_export_text,
            session::term_fetch_lines,
            secrets::secret_kv_get,
            secrets::secret_kv_set,
            secrets::secret_kv_remove,
            secrets::secret_kv_list,
            config::get_data_dir,
            config::set_data_dir,
            secrets::credential_list,
            secrets::credential_create,
            secrets::credential_delete,
            secrets::credential_get,
            secrets::credential_export_json,
            secrets::credential_export_save,
            session::credential_fill_password,
            key_manager::key_generate,
            key_manager::key_import,
            key_manager::key_list,
            key_manager::key_get,
            key_manager::key_delete,
            key_manager::key_push,
            sftp::sftp_list,
            sftp::sftp_read,
            sftp::sftp_write,
            sftp::sftp_mkdir,
            sftp::sftp_remove,
            sftp::sftp_rename,
            sftp::sftp_cwd,
            sftp::sftp_path_exists,
            sftp::sftp_edit_open,
            sftp::sftp_edit_resolve,
            sftp::sftp_edit_close,
            sftp::sftp_edit_list,
            sftp_endpoint::sftp_prepare,
            sftp_endpoint::sftp_release,
            dir_compare::dir_compare_transfer_start,
            dir_compare::dir_compare_transfer_cancel,
            dir_compare::dir_compare_transfer_resolve,
            local_fs::local_cwd,
            local_fs::local_list,
            local_fs::local_drives,
            local_fs::local_read,
            local_fs::local_write,
            local_fs::local_mkdir,
            local_fs::local_remove,
            local_fs::local_rename,
            local_fs::local_path_exists,
            local_fs::local_open,
            local_fs::fuzzy_cd_candidates,
            local_fs::cd_dir_names,
            completion::completion_complete,
            completion::completion_record_usage,
            completion::completion_prefetch,
            monitor::monitor_snapshot,
            monitor::local_monitor_snapshot,
            shell_integration::shell_integration_status,
            shell_integration::set_shell_integration,
            shell_integration::take_open_directory,
            shell_integration::show_system_context_menu,
            shell_integration::show_open_with_dialog,
            config::get_config,
            config::set_config,
            config::reset_config,
            history::history_list,
            history::history_frequent,
            history::history_add,
            history::history_clear,
            history::history_remove,
            history::history_remove_many,
            hosts::host_list,
            hosts::host_save,
            hosts::host_remove,
            hosts::host_set_group,
            hosts::host_export_json,
            hosts::host_export_save,
            quick_commands::quick_command_list,
            quick_commands::quick_command_save,
            layout::get_ui_layout,
            layout::set_ui_layout,
            clipboard::read_clipboard_text,
            clipboard::write_clipboard_text,
            pinned::get_pinned_connections,
            pinned::set_pinned_connections,
            feedback::feedback_submit,
            feedback::feedback_capture,
            feedback::feedback_read_image,
            feedback::feedback_records,
            update::check_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// 将应用图标写入 Linux/X11 窗口的 `_NET_WM_ICON` 属性。
///
/// 部分桌面（如 deepin 的定制 GTK）中 `gtk_window_set_icon` 不会同步该属性，
/// 而开发模式没有 .desktop 文件供任务栏按 WM_CLASS 匹配，任务栏只能显示占位图标。
/// 这里按 ICCCM 规范直接写属性（宽高 + 每像素 0xAARRGGBB），供任务栏读取。
#[cfg(target_os = "linux")]
fn set_x11_window_icon(window: &tauri::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11_dl::xlib;

    // 只有 X11 后端有该属性；Wayland 下窗口图标由 .desktop 的 Icon 决定
    let Ok(window_handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Xlib(x11_window) = window_handle.as_raw() else {
        return;
    };
    if x11_window.window == 0 {
        return;
    }
    let Some(icon) = window.app_handle().default_window_icon() else {
        return;
    };
    let (width, height) = (icon.width(), icon.height());
    if width == 0 || height == 0 {
        return;
    }

    // ICCCM：前两个 CARDINAL 为宽高，其后为每个像素的 ARGB（Xlib 按 C long 读取 format=32 数据）
    let mut properties: Vec<u64> = Vec::with_capacity(2 + (width * height) as usize);
    properties.push(u64::from(width));
    properties.push(u64::from(height));
    properties.extend(icon.rgba().as_chunks::<4>().0.iter().map(|pixel| {
        (u64::from(pixel[3]) << 24)
            | (u64::from(pixel[0]) << 16)
            | (u64::from(pixel[1]) << 8)
            | u64::from(pixel[2])
    }));

    let Ok(xlib) = xlib::Xlib::open() else {
        return;
    };
    // Xlib 的错误处理器是进程级的：写属性期间临时忽略错误（窗口可能刚好销毁），
    // XSync 确认请求处理完再恢复，避免影响后续 GTK 的 X 错误处理。
    unsafe extern "C" fn ignore_x_error(
        _: *mut xlib::Display,
        _: *mut xlib::XErrorEvent,
    ) -> std::os::raw::c_int {
        0
    }
    unsafe {
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return;
        }
        let atom = (xlib.XInternAtom)(display, c"_NET_WM_ICON".as_ptr(), 0);
        if atom != 0 {
            const XA_CARDINAL: std::os::raw::c_ulong = 6;
            const PROP_MODE_REPLACE: std::os::raw::c_int = 0;
            let previous = (xlib.XSetErrorHandler)(Some(ignore_x_error));
            (xlib.XChangeProperty)(
                display,
                x11_window.window,
                atom,
                XA_CARDINAL,
                32,
                PROP_MODE_REPLACE,
                properties.as_ptr().cast(),
                properties.len() as std::os::raw::c_int,
            );
            (xlib.XSync)(display, 0);
            (xlib.XSetErrorHandler)(previous);
        }
        (xlib.XCloseDisplay)(display);
    }
}
