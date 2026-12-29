//! The session bus interface the daemon offers, and the client side of it.

use crate::engine::Mode;
use anyhow::{Context, Result};
use std::{
    io::Write,
    os::unix::net::UnixStream,
    sync::{mpsc, Arc, Mutex},
};
use zbus::blocking::{connection, Connection};

pub const NAME: &str = "org.padpilot.PadPilot";
const PATH: &str = "/org/padpilot/PadPilot";

#[derive(Debug, Clone)]
pub enum Command {
    ActiveWindow {
        class: String,
        fullscreen: bool,
        pid: i32,
        id: String,
    },
    GameMode(bool),
    Toggle,
    /// `None` is automatic detection.
    Mode(Option<Mode>),
    Keyboard,
    Profile(Option<String>),
    Reload,
    Quit,
}

/// Queues commands for the main loop and wakes it.
#[derive(Clone)]
pub struct Commands {
    sender: mpsc::Sender<Command>,
    wake: Arc<UnixStream>,
}

impl Commands {
    pub fn channel() -> Result<(Commands, mpsc::Receiver<Command>, UnixStream)> {
        let (sender, receiver) = mpsc::channel();
        let (read, write) = UnixStream::pair()?;
        read.set_nonblocking(true)?;
        write.set_nonblocking(true)?;
        let commands = Commands {
            sender,
            wake: Arc::new(write),
        };
        Ok((commands, receiver, read))
    }

    pub fn send(&self, command: Command) {
        if self.sender.send(command).is_ok() {
            // A full buffer means a wake-up is already pending.
            let _ = (&*self.wake).write(&[0]);
        }
    }
}

struct Service {
    commands: Commands,
    status: Arc<Mutex<String>>,
}

fn parse_mode(text: &str) -> zbus::fdo::Result<Option<Mode>> {
    match text {
        "auto" => Ok(None),
        "desktop" => Ok(Some(Mode::Desktop)),
        "game" => Ok(Some(Mode::Game)),
        _ => Err(zbus::fdo::Error::InvalidArgs(
            "expected auto, desktop or game".into(),
        )),
    }
}

#[zbus::interface(name = "org.padpilot.PadPilot")]
impl Service {
    fn active_window(&self, class: String, fullscreen: bool, pid: i32, id: String) {
        self.commands.send(Command::ActiveWindow {
            class,
            fullscreen,
            pid,
            id,
        });
    }

    fn toggle(&self) {
        self.commands.send(Command::Toggle);
    }

    fn set_mode(&self, mode: &str) -> zbus::fdo::Result<()> {
        self.commands.send(Command::Mode(parse_mode(mode)?));
        Ok(())
    }

    fn keyboard(&self) {
        self.commands.send(Command::Keyboard);
    }

    fn set_profile(&self, name: String) {
        let name = (!name.is_empty()).then_some(name);
        self.commands.send(Command::Profile(name));
    }

    fn reload(&self) {
        self.commands.send(Command::Reload);
    }

    fn quit(&self) {
        self.commands.send(Command::Quit);
    }

    fn status(&self) -> String {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

/// Claims the bus name. Fails if a daemon is already running.
pub fn serve(commands: Commands, status: Arc<Mutex<String>>) -> Result<Connection> {
    connection::Builder::session()?
        .serve_at(PATH, Service { commands, status })?
        .name(NAME)?
        // The defaults would let a second daemon take the name over.
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .build()
        .context("cannot register on the session bus (is PadPilot already running?)")
}

/// Calls a method on the running daemon and returns its text reply, if any.
pub fn call(method: &str, argument: Option<&str>) -> Result<Option<String>> {
    let connection = Connection::session().context("no session bus")?;
    let reply = match argument {
        Some(a) => connection.call_method(Some(NAME), PATH, Some(NAME), method, &(a,)),
        None => connection.call_method(Some(NAME), PATH, Some(NAME), method, &()),
    }
    .context("PadPilot is not running")?;
    Ok(reply.body().deserialize::<String>().ok())
}
