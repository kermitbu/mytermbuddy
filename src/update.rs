//! update —— 检查 AtomGit 上的最新 Release（只读，不下载/不自动更新）
//!
//! 通过 AtomGit OpenAPI 的 `GET /repos/{owner}/{repo}/releases` 拉取发布列表，
//! 取语义版本最大者与当前应用版本比较，返回是否有新版本、版本号、发布页链接与发布说明摘要。
//! 不用 `/releases/latest`：实测该端点可能返回旧 tag（与网页 Latest 标记不一致），
//! 故自行按版本号取最大，确保结果正确。
//! 仅提供信息，由用户自行到发布页下载安装包；不引入 tauri-plugin-updater，不做静默升级。
//!
//! 仓库坐标与反馈共用同一项目（见 feedback.rs）。检查更新只做匿名 GET——
//! 公开仓库的只读接口无需令牌，也就不受构建期令牌作用域（如缺少 read_projects
//! 返回 403）影响。网络失败时返回可读错误，前端据以提示"检查失败"，不影响其它功能。

use std::cmp::Ordering;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};

/// AtomGit OpenAPI 基址（与 feedback.rs 保持一致）
const API_BASE: &str = "https://api.atomgit.com/api/v5";
/// 网页基址：拼发布页链接
const WEB_BASE: &str = "https://atomgit.com";
/// 仓库坐标：与 feedback.rs 一致
const OWNER: &str = "kermit-buxk";
const REPO: &str = "mytermbuddy";

/// 检查结果（前端据此展示"已是最新 / 发现新版本 / 检查失败"）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// 当前应用版本（如 0.9.0）
    pub current: String,
    /// 最新版本（如 0.9.1，已去掉 v 前缀）
    pub latest: String,
    /// 是否有新版本
    pub has_update: bool,
    /// 发布页链接（AtomGit 发布详情在 /tags/{tag} 路由下）
    pub url: String,
    /// Windows 安装包直链（优先 NSIS setup.exe，其次 msi）；发布里没有产物时为空
    pub download_url: String,
    /// 发布时间（ISO 字符串，原样透传）
    pub published_at: String,
    /// 发布说明摘要
    pub notes: String,
}

fn client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败：{e}"))
}

fn err_text(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "连接 AtomGit 超时，请检查网络后重试".into()
    } else if err.is_connect() {
        "无法连接 AtomGit，请检查网络或代理设置".into()
    } else {
        format!("请求 AtomGit 失败：{err}")
    }
}

/// GET 并解析 JSON：非 2xx 时优先取 AtomGit 的错误说明（普通错误用 message，
/// 权限类错误用 error_message），便于前端展示可读原因。
/// 每个环节单独打日志并附耗时，用于定位「一直停在正在检查」卡在哪一步。
async fn get_json(http: &Client, url: &str) -> Result<Value, String> {
    let started = Instant::now();
    let resp = http
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| {
            log::warn!(
                "update: 请求未完成 耗时={}ms err={e:?}",
                started.elapsed().as_millis()
            );
            err_text(&e)
        })?;
    let status = resp.status();
    log::info!(
        "update: 已收到响应 HTTP {} 耗时={}ms",
        status.as_u16(),
        started.elapsed().as_millis()
    );
    let text = resp.text().await.map_err(|e| {
        log::warn!(
            "update: 读取响应体失败 耗时={}ms err={e:?}",
            started.elapsed().as_millis()
        );
        format!("读取 AtomGit 响应失败：{e}")
    })?;
    if !status.is_success() {
        let parsed = serde_json::from_str::<Value>(&text).ok();
        let message = parsed.as_ref().and_then(|v| {
            ["message", "error_message"]
                .iter()
                .find_map(|k| v.get(*k).and_then(|m| m.as_str()))
                .map(str::to_string)
        });
        return Err(format!(
            "AtomGit 返回 HTTP {}：{}",
            status.as_u16(),
            message.unwrap_or_else(|| text.chars().take(200).collect())
        ));
    }
    serde_json::from_str(&text).map_err(|e| format!("AtomGit 响应不是合法 JSON：{e}"))
}

/// 记录影响出网路径的环境因素：只记存在的键名，不打印值，避免泄露代理凭据。
fn log_net_context() {
    const KEYS: [&str; 8] = [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
    ];
    let present: Vec<&str> = KEYS
        .iter()
        .copied()
        .filter(|k| std::env::var_os(k).is_some())
        .collect();
    log::info!("update: 代理环境变量={present:?}");
}

/// 按 `.` 分段比较版本号，忽略前导 `v` 与预发布后缀（如 `-beta.1`）。
/// 仅比较数值段，非数值段视为 0；用于"是否有新版本"的粗粒度判断。
fn compare_versions(latest: &str, current: &str) -> Ordering {
    fn parts(v: &str) -> [u64; 3] {
        let v = v.trim().trim_start_matches(['v', 'V']);
        let core = v.split(['-', '+']).next().unwrap_or("");
        let mut out = [0u64; 3];
        for (i, seg) in core.split('.').take(3).enumerate() {
            out[i] = seg.parse().unwrap_or(0);
        }
        out
    }
    parts(latest).cmp(&parts(current))
}

/// 拉取最新 Release 并与当前版本比较（只读，不改本地状态）。
#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<UpdateInfo, String> {
    fetch_update(&app).await
}

/// 从 Release 附件里挑选 Windows 安装包直链。
///
/// 优先 NSIS 的 `*-setup.exe`（体积小、安装流程简单），其次 `.msi`；
/// 都没找到时返回 None（例如只发布了源码包），前端据此禁用下载按钮。
fn pick_download_url(release: &serde_json::Value) -> Option<String> {
    let assets = release.get("assets")?.as_array()?;
    let urls: Vec<&str> = assets
        .iter()
        .filter_map(|a| a.get("browser_download_url")?.as_str())
        .collect();
    urls.iter()
        .find(|u| u.ends_with("-setup.exe"))
        .or_else(|| urls.iter().find(|u| u.ends_with(".msi")))
        .map(|u| (*u).to_string())
}

/// 检查更新的核心实现：命令（弹窗手动检查）与启动自动检查共用。
async fn fetch_update(app: &AppHandle) -> Result<UpdateInfo, String> {
    log::info!("update: 开始检查 AtomGit 最新发布");
    let started = Instant::now();
    log_net_context();
    // owner 无多级命名空间，path 中的 / 仅作分隔；与 feedback.rs 的 repo_path 语义一致
    let path = format!("{OWNER}/{REPO}");
    // 只做匿名请求：公开仓库的 releases 列表允许匿名读取，无需也不会受构建期
    // 令牌作用域限制（令牌缺少 read_projects 时带令牌反而会 403）
    let url = format!("{API_BASE}/repos/{path}/releases?page=1&per_page=20&direction=desc");
    log::info!("update: 请求地址 {url}");

    // 硬超时包裹整个请求（含连接与响应体读取）：避免某些平台下 reqwest 自带 timeout
    // 被同步 DNS / 系统代理阻塞绕过，导致命令永不返回、前端一直停在"正在检查"。
    let request = async {
        let http = client()?;
        log::info!(
            "update: HTTP 客户端就绪 耗时={}ms",
            started.elapsed().as_millis()
        );
        get_json(&http, &url).await
    };
    let value = match tokio::time::timeout(Duration::from_secs(12), request).await {
        // 失败时把耗时带进错误文案，弹窗里可直接看到卡了多久
        Ok(Err(e)) => {
            let ms = started.elapsed().as_millis();
            log::warn!("update: 检查失败 耗时={ms}ms err={e}");
            return Err(format!("{e}（耗时 {ms} ms）"));
        }
        Ok(Ok(v)) => v,
        Err(_) => {
            log::warn!("update: 检查超时 耗时={}ms", started.elapsed().as_millis());
            return Err("检查更新超时（12 秒），请检查网络或代理设置后重试".into());
        }
    };
    let releases = value
        .as_array()
        .ok_or_else(|| "AtomGit 发布列表响应格式异常".to_string())?;

    // 取语义版本最大的 release（忽略 latest 端点/列表排序，避免趣闻式的错标）
    let best = releases
        .iter()
        .filter_map(|r| {
            let tag = r.get("tag_name")?.as_str()?.trim();
            if tag.is_empty() {
                return None;
            }
            Some((tag, r))
        })
        .max_by(|(a, _), (b, _)| compare_versions(a, b));
    let (tag, release) = best.ok_or_else(|| "仓库尚无正式发布".to_string())?;
    let tag = tag.to_string();
    let latest = tag.trim_start_matches(['v', 'V']).to_string();
    let current = app.package_info().version.to_string();
    let has_update = compare_versions(&latest, &current) == Ordering::Greater;
    let published_at = release
        .get("published_at")
        .or_else(|| release.get("created_at"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    // 发布说明完整返回，长度交给弹窗内滚动区展示，不再截断
    let notes = release
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    // AtomGit 的发布详情页挂在 tags 路由下（/releases/tag/xxx 渲染成「页面找不到」）
    let url = format!("{WEB_BASE}/{OWNER}/{REPO}/tags/{tag}");
    let download_url = pick_download_url(release).unwrap_or_default();
    log::info!(
        "update: 检查完成 latest={latest} current={current} has_update={has_update} 耗时={}ms",
        started.elapsed().as_millis()
    );

    Ok(UpdateInfo {
        current,
        latest,
        has_update,
        url,
        download_url,
        published_at,
        notes,
    })
}

/// 启动后旁路自动检查更新：延迟执行避免与启动期任务抢资源；设置关闭时直接跳过。
/// 发现有新版本才 emit `update-available` 提醒前端弹窗，检查失败只记日志、不打扰用户。
pub fn spawn_startup_check(app: AppHandle, rt: &tokio::runtime::Runtime) {
    rt.spawn(async move {
        // 延迟窗口：先让界面、shell 探测等启动任务完成，再发网络请求
        tokio::time::sleep(Duration::from_secs(8)).await;
        if !app
            .state::<crate::config::ConfigState>()
            .auto_check_update()
        {
            log::info!("update: 自动检查已关闭，跳过");
            return;
        }
        match fetch_update(&app).await {
            Ok(info) if info.has_update => {
                log::info!("update: 自动检查发现新版本 {}，通知前端", info.latest);
                if let Err(e) = app.emit("update-available", &info) {
                    log::warn!("update: 通知前端失败：{e}");
                }
            }
            Ok(info) => log::info!("update: 自动检查完成，已是最新 {}", info.latest),
            Err(e) => log::warn!("update: 自动检查失败：{e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare_ignores_v_prefix() {
        assert_eq!(compare_versions("v0.9.1", "0.9.0"), Ordering::Greater);
        assert_eq!(compare_versions("V1.0.0", "v0.9.9"), Ordering::Greater);
    }

    #[test]
    fn version_compare_handles_prerelease_suffix() {
        assert_eq!(
            compare_versions("v0.9.1-beta.1", "0.9.0"),
            Ordering::Greater
        );
        assert_eq!(compare_versions("v0.9.0", "0.9.0"), Ordering::Equal);
    }

    #[test]
    fn version_compare_numeric_not_lexicographic() {
        // 10 > 9：按数值分段而非字符串
        assert_eq!(compare_versions("v0.10.0", "0.9.0"), Ordering::Greater);
    }

    #[test]
    fn max_version_picks_semantic_latest_not_first() {
        // 模拟列表里 first 是带 v 前缀的 0.9.0、second 是 0.7.0（latest 端点曾误返后者）
        let raw = r#"[{"tag_name":"v0.9.0","created_at":"2026-12-12"},{"tag_name":"0.7.0","created_at":"2026-11-29"}]"#;
        let arr: Value = serde_json::from_str(raw).unwrap();
        let best = arr
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| {
                let tag = r.get("tag_name")?.as_str()?.trim();
                if tag.is_empty() {
                    return None;
                }
                Some((tag, r))
            })
            .max_by(|(a, _), (b, _)| compare_versions(a, b));
        assert_eq!(best.map(|(t, _)| t), Some("v0.9.0"));
    }
}
