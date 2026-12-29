# PadPilot

Controls a KDE Plasma desktop on Wayland with a game controller: pointer, scrolling, clicks, on-screen keyboard, window and media actions. It stays out of the way while a game is running.

![On-screen keyboard](docs/keyboard.png)

## Requirements

- Linux x86_64, KDE Plasma 6 on Wayland
- A controller supported by the kernel as a gamepad (Xbox, DualShock, DualSense, Switch Pro, 8BitDo and others)
- Write access to `/dev/uinput` (the installer sets it up if missing)

## Install

Download the archive from the Releases page, then:

```sh
tar xf padpilot-*-x86_64-linux.tar.gz
cd padpilot-*-x86_64-linux
./install.sh
```

The program goes to `~/.local/bin/padpilot` and starts with the session. Running `install.sh` from a newer release updates it and keeps the configuration. `padpilot uninstall` removes it; `--purge` also deletes the configuration.

If Steam is running, disable its desktop layout for the controller (Settings, Controller), otherwise Steam and PadPilot both react.

## Default controls

| Input | Action | With LB held | With RB held |
| --- | --- | --- | --- |
| Left stick | Pointer | | |
| Right stick | Scroll | | |
| A | Left click | Enter | Play / pause |
| B | Right click | Close window | Mute |
| X | On-screen keyboard | Screenshot | Previous track |
| Y | Window overview | Show desktop | Next track |
| D-pad up / down | Arrow keys | Maximise / minimise | Volume |
| D-pad left / right | Arrow keys | Previous / next desktop | Tile window |
| LT / RT (hold) | Slow / fast pointer | | |
| LB / RB (tap) | Mouse back / forward | | |
| Back | Escape | | Settings |
| Start | Application launcher | Switch window | Next profile |
| Stick click L / R | Middle click / play-pause | | |
| Back + Start (hold) | Switch desktop / game mode | | |

On-screen keyboard: left stick or D-pad selects, A types, B closes, X backspace, Y space, LB shift, RB AltGr, Start enter, Back moves it to the top or bottom, right stick and RT still control the pointer. Labels follow the active keyboard layout.

## Game mode

In game mode PadPilot sends nothing and releases the controller. It switches automatically when the active window is fullscreen, belongs to a Steam game, matches a known game or emulator, or while a program is registered with GameMode. Browsers and video players are excluded. Holding Back + Start overrides this until another window becomes active; the tray icon offers a fixed mode.

In desktop mode PadPilot waits for each controller to return to neutral before grabbing it. Buttons held when a controller connects do not trigger actions. Combinations must be pressed on the same controller. All controllers share the active mode, profile and on-screen keyboard.

Run `padpilot status` or select **Refresh** under **Games and profiles** to see the mode, detection reason, profile and grab state of each controller. The last window outside the settings and its mode decision remain visible when the settings have focus.

## Configuration

`padpilot settings` edits buttons, combinations, profiles, speeds and game detection. The file is `~/.config/padpilot/config.toml` and is reloaded when changed.

![Settings](docs/settings.png)

Actions: `mouse:left`, `key:ctrl+c`, `kwin:<shortcut name>`, `shortcut:<component>/<name>`, `run:<command>`, `keyboard`, `toggle-mode`, `next-profile`, `profile:<name>`, `precision`, `fast`, `settings`, `none`.

Profiles can inherit from each other and can be selected by window class. A `media` profile is active in mpv, VLC, Haruna and Jellyfin.

## Command line

```
padpilot status | devices | toggle | mode auto|desktop|game | keyboard
padpilot profile [name] | reload | quit
```

## Limits

- The on-screen keyboard does not appear on the lock screen.
- Controllers read by a game through hidraw are not affected by the grab.
- Gyro and touchpad input are not used.

## Build

```sh
cargo build --release
cargo test
cargo test -- --ignored   # creates a virtual gamepad, needs /dev/uinput
```

Needs Rust, `libxkbcommon` and `pkg-config`. `packaging/build-release.sh` creates the release archive.

Parts of this project were created with AI assistance.

## License

MIT
