//! Finds game controllers and translates their evdev events.

use crate::{
    button::Button,
    engine::{Axis, PadEvent},
};
use anyhow::{Context, Result};
use evdev::{AbsoluteAxisCode as Abs, Device, EventSummary, KeyCode as K};
use std::{
    collections::{BTreeMap, BTreeSet},
    os::fd::{AsRawFd, RawFd},
    path::{Path, PathBuf},
};

/// How a particular controller reports its controls.
#[derive(Debug, Clone)]
pub struct Mapping {
    /// The Xbox drivers report X as `BTN_NORTH` and Y as `BTN_WEST`, the
    /// opposite of the positional meaning other drivers follow.
    pub xbox_layout: bool,
    right: (Abs, Abs),
    triggers: Option<(Abs, Abs)>,
    /// Minimum and maximum per axis.
    ranges: BTreeMap<u16, (i32, i32)>,
}

impl Mapping {
    pub fn new(xbox_layout: bool, ranges: BTreeMap<u16, (i32, i32)>) -> Mapping {
        let has = |a: Abs| ranges.contains_key(&a.0);
        let (right, triggers) = if has(Abs::ABS_RX) && has(Abs::ABS_RY) {
            (
                (Abs::ABS_RX, Abs::ABS_RY),
                (has(Abs::ABS_Z) && has(Abs::ABS_RZ)).then_some((Abs::ABS_Z, Abs::ABS_RZ)),
            )
        } else {
            (
                (Abs::ABS_Z, Abs::ABS_RZ),
                (has(Abs::ABS_BRAKE) && has(Abs::ABS_GAS))
                    .then_some((Abs::ABS_BRAKE, Abs::ABS_GAS)),
            )
        };
        Mapping {
            xbox_layout,
            right,
            triggers,
            ranges,
        }
    }

    /// Position within the axis range, 0 to 1.
    fn fraction(&self, axis: Abs, value: i32) -> f32 {
        match self.ranges.get(&axis.0) {
            Some((min, max)) if max > min => (value - min) as f32 / (max - min) as f32,
            _ => 0.0,
        }
    }
}

/// Current state of one controller, used to report changes only.
#[derive(Debug, Default)]
pub struct State {
    buttons: BTreeSet<Button>,
    axes: [f32; 4],
    unmapped: BTreeSet<u16>,
}

impl State {
    /// Seed the grab guard without replaying held controls as new actions.
    fn snapshot(
        mapping: &Mapping,
        keys: impl Iterator<Item = K>,
        axes: impl Iterator<Item = (Abs, i32)>,
    ) -> Self {
        let mut state = Self::default();
        let mut ignored = Vec::new();
        for key in keys {
            translate(
                mapping,
                &mut state,
                (*evdev::KeyEvent::new(key, 1)).destructure(),
                &mut ignored,
            );
        }
        for (axis, value) in axes {
            translate(
                mapping,
                &mut state,
                (*evdev::AbsoluteAxisEvent::new(axis, value)).destructure(),
                &mut ignored,
            );
        }
        state
    }

    /// True when nothing is pressed or deflected.
    pub fn neutral(&self) -> bool {
        self.unmapped.is_empty()
            && self.buttons.is_empty()
            && self.axes.iter().all(|a| a.abs() < 0.3)
    }

    fn set(&mut self, button: Button, down: bool, out: &mut Vec<PadEvent>) {
        let changed = if down {
            self.buttons.insert(button)
        } else {
            self.buttons.remove(&button)
        };
        if changed {
            out.push(PadEvent::Button(button, down));
        }
    }
}

pub fn translate(
    mapping: &Mapping,
    state: &mut State,
    event: EventSummary,
    out: &mut Vec<PadEvent>,
) {
    match event {
        EventSummary::Key(_, code, value) => {
            if value > 1 {
                return;
            }
            let (north, west) = if mapping.xbox_layout {
                (Button::X, Button::Y)
            } else {
                (Button::Y, Button::X)
            };
            let button = match code {
                K::BTN_SOUTH => Button::A,
                K::BTN_EAST => Button::B,
                K::BTN_NORTH => north,
                K::BTN_WEST => west,
                K::BTN_TL => Button::Lb,
                K::BTN_TR => Button::Rb,
                K::BTN_TL2 if mapping.triggers.is_none() => Button::Lt,
                K::BTN_TR2 if mapping.triggers.is_none() => Button::Rt,
                K::BTN_SELECT => Button::Back,
                K::BTN_START => Button::Start,
                K::BTN_MODE => Button::Guide,
                K::BTN_THUMBL => Button::Ls,
                K::BTN_THUMBR => Button::Rs,
                K::BTN_DPAD_UP => Button::Up,
                K::BTN_DPAD_DOWN => Button::Down,
                K::BTN_DPAD_LEFT => Button::Left,
                K::BTN_DPAD_RIGHT => Button::Right,
                _ => {
                    if value == 1 {
                        state.unmapped.insert(code.0);
                    } else {
                        state.unmapped.remove(&code.0);
                    }
                    return;
                }
            };
            state.set(button, value == 1, out);
        }
        EventSummary::AbsoluteAxis(_, axis, value) => {
            let stick = [
                (Abs::ABS_X, Axis::LeftX),
                (Abs::ABS_Y, Axis::LeftY),
                (mapping.right.0, Axis::RightX),
                (mapping.right.1, Axis::RightY),
            ]
            .iter()
            .position(|(code, _)| *code == axis);
            if let Some(index) = stick {
                let axis_name = [Axis::LeftX, Axis::LeftY, Axis::RightX, Axis::RightY][index];
                let position = mapping.fraction(axis, value) * 2.0 - 1.0;
                // Integer ranges have no exact centre.
                let position = if position.abs() < 0.01 { 0.0 } else { position };
                if position != state.axes[index] {
                    state.axes[index] = position;
                    out.push(PadEvent::Axis(axis_name, position));
                }
                return;
            }
            if let Some((left, right)) = mapping.triggers {
                for (code, button) in [(left, Button::Lt), (right, Button::Rt)] {
                    if axis == code {
                        let pull = mapping.fraction(axis, value);
                        let pressed = state.buttons.contains(&button);
                        state.set(button, pull > if pressed { 0.25 } else { 0.4 }, out);
                    }
                }
            }
            let (negative, positive) = match axis {
                Abs::ABS_HAT0X => (Button::Left, Button::Right),
                Abs::ABS_HAT0Y => (Button::Up, Button::Down),
                _ => return,
            };
            // Release before pressing the opposite direction.
            if value >= 0 {
                state.set(negative, false, out);
            }
            if value <= 0 {
                state.set(positive, false, out);
            }
            if value < 0 {
                state.set(negative, true, out);
            }
            if value > 0 {
                state.set(positive, true, out);
            }
        }
        _ => {}
    }
}

/// A controller that is currently open.
pub struct Pad {
    device: Device,
    pub path: PathBuf,
    pub name: String,
    mapping: Mapping,
    pub state: State,
    grabbed: bool,
}

fn driver_name(event_node: &str) -> String {
    std::fs::read_link(format!(
        "/sys/class/input/{event_node}/device/device/driver"
    ))
    .ok()
    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
    .unwrap_or_default()
}

/// Reads bit `bit` from a sysfs capability list of 64 bit words.
fn capability_bit(text: &str, bit: usize) -> bool {
    text.split_whitespace()
        .rev()
        .nth(bit / usize::BITS as usize)
        .and_then(|word| u64::from_str_radix(word, 16).ok())
        .is_some_and(|word| word & (1 << (bit % usize::BITS as usize)) != 0)
}

/// Event nodes with a south face button and a left stick. Read from sysfs so
/// that keyboards and mice are never opened.
pub fn find_controllers() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !name.starts_with("event") {
                return None;
            }
            let read = |file: &str| {
                std::fs::read_to_string(entry.path().join("device").join(file)).unwrap_or_default()
            };
            let gamepad = capability_bit(&read("capabilities/key"), usize::from(K::BTN_SOUTH.0))
                && capability_bit(&read("capabilities/abs"), usize::from(Abs::ABS_X.0));
            // Steam's emulated pad mirrors a controller that is read directly.
            let steam_virtual =
                read("id/vendor").trim() == "28de" && read("id/product").trim() == "11ff";
            (gamepad && !steam_virtual).then(|| Path::new("/dev/input").join(name))
        })
        .collect();
    found.sort();
    found
}

impl Pad {
    pub fn open(path: &Path, swap_xy: bool) -> Result<Pad> {
        let device = Device::open(path).with_context(|| format!("opening {}", path.display()))?;
        device.set_nonblocking(true)?;
        let name = device.name().unwrap_or("unknown controller").to_string();
        let node = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let driver = driver_name(&node);
        let lower = name.to_lowercase();
        let xbox = driver.starts_with("xpad")
            || driver.starts_with("xone")
            || device.input_id().vendor() == 0x045e
            || lower.contains("x-box")
            || lower.contains("xbox");
        let axes: Vec<_> = device.get_absinfo()?.collect();
        let ranges = axes
            .iter()
            .map(|(code, info)| (code.0, (info.minimum(), info.maximum())))
            .collect();
        let mapping = Mapping::new(xbox != swap_xy, ranges);
        let state = State::snapshot(
            &mapping,
            device.get_key_state()?.iter(),
            axes.iter().map(|(code, info)| (*code, info.value())),
        );
        Ok(Pad {
            device,
            path: path.to_path_buf(),
            name,
            mapping,
            state,
            grabbed: false,
        })
    }

    pub fn fd(&self) -> RawFd {
        self.device.as_raw_fd()
    }

    pub fn description(&self) -> String {
        let layout = if self.mapping.xbox_layout {
            "xbox"
        } else {
            "positional"
        };
        format!("{} ({}, {layout} layout)", self.name, self.path.display())
    }

    /// Reads pending events. An error means the device is gone.
    pub fn read(&mut self, out: &mut Vec<PadEvent>) -> std::io::Result<()> {
        match self.device.fetch_events() {
            Ok(events) => {
                for event in events {
                    translate(&self.mapping, &mut self.state, event.destructure(), out);
                }
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Grabbing waits until the controller is idle so that no other program is
    /// left with a button that never gets released.
    pub fn set_grab(&mut self, grab: bool) -> bool {
        if grab == self.grabbed || (grab && !self.state.neutral()) {
            return false;
        }
        let result = if grab {
            self.device.grab()
        } else {
            self.device.ungrab()
        };
        match result {
            Ok(()) => {
                self.grabbed = grab;
                true
            }
            Err(e) => {
                eprintln!("padpilot: grab on {}: {e}", self.name);
                false
            }
        }
    }

    pub fn grab_status(&self, wanted: bool) -> &'static str {
        match (self.grabbed, wanted) {
            (true, true) => "grabbed",
            (true, false) => "release pending",
            (false, true) if !self.state.neutral() => "waiting for neutral",
            (false, true) => "grab pending",
            (false, false) => "released",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::{AbsoluteAxisEvent, InputEvent, KeyEvent};

    fn xpad() -> Mapping {
        let mut ranges = BTreeMap::new();
        for axis in [Abs::ABS_X, Abs::ABS_Y, Abs::ABS_RX, Abs::ABS_RY] {
            ranges.insert(axis.0, (-32768, 32767));
        }
        for axis in [Abs::ABS_Z, Abs::ABS_RZ] {
            ranges.insert(axis.0, (0, 1023));
        }
        Mapping::new(true, ranges)
    }

    fn run(mapping: &Mapping, state: &mut State, events: &[InputEvent]) -> Vec<PadEvent> {
        let mut out = Vec::new();
        for e in events {
            translate(mapping, state, e.destructure(), &mut out);
        }
        out
    }

    fn abs(axis: Abs, value: i32) -> InputEvent {
        *AbsoluteAxisEvent::new(axis, value)
    }

    #[test]
    fn held_controls_block_grab_until_released() {
        let m = xpad();
        let mut s = State::snapshot(
            &m,
            [K::BTN_SOUTH].into_iter(),
            [(Abs::ABS_X, 32767), (Abs::ABS_Z, 900), (Abs::ABS_HAT0Y, -1)].into_iter(),
        );
        assert!(run(&m, &mut s, &[*KeyEvent::new(K::BTN_SOUTH, 1)]).is_empty());
        for event in [
            abs(Abs::ABS_X, 0),
            abs(Abs::ABS_Z, 0),
            abs(Abs::ABS_HAT0Y, 0),
            *KeyEvent::new(K::BTN_SOUTH, 0),
        ] {
            assert!(!s.neutral());
            run(&m, &mut s, &[event]);
        }
        assert!(s.neutral());
    }

    #[test]
    fn xbox_x_button_is_the_left_one() {
        let out = run(
            &xpad(),
            &mut State::default(),
            &[*KeyEvent::new(K::BTN_NORTH, 1)],
        );
        assert_eq!(out, [PadEvent::Button(Button::X, true)]);
    }

    #[test]
    fn triggers_have_hysteresis() {
        let (m, mut s) = (xpad(), State::default());
        assert!(run(&m, &mut s, &[abs(Abs::ABS_Z, 300)]).is_empty());
        assert_eq!(
            run(&m, &mut s, &[abs(Abs::ABS_Z, 900)]),
            [PadEvent::Button(Button::Lt, true)]
        );
        assert!(run(&m, &mut s, &[abs(Abs::ABS_Z, 300)]).is_empty());
        assert_eq!(
            run(&m, &mut s, &[abs(Abs::ABS_Z, 0)]),
            [PadEvent::Button(Button::Lt, false)]
        );
    }

    #[test]
    fn hat_switches_directly_between_directions() {
        let (m, mut s) = (xpad(), State::default());
        run(&m, &mut s, &[abs(Abs::ABS_HAT0X, -1)]);
        assert_eq!(
            run(&m, &mut s, &[abs(Abs::ABS_HAT0X, 1)]),
            [
                PadEvent::Button(Button::Left, false),
                PadEvent::Button(Button::Right, true)
            ]
        );
        assert!(!s.neutral());
        run(&m, &mut s, &[abs(Abs::ABS_HAT0X, 0)]);
        assert!(s.neutral());
    }

    #[test]
    fn stick_centre_is_zero() {
        let (m, mut s) = (xpad(), State::default());
        assert!(run(&m, &mut s, &[abs(Abs::ABS_X, 0)]).is_empty());
        assert_eq!(
            run(&m, &mut s, &[abs(Abs::ABS_X, 32767)]),
            [PadEvent::Axis(Axis::LeftX, 1.0)]
        );
    }

    #[test]
    fn sysfs_capability_words() {
        // Bit 0x130 is bit 48 of the fifth word from the right.
        assert!(capability_bit("1000000000000 0 0 0 0", 0x130));
        assert!(!capability_bit("0 0 0 0 0", 0x130));
        assert!(!capability_bit("3", 0x130));
    }

    /// Feeds a uinput gamepad through the real device path. The pad is grabbed
    /// before the first event, so no other program receives any of it. Needs
    /// access to `/dev/uinput`: `cargo test -- --ignored`.
    #[test]
    #[ignore = "creates a kernel input device"]
    fn reads_a_virtual_gamepad() {
        use evdev::{
            uinput::VirtualDevice, AbsInfo, AttributeSet, BusType, InputId, UinputAbsSetup,
        };
        use std::{thread::sleep, time::Duration};

        let mut keys = AttributeSet::<K>::new();
        for key in [
            K::BTN_SOUTH,
            K::BTN_EAST,
            K::BTN_NORTH,
            K::BTN_WEST,
            K::BTN_MODE,
        ] {
            keys.insert(key);
        }
        let mut builder = VirtualDevice::builder()
            .unwrap()
            .name("PadPilot Test Gamepad")
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0x1209, 0x5052, 1))
            .with_keys(&keys)
            .unwrap();
        for axis in [Abs::ABS_X, Abs::ABS_Y, Abs::ABS_RX, Abs::ABS_RY] {
            let info = AbsInfo::new(0, -32768, 32767, 0, 0, 0);
            builder = builder
                .with_absolute_axis(&UinputAbsSetup::new(axis, info))
                .unwrap();
        }
        for axis in [Abs::ABS_Z, Abs::ABS_RZ] {
            let info = AbsInfo::new(0, 0, 255, 0, 0, 0);
            builder = builder
                .with_absolute_axis(&UinputAbsSetup::new(axis, info))
                .unwrap();
        }
        let mut device = builder.build().unwrap();
        let node = device
            .enumerate_dev_nodes_blocking()
            .unwrap()
            .flatten()
            .find(|p| p.to_string_lossy().contains("/event"))
            .expect("event node");

        // udev grants access shortly after the node appears.
        let mut pad = (0..40)
            .find_map(|_| {
                sleep(Duration::from_millis(50));
                Pad::open(&node, false).ok()
            })
            .expect("opening the test gamepad");
        pad.set_grab(true);
        assert!(pad.grabbed, "refusing to emit without a grab");
        assert!(find_controllers().contains(&node));

        device
            .emit(&[*KeyEvent::new(K::BTN_SOUTH, 1), abs(Abs::ABS_X, 32767)])
            .unwrap();
        device
            .emit(&[*KeyEvent::new(K::BTN_SOUTH, 0), abs(Abs::ABS_Z, 255)])
            .unwrap();
        sleep(Duration::from_millis(100));
        let mut out = Vec::new();
        pad.read(&mut out).unwrap();
        assert_eq!(
            out,
            [
                PadEvent::Button(Button::A, true),
                PadEvent::Axis(Axis::LeftX, 1.0),
                PadEvent::Button(Button::A, false),
                PadEvent::Button(Button::Lt, true),
            ]
        );

        drop(device);
        sleep(Duration::from_millis(100));
        assert!(pad.read(&mut Vec::new()).is_err(), "removal is reported");
    }
}
