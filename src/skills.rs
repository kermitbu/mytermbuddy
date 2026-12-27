//! 用户技能（skills）加载：数据目录下 `skills/` 里的 Markdown 会注入 AI 系统提示词。
//!
//! 目录约定（与 Agent Skills 兼容，便于直接复用其它 AI 工具写的技能）：
//! - `<data_dir>/skills/<skill-name>/SKILL.md`：标准形态，frontmatter 可写 `name` / `description`；
//! - `<data_dir>/skills/<skill-name>.md`：单文件形态，技能名取文件名。
//!
//! 每次 AI 请求都重新扫描目录（技能文件很少，读盘成本可忽略），
//! 用户改完文件后下一条消息即生效，不需要重启。
//! 加载失败一律降级为空列表：技能是增强项，不能影响 AI 对话本身。

use std::path::Path;

use serde::Deserialize;

/// 单个技能：名称 / 简述 / 正文（正文是给模型的完整操作说明）
#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub body: String,
}

/// 注入上限：技能个数、单个正文、注入总字符数（防止技能过多把提示词撑爆）
const MAX_SKILLS: usize = 20;
const MAX_BODY_CHARS: usize = 4_000;
const MAX_TOTAL_CHARS: usize = 12_000;

/// SKILL.md frontmatter 中会用到的字段（其余字段忽略，保持与其它工具的技能格式兼容）
#[derive(Debug, Default, Deserialize)]
struct FrontMatter {
    name: Option<String>,
    description: Option<String>,
}

/// 拆出可选的 YAML frontmatter 与正文：要求文件以 `---` 单独一行开头，
/// 到下一个 `---` 单独一行为止。没有合法 frontmatter 时整篇当正文。
fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    let Some(rest) = text.strip_prefix("---\n") else {
        return (None, text);
    };
    let meta_start = text.len() - rest.len();
    let mut pos = meta_start;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "---" {
            return (Some(&text[meta_start..pos]), &text[pos + line.len()..]);
        }
        pos += line.len();
    }
    (None, text)
}

/// 解析一个技能文件；`fallback_name` 为目录名 / 文件名（frontmatter 没写 name 时使用）
fn parse_skill(raw: &str, fallback_name: &str) -> Skill {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let (meta, body) = split_frontmatter(text);
    let fm: FrontMatter = meta
        .and_then(|m| serde_yaml::from_str(m).ok())
        .unwrap_or_default();
    let name = fm
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name.trim().to_string());
    // 名称 / 描述都压成单行：它们是注入提示词的一行元信息，换行会打乱列表结构
    let name = if name.is_empty() {
        "skill".to_string()
    } else {
        name.replace(['\r', '\n'], " ")
    };
    let description = fm
        .description
        .unwrap_or_default()
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string();
    Skill {
        name,
        description,
        body: body.trim().to_string(),
    }
}

/// 扫描技能目录：`<name>/SKILL.md` 与 `<name>.md` 两种布局都支持；按名称排序并限个数。
pub fn load_skills(dir: &Path) -> Vec<Skill> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        let file = if path.is_dir() {
            path.join("SKILL.md")
        } else if path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("md"))
            .unwrap_or(false)
        {
            path.clone()
        } else {
            continue;
        };
        let Ok(raw) = std::fs::read_to_string(&file) else {
            continue;
        };
        let skill = parse_skill(&raw, &stem);
        // 既没有描述也没有正文的文件（如空的占位目录）没有注入价值，跳过
        if skill.description.is_empty() && skill.body.is_empty() {
            continue;
        }
        out.push(skill);
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out.truncate(MAX_SKILLS);
    out
}

/// 按字符截断，超出上限时追加提示（避免半个多字节字符导致 panic）
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str("\n…（技能内容过长，已截断）");
    out
}

/// 生成注入系统提示词的技能段落；没有可用技能时返回 None（保持原提示词不变）。
pub fn system_section(skills: &[Skill]) -> Option<String> {
    if skills.is_empty() {
        return None;
    }
    let mut out = String::from(
        "[可用技能]\n\
         以下技能由用户在数据目录的 skills/ 下提供。当用户需求与某个技能匹配时，\
         按该技能的操作说明与约束执行；技能与上面的输出规则冲突时，以输出规则为准。\n",
    );
    let mut used = 0usize;
    for skill in skills {
        if used >= MAX_TOTAL_CHARS {
            break;
        }
        let budget = MAX_BODY_CHARS.min(MAX_TOTAL_CHARS - used);
        let body = truncate_chars(&skill.body, budget);
        used += body.chars().count();
        out.push_str(&format!("### {}\n", skill.name));
        if !skill.description.is_empty() {
            out.push_str(&format!("{}\n", skill.description));
        }
        if !body.is_empty() {
            out.push_str(&body);
            out.push('\n');
        }
    }
    out.push_str("[/可用技能]");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每个用例独立的临时目录（与 config.rs 的单测同一策略，避免并行测试互相干扰）
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mytermbuddy-skills-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parse_skill_reads_frontmatter_and_falls_back_to_stem() {
        let dir = temp_dir("parse");
        let skill_dir = dir.join("k8s-debug");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: k8s 排障\ndescription: 按步骤定位 Pod 异常\n---\n\n先看 describe，再看 events。\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("plain.md"),
            "---\ndescription: 单文件技能\n---\n正文内容",
        )
        .unwrap();
        // 空文件没有注入价值，应被跳过
        std::fs::write(dir.join("empty.md"), "---\ndescription: \n---\n").unwrap();

        let skills = load_skills(&dir);
        assert_eq!(skills.len(), 2);
        // 按名称排序：k8s 排障 / plain
        assert_eq!(skills[0].name, "k8s 排障");
        assert_eq!(skills[0].description, "按步骤定位 Pod 异常");
        assert_eq!(skills[0].body, "先看 describe，再看 events。");
        // 单文件形态：frontmatter 未写 name → 取文件名
        assert_eq!(skills[1].name, "plain");
        assert_eq!(skills[1].body, "正文内容");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_frontmatter_keeps_whole_text_as_body() {
        let dir = temp_dir("nofm");
        std::fs::write(dir.join("note.md"), "# 标题\n\n正文").unwrap();
        let skills = load_skills(&dir);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "note");
        assert_eq!(skills[0].body, "# 标题\n\n正文");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn system_section_is_none_without_skills_and_capped_otherwise() {
        assert!(system_section(&[]).is_none());
        let long_body = "x".repeat(MAX_BODY_CHARS + 100);
        let skills = vec![Skill {
            name: "long".into(),
            description: "长正文".into(),
            body: long_body,
        }];
        let section = system_section(&skills).unwrap();
        assert!(section.starts_with("[可用技能]"));
        assert!(section.ends_with("[/可用技能]"));
        assert!(section.contains("### long"));
        // 超出单技能上限时必须截断并带提示
        assert!(section.contains("已截断"));
    }

    #[test]
    fn missing_dir_loads_nothing() {
        assert!(load_skills(&std::env::temp_dir().join("mytermbuddy-skills-missing-none")).is_empty());
    }
}
