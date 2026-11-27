# monitor-automation

`monitor-automation` is a Windows command-line tool for identifying monitors and selecting inputs through DDC/CI.

## Supported monitor

- ASUS ROG Strix OLED XG32UCWMG
  - USB-C
  - DisplayPort
  - HDMI-1
  - HDMI-2

Input values are model-specific. The built-in ASUS profile contains only values confirmed on hardware.

## Unsupported monitor

- TCL "Beyond TV" identity
  - Windows did not expose this identity as a selectable DDC/CI target during validation. Input switching is not supported.

## Build

The project requires Rust 1.85 or later.

```text
cargo build --release
```

The executable is written to `target/release/monitor-automation.exe`.

## Identify a monitor

List connected monitors before using `get`, `set`, or `probe`:

```text
monitor-automation list
```

Copy the stable monitor ID from the first column. Stable IDs may contain device-specific information, so do not include them in public logs or bug reports.

Read the selected input:

```text
monitor-automation get <monitor-id>
```

Read the monitor's capabilities and raw input value:

```text
monitor-automation probe <monitor-id>
```

Probe output may contain device-specific information. Review it before sharing.

## Select an input

Use one of `usb-c`, `displayport`, `hdmi-1`, or `hdmi-2`:

```text
monitor-automation set <monitor-id> usb-c
monitor-automation set <monitor-id> displayport
monitor-automation set <monitor-id> hdmi-1
monitor-automation set <monitor-id> hdmi-2
```

Switching away from the Windows-connected input can interrupt DDC/CI access. Keep a way to restore the input with the monitor's physical controls.

## Use an alias

An alias avoids typing the stable ID:

```text
monitor-automation alias set <monitor-id> desk
monitor-automation alias list
monitor-automation get desk
monitor-automation set desk displayport
monitor-automation alias remove desk
```

Aliases are stored in the current user's configuration directory.
