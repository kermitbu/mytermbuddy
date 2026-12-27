//! completion::matcher —— 补全引擎的纯函数层。
//!
//! 负责与 I/O 无关的全部逻辑：按光标拆出当前 token、把 token 解析成「要列举的目录 +
//! 末段过滤词 + 展示前缀」、目录条目打分排序（前缀 / 子串 / 子序列 / Levenshtein 兜底 +
//! frecency 加权）、隐藏文件过滤与公共前缀计算。本地与远程补全器共用同一套规则，
//! 保证同一输入在两侧得到一致的排序与补全结果。

use std::collections::HashMap;

/// 当前光标所在的参数 token（字符偏移，非字节偏移）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSpan {
    /// 起点（含）：光标前最近一个空白之后
    pub start: usize,
    /// 终点（不含）：光标后最近一个空白之前
    pub end: usize,
    /// token 原文（`line[start..end]` 的字符内容）
    pub text: String,
}

/// 按 Unicode 字符偏移把命令行拆出光标所在的 token。
///
/// # 参数
/// - `line`：当前命令行完整文本。
/// - `cursor`：光标位置，按 Unicode 标量字符计数（前端用 `Array.from(line).length` 计算）。
///
/// # 返回
/// token 的字符起止位置与文本；光标位于空白处时返回空 token（start == end）。
pub fn split_token(line: &str, cursor: usize) -> TokenSpan {
    let chars: Vec<char> = line.chars().collect();
    let cursor = cursor.min(chars.len());
    let mut start = cursor;
    while start > 0 && !chars[start - 1].is_whitespace() {
        start -= 1;
    }
    let mut end = cursor;
    while end < chars.len() && !chars[end].is_whitespace() {
        end += 1;
    }
    TokenSpan {
        start,
        end,
        text: chars[start..end].iter().collect(),
    }
}

/// 取 token 之前的第一个词作为当前命令名；正在输入第一个词（前面没有内容）返回 None。
pub fn command_before(line: &str, token_start: usize) -> Option<String> {
    let before: String = line.chars().take(token_start).collect();
    let trimmed = before.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.split_whitespace().next().map(str::to_string)
}

/// 是否为 cd 类目录命令（与前端既有 cd 识别口径一致，大小写不敏感）。
pub fn is_cd_command(command: &str) -> bool {
    matches!(
        command.trim().to_ascii_lowercase().as_str(),
        "cd" | "chdir" | "pushd" | "set-location" | "sl"
    )
}

/// 非 cd 命令只在参数看起来像路径时才做文件/目录补全，避免对普通参数（`git st`）
/// 产生无关的文件名候选，与既有历史参数提示抢位。
pub fn looks_like_path(token: &str) -> bool {
    let t = token.trim();
    t.starts_with('/')
        || t.starts_with('\\')
        || t.starts_with("./")
        || t.starts_with("../")
        || t.starts_with(".\\")
        || t.starts_with("..\\")
        || t.starts_with('~')
        || is_drive_prefix(t)
}

/// 判断字符串是否以 Windows 盘符前缀开头（如 `C:` / `C:/` / `C:\`）。
fn is_drive_prefix(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// 把 token 拆解成「列举目录 + 末段过滤词 + 展示前缀」。
///
/// # 参数
/// - `token`：光标所在 token 原文。
/// - `cwd`：当前工作目录（shell 视角绝对路径，可为空）。
/// - `home`：用户主目录（shell 视角绝对路径，可为空；`~` 展开用）。
/// - `windows_style`：本地 Windows 路径规则（同时认 `/` 与 `\`、盘符与 UNC）；
///   远程 SFTP 固定 false（只认 `/`）。
///
/// # 返回
/// - `display_prefix`：token 中过滤词之前的原文前缀（保留 `~/`、`./`、`/`、`C:/` 等写法），
///   候选 `value = display_prefix + name (+ "/")`；
/// - `query`：末段过滤词；
/// - `dir_path`：要列举的目录绝对路径（已折叠 `.` / `..`，`~` 已展开）。
///
/// 无法解析（单独的 `~`、主目录未知、基准目录未知等）返回 None，由调用方静默不提示。
pub fn parse_path_query(
    token: &str,
    cwd: &str,
    home: &str,
    windows_style: bool,
) -> Option<PathQuery> {
    // 去掉首尾引号再解析：候选值替换整个 token，不再回填引号
    let trimmed = token.trim();
    let mut unquoted = trimmed;
    if let Some(rest) = unquoted
        .strip_prefix('"')
        .or_else(|| unquoted.strip_prefix('\''))
    {
        unquoted = rest;
    }
    if let Some(rest) = unquoted
        .strip_suffix('"')
        .or_else(|| unquoted.strip_suffix('\''))
    {
        unquoted = rest;
    }
    if unquoted.is_empty() {
        // `cd ` 后空参数：列当前目录（cwd 未知时回退 home）
        let base = if !cwd.trim().is_empty() { cwd } else { home };
        let dir_path = normalize_path(base, windows_style);
        if dir_path.is_empty() {
            return None;
        }
        return Some(PathQuery {
            display_prefix: String::new(),
            query: String::new(),
            dir_path,
        });
    }
    if unquoted == "~" {
        // 单独的 `~` 已表达回主目录的意图，不再补全
        return None;
    }
    // `~/`（Windows 也接受 `~\`）展开到 home；其它以 `~` 开头的写法（如 `~user`）不处理
    let tilde_rest = unquoted.strip_prefix("~/").or_else(|| {
        if windows_style {
            unquoted.strip_prefix("~\\")
        } else {
            None
        }
    });
    if unquoted.starts_with('~') && tilde_rest.is_none() {
        return None;
    }

    // 找最后一个路径分隔符，把 token 拆成前缀（含分隔符）与末段过滤词
    let chars: Vec<char> = unquoted.chars().collect();
    let last_sep = chars
        .iter()
        .rposition(|c| *c == '/' || (windows_style && *c == '\\'));
    let (prefix_raw, query): (String, String) = match last_sep {
        Some(idx) => (
            chars[..=idx].iter().collect(),
            chars[idx + 1..].iter().collect(),
        ),
        None => (String::new(), unquoted.to_string()),
    };

    let display_prefix = prefix_raw.clone();
    let dir_path = if let Some(rest) = tilde_rest {
        if home.trim().is_empty() {
            return None;
        }
        // `~/a/b/`：把 `~/` 后的部分接到 home 下；rest 可能含后续路径段
        let (rest_dir, _) = match rest.rfind(|c| c == '/' || (windows_style && c == '\\')) {
            Some(idx) => (&rest[..=idx], &rest[idx + 1..]),
            None => ("", rest),
        };
        let joined = if rest_dir.is_empty() {
            home.to_string()
        } else {
            format!("{}/{}", home.trim_end_matches(['/', '\\']), rest_dir)
        };
        normalize_path(&joined, windows_style)
    } else if prefix_raw.is_empty() {
        // 相对路径的裸末段（`cd us`）：基准取 cwd，cwd 未知回退 home
        let base = if !cwd.trim().is_empty() { cwd } else { home };
        if base.trim().is_empty() {
            return None;
        }
        normalize_path(base, windows_style)
    } else if is_absolute_path(&prefix_raw, windows_style) {
        normalize_path(&prefix_raw, windows_style)
    } else {
        let base = if !cwd.trim().is_empty() { cwd } else { home };
        if base.trim().is_empty() {
            return None;
        }
        let joined = format!("{}/{}", base.trim_end_matches(['/', '\\']), prefix_raw);
        normalize_path(&joined, windows_style)
    };
    if dir_path.is_empty() {
        return None;
    }
    Some(PathQuery {
        display_prefix,
        query,
        dir_path,
    })
}

/// 解析后的路径补全目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathQuery {
    pub display_prefix: String,
    pub query: String,
    pub dir_path: String,
}

/// 判断路径写法是否为绝对路径（本地兼容盘符与 UNC；POSIX/远程只认 `/` 开头）。
pub fn is_absolute_path(path: &str, windows_style: bool) -> bool {
    if path.starts_with('/') {
        return true;
    }
    if !windows_style {
        return false;
    }
    path.starts_with('\\')
        || path.starts_with("//")
        || (is_drive_prefix(path)
            && path
                .as_bytes()
                .get(2)
                .is_some_and(|b| *b == b'/' || *b == b'\\'))
}

/// 折叠 `.` / `..` 并统一分隔符；保留根（POSIX `/`、Windows `C:/`、UNC `//`）。
pub fn normalize_path(raw: &str, windows_style: bool) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    let normalized = if windows_style {
        raw.replace('\\', "/")
    } else {
        raw.to_string()
    };
    let bytes = normalized.as_bytes();
    let (root, rest) = if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && windows_style
    {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        (
            format!("{drive}:/"),
            normalized[2..].trim_start_matches('/'),
        )
    } else if normalized.starts_with("//") {
        ("//".to_string(), normalized.trim_start_matches('/'))
    } else if let Some(rest) = normalized.strip_prefix('/') {
        ("/".to_string(), rest)
    } else {
        (String::new(), normalized.as_str())
    };
    let mut stack: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            stack.pop();
            continue;
        }
        stack.push(seg);
    }
    let joined = stack.join("/");
    if root.is_empty() {
        joined
    } else if joined.is_empty() {
        root
    } else {
        format!("{root}{joined}")
    }
}

/// 把父目录与条目名拼成绝对路径（统一 `/` 并折叠），用作 frecency 键与候选 path。
pub fn join_display_path(dir: &str, name: &str, windows_style: bool) -> String {
    let base = dir.trim_end_matches(['/', '\\']);
    let joined = if base.is_empty() {
        format!("/{name}")
    } else {
        format!("{base}/{name}")
    };
    normalize_path(&joined, windows_style)
}

/// 目录条目（本地 / 远程统一表示，供打分排序复用）。
#[derive(Debug, Clone)]
pub struct EntryInfo {
    pub name: String,
    pub is_dir: bool,
    pub hidden: bool,
    /// 绝对路径（本地统一 `/` 风格；远程为 POSIX 路径）
    pub abs_path: String,
}

/// 排序后的候选（尚不含完整 token 替换逻辑，由调用方转成对外候选结构）。
#[derive(Debug, Clone)]
pub struct RankedCandidate {
    /// 替换当前 token 的完整文本（含展示前缀与目录尾部 `/`）
    pub value: String,
    /// 列表展示名（仅条目名）
    pub display: String,
    pub is_dir: bool,
    pub hidden: bool,
    /// 绝对路径（frecency 记录键）
    pub path: String,
    pub score: f64,
    /// 命中来源：prefix / fuzzy / levenshtein / frecency
    pub source: &'static str,
}

/// 判断本次补全是否纳入隐藏条目。
///
/// 设置开关打开时一律纳入；关闭时，只要用户正在输入的末段以 `.` 开头（`cd .co`、
/// `cd ~/config/.`）也纳入——这类输入已经明确在敲点目录，再要求先去设置里开开关不合理。
/// 末段为空或非点开头时仍只列非隐藏条目，避免 `cd ` 空参时列表被 `.cache`、`.config`
/// 这类点目录挤占。
///
/// # 参数
/// - `configured`：设置项 `suggestHiddenFiles` 的取值。
/// - `query`：光标所在 token 的末段过滤词（可为空）。
pub fn include_hidden(configured: bool, query: &str) -> bool {
    configured || query.starts_with('.')
}

/// 对目录条目打分并排序。
///
/// # 参数
/// - `entries`：已列举出的目录条目。
/// - `query`：末段过滤词（可为空）。
/// - `dirs_only`：cd 补全只保留目录；其它命令保留目录与文件。
/// - `show_hidden`：是否包含隐藏条目（`.` 开头或 Windows 隐藏属性）。
/// - `frecency`：绝对路径 → frecency 分值（由 `frecency` 模块按访问频率与最近使用时间算出）。
/// - `display_prefix`：候选值前缀（如 `/`、`~/`、`./`、`C:/`）。
/// - `limit`：最多返回条数。
///
/// # 返回
/// 按分数降序、同分按名称升序排列的候选；无任何匹配且 query 非空时，用 Levenshtein
/// 编辑距离 ≤2 的条目兜底（拼写纠错）。
pub fn rank_entries(
    entries: &[EntryInfo],
    query: &str,
    dirs_only: bool,
    show_hidden: bool,
    frecency: &HashMap<String, f64>,
    display_prefix: &str,
    limit: usize,
) -> Vec<RankedCandidate> {
    let query_lower = query.to_lowercase();
    let pool: Vec<&EntryInfo> = entries
        .iter()
        .filter(|entry| show_hidden || !entry.hidden)
        .filter(|entry| !dirs_only || entry.is_dir)
        .collect();

    let mut scored: Vec<(f64, bool, &EntryInfo, &'static str)> = Vec::new();
    if query_lower.is_empty() {
        for entry in &pool {
            let boost = frecency_boost(frecency.get(&entry.abs_path).copied().unwrap_or(0.0));
            scored.push((
                500.0 + boost,
                boost > 0.0,
                *entry,
                if boost > 0.0 { "frecency" } else { "prefix" },
            ));
        }
    } else {
        for entry in &pool {
            let name_lower = entry.name.to_lowercase();
            let Some((base, kind)) = match_score(&query_lower, &name_lower) else {
                continue;
            };
            let boost = frecency_boost(frecency.get(&entry.abs_path).copied().unwrap_or(0.0));
            let source = if boost > 0.0 { "frecency" } else { kind };
            scored.push((base + boost, boost > 0.0, *entry, source));
        }
        if scored.is_empty() {
            // 拼写纠错兜底：只在没有任何前缀/子串/子序列命中时启用，避免污染正常结果
            let max_dist = if query_lower.chars().count() <= 4 {
                1
            } else {
                2
            };
            for entry in &pool {
                let name_lower = entry.name.to_lowercase();
                let dist = levenshtein(&query_lower, &name_lower);
                if dist == 0 || dist > max_dist {
                    continue;
                }
                let boost = frecency_boost(frecency.get(&entry.abs_path).copied().unwrap_or(0.0));
                scored.push((
                    300.0 - (dist as f64) * 60.0 + boost,
                    false,
                    *entry,
                    "levenshtein",
                ));
            }
        }
    }

    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.2.name.cmp(&b.2.name))
    });
    scored.truncate(limit);
    scored
        .into_iter()
        .map(|(score, _, entry, source)| RankedCandidate {
            value: format!(
                "{display_prefix}{}{}",
                entry.name,
                if entry.is_dir { "/" } else { "" }
            ),
            display: entry.name.clone(),
            is_dir: entry.is_dir,
            hidden: entry.hidden,
            path: entry.abs_path.clone(),
            score,
            source,
        })
        .collect()
}

/// frecency 加权上限：匹配级别差异（前缀 1000 vs 子串 700）必须大于加权，避免常用
/// 但只是子串命中的目录反超前缀命中；同时常用目录在同级内优先。
fn frecency_boost(raw: f64) -> f64 {
    (raw * 12.0).min(240.0)
}

/// 单条名称匹配打分：前缀 > 子串 > 子序列；不匹配返回 None。
fn match_score(query_lower: &str, name_lower: &str) -> Option<(f64, &'static str)> {
    if name_lower.starts_with(query_lower) {
        let len_penalty = name_lower.chars().count() as f64 * 0.1;
        return Some((1000.0 - len_penalty, "prefix"));
    }
    if let Some(pos) = name_lower.find(query_lower) {
        let pos_penalty = name_lower[..pos].chars().count() as f64 * 2.0;
        return Some((700.0 - pos_penalty, "fuzzy"));
    }
    if is_subsequence(query_lower, name_lower) {
        return Some((400.0, "fuzzy"));
    }
    None
}

/// 判断 `needle` 是否为 `haystack` 的子序列（字符按顺序出现，可不连续）。
fn is_subsequence(needle: &str, haystack: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let mut chars = haystack.chars();
    for want in needle.chars() {
        if !chars.any(|c| c == want) {
            return false;
        }
    }
    true
}

/// 按 Unicode 字符计算 Levenshtein 编辑距离（插入 / 删除 / 替换各计 1）。
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// 候选替换值的公共前缀（按 Unicode 字符比较，避免切坏多字节字符）。
pub fn common_prefix(values: &[String]) -> String {
    let Some(first) = values.first() else {
        return String::new();
    };
    let mut prefix: Vec<char> = first.chars().collect();
    for value in values.iter().skip(1) {
        let chars: Vec<char> = value.chars().collect();
        let same = prefix
            .iter()
            .zip(chars.iter())
            .take_while(|(a, b)| a == b)
            .count();
        prefix.truncate(same);
        if prefix.is_empty() {
            break;
        }
    }
    prefix.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn include_hidden_needs_setting_or_dot_prefix() {
        // 设置关闭：空参与非点开头都不列隐藏，避免 `cd ` 列表被点目录挤占
        assert!(!include_hidden(false, ""));
        assert!(!include_hidden(false, "Work"));
        assert!(!include_hidden(false, "config"));
        // 设置关闭但末段以 `.` 开头：说明用户正在敲点目录，纳入隐藏
        assert!(include_hidden(false, "."));
        assert!(include_hidden(false, ".co"));
        // 设置打开：一律纳入
        assert!(include_hidden(true, ""));
        assert!(include_hidden(true, "Work"));
    }

    #[test]
    fn split_token_handles_cursor_in_middle() {
        let span = split_token("cd /usr/bin", 7);
        assert_eq!(span.start, 3);
        assert_eq!(span.end, 11);
        assert_eq!(span.text, "/usr/bin");
        // 光标停在空格后：空 token，起点终点都在光标处
        let span = split_token("cd ", 3);
        assert_eq!((span.start, span.end, span.text.as_str()), (3, 3, ""));
    }

    #[test]
    fn parse_path_query_splits_absolute_and_relative() {
        let q = parse_path_query("/us", "/home/me", "/home/me", false).unwrap();
        assert_eq!(q.dir_path, "/");
        assert_eq!(q.query, "us");
        assert_eq!(q.display_prefix, "/");

        let q = parse_path_query("us", "/home/me", "/home/me", false).unwrap();
        assert_eq!(q.dir_path, "/home/me");
        assert_eq!(q.query, "us");
        assert_eq!(q.display_prefix, "");

        let q = parse_path_query("~/pro", "/home/me", "/home/me", false).unwrap();
        assert_eq!(q.dir_path, "/home/me");
        assert_eq!(q.query, "pro");
        assert_eq!(q.display_prefix, "~/");

        let q = parse_path_query("", "/home/me", "/home/me", false).unwrap();
        assert_eq!(q.dir_path, "/home/me");
        assert_eq!(q.query, "");
        assert!(parse_path_query("~", "/home/me", "/home/me", false).is_none());
    }

    #[test]
    fn parse_path_query_maps_windows_drive_and_relative() {
        let q = parse_path_query("C:\\Us", "C:/work", "C:/Users/demo", true).unwrap();
        assert_eq!(q.dir_path, "C:/");
        assert_eq!(q.query, "Us");
        assert_eq!(q.display_prefix, "C:\\");
        let q = parse_path_query("../src/a", "C:/work/proj", "", true).unwrap();
        assert_eq!(q.dir_path, "C:/work/src");
        assert_eq!(q.query, "a");
        assert_eq!(q.display_prefix, "../src/");
    }

    #[test]
    fn rank_prefers_prefix_then_frecency_and_filters_hidden() {
        let entries = vec![
            EntryInfo {
                name: "usr".into(),
                is_dir: true,
                hidden: false,
                abs_path: "/usr".into(),
            },
            EntryInfo {
                name: "user".into(),
                is_dir: true,
                hidden: false,
                abs_path: "/user".into(),
            },
            EntryInfo {
                name: ".hidden".into(),
                is_dir: true,
                hidden: true,
                abs_path: "/.hidden".into(),
            },
            EntryInfo {
                name: "file.txt".into(),
                is_dir: false,
                hidden: false,
                abs_path: "/file.txt".into(),
            },
        ];
        let mut freq = HashMap::new();
        freq.insert("/user".to_string(), 20.0);
        let hits = rank_entries(&entries, "us", true, false, &freq, "/", 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].display, "user");
        assert_eq!(hits[0].value, "/user/");
        assert_eq!(hits[0].source, "frecency");
        assert_eq!(hits[1].display, "usr");
        // 开启隐藏文件后才会出现 .hidden
        let with_hidden = rank_entries(&entries, "", true, true, &freq, "/", 10);
        assert!(with_hidden.iter().any(|c| c.display == ".hidden"));
        // 非 cd 补全保留文件
        let files = rank_entries(&entries, "file", false, false, &freq, "/", 10);
        assert_eq!(files[0].display, "file.txt");
        assert_eq!(files[0].value, "/file.txt");
    }

    #[test]
    fn rank_falls_back_to_levenshtein_when_no_match() {
        let entries = vec![
            EntryInfo {
                name: "usr".into(),
                is_dir: true,
                hidden: false,
                abs_path: "/usr".into(),
            },
            EntryInfo {
                name: "var".into(),
                is_dir: true,
                hidden: false,
                abs_path: "/var".into(),
            },
        ];
        let hits = rank_entries(&entries, "usrr", true, false, &HashMap::new(), "/", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].display, "usr");
        assert_eq!(hits[0].source, "levenshtein");
    }

    #[test]
    fn common_prefix_respects_unicode_chars() {
        let values = vec!["/usr/".to_string(), "/usr2/".to_string()];
        assert_eq!(common_prefix(&values), "/usr");
        let values = vec!["中文目录/".to_string(), "中文设置/".to_string()];
        assert_eq!(common_prefix(&values), "中文");
        assert_eq!(levenshtein("kitten", "sitting"), 3);
    }
}
