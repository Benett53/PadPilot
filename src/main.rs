mod action;
mod bus;
mod button;
mod config;
mod daemon;
mod engine;
mod install;
mod kde;
mod keys;
mod layout;
mod osk;
mod output;
mod overlay;
mod pad;
mod settings;
mod tray;

use anyhow::{bail, Result};

const USAGE: &str = "\
PadPilot controls the desktop with a game controller.

Usage: padpilot [command]

  run                        start the controller service (default)
  settings                   open the settings window
  status                     show mode, detection reason, profile and controller states
  toggle                     switch between desktop and game mode
  mode auto|desktop|game     choose the mode or detect it automatically
  keyboard                   show or hide the on-screen keyboard
  profile [name]             keep a profile; without a name, choose by window
  reload                     read the configuration again
  quit                       stop the service
  devices                    list detected controllers
  install [--no-start]       install for the current user
  uninstall [--purge]        remove; --purge also deletes the configuration
  version";

fn devices() {
    let found = pad::find_controllers();
    if found.is_empty() {
        println!("No controller found.");
    }
    for path in found {
        match pad::Pad::open(&path, false) {
            Ok(pad) => println!("{}", pad.description()),
            Err(e) => println!("{e:#}"),
        }
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["run"] => daemon::run()?,
        ["settings"] => settings::run()?,
        ["status"] => {
            if let Some(text) = bus::call("Status", None)? {
                print!("{text}");
            }
        }
        ["toggle"] => drop(bus::call("Toggle", None)?),
        ["mode", mode @ ("auto" | "desktop" | "game")] => drop(bus::call("SetMode", Some(mode))?),
        ["keyboard"] => drop(bus::call("Keyboard", None)?),
        ["profile"] => drop(bus::call("SetProfile", Some(""))?),
        ["profile", name] => drop(bus::call("SetProfile", Some(name))?),
        ["reload"] => drop(bus::call("Reload", None)?),
        ["quit"] => drop(bus::call("Quit", None)?),
        ["devices"] => devices(),
        ["install"] => install::install(true)?,
        ["install", "--no-start"] => install::install(false)?,
        ["uninstall"] => install::uninstall(false)?,
        ["uninstall", "--purge"] => install::uninstall(true)?,
        ["version" | "--version" | "-V"] => println!("padpilot {}", env!("CARGO_PKG_VERSION")),
        ["help" | "--help" | "-h"] => println!("{USAGE}"),
        _ => bail!("unknown command\n\n{USAGE}"),
    }
    Ok(())
}
