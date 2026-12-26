//! completion —— 场景感知的命令补全引擎（本地 + SSH 远程统一入口）。
//!
//! 架构分三层：
//! 1. 纯函数层 `matcher`：token 拆解、路径解析、打分排序、公共前缀、Levenshtein；
//! 2. 补全器层 `local` / `remote`：按命令注册表选择补全器，本地走 fs、远程走持久
//!    SFTP 会话 + LRU/TTL 缓存 + 后台回源 + 300ms 超时降级；
//! 3. IPC 层（本文件）：`completion_complete` 统一请求/响应，`completion-updated` 事件
//!    流式刷新，`completion_record_usage` 记录 frecency，`completion_prefetch` 在 cd
//!    成功后预取新目录的一级子项。
//!
//! 远程目录缓存按 `host_id:path` 全局共享，SSH 连接复用 `SessionRegistry` 里已打开的
//! russh Handle，不重复认证；所有补全逻辑异步执行，不进入终端 16ms 渲染热路径。

pub mod frecency;
pub mod local;
pub mod matcher;
pub mod remote;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::completion::frecency::FrecencyStore;
use crate::completion::local::LocalDirCompleter;
use crate::completion::matcher::{
    command_before, is_cd_command, normalize_path, rank_entries, split_token, EntryInfo,
    RankedCandidate, TokenSpan,
};
use crate::completion::remote::{RemoteCompletionState, RemoteDirCompleter};
use crate::db::Db;
use crate::session::ssh::SshHandler;
use crate::session::SessionRegistry;

/// 单次响应/事件最多携带的候选数：目录条目极多时截断，避免 IPC 载荷失控。
pub const MAX_CANDIDATES: usize = 100;
/// 命令行长度上限（字符）：超过视为异常输入，拒绝补全请求。
const MAX_LINE_CHARS: usize = 8192;

/// 补全上下文类型（响应/事件里标记本次补全在补什么）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CompletionKind {
    Dir,
    File,
    Command,
    Subcommand,
    Arg,
}

/// 候选来源（前端可据此显示缓存 / 回源 / 降级提示）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CompletionSource {
    Local,
    Cache,
    Remote,
    Fallback,
}

/// 单条候选（Rust 与前端 TS 接口字段一一对应，camelCase 序列化）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionCandidate {
    /// 替换当前 token 的完整文本（含展示前缀与目录尾部 `/`）
    pub value: String,
    /// 菜单展示名（仅条目名）
    pub display: String,
    /// 条目类型：目录 / 文件
    pub kind: CompletionKind,
    pub is_dir: bool,
    pub hidden: bool,
    /// 排序分（调试与前端可选展示）
    pub score: f64,
    /// 命中来源：prefix / fuzzy / levenshtein / frecency / history
    pub source: String,
    /// 绝对路径（frecency 记录键；远程为 POSIX 路径）
    pub path: String,
    /// 附加说明（如降级来源）
    pub detail: Option<String>,
}

/// 补全请求：当前行文本 + 光标位置 + 会话标识（本地 / 远程）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionRequest {
    pub session_id: String,
    /// 当前命令行完整文本
    pub line: String,
    /// 光标位置（Unicode 标量字符偏移）
    #[serde(default)]
    pub cursor: usize,
    /// 是否 SSH 远程会话
    #[serde(default)]
    pub is_remote: bool,
    /// 远程主机 id（缓存键 `host:path` 与 frecency scope 用；本地为空）
    #[serde(default)]
    pub host_id: String,
    /// 本地 shell 类型（gitbash / wsl / cmd / powershell 等，用于路径翻译）
    #[serde(default)]
    pub shell: String,
    /// 当前工作目录（shell 视角绝对路径，可为空）
    #[serde(default)]
    pub cwd: String,
    /// 是否展示隐藏条目（设置项 suggestHiddenFiles）
    #[serde(default)]
    pub show_hidden: bool,
    /// 请求序号：事件回推时带回，前端据此丢弃过期结果（只采用最新请求）
    #[serde(default)]
    pub request_id: u64,
}

/// 补全响应（命令返回）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionResponse {
    pub request_id: u64,
    pub session_id: String,
    pub kind: CompletionKind,
    pub candidates: Vec<CompletionCandidate>,
    pub common_prefix: String,
    /// 单候选直接补全（前端 Tab 可直接接受）
    pub direct_complete: bool,
    pub source: CompletionSource,
    /// 远端超时降级：当前结果是缓存 / 历史兜底，后台仍在回源
    pub degraded: bool,
    /// 后台仍有回源或流式分片在途（前端显示加载态）
    pub loading: bool,
    /// 当前 token 在命令行中的字符起止位置
    pub token_start: usize,
    pub token_end: usize,
}

/// 补全增量更新事件（`completion-updated`）载荷。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionUpdate {
    pub request_id: u64,
    pub session_id: String,
    pub kind: CompletionKind,
    pub candidates: Vec<CompletionCandidate>,
    pub common_prefix: String,
    pub source: CompletionSource,
    pub degraded: bool,
    pub loading: bool,
    pub token_start: usize,
    pub token_end: usize,
    /// true=追加到现有候选末尾；false=替换整个候选列表（回源刷新 / 超时后首屏）
    pub append: bool,
}

/// 补全器内部输出（由引擎补上 request_id / session_id 后返回前端）。
#[derive(Debug, Clone)]
pub struct CompleterResult {
    pub kind: CompletionKind,
    pub candidates: Vec<CompletionCandidate>,
    pub common_prefix: String,
    pub direct_complete: bool,
    pub source: CompletionSource,
    pub degraded: bool,
    pub loading: bool,
    pub token_start: usize,
    pub token_end: usize,
}

impl CompleterResult {
    /// 空结果：无候选、无加载、来源按调用方给定。
    pub fn empty(
        kind: CompletionKind,
        token_start: usize,
        token_end: usize,
        source: CompletionSource,
    ) -> Self {
        Self {
            kind,
            candidates: Vec::new(),
            common_prefix: String::new(),
            direct_complete: false,
            source,
            degraded: false,
            loading: false,
            token_start,
            token_end,
        }
    }

    /// 由候选列表构造结果：公共前缀与单候选标记在此统一计算。
    pub fn from_candidates(
        kind: CompletionKind,
        candidates: Vec<CompletionCandidate>,
        source: CompletionSource,
        degraded: bool,
        loading: bool,
        token_start: usize,
        token_end: usize,
    ) -> Self {
        let values: Vec<String> = candidates.iter().map(|c| c.value.clone()).collect();
        let common_prefix = matcher::common_prefix(&values);
        let direct_complete = candidates.len() == 1;
        Self {
            kind,
            candidates,
            common_prefix,
            direct_complete,
            source,
            degraded,
            loading,
            token_start,
            token_end,
        }
    }
}

/// 补全器异步执行上下文。
pub struct CompletionContext {
    pub request: CompletionRequest,
    pub token: TokenSpan,
    pub frecency: Arc<FrecencyStore>,
    pub remote: Arc<RemoteCompletionState>,
    pub app: Option<AppHandle>,
    /// 远程会话底层 russh Handle（本地为 None）
    pub ssh_handle: Option<Arc<russh::client::Handle<SshHandler>>>,
}

/// 补全器异步 Future 类型别名（trait object 兼容的 boxed future）。
pub type CompleterFuture<'a> =
    Pin<Box<dyn Future<Output = Result<CompleterResult, String>> + Send + 'a>>;

/// 补全器 trait：每种上下文（目录 / 文件 / 子命令 / 参数）实现自己的扫描逻辑，
/// 通过 `CompleterRegistry` 按命令名注册与解析。
pub trait Completer: Send + Sync {
    /// 补全器标识（日志 / 调试用）
    fn id(&self) -> &'static str;
    /// 执行补全：所有 I/O 都在 Future 内异步完成，禁止阻塞调用线程。
    fn complete<'a>(&'a self, ctx: &'a CompletionContext) -> CompleterFuture<'a>;
}

/// 单条命令在本地 / 远程两侧各自的补全器。
#[derive(Clone)]
struct CommandCompleters {
    local: Arc<dyn Completer>,
    remote: Arc<dyn Completer>,
}

/// 命令 → Completer 注册表：`cd` 系列映射目录补全器，其余命令走默认路径补全器。
pub struct CompleterRegistry {
    commands: HashMap<String, CommandCompleters>,
    default_local: Arc<dyn Completer>,
    default_remote: Arc<dyn Completer>,
}

impl CompleterRegistry {
    /// 构建默认注册表：`cd` / `chdir` / `pushd` / `set-location` / `sl` 只补目录，
    /// 其它命令的路径参数补全文件与目录（仅在 token 像路径时触发）。
    pub fn new() -> Self {
        let mut registry = Self {
            commands: HashMap::new(),
            default_local: Arc::new(LocalDirCompleter { dirs_only: false }),
            default_remote: Arc::new(RemoteDirCompleter { dirs_only: false }),
        };
        let dir_local: Arc<dyn Completer> = Arc::new(LocalDirCompleter { dirs_only: true });
        let dir_remote: Arc<dyn Completer> = Arc::new(RemoteDirCompleter { dirs_only: true });
        for command in ["cd", "chdir", "pushd", "set-location", "sl"] {
            registry.register(command, dir_local.clone(), dir_remote.clone());
        }
        registry
    }

    /// 注册 / 覆盖某条命令的本地与远程补全器（预留子命令、参数等扩展点）。
    pub fn register(
        &mut self,
        command: &str,
        local: Arc<dyn Completer>,
        remote: Arc<dyn Completer>,
    ) {
        self.commands.insert(
            command.to_ascii_lowercase(),
            CommandCompleters { local, remote },
        );
    }

    /// 按当前命令与目标类型解析补全器；未知命令回退到默认路径补全器。
    pub fn resolve(&self, command: Option<&str>, is_remote: bool) -> Arc<dyn Completer> {
        if let Some(entry) = command.and_then(|c| self.commands.get(&c.to_ascii_lowercase())) {
            return if is_remote {
                entry.remote.clone()
            } else {
                entry.local.clone()
            };
        }
        if is_remote {
            self.default_remote.clone()
        } else {
            self.default_local.clone()
        }
    }
}

impl Default for CompleterRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// 补全引擎全局状态：frecency 存储、远程 SFTP 池/缓存、补全器注册表。
pub struct CompletionState {
    pub frecency: Arc<FrecencyStore>,
    pub remote: Arc<RemoteCompletionState>,
    pub registry: Arc<CompleterRegistry>,
}

impl CompletionState {
    /// 使用共享 SQLite 连接初始化状态（建表失败返回错误，由 main 决定降级）。
    pub fn load(db: Arc<Db>) -> Result<Self, String> {
        Ok(Self {
            frecency: Arc::new(FrecencyStore::new(db)?),
            remote: Arc::new(RemoteCompletionState::new()),
            registry: Arc::new(CompleterRegistry::new()),
        })
    }
}

/// 把排序后的候选转换为对外结构：目录/文件类型写入 candidate.kind。
pub fn candidates_from_ranked(
    ranked: Vec<RankedCandidate>,
    detail: Option<&str>,
) -> Vec<CompletionCandidate> {
    ranked
        .into_iter()
        .map(|item| CompletionCandidate {
            value: item.value,
            display: item.display,
            kind: if item.is_dir {
                CompletionKind::Dir
            } else {
                CompletionKind::File
            },
            is_dir: item.is_dir,
            hidden: item.hidden,
            score: item.score,
            source: item.source.to_string(),
            path: item.path,
            detail: detail.map(str::to_string),
        })
        .collect()
}

/// frecency scope：本地固定 `local`，远程按主机 id 隔离（缺省主机 id 时归入 unknown）。
pub fn scope_for(is_remote: bool, host_id: &str) -> String {
    if !is_remote {
        return "local".to_string();
    }
    let host = host_id.trim();
    if host.is_empty() {
        "remote:unknown".to_string()
    } else {
        format!("remote:{host}")
    }
}

/// 历史兜底查询参数（聚合后避免函数参数过多）。
pub struct FallbackQuery<'a> {
    /// 目录 frecency 分值表
    pub dirs: &'a HashMap<String, f64>,
    /// 文件 frecency 分值表
    pub files: &'a HashMap<String, f64>,
    pub dir_path: &'a str,
    pub query: &'a str,
    pub dirs_only: bool,
    pub show_hidden: bool,
    pub display_prefix: &'a str,
    pub windows_style: bool,
    pub limit: usize,
}

/// 远端超时 / 失败时的本地历史兜底：从 frecency 记录里还原出目标父目录下的候选。
///
/// `dirs` / `files` 分别为目录与文件的 frecency 分值表；只有 `dirs_only=false` 时才
/// 纳入文件。返回按分值排序的候选，来源标记为 `history`。
pub fn fallback_candidates_from_frecency(query: &FallbackQuery<'_>) -> Vec<CompletionCandidate> {
    let parent = normalize_path(query.dir_path, query.windows_style);
    let mut entries: Vec<EntryInfo> = Vec::new();
    let mut merged: HashMap<String, f64> = HashMap::new();
    for (path, score) in query.dirs {
        let norm = normalize_path(path, query.windows_style);
        if let Some((parent_path, name)) = split_last_component(&norm) {
            if parent_path == parent {
                entries.push(EntryInfo {
                    name: name.to_string(),
                    is_dir: true,
                    hidden: name.starts_with('.'),
                    abs_path: norm.clone(),
                });
                merged.insert(norm, *score);
            }
        }
    }
    if !query.dirs_only {
        for (path, score) in query.files {
            let norm = normalize_path(path, query.windows_style);
            if let Some((parent_path, name)) = split_last_component(&norm) {
                if parent_path == parent {
                    entries.push(EntryInfo {
                        name: name.to_string(),
                        is_dir: false,
                        hidden: name.starts_with('.'),
                        abs_path: norm.clone(),
                    });
                    merged.insert(norm, *score);
                }
            }
        }
    }
    let ranked = rank_entries(
        &entries,
        query.query,
        query.dirs_only,
        query.show_hidden,
        &merged,
        query.display_prefix,
        query.limit,
    );
    candidates_from_ranked(ranked, Some("history"))
}

/// 拆出路径最后一段：返回 (父目录, 末段名)。根路径或空名返回 None。
fn split_last_component(path: &str) -> Option<(&str, &str)> {
    let idx = path.rfind('/')?;
    let name = &path[idx + 1..];
    if name.is_empty() {
        return None;
    }
    let parent = if idx == 0 { "/" } else { &path[..idx] };
    Some((parent, name))
}

/// 请求参数护栏：避免异常输入拖垮 IPC 或数据库。
fn validate_request(request: &CompletionRequest) -> Result<(), String> {
    if request.session_id.is_empty() || request.session_id.len() > 64 {
        return Err("invalid session_id".into());
    }
    if request.line.chars().count() > MAX_LINE_CHARS {
        return Err("completion line too long".into());
    }
    if request.host_id.len() > 128 || request.shell.len() > 64 || request.cwd.chars().count() > 4096
    {
        return Err("invalid completion request".into());
    }
    Ok(())
}

/// IPC：统一补全入口。
///
/// # 参数
/// - `request`：当前行文本、光标字符偏移、会话标识（本地 / 远程）与显示选项。
///
/// # 返回
/// `CompletionResponse`：候选列表、公共前缀、是否单候选直接补全、来源与加载/降级标记。
/// 远程命中缓存时立即返回（`source=cache, loading=true`），后台 SFTP 回源结果通过
/// `completion-updated` 事件推送；未命中缓存时最多等待 300ms，超时先返回 frecency
/// 历史兜底（`degraded=true, loading=true`），回源完成后仍以事件刷新。
///
/// # 并发与竞态
/// 每个请求携带 `request_id`，后台事件原样带回；前端只采纳当前最新请求的结果。
/// 所有 I/O 都在 tokio 任务 / SFTP 异步调用内完成，不阻塞终端输入与渲染。
#[tauri::command]
pub async fn completion_complete(
    app: AppHandle,
    state: State<'_, CompletionState>,
    registry: State<'_, SessionRegistry>,
    request: CompletionRequest,
) -> Result<CompletionResponse, String> {
    validate_request(&request)?;
    let line_chars = request.line.chars().count();
    let cursor = request.cursor.min(line_chars);
    let token = split_token(&request.line, cursor);
    let command = command_before(&request.line, token.start);
    // 正在输入第一个词（命令名）时不由本引擎处理，交给前端既有历史/命令提示
    if token.start == 0 {
        return Ok(CompletionResponse {
            request_id: request.request_id,
            session_id: request.session_id,
            kind: CompletionKind::Command,
            candidates: Vec::new(),
            common_prefix: String::new(),
            direct_complete: false,
            source: CompletionSource::Local,
            degraded: false,
            loading: false,
            token_start: token.start,
            token_end: token.end,
        });
    }
    let completer = state
        .registry
        .resolve(command.as_deref(), request.is_remote);
    log::trace!(
        "completion: completer={} session={} cd={} remote={}",
        completer.id(),
        request.session_id,
        command.as_deref().is_some_and(is_cd_command),
        request.is_remote
    );
    let frecency = state.frecency.clone();
    let remote = state.remote.clone();
    let ssh_handle = if request.is_remote {
        registry.get_ssh_handle(&request.session_id)
    } else {
        None
    };
    let ctx = CompletionContext {
        request: request.clone(),
        token,
        frecency,
        remote,
        app: Some(app),
        ssh_handle,
    };
    let result = completer.complete(&ctx).await?;
    Ok(CompletionResponse {
        request_id: request.request_id,
        session_id: request.session_id,
        kind: result.kind,
        candidates: result.candidates,
        common_prefix: result.common_prefix,
        direct_complete: result.direct_complete,
        source: result.source,
        degraded: result.degraded,
        loading: result.loading,
        token_start: result.token_start,
        token_end: result.token_end,
    })
}

/// IPC：记录一次补全候选采用（frecency 持久化）。
///
/// # 参数
/// - `is_remote` / `host_id`：决定 frecency scope（本地 `local`，远程 `remote:<host_id>`）。
/// - `kind`：`dir` / `file`。
/// - `path`：候选绝对路径（`CompletionCandidate.path`）。
#[tauri::command]
pub fn completion_record_usage(
    state: State<'_, CompletionState>,
    is_remote: bool,
    host_id: String,
    kind: String,
    path: String,
) -> Result<(), String> {
    if path.is_empty() || path.chars().count() > 4096 {
        return Err("invalid completion path".into());
    }
    let scope = scope_for(is_remote, &host_id);
    state.frecency.record(&scope, &kind, &path)
}

/// IPC：cd 成功后后台预取新目录的一级子项（仅远程生效）。
///
/// # 参数
/// - `session_id`：已连接的 SSH 会话 id（复用其 russh Handle 与常驻 SFTP 会话）。
/// - `host_id`：远程主机 id（缓存键 `host:path`）。
/// - `path`：新工作目录绝对路径。
#[tauri::command]
pub fn completion_prefetch(
    state: State<'_, CompletionState>,
    registry: State<'_, SessionRegistry>,
    is_remote: bool,
    session_id: String,
    host_id: String,
    path: String,
) -> Result<(), String> {
    if !is_remote || path.is_empty() || path.chars().count() > 4096 {
        return Ok(());
    }
    let handle = registry
        .get_ssh_handle(&session_id)
        .ok_or_else(|| "SSH 会话未连接".to_string())?;
    state
        .remote
        .spawn_prefetch(handle, session_id, host_id, path);
    Ok(())
}

/// 目录列举辅助：把本地 / 远程条目转成 matcher 的 `EntryInfo` 列表（供本地补全器复用）。
pub(crate) fn entry_infos_from_names(
    names: impl IntoIterator<Item = (String, bool, bool)>,
    dir_path: &str,
    windows_style: bool,
) -> Vec<EntryInfo> {
    names
        .into_iter()
        .map(|(name, is_dir, hidden)| {
            let abs_path = matcher::join_display_path(dir_path, &name, windows_style);
            EntryInfo {
                name,
                is_dir,
                hidden,
                abs_path,
            }
        })
        .collect()
}

/// 未使用的导入保护：`is_cd_command` 供外部模块与单测复用，避免 dead_code 告警。
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_isolates_local_and_remote_hosts() {
        assert_eq!(scope_for(false, ""), "local");
        assert_eq!(scope_for(true, "h1"), "remote:h1");
        assert_eq!(scope_for(true, ""), "remote:unknown");
    }

    #[test]
    fn split_last_component_handles_roots() {
        assert_eq!(split_last_component("/usr/bin"), Some(("/usr", "bin")));
        assert_eq!(split_last_component("/usr"), Some(("/", "usr")));
        assert_eq!(
            split_last_component("C:/Users/demo"),
            Some(("C:/Users", "demo"))
        );
        assert_eq!(split_last_component("/"), None);
    }

    #[test]
    fn fallback_candidates_filters_parent_and_query() {
        let mut dirs = HashMap::new();
        dirs.insert("/home/me/projects".to_string(), 8.0);
        dirs.insert("/home/me/other".to_string(), 4.0);
        let files = HashMap::new();
        let hits = fallback_candidates_from_frecency(&FallbackQuery {
            dirs: &dirs,
            files: &files,
            dir_path: "/home/me",
            query: "pro",
            dirs_only: true,
            show_hidden: false,
            display_prefix: "/home/me/",
            windows_style: false,
            limit: 10,
        });
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].value, "/home/me/projects/");
        assert_eq!(hits[0].detail.as_deref(), Some("history"));
    }

    #[test]
    fn registry_routes_cd_to_dir_completer_and_others_to_default() {
        let registry = CompleterRegistry::new();
        let cd = registry.resolve(Some("cd"), false);
        let other = registry.resolve(Some("git"), false);
        assert_eq!(cd.id(), "local-dir");
        assert_eq!(other.id(), "local-path");
        assert!(matcher::is_cd_command("Set-Location"));
    }
}
