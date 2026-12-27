//! feedback —— 问题建议反馈（AtomGit Issue / 项目讨论）
//!
//! 前端「反馈与建议」页把用户输入提交到本项目在 AtomGit 的仓库：
//! - 缺陷（bug）→ POST /repos/{owner}/issues，带 `bug` 标签；截图（打开反馈页时自动截当前
//!   页面，另可多选本地图片，最多 6 张）先走 /img/upload 再逐张内嵌 Markdown；
//! - 需求（feature）→ POST /repos/{owner}/{repo}/discuss，按配置的分类名归类。
//!
//! 令牌与仓库坐标全部固化在构建产物里，前端页面不展示、不提供配置入口：
//! - 仓库坐标是下方常量；
//! - 令牌由 build.rs 在编译期从 `MYTERMBUDDY_ATOMGIT_TOKEN` 环境变量或仓库根目录
//!   `.atomgit-token`（已 gitignore）读取并注入，源码与日志里都不出现明文。
//!
//! 截图：Windows 用 xcap 抓当前窗口（WebView2 可完整截取）；Linux 走 X11 根窗口后按窗口
//! 位置裁剪（Wayland 下 XWayland 之外的窗口可能截不到，失败时提示手动截图）；macOS 暂不支持。

use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use reqwest::Client;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::secrets;

/// AtomGit OpenAPI 基址（与网页域不同，接口统一在 api. 子域）
const API_BASE: &str = "https://api.atomgit.com/api/v5";
/// 网页基址：用于拼 Issue / 讨论的跳转链接
const WEB_BASE: &str = "https://atomgit.com";
/// 仓库坐标：固定写在代码里，页面不暴露
const OWNER: &str = "kermit-buxk";
const REPO: &str = "mytermbuddy";
/// 讨论分类（分类不存在时 AtomGit 会返回明确错误）
const CATEGORY: &str = "需求建议";
/// 构建期注入的令牌（见 build.rs）；缺失时提交会给出「反馈通道未启用」
const TOKEN: Option<&str> = option_env!("MYTERMBUDDY_ATOMGIT_TOKEN");
/// 单张截图上限：AtomGit 图片上传限制 20M，这里留出 base64 放大的余量
const MAX_SHOT_BYTES: usize = 10 * 1024 * 1024;
/// 单次反馈最多附带的截图数量
const MAX_SHOTS: usize = 6;

fn token() -> Result<&'static str, String> {
    TOKEN
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "反馈通道未启用：构建时未提供 AtomGit 令牌".to_string())
}

/// 提交结果（前端据此展示「在浏览器打开」链接）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitResult {
    pub number: i64,
    pub url: String,
}

/// 本地提交记录（仅记录本机用户提交过什么，不缓存远端列表）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackRecord {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub number: i64,
    pub url: String,
    pub created_at: i64,
}

// ========== HTTP 工具 ==========

fn client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败：{e}"))
}

/// owner 支持多级命名空间（如 org/team），路径中的 `/` 必须编码，否则会被当成下一级路径
fn repo_path(owner: &str, repo: &str) -> String {
    format!("{}/{}", owner.replace('/', "%2F"), repo)
}

fn truncate(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in text.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// 统一解析 AtomGit 响应：非 2xx 时优先取 `message` 字段作为可读错误
async fn parse_json(resp: reqwest::Response) -> Result<Value, String> {
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取 AtomGit 响应失败：{e}"))?;
    if !status.is_success() {
        let message = serde_json::from_str::<Value>(&text).ok().and_then(|v| {
            v.get("message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
        });
        return Err(format!(
            "AtomGit 返回 HTTP {}：{}",
            status.as_u16(),
            message.unwrap_or_else(|| truncate(&text, 300))
        ));
    }
    serde_json::from_str(&text).map_err(|e| format!("AtomGit 响应不是合法 JSON：{e}"))
}

fn err_text(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "请求 AtomGit 超时，请检查网络后重试".into()
    } else if err.is_connect() {
        "无法连接 AtomGit，请检查网络或代理设置".into()
    } else {
        format!("请求 AtomGit 失败：{err}")
    }
}

/// 上传截图：返回可直接内嵌 Markdown 的图片地址。
async fn upload_shot(
    client: &Client,
    token: &str,
    data: &str,
    ext: &str,
) -> Result<String, String> {
    let url = format!(
        "{}/repos/{}/img/upload?access_token={}",
        API_BASE,
        repo_path(OWNER, REPO),
        token
    );
    let body = json!({
        "body": data,
        "file_name": format!("feedback-{}.{ext}", secrets::now_ms()),
    });
    let resp = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| err_text(&e))?;
    let value = parse_json(resp).await?;
    if value.get("success").and_then(|v| v.as_bool()) == Some(false) {
        return Err("AtomGit 图片上传失败".into());
    }
    let path = value
        .get("full_path")
        .and_then(|v| v.as_str())
        .or_else(|| value.get("path").and_then(|v| v.as_str()))
        .ok_or_else(|| "AtomGit 图片上传响应缺少地址".to_string())?
        .to_string();
    if path.starts_with('/') {
        Ok(format!("{WEB_BASE}{path}"))
    } else {
        Ok(path)
    }
}

/// 拆分 data URL：`data:image/png;base64,xxxx` → ("png", payload)；
/// 纯 base64 视为 PNG（兼容旧调用）。
fn split_shot(raw: &str) -> (&str, &str) {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("data:image/") {
        if let Some((meta, data)) = rest.split_once(";base64,") {
            let ext = match meta.to_ascii_lowercase().as_str() {
                "jpeg" | "jpg" => "jpg",
                "webp" => "webp",
                "gif" => "gif",
                _ => "png",
            };
            return (ext, data.trim());
        }
    }
    ("png", raw)
}

/// 提交反馈：缺陷 → Issue（bug 标签），需求 → 项目讨论。
#[tauri::command]
pub async fn feedback_submit(
    app: AppHandle,
    kind: String,
    title: String,
    description: String,
    screenshots: Vec<String>,
    env: Option<String>,
) -> Result<SubmitResult, String> {
    let is_bug = match kind.as_str() {
        "bug" => true,
        "feature" => false,
        _ => return Err("未知的反馈类型".into()),
    };
    let title = title.trim();
    if title.is_empty() {
        return Err("请填写标题".into());
    }
    if title.chars().count() > 120 {
        return Err("标题过长（最多 120 字）".into());
    }
    let token = token()?;
    let client = client(90)?;

    // 1) 截图（仅缺陷，最多 MAX_SHOTS 张）：逐张上传，成功的内嵌正文；
    //    失败的统一计数后提示手动补图，不阻塞提交
    let mut shot_urls: Vec<String> = Vec::new();
    let mut shot_failed = 0usize;
    let mut shot_oversize = false;
    if is_bug {
        for (idx, shot) in screenshots.iter().take(MAX_SHOTS).enumerate() {
            let (ext, payload) = split_shot(shot);
            if payload.is_empty() {
                continue;
            }
            if payload.len() * 3 / 4 > MAX_SHOT_BYTES {
                shot_oversize = true;
                continue;
            }
            match upload_shot(&client, token, payload, ext).await {
                Ok(url) => shot_urls.push(url),
                Err(e) => {
                    log::warn!("feedback: screenshot #{} upload failed: {e}", idx + 1);
                    shot_failed += 1;
                }
            }
        }
    }
    let mut shot_note = String::new();
    if !shot_urls.is_empty() {
        shot_note.push_str("\n\n### 截图\n\n");
        for (i, url) in shot_urls.iter().enumerate() {
            shot_note.push_str(&format!("![截图 {}]({})\n\n", i + 1, url));
        }
    }
    if shot_oversize {
        shot_note.push_str("\n> 有截图超过 10MB，未自动上传，请手动补充。\n");
    }
    if shot_failed > 0 {
        shot_note.push_str(&format!(
            "\n> {shot_failed} 张截图自动上传失败，可手动补充截图。\n"
        ));
    }

    // 2) 正文：用户描述 + 环境信息 + 截图
    let version = app.package_info().version.to_string();
    let mut body = String::new();
    body.push_str(description.trim());
    body.push_str("\n\n---\n\n### 环境信息\n\n");
    body.push_str(&format!(
        "- MyTermBuddy：{version}（{} {}）\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    if let Some(env) = env.map(|e| e.trim().to_string()).filter(|e| !e.is_empty()) {
        for line in env.lines().take(8) {
            body.push_str(&format!("- {}\n", line.trim()));
        }
    }
    body.push_str(&shot_note);

    // 3) 创建 Issue / 讨论
    let path = repo_path(OWNER, REPO);
    let (url, number, fallback) = if is_bug {
        let api = format!(
            "{}/repos/{}/issues?access_token={}",
            API_BASE,
            OWNER.replace('/', "%2F"),
            token
        );
        let resp = client
            .post(&api)
            .json(&json!({
                "repo": REPO,
                "title": title,
                "body": body,
                "labels": "bug",
            }))
            .send()
            .await
            .map_err(|e| err_text(&e))?;
        let value = parse_json(resp).await?;
        (
            value
                .get("html_url")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            value.get("number").and_then(|v| v.as_i64()),
            format!("{WEB_BASE}/{OWNER}/{REPO}/issues"),
        )
    } else {
        let api = format!("{}/repos/{}/discuss?access_token={}", API_BASE, path, token);
        let resp = client
            .post(&api)
            .json(&json!({
                "title": title,
                "md_content": body,
                "category_name": CATEGORY,
            }))
            .send()
            .await
            .map_err(|e| err_text(&e))?;
        let value = parse_json(resp).await?;
        (
            value
                .get("html_url")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            value.get("number").and_then(|v| v.as_i64()),
            format!("{WEB_BASE}/{OWNER}/{REPO}/discussions"),
        )
    };

    let number = number.unwrap_or(0);
    let url = url.unwrap_or_else(|| {
        if number > 0 {
            if is_bug {
                format!("{WEB_BASE}/{OWNER}/{REPO}/issues/{number}")
            } else {
                format!("{WEB_BASE}/{OWNER}/{REPO}/discussions/{number}")
            }
        } else {
            fallback
        }
    });

    // 4) 本地记录（失败不影响提交结果）
    if let Err(e) = insert_record(&app, &kind, title, number, &url) {
        log::warn!("feedback: save local record failed: {e}");
    }

    Ok(SubmitResult { number, url })
}

// ========== 本地记录（mytermbuddy.db） ==========

fn open_db(app: &AppHandle) -> Result<Connection, String> {
    let dir = crate::config::resolve_data_dir(app);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("创建数据目录 {} 失败: {e}", dir.display()))?;
    let conn = Connection::open(dir.join(crate::config::DB_FILE))
        .map_err(|e| format!("打开数据库失败: {e}"))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS feedback_records (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL,
            title TEXT NOT NULL,
            number INTEGER NOT NULL DEFAULT 0,
            url TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL
        );",
    )
    .map_err(|e| format!("创建 feedback_records 表失败: {e}"))?;
    Ok(conn)
}

fn insert_record(
    app: &AppHandle,
    kind: &str,
    title: &str,
    number: i64,
    url: &str,
) -> Result<(), String> {
    let conn = open_db(app)?;
    conn.execute(
        "INSERT INTO feedback_records (kind, title, number, url, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![kind, title, number, url, secrets::now_ms() as i64],
    )
    .map_err(|e| format!("保存反馈记录失败: {e}"))?;
    Ok(())
}

/// 本机提交记录（最新在前，最多 50 条）。
#[tauri::command]
pub fn feedback_records(app: AppHandle) -> Result<Vec<FeedbackRecord>, String> {
    let conn = open_db(&app)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, kind, title, number, url, created_at
             FROM feedback_records ORDER BY id DESC LIMIT 50",
        )
        .map_err(|e| format!("查询反馈记录失败: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(FeedbackRecord {
                id: row.get(0)?,
                kind: row.get(1)?,
                title: row.get(2)?,
                number: row.get::<_, i64>(3)?,
                url: row.get(4)?,
                created_at: row.get(5)?,
            })
        })
        .map_err(|e| format!("查询反馈记录失败: {e}"))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

// ========== 截图 ==========

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("编码截图失败：{e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("编码截图失败：{e}"))?;
    }
    if out.len() > MAX_SHOT_BYTES {
        return Err("截图体积过大，请手动截图后附加到 Issue".into());
    }
    Ok(out)
}

/// 抓取当前主窗口 → PNG → base64（不含 data URL 前缀）。
#[tauri::command]
pub async fn feedback_capture(app: AppHandle) -> Result<String, String> {
    let result = tauri::async_runtime::spawn_blocking(move || capture_window(&app))
        .await
        .map_err(|e| format!("截图任务失败：{e}"))?;
    // 前端对截图失败是静默的（不阻断打开反馈页）；这里留一条日志，便于排查"没截出来"。
    let png = match result {
        Ok(png) => png,
        Err(e) => {
            log::warn!("feedback: 自动截图失败：{e}");
            return Err(e);
        }
    };
    Ok(B64.encode(png))
}

/// 读取本地图片（PNG / JPG / WebP / GIF）并转成 data URL，供前端预览与随反馈提交。
#[tauri::command]
pub fn feedback_read_image(paths: Vec<String>) -> Result<Vec<String>, String> {
    const ALLOWED: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];
    let mut out = Vec::new();
    for path in paths.into_iter().take(MAX_SHOTS) {
        let file = std::path::Path::new(&path);
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| ALLOWED.contains(&e.as_str()))
            .ok_or_else(|| format!("不支持的图片格式：{path}"))?;
        let meta = std::fs::metadata(file).map_err(|e| format!("读取图片失败（{path}）：{e}"))?;
        if meta.len() as usize > MAX_SHOT_BYTES {
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path.as_str());
            return Err(format!("图片超过 10MB：{name}"));
        }
        let bytes = std::fs::read(file).map_err(|e| format!("读取图片失败（{path}）：{e}"))?;
        let mime = if ext == "jpg" || ext == "jpeg" {
            "jpeg"
        } else {
            ext.as_str()
        };
        out.push(format!("data:image/{mime};base64,{}", B64.encode(bytes)));
    }
    if out.is_empty() {
        return Err("没有可用的图片".into());
    }
    Ok(out)
}

#[cfg(target_os = "windows")]
fn capture_window(app: &AppHandle) -> Result<Vec<u8>, String> {
    use xcap::Window;

    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "找不到主窗口".to_string())?;
    let expected_title = win.title().unwrap_or_default();
    let pid = std::process::id();
    // 同进程可能有托盘/提示等无标题工具窗口：标题命中优先，否则取面积最大的可见窗口
    let mut best: Option<(u64, xcap::Window)> = None;
    for w in Window::all().map_err(|e| format!("枚举窗口失败：{e}"))? {
        if w.pid().ok() != Some(pid) || w.is_minimized().unwrap_or(false) {
            continue;
        }
        if !expected_title.is_empty() && w.title().ok().as_deref() == Some(expected_title.as_str())
        {
            best = Some((u64::MAX, w));
            break;
        }
        let area = u64::from(w.width().unwrap_or(0)) * u64::from(w.height().unwrap_or(0));
        if best.as_ref().is_none_or(|(a, _)| area > *a) {
            best = Some((area, w));
        }
    }
    let w = best
        .map(|(_, w)| w)
        .ok_or_else(|| "未找到可截图的窗口（窗口可能已最小化）".to_string())?;
    let img = w
        .capture_image()
        .map_err(|e| format!("截取窗口失败：{e}"))?;
    encode_png(img.width(), img.height(), img.as_raw())
}

#[cfg(target_os = "linux")]
fn capture_window(app: &AppHandle) -> Result<Vec<u8>, String> {
    use x11_dl::xlib;

    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "找不到主窗口".to_string())?;
    let pos = win
        .outer_position()
        .map_err(|e| format!("读取窗口位置失败：{e}"))?;
    let size = win
        .outer_size()
        .map_err(|e| format!("读取窗口尺寸失败：{e}"))?;

    let xl = xlib::Xlib::open().map_err(|e| format!("加载 X11 失败：{e}"))?;
    unsafe {
        let display = (xl.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return Err("无法连接 X11 显示服务器（Wayland 会话请手动截图）".into());
        }
        // 所有失败路径都要关闭 display，用闭包收口
        let result = (|| -> Result<Vec<u8>, String> {
            let root = (xl.XDefaultRootWindow)(display);
            let mut attrs: xlib::XWindowAttributes = std::mem::zeroed();
            if (xl.XGetWindowAttributes)(display, root, &mut attrs) == 0 {
                return Err("读取屏幕尺寸失败".into());
            }
            let (screen_w, screen_h) = (attrs.width, attrs.height);
            let x = pos.x.max(0).min(screen_w);
            let y = pos.y.max(0).min(screen_h);
            let w = (size.width as i32).min(screen_w - x);
            let h = (size.height as i32).min(screen_h - y);
            if w <= 0 || h <= 0 {
                return Err("窗口当前不可见，无法截图".into());
            }
            let image = (xl.XGetImage)(
                display,
                root,
                x,
                y,
                w as u32,
                h as u32,
                !0u64,
                xlib::ZPixmap,
            );
            if image.is_null() {
                return Err("截取屏幕失败（Wayland 会话请手动截图）".into());
            }
            let img = &*image;
            let bits = img.bits_per_pixel;
            if bits != 32 && bits != 24 {
                (xl.XDestroyImage)(image);
                return Err(format!("不支持的屏幕色深：{bits} 位"));
            }
            if img.byte_order != xlib::LSBFirst {
                (xl.XDestroyImage)(image);
                return Err("暂不支持大端屏幕字节序".into());
            }
            let stride = img.bytes_per_line.max(0) as usize;
            let data = std::slice::from_raw_parts(img.data as *const u8, stride * h as usize);
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            let channel = |px: u64, mask: u64| -> u8 {
                if mask == 0 {
                    return 0;
                }
                let shift = mask.trailing_zeros();
                let max = mask >> shift;
                (((px & mask) >> shift) * 255 / max) as u8
            };
            for row in 0..h as usize {
                for col in 0..w as usize {
                    let off = row * stride + col * (bits as usize / 8);
                    let px = if bits == 32 {
                        u32::from_ne_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
                            as u64
                    } else {
                        u32::from_ne_bytes([data[off], data[off + 1], data[off + 2], 0]) as u64
                    };
                    rgba.push(channel(px, img.red_mask));
                    rgba.push(channel(px, img.green_mask));
                    rgba.push(channel(px, img.blue_mask));
                    rgba.push(255);
                }
            }
            (xl.XDestroyImage)(image);
            encode_png(w as u32, h as u32, &rgba)
        })();
        (xl.XCloseDisplay)(display);
        result
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn capture_window(_app: &AppHandle) -> Result<Vec<u8>, String> {
    Err("当前平台暂不支持自动截图，请手动截图后附加到反馈中".into())
}
