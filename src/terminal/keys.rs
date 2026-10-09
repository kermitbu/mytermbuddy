//! keys —— 键盘事件 → 终端字节序列映射（纯函数，不做任何 I/O）
//!
//! 架构铁律第 6 条：前端 keydown 捕获后 invoke 给 Rust，由本模块完成
//! key_event_to_bytes 映射，再写入对应 pane 的 ui_to_backend channel。
//! 覆盖范围：控制字符（Ctrl+C/D/L…）、方向键/编辑键 CSI 序列（含修饰键编码）、
//! F1-F12、Alt 前缀（ESC 组合键）、普通可打印字符（UTF-8）。

/// 前端传来的按键事件（与 DOM KeyboardEvent 字段对齐，Rust 侧平铺字段避免引入 serde 结构依赖）
pub struct KeyEvent<'a> {
    /// DOM e.key 的原值（如 "a"、"Enter"、"ArrowUp"；含修饰键时浏览器不做变形，Ctrl+A 仍是 "a"）
    pub key: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// 单字符组合键 → xterm CSI 修饰键编码：1 + shift(1) + alt(2) + ctrl(4)；无修饰返回 None
fn modifier_code(ctrl: bool, alt: bool, shift: bool) -> Option<u8> {
    let code = 1 + (shift as u8) + ((alt as u8) << 1) + ((ctrl as u8) << 2);
    (code > 1).then_some(code)
}

/// 可打印单字符 → UTF-8 字节（key 长度为 1 时成立；"中" 等非 ASCII 同样走这里）
fn plain_char_bytes(key: &str) -> Option<Vec<u8>> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(_), None) => Some(key.as_bytes().to_vec()),
        _ => None,
    }
}

/// 方向键 CSI 终止符：带修饰时用 CSI 1;{mod}{letter}，无修饰用 CSI {letter}
fn csi_arrow(letter: u8, ctrl: bool, alt: bool, shift: bool) -> Vec<u8> {
    match modifier_code(ctrl, alt, shift) {
        Some(code) => Vec::from(format!("\x1b[1;{code}{}", letter as char).as_bytes()),
        None => Vec::from(&[0x1b, b'[', letter][..]),
    }
}

/// 数字型 CSI 键（Insert/Delete/PageUp/…）：无修饰 CSI {n}~，带修饰 CSI {n};{mod}~
fn csi_tilde(n: u8, ctrl: bool, alt: bool, shift: bool) -> Vec<u8> {
    match modifier_code(ctrl, alt, shift) {
        Some(code) => Vec::from(format!("\x1b[{n};{code}~").as_bytes()),
        None => Vec::from(format!("\x1b[{n}~").as_bytes()),
    }
}

/// F1-F4：xterm 风格 SS3 O P/Q/R/S，带修饰时 CSI 1;{mod}P
fn function_key_pf1_4(letter: u8, ctrl: bool, alt: bool, shift: bool) -> Vec<u8> {
    match modifier_code(ctrl, alt, shift) {
        Some(code) => Vec::from(format!("\x1b[1;{code}{}", letter as char).as_bytes()),
        None => Vec::from(&[0x1b, b'O', letter][..]),
    }
}

/// 键盘事件 → 终端输入字节。返回 None 表示无对应终端序列（调用方忽略该事件）。
pub fn key_event_to_bytes(e: KeyEvent) -> Option<Vec<u8>> {
    // Meta 组合是窗口级快捷键，不进终端
    if e.key.is_empty() {
        return None;
    }

    // Alt + 可打印字符 → ESC 前缀（终端经典 ESC 组合键，如 Alt+b 词间跳转）
    if e.alt && !e.ctrl {
        if let Some(mut bytes) = plain_char_bytes(e.key) {
            let mut out = Vec::with_capacity(bytes.len() + 1);
            out.push(0x1b);
            out.append(&mut bytes);
            return Some(out);
        }
    }

    // Ctrl + ASCII 单字符 → 控制字符（Ctrl+C=\x03、Ctrl+D=\x04、Ctrl+L=\x0c…）
    if e.ctrl && !e.alt {
        if let Some(c) = e.key.chars().next() {
            if e.key.chars().count() == 1 {
                let upper = c.to_ascii_uppercase();
                if upper.is_ascii_alphabetic() {
                    return Some(vec![upper as u8 - b'A' + 1]);
                }
                // 控制字符区散点：Ctrl+@/Space=\x00、Ctrl+[=\x1b、Ctrl+\=\x1c、Ctrl+]=\x1d、Ctrl+^=\x1e、Ctrl+_=\x1f
                let mapped = match upper {
                    '@' | ' ' => Some(0x00),
                    '[' => Some(0x1b),
                    '\\' => Some(0x1c),
                    ']' => Some(0x1d),
                    '^' => Some(0x1e),
                    '_' => Some(0x1f),
                    _ => None,
                };
                if let Some(b) = mapped {
                    return Some(vec![b]);
                }
                // 其余 Ctrl 组合（Ctrl+数字等）不映射，落到下方特殊键/普通字符逻辑
            }
        }
    }

    // 特殊键 → CSI / SS3 序列（统一 Option 语义：None = 无对应终端序列）
    let bytes = match e.key {
        "Enter" => Some(Vec::from(&b"\r"[..])),
        "Backspace" => Some(Vec::from(&[0x7f][..])),
        "Tab" => Some(Vec::from(if e.shift { &b"\x1b[Z"[..] } else { &b"\t"[..] })),
        "Escape" => Some(Vec::from(&[0x1b][..])),
        "ArrowUp" => Some(csi_arrow(b'A', e.ctrl, e.alt, e.shift)),
        "ArrowDown" => Some(csi_arrow(b'B', e.ctrl, e.alt, e.shift)),
        "ArrowRight" => Some(csi_arrow(b'C', e.ctrl, e.alt, e.shift)),
        "ArrowLeft" => Some(csi_arrow(b'D', e.ctrl, e.alt, e.shift)),
        "Home" => Some(Vec::from(&b"\x1b[H"[..])),
        "End" => Some(Vec::from(&b"\x1b[F"[..])),
        "Insert" => Some(csi_tilde(2, e.ctrl, e.alt, e.shift)),
        "Delete" => Some(csi_tilde(3, e.ctrl, e.alt, e.shift)),
        "PageUp" => Some(csi_tilde(5, e.ctrl, e.alt, e.shift)),
        "PageDown" => Some(csi_tilde(6, e.ctrl, e.alt, e.shift)),
        "F1" => Some(function_key_pf1_4(b'P', e.ctrl, e.alt, e.shift)),
        "F2" => Some(function_key_pf1_4(b'Q', e.ctrl, e.alt, e.shift)),
        "F3" => Some(function_key_pf1_4(b'R', e.ctrl, e.alt, e.shift)),
        "F4" => Some(function_key_pf1_4(b'S', e.ctrl, e.alt, e.shift)),
        "F5" => Some(csi_tilde(15, e.ctrl, e.alt, e.shift)),
        "F6" => Some(csi_tilde(17, e.ctrl, e.alt, e.shift)),
        "F7" => Some(csi_tilde(18, e.ctrl, e.alt, e.shift)),
        "F8" => Some(csi_tilde(19, e.ctrl, e.alt, e.shift)),
        "F9" => Some(csi_tilde(20, e.ctrl, e.alt, e.shift)),
        "F10" => Some(csi_tilde(21, e.ctrl, e.alt, e.shift)),
        "F11" => Some(csi_tilde(23, e.ctrl, e.alt, e.shift)),
        "F12" => Some(csi_tilde(24, e.ctrl, e.alt, e.shift)),
        // 普通可打印字符（Ctrl 组合已在上方处理完，这里排除 Ctrl 防止误发原字符）
        _ if !e.ctrl => plain_char_bytes(e.key),
        _ => None,
    };
    bytes.filter(|b| !b.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试断言：期望字节序列必须精确一致，否则 panic 并打印期望/实际
    fn assert_bytes(actual: Option<Vec<u8>>, expected: &[u8]) {
        assert_eq!(
            actual.as_deref(),
            Some(expected),
            "期望 {:?}，实际 {:?}",
            expected,
            actual
        );
    }

    #[test]
    fn ctrl_c_is_etx() {
        assert_bytes(
            key_event_to_bytes(KeyEvent {
                key: "c",
                ctrl: true,
                alt: false,
                shift: false,
            }),
            &[0x03],
        );
    }

    #[test]
    fn ctrl_d_is_eot() {
        assert_bytes(
            key_event_to_bytes(KeyEvent {
                key: "d",
                ctrl: true,
                alt: false,
                shift: false,
            }),
            &[0x04],
        );
    }

    #[test]
    fn enter_is_cr() {
        assert_bytes(
            key_event_to_bytes(KeyEvent {
                key: "Enter",
                ctrl: false,
                alt: false,
                shift: false,
            }),
            b"\r",
        );
    }

    #[test]
    fn arrow_up_plain_and_with_ctrl() {
        assert_bytes(
            key_event_to_bytes(KeyEvent {
                key: "ArrowUp",
                ctrl: false,
                alt: false,
                shift: false,
            }),
            b"\x1b[A",
        );
        assert_bytes(
            key_event_to_bytes(KeyEvent {
                key: "ArrowUp",
                ctrl: true,
                alt: false,
                shift: false,
            }),
            b"\x1b[1;5A",
        );
    }

    #[test]
    fn delete_is_csi_3_tilde() {
        assert_bytes(
            key_event_to_bytes(KeyEvent {
                key: "Delete",
                ctrl: false,
                alt: false,
                shift: false,
            }),
            b"\x1b[3~",
        );
    }

    #[test]
    fn alt_b_gets_esc_prefix() {
        assert_bytes(
            key_event_to_bytes(KeyEvent {
                key: "b",
                ctrl: false,
                alt: true,
                shift: false,
            }),
            b"\x1bb",
        );
    }

    #[test]
    fn utf8_char_passes_through() {
        assert_bytes(
            key_event_to_bytes(KeyEvent {
                key: "中",
                ctrl: false,
                alt: false,
                shift: false,
            }),
            "中".as_bytes(),
        );
    }

    #[test]
    fn meta_like_unknown_returns_none() {
        assert!(key_event_to_bytes(KeyEvent {
            key: "Dead",
            ctrl: false,
            alt: false,
            shift: false
        })
        .is_none());
    }
}
