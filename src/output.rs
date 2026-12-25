//! The virtual mouse and keyboard.

use crate::{engine::Effect, keys};
use anyhow::{Context, Result};
use evdev::{
    uinput::VirtualDevice, AttributeSet, BusType, InputEvent, InputId, KeyCode, KeyEvent,
    RelativeAxisCode as Rel, RelativeAxisEvent,
};
use std::path::PathBuf;

pub const VENDOR: u16 = 0x1209;
pub const PRODUCT_POINTER: u16 = 0x5050;
pub const POINTER_NAME: &str = "PadPilot Pointer";
const PRODUCT_KEYBOARD: u16 = 0x5051;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Pointer,
    Keyboard,
}

/// Translates effects into input events, keeping the remainder of high
/// resolution scrolling.
#[derive(Default)]
pub struct Encoder {
    wheel: (i32, i32),
}

impl Encoder {
    pub fn encode(&mut self, effect: &Effect) -> Option<(Target, Vec<InputEvent>)> {
        let rel = |axis: Rel, value: i32| *RelativeAxisEvent::new(axis, value);
        match *effect {
            Effect::Key(code, down) => {
                let target = if keys::is_pointer_button(code) {
                    Target::Pointer
                } else {
                    Target::Keyboard
                };
                Some((target, vec![*KeyEvent::new(KeyCode(code), i32::from(down))]))
            }
            Effect::Move(x, y) => {
                let mut events = Vec::new();
                if x != 0 {
                    events.push(rel(Rel::REL_X, x));
                }
                if y != 0 {
                    events.push(rel(Rel::REL_Y, y));
                }
                Some((Target::Pointer, events))
            }
            Effect::Scroll(x, y) => {
                let mut events = Vec::new();
                for (value, rest, fine, notch) in [
                    (
                        x,
                        &mut self.wheel.0,
                        Rel::REL_HWHEEL_HI_RES,
                        Rel::REL_HWHEEL,
                    ),
                    (y, &mut self.wheel.1, Rel::REL_WHEEL_HI_RES, Rel::REL_WHEEL),
                ] {
                    if value == 0 {
                        continue;
                    }
                    events.push(rel(fine, value));
                    *rest += value;
                    let whole = *rest / 120;
                    if whole != 0 {
                        events.push(rel(notch, whole));
                        *rest -= whole * 120;
                    }
                }
                Some((Target::Pointer, events))
            }
            _ => None,
        }
    }
}

pub struct Output {
    pointer: VirtualDevice,
    keyboard: VirtualDevice,
    encoder: Encoder,
}

fn id(product: u16) -> InputId {
    InputId::new(BusType::BUS_VIRTUAL, VENDOR, product, 1)
}

impl Output {
    pub fn new() -> Result<Output> {
        let context = "cannot create a virtual device through /dev/uinput \
                       (run `padpilot install` to set up access)";
        let mut buttons = AttributeSet::<KeyCode>::new();
        for code in keys::BTN_LEFT..=keys::BTN_EXTRA {
            buttons.insert(KeyCode(code));
        }
        let mut axes = AttributeSet::<Rel>::new();
        for axis in [
            Rel::REL_X,
            Rel::REL_Y,
            Rel::REL_WHEEL,
            Rel::REL_HWHEEL,
            Rel::REL_WHEEL_HI_RES,
            Rel::REL_HWHEEL_HI_RES,
        ] {
            axes.insert(axis);
        }
        let pointer = VirtualDevice::builder()
            .context(context)?
            .name(POINTER_NAME)
            .input_id(id(PRODUCT_POINTER))
            .with_keys(&buttons)?
            .with_relative_axes(&axes)?
            .build()
            .context(context)?;

        let mut set = AttributeSet::<KeyCode>::new();
        for code in 1..=keys::KEYBOARD_MAX {
            set.insert(KeyCode(code));
        }
        let keyboard = VirtualDevice::builder()
            .context(context)?
            .name("PadPilot Keyboard")
            .input_id(id(PRODUCT_KEYBOARD))
            .with_keys(&set)?
            .build()
            .context(context)?;
        Ok(Output {
            pointer,
            keyboard,
            encoder: Encoder::default(),
        })
    }

    /// Sends input effects; other effects are ignored.
    pub fn send(&mut self, effect: &Effect) {
        let Some((target, events)) = self.encoder.encode(effect) else {
            return;
        };
        if events.is_empty() {
            return;
        }
        let device = match target {
            Target::Pointer => &mut self.pointer,
            Target::Keyboard => &mut self.keyboard,
        };
        if let Err(e) = device.emit(&events) {
            eprintln!("padpilot: sending input: {e}");
        }
    }

    /// The `eventN` node of the virtual mouse.
    pub fn pointer_node(&mut self) -> Option<PathBuf> {
        self.pointer
            .enumerate_dev_nodes_blocking()
            .ok()?
            .flatten()
            .find(|p| p.to_string_lossy().contains("/event"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(events: &[InputEvent]) -> Vec<(u16, i32)> {
        events.iter().map(|e| (e.code(), e.value())).collect()
    }

    #[test]
    fn buttons_go_to_the_pointer_and_keys_to_the_keyboard() {
        let mut enc = Encoder::default();
        let (target, _) = enc.encode(&Effect::Key(keys::BTN_LEFT, true)).unwrap();
        assert_eq!(target, Target::Pointer);
        let (target, events) = enc.encode(&Effect::Key(KeyCode::KEY_A.0, false)).unwrap();
        assert_eq!(target, Target::Keyboard);
        assert_eq!(codes(&events), [(KeyCode::KEY_A.0, 0)]);
    }

    #[test]
    fn wheel_notches_follow_the_high_resolution_units() {
        let mut enc = Encoder::default();
        let (_, first) = enc.encode(&Effect::Scroll(0, -70)).unwrap();
        assert_eq!(codes(&first), [(Rel::REL_WHEEL_HI_RES.0, -70)]);
        let (_, second) = enc.encode(&Effect::Scroll(0, -70)).unwrap();
        assert_eq!(
            codes(&second),
            [(Rel::REL_WHEEL_HI_RES.0, -70), (Rel::REL_WHEEL.0, -1)]
        );
    }
}
