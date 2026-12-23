# Installation and startup

On Windows, download the prebuilt programs from GitHub Releases, or build
them from source. Either way, you put both programs in one folder and start
the tray app from there. On a Mac, build the app from source; see
[macOS](#macos), which covers everything that differs there.

## Requirements

- 64-bit Windows, or a Mac with Apple Silicon and macOS 13 or later.
- A monitor and connection that support DDC/CI. Some monitors ship with
  DDC/CI turned off in their on-screen menu, and some docks and adapters
  don't pass it through.

## Download

1. Open the [latest release](https://github.com/liubsp/monitor-automation/releases/latest)
   and download `monitor-automation-<version>-windows-x64.zip`.
2. Create a folder where the programs can stay, such as
   `%LOCALAPPDATA%\Programs\Monitor Automation\`.
3. Extract the archive into that folder. In File Explorer, right-click the
   archive, choose **Extract All**, and enter the folder's path. The folder
   then holds `monitor-automation-tray.exe`, the tray app,
   `monitor-automation.exe`, the command-line tool, `LICENSE`, and
   `THIRD-PARTY-NOTICES.txt`, the licences of the open-source packages the
   programs include.
4. [Add the folder to your `Path`](#add-the-folder-to-your-path).

To check that the download is intact, also download the `.sha256` file from
the release. It holds the archive's SHA-256 hash; compare it with the hash
any checksum tool computes for the archive you downloaded.

The programs aren't signed, so the first time you start the tray app,
Windows SmartScreen may say "Windows protected your PC" and name an unknown
publisher. Choose **More info**, then **Run anyway**. Windows asks once per
downloaded file.

## Build from source

You need:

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
`Path`. Then get the source and build it:

```text
git clone https://github.com/liubsp/monitor-automation.git
cd monitor-automation
cargo build --release --locked
```

This builds `monitor-automation-tray.exe` and `monitor-automation.exe` in
`target\release\`. Both programs are in one package, so the command-line tool
also needs Rust 1.89 and compiles the CPUI user-interface library, even
though it never uses it. Splitting the package into a workspace would remove
both costs.

Each program is a single executable with no other files. Create a folder
such as `%LOCALAPPDATA%\Programs\Monitor Automation\`, copy both executables
into it, and [add it to your `Path`](#add-the-folder-to-your-path).

Instead, you can run this in the source folder:

```text
cargo install --path . --locked
```

It builds both programs and copies them into Cargo's binary directory. The
rustup installer already added that directory to your `Path`, so no `Path`
change is needed.

## Add the folder to your Path

Adding the folder to your `Path` lets `monitor-automation` work in any
terminal. Open Start, search for "Edit environment variables for your
account", and open it. Under the user variables, select `Path`, choose
**Edit**, then **New**, and enter the folder's full path. Choose **OK** in
both windows.

Terminals that were already open keep the old `Path`. Open a new one to use
`monitor-automation`.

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
app, listed as **Monitor Automation**. You can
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
2. Replace the programs in your install folder:
   - From a download: download the new archive and extract it into the
     install folder, replacing the files that are there.
   - From source: in the source folder, run `git pull` and
     `cargo build --release --locked`, then copy both executables from
     `target\release\` over the ones in your install folder. If you
     installed with `cargo install`, run it again instead.
3. Start `monitor-automation-tray.exe` again.

The startup entry still points at the same path, and your aliases, shortcuts,
and profiles stay as they are.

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

## macOS

There is no prebuilt download for macOS: the project has no Apple Developer
ID to sign and notarize one with. The app you build is signed for your own
Mac only.

### Build and install

You need Rust 1.89 or later from [rustup.rs](https://rustup.rs/) and Xcode's
command-line tools, which `xcode-select --install` installs. Get the source as
[above](#build-from-source), then run this in its folder:

```text
sh release/macos-app.sh ~/Applications
```

It builds `Monitor Automation.app` into the folder you name. Open the app from
there. Its icon appears in the menu bar; the app has no Dock icon. If the menu
bar is full, macOS hides icons that don't fit, on Macs with a notch behind it:
quit another menu-bar app to make room. Opening the app again while it runs
opens its popup.

The app needs no permission in System Settings.

### Command line

The bundle also holds the command-line tool. Link it into a folder on your
`PATH`, for example:

```text
sudo mkdir -p /usr/local/bin
sudo ln -s ~/Applications/"Monitor Automation.app"/Contents/MacOS/monitor-automation /usr/local/bin/
```

### Start at login

Turn on **Start at login** in Settings. macOS then lists the app under
**System Settings > General > Login Items**. If you turn it off there, Settings
in the app says that macOS keeps it from starting, and only System Settings can
allow it again. The switch needs the app bundle: a program started from
`target/release` can't be a login item.

### Update and uninstall

To update, choose **Quit Monitor Automation** in the popup, run `git pull` and
the build command again, and open the app.

To uninstall, turn off **Start at login**, choose **Quit Monitor Automation**,
and delete the app and the link to the command-line tool. Your aliases,
shortcuts, and profiles are in `~/Library/Application Support/monitor-automation`; delete that folder
to remove them as well.

## Older configuration files

The current configuration format is version 2. The programs refuse the
older alias-only file; see
[Configuration](configuration.md#version-2-and-older-files) for how to move
from it.
