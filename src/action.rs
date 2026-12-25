//! Actions that can be bound to a button, written as short strings in the
//! configuration file.

use crate::keys;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    /// Keys or mouse buttons held for as long as the controller button is held.
    Keys(Vec<u16>),
    /// A KDE global shortcut.
    Shortcut {
        component: String,
        name: String,
    },
    Run(String),
    Keyboard,
    ToggleMode,
    NextProfile,
    Profile(String),
    Precision,
    Fast,
    Settings,
}

impl Action {
    pub fn parse(text: &str) -> Result<Action, String> {
        let text = text.trim();
        let (kind, arg) = match text.split_once(':') {
            Some((k, a)) => (k.trim(), a.trim()),
            None => (text, ""),
        };
        let action = match (kind, arg) {
            ("none" | "", "") => Action::None,
            ("keyboard", "") => Action::Keyboard,
            ("toggle-mode", "") => Action::ToggleMode,
            ("next-profile", "") => Action::NextProfile,
            ("precision", "") => Action::Precision,
            ("fast", "") => Action::Fast,
            ("settings", "") => Action::Settings,
            ("profile", name) if !name.is_empty() => Action::Profile(name.to_string()),
            ("run", cmd) if !cmd.is_empty() => Action::Run(cmd.to_string()),
            ("kwin", name) if !name.is_empty() => Action::Shortcut {
                component: "kwin".into(),
                name: name.to_string(),
            },
            ("shortcut", rest) => match rest.split_once('/') {
                Some((c, n)) if !c.is_empty() && !n.is_empty() => Action::Shortcut {
                    component: c.to_string(),
                    name: n.to_string(),
                },
                _ => return Err(format!("expected shortcut:component/name, got {text:?}")),
            },
            ("key", combo) => Action::Keys(
                keys::parse_combo(combo).ok_or_else(|| format!("unknown key in {text:?}"))?,
            ),
            ("mouse", button) => Action::Keys(vec![match button {
                "left" => keys::BTN_LEFT,
                "right" => keys::BTN_RIGHT,
                "middle" => keys::BTN_MIDDLE,
                "back" => keys::BTN_SIDE,
                "forward" => keys::BTN_EXTRA,
                _ => return Err(format!("unknown mouse button in {text:?}")),
            }]),
            _ => return Err(format!("unknown action {text:?}")),
        };
        Ok(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_each_kind() {
        assert_eq!(Action::parse("none"), Ok(Action::None));
        assert_eq!(
            Action::parse("mouse:left"),
            Ok(Action::Keys(vec![keys::BTN_LEFT]))
        );
        assert!(matches!(
            Action::parse("kwin:Window Close"),
            Ok(Action::Shortcut { .. })
        ));
        assert!(
            matches!(Action::parse("run:konsole -e htop"), Ok(Action::Run(c)) if c == "konsole -e htop")
        );
        assert!(Action::parse("key:banana").is_err());
        assert!(Action::parse("fly").is_err());
    }
}
