//! Plasma integration over D-Bus: shortcuts, on-screen messages, the active
//! window and GameMode.

use anyhow::{Context, Result};
use std::path::PathBuf;
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::Value,
};

const SCRIPT_NAME: &str = "padpilot-window";

/// Reports the active window to the daemon.
const SCRIPT: &str = r#"
let current = null;

function report() {
    callDBus("org.padpilot.PadPilot", "/org/padpilot/PadPilot", "org.padpilot.PadPilot",
             "ActiveWindow",
             current ? String(current.resourceClass) : "",
             current ? Boolean(current.fullScreen) : false,
             current ? current.pid : 0,
             current ? String(current.internalId) : "");
}

function activated(window) {
    if (current) {
        try { current.fullScreenChanged.disconnect(report); } catch (e) {}
    }
    current = window;
    if (current) {
        current.fullScreenChanged.connect(report);
    }
    report();
}

workspace.windowActivated.connect(activated);
activated(workspace.activeWindow);
"#;

pub fn keyboard_layout_index() -> Option<u32> {
    let connection = Connection::session().ok()?;
    let reply = connection
        .call_method(
            Some("org.kde.keyboard"),
            "/Layouts",
            Some("org.kde.KeyboardLayouts"),
            "getLayout",
            &(),
        )
        .ok()?;
    reply.body().deserialize().ok()
}

pub fn invoke_shortcut(connection: &Connection, component: &str, name: &str) -> Result<()> {
    let path: String = component
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    connection.call_method(
        Some("org.kde.kglobalaccel"),
        format!("/component/{path}").as_str(),
        Some("org.kde.kglobalaccel.Component"),
        "invokeShortcut",
        &(name,),
    )?;
    Ok(())
}

pub fn show_osd(connection: &Connection, icon: &str, text: &str) -> Result<()> {
    connection.call_method(
        Some("org.kde.plasmashell"),
        "/org/kde/osdService",
        Some("org.kde.osdService"),
        "showText",
        &(icon, text),
    )?;
    Ok(())
}

/// Turns pointer acceleration off for one input device, so that the configured
/// speed is what the pointer does.
pub fn set_flat_acceleration(connection: &Connection, event_node: &str) -> Result<()> {
    let proxy = Proxy::new(
        connection,
        "org.kde.KWin",
        format!("/org/kde/KWin/InputDevice/{event_node}"),
        "org.kde.KWin.InputDevice",
    )?;
    proxy.set_property("pointerAccelerationProfileFlat", Value::from(true))?;
    Ok(())
}

fn has_owner(connection: &Connection, name: &str) -> bool {
    connection
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(name,),
        )
        .ok()
        .and_then(|r| r.body().deserialize::<bool>().ok())
        .unwrap_or(false)
}

/// Whether a game has registered with Feral GameMode. Does not start the daemon.
pub fn gamemode_active(connection: &Connection) -> bool {
    const NAME: &str = "com.feralinteractive.GameMode";
    if !has_owner(connection, NAME) {
        return false;
    }
    Proxy::new(connection, NAME, "/com/feralinteractive/GameMode", NAME)
        .and_then(|p| p.get_property::<i32>("ClientCount"))
        .is_ok_and(|count| count > 0)
}

fn scripting(connection: &Connection) -> zbus::Result<Proxy<'static>> {
    Proxy::new(
        connection,
        "org.kde.KWin",
        "/Scripting",
        "org.kde.kwin.Scripting",
    )
}

fn script_path() -> Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    Ok(PathBuf::from(runtime).join("padpilot-window.js"))
}

/// Loads the window reporting script into KWin unless it is already there.
pub fn ensure_window_script(connection: &Connection) -> Result<()> {
    if !has_owner(connection, "org.kde.KWin") {
        return Ok(());
    }
    let proxy = scripting(connection)?;
    let loaded: bool = proxy.call("isScriptLoaded", &(SCRIPT_NAME,))?;
    if loaded {
        return Ok(());
    }
    let path = script_path()?;
    std::fs::write(&path, SCRIPT)?;
    let id: i32 = proxy.call("loadScript", &(path.to_string_lossy(), SCRIPT_NAME))?;
    anyhow::ensure!(id >= 0, "KWin refused to load the window script");
    proxy.call_method("start", &())?;
    Ok(())
}

pub fn unload_window_script(connection: &Connection) {
    if !has_owner(connection, "org.kde.KWin") {
        return;
    }
    if let Ok(proxy) = scripting(connection) {
        let _ = proxy.call_method("unloadScript", &(SCRIPT_NAME,));
    }
    if let Ok(path) = script_path() {
        let _ = std::fs::remove_file(path);
    }
}
