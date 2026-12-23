# Architecture

One Rust package builds both programs from a shared library. Portable code
holds the monitor rules; operating-system code sits behind platform modules,
one set for Windows and one for macOS on Apple Silicon.

## Shared core

These modules contain no platform code and serve both programs:

- `identity`: stable monitor IDs, built from the EDID manufacturer ID,
  model name or product code, and serial number.
- `monitor`: a connected monitor and the DDC/CI calls to it. Backends provide
  it, and tests put a simulated one in its place.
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
- `protection`: OLED protection. `policy` decides which apps may keep the
  screen on, `displays` which settings each display follows, `guard` when the
  screen goes black, turns off and wakes, and `protector` runs the guard on a
  timer. They see the computer only through the `System` trait, so tests run
  them on a simulated one with its own clock. Displays go by their source name
  there; the coordinator tells the guard which monitor each one shows, from the
  worker's last listing. The guard also keeps the computer awake when the user
  wants it, since it does so itself for an app behind displays that are off, and
  a system takes one answer from the two.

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

`backend::macos` finds the display service each external display has in the
I/O registry, reads the EDID from it, and matches it to macOS's own display
list. macOS has no DDC/CI calls and no public way to a display's I2C bus on
Apple Silicon, so the module calls private IOKit functions for it; those are
declared in `backend::macos::ffi` alone, and a macOS update could break them.
`backend::ddcci` implements the protocol over that bus (framing, checksums, and
retries) without platform code, so tests run it against a simulated display.
Displays without a display service, such as a built-in screen, are listed as
not responding.

## Tray app

The tray app has three layers.

**Worker.** One long-lived thread owns monitor enumeration and the DDC/CI
handles, which never leave it. It takes plain commands (refresh, set an input,
reload the configuration, stop) over a channel and sends back plain results,
then wakes the UI. Commands run in the order they were sent; only refreshes
made stale by a newer one are dropped. After a switch it reads the input until
the monitor reports the new one or three seconds passed. A command that panics
is reported as an error result, and the worker carries on. It reads
capabilities once per monitor per run, retries a failed read on the next
refresh, and checks for stop between monitors. It never polls.

**Coordinator.** `tray::coordinator` and the modules beside it hold the state,
with no UI toolkit or platform code: the popup state, the Settings model and
its save transaction, shortcut registration, startup, and what OLED protection
is set to. Every listing of the monitors has a generation number, and every
monitor has an operation number that each refresh and click increases. A result
counts only when both numbers still match, so a late read never overwrites a
newer click.

**Presentation and platform.** `tray::ui` draws the popup and Settings with
[CPUI](https://crates.io/crates/cpui), a Rust UI library that renders on the
CPU. CPUI owns the event loop and the windows. `tray::ui::theme` holds the
Windows 11 and the macOS look: how the views arrange their parts, the system
font, colors that follow the system accent, and light and dark palettes.
`tray::wording` holds the words that name the system or its keys.
`tray::runtime` ties the native parts to the coordinator: it takes plain events
from a queue that wakes CPUI, and knows the icon, the hotkeys, and the startup
entry only as traits.

`tray::windows` and `tray::macos` hold those native parts: the icon, global
hotkeys, shortcut capture, the startup entry, the single-instance guard, and
the popup window's placement beside the icon. On Windows a hidden window's
procedure queues the events; on macOS an Objective-C observer does, and a
Carbon event handler for the hotkeys. No panic or error leaves any of them. On
macOS the app is an accessory without a Dock icon, and gives the focus back to
the app used before once none of its windows has it.

`tray::macos::protection` and `tray::windows::protection` implement `System`:
the idle time, the apps that keep the screen on, a black window over each
display to darken, and turning the displays off. macOS lists the power
assertions of every process, which name the app and tell who plays sound.
Windows says only that some app asked, so `protection::policy` infers which
from what is full screen, sounds and runs. macOS has no public call to turn
displays off or to hide the cursor over another app, so the module runs `pmset`
and calls private functions that it can do without. The guard ticks every 5
seconds while the screen is on, and every 100 ms while it is dimmed or black,
to wake at once.

CPUI calls stay inside `tray::ui`. CPUI is young and allows breaking changes
in minor releases, so the version is pinned exactly and an upgrade touches
only that module.

## Screenshots

The images in `docs/images/` come from an example that renders the popup and
Settings offscreen with CPUI's test harness, from fictional monitors, in the
look of the system it runs on. After a UI change, regenerate them on Windows:

```text
cargo run --example screenshots -- docs/images
```

and on macOS:

```text
cargo run --example screenshots -- docs/images/macos
```

## Releases

To release a version, raise `version` in `Cargo.toml`, wait for CI to pass on
`main`, and push an annotated tag `v<version>`, whose text becomes the text of
the release. `.github/workflows/release.yml` then builds the programs for both
systems and publishes a GitHub release with:

- the Windows installer, which `release/windows-installer.nsi` describes, and an
  archive with the same files. NSIS makes the installer, since its licence is
  among those the project accepts;
- the macOS app in an archive. `release/macos-app.sh` builds the bundle, with an
  icon that `examples/macos_icon.rs` draws. It isn't notarized, which would need
  an Apple Developer ID;
- the hashes of these files in `SHA256SUMS`.

Each download holds the licences of the packages the programs use, collected by
`release/third-party-notices.sh`. The workflow installs, updates and uninstalls
with the installer before it publishes, but runs no other tests. A change to the
workflow, `about.toml` or the files in `release/`, or starting the workflow by
hand, makes the same files as workflow artifacts and publishes nothing, which
shows a problem before the tag does.

## Checks

CI runs on Windows and macOS: formatting, all tests, Clippy with warnings
denied, a release build, and `cargo deny check` against the license policy in
`deny.toml`; on macOS it also builds the app bundle. Tests use synthetic
monitor data only and do not launch the tray app.
