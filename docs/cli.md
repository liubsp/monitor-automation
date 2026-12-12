# Command line

`monitor-automation.exe` reads and switches monitor inputs from a terminal or
a script. It shares its configuration and monitor profiles with the tray app.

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

Output is one tab-separated line per item, made for scripts.

### list

Prints one line per connected monitor: its alias, or its stable ID when it
has no alias, followed by these fields:

- `model`: the model name.
- `inputs`: the input names the monitor offers, comma-separated; `-` when
  it offers none; or `error:<message>` when its capabilities could not be
  read. The message is a plain sentence, such as the one for a display that
  doesn't respond to DDC/CI; `list` also prints it on stderr, followed by
  the error Windows reported.
- `ddc`: `available`; `not-in-use` for a display that is plugged in but that
  Windows isn't using; `duplicated` for a display that shows the same picture
  as another; `ambiguous` for a display that Windows gives several DDC/CI
  connections for without saying which is its own; or `error:<message>` when
  DDC/CI does not work for the monitor. Not-in-use, duplicated, and
  ambiguous displays have `inputs=-`.
- `connection`: the Windows display name.

### get

Reads the current input (VCP code `0x60`) and prints the stable ID, the
input name, and the raw value.

When `get` or `set` fails, stderr says why in a plain sentence, then gives
the error Windows reported after `Details:`. On a display that Windows isn't
using, or one it duplicates, both fail and say so.

### set

Switches the monitor to an input. The input must be one that `list` shows
for that monitor, by name: a standard name such as `hdmi-1` or
`displayport-1`, a code name such as `input-0x1b`, or a name a profile gives,
such as `usb-c`. See [Monitor support](monitor-support.md#input-names).

```text
monitor-automation set desk displayport-1
```

Switching away from the input your computer uses can stop DDC/CI from
reaching the monitor. Keep the monitor's own buttons in reach to switch back.

### probe

Reads the monitor's identity, its capabilities string, and its current input
without changing anything. Use it to write a monitor profile; see
[Monitor support](monitor-support.md#write-a-profile-entry).

The identity fields (`manufacturer`, `product`, `model` and `connection`)
are always printed. When the capabilities can't be read, the line has
`capabilities=error:<message>` in place of `reported`, `inputs` and
`capabilities`; when the current input can't be read, it has
`current=error:<message>` in place of `current`, `input-source` and
`maximum`. The errors Windows reported go to stderr, and the exit status
is `1`.

Stable IDs and `probe` output can contain serial numbers. Check them before
you share logs or bug reports.

### alias

`alias set` gives the monitor with that stable ID an alias, replacing its
earlier one. `alias remove` removes an alias, and `alias list` prints each
alias with its stable ID. See [Configuration](configuration.md) for what an
alias may be.

Commands match an alias ignoring case, so `desk` selects the monitor named
`Desk`. Quote an alias that contains spaces.

```text
monitor-automation alias set XEX-EXAMPLE-27Q-0001 "Living room"
monitor-automation get "living room"
monitor-automation alias remove "Living room"
```

## Exit status

- `0`: the command succeeded.
- `1`: an operation failed, such as reading the configuration, finding
  monitors, a DDC/CI read or write, or writing output.
- `2`: the arguments or the request were invalid. This includes an unknown,
  ambiguous, or disconnected monitor, a monitor without input switching, and
  an input the monitor does not offer.

If your monitor profiles file has an error, the commands print a warning and
use the built-in profiles.
