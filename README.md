# monitor-automation

`monitor-automation` is a Windows command-line tool that identifies connected
monitors and selects inputs through DDC/CI. Every read, probe, or write names
one monitor by its stable ID or a configured alias. The tool never chooses a
monitor from its display position or the currently active input.

## Platform requirements

- Windows is the only supported operating system.
- The monitor and connection must support DDC/CI and Windows must expose a
  physical monitor handle for that display.
- DDC/CI may need to be enabled in the monitor's on-screen settings.
- Building from source requires Rust 1.88 or later.

The tool uses native Windows APIs and does not require another monitor-control
program. macOS support is planned, but the current release does not run on
macOS.

## Install from source

Clone the repository, then build or install the executable:

```text
cargo build --release
```

The release executable is written to
`target/release/monitor-automation.exe`. To install it in Cargo's binary
directory instead, run:

```text
cargo install --path .
```

## Monitor support

Input values are specific to each monitor model. A built-in profile contains
only values confirmed on hardware.

| Monitor | Status | Inputs or result |
| --- | --- | --- |
| ASUS ROG Strix OLED XG32UCWMG | Supported | `usb-c`, `displayport`, `hdmi-1`, `hdmi-2` |
| TCL "Beyond TV" identity | Unsupported | Windows did not expose this identity as a selectable DDC/CI target during validation. |

Unsupported displays can still appear in `list`. The `set` command refuses to
write an input value unless the selected monitor matches a supported profile.

## Command reference

List connected monitors first:

```text
monitor-automation list
```

The first column contains the stable monitor ID. The output also reports
aliases, profile support, DDC/CI availability, and the connection name.
Stable IDs and probe output may contain device-specific information. Review
them before sharing logs or bug reports.

The remaining monitor commands require an exact stable ID or alias:

```text
monitor-automation get <monitor>
monitor-automation probe <monitor>
monitor-automation set <monitor> <input>
```

`get` reads VCP input-source code `0x60`. `probe` reads the monitor's
capabilities and current `0x60` value without writing. For the supported ASUS
model, `<input>` is one of `usb-c`, `displayport`, `hdmi-1`, or `hdmi-2`.

For example:

```text
monitor-automation get <monitor-id>
monitor-automation probe <monitor-id>
monitor-automation set <monitor-id> displayport
```

Switching away from the Windows-connected input can interrupt DDC/CI access.
Keep a way to restore the input with the monitor's physical controls.

## Aliases

An alias avoids repeatedly entering a stable ID:

```text
monitor-automation alias set <monitor-id> desk
monitor-automation alias list
monitor-automation get desk
monitor-automation set desk displayport
monitor-automation alias remove desk
```

Aliases may contain lowercase ASCII letters, digits, `_`, and `-`. The tool
stores them in the current user's configuration directory.

## Exit status

- `0` means the command succeeded.
- `1` means an operational error occurred, such as a configuration,
  enumeration, DDC/CI, or output failure.
- `2` means the command arguments or requested operation were invalid. This
  includes an unknown, ambiguous, disconnected, or unsupported monitor
  selection.
