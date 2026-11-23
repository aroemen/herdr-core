//! Key names (`enter`, `up`, `ctrl+c`, `alt+x`, `f5`, `a`) → the bytes a real
//! terminal would send, using the modes the program set.

use crate::rpc::RpcError;
use ghostty_vt::Terminal as Screen;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    #[default]
    UsQwerty,
    UsDvorak,
}

/// GhosttyKey values (vendor/ghostty key/event.h), checked by the tests below.
fn key_code(name: &str) -> Option<(i32, char)> {
    let c = name.chars().next()?;
    let single = name.chars().count() == 1;
    Some(match name {
        _ if single && c.is_ascii_lowercase() => (20 + (c as i32 - 'a' as i32), c),
        _ if single && c.is_ascii_digit() => (6 + (c as i32 - '0' as i32), c),
        "`" => (1, '`'),
        "\\" | "backslash" => (2, '\\'),
        "[" => (3, '['),
        "]" => (4, ']'),
        "," => (5, ','),
        "=" => (16, '='),
        "-" => (46, '-'),
        "." => (47, '.'),
        "'" => (48, '\''),
        ";" => (49, ';'),
        "/" => (50, '/'),
        "backspace" => (53, '\0'),
        "enter" | "return" => (58, '\0'),
        "space" => (63, ' '),
        "tab" => (64, '\0'),
        "delete" | "del" => (68, '\0'),
        "end" => (69, '\0'),
        "home" => (71, '\0'),
        "insert" => (72, '\0'),
        "pagedown" | "pgdn" => (73, '\0'),
        "pageup" | "pgup" => (74, '\0'),
        "down" => (75, '\0'),
        "left" => (76, '\0'),
        "right" => (77, '\0'),
        "up" => (78, '\0'),
        "esc" | "escape" => (120, '\0'),
        _ => {
            let n: i32 = name.strip_prefix('f')?.parse().ok().filter(|n| (1..=12).contains(n))?;
            (120 + n, '\0')
        }
    })
}

/// Encodes a Unicode character event using the layout selected by the caller.
pub fn encode_report_all(screen: &Screen, spec: &str, layout: Layout, explicit: bool) -> Result<Vec<u8>, RpcError> {
    let bad = || RpcError::invalid_params(format!("unknown key {spec:?} (use one Unicode character or a named key)"));
    let (modifiers, name) = split_report_all_spec(spec).ok_or_else(bad)?;
    let mut mods = 0u16;
    for modifier in modifiers.split('+').filter(|m| !m.is_empty()) {
        mods |= match modifier.to_ascii_lowercase().as_str() {
            "shift" => 1,
            "ctrl" | "control" => 2,
            "alt" | "meta" | "opt" => 4,
            "super" | "cmd" => 8,
            _ => return Err(bad()),
        };
    }
    let lower = name.to_ascii_lowercase();
    if name.chars().count() != 1
        && let Some((code, ch)) = key_code(&lower)
    {
        let text = match ch {
            '\0' => String::new(),
            c if mods & 1 != 0 => shifted(c).to_string(),
            c => c.to_string(),
        };
        let bytes = screen.encode_key(code, mods, if mods & 6 != 0 { "" } else { &text }, ch as u32);
        return if bytes.is_empty() { Err(bad()) } else { Ok(bytes) };
    }
    let mut chars = name.chars();
    let ch = chars.next().filter(|_| chars.next().is_none()).ok_or_else(bad)?;
    if ch.is_control() {
        return Err(bad());
    }
    let (code, unshifted, inferred_shift) =
        if explicit { (0, ch as u32, false) } else { map_character(layout, ch).unwrap_or((0, ch as u32, false)) };
    if inferred_shift {
        mods |= 1;
    }
    let text = if !explicit && mods & 1 != 0 { char::from_u32(unshifted).map_or(ch, shifted) } else { ch }.to_string();
    let bytes = screen.encode_key(code, mods, if mods & 6 != 0 { "" } else { &text }, unshifted);
    if bytes.is_empty() { Err(bad()) } else { Ok(bytes) }
}

fn split_report_all_spec(spec: &str) -> Option<(&str, &str)> {
    let (mods, name) = if spec == "+" {
        ("", "+")
    } else if let Some(prefix) = spec.strip_suffix("++") {
        if prefix.is_empty() || prefix.ends_with('+') {
            return None;
        }
        (prefix, "+")
    } else if let Some((mods, name)) = spec.rsplit_once('+') {
        if mods.is_empty() || name.is_empty() {
            return None;
        }
        (mods, name)
    } else {
        ("", spec)
    };
    (!name.is_empty() && (mods.is_empty() || !mods.split('+').any(str::is_empty))).then_some((mods, name))
}

fn shifted(c: char) -> char {
    match c {
        'a'..='z' => c.to_ascii_uppercase(),
        '1'..='9' => ['!', '@', '#', '$', '%', '^', '&', '*', '('][(c as u8 - b'1') as usize],
        '0' => ')',
        '`' => '~',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        c => c,
    }
}

const LAYOUT_ROWS: [(&str, &str); 4] = [
    ("`1234567890-=", "`1234567890[]"),
    ("qwertyuiop[]\\", "',.pyfgcrl/=\\"),
    ("asdfghjkl;'", "aoeuidhtns-"),
    ("zxcvbnm,./", ";qjkxbmwvz"),
];

fn map_character(layout: Layout, ch: char) -> Option<(i32, u32, bool)> {
    for (physical, dvorak) in LAYOUT_ROWS {
        let output = match layout {
            Layout::UsQwerty => physical,
            Layout::UsDvorak => dvorak,
        };
        for (key, base) in physical.chars().zip(output.chars()) {
            let code = key_code(&key.to_string())?.0;
            if ch == base {
                return Some((code, base as u32, false));
            }
            if ch == shifted(base) {
                return Some((code, base as u32, true));
            }
        }
    }
    None
}

pub fn encode_terminal_key(screen: &Screen, spec: &str, layout: Layout, explicit: bool) -> Result<Vec<u8>, RpcError> {
    if screen.kitty_keyboard_flags() & 8 != 0 {
        encode_report_all(screen, spec, layout, explicit)
    } else {
        encode(screen, spec)
    }
}

/// Encodes one key name like `ctrl+shift+tab` for this screen.
pub fn encode(screen: &Screen, spec: &str) -> Result<Vec<u8>, RpcError> {
    let bad = || RpcError::invalid_params(format!("unknown key {spec:?} (try enter, esc, up, ctrl+c, alt+x, f5, a)"));
    let lower = spec.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('+').collect();
    // `ctrl++` style ends in an empty part for the plus key itself; we don't support it.
    let name = parts.pop().filter(|n| !n.is_empty()).ok_or_else(bad)?;
    let mut mods = 0u16;
    for m in parts {
        mods |= match m {
            "shift" => 1,
            "ctrl" | "control" => 2,
            "alt" | "meta" | "opt" => 4,
            "super" | "cmd" => 8,
            _ => return Err(bad()),
        };
    }
    let (code, ch) = key_code(name).ok_or_else(bad)?;
    let text = match ch {
        '\0' => String::new(),
        c if mods & 1 != 0 => c.to_ascii_uppercase().to_string(),
        c => c.to_string(),
    };
    let bytes = screen.encode_key(code, mods, if mods & 6 != 0 { "" } else { &text }, ch as u32);
    if bytes.is_empty() { Err(bad()) } else { Ok(bytes) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(screen: &Screen, names: &[&str]) -> Vec<String> {
        names.iter().map(|n| String::from_utf8_lossy(&encode(screen, n).unwrap()).into_owned()).collect()
    }

    #[test]
    fn report_all_keys_are_unicode_and_layout_aware() {
        let mut screen = Screen::new(80, 24, 1 << 20);
        screen.write(b"\x1b[>9u"); // disambiguate + report-all
        assert_eq!(encode_report_all(&screen, "é", Layout::UsQwerty, false).unwrap(), b"\x1b[233u");
        assert_eq!(encode_report_all(&screen, "ctrl+é", Layout::UsQwerty, false).unwrap(), b"\x1b[233;5u");
        assert_eq!(encode_report_all(&screen, "enter", Layout::UsQwerty, false).unwrap(), b"\x1b[13u");
        assert_eq!(encode_report_all(&screen, "tab", Layout::UsQwerty, false).unwrap(), b"\x1b[9u");
        assert_eq!(encode_report_all(&screen, "alt+界", Layout::UsQwerty, false).unwrap(), b"\x1b[30028;3u");
        assert_eq!(encode_report_all(&screen, "!", Layout::UsQwerty, false).unwrap(), b"\x1b[49;2u");
        assert_eq!(encode_report_all(&screen, "a", Layout::UsDvorak, false).unwrap(), b"\x1b[97u");
        assert_eq!(encode_report_all(&screen, "'", Layout::UsDvorak, false).unwrap(), b"\x1b[39u");
        assert_eq!(encode_report_all(&screen, "A", Layout::UsQwerty, false).unwrap(), b"\x1b[97;2u");
        assert_eq!(encode_report_all(&screen, "~", Layout::UsQwerty, false).unwrap(), b"\x1b[96;2u");
        assert_eq!(encode_report_all(&screen, "~", Layout::UsQwerty, true).unwrap(), b"\x1b[126u");
        let mut alternates = Screen::new(80, 24, 1 << 20);
        alternates.write(b"\x1b[>13u");
        let qwerty = encode_report_all(&alternates, "[", Layout::UsQwerty, false).unwrap();
        let dvorak = encode_report_all(&alternates, "[", Layout::UsDvorak, false).unwrap();
        assert_eq!(qwerty, b"\x1b[91u");
        assert_eq!(dvorak, b"\x1b[91::45u");
        assert_eq!(encode_report_all(&screen, "A", Layout::UsQwerty, true).unwrap(), b"\x1b[65u");
        assert_eq!(encode_report_all(&screen, "ctrl+shift+é", Layout::UsDvorak, true).unwrap(), b"\x1b[233;6u");
        assert_eq!(encode_report_all(&screen, "🦀", Layout::UsDvorak, false).unwrap(), b"\x1b[129408u");
        assert_eq!(encode_report_all(&screen, "+", Layout::UsQwerty, false).unwrap(), b"\x1b[61;2u");
        assert_eq!(encode_report_all(&screen, "ctrl++", Layout::UsQwerty, false).unwrap(), b"\x1b[61;6u");
        assert!(encode_report_all(&screen, "ab", Layout::UsQwerty, false).is_err());
        assert!(encode_report_all(&screen, "ctrl+", Layout::UsQwerty, false).is_err());
        for malformed in ["+a", "ctrl++a", "ctrl+++", "++"] {
            assert!(encode_report_all(&screen, malformed, Layout::UsQwerty, false).is_err(), "{malformed}");
        }
        for valid in ["+", "ctrl++", "ctrl+alt++"] {
            assert!(encode_report_all(&screen, valid, Layout::UsQwerty, false).is_ok(), "{valid}");
        }
        assert_eq!(map_character(Layout::UsDvorak, 'q'), Some((43, 113, false)));
        assert_eq!(map_character(Layout::UsDvorak, '['), Some((46, 91, false)));
        assert_eq!(map_character(Layout::UsDvorak, '"'), Some((36, 39, true)));
        assert_eq!(map_character(Layout::UsQwerty, '~'), Some((1, 96, true)));
        assert_eq!(map_character(Layout::UsDvorak, '~'), Some((1, 96, true)));
        for (physical, logical) in LAYOUT_ROWS {
            assert_eq!(physical.chars().count(), logical.chars().count());
        }
        for ch in '!'..='~' {
            assert!(map_character(Layout::UsQwerty, ch).is_some(), "QWERTY {ch:?}");
            assert!(map_character(Layout::UsDvorak, ch).is_some(), "Dvorak {ch:?}");
        }
        for control in ['\0', '\n', '\t', '\u{7f}'] {
            assert!(encode_report_all(&screen, &control.to_string(), Layout::UsQwerty, false).is_err());
        }
    }

    #[test]
    fn report_associated_text_matches_shifted_layout_input() {
        let mut screen = Screen::new(80, 24, 1 << 20);
        screen.write(b"\x1b[>25u");
        assert_eq!(encode_report_all(&screen, "shift+a", Layout::UsQwerty, false).unwrap(), b"\x1b[97;2;65u");
        assert_eq!(encode_report_all(&screen, "shift+1", Layout::UsQwerty, false).unwrap(), b"\x1b[49;2;33u");
        assert_eq!(encode_report_all(&screen, "!", Layout::UsQwerty, false).unwrap(), b"\x1b[49;2;33u");
        assert_eq!(encode_report_all(&screen, "shift+a", Layout::UsQwerty, true).unwrap(), b"\x1b[97;2;97u");
    }

    #[test]
    fn report_all_is_the_only_mode_that_enables_unicode_keys() {
        let mut screen = Screen::new(80, 24, 1 << 20);
        screen.write(b"\x1b[>1u");
        assert!(encode_terminal_key(&screen, "é", Layout::UsDvorak, false).is_err());
        assert!(encode_terminal_key(&screen, "ctrl++", Layout::UsDvorak, false).is_err());
        screen.write(b"\x1b[>9u");
        assert_eq!(encode_terminal_key(&screen, "é", Layout::UsDvorak, false).unwrap(), b"\x1b[233u");
    }

    #[test]
    fn unicode_is_rejected_by_legacy_path_even_in_ordinary_kitty_mode() {
        let mut screen = Screen::new(80, 24, 1 << 20);
        screen.write(b"\x1b[>1u");
        assert!(encode(&screen, "é").is_err());
        assert!(encode(&screen, "ctrl++").is_err());
    }

    #[test]
    fn names_encode_like_a_real_terminal_in_the_programs_modes() {
        let mut screen = Screen::new(80, 24, 1 << 20);
        assert_eq!(
            keys(
                &screen,
                &["enter", "esc", "tab", "backspace", "a", "shift+a", "7", "ctrl+c", "alt+x", "up", "f1", "space"]
            ),
            ["\r", "\x1b", "\t", "\x7f", "a", "A", "7", "\x03", "\x1bx", "\x1b[A", "\x1bOP", " "]
        );
        // Application cursor keys (vim, less) change what arrows send.
        screen.write(b"\x1b[?1h");
        assert_eq!(keys(&screen, &["up", "left"]), ["\x1bOA", "\x1bOD"]);
        // A program that asked for the kitty keyboard gets kitty encodings.
        screen.write(b"\x1b[>1u");
        assert_eq!(keys(&screen, &["esc", "ctrl+backslash"]), ["\x1b[27u", "\x1b[92;5u"]);
        for bad in ["hello", "hyper+x", "f13", "ctrl+", ""] {
            assert!(encode(&screen, bad).is_err(), "{bad}");
        }
    }
}
