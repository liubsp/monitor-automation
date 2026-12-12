# Installation and startup

## Requirements

- Windows. The tray app and the monitor commands run only on Windows; macOS
  is [planned](macos.md).
- A monitor and connection that support DDC/CI. Some monitors ship with
  DDC/CI turned off in their on-screen menu.
- Rust 1.89 or later to build from source.

## Build

```text
cargo build --release --locked
```

This builds two programs in `target/release/`:

- `monitor-automation-tray.exe`, the tray app. It opens no console window.
- `monitor-automation.exe`, the command-line tool.

Both programs are in one package, so the command-line tool also needs Rust
1.89 and compiles the CPUI user-interface library, even though it never uses
it. A workspace split would avoid both.

`cargo install --path . --locked` installs both programs into Cargo's binary
directory instead.

## Install the tray app

The tray app is a single executable with no other files. Copy it to a
folder where it can stay, such as
`%LOCALAPPDATA%\Programs\Monitor Automation\`, and start it from there.

Only one copy runs per sign-in session. Starting it again while it runs opens
the running copy's popup, and shows its tray icon again if the icon is
missing, as can happen when Windows was not ready for it at sign-in.

## Start with Windows

Turn on **Start with Windows** in Settings. The tray app then adds a
`Monitor Automation` value under
`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`, which
starts the executable at its current path when you sign in. It reads the
value back before it shows the switch as on.

If you move or replace the executable after that, Settings reports that the
startup entry has a stale path. Start the executable from its new place and
turn the switch on, which replaces the old command. Turning the switch off
removes the value only when it starts this app; Settings reports a value
that holds some other command and leaves it alone.

## Uninstall

1. Turn off **Start with Windows** in Settings.
2. Choose **Exit** in the popup.
3. Delete the executables.
4. To remove your aliases, shortcuts, and profiles as well, delete the
   configuration folder described in [Configuration](configuration.md).
