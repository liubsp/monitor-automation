# monitor-automation

Switch monitor inputs on Windows over DDC/CI, from a tray icon, a global
keyboard shortcut, or the command line. It works with any monitor that
reports its inputs through DDC/CI, with no other monitor software installed.

| | Light | Dark |
| --- | --- | --- |
| Tray popup | ![Tray popup, light theme](docs/images/popup-light.png) | ![Tray popup, dark theme](docs/images/popup-dark.png) |
| Settings | ![Settings, light theme](docs/images/settings-light.png) | ![Settings, dark theme](docs/images/settings-dark.png) |

## Quick start

Build both programs from source with Rust 1.89 or later:

```text
cargo build --release --locked
```

Start `target/release/monitor-automation-tray.exe`. Click its tray icon to
see each monitor's inputs, and click an input to switch to it. Use Settings
in the popup to name monitors, assign shortcuts, and start the tray with
Windows.

The command line does the same from a terminal:

```text
monitor-automation list
monitor-automation set <monitor> hdmi-1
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
