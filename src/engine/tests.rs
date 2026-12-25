use super::*;
use evdev::KeyCode as K;

struct Rig {
    engine: Engine,
    now: Instant,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            engine: Engine::new(Config::default()),
            now: Instant::now(),
        }
    }

    fn down(&mut self, b: Button) -> Vec<Effect> {
        self.engine.handle(PadEvent::Button(b, true), self.now)
    }

    fn up(&mut self, b: Button) -> Vec<Effect> {
        self.engine.handle(PadEvent::Button(b, false), self.now)
    }

    fn axis(&mut self, a: Axis, v: f32) -> Vec<Effect> {
        self.engine.handle(PadEvent::Axis(a, v), self.now)
    }

    /// Runs ticks for the given time and returns everything they produced.
    fn wait(&mut self, ms: u64) -> Vec<Effect> {
        let mut out = self.engine.tick(self.now);
        for _ in 0..ms / 10 {
            self.now += Duration::from_millis(10);
            out.extend(self.engine.tick(self.now));
        }
        out
    }
}

fn key(code: K, down: bool) -> Effect {
    Effect::Key(code.0, down)
}

#[test]
fn a_button_holds_the_left_mouse_button() {
    let mut rig = Rig::new();
    assert_eq!(rig.down(Button::A), [key(K::BTN_LEFT, true)]);
    assert_eq!(rig.up(Button::A), [key(K::BTN_LEFT, false)]);
}

#[test]
fn modifier_button_acts_on_release() {
    let mut rig = Rig::new();
    assert!(rig.down(Button::Lb).is_empty());
    assert_eq!(rig.up(Button::Lb), [key(K::BTN_SIDE, true)]);
    assert_eq!(rig.wait(60), [key(K::BTN_SIDE, false)]);
}

#[test]
fn chord_replaces_both_single_actions() {
    let mut rig = Rig::new();
    rig.down(Button::Lb);
    assert_eq!(
        rig.down(Button::B),
        [Effect::Shortcut {
            component: "kwin".into(),
            name: "Window Close".into()
        }]
    );
    assert!(rig.up(Button::B).is_empty());
    assert!(rig.up(Button::Lb).is_empty());
}

#[test]
fn stick_moves_the_pointer_at_the_configured_speed() {
    let mut rig = Rig::new();
    rig.axis(Axis::LeftX, 1.0);
    let moved: i32 = rig
        .wait(1000)
        .iter()
        .filter_map(|e| match e {
            Effect::Move(x, 0) => Some(*x),
            _ => None,
        })
        .sum();
    assert!((1098..=1100).contains(&moved), "{moved}");
}

#[test]
fn dead_zone_ignores_drift() {
    let mut rig = Rig::new();
    rig.axis(Axis::LeftX, 0.1);
    rig.axis(Axis::RightY, -0.08);
    assert!(rig.wait(200).is_empty());
    assert_eq!(rig.engine.next_tick(), None);
}

#[test]
fn right_stick_down_scrolls_down() {
    let mut rig = Rig::new();
    rig.axis(Axis::RightY, 1.0);
    let effects = rig.wait(100);
    assert!(!effects.is_empty());
    assert!(effects
        .iter()
        .all(|e| matches!(e, Effect::Scroll(0, y) if *y < 0)));
}

#[test]
fn holding_the_combo_toggles_without_tapping() {
    let mut rig = Rig::new();
    rig.down(Button::Back);
    rig.down(Button::Start);
    assert_eq!(rig.wait(1000), [Effect::ModeChanged(Mode::Game)]);
    assert!(rig.up(Button::Back).is_empty());
    assert!(rig.up(Button::Start).is_empty());
    assert_eq!(rig.engine.mode(), Mode::Game);
    assert!(!rig.engine.wants_grab());
}

#[test]
fn short_combo_press_taps_the_single_actions() {
    let mut rig = Rig::new();
    rig.down(Button::Back);
    rig.wait(100);
    assert_eq!(rig.up(Button::Back), [key(K::KEY_ESC, true)]);
    assert_eq!(rig.wait(60), [key(K::KEY_ESC, false)]);
    assert_eq!(rig.engine.mode(), Mode::Desktop);
}

#[test]
fn game_mode_emits_nothing_but_the_toggle() {
    let mut rig = Rig::new();
    rig.engine.set_window("steam_app_620", true, false);
    assert_eq!(rig.engine.mode(), Mode::Game);
    for b in Button::ALL {
        assert!(rig.down(b).is_empty(), "{b:?}");
        assert!(rig.up(b).is_empty(), "{b:?}");
    }
    rig.axis(Axis::LeftX, 1.0);
    rig.axis(Axis::RightY, 1.0);
    assert!(rig.wait(300).is_empty());
    rig.axis(Axis::LeftX, 0.0);
    rig.axis(Axis::RightY, 0.0);
    rig.down(Button::Back);
    rig.down(Button::Start);
    assert_eq!(rig.wait(1000), [Effect::ModeChanged(Mode::Desktop)]);
}

#[test]
fn manual_toggle_lasts_until_the_window_changes() {
    let mut rig = Rig::new();
    rig.engine.set_window("steam_app_620", true, false);
    rig.engine.toggle_mode();
    rig.engine.set_window("steam_app_620", false, false);
    assert_eq!(rig.engine.mode(), Mode::Desktop);
    rig.engine.set_window("org.kde.konsole", false, false);
    rig.engine.set_window("steam_app_620", true, false);
    assert_eq!(rig.engine.mode(), Mode::Game);
}

#[test]
fn fixed_mode_ignores_window_changes() {
    let mut rig = Rig::new();
    rig.engine.set_fixed_mode(Some(Mode::Desktop));
    rig.engine.set_window("steam_app_620", true, false);
    assert_eq!(rig.engine.mode(), Mode::Desktop);
    rig.engine.set_fixed_mode(None);
    assert_eq!(rig.engine.mode(), Mode::Game);
}

#[test]
fn fullscreen_video_stays_in_desktop_mode() {
    let mut rig = Rig::new();
    rig.engine.set_window("mpv", true, false);
    assert_eq!(rig.engine.mode(), Mode::Desktop);
    assert_eq!(rig.engine.profile_name(), "media");
    assert_eq!(rig.down(Button::A), [key(K::KEY_SPACE, true)]);
}

#[test]
fn switching_to_game_releases_held_keys() {
    let mut rig = Rig::new();
    rig.down(Button::A);
    let out = rig.engine.set_window("game.exe", true, false);
    assert_eq!(out[0], key(K::BTN_LEFT, false));
    assert!(rig.up(Button::A).is_empty());
}

#[test]
fn disconnect_releases_held_keys() {
    let mut rig = Rig::new();
    rig.down(Button::A);
    rig.down(Button::Up);
    let out = rig.engine.disconnected();
    assert!(out.contains(&key(K::BTN_LEFT, false)));
    assert!(out.contains(&key(K::KEY_UP, false)));
}

#[test]
fn keyboard_types_the_highlighted_key_with_shift() {
    let mut rig = Rig::new();
    assert!(matches!(
        rig.down(Button::X)[..],
        [Effect::Keyboard(Some(_))]
    ));
    rig.up(Button::X);
    rig.down(Button::Lb);
    rig.up(Button::Lb);
    // The highlight starts on the home row.
    let expected = osk::ROWS[3][6].code;
    assert_eq!(
        rig.down(Button::A),
        [key(K::KEY_LEFTSHIFT, true), Effect::Key(expected, true)]
    );
    let released = rig.up(Button::A);
    assert_eq!(released[0], Effect::Key(expected, false));
    assert_eq!(released[1], key(K::KEY_LEFTSHIFT, false));
    // Shift applied once only.
    assert_eq!(rig.down(Button::A), [Effect::Key(expected, true)]);
}

#[test]
fn keyboard_navigation_repeats_while_held() {
    let mut rig = Rig::new();
    rig.down(Button::X);
    rig.up(Button::X);
    rig.down(Button::Right);
    assert!(rig.wait(600).len() >= 3);
    rig.up(Button::Right);
    assert!(rig.wait(300).is_empty());
}

#[test]
fn closing_the_keyboard_with_b() {
    let mut rig = Rig::new();
    rig.down(Button::X);
    rig.up(Button::X);
    assert_eq!(rig.down(Button::B), [Effect::Keyboard(None)]);
    assert!(rig.up(Button::B).is_empty());
    assert!(!rig.engine.keyboard_open());
}

#[test]
fn every_pressed_key_is_released_again() {
    // Mash every button in pairs and check the output stays balanced.
    let mut rig = Rig::new();
    let mut down = BTreeSet::new();
    let mut apply = |effects: Vec<Effect>| {
        for e in effects {
            if let Effect::Key(code, pressed) = e {
                if pressed {
                    assert!(down.insert(code), "double press {code}");
                } else {
                    assert!(down.remove(&code), "double release {code}");
                }
            }
        }
    };
    for first in Button::ALL {
        for second in Button::ALL {
            apply(rig.down(first));
            apply(rig.down(second));
            apply(rig.up(first));
            apply(rig.up(second));
            apply(rig.wait(100));
            if rig.engine.keyboard_open() {
                apply(rig.engine.toggle_keyboard());
            }
            apply(rig.engine.set_fixed_mode(Some(Mode::Desktop)));
        }
    }
    apply(rig.engine.release_all());
    assert!(down.is_empty(), "{down:?}");
}

#[test]
fn toggle_combo_types_nothing_while_the_keyboard_is_open() {
    let mut rig = Rig::new();
    rig.down(Button::X);
    rig.up(Button::X);
    assert!(rig.down(Button::Back).is_empty());
    assert!(rig.down(Button::Start).is_empty());
    let out = rig.wait(1000);
    assert_eq!(
        out,
        [Effect::Keyboard(None), Effect::ModeChanged(Mode::Game)]
    );
    assert!(rig.up(Button::Back).is_empty());
    assert!(rig.up(Button::Start).is_empty());
}

#[test]
fn a_tapped_combo_button_still_works_on_the_keyboard() {
    let mut rig = Rig::new();
    rig.down(Button::X);
    rig.up(Button::X);
    rig.down(Button::Start);
    assert_eq!(rig.up(Button::Start), [key(K::KEY_ENTER, true)]);
    assert_eq!(rig.wait(60), [key(K::KEY_ENTER, false)]);
}

#[test]
fn hold_actions_work_on_a_modifier_button() {
    let mut config = Config::default();
    config
        .profiles
        .get_mut("desktop")
        .unwrap()
        .bindings
        .insert("lt+a".into(), "key:enter".into());
    let mut rig = Rig::new();
    rig.engine = Engine::new(config);
    rig.down(Button::Lt);
    rig.axis(Axis::LeftX, 1.0);
    let moved: i32 = rig
        .wait(1000)
        .iter()
        .map(|e| match e {
            Effect::Move(x, _) => *x,
            _ => 0,
        })
        .sum();
    assert!((328..=330).contains(&moved), "{moved}");
}

#[test]
fn opening_the_keyboard_releases_stick_arrows() {
    let mut config = Config::default();
    config.profiles.get_mut("desktop").unwrap().left_stick = Some(StickRole::Arrows);
    let mut rig = Rig::new();
    rig.engine = Engine::new(config);
    assert_eq!(rig.axis(Axis::LeftX, 1.0), [key(K::KEY_RIGHT, true)]);
    assert!(rig.down(Button::X).contains(&key(K::KEY_RIGHT, false)));
}

#[test]
fn a_launcher_game_is_detected_by_its_environment() {
    let mut rig = Rig::new();
    rig.engine.set_window("some-native-game", false, true);
    assert_eq!(rig.engine.mode(), Mode::Game);
}

#[test]
fn a_button_held_while_the_keyboard_opens_is_not_typed() {
    let mut rig = Rig::new();
    rig.down(Button::Start);
    rig.down(Button::X);
    assert!(rig.engine.keyboard_open());
    assert!(rig.up(Button::Start).is_empty());
}
