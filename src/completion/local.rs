//! completion::local —— 本地文件系统目录/文件补全器。
//!
//! 复用 `local_fs` 的 shell 路径翻译（Git Bash `/c`→`C:`、WSL `/mnt/c`→`C:` 与
//! `\\wsl$\...`）与目录列举（Windows 隐藏属性 + `.` 开头隐藏），再交给 `matcher`
//! 统一打分排序。目录 I/O 放进 `spawn_blocking`，避免慢磁盘 / 网络盘阻塞 tokio worker。

use std::collections::HashMap;

use super::matcher::{include_hidden, looks_like_path, parse_path_query, rank_entries};
use super::{
    candidates_from_ranked, entry_infos_from_names, scope_for, Completer, CompleterFuture,
    CompleterResult, CompletionContext, CompletionKind, CompletionSource, MAX_CANDIDATES,
};
use crate::local_fs;

/// 本地目录/文件补全器。
///
/// - `dirs_only=true`：`cd` 系列命令，只列子目录；
/// - `dirs_only=false`：其它命令的路径参数，目录与文件都列（仅 token 像路径时触发）。
pub struct LocalDirCompleter {
    pub dirs_only: bool,
}

impl Completer for LocalDirCompleter {
    fn id(&self) -> &'static str {
        if self.dirs_only {
            "local-dir"
        } else {
            "local-path"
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
            // 非 cd 命令只在参数像路径时补全文件，避免与历史参数提示抢位
            if !dirs_only && !looks_like_path(&token_text) {
                return Ok(CompleterResult::empty(
                    response_kind,
                    token_start,
                    token_end,
                    CompletionSource::Local,
                ));
            }
            let request = ctx.request.clone();
            let frecency = ctx.frecency.clone();
            let home = local_fs::default_shell_cwd()
                .to_string_lossy()
                .replace('\\', "/");
            let ranked = tokio::task::spawn_blocking(move || -> Result<_, String> {
                let Some(pq) = parse_path_query(&token_text, &request.cwd, &home, true) else {
                    return Ok(Vec::new());
                };
                // shell 视角路径 → 本机路径：Git Bash / WSL 的路径翻译统一收在 local_fs
                let native = local_fs::cd_list_path(&request.shell, &pq.dir_path)?;
                let entries = local_fs::list_dir(&native)?;
                let infos = entry_infos_from_names(
                    entries
                        .into_iter()
                        .map(|entry| (entry.name, entry.is_dir, entry.hidden)),
                    &pq.dir_path,
                    true,
                );
                let scope = scope_for(false, "");
                let mut freq: HashMap<String, f64> = frecency.scores(&scope, "dir")?;
                if !dirs_only {
                    for (path, score) in frecency.scores(&scope, "file")? {
                        *freq.entry(path).or_insert(0.0) += score;
                    }
                }
                let ranked = rank_entries(
                    &infos,
                    &pq.query,
                    dirs_only,
                    include_hidden(request.show_hidden, &pq.query),
                    &freq,
                    &pq.display_prefix,
                    MAX_CANDIDATES,
                );
                Ok(ranked)
            })
            .await
            .map_err(|e| format!("本地补全任务失败: {e}"))??;

            let candidates = candidates_from_ranked(ranked, None);
            Ok(CompleterResult::from_candidates(
                response_kind,
                candidates,
                CompletionSource::Local,
                false,
                false,
                token_start,
                token_end,
            ))
        })
    }
}
