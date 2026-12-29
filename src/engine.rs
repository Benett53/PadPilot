//! Turns controller input into effects. Holds no file descriptors, so the whole
//! behaviour can be tested without devices.

use crate::{
    action::Action,
    button::Button,
    config::{class_matches, Config, Resolved, StickRole, DEFAULT_PROFILE},
    keys,
    osk::{self, Direction, Osk},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// Time a tapped key stays down, long enough to survive button debouncing.
const TAP: Duration = Duration::from_millis(40);
const REPEAT_DELAY: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// Longest time step used for pointer movement.
const MAX_STEP: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Desktop,
    Game,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Desktop => "desktop",
            Mode::Game => "game",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PadEvent {
    Button(Button, bool),
    /// Stick position from -1 to 1, down and right positive.
    Axis(Axis, f32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Key or mouse button.
    Key(u16, bool),
    Move(i32, i32),
    /// High resolution wheel units, 120 per notch. Up and right positive.
    Scroll(i32, i32),
    Shortcut {
        component: String,
        name: String,
    },
    Run(String),
    /// New keyboard state, or `None` to close it.
    Keyboard(Option<Osk>),
    ModeChanged(Mode),
    ProfileChanged(String),
    OpenSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Override {
    None,
    /// Set with the controller; dropped when another window becomes active.
    UntilWindowChange(Mode),
    /// Set from the tray or command line.
    Fixed(Mode),
}

/// What a held controller button is currently doing.
#[derive(Debug, Clone)]
enum Held {
    Keys(Vec<u16>),
    Precision,
    Fast,
}

struct OpenKeyboard {
    osk: Osk,
}

pub struct Engine {
    config: Config,
    profile: Resolved,
    profile_name: String,
    /// Chosen by hand; otherwise the window rules decide.
    manual_profile: Option<String>,

    mode: Mode,
    mode_override: Override,
    window_id: String,
    window_class: String,
    window_fullscreen: bool,
    /// The active window belongs to a process a game launcher started.
    window_launched_game: bool,
    gamemode_active: bool,

    key_count: BTreeMap<u16, u32>,
    keyboard: Option<OpenKeyboard>,
    // The device being processed and all other connected devices.
    input: Controller,
    others: Vec<Controller>,
}

#[derive(Default)]
struct Controller {
    id: Option<i32>,
    typing: Option<(Button, Vec<u16>)>,
    held: BTreeSet<Button>,
    active: BTreeMap<Button, Held>,
    /// Buttons that act on release unless used in a chord or combo first.
    pending: BTreeSet<Button>,
    combo_since: Option<Instant>,

    axes: [f32; 4],
    stick_keys: [Option<u16>; 4],

    releases: Vec<(Instant, Vec<u16>)>,

    repeat: Option<(Direction, Instant)>,

    last_tick: Option<Instant>,
    move_rest: (f32, f32),
    scroll_rest: (f32, f32),
}

fn axis_index(axis: Axis) -> usize {
    match axis {
        Axis::LeftX => 0,
        Axis::LeftY => 1,
        Axis::RightX => 2,
        Axis::RightY => 3,
    }
}

/// Radial dead zone followed by the response curve.
fn shape(x: f32, y: f32, deadzone: f32, curve: f32) -> (f32, f32) {
    let magnitude = x.hypot(y);
    if magnitude <= deadzone || magnitude == 0.0 {
        return (0.0, 0.0);
    }
    let range = (0.95 - deadzone).max(0.05);
    let scaled = ((magnitude - deadzone) / range).min(1.0).powf(curve);
    (x / magnitude * scaled, y / magnitude * scaled)
}

fn take_whole(rest: &mut f32) -> i32 {
    let whole = rest.trunc();
    *rest -= whole;
    whole as i32
}

impl Engine {
    pub fn new(config: Config) -> Engine {
        let profile = config.resolve(DEFAULT_PROFILE);
        Engine {
            config,
            profile,
            profile_name: DEFAULT_PROFILE.into(),
            manual_profile: None,
            mode: Mode::Desktop,
            mode_override: Override::None,
            window_id: String::new(),
            window_class: String::new(),
            window_fullscreen: false,
            window_launched_game: false,
            gamemode_active: false,
            key_count: BTreeMap::new(),
            keyboard: None,
            input: Controller::default(),
            others: Vec::new(),
        }
    }

    fn controllers(&mut self) -> impl Iterator<Item = &mut Controller> {
        std::iter::once(&mut self.input).chain(self.others.iter_mut())
    }

    pub fn handle_from(&mut self, id: i32, event: PadEvent, now: Instant) -> Vec<Effect> {
        let id = Some(id);
        if self.input.id.is_none() {
            self.input.id = id;
        } else if self.input.id != id {
            if let Some(other) = self.others.iter_mut().find(|c| c.id == id) {
                std::mem::swap(&mut self.input, other);
            } else {
                let next = Controller {
                    id,
                    ..Default::default()
                };
                self.others.push(std::mem::replace(&mut self.input, next));
            }
        }
        self.handle(event, now)
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn profile_name(&self) -> &str {
        &self.profile_name
    }

    pub fn manual_profile(&self) -> Option<&str> {
        self.manual_profile.as_deref()
    }

    pub fn fixed_mode(&self) -> Option<Mode> {
        match self.mode_override {
            Override::Fixed(m) => Some(m),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn keyboard_open(&self) -> bool {
        self.keyboard.is_some()
    }

    /// Whether the controller should be hidden from other programs.
    pub fn wants_grab(&self) -> bool {
        self.mode == Mode::Desktop && self.config.general.grab
    }

    pub fn set_config(&mut self, config: Config) -> Vec<Effect> {
        let mut out = self.release_all();
        self.config = config;
        self.apply_profile(&mut out, true);
        self.apply_mode(&mut out);
        out
    }

    pub fn set_window(
        &mut self,
        id: &str,
        class: &str,
        fullscreen: bool,
        game: bool,
    ) -> Vec<Effect> {
        let mut out = Vec::new();
        if !id.is_empty()
            && id != self.window_id
            && matches!(self.mode_override, Override::UntilWindowChange(_))
        {
            self.mode_override = Override::None;
        }
        if !id.is_empty() {
            self.window_id = id.to_string();
        }
        self.window_class = class.to_string();
        self.window_fullscreen = fullscreen;
        self.window_launched_game = game;
        self.apply_profile(&mut out, false);
        self.apply_mode(&mut out);
        out
    }

    pub fn set_gamemode(&mut self, active: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        self.gamemode_active = active;
        self.apply_mode(&mut out);
        out
    }

    /// `None` returns to automatic detection.
    pub fn set_fixed_mode(&mut self, mode: Option<Mode>) -> Vec<Effect> {
        let mut out = Vec::new();
        self.mode_override = mode.map_or(Override::None, Override::Fixed);
        self.apply_mode(&mut out);
        out
    }

    pub fn toggle_mode(&mut self) -> Vec<Effect> {
        let target = match self.mode {
            Mode::Desktop => Mode::Game,
            Mode::Game => Mode::Desktop,
        };
        self.mode_override = if target == self.detection().0 {
            Override::None
        } else {
            Override::UntilWindowChange(target)
        };
        let mut out = Vec::new();
        self.apply_mode(&mut out);
        out
    }

    pub fn set_profile(&mut self, name: Option<&str>) -> Vec<Effect> {
        let mut out = Vec::new();
        self.manual_profile = name
            .filter(|n| *n != DEFAULT_PROFILE && self.config.profiles.contains_key(*n))
            .map(str::to_string);
        self.apply_profile(&mut out, false);
        out
    }

    pub fn toggle_keyboard(&mut self) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.keyboard.is_some() {
            self.close_keyboard(&mut out);
        } else if self.mode == Mode::Desktop {
            // The sticks move the highlight now and must not keep keys down.
            let mut keys = Vec::new();
            for c in self.controllers() {
                keys.extend(std::mem::take(&mut c.stick_keys).into_iter().flatten());
                c.pending.clear();
            }
            self.release(&keys, &mut out);
            let osk = Osk::default();
            out.push(Effect::Keyboard(Some(osk.clone())));
            self.keyboard = Some(OpenKeyboard { osk });
        }
        out
    }

    pub fn window_class(&self) -> &str {
        &self.window_class
    }

    pub fn mode_reason(&self) -> &'static str {
        match self.mode_override {
            Override::None => self.detection().1,
            Override::Fixed(_) => "fixed mode",
            Override::UntilWindowChange(_) => "manual until window change",
        }
    }

    fn detection(&self) -> (Mode, &'static str) {
        let games = &self.config.games;
        let class = &self.window_class;
        if !games.auto {
            (Mode::Desktop, "automatic detection disabled")
        } else if class.is_empty() {
            (Mode::Desktop, "no window class")
        } else if games.exclude.iter().any(|p| class_matches(p, class)) {
            (Mode::Desktop, "excluded window class")
        } else if self.window_launched_game {
            (Mode::Game, "SteamGameId")
        } else if games.classes.iter().any(|p| class_matches(p, class)) {
            (Mode::Game, "game window class")
        } else if games.fullscreen && self.window_fullscreen {
            (Mode::Game, "fullscreen")
        } else if games.gamemode && self.gamemode_active {
            (Mode::Game, "GameMode")
        } else {
            (Mode::Desktop, "no game detected")
        }
    }

    fn apply_mode(&mut self, out: &mut Vec<Effect>) {
        let mode = match self.mode_override {
            Override::None => self.detection().0,
            Override::UntilWindowChange(m) | Override::Fixed(m) => m,
        };
        if mode == self.mode {
            return;
        }
        out.extend(self.release_all());
        self.mode = mode;
        out.push(Effect::ModeChanged(mode));
    }

    fn apply_profile(&mut self, out: &mut Vec<Effect>, reload: bool) {
        let name = self
            .manual_profile
            .clone()
            .or_else(|| {
                self.config
                    .rules
                    .iter()
                    .find(|r| class_matches(&r.class, &self.window_class))
                    .map(|r| r.profile.clone())
            })
            .filter(|n| self.config.profiles.contains_key(n))
            .unwrap_or_else(|| DEFAULT_PROFILE.to_string());
        let changed = name != self.profile_name;
        if changed || reload {
            if changed {
                // Held keys belong to the old bindings.
                self.release_keys(out);
                out.push(Effect::ProfileChanged(name.clone()));
            }
            self.profile = self.config.resolve(&name);
            self.profile_name = name;
        }
    }

    // Output keys are reference counted: two buttons may hold the same key.

    fn press(&mut self, codes: &[u16], out: &mut Vec<Effect>) {
        for &code in codes {
            let count = self.key_count.entry(code).or_insert(0);
            *count += 1;
            if *count == 1 {
                out.push(Effect::Key(code, true));
            }
        }
    }

    fn release(&mut self, codes: &[u16], out: &mut Vec<Effect>) {
        for &code in codes.iter().rev() {
            if let Some(count) = self.key_count.get_mut(&code) {
                *count -= 1;
                if *count == 0 {
                    self.key_count.remove(&code);
                    out.push(Effect::Key(code, false));
                }
            }
        }
    }

    fn release_keys(&mut self, out: &mut Vec<Effect>) {
        for code in std::mem::take(&mut self.key_count).into_keys() {
            out.push(Effect::Key(code, false));
        }
        for c in self.controllers() {
            c.active.clear();
            c.releases.clear();
            c.stick_keys = [None; 4];
            c.typing = None;
            c.pending.clear();
        }
    }

    /// Releases every output key and closes the keyboard. Buttons still held
    /// on the controller do nothing until pressed again.
    pub fn release_all(&mut self) -> Vec<Effect> {
        let mut out = Vec::new();
        self.close_keyboard(&mut out);
        self.release_keys(&mut out);
        for c in self.controllers() {
            c.repeat = None;
            c.combo_since = None;
        }
        out
    }

    /// Forgets the controller state after a device disappeared.
    pub fn disconnected(&mut self, id: i32) -> Vec<Effect> {
        let id = Some(id);
        let c = if self.input.id == id {
            std::mem::replace(&mut self.input, self.others.pop().unwrap_or_default())
        } else if let Some(i) = self.others.iter().position(|c| c.id == id) {
            self.others.swap_remove(i)
        } else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for action in c.active.into_values() {
            if let Held::Keys(keys) = action {
                self.release(&keys, &mut out);
            }
        }
        for (_, keys) in c.releases {
            self.release(&keys, &mut out);
        }
        for code in c.stick_keys.into_iter().flatten() {
            if self.keyboard.is_none() {
                self.release(&[code], &mut out);
            }
        }
        if let Some((_, keys)) = c.typing {
            self.release(&keys, &mut out);
        }
        out
    }

    fn close_keyboard(&mut self, out: &mut Vec<Effect>) {
        if self.keyboard.take().is_some() {
            let mut keys = Vec::new();
            for c in self.controllers() {
                if let Some((_, codes)) = c.typing.take() {
                    keys.extend(codes);
                }
                c.repeat = None;
                c.stick_keys = [None; 4];
                c.pending.clear();
            }
            self.release(&keys, out);
            out.push(Effect::Keyboard(None));
        }
    }

    fn handle(&mut self, event: PadEvent, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        match event {
            PadEvent::Button(button, true) => {
                if self.input.held.insert(button) {
                    self.button_down(button, now, &mut out);
                }
            }
            PadEvent::Button(button, false) => {
                if self.input.held.remove(&button) {
                    self.button_up(button, now, &mut out);
                }
            }
            PadEvent::Axis(axis, value) => {
                self.input.axes[axis_index(axis)] = value.clamp(-1.0, 1.0);
                if self.mode == Mode::Desktop {
                    self.stick_events(now, &mut out);
                }
            }
        }
        out
    }

    fn button_down(&mut self, button: Button, now: Instant, out: &mut Vec<Effect>) {
        let combo = self.config.toggle_combo();
        if combo.contains(&button) && combo.iter().all(|b| self.input.held.contains(b)) {
            self.input.combo_since = Some(now);
        }
        if self.mode == Mode::Game {
            return;
        }
        let in_combo = combo.len() > 1 && combo.contains(&button);
        if self.keyboard.is_some() {
            if in_combo {
                self.input.pending.insert(button);
            } else {
                self.keyboard_down(button, now, out);
            }
            return;
        }

        let chord = self
            .input
            .held
            .iter()
            .filter(|m| **m != button)
            .find_map(|m| Some((*m, self.profile.chords.get(&(*m, button))?.clone())));
        if let Some((modifier, action)) = chord {
            self.input.pending.remove(&modifier);
            self.run(button, action, now, out);
            return;
        }
        // Wait for the release if the button may still become part of a chord
        // or of the toggle combo.
        // Actions that only last while held cannot wait.
        let held_action = matches!(
            self.profile.single.get(&button),
            Some(Action::Precision | Action::Fast)
        );
        if (self.profile.is_modifier(button) || in_combo) && !held_action {
            self.input.pending.insert(button);
            return;
        }
        if let Some(action) = self.profile.single.get(&button).cloned() {
            self.run(button, action, now, out);
        }
    }

    fn button_up(&mut self, button: Button, now: Instant, out: &mut Vec<Effect>) {
        if self.config.toggle_combo().contains(&button) {
            self.input.combo_since = None;
        }
        if let Some((_, direction_button)) = self.repeat_button() {
            if direction_button == button {
                self.input.repeat = None;
            }
        }
        if let Some((_, codes)) = self.input.typing.take_if(|(b, _)| *b == button) {
            self.release(&codes, out);
            if let Some(kb) = &mut self.keyboard {
                kb.osk.consume();
                out.push(Effect::Keyboard(Some(kb.osk.clone())));
            }
            return;
        }
        if self.input.pending.remove(&button) {
            if self.keyboard.is_some() {
                self.keyboard_down(button, now, out);
                if let Some((_, codes)) = self.input.typing.take_if(|(b, _)| *b == button) {
                    self.input.releases.push((now + TAP, codes));
                }
                return;
            }
            if let Some(action) = self.profile.single.get(&button).cloned() {
                self.run(button, action, now, out);
                // A tap: schedule the release instead of waiting for one.
                if let Some(Held::Keys(codes)) = self.input.active.remove(&button) {
                    self.input.releases.push((now + TAP, codes));
                }
            }
            return;
        }
        if let Some(Held::Keys(codes)) = self.input.active.remove(&button) {
            self.release(&codes, out);
        }
    }

    fn run(&mut self, button: Button, action: Action, now: Instant, out: &mut Vec<Effect>) {
        match action {
            Action::None => {}
            Action::Keys(codes) => {
                self.press(&codes, out);
                self.input.active.insert(button, Held::Keys(codes));
            }
            Action::Precision => {
                self.input.active.insert(button, Held::Precision);
            }
            Action::Fast => {
                self.input.active.insert(button, Held::Fast);
            }
            Action::Shortcut { component, name } => out.push(Effect::Shortcut { component, name }),
            Action::Run(command) => out.push(Effect::Run(command)),
            Action::Settings => out.push(Effect::OpenSettings),
            Action::Keyboard => {
                out.extend(self.toggle_keyboard());
                self.stick_events(now, out);
            }
            Action::ToggleMode => out.extend(self.toggle_mode()),
            Action::NextProfile => {
                let names: Vec<String> = self.config.profiles.keys().cloned().collect();
                // "desktop" first, meaning automatic selection.
                let mut order = vec![DEFAULT_PROFILE.to_string()];
                order.extend(names.into_iter().filter(|n| n != DEFAULT_PROFILE));
                let current = self.manual_profile.as_deref().unwrap_or(DEFAULT_PROFILE);
                let index = order.iter().position(|n| n == current).unwrap_or(0);
                let next = order[(index + 1) % order.len()].clone();
                out.extend(self.set_profile(Some(&next)));
            }
            Action::Profile(name) => {
                let next = (self.manual_profile.as_deref() != Some(name.as_str())).then_some(name);
                out.extend(self.set_profile(next.as_deref()));
            }
        }
    }

    fn keyboard_down(&mut self, button: Button, now: Instant, out: &mut Vec<Effect>) {
        use evdev::KeyCode as K;
        let direct = |code: K| Some(code.0);
        let code = match button {
            Button::Up | Button::Down | Button::Left | Button::Right => {
                let direction = match button {
                    Button::Up => Direction::Up,
                    Button::Down => Direction::Down,
                    Button::Left => Direction::Left,
                    _ => Direction::Right,
                };
                self.navigate(direction, out);
                self.input.repeat = Some((direction, now + REPEAT_DELAY));
                return;
            }
            Button::A => {
                let Some(kb) = &mut self.keyboard else { return };
                let code = kb.osk.selected().code;
                if osk::is_modifier(code) {
                    kb.osk.cycle(code);
                    out.push(Effect::Keyboard(Some(kb.osk.clone())));
                    return;
                }
                Some(code)
            }
            Button::X => direct(K::KEY_BACKSPACE),
            Button::Y => direct(K::KEY_SPACE),
            Button::Start => direct(K::KEY_ENTER),
            Button::Lb => {
                self.cycle_modifier(osk::SHIFT, out);
                return;
            }
            Button::Rb => {
                self.cycle_modifier(osk::ALTGR, out);
                return;
            }
            Button::Back => {
                if let Some(kb) = &mut self.keyboard {
                    kb.osk.at_top = !kb.osk.at_top;
                    out.push(Effect::Keyboard(Some(kb.osk.clone())));
                }
                return;
            }
            Button::B => {
                self.close_keyboard(out);
                return;
            }
            Button::Rt => {
                // Click with the pointer while the keyboard stays open.
                self.run(button, Action::Keys(vec![keys::BTN_LEFT]), now, out);
                return;
            }
            Button::Lt => {
                self.run(button, Action::Precision, now, out);
                return;
            }
            _ => None,
        };
        let Some(code) = code else { return };
        let Some(kb) = &mut self.keyboard else { return };
        if self.input.typing.is_some() {
            return;
        }
        let mut codes = kb.osk.active_modifiers();
        codes.push(code);
        self.input.typing = Some((button, codes.clone()));
        self.press(&codes, out);
    }

    fn navigate(&mut self, direction: Direction, out: &mut Vec<Effect>) {
        if let Some(kb) = &mut self.keyboard {
            kb.osk.navigate(direction);
            out.push(Effect::Keyboard(Some(kb.osk.clone())));
        }
    }

    fn cycle_modifier(&mut self, code: u16, out: &mut Vec<Effect>) {
        if let Some(kb) = &mut self.keyboard {
            kb.osk.cycle(code);
            out.push(Effect::Keyboard(Some(kb.osk.clone())));
        }
    }

    /// The button whose release stops the current key repeat.
    fn repeat_button(&self) -> Option<(Direction, Button)> {
        let (direction, _) = self.input.repeat?;
        let button = match direction {
            Direction::Up => Button::Up,
            Direction::Down => Button::Down,
            Direction::Left => Button::Left,
            Direction::Right => Button::Right,
        };
        Some((direction, button))
    }

    fn stick_role(&self, stick: usize) -> StickRole {
        if self.keyboard.is_some() {
            // Left stick drives the highlight, right stick the pointer.
            return if stick == 0 {
                StickRole::Arrows
            } else {
                StickRole::Mouse
            };
        }
        if stick == 0 {
            self.profile.left_stick
        } else {
            self.profile.right_stick
        }
    }

    /// Digital use of a stick: arrow keys, or moving across the keyboard.
    fn stick_events(&mut self, now: Instant, out: &mut Vec<Effect>) {
        use evdev::KeyCode as K;
        for stick in 0..2 {
            let role = self.stick_role(stick);
            let (x, y) = (self.input.axes[stick * 2], self.input.axes[stick * 2 + 1]);
            for (slot, value) in [(stick * 2, x), (stick * 2 + 1, y)] {
                let horizontal = slot % 2 == 0;
                // Hysteresis: engage at 0.6, let go below 0.4.
                let threshold = if self.input.stick_keys[slot].is_some() {
                    0.4
                } else {
                    0.6
                };
                let other = if horizontal { y } else { x };
                let code = (role == StickRole::Arrows
                    && value.abs() > threshold
                    && (self.keyboard.is_none() || value.abs() >= other.abs()))
                .then_some(match (horizontal, value > 0.0) {
                    (true, false) => K::KEY_LEFT.0,
                    (true, true) => K::KEY_RIGHT.0,
                    (false, false) => K::KEY_UP.0,
                    (false, true) => K::KEY_DOWN.0,
                });
                if code == self.input.stick_keys[slot] {
                    continue;
                }
                let previous = std::mem::replace(&mut self.input.stick_keys[slot], code);
                if self.keyboard.is_some() {
                    match code {
                        Some(c) => {
                            let direction = match K::new(c) {
                                K::KEY_LEFT => Direction::Left,
                                K::KEY_RIGHT => Direction::Right,
                                K::KEY_UP => Direction::Up,
                                _ => Direction::Down,
                            };
                            self.navigate(direction, out);
                            self.input.repeat = Some((direction, now + REPEAT_DELAY));
                        }
                        None => {
                            if self.input.stick_keys[0].is_none()
                                && self.input.stick_keys[1].is_none()
                            {
                                self.input.repeat = None;
                            }
                        }
                    }
                } else {
                    if let Some(c) = previous {
                        self.release(&[c], out);
                    }
                    if let Some(c) = code {
                        self.press(&[c], out);
                    }
                }
            }
        }
    }

    /// Advances everything that depends on time.
    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = self.tick_controller(now);
        for i in 0..self.others.len() {
            std::mem::swap(&mut self.input, &mut self.others[i]);
            out.extend(self.tick_controller(now));
            std::mem::swap(&mut self.input, &mut self.others[i]);
        }
        out
    }

    fn tick_controller(&mut self, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        let dt = self
            .input
            .last_tick
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32())
            .min(MAX_STEP);
        self.input.last_tick = Some(now);

        let due: Vec<Vec<u16>> = {
            let (due, later) = std::mem::take(&mut self.input.releases)
                .into_iter()
                .partition::<Vec<_>, _>(|(at, _)| *at <= now);
            self.input.releases = later;
            due.into_iter().map(|(_, codes)| codes).collect()
        };
        for codes in due {
            self.release(&codes, &mut out);
        }

        if let Some(since) = self.input.combo_since {
            if now.duration_since(since)
                >= Duration::from_millis(self.config.general.toggle_hold_ms)
            {
                self.input.combo_since = None;
                for button in self.config.toggle_combo() {
                    self.input.pending.remove(&button);
                }
                out.extend(self.toggle_mode());
            }
        }

        if let Some((direction, at)) = self.input.repeat {
            if now >= at {
                self.navigate(direction, &mut out);
                self.input.repeat = Some((direction, now + REPEAT_EVERY));
            }
        }

        if self.mode == Mode::Desktop {
            self.pointer(dt, &mut out);
        }
        // Do not count the time spent idle towards the next movement.
        if !self.needs_tick(&self.input) {
            self.input.last_tick = None;
        }
        out
    }

    fn pointer(&mut self, dt: f32, out: &mut Vec<Effect>) {
        let p = &self.config.pointer;
        let mut factor = 1.0;
        if self
            .input
            .active
            .values()
            .any(|h| matches!(h, Held::Precision))
        {
            factor *= p.precision_factor;
        }
        if self.input.active.values().any(|h| matches!(h, Held::Fast)) {
            factor *= p.fast_factor;
        }
        let (mut moving, mut scrolling) = (false, false);
        for stick in 0..2 {
            let role = self.stick_role(stick);
            let (x, y) = shape(
                self.input.axes[stick * 2],
                self.input.axes[stick * 2 + 1],
                p.deadzone,
                p.curve,
            );
            if x == 0.0 && y == 0.0 {
                continue;
            }
            match role {
                StickRole::Mouse => {
                    moving = true;
                    self.input.move_rest.0 += x * p.speed * factor * dt;
                    self.input.move_rest.1 += y * p.speed * factor * dt;
                }
                StickRole::Scroll => {
                    scrolling = true;
                    // Ignore small sideways drift.
                    let x = if x.abs() * 2.0 < y.abs() { 0.0 } else { x };
                    let y = if y.abs() * 2.0 < x.abs() { 0.0 } else { y };
                    let direction = if p.natural_scroll { -1.0 } else { 1.0 };
                    let units = p.scroll_speed * 120.0 * factor * dt * direction;
                    self.input.scroll_rest.0 += x * units;
                    self.input.scroll_rest.1 -= y * units;
                }
                StickRole::Arrows | StickRole::None => {}
            }
        }
        if !moving {
            self.input.move_rest = (0.0, 0.0);
        }
        if !scrolling {
            self.input.scroll_rest = (0.0, 0.0);
        }
        let (dx, dy) = (
            take_whole(&mut self.input.move_rest.0),
            take_whole(&mut self.input.move_rest.1),
        );
        if dx != 0 || dy != 0 {
            out.push(Effect::Move(dx, dy));
        }
        let (sx, sy) = (
            take_whole(&mut self.input.scroll_rest.0),
            take_whole(&mut self.input.scroll_rest.1),
        );
        if sx != 0 || sy != 0 {
            out.push(Effect::Scroll(sx, sy));
        }
    }

    /// How long the caller may sleep before the next `tick`.
    pub fn next_tick(&self) -> Option<Duration> {
        std::iter::once(&self.input)
            .chain(&self.others)
            .any(|c| self.needs_tick(c))
            .then_some(Duration::from_millis(8))
    }

    fn needs_tick(&self, c: &Controller) -> bool {
        let analog = self.mode == Mode::Desktop
            && (0..2).any(|s| {
                c.axes[s * 2].hypot(c.axes[s * 2 + 1]) > self.config.pointer.deadzone
                    && matches!(self.stick_role(s), StickRole::Mouse | StickRole::Scroll)
            });
        let timed = c.combo_since.is_some() || c.repeat.is_some() || !c.releases.is_empty();
        analog || timed
    }
}

#[cfg(test)]
mod tests;
