//! Logical controller buttons, named by position (Xbox labels).

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Button {
    A,
    B,
    X,
    Y,
    Lb,
    Rb,
    Lt,
    Rt,
    Back,
    Start,
    Guide,
    Ls,
    Rs,
    Up,
    Down,
    Left,
    Right,
}

impl Button {
    pub const ALL: [Button; 17] = [
        Button::A,
        Button::B,
        Button::X,
        Button::Y,
        Button::Lb,
        Button::Rb,
        Button::Lt,
        Button::Rt,
        Button::Back,
        Button::Start,
        Button::Guide,
        Button::Ls,
        Button::Rs,
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Button::A => "a",
            Button::B => "b",
            Button::X => "x",
            Button::Y => "y",
            Button::Lb => "lb",
            Button::Rb => "rb",
            Button::Lt => "lt",
            Button::Rt => "rt",
            Button::Back => "back",
            Button::Start => "start",
            Button::Guide => "guide",
            Button::Ls => "ls",
            Button::Rs => "rs",
            Button::Up => "up",
            Button::Down => "down",
            Button::Left => "left",
            Button::Right => "right",
        }
    }

    pub fn parse(name: &str) -> Option<Button> {
        let name = name.trim().to_ascii_lowercase();
        Button::ALL.into_iter().find(|b| b.name() == name)
    }
}
