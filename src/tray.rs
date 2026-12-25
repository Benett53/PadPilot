//! Status notifier item with the mode and profile switches.

use crate::{
    bus::{Command, Commands},
    config::DEFAULT_PROFILE,
    engine::Mode,
};
use ksni::{
    menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu},
    MenuItem,
};

pub struct Tray {
    pub commands: Commands,
    pub mode: Mode,
    pub fixed: Option<Mode>,
    pub profiles: Vec<String>,
    /// Profile chosen by hand; `None` means selected by window.
    pub manual_profile: Option<String>,
    pub controllers: usize,
}

impl Tray {
    fn summary(&self) -> String {
        let controllers = match self.controllers {
            0 => "no controller".to_string(),
            1 => "1 controller".to_string(),
            n => format!("{n} controllers"),
        };
        format!("{} mode, {controllers}", self.mode.name())
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "padpilot".into()
    }

    fn title(&self) -> String {
        "PadPilot".into()
    }

    fn icon_name(&self) -> String {
        match self.mode {
            Mode::Desktop => "input-gaming-symbolic".into(),
            Mode::Game => "media-playback-pause-symbolic".into(),
        }
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "PadPilot".into(),
            description: self.summary(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.commands.send(Command::Toggle);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        const MODES: [Option<Mode>; 3] = [None, Some(Mode::Desktop), Some(Mode::Game)];
        let modes = RadioGroup {
            selected: MODES.iter().position(|m| *m == self.fixed).unwrap_or(0),
            select: Box::new(|tray: &mut Self, index| {
                if let Some(mode) = MODES.get(index) {
                    tray.commands.send(Command::Mode(*mode));
                }
            }),
            options: ["Automatic", "Desktop", "Game (controller untouched)"]
                .iter()
                .map(|label| RadioItem {
                    label: label.to_string(),
                    ..Default::default()
                })
                .collect(),
        };
        let profiles = self
            .profiles
            .iter()
            .filter(|p| *p != DEFAULT_PROFILE)
            .map(|name| {
                let name = name.clone();
                let checked = self.manual_profile.as_deref() == Some(&name);
                CheckmarkItem {
                    label: name.clone(),
                    checked,
                    activate: Box::new(move |tray: &mut Self| {
                        let next = (!checked).then(|| name.clone());
                        tray.commands.send(Command::Profile(next));
                    }),
                    ..Default::default()
                }
                .into()
            })
            .collect();
        vec![
            StandardItem {
                label: self.summary(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            modes.into(),
            MenuItem::Separator,
            SubMenu {
                label: "Keep profile".into(),
                submenu: profiles,
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "On-screen keyboard".into(),
                icon_name: "input-keyboard-virtual".into(),
                activate: Box::new(|tray: &mut Self| tray.commands.send(Command::Keyboard)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Settings…".into(),
                icon_name: "configure".into(),
                activate: Box::new(|_| crate::daemon::spawn_settings()),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|tray: &mut Self| tray.commands.send(Command::Quit)),
                ..Default::default()
            }
            .into(),
        ]
    }
}
