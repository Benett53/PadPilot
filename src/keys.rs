//! Names for Linux input key codes.

use evdev::KeyCode;
use std::str::FromStr;

pub const BTN_LEFT: u16 = KeyCode::BTN_LEFT.0;
pub const BTN_RIGHT: u16 = KeyCode::BTN_RIGHT.0;
pub const BTN_MIDDLE: u16 = KeyCode::BTN_MIDDLE.0;
pub const BTN_SIDE: u16 = KeyCode::BTN_SIDE.0;
pub const BTN_EXTRA: u16 = KeyCode::BTN_EXTRA.0;

/// Highest keyboard code the virtual keyboard announces.
pub const KEYBOARD_MAX: u16 = 248;

pub fn is_pointer_button(code: u16) -> bool {
    (BTN_LEFT..=BTN_EXTRA).contains(&code)
}

/// Resolves a key name such as `ctrl`, `a`, `f5` or `volumeup`.
pub fn parse_key(name: &str) -> Option<u16> {
    let lower = name.trim().to_ascii_lowercase();
    let alias = match lower.as_str() {
        "ctrl" | "control" => "LEFTCTRL",
        "shift" => "LEFTSHIFT",
        "alt" => "LEFTALT",
        "altgr" => "RIGHTALT",
        "meta" | "super" | "win" => "LEFTMETA",
        "return" => "ENTER",
        "escape" => "ESC",
        "del" => "DELETE",
        "pgup" => "PAGEUP",
        "pgdn" | "pgdown" => "PAGEDOWN",
        "print" => "SYSRQ",
        "playpause" => "PLAYPAUSE",
        "next" => "NEXTSONG",
        "previous" | "prev" => "PREVIOUSSONG",
        "period" => "DOT",
        "plus" => "KPPLUS",
        _ => "",
    };
    let suffix = if alias.is_empty() {
        lower.to_ascii_uppercase()
    } else {
        alias.to_string()
    };
    let code = KeyCode::from_str(&format!("KEY_{suffix}")).ok()?.0;
    (code > 0 && code <= KEYBOARD_MAX).then_some(code)
}

/// Parses `ctrl+shift+t` into the codes to press, in order.
pub fn parse_combo(text: &str) -> Option<Vec<u16>> {
    text.split('+').map(parse_key).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_aliases_and_combos() {
        assert_eq!(parse_key("ctrl"), Some(KeyCode::KEY_LEFTCTRL.0));
        assert_eq!(parse_key("playpause"), Some(KeyCode::KEY_PLAYPAUSE.0));
        assert_eq!(
            parse_combo("alt+left"),
            Some(vec![KeyCode::KEY_LEFTALT.0, KeyCode::KEY_LEFT.0])
        );
        assert_eq!(parse_key("nonsense"), None);
    }
}
