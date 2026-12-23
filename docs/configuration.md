# Configuration

The tray app and the command line share one configuration file, `config.ron`.
It holds each monitor's alias and shortcuts, and OLED protection. Settings and the `alias`
commands write it; you rarely need to edit it by hand.

## Location

By default the file is `%APPDATA%\monitor-automation\config\config.ron` on
Windows and `~/Library/Application Support/monitor-automation/config.ron` on
macOS. The same folder holds `config.ron.bak`, when the tray app has made a backup, and
your own `profiles.ron`, if you write one (see
[Monitor support](monitor-support.md#your-own-profiles)).

To use another file, set `MONITOR_AUTOMATION_CONFIG` to its path. The backup
and `profiles.ron` move with it, since both sit beside the configuration
file. The backup is always the configuration file's name with `.bak`
added. An empty value counts as unset. This is useful to try the tools
without touching your real settings. On macOS, `open --env` passes it to the
app: `open --env MONITOR_AUTOMATION_CONFIG=<path> <app>`.

Quit the app first: one that already runs keeps its file. Beside the
configuration, the macOS app keeps an empty `tray.lock` that stops a second
copy from starting.

The format is the same on both systems, so you can copy the file between them.
The rules for apps don't carry over, since each system names apps in its own
way. The aliases and shortcuts of a monitor that reports no serial number don't carry
over, since its stable ID then differs between the systems.

A missing file counts as an empty configuration.

## Format

The file is [RON](https://github.com/ron-rs/ron). For example:

```text
(
    version: 2,
    monitors: {
        "XEX-EXAMPLE-27Q-0001": (
            alias: Some("Desk"),
            shortcuts: {
                "displayport-1": "Ctrl+Alt+1",
                "usb-c": "Ctrl+Alt+2",
            },
        ),
    },
)
```

- `monitors` is keyed by stable monitor ID.
- `alias` is `Some("name")` or `None`: any name of up to 64 characters,
  such as `"Desk"` or `"Living room"`, without tabs, line breaks or leading
  or trailing spaces. Each monitor has at most one alias. No two aliases may
  differ only in case, and no alias may be a monitor's stable ID in any case,
  so the command line always knows which monitor a name means.
- `shortcuts` maps an input name to a shortcut. A shortcut stays with the
  stable ID, so renaming an alias does not affect it. No two entries may
  share a shortcut. See [Shortcuts](tray.md#shortcuts) for the syntax.

Once OLED protection is changed in Settings, the file also has a section for it:

```text
    protection: (
        enabled: true,
        black_after_seconds: Some(300),
        off_after_seconds: Some(1800),
        dimming: (seconds_before: Some(60), percent: 50),
        other_apps: WhenWatching,
        apps: {
            "com.example.meeting": (name: "Example Meeting", access: Allow),
        },
        monitors: {
            "XEX-EXAMPLE-32U-0002": Unprotected,
        },
    ),
```

- `black_after_seconds` and `off_after_seconds` are how long nobody uses the
  computer before the screen goes black and before the displays turn off:
  `Some` with at least 10 seconds, or `None` for never.
- `dimming` is how long before either the screen dims, or `None` for never, and
  by how much, from 5 to 90 percent. It is left out while it is as it comes:
  30 seconds and 35 percent.
- `other_apps` is `WhenWatching`, `Never` or `Always`: when an app without a
  rule may keep the screen on. See
  [OLED protection](tray.md#oled-protection).
- `apps` maps an app to `Allow` or `Block`. On macOS its key is the bundle
  identifier, or the name of a command-line tool; on Windows it is the
  program's file name in lower case, such as `player.exe`. `name` is only
  shown.
- `monitors` maps the stable ID of a monitor that differs from the others to
  `BlackAfterSeconds(600)`, with a time of at least 10 seconds, `OnlyOff` or
  `Unprotected`. It is left out while there is none. See
  [One monitor unlike the others](tray.md#one-monitor-unlike-the-others).

Writes go to a temporary file first and then replace `config.ron`, so a
failed write leaves the old file intact.

The tray app reads the file again each time Settings opens, so changes made
with the command line or by hand while it runs take effect then. If the file
changes while Settings is open, Save refuses to overwrite it and keeps your
edits; close and reopen Settings to see the changes, then make your edits
again.

If a shortcut names an input the monitor no longer offers, for example after
a profile renames it, Settings still lists it so that you can clear it.

## Version 2 and older files

Version 2 replaced the earlier file, which held only aliases and had no
`version` field. The tools do not read the old file. They report that it has
no version:

- The command line exits with that error for every command, including
  `alias`. Move the old file away, then set the aliases again with
  `alias set`.
- The tray app opens Settings with the error, and no shortcuts are active.
  Saving in Settings first copies the old file to its backup, by default
  `config.ron.bak`, and then writes a version 2 file.
