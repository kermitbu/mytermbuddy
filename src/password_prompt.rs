//! 终端密码提示识别：把光标行文本与内置 / 自定义规则比对。
//!
//! 为什么独立成模块：`TermState` 只负责 VT 解析与 grid 读取，不感知配置；会话任务
//! 只在自己的 16ms tick 里调用一次，规则编译与匹配集中在此，便于单测与后续扩展。
//!
//! 判定策略：只认「行尾是冒号」的提示行。单纯的 `password` 字样在命令输出里很常见
//! （如 `grep password` 的结果），行尾冒号能把绝大部分误报挡掉。

use regex::{Regex, RegexBuilder};

/// 内置规则：覆盖 sudo / su / ssh / git / Windows 英文提示与中文「密码 / 口令」提示。
///
/// 统一按大小写不敏感编译，规则本身不再写 `(?i)`，避免与用户的覆盖标记相互干扰。
const BUILTIN_RULES: &[&str] = &[
    r"password.*[:：]\s*$",
    r"passphrase.*[:：]\s*$",
    r"(密码|口令)\s*[:：]\s*$",
];

/// 密码提示匹配器：内置规则 + 用户在设置页追加的自定义正则。
pub struct PromptMatcher {
    rules: Vec<Regex>,
}

impl PromptMatcher {
    /// 编译内置规则与自定义规则。自定义规则非法时只记录告警并跳过，
    /// 不能因为用户写错一条规则就让整个功能失效（设置页同步给出红字提示）。
    pub fn new(custom: &[String]) -> Self {
        let mut rules = Vec::with_capacity(BUILTIN_RULES.len() + custom.len());
        for pattern in BUILTIN_RULES {
            match compile(pattern) {
                Ok(re) => rules.push(re),
                Err(e) => log::warn!("内置密码提示规则无效（{pattern}）：{e}"),
            }
        }
        for raw in custom {
            let pattern = raw.trim();
            if pattern.is_empty() {
                continue;
            }
            match compile(pattern) {
                Ok(re) => rules.push(re),
                Err(e) => log::warn!("自定义密码提示规则无效，已忽略（{pattern}）：{e}"),
            }
        }
        Self { rules }
    }

    /// 光标行是否命中任一规则。空行直接判否，避免启动提示符等空白行触发。
    pub fn is_prompt(&self, line: &str) -> bool {
        !line.is_empty() && self.rules.iter().any(|re| re.is_match(line))
    }
}

fn compile(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern).case_insensitive(true).build()
}

/// `password-prompt` 事件载荷：提示出现 / 文本变化 / 结束时推给前端。
#[derive(Clone, serde::Serialize)]
pub struct PasswordPrompt {
    pub session_id: String,
    /// 命中提示的光标行文本（已去尾部空白）；空串表示提示已结束。
    /// 只含提示语（可能带用户名），不含用户输入的密码。
    pub prompt: String,
}

#[cfg(test)]
mod tests {
    use super::PromptMatcher;

    fn matcher() -> PromptMatcher {
        PromptMatcher::new(&[])
    }

    #[test]
    fn builtin_rules_match_common_prompts() {
        let m = matcher();
        for line in [
            "[sudo] password for kermit:",
            "Password:",
            "kermit@192.168.1.2's password: ",
            "Enter passphrase for key '/home/kermit/.ssh/id_rsa':",
            "Password for 'https://user@example.com':",
            "请输入密码：",
            "密码:",
            "请输入口令：",
        ] {
            assert!(m.is_prompt(line.trim_end()), "应命中：{line}");
        }
    }

    #[test]
    fn plain_output_with_password_word_is_ignored() {
        let m = matcher();
        for line in [
            "grep password /etc/passwd",
            "password: ok",
            "user.password = secret",
            "已保存密码",
            "",
        ] {
            assert!(!m.is_prompt(line), "不应命中：{line}");
        }
    }

    #[test]
    fn custom_rules_extend_builtin() {
        let m = PromptMatcher::new(&["^请输入动态码".into(), "  ".into()]);
        assert!(m.is_prompt("请输入动态码："));
        assert!(m.is_prompt("[sudo] password for root:"));
        assert!(!m.is_prompt("请输入其他内容："));
    }

    #[test]
    fn invalid_custom_rule_is_skipped() {
        let m = PromptMatcher::new(&["([".into()]);
        // 非法规则被丢弃，内置规则仍然可用
        assert!(m.is_prompt("Password:"));
    }
}
