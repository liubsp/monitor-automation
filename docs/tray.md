# Tray app

The tray app runs in the background with an icon in the notification area on
Windows, where it is `monitor-automation-tray.exe`, or in the menu bar on
macOS, where it is `Monitor Automation.app`. It has no main window. Windows may
first place the icon in the hidden-icons overflow; drag it onto the taskbar to
keep it in view.

The app works the same on both systems and takes the look of the one it runs
on, with its light or dark mode and accent color. Where this page names Windows
settings or keys, [On macOS](#on-macos) has what differs there.

## Popup

Left-click or right-click the icon to open the popup. To use the keyboard,
press Win+B to focus the notification area, move to the icon, and press
Enter or Space; the first input then has the focus. Click the icon again,
press Escape, or click anywhere else to close the popup.

The popup has one section per connected monitor:

- The title is the monitor's alias, or its stable ID when it has no alias.
  Below it is the model name.
- One row per input the monitor offers, in the order the monitor reports
  them. A row shows the active shortcut for that input, if one is set.
- A monitor that does not answer DDC/CI, or does not report any inputs,
  shows a short notice instead of rows. When the cause is an error from the
  system, the error follows in smaller text.
- A display that Windows duplicates says that its input can't be switched
  while it does.
- A display that is plugged in but that Windows isn't using, such as the
  second screen in "PC screen only" mode, comes last and greyed out, with a
  link to **Display settings**, where you can turn it on. It has no rows.

**Settings** opens the Settings window. **Exit** ends the app.

### Current input

Every time the popup opens, and whenever the system reports a display change
while it is shown, the app looks for added or removed monitors and reads each
monitor's current input again. Until that read returns, no row is
marked. When it returns, the current input gets a marker: a bar beside it on
Windows, a filled circle around its icon on macOS. If a read fails, the
section shows the error and no marker.

Clicking an input clears the marker, switches the monitor, and reads the
input back at once. The marker goes to the input the monitor reports at that
moment. A monitor that finds no signal on the new input may later switch
itself elsewhere; the popup shows that the next time it opens. The popup
stays open, so you can switch several monitors in one go.

Every input the monitor reports can be clicked, whether or not a signal is
present; see [Monitor support](monitor-support.md#which-monitors-work).

The app talks to monitors only when it starts, when the popup or Settings
opens, and when it switches an input. It does not poll in the background.

## Settings

Settings opens centred on the monitor with the tray icon. Choosing Settings
while it is open brings it to the front where it is.

Settings has one section per connected monitor, with:

- **Alias**: a short name shown instead of the stable ID, in the popup and on
  the command line, such as `Desk` or `Living room`. A monitor has at most
  one alias. If a name can't be used, for example because another monitor
  already has it, Save says why on that row and keeps your edits.
- **Shortcut** rows, one per input. Select the pencil to record a shortcut
  and the cross to clear it.

A display that Windows isn't using has an alias field but no shortcut rows,
since its inputs can't be read. Shortcuts saved for it earlier are kept.

**Save** checks every alias and shortcut, writes the configuration file, and
then registers the shortcuts. **Cancel** closes the window and drops unsaved
changes. If a save fails, the earlier configuration and shortcuts stay in
effect.

**Start with Windows** takes effect as soon as you switch it; see
[Installation and startup](installation.md#start-with-windows).

### Shortcuts

A shortcut is one or more of Ctrl, Alt, Shift, and Win, plus a letter, a
digit, or a function key from F1 to F24. F12 is not allowed, because Windows
reserves it for debuggers. Examples: `Ctrl+Alt+1`, `Win+Shift+H`, `Win+F13`.

While a shortcut row is recording:

- pressing modifiers alone does nothing;
- Escape stops recording and keeps the old shortcut;
- Backspace or Delete clears the shortcut.

Two inputs cannot share a shortcut. If another program already holds a
shortcut, the row shows the conflict and the other shortcuts still work.

Pressing a shortcut switches its monitor to its input, whether the popup is
open or not. A shortcut belongs to the monitor's stable ID, so renaming the
alias does not break it. The shortcuts of a display that Windows isn't using
or duplicates stay registered, but pressing one changes nothing while that
lasts; its section in the popup says why.

## On macOS

- Click the menu-bar icon with either button to open the popup. To use the
  keyboard, press Control-F8 to move to the menu-bar icons.
- **Quit Monitor Automation** ends the app, and **Start at login** starts it
  when you log in; see [Installation](installation.md#start-at-login).
- Shortcuts show as ⌃, ⌥, ⇧, and ⌘ for Ctrl, Alt, Shift, and Win. The
  configuration file keeps the names `Ctrl`, `Alt`, `Shift`, and `Win`, so it
  works on both systems.
- Function keys go up to F20; Macs have no F21 to F24. F12 is left out as on
  Windows.
- A shortcut with a letter belongs to the key that types it in the current
  keyboard layout. After you change the layout, save Settings or restart the
  app to move the shortcuts along.
- Command-W closes Settings.
- The built-in screen of a MacBook is listed without inputs, since it has no
  DDC/CI. Only displays that macOS uses, or that answer on their connection,
  are listed, so none is marked as not in use or duplicated.

## Problems

- If the configuration file cannot be read, Settings opens with the error, no
  shortcuts are active, and the popup shows no aliases. Saving from Settings
  first copies the old file to a backup, `config.ron.bak` by default. See
  [Configuration](configuration.md).
- If your monitor profiles file has an error, Settings shows it and the app
  uses the built-in profiles. See
  [Monitor support](monitor-support.md#your-own-profiles).
- One monitor's error never hides the others.
- If the system can't list the displays at all, the popup says "Couldn't read
  the connected displays." with the system's error below it.

To log what the tray app does, set the environment variable
`MONITOR_AUTOMATION_TRAY_LOG` to a file path before starting it. The app
appends lines to that file. Without the variable, it logs nothing.

## Exit

**Exit** removes the icon, releases the shortcuts, waits for any monitor
command in progress to finish, and ends the process.
It does not change **Start with Windows**. Closing the popup or the Settings
window leaves the app running.
