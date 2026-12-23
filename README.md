# monitor-automation

Switch monitor inputs on Windows and on Apple Silicon Macs over DDC/CI, from
a tray or menu-bar icon, a global keyboard shortcut, or the command line. It
works with any monitor that reports its inputs through DDC/CI, with no other
monitor software installed.

It also protects OLED monitors: when nobody uses the computer, the screen goes
black or turns off, even if an app keeps the computer awake, but not during a
video, a call or a game. See [OLED protection](docs/tray.md#oled-protection).

| | Light | Dark |
| --- | --- | --- |
| Popup on Windows | ![Popup on Windows, light theme](docs/images/popup-light.png) | ![Popup on Windows, dark theme](docs/images/popup-dark.png) |
| Popup on macOS | ![Popup on macOS, light theme](docs/images/macos/popup-light.png) | ![Popup on macOS, dark theme](docs/images/macos/popup-dark.png) |
| Settings on Windows | ![Settings on Windows, light theme](docs/images/settings-light.png) | ![Settings on Windows, dark theme](docs/images/settings-dark.png) |
| Settings on macOS | ![Settings on macOS, light theme](docs/images/macos/settings-light.png) | ![Settings on macOS, dark theme](docs/images/macos/settings-dark.png) |

## Quick start

### Windows

With [Git](https://git-scm.com/downloads) and
[Rust](https://rustup.rs/) installed, build both programs and put them on your
`Path`:

```text
git clone https://github.com/liubsp/monitor-automation.git
cd monitor-automation
cargo install --path . --locked
```

Then start `monitor-automation-tray` from a new terminal.

### macOS

With Rust and Xcode's command-line tools installed, get the source the same way,
build the app in its folder, and open it:

```text
sh scripts/macos-app.sh ~/Applications
open ~/Applications/"Monitor Automation.app"
```

### Use

Click the icon in the taskbar's notification area or the menu bar to see each
monitor's inputs, and click an input to switch to it. Use Settings in the
popup to name monitors, assign shortcuts, and start the app when you sign in.
[Installation](docs/installation.md) has the full steps for both systems, and
how to update and uninstall.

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

## License

MIT. See [LICENSE](LICENSE).
