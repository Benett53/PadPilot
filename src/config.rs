//! Configuration file: `~/.config/padpilot/config.toml`.

use crate::{action::Action, button::Button};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

pub const DEFAULT_PROFILE: &str = "desktop";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub pointer: Pointer,
    pub games: Games,
    pub keyboard: Keyboard,
    pub rules: Vec<Rule>,
    pub profiles: BTreeMap<String, Profile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct General {
    /// Buttons that switch between desktop and game mode when held together.
    pub toggle_combo: Vec<String>,
    pub toggle_hold_ms: u64,
    /// Keep other programs from reading the controller in desktop mode.
    pub grab: bool,
    pub notifications: bool,
    /// Swap the X and Y positions if the automatic detection is wrong.
    pub swap_xy: bool,
}

impl Default for General {
    fn default() -> Self {
        General {
            toggle_combo: vec!["back".into(), "start".into()],
            toggle_hold_ms: 800,
            grab: true,
            notifications: true,
            swap_xy: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pointer {
    /// Pixels per second at full deflection.
    pub speed: f32,
    /// Response curve exponent; higher gives finer control near the centre.
    pub curve: f32,
    pub deadzone: f32,
    /// Wheel notches per second at full deflection.
    pub scroll_speed: f32,
    pub natural_scroll: bool,
    pub precision_factor: f32,
    pub fast_factor: f32,
}

impl Default for Pointer {
    fn default() -> Self {
        Pointer {
            speed: 1100.0,
            curve: 2.0,
            deadzone: 0.14,
            scroll_speed: 18.0,
            natural_scroll: false,
            precision_factor: 0.3,
            fast_factor: 2.2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Games {
    /// Switch to game mode automatically.
    pub auto: bool,
    /// Treat a registered Feral GameMode client as a running game.
    pub gamemode: bool,
    /// Treat fullscreen windows as games.
    pub fullscreen: bool,
    /// Window classes that are games (substring match, case insensitive).
    pub classes: Vec<String>,
    /// Window classes that never count as games.
    pub exclude: Vec<String>,
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

impl Default for Games {
    fn default() -> Self {
        Games {
            auto: true,
            gamemode: true,
            fullscreen: true,
            classes: strings(&[
                "steam_app_",
                "steam_proton",
                "gamescope",
                ".exe",
                "retroarch",
                "dolphin-emu",
                "pcsx2",
                "rpcs3",
                "cemu",
                "ryujinx",
                "duckstation",
                "ppsspp",
                "minecraft",
                "moonlight",
            ]),
            exclude: strings(&[
                "firefox",
                "librewolf",
                "zen",
                "chromium",
                "chrome",
                "brave",
                "vivaldi",
                "mpv",
                "vlc",
                "haruna",
                "jellyfin",
                "plasmashell",
                "konsole",
                "dolphin$",
                "gwenview",
                "okular",
                "spectacle",
                "padpilot",
            ]),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Keyboard {
    pub scale: f32,
    pub opacity: f32,
}

impl Default for Keyboard {
    fn default() -> Self {
        Keyboard {
            scale: 1.0,
            opacity: 0.95,
        }
    }
}

/// Selects a profile while a matching window is active.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    pub class: String,
    pub profile: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum StickRole {
    Mouse,
    Scroll,
    Arrows,
    #[default]
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Profile {
    /// Profile whose sticks and bindings apply where this one sets none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_stick: Option<StickRole>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_stick: Option<StickRole>,
    /// `"a" = "mouse:left"`, chords as `"lb+a"`.
    pub bindings: BTreeMap<String, String>,
}

/// A profile with inheritance applied and all strings parsed.
#[derive(Debug, Clone, Default)]
pub struct Resolved {
    pub left_stick: StickRole,
    pub right_stick: StickRole,
    pub single: BTreeMap<Button, Action>,
    pub chords: BTreeMap<(Button, Button), Action>,
}

impl Resolved {
    pub fn is_modifier(&self, button: Button) -> bool {
        self.chords.keys().any(|(m, _)| *m == button)
    }
}

/// Splits `lb+a` into modifier and button.
pub fn parse_binding(key: &str) -> Option<(Option<Button>, Button)> {
    match key.split_once('+') {
        Some((m, b)) => {
            let (m, b) = (Button::parse(m)?, Button::parse(b)?);
            (m != b).then_some((Some(m), b))
        }
        None => Some((None, Button::parse(key)?)),
    }
}

fn profile(
    inherit: Option<&str>,
    left: Option<StickRole>,
    right: Option<StickRole>,
    bindings: &[(&str, &str)],
) -> Profile {
    Profile {
        inherit: inherit.map(str::to_string),
        left_stick: left,
        right_stick: right,
        bindings: bindings
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
}

impl Default for Config {
    fn default() -> Self {
        let mut profiles = BTreeMap::new();
        profiles.insert(
            DEFAULT_PROFILE.to_string(),
            profile(
                None,
                Some(StickRole::Mouse),
                Some(StickRole::Scroll),
                &[
                    ("a", "mouse:left"),
                    ("b", "mouse:right"),
                    ("x", "keyboard"),
                    ("y", "kwin:Overview"),
                    ("lb", "mouse:back"),
                    ("rb", "mouse:forward"),
                    ("lt", "precision"),
                    ("rt", "fast"),
                    ("back", "key:esc"),
                    ("start", "key:meta"),
                    ("ls", "mouse:middle"),
                    ("rs", "key:playpause"),
                    ("up", "key:up"),
                    ("down", "key:down"),
                    ("left", "key:left"),
                    ("right", "key:right"),
                    ("lb+a", "key:enter"),
                    ("lb+b", "kwin:Window Close"),
                    ("lb+x", "key:print"),
                    ("lb+y", "kwin:Show Desktop"),
                    ("lb+up", "kwin:Window Maximize"),
                    ("lb+down", "kwin:Window Minimize"),
                    ("lb+left", "kwin:Switch One Desktop to the Left"),
                    ("lb+right", "kwin:Switch One Desktop to the Right"),
                    ("lb+start", "kwin:Walk Through Windows"),
                    ("rb+a", "key:playpause"),
                    ("rb+b", "key:mute"),
                    ("rb+x", "key:previous"),
                    ("rb+y", "key:next"),
                    ("rb+up", "key:volumeup"),
                    ("rb+down", "key:volumedown"),
                    ("rb+left", "kwin:Window Quick Tile Left"),
                    ("rb+right", "kwin:Window Quick Tile Right"),
                    ("rb+start", "next-profile"),
                    ("rb+back", "settings"),
                ],
            ),
        );
        profiles.insert(
            "media".to_string(),
            profile(
                Some(DEFAULT_PROFILE),
                None,
                None,
                &[
                    ("a", "key:space"),
                    ("b", "key:esc"),
                    ("y", "key:f"),
                    ("lb", "key:previous"),
                    ("rb", "key:next"),
                    ("up", "key:volumeup"),
                    ("down", "key:volumedown"),
                    ("back", "key:backspace"),
                ],
            ),
        );
        Config {
            general: General::default(),
            pointer: Pointer::default(),
            games: Games::default(),
            keyboard: Keyboard::default(),
            rules: ["mpv", "vlc", "haruna", "jellyfin"]
                .iter()
                .map(|class| Rule {
                    class: class.to_string(),
                    profile: "media".to_string(),
                })
                .collect(),
            profiles,
        }
    }
}

/// Case-insensitive substring match; a trailing `$` anchors at the end.
pub fn class_matches(pattern: &str, class: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let class = class.to_lowercase();
    match pattern.strip_suffix('$') {
        Some(end) => !end.is_empty() && class.ends_with(end),
        None => !pattern.is_empty() && class.contains(&pattern),
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config> {
        let mut config: Config = toml::from_str(text)?;
        if !config.profiles.contains_key(DEFAULT_PROFILE) {
            let fallback = Config::default().profiles.remove(DEFAULT_PROFILE);
            config
                .profiles
                .extend(fallback.map(|p| (DEFAULT_PROFILE.to_string(), p)));
        }
        Ok(config)
    }

    pub fn to_toml(&self) -> String {
        let header = "# PadPilot configuration. Changes are picked up while PadPilot runs.\n\
                      # Buttons: a b x y lb rb lt rt back start guide ls rs up down left right\n\
                      # Actions: mouse:left|right|middle|back|forward, key:ctrl+c, kwin:<shortcut>,\n\
                      #          shortcut:<component>/<name>, run:<command>, keyboard, toggle-mode,\n\
                      #          next-profile, profile:<name>, precision, fast, settings, none\n\n";
        format!(
            "{header}{}",
            toml::to_string_pretty(self).expect("config serialises")
        )
    }

    /// Problems that do not prevent loading, such as unknown actions.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (name, p) in &self.profiles {
            for (key, value) in &p.bindings {
                if parse_binding(key).is_none() {
                    out.push(format!("profile {name}: unknown button {key:?}"));
                }
                if let Err(e) = Action::parse(value) {
                    out.push(format!("profile {name}: {e}"));
                }
            }
        }
        for b in &self.general.toggle_combo {
            if Button::parse(b).is_none() {
                out.push(format!("toggle_combo: unknown button {b:?}"));
            }
        }
        out
    }

    pub fn toggle_combo(&self) -> Vec<Button> {
        let mut combo: Vec<Button> = self
            .general
            .toggle_combo
            .iter()
            .filter_map(|b| Button::parse(b))
            .collect();
        combo.sort();
        combo.dedup();
        combo
    }

    pub fn resolve(&self, name: &str) -> Resolved {
        // Walk the inheritance chain, then apply from the root downwards.
        let mut chain = Vec::new();
        let mut seen = Vec::new();
        let mut current = Some(name);
        while let Some(n) = current {
            if seen.contains(&n) {
                break;
            }
            seen.push(n);
            let Some(p) = self.profiles.get(n) else { break };
            chain.push(p);
            current = p.inherit.as_deref();
        }
        let mut out = Resolved::default();
        for p in chain.into_iter().rev() {
            if let Some(role) = p.left_stick {
                out.left_stick = role;
            }
            if let Some(role) = p.right_stick {
                out.right_stick = role;
            }
            for (key, value) in &p.bindings {
                let (Some(binding), Ok(action)) = (parse_binding(key), Action::parse(value)) else {
                    continue;
                };
                match binding {
                    (Some(m), b) => {
                        if action == Action::None {
                            out.chords.remove(&(m, b));
                        } else {
                            out.chords.insert((m, b), action);
                        }
                    }
                    (None, b) => {
                        out.single.insert(b, action);
                    }
                }
            }
        }
        out
    }

    pub fn path() -> PathBuf {
        config_home().join("padpilot/config.toml")
    }

    /// Loads the file, writing the defaults first if there is none.
    pub fn load_or_create() -> Result<Config> {
        let path = Config::path();
        if !path.exists() {
            let config = Config::default();
            config.save()?;
            return Ok(config);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        Config::parse(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self) -> Result<()> {
        let path = Config::path();
        let dir = path.parent().context("config path has no parent")?;
        std::fs::create_dir_all(dir)?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml())?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".config"))
}

pub fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".local/share"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid_and_round_trips() {
        let config = Config::default();
        assert!(config.warnings().is_empty(), "{:?}", config.warnings());
        assert_eq!(Config::parse(&config.to_toml()).unwrap(), config);
    }

    #[test]
    fn inherited_profile_overrides_only_what_it_sets() {
        let config = Config::default();
        let media = config.resolve("media");
        assert_eq!(media.left_stick, StickRole::Mouse);
        assert_eq!(
            media.single[&Button::A],
            Action::parse("key:space").unwrap()
        );
        assert_eq!(media.single[&Button::X], Action::Keyboard);
        assert!(media.is_modifier(Button::Lb));
    }

    #[test]
    fn inheritance_cycles_terminate() {
        let config =
            Config::parse("[profiles.one]\ninherit = \"two\"\n[profiles.two]\ninherit = \"one\"\n")
                .unwrap();
        config.resolve("one");
    }

    #[test]
    fn partial_file_keeps_defaults() {
        let config = Config::parse("[pointer]\nspeed = 500\n").unwrap();
        assert_eq!(config.pointer.speed, 500.0);
        assert!(config.profiles.contains_key(DEFAULT_PROFILE));
        assert!(config.games.auto);
    }

    #[test]
    fn class_patterns() {
        assert!(class_matches("steam_app_", "steam_app_123"));
        assert!(class_matches("dolphin$", "org.kde.dolphin"));
        assert!(!class_matches("dolphin$", "dolphin-emu"));
    }
}
