# monitor-automation

Switch monitor inputs on Windows over DDC/CI, from a tray icon, a global
keyboard shortcut, or the command line. It works with any monitor that
reports its inputs through DDC/CI, with no other monitor software installed.

| | Light | Dark |
| --- | --- | --- |
| Tray popup | ![Tray popup, light theme](docs/images/popup-light.png) | ![Tray popup, dark theme](docs/images/popup-dark.png) |
| Settings | ![Settings, light theme](docs/images/settings-light.png) | ![Settings, dark theme](docs/images/settings-dark.png) |

## Quick start

You need Git, and Rust 1.89 or later from [rustup](https://rustup.rs/) with
the Microsoft C++ build tools. Get the source and build both programs:

```text
git clone https://github.com/liubsp/monitor-automation.git
cd monitor-automation
cargo build --release --locked
```

Copy `monitor-automation-tray.exe` and `monitor-automation.exe` from
`target\release\` into a folder of their own, such as
`%LOCALAPPDATA%\Programs\Monitor Automation\`, and add that folder to your
user `Path`. [Installation](docs/installation.md) has the full steps, along
with how to update and uninstall.

Start `monitor-automation-tray.exe`. Click its tray icon to see each
monitor's inputs, and click an input to switch to it. Use Settings in the
popup to name monitors, assign shortcuts, and start the tray with Windows.

The command line does the same from a new terminal:

```text
monitor-automation list
MONITOR  MODEL        CONNECTION   INPUTS
Desk     Example 27Q  DisplayPort  displayport-1 (current), hdmi-1, usb-c

monitor-automation set desk hdmi-1
Desk: switched to hdmi-1
```

## Documentation

- [Installation and startup](docs/installation.md)
- [Tray app](docs/tray.md)
- [Command line](docs/cli.md)
- [Configuration](docs/configuration.md)
- [Monitor support and profiles](docs/monitor-support.md)
- [Architecture](docs/architecture.md)
- [macOS plan](docs/macos.md)

## License

MIT. See [LICENSE](LICENSE).
