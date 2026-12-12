# Architecture

One Rust package builds both programs from a shared library. Portable code
holds the monitor rules; operating-system code sits behind platform modules,
so a second platform replaces those modules and keeps the rest.

## Shared core

These modules contain no platform code and serve both programs:

- `identity`: stable monitor IDs, built from the EDID manufacturer ID,
  model name or product code, and serial number.
- `capabilities`: reads the input list from an MCCS capabilities string.
- `input`: input values with their names and labels.
- `profile`: monitor profiles, built in and from the user's file.
- `config` and `shortcut`: the version 2 configuration file and the shortcut
  syntax.
- `app`: `MonitorService` resolves a monitor by stable ID or alias, works out
  its inputs from capabilities and profile, and reads, writes, and probes
  VCP `0x60`. It also caches each monitor's capabilities, because reading
  them is slow.
- `cli`: the command-line tool, on top of `MonitorService`.

`backend::windows` finds monitors through the Windows display topology and
the physical-monitor API, and talks DDC/CI through Windows calls. No other
monitor software is needed. It also reports displays that are connected but
on no active path; they get the same stable ID as when they are in use, but
no DDC/CI handle. If Windows can't list those, the displays in use are still
listed, and the problem goes to stderr from the command line and to the log
from the tray app. Displays that Windows duplicates share one GDI monitor,
and Windows doesn't say which of its physical monitors belongs to which
display, so they are listed without a DDC/CI handle rather than paired by
guess. The same goes for a display whose GDI monitor has several physical
monitors.

## Tray app

The tray app has three layers.

**Worker.** One long-lived thread owns monitor enumeration and the DDC/CI
handles, which never leave it. It takes plain commands (refresh, set an
input, reload the configuration, stop) over a channel and sends back plain
results, then wakes the UI. Commands run in the order they were sent; only
refreshes made stale by a newer one are dropped. A command that panics is
reported as an error result, and the worker carries on. It reads
capabilities once per monitor per run, retries a failed read on the next
refresh, and checks for stop between monitors. It never polls.

**Coordinator.** `tray::coordinator` and the modules beside it hold the
state, with no UI toolkit or platform code: the popup state, the Settings
model and its save transaction, shortcut registration, and startup. Every
popup opening has a generation number, and every monitor has an operation
number that each refresh and click increases. A result counts only when both
numbers still match, so a late read never overwrites a newer click.

**Presentation and platform.** `tray::ui` draws the popup and Settings with
[CPUI](https://crates.io/crates/cpui), a Rust UI library that renders on the
CPU. CPUI owns the event loop and the windows. `tray::ui::theme` holds the
Windows 11 look: the system font, colors that follow the system accent, and
light and dark palettes. `tray::windows` holds the native parts: the
notification-area icon, global hotkeys, shortcut capture, the startup entry,
the single-instance guard, and popup placement beside the icon. Its hidden
window queues events and wakes CPUI, and no panic or error leaves its window
procedure.

CPUI calls stay inside `tray::ui`. CPUI is young and allows breaking changes
in minor releases, so the version is pinned exactly and an upgrade touches
only that module.

## Screenshots

The images in `docs/images/` come from an example that renders the popup and
Settings offscreen with CPUI's test harness, from fictional monitors. After a
UI change, regenerate them on Windows:

```text
cargo run --example screenshots -- docs/images
```

## Checks

CI runs on Windows: formatting, all tests, Clippy with warnings denied, a
release build, and `cargo deny check licenses bans sources` against the
license policy in `deny.toml`. Tests use synthetic monitor data only and do
not launch the tray app.
