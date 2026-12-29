//! The background process: reads controllers, runs the engine, applies effects.

use crate::{
    bus::{self, Command, Commands},
    config::Config,
    engine::{Effect, Engine, Mode, PadEvent},
    kde,
    output::Output,
    overlay::Overlay,
    pad::{self, Pad},
    tray::Tray,
};
use anyhow::Result;
use ksni::blocking::TrayMethods;
use nix::{
    poll::{poll, PollFd, PollFlags, PollTimeout},
    sys::{
        signal::{SigSet, Signal},
        signalfd::{SfdFlags, SignalFd},
    },
};
use std::{
    collections::BTreeSet,
    io::Read,
    os::fd::{AsFd, BorrowedFd},
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use zbus::blocking::Connection;

/// How often controllers and the configuration file are checked.
const HOUSEKEEPING: Duration = Duration::from_secs(1);

/// Slow D-Bus and process calls, kept away from the input loop.
enum Job {
    Shortcut { component: String, name: String },
    Osd { icon: &'static str, text: String },
    Run(String),
}

/// Steam marks the processes of a game, including native ones and games added
/// by hand, in their environment.
fn launched_as_game(pid: i32) -> bool {
    pid > 0
        && std::fs::read(format!("/proc/{pid}/environ"))
            .is_ok_and(|environment| has_game_marker(&environment))
}

fn has_game_marker(environment: &[u8]) -> bool {
    environment.split(|b| *b == 0).any(|entry| {
        entry
            .strip_prefix(b"SteamGameId=")
            .is_some_and(|id| !id.is_empty() && id != b"0")
    })
}

pub fn spawn_settings() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    match std::process::Command::new(exe).arg("settings").spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => eprintln!("padpilot: opening settings: {e}"),
    }
}

fn worker(connection: Connection, jobs: mpsc::Receiver<Job>) {
    for job in jobs {
        let result = match job {
            Job::Shortcut { component, name } => {
                kde::invoke_shortcut(&connection, &component, &name)
            }
            Job::Osd { icon, text } => kde::show_osd(&connection, icon, &text),
            Job::Run(command) => std::process::Command::new("sh")
                .args(["-c", &command])
                .stdin(std::process::Stdio::null())
                .spawn()
                .map(|mut child| {
                    std::thread::spawn(move || child.wait());
                })
                .map_err(Into::into),
        };
        if let Err(e) = result {
            eprintln!("padpilot: {e:#}");
        }
    }
}

/// Watches GameMode and keeps the KWin script loaded across compositor restarts.
fn monitor(connection: Connection, commands: Commands) {
    // Replace a script left behind by a previous daemon with an older bus signature.
    kde::unload_window_script(&connection);
    let mut gamemode = false;
    let mut script_failed = false;
    let mut round = 0u32;
    loop {
        if round.is_multiple_of(5) {
            if let Err(e) = kde::ensure_window_script(&connection) {
                if !script_failed {
                    eprintln!("padpilot: window detection unavailable: {e:#}");
                }
                script_failed = true;
            }
        }
        let active = kde::gamemode_active(&connection);
        if active != gamemode {
            gamemode = active;
            commands.send(Command::GameMode(active));
        }
        std::thread::sleep(Duration::from_secs(2));
        round = round.wrapping_add(1);
    }
}

/// Gives the virtual mouse a linear response once KWin has seen it.
fn tune_pointer(connection: Connection, node: PathBuf) {
    let Some(name) = node.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return;
    };
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(300));
        if kde::set_flat_acceleration(&connection, &name).is_ok() {
            return;
        }
    }
}

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

struct Daemon {
    engine: Engine,
    output: Output,
    overlay: Option<Overlay>,
    pads: Vec<Pad>,
    /// Devices that could not be opened, reported once.
    failed: BTreeSet<PathBuf>,
    jobs: mpsc::Sender<Job>,
    tray: Option<ksni::blocking::Handle<Tray>>,
    status: Arc<Mutex<String>>,
    config_time: Option<SystemTime>,
    /// Last active window other than PadPilot's own settings.
    other_window: String,
    other_decision: String,
}

impl Daemon {
    fn apply(&mut self, effects: Vec<Effect>) {
        let mut changed = false;
        for effect in effects {
            match effect {
                Effect::Key(..) | Effect::Move(..) | Effect::Scroll(..) => {
                    self.output.send(&effect)
                }
                Effect::Shortcut { component, name } => {
                    let _ = self.jobs.send(Job::Shortcut { component, name });
                }
                Effect::Run(command) => {
                    let _ = self.jobs.send(Job::Run(command));
                }
                Effect::Keyboard(Some(state)) => match &self.overlay {
                    Some(overlay) => overlay.update(state),
                    None => {
                        let settings = self.engine.config().keyboard.clone();
                        self.overlay = Some(Overlay::open(state, settings));
                    }
                },
                Effect::Keyboard(None) => self.overlay = None,
                Effect::ModeChanged(mode) => {
                    changed = true;
                    let (icon, text) = match mode {
                        Mode::Desktop => ("input-mouse", "PadPilot: desktop mode"),
                        Mode::Game => ("input-gaming", "PadPilot: game mode"),
                    };
                    self.notify(icon, text.to_string());
                }
                Effect::ProfileChanged(name) => {
                    changed = true;
                    self.notify("input-gaming", format!("PadPilot: profile {name}"));
                }
                Effect::OpenSettings => spawn_settings(),
            }
        }
        if changed {
            self.refresh();
        }
    }

    fn notify(&self, icon: &'static str, text: String) {
        eprintln!("{text}");
        if self.engine.config().general.notifications {
            let _ = self.jobs.send(Job::Osd { icon, text });
        }
    }

    /// Updates the status text and the tray.
    fn refresh(&mut self) {
        let class = self.engine.window_class();
        if !class.is_empty() && class != "padpilot" {
            self.other_window = class.to_owned();
            self.other_decision = format!(
                "{} ({})",
                self.engine.mode().name(),
                self.engine.mode_reason()
            );
        }
        let mut status = format!(
            "mode: {}{}\nreason: {}\nprofile: {}\nwindow: {}\nlast other window: {}\nlast decision: {}\ncontrollers: {}\n",
            self.engine.mode().name(),
            if self.engine.fixed_mode().is_some() {
                " (fixed)"
            } else {
                ""
            },
            self.engine.mode_reason(),
            self.engine.profile_name(),
            class,
            self.other_window,
            self.other_decision,
            self.pads.len(),
        );
        for pad in &self.pads {
            status.push_str(&format!(
                "  {} [{}]\n",
                pad.description(),
                pad.grab_status(self.engine.wants_grab())
            ));
        }
        if let Ok(mut shared) = self.status.lock() {
            *shared = status;
        }
        if let Some(tray) = &self.tray {
            let mode = self.engine.mode();
            let fixed = self.engine.fixed_mode();
            let profiles: Vec<String> = self.engine.config().profiles.keys().cloned().collect();
            let manual = self.engine.manual_profile().map(str::to_string);
            let controllers = self.pads.len();
            tray.update(move |t| {
                t.mode = mode;
                t.fixed = fixed;
                t.profiles = profiles;
                t.manual_profile = manual;
                t.controllers = controllers;
            });
        }
    }

    fn scan(&mut self) {
        let found = pad::find_controllers();
        self.failed.retain(|p| found.contains(p));
        let mut changed = false;
        for path in found {
            if self.pads.iter().any(|p| p.path == path) {
                continue;
            }
            match Pad::open(&path, self.engine.config().general.swap_xy) {
                Ok(pad) => {
                    eprintln!("padpilot: controller {}", pad.description());
                    self.failed.remove(&path);
                    self.pads.push(pad);
                    changed = true;
                }
                Err(e) => {
                    if self.failed.insert(path) {
                        eprintln!("padpilot: {e:#}");
                    }
                }
            }
        }
        if changed {
            self.refresh();
        }
    }

    fn reload_config(&mut self) {
        self.config_time = modified(&Config::path());
        match Config::load_or_create() {
            Ok(config) => {
                for warning in config.warnings() {
                    eprintln!("padpilot: config: {warning}");
                }
                let swap_changed = config.general.swap_xy != self.engine.config().general.swap_xy;
                let effects = self.engine.set_config(config);
                self.apply(effects);
                if swap_changed {
                    // Reopened with the new mapping by the next scan.
                    let pads = std::mem::take(&mut self.pads);
                    for pad in pads {
                        let effects = self.engine.disconnected(pad.fd());
                        self.apply(effects);
                    }
                }
                self.refresh();
                eprintln!("padpilot: configuration loaded");
            }
            // Keep running with the previous settings.
            Err(e) => {
                eprintln!("padpilot: {e:#}");
                self.notify("dialog-error", "PadPilot: configuration has errors".into());
            }
        }
    }

    fn command(&mut self, command: Command) -> bool {
        let effects = match command {
            Command::ActiveWindow {
                class,
                fullscreen,
                pid,
                id,
            } => self
                .engine
                .set_window(&id, &class, fullscreen, launched_as_game(pid)),
            Command::GameMode(active) => self.engine.set_gamemode(active),
            Command::Toggle => self.engine.toggle_mode(),
            Command::Mode(mode) => self.engine.set_fixed_mode(mode),
            Command::Keyboard => self.engine.toggle_keyboard(),
            Command::Profile(name) => self.engine.set_profile(name.as_deref()),
            Command::Reload => {
                self.reload_config();
                return true;
            }
            Command::Quit => return false,
        };
        self.apply(effects);
        self.refresh();
        true
    }

    /// Reads one controller; drops it if it has gone.
    fn read_pad(&mut self, index: usize) {
        let mut events: Vec<PadEvent> = Vec::new();
        let wanted = self.engine.wants_grab();
        let before = self.pads[index].grab_status(wanted);
        let result = self.pads[index].read(&mut events);
        for event in events {
            let now = Instant::now();
            let effects = self.engine.handle_from(self.pads[index].fd(), event, now);
            self.apply(effects);
        }
        if result.is_err() {
            let pad = self.pads.remove(index);
            eprintln!("padpilot: {} disconnected", pad.name);
            let mut effects = self.engine.disconnected(pad.fd());
            if self.pads.is_empty() {
                effects.extend(self.engine.release_all());
            }
            self.apply(effects);
            self.refresh();
        } else if before != self.pads[index].grab_status(wanted) {
            self.refresh();
        }
    }
}

pub fn run() -> Result<()> {
    // Handled through a descriptor; set before any thread starts.
    let mut signals = SigSet::empty();
    signals.add(Signal::SIGINT);
    signals.add(Signal::SIGTERM);
    signals.add(Signal::SIGHUP);
    signals.thread_block()?;
    let signal_fd = SignalFd::with_flags(&signals, SfdFlags::SFD_NONBLOCK)?;

    let config = Config::load_or_create()?;
    for warning in config.warnings() {
        eprintln!("padpilot: config: {warning}");
    }

    let (commands, receiver, mut wake) = Commands::channel()?;
    let status = Arc::new(Mutex::new(String::new()));
    // Registering first makes sure only one daemon runs.
    let connection = bus::serve(commands.clone(), status.clone())?;
    let mut output = Output::new()?;

    if let Some(node) = output.pointer_node() {
        let connection = connection.clone();
        std::thread::spawn(move || tune_pointer(connection, node));
    }
    let (jobs, job_receiver) = mpsc::channel();
    {
        let connection = connection.clone();
        std::thread::spawn(move || worker(connection, job_receiver));
    }
    {
        let connection = connection.clone();
        let commands = commands.clone();
        std::thread::spawn(move || monitor(connection, commands));
    }
    let tray = Tray {
        commands: commands.clone(),
        mode: Mode::Desktop,
        fixed: None,
        profiles: config.profiles.keys().cloned().collect(),
        manual_profile: None,
        controllers: 0,
    }
    .spawn()
    .map_err(|e| eprintln!("padpilot: no tray icon: {e}"))
    .ok();

    let mut daemon = Daemon {
        engine: Engine::new(config),
        output,
        overlay: None,
        pads: Vec::new(),
        failed: BTreeSet::new(),
        jobs,
        tray,
        status,
        config_time: modified(&Config::path()),
        other_window: String::new(),
        other_decision: String::new(),
    };
    daemon.refresh();
    daemon.scan();
    let mut housekeeping = Instant::now();

    loop {
        let timeout = daemon.engine.next_tick().unwrap_or(HOUSEKEEPING);
        let ready: Vec<bool> = {
            let pad_fds: Vec<i32> = daemon.pads.iter().map(Pad::fd).collect();
            let mut fds = vec![
                PollFd::new(wake.as_fd(), PollFlags::POLLIN),
                PollFd::new(signal_fd.as_fd(), PollFlags::POLLIN),
            ];
            for fd in pad_fds {
                // SAFETY: the pads stay open while `fds` is alive.
                let fd = unsafe { BorrowedFd::borrow_raw(fd) };
                fds.push(PollFd::new(fd, PollFlags::POLLIN));
            }
            let timeout = PollTimeout::try_from(timeout).unwrap_or(PollTimeout::MAX);
            match poll(&mut fds, timeout) {
                Ok(_) | Err(nix::errno::Errno::EINTR) => {}
                Err(e) => return Err(e.into()),
            }
            fds.iter().map(|f| f.any().unwrap_or(false)).collect()
        };

        if ready[1] && matches!(signal_fd.read_signal(), Ok(Some(_))) {
            break;
        }
        if ready[0] {
            let mut drain = [0u8; 64];
            while wake.read(&mut drain).is_ok_and(|n| n > 0) {}
        }
        let mut running = true;
        for command in receiver.try_iter() {
            running &= daemon.command(command);
        }
        if !running {
            break;
        }
        // Backwards so that removing a pad keeps the other indexes valid.
        for index in (0..daemon.pads.len()).rev() {
            if ready.get(index + 2).copied().unwrap_or(false) && index < daemon.pads.len() {
                daemon.read_pad(index);
            }
        }
        let effects = daemon.engine.tick(Instant::now());
        daemon.apply(effects);
        let grab = daemon.engine.wants_grab();
        let mut changed = false;
        for pad in &mut daemon.pads {
            changed |= pad.set_grab(grab);
        }
        if changed {
            daemon.refresh();
        }
        if housekeeping.elapsed() >= HOUSEKEEPING {
            housekeeping = Instant::now();
            daemon.scan();
            if modified(&Config::path()) != daemon.config_time {
                daemon.reload_config();
            }
        }
    }

    let effects = daemon.engine.release_all();
    daemon.apply(effects);
    kde::unload_window_script(&connection);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_games_are_marked() {
        assert!(has_game_marker(b"HOME=/x\0SteamGameId=620\0"));
        assert!(!has_game_marker(b"SteamGameId=0\0"));
        assert!(!has_game_marker(b"SteamAppUser=me\0"));
    }
}
