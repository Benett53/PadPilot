//! Key labels taken from the active XKB layout, so that the on-screen keyboard
//! shows what will actually be typed.

use crate::config::config_home;
use evdev::KeyCode as K;
use xkbcommon::xkb;

/// Layout and variant of the current session.
pub fn active_layout() -> (String, String) {
    from_plasma()
        .or_else(from_system)
        .unwrap_or_else(|| ("us".into(), String::new()))
}

fn ini_value(text: &str, group: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == format!("[{group}]");
        } else if inside {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

fn pick(list: &str, index: usize) -> String {
    list.split(',')
        .nth(index)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn from_plasma() -> Option<(String, String)> {
    let text = std::fs::read_to_string(config_home().join("kxkbrc")).ok()?;
    let layouts = ini_value(&text, "Layout", "LayoutList")?;
    let variants = ini_value(&text, "Layout", "VariantList").unwrap_or_default();
    let index = crate::kde::keyboard_layout_index().unwrap_or(0) as usize;
    let layout = pick(&layouts, index);
    (!layout.is_empty()).then(|| (layout, pick(&variants, index)))
}

fn from_system() -> Option<(String, String)> {
    let value = |text: &str, key: &str| {
        text.lines().find_map(|line| {
            let mut parts = line.split_whitespace();
            match parts.next()? {
                // /etc/X11/xorg.conf.d: Option "XkbLayout" "de"
                "Option" if parts.next()?.trim_matches('"').eq_ignore_ascii_case(key) => {
                    Some(parts.next()?.trim_matches('"').to_string())
                }
                // /etc/vconsole.conf: XKBLAYOUT=de
                word => {
                    let (k, v) = word.split_once('=')?;
                    k.eq_ignore_ascii_case(key)
                        .then(|| v.trim_matches('"').to_string())
                }
            }
        })
    };
    for path in [
        "/etc/X11/xorg.conf.d/00-keyboard.conf",
        "/etc/vconsole.conf",
        "/etc/default/keyboard",
    ] {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        if let Some(layout) = value(&text, "XkbLayout") {
            let variant = value(&text, "XkbVariant").unwrap_or_default();
            return Some((pick(&layout, 0), pick(&variant, 0)));
        }
    }
    None
}

/// Labels per key for the levels plain, shift, AltGr and AltGr+shift.
pub struct Labels {
    keymap: Option<xkb::Keymap>,
}

fn fixed_label(code: u16) -> Option<&'static str> {
    Some(match K(code) {
        K::KEY_ESC => "Esc",
        K::KEY_BACKSPACE => "⌫",
        K::KEY_TAB => "Tab",
        K::KEY_ENTER => "Enter",
        K::KEY_CAPSLOCK => "Caps",
        K::KEY_LEFTSHIFT => "Shift",
        K::KEY_LEFTCTRL => "Ctrl",
        K::KEY_LEFTMETA => "Meta",
        K::KEY_LEFTALT => "Alt",
        K::KEY_SPACE => " ",
        K::KEY_DELETE => "Del",
        K::KEY_HOME => "Home",
        K::KEY_END => "End",
        K::KEY_PAGEUP => "PgUp",
        K::KEY_PAGEDOWN => "PgDn",
        K::KEY_UP => "↑",
        K::KEY_DOWN => "↓",
        K::KEY_LEFT => "←",
        K::KEY_RIGHT => "→",
        K::KEY_F1 => "F1",
        K::KEY_F2 => "F2",
        K::KEY_F3 => "F3",
        K::KEY_F4 => "F4",
        K::KEY_F5 => "F5",
        K::KEY_F6 => "F6",
        K::KEY_F7 => "F7",
        K::KEY_F8 => "F8",
        K::KEY_F9 => "F9",
        K::KEY_F10 => "F10",
        K::KEY_F11 => "F11",
        K::KEY_F12 => "F12",
        _ => return None,
    })
}

/// Printable form of a keysym, including dead keys.
fn keysym_label(sym: xkb::Keysym) -> Option<String> {
    let name = xkb::keysym_get_name(sym);
    if let Some(dead) = name.strip_prefix("dead_") {
        let c = match dead {
            "acute" => "´",
            "grave" => "`",
            "circumflex" => "^",
            "diaeresis" => "¨",
            "tilde" => "~",
            "cedilla" => "¸",
            "abovering" => "˚",
            "caron" => "ˇ",
            "macron" => "¯",
            "breve" => "˘",
            "ogonek" => "˛",
            "doubleacute" => "˝",
            "abovedot" => "˙",
            _ => return None,
        };
        return Some(c.to_string());
    }
    if name == "ISO_Level3_Shift" {
        return Some("AltGr".to_string());
    }
    let c = char::from_u32(xkb::keysym_to_utf32(sym))?;
    (c != '\0' && !c.is_control()).then(|| c.to_string())
}

impl Labels {
    pub fn load(layout: &str, variant: &str) -> Labels {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            layout,
            variant,
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        );
        Labels { keymap }
    }

    pub fn label(&self, code: u16, level: usize) -> String {
        if let Some(label) = fixed_label(code) {
            return label.to_string();
        }
        let alt = if K(code) == K::KEY_RIGHTALT {
            "Alt"
        } else {
            ""
        };
        let Some(keymap) = &self.keymap else {
            return alt.to_string();
        };
        // XKB codes are evdev codes plus eight.
        let key = xkb::Keycode::new(u32::from(code) + 8);
        let at = |level: usize| {
            keymap
                .key_get_syms_by_level(key, 0, level as u32)
                .first()
                .and_then(|s| keysym_label(*s))
        };
        at(level)
            .or_else(|| at(level % 2))
            .or_else(|| at(0))
            .unwrap_or_else(|| alt.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_layout_labels() {
        let labels = Labels::load("de", "");
        assert_eq!(labels.label(K::KEY_Y.0, 0), "z");
        assert_eq!(labels.label(K::KEY_Y.0, 1), "Z");
        assert_eq!(labels.label(K::KEY_Q.0, 2), "@");
        assert_eq!(labels.label(K::KEY_RIGHTALT.0, 0), "AltGr");
    }

    #[test]
    fn us_layout_labels() {
        let labels = Labels::load("us", "");
        assert_eq!(labels.label(K::KEY_2.0, 1), "@");
        assert_eq!(labels.label(K::KEY_RIGHTALT.0, 0), "Alt");
    }

    #[test]
    fn reads_ini_groups() {
        let text = "[Other]\nLayoutList=xx\n[Layout]\nLayoutList=de,us\n";
        assert_eq!(
            ini_value(text, "Layout", "LayoutList").as_deref(),
            Some("de,us")
        );
    }
}
