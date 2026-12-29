//! Settings window. Writes the configuration file; the daemon picks it up.

use crate::{
    action::Action,
    bus,
    button::Button,
    config::{parse_binding, Config, Profile, Rule, StickRole, DEFAULT_PROFILE},
};
use anyhow::Result;
use eframe::egui;

const PRESETS: &[(&str, &str)] = &[
    ("Nothing", "none"),
    ("Left click", "mouse:left"),
    ("Right click", "mouse:right"),
    ("Middle click", "mouse:middle"),
    ("Mouse back", "mouse:back"),
    ("Mouse forward", "mouse:forward"),
    ("On-screen keyboard", "keyboard"),
    ("Toggle game mode", "toggle-mode"),
    ("Slow pointer (hold)", "precision"),
    ("Fast pointer (hold)", "fast"),
    ("Enter", "key:enter"),
    ("Escape", "key:esc"),
    ("Space", "key:space"),
    ("Backspace", "key:backspace"),
    ("Tab", "key:tab"),
    ("Arrow up", "key:up"),
    ("Arrow down", "key:down"),
    ("Arrow left", "key:left"),
    ("Arrow right", "key:right"),
    ("Application launcher", "key:meta"),
    ("Copy", "key:ctrl+c"),
    ("Paste", "key:ctrl+v"),
    ("Screenshot", "key:print"),
    ("Play / pause", "key:playpause"),
    ("Next track", "key:next"),
    ("Previous track", "key:previous"),
    ("Volume up", "key:volumeup"),
    ("Volume down", "key:volumedown"),
    ("Mute", "key:mute"),
    ("Window overview", "kwin:Overview"),
    ("Switch window", "kwin:Walk Through Windows"),
    ("Close window", "kwin:Window Close"),
    ("Maximise window", "kwin:Window Maximize"),
    ("Minimise window", "kwin:Window Minimize"),
    ("Fullscreen window", "kwin:Window Fullscreen"),
    ("Tile left", "kwin:Window Quick Tile Left"),
    ("Tile right", "kwin:Window Quick Tile Right"),
    ("Window to next screen", "kwin:Window to Next Screen"),
    ("Show desktop", "kwin:Show Desktop"),
    ("Desktop to the left", "kwin:Switch One Desktop to the Left"),
    (
        "Desktop to the right",
        "kwin:Switch One Desktop to the Right",
    ),
    ("Next profile", "next-profile"),
    ("PadPilot settings", "settings"),
];

fn button_label(button: Button) -> &'static str {
    match button {
        Button::A => "A (bottom)",
        Button::B => "B (right)",
        Button::X => "X (left)",
        Button::Y => "Y (top)",
        Button::Lb => "LB",
        Button::Rb => "RB",
        Button::Lt => "LT",
        Button::Rt => "RT",
        Button::Back => "Back / View",
        Button::Start => "Start / Menu",
        Button::Guide => "Guide",
        Button::Ls => "Left stick click",
        Button::Rs => "Right stick click",
        Button::Up => "D-pad up",
        Button::Down => "D-pad down",
        Button::Left => "D-pad left",
        Button::Right => "D-pad right",
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Buttons,
    Pointer,
    Games,
}

struct App {
    config: Config,
    saved: Config,
    tab: Tab,
    profile: String,
    new_profile: String,
    chord: (Button, Button),
    classes: String,
    exclude: String,
    window: String,
    status: String,
    message: String,
}

fn lines(items: &[String]) -> String {
    items.join("\n")
}

fn split_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

fn daemon_status() -> (String, String) {
    let Some(status) = bus::call("Status", None).ok().flatten() else {
        return (String::new(), "Daemon unavailable".into());
    };
    let field = |key| status.lines().find_map(|line| line.strip_prefix(key));
    let window = field("last other window: ")
        .or_else(|| field("window: "))
        .unwrap_or_default();
    (window.to_owned(), status)
}

fn chord_label(key: &str) -> String {
    match parse_binding(key) {
        Some((Some(m), b)) => format!("{} + {}", button_label(m), button_label(b)),
        _ => key.to_string(),
    }
}

/// Text field plus preset list for one binding.
fn action_editor(ui: &mut egui::Ui, id: &str, value: &mut String, placeholder: &str) {
    // Grid cells shrink text fields unless the size is fixed.
    let size = [240.0, ui.spacing().interact_size.y];
    ui.add_sized(
        size,
        egui::TextEdit::singleline(value).hint_text(placeholder),
    );
    egui::ComboBox::from_id_salt(id)
        .selected_text(
            PRESETS
                .iter()
                .find(|(_, a)| a == value)
                .map_or("Choose…", |(label, _)| label),
        )
        .width(170.0)
        .show_ui(ui, |ui| {
            for (label, action) in PRESETS {
                ui.selectable_value(value, action.to_string(), *label);
            }
        });
    match Action::parse(value) {
        Err(e) if !value.is_empty() => {
            ui.colored_label(ui.visuals().error_fg_color, "⚠")
                .on_hover_text(e);
        }
        _ => {
            ui.label("");
        }
    }
}

impl App {
    fn new(config: Config) -> App {
        let (window, status) = daemon_status();
        App {
            classes: lines(&config.games.classes),
            exclude: lines(&config.games.exclude),
            saved: config.clone(),
            config,
            tab: Tab::Buttons,
            profile: DEFAULT_PROFILE.into(),
            new_profile: String::new(),
            chord: (Button::Lb, Button::A),
            window,
            status,
            message: String::new(),
        }
    }

    fn save(&mut self) {
        match self.config.save() {
            Ok(()) => {
                self.saved = self.config.clone();
                let _ = bus::call("Reload", None);
                self.message = "Saved".into();
            }
            Err(e) => self.message = format!("{e:#}"),
        }
    }

    fn replace(&mut self, config: Config) {
        self.classes = lines(&config.games.classes);
        self.exclude = lines(&config.games.exclude);
        self.config = config;
        if !self.config.profiles.contains_key(&self.profile) {
            self.profile = DEFAULT_PROFILE.into();
        }
    }

    fn profile_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Profile");
            egui::ComboBox::from_id_salt("profile")
                .selected_text(&self.profile)
                .show_ui(ui, |ui| {
                    for name in self.config.profiles.keys() {
                        ui.selectable_value(&mut self.profile, name.clone(), name);
                    }
                });
            ui.add_space(16.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.new_profile)
                    .hint_text("new profile name")
                    .desired_width(150.0),
            );
            let name = self.new_profile.trim().to_string();
            let valid = !name.is_empty() && !self.config.profiles.contains_key(&name);
            if ui.add_enabled(valid, egui::Button::new("Add")).clicked() {
                self.config.profiles.insert(
                    name.clone(),
                    Profile {
                        inherit: Some(DEFAULT_PROFILE.into()),
                        ..Default::default()
                    },
                );
                self.profile = name;
                self.new_profile.clear();
            }
            if self.profile != DEFAULT_PROFILE && ui.button("Delete profile").clicked() {
                self.config.profiles.remove(&self.profile);
                self.config.rules.retain(|r| r.profile != self.profile);
                self.profile = DEFAULT_PROFILE.into();
            }
        });
    }

    fn buttons_tab(&mut self, ui: &mut egui::Ui) {
        self.profile_bar(ui);
        let resolved = self.config.resolve(&self.profile);
        let parent = self
            .config
            .profiles
            .get(&self.profile)
            .and_then(|p| p.inherit.clone())
            .map(|name| self.config.resolve(&name));
        let Some(profile) = self.config.profiles.get_mut(&self.profile) else {
            return;
        };
        if let Some(inherit) = &profile.inherit {
            ui.weak(format!("Empty fields use the “{inherit}” profile."));
        }
        ui.add_space(8.0);
        egui::Grid::new("sticks").show(ui, |ui| {
            for (label, id, role, effective) in [
                (
                    "Left stick",
                    "left_stick",
                    &mut profile.left_stick,
                    resolved.left_stick,
                ),
                (
                    "Right stick",
                    "right_stick",
                    &mut profile.right_stick,
                    resolved.right_stick,
                ),
            ] {
                ui.label(label);
                let mut value = effective;
                egui::ComboBox::from_id_salt(id)
                    .selected_text(format!("{value:?}"))
                    .show_ui(ui, |ui| {
                        for option in [
                            StickRole::Mouse,
                            StickRole::Scroll,
                            StickRole::Arrows,
                            StickRole::None,
                        ] {
                            ui.selectable_value(&mut value, option, format!("{option:?}"));
                        }
                    });
                if value != effective {
                    *role = Some(value);
                }
                ui.end_row();
            }
        });

        ui.add_space(12.0);
        ui.heading("Buttons");
        egui::Grid::new("singles").striped(true).show(ui, |ui| {
            for button in Button::ALL {
                ui.label(button_label(button));
                let key = button.name().to_string();
                let mut value = profile.bindings.get(&key).cloned().unwrap_or_default();
                let inherited = parent
                    .as_ref()
                    .and_then(|p| p.single.get(&button))
                    .map_or(String::new(), describe);
                let before = value.clone();
                action_editor(ui, &key, &mut value, &inherited);
                if value != before {
                    if value.is_empty() {
                        profile.bindings.remove(&key);
                    } else {
                        profile.bindings.insert(key, value);
                    }
                }
                ui.end_row();
            }
        });

        ui.add_space(12.0);
        ui.heading("Combinations");
        ui.weak("A button used to start a combination acts on its own when released.");
        let chords: Vec<String> = profile
            .bindings
            .keys()
            .filter(|k| k.contains('+'))
            .cloned()
            .collect();
        egui::Grid::new("chords").striped(true).show(ui, |ui| {
            for key in chords {
                ui.label(chord_label(&key));
                let mut value = profile.bindings[&key].clone();
                action_editor(ui, &key, &mut value, "");
                profile.bindings.insert(key.clone(), value);
                if ui.button("Remove").clicked() {
                    profile.bindings.remove(&key);
                }
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            for (id, button) in [
                ("chord_a", &mut self.chord.0),
                ("chord_b", &mut self.chord.1),
            ] {
                egui::ComboBox::from_id_salt(id)
                    .selected_text(button_label(*button))
                    .show_ui(ui, |ui| {
                        for b in Button::ALL {
                            ui.selectable_value(button, b, button_label(b));
                        }
                    });
            }
            let (m, b) = self.chord;
            let key = format!("{}+{}", m.name(), b.name());
            let valid = m != b && !profile.bindings.contains_key(&key);
            if ui
                .add_enabled(valid, egui::Button::new("Add combination"))
                .clicked()
            {
                profile.bindings.insert(key, "none".into());
            }
        });
    }

    fn pointer_tab(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.config.pointer;
        ui.heading("Pointer and scrolling");
        egui::Grid::new("pointer").show(ui, |ui| {
            for (label, value, range) in [
                (
                    "Pointer speed (pixels per second)",
                    &mut p.speed,
                    200.0..=4000.0,
                ),
                ("Response curve", &mut p.curve, 1.0..=4.0),
                ("Stick dead zone", &mut p.deadzone, 0.02..=0.5),
                (
                    "Scroll speed (notches per second)",
                    &mut p.scroll_speed,
                    2.0..=60.0,
                ),
                ("Slow pointer factor", &mut p.precision_factor, 0.05..=1.0),
                ("Fast pointer factor", &mut p.fast_factor, 1.0..=5.0),
            ] {
                ui.label(label);
                ui.add(egui::Slider::new(value, range));
                ui.end_row();
            }
        });
        ui.checkbox(&mut p.natural_scroll, "Natural scrolling");

        ui.add_space(12.0);
        ui.heading("On-screen keyboard");
        egui::Grid::new("osk").show(ui, |ui| {
            ui.label("Size");
            ui.add(egui::Slider::new(
                &mut self.config.keyboard.scale,
                0.6..=2.0,
            ));
            ui.end_row();
            ui.label("Opacity");
            ui.add(egui::Slider::new(
                &mut self.config.keyboard.opacity,
                0.4..=1.0,
            ));
            ui.end_row();
        });

        ui.add_space(12.0);
        ui.heading("General");
        let g = &mut self.config.general;
        ui.checkbox(
            &mut g.notifications,
            "Show mode and profile changes on screen",
        );
        ui.checkbox(
            &mut g.grab,
            "Hide the controller from other programs in desktop mode",
        );
        ui.checkbox(
            &mut g.swap_xy,
            "Swap X and Y (if they are detected wrongly)",
        );
        ui.add_space(6.0);
        ui.label("Hold to switch between desktop and game mode:");
        ui.horizontal_wrapped(|ui| {
            for b in Button::ALL {
                let name = b.name().to_string();
                let mut on = g.toggle_combo.contains(&name);
                if ui.toggle_value(&mut on, button_label(b)).changed() {
                    if on {
                        g.toggle_combo.push(name);
                    } else {
                        g.toggle_combo.retain(|n| n != &name);
                    }
                }
            }
        });
        ui.add(egui::Slider::new(&mut g.toggle_hold_ms, 200..=3000).text("milliseconds"));
        if g.toggle_combo.is_empty() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Without buttons the mode can only be switched from the tray.",
            );
        }
    }

    fn games_tab(&mut self, ui: &mut egui::Ui) {
        let g = &mut self.config.games;
        ui.heading("Game detection");
        ui.label("In game mode PadPilot sends nothing and leaves the controller to the game.");
        ui.checkbox(&mut g.auto, "Switch to game mode automatically");
        ui.add_enabled_ui(g.auto, |ui| {
            ui.checkbox(&mut g.fullscreen, "Fullscreen windows are games");
            ui.checkbox(
                &mut g.gamemode,
                "A program registered with GameMode is a game",
            );
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("Daemon status");
            if ui.button("Refresh").clicked() {
                (self.window, self.status) = daemon_status();
            }
        });
        egui::Grid::new("daemon_status").show(ui, |ui| {
            for line in self.status.lines() {
                let (label, value) = if line.starts_with("  ") {
                    ("", line.trim())
                } else {
                    line.split_once(": ").unwrap_or(("", line))
                };
                ui.weak(label);
                ui.label(if value.is_empty() { "—" } else { value });
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        ui.columns(2, |columns| {
            columns[0].label("Games (window class, one per line)");
            columns[0].add(egui::TextEdit::multiline(&mut self.classes).desired_rows(10));
            columns[1].label("Never games");
            columns[1].add(egui::TextEdit::multiline(&mut self.exclude).desired_rows(10));
        });
        g.classes = split_lines(&self.classes);
        g.exclude = split_lines(&self.exclude);

        ui.add_space(12.0);
        ui.heading("Profiles by window");
        let names: Vec<String> = self.config.profiles.keys().cloned().collect();
        let mut remove = None;
        egui::Grid::new("rules").show(ui, |ui| {
            for (index, rule) in self.config.rules.iter_mut().enumerate() {
                ui.add(egui::TextEdit::singleline(&mut rule.class).desired_width(220.0));
                egui::ComboBox::from_id_salt(("rule", index))
                    .selected_text(&rule.profile)
                    .show_ui(ui, |ui| {
                        for name in &names {
                            ui.selectable_value(&mut rule.profile, name.clone(), name);
                        }
                    });
                if ui.button("Remove").clicked() {
                    remove = Some(index);
                }
                ui.end_row();
            }
        });
        if let Some(index) = remove {
            self.config.rules.remove(index);
        }
        if ui.button("Add rule").clicked() {
            self.config.rules.push(Rule {
                class: self.window.clone(),
                profile: DEFAULT_PROFILE.into(),
            });
        }
    }
}

/// An action in configuration syntax, for placeholder texts.
fn describe(action: &Action) -> String {
    PRESETS
        .iter()
        .find(|(_, text)| Action::parse(text).as_ref() == Ok(action))
        .map_or_else(|| "inherited".into(), |(label, _)| label.to_string())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Buttons, "Buttons");
                ui.selectable_value(&mut self.tab, Tab::Pointer, "Pointer and general");
                ui.selectable_value(&mut self.tab, Tab::Games, "Games and profiles");
            });
        });
        egui::Panel::bottom("save").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let dirty = self.config != self.saved;
                if ui.add_enabled(dirty, egui::Button::new("Save")).clicked() {
                    self.save();
                }
                if ui
                    .add_enabled(dirty, egui::Button::new("Discard"))
                    .clicked()
                {
                    let saved = self.saved.clone();
                    self.replace(saved);
                }
                if ui.button("Restore defaults").clicked() {
                    self.replace(Config::default());
                }
                if !dirty {
                    ui.weak(&self.message);
                }
            });
            ui.add_space(4.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| match self.tab {
                    Tab::Buttons => self.buttons_tab(ui),
                    Tab::Pointer => self.pointer_tab(ui),
                    Tab::Games => self.games_tab(ui),
                });
        });
    }
}

pub fn run() -> Result<()> {
    let config = Config::load_or_create()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("padpilot")
            .with_inner_size([780.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native(
        "PadPilot",
        options,
        Box::new(|_| Ok(Box::new(App::new(config)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
