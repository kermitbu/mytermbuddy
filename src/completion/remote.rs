//! completion::remote —— SSH 远程目录补全器（持久 SFTP 会话 + LRU/TTL 缓存 + 回源流式刷新）。
//!
//! 关键设计（为什么这样选）：
//! - 复用 `SessionRegistry` 里已打开的 russh Handle，在同一 SSH 连接上按会话懒建一条常驻
//!   SFTP subsystem 会话（`Arc<tokio::sync::Mutex<SftpSession>>`），补全请求共享它，
//!   不再每次补全新开 channel / 新建连接；远端目录读取用 SFTP readdir，比开 shell 执行
//!   `ls` / `compgen` / `find` 少一次 shell 启动与文本解析，也更适合交互式低延迟查询。
//! - 目录缓存按 `host_id:path` 全局共享，容量 256、TTL 30 秒（`lru` crate 提供 LRU 淘汰，
//!   TTL 在读取时按条目时间戳判断），同一主机的多个会话共用一份缓存。
//! - 补全时先返回缓存结果（0ms 延迟），同时后台发 SFTP 回源，拿到结果后通过
//!   `completion-updated` 事件原地刷新；缓存未命中时最多等待 300ms，超时先用 frecency
//!   历史兜底，不让用户干等；回源结果按首屏 + 分片流式推给前端。
//! - 所有网络操作跑在 tokio 任务内，超时只取消等待、不中断 SFTP 会话上的在途请求，
//!   避免共享会话协议状态错乱；读取失败会摘除池中会话并在下一次请求重建。

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use lru::LruCache;
use russh::client::Handle;
use russh_sftp::client::SftpSession;
use tauri::{AppHandle, Emitter};
use tokio::sync::{oneshot, Mutex as AsyncMutex};

use super::matcher::{
    common_prefix, include_hidden, join_display_path, looks_like_path, normalize_path,
    parse_path_query, rank_entries, EntryInfo,
};
use super::{
    candidates_from_ranked, fallback_candidates_from_frecency, scope_for, Completer,
    CompleterFuture, CompleterResult, CompletionCandidate, CompletionContext, CompletionKind,
    CompletionSource, CompletionUpdate, MAX_CANDIDATES,
};
use crate::session::ssh::SshHandler;

/// 远端未命中缓存时，命令最多等待的时长；超时即返回 frecency 兜底并转后台事件刷新。
pub const REMOTE_WAIT_TIMEOUT: Duration = Duration::from_millis(300);
/// 单次 SFTP 读取的网络超时（后台任务内），防止连接半死时任务永久挂住。
pub const REMOTE_NETWORK_TIMEOUT: Duration = Duration::from_secs(5);
/// 目录缓存 TTL：超过后视为过期，回源刷新前不再直接命中。
pub const CACHE_TTL: Duration = Duration::from_secs(30);
/// 目录缓存容量（按 host:path 计）。
pub const CACHE_CAPACITY: usize = 256;
/// 首屏返回候选数；其余通过事件分片流式追加。
pub const FIRST_PAGE: usize = 30;
/// 流式分片大小。
pub const STREAM_CHUNK: usize = 30;

/// 缓存条目：不可变条目数组 + 写入时间（TTL 判定用）。
struct CacheEntry {
    entries: Arc<Vec<EntryInfo>>,
    fetched_at: Instant,
}

/// 远程补全共享状态：SFTP 会话池、目录 LRU/TTL 缓存、远端 home 缓存。
pub struct RemoteCompletionState {
    /// session_id → 常驻 SFTP 会话（复用同一 SSH 连接，不重复认证）
    sftp_pool: AsyncMutex<HashMap<String, Arc<AsyncMutex<SftpSession>>>>,
    /// `host_id:path` → 目录条目缓存
    cache: AsyncMutex<LruCache<String, CacheEntry>>,
    /// session_id → 远端 home（`~` 展开用；SFTP canonicalize(".") 结果）
    homes: StdMutex<HashMap<String, String>>,
}

impl RemoteCompletionState {
    /// 创建空状态：SFTP 会话与缓存均按需懒初始化。
    pub fn new() -> Self {
        let capacity = NonZeroUsize::new(CACHE_CAPACITY).unwrap_or(NonZeroUsize::MIN);
        Self {
            sftp_pool: AsyncMutex::new(HashMap::new()),
            cache: AsyncMutex::new(LruCache::new(capacity)),
            homes: StdMutex::new(HashMap::new()),
        }
    }

    /// 读取未过期的缓存条目；过期条目顺手淘汰。
    async fn get_cached(&self, key: &str) -> Option<Arc<Vec<EntryInfo>>> {
        let mut cache = self.cache.lock().await;
        let entry = cache.get(key)?;
        if entry.fetched_at.elapsed() <= CACHE_TTL {
            return Some(entry.entries.clone());
        }
        cache.pop(key);
        None
    }

    /// 写入缓存（覆盖旧值并刷新 LRU 顺序）。
    async fn put_cache(&self, key: String, entries: Arc<Vec<EntryInfo>>) {
        let mut cache = self.cache.lock().await;
        cache.put(
            key,
            CacheEntry {
                entries,
                fetched_at: Instant::now(),
            },
        );
    }

    /// 取该会话的常驻 SFTP 会话；不存在则用同一 russh Handle 开一条 SFTP subsystem。
    /// 并发首建时后到者复用先写入池中的那条，避免同一会话出现两条 SFTP 会话。
    async fn get_or_open_sftp(
        &self,
        session_id: &str,
        handle: &Arc<Handle<SshHandler>>,
    ) -> Result<Arc<AsyncMutex<SftpSession>>, String> {
        if let Some(existing) = self.sftp_pool.lock().await.get(session_id).cloned() {
            return Ok(existing);
        }
        let opened = crate::sftp::open_sftp(handle).await?;
        let new_arc = Arc::new(AsyncMutex::new(opened));
        let mut pool = self.sftp_pool.lock().await;
        if let Some(existing) = pool.get(session_id) {
            return Ok(existing.clone());
        }
        pool.insert(session_id.to_string(), new_arc.clone());
        Ok(new_arc)
    }

    /// 摘除失效的 SFTP 会话（连接断开 / 协议错误后下次请求重建）。
    async fn evict_sftp(&self, session_id: &str) {
        self.sftp_pool.lock().await.remove(session_id);
    }

    /// 读取远端目录条目；连接级失败时摘除常驻会话并重试一次。
    async fn read_entries(
        &self,
        session_id: &str,
        handle: &Arc<Handle<SshHandler>>,
        dir_path: &str,
    ) -> Result<Vec<EntryInfo>, String> {
        let mut last_err = String::new();
        for attempt in 0..2 {
            let sftp_arc = match self.get_or_open_sftp(session_id, handle).await {
                Ok(arc) => arc,
                Err(err) => {
                    last_err = err;
                    break;
                }
            };
            let result = {
                let sftp = sftp_arc.lock().await;
                match sftp.read_dir(dir_path.to_string()).await {
                    Ok(dir) => {
                        let mut entries = Vec::new();
                        for entry in dir {
                            let name = entry.file_name();
                            if name == "." || name == ".." {
                                continue;
                            }
                            let is_dir = entry.file_type().is_dir();
                            let hidden = name.starts_with('.');
                            let abs_path = join_display_path(dir_path, &name, false);
                            entries.push(EntryInfo {
                                name,
                                is_dir,
                                hidden,
                                abs_path,
                            });
                        }
                        Ok(entries)
                    }
                    Err(err) => Err(format!("读取远程目录 {dir_path} 失败: {err}")),
                }
            };
            match result {
                Ok(entries) => return Ok(entries),
                Err(err) => {
                    last_err = err;
                    self.evict_sftp(session_id).await;
                    if attempt == 1 {
                        break;
                    }
                }
            }
        }
        Err(last_err)
    }

    /// 解析远端 home（SFTP canonicalize(".")）并按会话缓存。
    async fn remote_home(
        &self,
        session_id: &str,
        handle: &Arc<Handle<SshHandler>>,
    ) -> Option<String> {
        if let Ok(homes) = self.homes.lock() {
            if let Some(home) = homes.get(session_id) {
                return Some(home.clone());
            }
        }
        let sftp_arc = self.get_or_open_sftp(session_id, handle).await.ok()?;
        let home = {
            let sftp = sftp_arc.lock().await;
            sftp.canonicalize(".").await.ok()?
        };
        if let Ok(mut homes) = self.homes.lock() {
            homes.insert(session_id.to_string(), home.clone());
        }
        Some(home)
    }

    /// 回源读取目录并写入缓存（后台任务 / 超时兜底 / 预取共用）。
    async fn fetch_and_cache(
        &self,
        cache_key: String,
        session_id: String,
        handle: Arc<Handle<SshHandler>>,
        dir_path: String,
    ) -> Result<Arc<Vec<EntryInfo>>, String> {
        let entries = tokio::time::timeout(
            REMOTE_NETWORK_TIMEOUT,
            self.read_entries(&session_id, &handle, &dir_path),
        )
        .await
        .map_err(|_| format!("读取远程目录超时: {dir_path}"))??;
        let arc = Arc::new(entries);
        self.put_cache(cache_key, arc.clone()).await;
        Ok(arc)
    }

    /// 后台预取目录（cd 成功后调用）；已有未过期缓存时跳过。
    pub fn spawn_prefetch(
        self: &Arc<Self>,
        handle: Arc<Handle<SshHandler>>,
        session_id: String,
        host_id: String,
        path: String,
    ) {
        let dir_path = normalize_path(&path, false);
        if dir_path.is_empty() {
            return;
        }
        let host_key = if host_id.trim().is_empty() {
            session_id.clone()
        } else {
            host_id.trim().to_string()
        };
        let cache_key = format!("{host_key}:{dir_path}");
        let state = self.clone();
        tauri::async_runtime::spawn(async move {
            if state.get_cached(&cache_key).await.is_some() {
                return;
            }
            if let Err(err) = state
                .fetch_and_cache(cache_key, session_id, handle, dir_path)
                .await
            {
                log::debug!("补全预取失败（不影响使用）: {err}");
            }
        });
    }
}

impl Default for RemoteCompletionState {
    fn default() -> Self {
        Self::new()
    }
}

/// 一次补全请求的排名参数（回源任务复用，避免重复解析）。
#[derive(Clone)]
struct RankParams {
    dirs_only: bool,
    show_hidden: bool,
    query: String,
    display_prefix: String,
    dir_path: String,
}

/// 该 scope 的 frecency 快照（目录 / 文件 / 合并表）。
#[derive(Clone)]
struct FrecencySnapshot {
    dirs: HashMap<String, f64>,
    files: HashMap<String, f64>,
    merged: HashMap<String, f64>,
}

impl FrecencySnapshot {
    fn load(
        store: &super::frecency::FrecencyStore,
        scope: &str,
        dirs_only: bool,
    ) -> Result<Self, String> {
        let dirs = store.scores(scope, "dir")?;
        let files = if dirs_only {
            HashMap::new()
        } else {
            store.scores(scope, "file")?
        };
        let mut merged = dirs.clone();
        for (path, score) in &files {
            *merged.entry(path.clone()).or_insert(0.0) += *score;
        }
        Ok(Self {
            dirs,
            files,
            merged,
        })
    }
}

/// 流式推送的公共字段。
#[derive(Clone)]
struct StreamBase {
    app: Option<AppHandle>,
    request_id: u64,
    session_id: String,
    kind: CompletionKind,
    common_prefix: String,
    token_start: usize,
    token_end: usize,
    source: CompletionSource,
    degraded: bool,
}

/// 由目录条目生成排序后的候选列表。
fn build_candidates(
    entries: &[EntryInfo],
    params: &RankParams,
    freq: &FrecencySnapshot,
) -> Vec<CompletionCandidate> {
    let ranked = rank_entries(
        entries,
        &params.query,
        params.dirs_only,
        params.show_hidden,
        &freq.merged,
        &params.display_prefix,
        MAX_CANDIDATES,
    );
    candidates_from_ranked(ranked, None)
}

/// 取首屏候选。
fn first_page(all: &[CompletionCandidate]) -> Vec<CompletionCandidate> {
    all.iter().take(FIRST_PAGE).cloned().collect()
}

/// 候选值的公共前缀。
fn candidates_common_prefix(all: &[CompletionCandidate]) -> String {
    let values: Vec<String> = all.iter().map(|c| c.value.clone()).collect();
    common_prefix(&values)
}

/// 把完整候选列表按分片通过 `completion-updated` 推给前端。
///
/// `start` 为起始下标；`first_append` 决定首片是追加（true）还是替换（false）。
/// 最后一片 `loading=false`，前端据此收起加载态。
async fn emit_chunks(
    base: StreamBase,
    all: Vec<CompletionCandidate>,
    start: usize,
    first_append: bool,
) {
    let Some(app) = base.app else {
        return;
    };
    let total = all.len();
    let mut idx = start;
    loop {
        let end = (idx + STREAM_CHUNK).min(total);
        let chunk = all[idx..end].to_vec();
        let last = end >= total;
        let append = if idx == start { first_append } else { true };
        let _ = app.emit(
            "completion-updated",
            CompletionUpdate {
                request_id: base.request_id,
                session_id: base.session_id.clone(),
                kind: base.kind,
                candidates: chunk,
                common_prefix: base.common_prefix.clone(),
                source: base.source,
                degraded: base.degraded,
                loading: !last,
                token_start: base.token_start,
                token_end: base.token_end,
                append,
            },
        );
        if last {
            break;
        }
        idx = end;
        // 让出调度器，分片之间不连续占满 worker
        tokio::task::yield_now().await;
    }
}

/// 在后台任务里流式推送候选。
fn spawn_stream_chunks(
    base: StreamBase,
    all: Vec<CompletionCandidate>,
    start: usize,
    first_append: bool,
) {
    if base.app.is_none() {
        return;
    }
    tauri::async_runtime::spawn(emit_chunks(base, all, start, first_append));
}

/// 回源失败时只更新加载/降级标记（append=true 且空候选，不清空已有列表）。
fn emit_stream_finished_without_candidates(base: &StreamBase, degraded: bool) {
    let Some(app) = &base.app else {
        return;
    };
    let _ = app.emit(
        "completion-updated",
        CompletionUpdate {
            request_id: base.request_id,
            session_id: base.session_id.clone(),
            kind: base.kind,
            candidates: Vec::new(),
            common_prefix: base.common_prefix.clone(),
            source: base.source,
            degraded,
            loading: false,
            token_start: base.token_start,
            token_end: base.token_end,
            append: true,
        },
    );
}

/// 远端超时 / 失败时用 frecency 历史生成兜底候选。
fn fallback_candidates(params: &RankParams, freq: &FrecencySnapshot) -> Vec<CompletionCandidate> {
    fallback_candidates_from_frecency(&super::FallbackQuery {
        dirs: &freq.dirs,
        files: &freq.files,
        dir_path: &params.dir_path,
        query: &params.query,
        dirs_only: params.dirs_only,
        show_hidden: params.show_hidden,
        display_prefix: &params.display_prefix,
        windows_style: false,
        limit: MAX_CANDIDATES,
    })
}

/// 远程目录/文件补全器。
pub struct RemoteDirCompleter {
    pub dirs_only: bool,
}

impl Completer for RemoteDirCompleter {
    fn id(&self) -> &'static str {
        if self.dirs_only {
            "remote-dir"
        } else {
            "remote-path"
        }
    }

    fn complete<'a>(&'a self, ctx: &'a CompletionContext) -> CompleterFuture<'a> {
        Box::pin(async move {
            let dirs_only = self.dirs_only;
            let token_start = ctx.token.start;
            let token_end = ctx.token.end;
            let response_kind = if dirs_only {
                CompletionKind::Dir
            } else {
                CompletionKind::Arg
            };
            let token_text = ctx.token.text.clone();
            if !dirs_only && !looks_like_path(&token_text) {
                return Ok(CompleterResult::empty(
                    response_kind,
                    token_start,
                    token_end,
                    CompletionSource::Remote,
                ));
            }
            let Some(handle) = ctx.ssh_handle.clone() else {
                // 会话未连接 / 已断开：静默返回空，由前端保留原输入
                return Ok(CompleterResult::empty(
                    response_kind,
                    token_start,
                    token_end,
                    CompletionSource::Remote,
                ));
            };
            let request = ctx.request.clone();
            let state = ctx.remote.clone();
            let frecency = ctx.frecency.clone();
            let app = ctx.app.clone();

            // 相对路径需要 cwd，`~` 需要远端 home：缺基准时按需取一次 canonicalize(".")
            let trimmed_token = token_text.trim_start_matches(['"', '\'']);
            let needs_home = request.cwd.trim().is_empty() || trimmed_token.starts_with('~');
            let home = if needs_home {
                state
                    .remote_home(&request.session_id, &handle)
                    .await
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let Some(pq) = parse_path_query(&token_text, &request.cwd, &home, false) else {
                return Ok(CompleterResult::empty(
                    response_kind,
                    token_start,
                    token_end,
                    CompletionSource::Remote,
                ));
            };
            let scope = scope_for(true, &request.host_id);
            let freq = Arc::new(FrecencySnapshot::load(&frecency, &scope, dirs_only)?);
            let params = RankParams {
                dirs_only,
                show_hidden: include_hidden(request.show_hidden, &pq.query),
                query: pq.query,
                display_prefix: pq.display_prefix,
                dir_path: pq.dir_path.clone(),
            };
            let host_key = if request.host_id.trim().is_empty() {
                request.session_id.clone()
            } else {
                request.host_id.trim().to_string()
            };
            let cache_key = format!("{host_key}:{}", pq.dir_path);

            // 路径 1：缓存命中 → 立即返回首屏，后台回源并用事件原地刷新
            if let Some(entries) = state.get_cached(&cache_key).await {
                let all = build_candidates(&entries, &params, &freq);
                let common = candidates_common_prefix(&all);
                let total = all.len();
                let first = first_page(&all);
                let base = StreamBase {
                    app: app.clone(),
                    request_id: request.request_id,
                    session_id: request.session_id.clone(),
                    kind: response_kind,
                    common_prefix: common.clone(),
                    token_start,
                    token_end,
                    source: CompletionSource::Remote,
                    degraded: false,
                };
                let refresh_state = state.clone();
                let refresh_handle = handle.clone();
                let refresh_session = request.session_id.clone();
                let refresh_key = cache_key.clone();
                let refresh_dir = pq.dir_path.clone();
                let refresh_params = params.clone();
                let refresh_freq = freq.clone();
                tauri::async_runtime::spawn(async move {
                    match refresh_state
                        .fetch_and_cache(refresh_key, refresh_session, refresh_handle, refresh_dir)
                        .await
                    {
                        Ok(entries) => {
                            let all = build_candidates(&entries, &refresh_params, &refresh_freq);
                            let mut base = base;
                            base.common_prefix = candidates_common_prefix(&all);
                            spawn_stream_chunks(base, all, 0, false);
                        }
                        Err(err) => {
                            log::debug!("补全缓存回源失败（保留缓存结果）: {err}");
                            let mut base = base;
                            base.degraded = true;
                            emit_stream_finished_without_candidates(&base, true);
                        }
                    }
                });
                return Ok(CompleterResult {
                    kind: response_kind,
                    candidates: first,
                    common_prefix: common,
                    direct_complete: total == 1,
                    source: CompletionSource::Cache,
                    degraded: false,
                    loading: true,
                    token_start,
                    token_end,
                });
            }

            // 路径 2：缓存未命中 → 后台 SFTP 回源，命令最多等 300ms
            let (tx, mut rx) = oneshot::channel();
            let fetch_state = state.clone();
            let fetch_handle = handle.clone();
            let fetch_session = request.session_id.clone();
            let fetch_key = cache_key.clone();
            let fetch_dir = pq.dir_path.clone();
            tauri::async_runtime::spawn(async move {
                let res = fetch_state
                    .fetch_and_cache(fetch_key, fetch_session, fetch_handle, fetch_dir)
                    .await;
                let _ = tx.send(res);
            });

            match tokio::time::timeout(REMOTE_WAIT_TIMEOUT, &mut rx).await {
                Ok(Ok(Ok(entries))) => {
                    let all = build_candidates(&entries, &params, &freq);
                    let common = candidates_common_prefix(&all);
                    let total = all.len();
                    let has_more = total > FIRST_PAGE;
                    let first = first_page(&all);
                    if has_more {
                        let base = StreamBase {
                            app,
                            request_id: request.request_id,
                            session_id: request.session_id,
                            kind: response_kind,
                            common_prefix: common.clone(),
                            token_start,
                            token_end,
                            source: CompletionSource::Remote,
                            degraded: false,
                        };
                        spawn_stream_chunks(base, all, FIRST_PAGE, true);
                    }
                    Ok(CompleterResult {
                        kind: response_kind,
                        candidates: first,
                        common_prefix: common,
                        direct_complete: total == 1,
                        source: CompletionSource::Remote,
                        degraded: false,
                        loading: has_more,
                        token_start,
                        token_end,
                    })
                }
                Ok(Ok(Err(err))) => {
                    log::debug!("远程补全回源失败，使用本地历史兜底: {err}");
                    let cands = fallback_candidates(&params, &freq);
                    Ok(CompleterResult::from_candidates(
                        response_kind,
                        cands,
                        CompletionSource::Fallback,
                        true,
                        false,
                        token_start,
                        token_end,
                    ))
                }
                Ok(Err(_)) => {
                    let cands = fallback_candidates(&params, &freq);
                    Ok(CompleterResult::from_candidates(
                        response_kind,
                        cands,
                        CompletionSource::Fallback,
                        true,
                        false,
                        token_start,
                        token_end,
                    ))
                }
                Err(_) => {
                    // 超过 300ms：先把 frecency 历史兜底返回给前端，后台继续等回源并推事件
                    let late_params = params.clone();
                    let late_freq = freq.clone();
                    let late_base = StreamBase {
                        app,
                        request_id: request.request_id,
                        session_id: request.session_id,
                        kind: response_kind,
                        common_prefix: String::new(),
                        token_start,
                        token_end,
                        source: CompletionSource::Remote,
                        degraded: false,
                    };
                    tauri::async_runtime::spawn(async move {
                        match rx.await {
                            Ok(Ok(entries)) => {
                                let all = build_candidates(&entries, &late_params, &late_freq);
                                let mut base = late_base;
                                base.common_prefix = candidates_common_prefix(&all);
                                spawn_stream_chunks(base, all, 0, false);
                            }
                            Ok(Err(err)) => {
                                log::debug!("补全超时后回源失败: {err}");
                                emit_stream_finished_without_candidates(&late_base, true);
                            }
                            Err(_) => {
                                emit_stream_finished_without_candidates(&late_base, true);
                            }
                        }
                    });
                    let cands = fallback_candidates(&params, &freq);
                    Ok(CompleterResult::from_candidates(
                        response_kind,
                        cands,
                        CompletionSource::Fallback,
                        true,
                        true,
                        token_start,
                        token_end,
                    ))
                }
            }
        })
    }
}
