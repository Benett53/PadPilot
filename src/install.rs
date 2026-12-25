//! Per-user installation and removal. Only the udev rule needs root, and only
//! on systems where `/dev/uinput` is not already accessible.

use crate::{
    bus,
    config::{config_home, data_home, home},
    output,
};
use anyhow::{Context, Result};
use std::{
    io::{IsTerminal, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

const ICON: &str = include_str!("../assets/padpilot.svg");
pub const RULE_PATH: &str = "/etc/udev/rules.d/60-padpilot-uinput.rules";
const RULE: &str = "KERNEL==\"uinput\", SUBSYSTEM==\"misc\", TAG+=\"uaccess\", \
                    OPTIONS+=\"static_node=uinput\"";
const MODULE_PATH: &str = "/etc/modules-load.d/padpilot.conf";

struct Files {
    binary: PathBuf,
    launcher: PathBuf,
    autostart: PathBuf,
    icon: PathBuf,
}

fn files() -> Files {
    Files {
        binary: home().join(".local/bin/padpilot"),
        launcher: data_home().join("applications/padpilot.desktop"),
        autostart: config_home().join("autostart/padpilot-daemon.desktop"),
        icon: data_home().join("icons/hicolor/scalable/apps/padpilot.svg"),
    }
}

/// Quotes a path for the `Exec` key of a desktop entry.
fn exec_quote(path: &Path) -> String {
    let escaped: String = path
        .to_string_lossy()
        .chars()
        .flat_map(|c| match c {
            '"' | '`' | '$' | '\\' => vec!['\\', '\\', c],
            '%' => vec!['%', '%'],
            _ => vec![c],
        })
        .collect();
    format!("\"{escaped}\"")
}

fn launcher_entry(binary: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=PadPilot\n\
         Comment=Control the desktop with a game controller\n\
         Exec={} settings\nIcon=padpilot\nCategories=Settings;HardwareSettings;\n\
         StartupWMClass=padpilot\nTerminal=false\n",
        exec_quote(binary)
    )
}

fn autostart_entry(binary: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=PadPilot\n\
         Exec={} run\nIcon=padpilot\nTerminal=false\nNoDisplay=true\n\
         X-KDE-autostart-phase=2\n",
        exec_quote(binary)
    )
}

fn write(path: &Path, contents: &[u8], mode: u32) -> Result<()> {
    let dir = path.parent().context("path has no parent")?;
    std::fs::create_dir_all(dir)?;
    // Written aside and renamed, so a running binary can be replaced.
    let tmp = dir.join(format!(
        ".{}.new",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    std::fs::write(&tmp, contents).with_context(|| format!("writing {}", path.display()))?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

fn uinput_writable() -> bool {
    std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/uinput")
        .is_ok()
}

fn confirm(question: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        return false;
    }
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).is_ok() && matches!(answer.trim(), "y" | "Y" | "yes")
}

fn setup_uinput() -> Result<()> {
    if uinput_writable() {
        println!("/dev/uinput is accessible, no system changes needed.");
        return Ok(());
    }
    let script = format!(
        "printf '%s\\n' '{RULE}' > {RULE_PATH} && echo uinput > {MODULE_PATH} && \
         modprobe uinput && udevadm control --reload && udevadm trigger --name-match=uinput"
    );
    println!(
        "\nPadPilot needs write access to /dev/uinput. This takes one udev rule,\n\
         installed as root:\n\n  sudo sh -c \"{}\"\n",
        script.replace('"', "\\\"")
    );
    if confirm("Run it now with sudo?") {
        let status = Command::new("sudo").args(["sh", "-c", &script]).status()?;
        anyhow::ensure!(status.success(), "the command failed");
    } else {
        println!("Run the command above, then start PadPilot again.");
    }
    Ok(())
}

/// Stops a running daemon and waits until it has left the bus.
fn stop_daemon() {
    if bus::call("Quit", None).is_err() {
        return;
    }
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if bus::call("Status", None).is_err() {
            break;
        }
    }
}

pub fn install(start: bool) -> Result<()> {
    let files = files();
    let source = std::env::current_exe()?;
    let binary = std::fs::read(&source).context("reading this executable")?;
    if start {
        stop_daemon();
    }
    write(&files.binary, &binary, 0o755)?;
    write(
        &files.launcher,
        launcher_entry(&files.binary).as_bytes(),
        0o644,
    )?;
    write(
        &files.autostart,
        autostart_entry(&files.binary).as_bytes(),
        0o644,
    )?;
    write(&files.icon, ICON.as_bytes(), 0o644)?;
    println!("Installed {}", files.binary.display());

    setup_uinput()?;

    if start && uinput_writable() && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new(&files.binary)
            .arg("run")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        println!("PadPilot is running; it also starts with the next login.");
    } else {
        println!("PadPilot starts with the next login.");
    }
    println!(
        "If Steam is running, turn off its desktop layout for the controller\n\
         (Steam, Settings, Controller), otherwise both react."
    );
    Ok(())
}

/// Removes the acceleration setting Plasma stored for the virtual mouse.
fn forget_pointer_settings() {
    let mut command = Command::new("kwriteconfig6");
    command.args(["--file", "kcminputrc", "--group", "Libinput"]);
    for group in [
        output::VENDOR.to_string(),
        output::PRODUCT_POINTER.to_string(),
        output::POINTER_NAME.to_string(),
    ] {
        command.args(["--group", &group]);
    }
    // Missing on systems without Plasma, where there is nothing to remove.
    let _ = command
        .args(["--key", "PointerAccelerationProfile", "--delete"])
        .status();
}

pub fn uninstall(purge: bool) -> Result<()> {
    stop_daemon();
    let files = files();
    for path in [files.autostart, files.launcher, files.icon, files.binary] {
        match std::fs::remove_file(&path) {
            Ok(()) => println!("Removed {}", path.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context(format!("removing {}", path.display())),
        }
    }
    forget_pointer_settings();
    let settings = config_home().join("padpilot");
    if purge {
        match std::fs::remove_dir_all(&settings) {
            Ok(()) => println!("Removed {}", settings.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    } else if settings.exists() {
        println!(
            "Kept the configuration in {} (--purge removes it).",
            settings.display()
        );
    }
    if Path::new(RULE_PATH).exists() {
        let script = format!("rm -f {RULE_PATH} {MODULE_PATH} && udevadm control --reload");
        println!("\nThe udev rule needs root to remove:\n\n  sudo sh -c '{script}'\n");
        if confirm("Run it now with sudo?") {
            let status = Command::new("sudo").args(["sh", "-c", &script]).status()?;
            anyhow::ensure!(status.success(), "the command failed");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_paths_are_quoted() {
        assert_eq!(
            exec_quote(Path::new("/home/a b/$x/100%")),
            "\"/home/a b/\\\\$x/100%%\""
        );
    }
}
