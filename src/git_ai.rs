//! git_ai —— `git commit` 时由 AI 根据暂存区改动生成提交信息。
//!
//! 前端拦截用户敲下的 `git commit` 回车后弹右下角气泡；用户确认后调用本命令：
//! 1. 按会话类型读取暂存区 diff——本地会话直接跑 `git` 进程，SSH 会话复用
//!    底层 russh Handle 开独立 exec channel（与 monitor / key_push 同模式）；
//! 2. 把 diff（截断后）与可选补充说明交给 OpenAI 兼容接口，生成一条提交信息；
//! 3. 只返回纯文本，由前端写回终端执行 `git commit -m "..."`，保证提交过程与输出
//!    仍然发生在用户正在看的那个 shell 里（保留 git 配置、别名与交互输出）。
//!
//! 约束：只读取改动（`git diff --staged`；命令带 `-a/--all` 时读 `git diff HEAD`），
//! 不执行任何写操作；diff 限长，避免超大改动撑爆模型上下文；远端输出按字节上限收集，
//! 防止异常仓库刷爆内存。

use serde_json::json;
use tauri::{AppHandle, State};

use crate::config::ConfigState;
use crate::session::ssh::SshHandler;
use crate::session::SessionRegistry;

/// 交给模型的 diff 字符上限（按字符截断，避免切碎中文）
const MAX_DIFF_CHARS: usize = 12_000;
/// 远端 exec 通道 stdout 的字节收集上限（超限即停止读取）
const MAX_REMOTE_BYTES: usize = 512 * 1024;

/// 生成提交信息的系统提示词：只输出一行纯文本，方便前端直接作为 `-m` 参数。
const COMMIT_SYSTEM_PROMPT: &str = r#"你是 git 提交信息助手。用户会提供暂存区 diff（可能被截断），请据此生成一条提交信息。

输出要求：
- 只输出提交信息本身：一行纯文本，不要代码块、不要引号、不要前缀说明或解释。
- 遵循 Conventional Commits 风格（如 feat: / fix: / docs: / refactor: / test: / chore:），前缀后用中文描述。
- 用祈使语气概括这次改动的目的，不超过 72 个字符；不要以句号结尾。
- 如果 diff 同时包含多种改动，抓住最主要的一处；信息不足时生成一条通用的合理描述，不要编造具体功能名。
- 不要输出或索要任何密钥、密码等敏感信息。"#;

/// 远端 exec：开独立 channel 执行命令，收集 stdout（限长）与 stderr。
async fn run_ssh(
    handle: &russh::client::Handle<SshHandler>,
    cmd: &str,
) -> Result<(String, String), String> {
    let mut chan = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("开远端执行通道失败：{e}"))?;
    chan.exec(true, cmd)
        .await
        .map_err(|e| format!("远端执行命令失败：{e}"))?;

    let mut out = String::new();
    let mut err = String::new();
    loop {
        match chan.wait().await {
            Some(russh::ChannelMsg::Data { data }) => {
                if out.len() < MAX_REMOTE_BYTES {
                    out.push_str(&String::from_utf8_lossy(&data));
                }
            }
            Some(russh::ChannelMsg::ExtendedData { data, ext: 1 }) => {
                if err.len() < 4_000 {
                    err.push_str(&String::from_utf8_lossy(&data));
                }
            }
            Some(russh::ChannelMsg::Close | russh::ChannelMsg::Eof) | None => break,
            _ => {}
        }
    }
    Ok((out, err))
}

/// POSIX shell 单引号转义（用于远端 `cd -- '...'`）。
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// 本地执行 git 并回收输出（阻塞调用放在 spawn_blocking 里，避免卡住异步运行时）。
/// `all` = 命令带 `-a/--all`：此时改动还没进暂存区，用 `git diff HEAD` 覆盖已跟踪文件的全部改动。
fn run_local_git(cwd: &str, all: bool) -> Result<(String, String), String> {
    let mut cmd = std::process::Command::new("git");
    cmd.args(["-c", "core.quotepath=false", "diff"]);
    cmd.arg(if all { "HEAD" } else { "--staged" });
    cmd.args(["--no-color", "--no-ext-diff"]);
    if !cwd.trim().is_empty() {
        cmd.current_dir(cwd.trim());
    }
    let output = cmd
        .output()
        .map_err(|e| format!("执行 git 失败（请确认已安装 git）：{e}"))?;
    Ok((
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

/// 按字符截断（保留前 max 个字符，尾部加省略标记）。
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("\n…（diff 过长，已截断）");
    out
}

/// 清洗模型输出：去掉代码围栏/首尾引号，只保留第一行有效文本。
fn sanitize_message(raw: &str) -> String {
    let mut text = raw.trim();
    // 模型偶尔仍会包一层代码块：取第一个围栏内的内容
    if text.starts_with("```") {
        if let Some(start) = text.find('\n') {
            let body = &text[start + 1..];
            text = body.split("```").next().unwrap_or(body).trim();
        }
    }
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let cleaned = line
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '“' | '”' | '‘' | '’'))
        .trim();
    cleaned.chars().take(200).collect()
}

/// 根据暂存区 diff 生成一条 git 提交信息。
///
/// `cwd`：会话当前目录（前端按 cd 记录/文件面板推算；为空时本地回退到 shell 进程目录）；
/// `all`：命令带 `-a/--all`，改动尚未进暂存区，改读 `git diff HEAD`。
#[tauri::command]
pub async fn ai_git_commit_message(
    app: AppHandle,
    config: State<'_, ConfigState>,
    registry: State<'_, SessionRegistry>,
    session_id: String,
    cwd: String,
    all: bool,
) -> Result<String, String> {
    let ssh_handle = registry.get_ssh_handle(&session_id);
    let local_cwd = if ssh_handle.is_some() {
        String::new()
    } else {
        // 本地会话：前端没算出口录时回退到 shell 进程 cwd
        let trimmed = cwd.trim();
        if trimmed.is_empty() {
            registry
                .process_cwd(&session_id)
                .ok()
                .flatten()
                .unwrap_or_default()
        } else {
            trimmed.to_string()
        }
    };

    let (stdout, stderr) = if let Some(handle) = ssh_handle {
        let range = if all { "HEAD" } else { "--staged" };
        let mut cmd =
            format!("git -c core.quotepath=false diff {range} --no-color --no-ext-diff");
        if !cwd.trim().is_empty() {
            cmd = format!("cd -- {} && {cmd}", sh_quote(cwd.trim()));
        }
        run_ssh(&handle, &cmd).await?
    } else {
        // 会话不存在时仍允许执行？不允许：避免对任意目录跑 git
        if !registry.contains(&session_id) {
            return Err("目标会话不存在或已结束".into());
        }
        tauri::async_runtime::spawn_blocking(move || run_local_git(&local_cwd, all))
            .await
            .map_err(|e| format!("git 执行任务失败：{e}"))??
    };

    let diff = stdout.trim();
    if diff.is_empty() {
        let detail = stderr.trim();
        if detail.is_empty() {
            return Err(if all {
                "没有可提交的改动（git diff HEAD 为空）".into()
            } else {
                "暂存区没有改动：请先 git add 再提交".into()
            });
        }
        return Err(format!("读取暂存区失败：{}", truncate_chars(detail, 300)));
    }

    let cfg = config.ai_config();
    let key = crate::ai::api_key(&app);
    let user = format!(
        "[待提交改动 diff]\n{}",
        truncate_chars(diff, MAX_DIFF_CHARS)
    );
    let messages = vec![
        json!({ "role": "system", "content": COMMIT_SYSTEM_PROMPT }),
        json!({ "role": "user", "content": user }),
    ];
    let content = crate::ai::request_chat(&cfg, &key, messages, Some(512)).await?;
    let message = sanitize_message(&content);
    if message.is_empty() {
        return Err("AI 没有返回可用的提交信息，请重试".into());
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_fences_and_quotes() {
        assert_eq!(sanitize_message("feat: 新增登录页"), "feat: 新增登录页");
        assert_eq!(
            sanitize_message("```\nfix: 修复崩溃\n```"),
            "fix: 修复崩溃"
        );
        assert_eq!(sanitize_message("\"chore: 清理日志\"\n"), "chore: 清理日志");
        assert_eq!(sanitize_message("  \n\n"), "");
    }

    #[test]
    fn sanitize_keeps_first_non_empty_line() {
        assert_eq!(
            sanitize_message("feat: 第一行\n第二行说明"),
            "feat: 第一行"
        );
    }

    #[test]
    fn sh_quote_escapes_single_quote() {
        assert_eq!(sh_quote("/tmp/a b"), "'/tmp/a b'");
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }
}
