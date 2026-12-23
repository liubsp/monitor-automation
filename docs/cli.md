# Command line

`monitor-automation` reads and switches monitor inputs from a terminal or a
script, on Windows and macOS. It shares its configuration and monitor profiles
with the tray app. OLED protection runs in the tray app alone.

Every command that touches a monitor names it by its stable ID or its alias.
The tool never picks a monitor by screen position or by its current input.

## Commands

```text
monitor-automation list
monitor-automation get <monitor>
monitor-automation set <monitor> <input>
monitor-automation probe <monitor>
monitor-automation alias list
monitor-automation alias set <monitor-id> <alias>
monitor-automation alias remove <alias>
```

`--help` describes the commands, and after a command that one.

Output is made for reading in a terminal. For scripts, add `--porcelain`
before or after the command; see [Script output](#script-output).

Monitors are shown by their alias, or by their stable ID when they have none.

### list

Prints a table of the connected monitors:

```text
MONITOR  MODEL        CONNECTION   INPUTS
Desk     Example 27Q  DisplayPort  displayport-1 (current), hdmi-1, usb-c
TV       Example TV   HDMI         not in use by Windows
```

`INPUTS` lists the names `set` accepts for the monitor. `list` reads each
monitor's current input and marks it `(current)`; when that read fails, the
mark is left out. A monitor whose input can't be switched shows why instead:

- `not in use by Windows`: the display is plugged in, but Windows isn't
  using it.
- `duplicated by Windows`: the display shows the same picture as another.
- `Windows can't tell which connection is its own`: Windows gives several
  DDC/CI connections for the display without saying which is its own.
- `doesn't respond to DDC/CI`: the monitor doesn't answer; see
  [Monitor support](monitor-support.md#which-monitors-work).
- `no input list`: the monitor doesn't report its inputs and no profile
  names them.
- A plain sentence for any other failure. `probe` and `list --porcelain`
  give the error the system reported.

The two notes about Windows never appear on macOS, nor does the one about
several connections.

### get

Reads the current input (VCP code `0x60`):

```text
Desk: displayport-1
```

When `get` or `set` fails, stderr says why in a plain sentence, then gives
the error the system reported after `Details:`. On a display that Windows isn't
using, or one it duplicates, both fail and say so.

### set

Switches the monitor to an input. The input must be one that `list` shows
for that monitor, by name: a standard name such as `hdmi-1` or
`displayport-1`, a code name such as `input-0x1b`, or a name a profile gives,
such as `usb-c`. See [Monitor support](monitor-support.md#input-names).

```text
monitor-automation set desk displayport-1
Desk: switched to displayport-1
```

Switching away from the input your computer uses can stop DDC/CI from
reaching the monitor. Keep the monitor's own buttons in reach to switch back.

### probe

Reads the monitor's identity, its capabilities string, and its current input
without changing anything. Use it to write a monitor profile; see
[Monitor support](monitor-support.md#write-a-profile-entry).

It prints one `field: value` line per field:

```text
monitor:      XEX-EXAMPLE-27Q-0001
manufacturer: XEX
product:      0x27A1
model:        Example 27Q
connection:   DisplayPort
reported:     0x0F, 0x11, 0x1B
current:      0x0F
input-source: 0x010f
maximum:      0x001b
inputs:       displayport-1, hdmi-1, usb-c
capabilities: (prot(monitor)type(lcd)model(Example 27Q)vcp(10 60(0f 11 1b)))
```

`reported` lists the input values from the capabilities string, `current` is
the current input value, and `input-source` and `maximum` are the raw VCP
`0x60` reply. The identity fields (`monitor` to `connection`) are always
printed. When the capabilities can't be read, `capabilities` gives the
reason in place of `reported`, `inputs` and the string; when the current
input can't be read, `current` gives the reason in place of `current`,
`input-source` and `maximum`. The errors the system reported go to stderr, and
the exit status is `1`.

Stable IDs and `probe` output can contain serial numbers. Check them before
you share logs or bug reports.

### alias

`alias set` gives the monitor with that stable ID an alias, replacing its
earlier one. `alias remove` removes an alias, and `alias list` prints a
table of the aliases and their stable IDs. `list` shows the stable ID of a
monitor that has no alias yet. See [Configuration](configuration.md#format) for
what an alias may be.

Commands match an alias ignoring case, so `desk` selects the monitor named
`Desk`. Quote an alias that contains spaces.

```text
monitor-automation alias set XEX-EXAMPLE-27Q-0001 "Living room"
monitor-automation get "living room"
monitor-automation alias remove "Living room"
```

## Script output

With `--porcelain`, every command prints the stable format below, one
tab-separated line per item. Use it in scripts: the readable output may
change between versions. Errors and exit status are the same in both
formats.

```text
monitor-automation --porcelain list
monitor-automation get desk --porcelain
```

- `list`: one line per connected monitor: its alias, or its stable ID when
  it has no alias, followed by these fields:
  - `model`: the model name.
  - `inputs`: the input names the monitor offers, comma-separated; `-` when
    it offers none; or `error:<message>` when its capabilities could not be
    read. The message is a plain sentence, such as the one for a display that
    doesn't respond to DDC/CI; `list` also prints it on stderr, followed by
    the error the system reported.
  - `ddc`: `available`; `not-in-use` for a display that is plugged in but
    that Windows isn't using; `duplicated` for a display that shows the same
    picture as another; `ambiguous` for a display that Windows gives several
    DDC/CI connections for without saying which is its own; or
    `error:<message>` when DDC/CI does not work for the monitor. Not-in-use,
    duplicated, and ambiguous displays have `inputs=-`.
  - `connection`: how the display is connected, such as `DisplayPort`, or
    else the system's name for the display.
- `get`: the stable ID, the input name, and the raw value.
- `set`: the monitor as given on the command line, and `input=<input>`.
- `probe`: the stable ID, then `manufacturer`, `product`, `model`,
  `connection`, `reported`, `current`, `input-source`, `maximum`, `inputs`
  and `capabilities` as `key=value` fields. Lists are comma-separated
  without spaces. A failed read shows as `capabilities=error:<message>` or
  `current=error:<message>`, in place of the fields it replaces.
- `alias list`: one line per alias, with its stable ID.
- `alias set` and `alias remove` print nothing.

## Exit status

- `0`: the command succeeded.
- `1`: an operation failed, such as reading the configuration, finding
  monitors, a DDC/CI read or write, or writing output.
- `2`: the arguments or the request were invalid. This includes an unknown,
  ambiguous, or disconnected monitor, a monitor without input switching, and
  an input the monitor does not offer.

If your monitor profiles file has an error, the commands print a warning and
use the built-in profiles.
