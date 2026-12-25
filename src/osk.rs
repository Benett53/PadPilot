//! On-screen keyboard model: key grid, highlight and sticky modifiers.
//! Drawing happens in `overlay`, key codes leave through the engine.

use evdev::KeyCode as K;

#[derive(Debug, Clone, Copy)]
pub struct KeyDef {
    pub code: u16,
    /// Width in key units.
    pub width: f32,
}

const fn key(code: K) -> KeyDef {
    KeyDef {
        code: code.0,
        width: 1.0,
    }
}

const fn wide(code: K, width: f32) -> KeyDef {
    KeyDef {
        code: code.0,
        width,
    }
}

/// Every row is 15 units wide.
pub const ROWS: [&[KeyDef]; 6] = [
    &[
        wide(K::KEY_ESC, 1.5),
        key(K::KEY_F1),
        key(K::KEY_F2),
        key(K::KEY_F3),
        key(K::KEY_F4),
        key(K::KEY_F5),
        key(K::KEY_F6),
        key(K::KEY_F7),
        key(K::KEY_F8),
        key(K::KEY_F9),
        key(K::KEY_F10),
        key(K::KEY_F11),
        key(K::KEY_F12),
        wide(K::KEY_DELETE, 1.5),
    ],
    &[
        key(K::KEY_GRAVE),
        key(K::KEY_1),
        key(K::KEY_2),
        key(K::KEY_3),
        key(K::KEY_4),
        key(K::KEY_5),
        key(K::KEY_6),
        key(K::KEY_7),
        key(K::KEY_8),
        key(K::KEY_9),
        key(K::KEY_0),
        key(K::KEY_MINUS),
        key(K::KEY_EQUAL),
        wide(K::KEY_BACKSPACE, 2.0),
    ],
    &[
        wide(K::KEY_TAB, 1.5),
        key(K::KEY_Q),
        key(K::KEY_W),
        key(K::KEY_E),
        key(K::KEY_R),
        key(K::KEY_T),
        key(K::KEY_Y),
        key(K::KEY_U),
        key(K::KEY_I),
        key(K::KEY_O),
        key(K::KEY_P),
        key(K::KEY_LEFTBRACE),
        key(K::KEY_RIGHTBRACE),
        wide(K::KEY_BACKSLASH, 1.5),
    ],
    &[
        wide(K::KEY_CAPSLOCK, 1.75),
        key(K::KEY_A),
        key(K::KEY_S),
        key(K::KEY_D),
        key(K::KEY_F),
        key(K::KEY_G),
        key(K::KEY_H),
        key(K::KEY_J),
        key(K::KEY_K),
        key(K::KEY_L),
        key(K::KEY_SEMICOLON),
        key(K::KEY_APOSTROPHE),
        wide(K::KEY_ENTER, 2.25),
    ],
    &[
        wide(K::KEY_LEFTSHIFT, 1.25),
        key(K::KEY_102ND),
        key(K::KEY_Z),
        key(K::KEY_X),
        key(K::KEY_C),
        key(K::KEY_V),
        key(K::KEY_B),
        key(K::KEY_N),
        key(K::KEY_M),
        key(K::KEY_COMMA),
        key(K::KEY_DOT),
        key(K::KEY_SLASH),
        key(K::KEY_UP),
        wide(K::KEY_PAGEUP, 0.875),
        wide(K::KEY_PAGEDOWN, 0.875),
    ],
    &[
        wide(K::KEY_LEFTCTRL, 1.5),
        wide(K::KEY_LEFTMETA, 1.25),
        wide(K::KEY_LEFTALT, 1.25),
        wide(K::KEY_SPACE, 5.0),
        wide(K::KEY_RIGHTALT, 1.25),
        wide(K::KEY_HOME, 1.0),
        key(K::KEY_LEFT),
        key(K::KEY_DOWN),
        key(K::KEY_RIGHT),
        wide(K::KEY_END, 0.75),
    ],
];

pub const UNITS_WIDE: f32 = 15.0;

/// Modifier keys in the order they are pressed.
pub const MODIFIERS: [u16; 4] = [
    K::KEY_LEFTCTRL.0,
    K::KEY_LEFTMETA.0,
    K::KEY_LEFTALT.0,
    K::KEY_RIGHTALT.0,
];
pub const SHIFT: u16 = K::KEY_LEFTSHIFT.0;
pub const ALTGR: u16 = K::KEY_RIGHTALT.0;

pub fn is_modifier(code: u16) -> bool {
    code == SHIFT || MODIFIERS.contains(&code)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sticky {
    #[default]
    Off,
    /// Applies to the next key only.
    Once,
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Osk {
    pub row: usize,
    pub col: usize,
    /// Horizontal position kept while moving between rows.
    column_x: f32,
    sticky: std::collections::BTreeMap<u16, Sticky>,
    pub at_top: bool,
}

/// Horizontal centre of a key in units.
fn centre(row: usize, col: usize) -> f32 {
    let before: f32 = ROWS[row][..col].iter().map(|k| k.width).sum();
    before + ROWS[row][col].width / 2.0
}

impl Default for Osk {
    fn default() -> Self {
        // Start in the middle of the home row.
        let (row, col) = (3, 6);
        Osk {
            row,
            col,
            column_x: centre(row, col),
            sticky: Default::default(),
            at_top: false,
        }
    }
}

impl Osk {
    pub fn selected(&self) -> KeyDef {
        ROWS[self.row][self.col]
    }

    pub fn navigate(&mut self, direction: Direction) {
        let len = ROWS[self.row].len();
        match direction {
            Direction::Left | Direction::Right => {
                let step = if direction == Direction::Left {
                    len - 1
                } else {
                    1
                };
                self.col = (self.col + step) % len;
                self.column_x = centre(self.row, self.col);
            }
            Direction::Up | Direction::Down => {
                let step = if direction == Direction::Up {
                    ROWS.len() - 1
                } else {
                    1
                };
                self.row = (self.row + step) % ROWS.len();
                let x = self.column_x;
                self.col = (0..ROWS[self.row].len())
                    .min_by(|&a, &b| {
                        let da = (centre(self.row, a) - x).abs();
                        let db = (centre(self.row, b) - x).abs();
                        da.total_cmp(&db)
                    })
                    .unwrap_or(0);
            }
        }
    }

    pub fn sticky(&self, code: u16) -> Sticky {
        self.sticky.get(&code).copied().unwrap_or_default()
    }

    /// Off, once, locked, off.
    pub fn cycle(&mut self, code: u16) {
        let next = match self.sticky(code) {
            Sticky::Off => Sticky::Once,
            Sticky::Once => Sticky::Locked,
            Sticky::Locked => Sticky::Off,
        };
        self.sticky.insert(code, next);
    }

    /// Modifiers to hold around the next key press.
    pub fn active_modifiers(&self) -> Vec<u16> {
        MODIFIERS
            .into_iter()
            .chain([SHIFT])
            .filter(|c| self.sticky(*c) != Sticky::Off)
            .collect()
    }

    /// Releases the modifiers that were set for one key only.
    pub fn consume(&mut self) {
        for state in self.sticky.values_mut() {
            if *state == Sticky::Once {
                *state = Sticky::Off;
            }
        }
    }

    /// Level of the key labels: 1 shift, 2 AltGr, 3 both.
    pub fn level(&self) -> usize {
        usize::from(self.sticky(SHIFT) != Sticky::Off)
            + 2 * usize::from(self.sticky(ALTGR) != Sticky::Off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_have_equal_width() {
        for row in ROWS {
            let width: f32 = row.iter().map(|k| k.width).sum();
            assert_eq!(width, UNITS_WIDE);
        }
    }

    #[test]
    fn navigation_wraps_and_keeps_the_column() {
        let mut osk = Osk::default();
        let start = (osk.row, osk.col);
        for _ in 0..ROWS.len() {
            osk.navigate(Direction::Down);
        }
        assert_eq!((osk.row, osk.col), start);
        osk.col = 0;
        osk.navigate(Direction::Left);
        assert_eq!(osk.col, ROWS[osk.row].len() - 1);
    }

    #[test]
    fn modifiers_cycle_and_release() {
        let mut osk = Osk::default();
        osk.cycle(SHIFT);
        assert_eq!((osk.level(), osk.active_modifiers()), (1, vec![SHIFT]));
        osk.consume();
        assert!(osk.active_modifiers().is_empty());
        osk.cycle(SHIFT);
        osk.cycle(SHIFT);
        osk.consume();
        assert_eq!(osk.sticky(SHIFT), Sticky::Locked);
    }
}
