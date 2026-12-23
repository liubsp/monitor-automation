# monitor-automation

Switch monitor inputs on Windows and on Apple Silicon Macs over DDC/CI, from
a tray or menu-bar icon, a global keyboard shortcut, or the command line. It
works with any monitor that reports its inputs through DDC/CI, with no other
monitor software installed.

It also protects OLED monitors: when nobody uses the computer, the screen goes
black or turns off, even if an app keeps the computer awake, but not during a
video, a call or a game. See [OLED protection](docs/tray.md#oled-protection).

A switch in the popup keeps the computer from going to sleep, while the screen
still turns off. See
[Keep the computer awake](docs/tray.md#keep-the-computer-awake).

| | Light | Dark |
| --- | --- | --- |
| Popup on Windows | ![Popup on Windows, light theme](docs/images/popup-light.png) | ![Popup on Windows, dark theme](docs/images/popup-dark.png) |
| Popup on macOS | ![Popup on macOS, light theme](docs/images/macos/popup-light.png) | ![Popup on macOS, dark theme](docs/images/macos/popup-dark.png) |
| Settings on Windows | ![Settings on Windows, light theme](docs/images/settings-light.png) | ![Settings on Windows, dark theme](docs/images/settings-dark.png) |
| Settings on macOS | ![Settings on macOS, light theme](docs/images/macos/settings-light.png) | ![Settings on macOS, dark theme](docs/images/macos/settings-dark.png) |

## Quick start

### Windows

Download `monitor-automation-<version>-windows-x64-setup.exe` from the
[latest release](https://github.com/liubsp/monitor-automation/releases/latest)
and run it. It needs no administrator rights. The installer isn't signed, so
Windows SmartScreen may warn about an unknown publisher; choose **More info**,
then **Run anyway**.

### macOS

Download `monitor-automation-<version>-macos-arm64.dmg` from the
[latest release](https://github.com/liubsp/monitor-automation/releases/latest),
open it, and drag **Monitor Automation** onto the Applications folder. The app
isn't notarized by Apple, so macOS blocks it the first time you open it. Allow
it under **System Settings > Privacy & Security** with **Open Anyway**.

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
