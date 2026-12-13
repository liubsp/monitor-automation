# monitor-automation

Switch monitor inputs on Windows over DDC/CI, from a tray icon, a global
keyboard shortcut, or the command line. It works with any monitor that
reports its inputs through DDC/CI, with no other monitor software installed.

| | Light | Dark |
| --- | --- | --- |
| Tray popup | ![Tray popup, light theme](docs/images/popup-light.png) | ![Tray popup, dark theme](docs/images/popup-dark.png) |
| Settings | ![Settings, light theme](docs/images/settings-light.png) | ![Settings, dark theme](docs/images/settings-dark.png) |

## Quick start

Download `monitor-automation-<version>-windows-x64.zip` from the
[latest release](https://github.com/liubsp/monitor-automation/releases/latest)
and extract it into a folder of its own, such as
`%LOCALAPPDATA%\Programs\Monitor Automation\`. Add that folder to your user
`Path` to use the command line. The programs aren't signed, so Windows
SmartScreen may warn about an unknown publisher the first time; choose
**More info**, then **Run anyway**.

[Installation](docs/installation.md) has the full steps, how to build from
source instead, and how to update and uninstall.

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
