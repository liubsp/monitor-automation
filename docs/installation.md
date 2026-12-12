# Installation and startup

There are no prebuilt downloads yet. You build both programs from source,
copy them into one folder, and start the tray app from there.

## Requirements

To run the programs:

- Windows. The tray app and the monitor commands run only on Windows; macOS
  is [planned](macos.md).
- A monitor and connection that support DDC/CI. Some monitors ship with
  DDC/CI turned off in their on-screen menu, and some docks and adapters
  don't pass it through.

To build them:

- [Git](https://git-scm.com/downloads), to get the source.
- Rust 1.89 or later, installed with rustup. Download and run
  `rustup-init.exe` from [rustup.rs](https://rustup.rs/).
- The Microsoft C++ build tools, which Rust on Windows needs to link
  programs. When they are missing, `rustup-init.exe` offers to install them
  through the Visual Studio installer; accept it. If you install them
  yourself, for example as Visual Studio Build Tools, choose the "Desktop
  development with C++" workload, which includes the MSVC compiler and the
  Windows SDK.

Open a new terminal after rustup finishes, so that `cargo` is on your
`Path`.

## Get the source

```text
git clone https://github.com/liubsp/monitor-automation.git
cd monitor-automation
```

## Build

```text
cargo build --release --locked
```

This builds two programs in `target/release/`:

- `monitor-automation-tray.exe`, the tray app. It opens no console window.
- `monitor-automation.exe`, the command-line tool.

Both programs are in one package, so the command-line tool also needs Rust
1.89 and compiles the CPUI user-interface library, even though it never uses
it. Splitting the package into a workspace would remove both costs.

## Install

Each program is a single executable with no other files.

1. Create a folder where the programs can stay, such as
   `%LOCALAPPDATA%\Programs\Monitor Automation\`.
2. Copy `monitor-automation-tray.exe` and `monitor-automation.exe` from
   `target\release\` into it.
3. Add the folder to your `Path`, so that `monitor-automation` works in any
   terminal. Open Start, search for "Edit environment variables for your
   account", and open it. Under the user variables, select `Path`, choose
   **Edit**, then **New**, and enter the folder's full path. Choose **OK** in
   both windows.

Terminals that were already open keep the old `Path`. Open a new one to use
`monitor-automation`.

Instead of steps 1 to 3, you can run this in the source folder:

```text
cargo install --path . --locked
```

It builds both programs and copies them into Cargo's binary directory. The
rustup installer already added that directory to your `Path`, so no `Path`
change is needed.

The tray app's startup entry points at the tray executable wherever it is,
so decide on the folder before you turn on
[Start with Windows](#start-with-windows).

## First start

Start `monitor-automation-tray.exe` from its folder, for example by
double-clicking it in File Explorer. Its icon appears in the notification
area of the taskbar.

Windows may put a new icon in the overflow menu, behind the up arrow. To keep
it visible, open Windows Settings, go to **Personalization**, then
**Taskbar**, expand **Other system tray icons**, and turn on the entry for the
app. Windows lists it by its file name, `monitor-automation-tray.exe`. You can
also drag the icon from the overflow menu onto the taskbar.

Click the icon to open the popup. It lists each monitor with its inputs; see
[Tray app](tray.md).

Check the command-line tool in a new terminal:

```text
monitor-automation list
```

It prints a table of the connected monitors, with the inputs you can switch
to and the current one marked `(current)`. When a monitor's input can't be
switched, the table says why in place of its inputs; see
[Command line](cli.md#list) and
[Monitor support](monitor-support.md#which-monitors-work).

Only one copy of the tray app runs per sign-in session. Starting it again
while it runs opens the running copy's popup, and shows its tray icon again
if the icon is missing, as can happen when Windows was not ready for it at
sign-in.

## Start with Windows

Turn on **Start with Windows** in Settings. The tray app then adds a
`Monitor Automation` value under
`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`, which
starts the executable at its current path when you sign in. It reads the
value back before it shows the switch as on.

If you move the executable after that, Settings reports that Windows starts
a copy from another folder. Start the executable from its new place and turn
the switch on, which replaces the old command. Turning the switch off
removes the value only when it starts this app. If the value holds some
other command, Settings says so, and only turning the switch on replaces it.

## Update

1. Choose **Exit** in the popup.
2. In the source folder, get the new source and build it:

   ```text
   git pull
   cargo build --release --locked
   ```

3. Copy both executables from `target\release\` over the ones in your
   install folder.
4. Start `monitor-automation-tray.exe` again.

The startup entry still points at the same path, and your aliases, shortcuts,
and profiles stay as they are. If you installed with `cargo install`, run it
again after you exit the tray app instead of steps 2 and 3.

## Uninstall

1. Open Settings from the popup and turn off **Start with Windows**, so that
   the app removes its startup value. If the switch is already off but
   Settings says Windows starts a copy from another folder, turn it on and
   then off: turning it on replaces the old entry, and turning it off removes
   it.
2. Choose **Exit** in the popup.
3. Delete the install folder. If you used `cargo install`, run
   `cargo uninstall monitor-automation` instead.
4. Remove the folder from your `Path` in "Edit environment variables for
   your account".
5. To remove your aliases, shortcuts, and profiles as well, delete
   `%APPDATA%\monitor-automation`. Its `config` folder holds `config.ron`,
   any `config.ron.bak` backup, and your own `profiles.ron`. If you set
   `MONITOR_AUTOMATION_CONFIG`, these files are beside the file it names
   instead; see [Configuration](configuration.md#location).

If you deleted the executable before turning off Start with Windows, the
`Monitor Automation` value stays under the Run key above, and Windows tries
to start a program that no longer exists at each sign-in. Remove the value in
Registry Editor, or turn the app off under **Startup apps** in Windows
Settings.

## Older configuration files

The current configuration format is version 2. The programs refuse the
older alias-only file; see
[Configuration](configuration.md#version-2-and-older-files) for how to move
from it.
