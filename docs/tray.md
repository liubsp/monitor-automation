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

**Settings** opens the Settings window. **Exit** ends the app. Above them is the
switch that [keeps the computer awake](#keep-the-computer-awake) and, while
[OLED protection](#oled-protection) is on, its section.

### Current input

Every time the popup opens, and whenever the system reports a display change
while the popup or Settings is open, the app looks for added or removed
monitors and reads each monitor's current input again. Until that read returns,
no row is marked. When it returns, the current input gets a marker: a bar
beside it on Windows, a filled circle around its icon on macOS. If a read
fails, the section shows the error and no marker.

Clicking an input clears the marker, switches the monitor, and reads the input
until the monitor reports the new one, for up to three seconds. The marker then
goes to the input it reported last. A monitor that finds no signal on the new
input may later switch itself elsewhere; the popup shows that the next time it
opens. The popup stays open, so you can switch several monitors in one go.

Every input the monitor reports can be clicked, whether or not a signal is
present; see [Monitor support](monitor-support.md#which-monitors-work).

The app talks to monitors only when it starts, when the popup or Settings
opens, when it switches an input, and when the displays change while one of
those windows is open or a monitor has an OLED protection setting of its own.
It does not poll in the background.

## Settings

Settings opens centred on the monitor with the tray icon. Choosing Settings
while it is open brings it to the front where it is.

Settings has one section per connected monitor, with:

- **Alias**: a short name shown instead of the stable ID, in the popup and on
  the command line, such as `Desk` or `Living room`. A monitor has at most
  one alias. If a name can't be used, for example because another monitor
  already has it, Save says why on that row and keeps your edits.
- **OLED protection**, while it is on: whether this monitor differs from the
  others; see [One monitor unlike the others](#one-monitor-unlike-the-others).
- **Shortcut** rows, one per input. Select the pencil to record a shortcut
  and the cross to clear it.

A display that Windows isn't using has an alias field but no shortcut rows,
since its inputs can't be read. Shortcuts saved for it earlier are kept.

**Save** checks every alias and shortcut, writes the configuration file, and
then registers the shortcuts. OLED protection, too, follows its settings only
once they are saved. **Cancel**, like closing the window, drops unsaved changes.
If a save fails, the earlier configuration and shortcuts stay in
effect.

**Start with Windows**, or **Start at login** on macOS, takes effect as soon as
you switch it, without **Save**; see the installation page for
[Windows](installation.md#start-with-windows) and
[macOS](installation.md#start-at-login).

### Shortcuts

A shortcut is one or more of Ctrl, Alt, Shift, and Win, plus a letter, a
digit, or a function key from F1 to F24. F12 is not allowed, because Windows
reserves it for debuggers. Examples: `Ctrl+Alt+1`, `Win+Shift+H`, `Win+F13`.

While a shortcut row is recording:

- pressing modifiers alone does nothing;
- Escape stops recording and keeps the old shortcut;
- Backspace or Delete clears the shortcut;
- switching to another app stops recording as well.

Two inputs cannot share a shortcut. If another program already holds a
shortcut, the row shows the conflict and the other shortcuts still work.

Pressing a shortcut switches its monitor to its input, whether the popup is
open or not. A shortcut belongs to the monitor's stable ID, so renaming the
alias does not break it. The shortcuts of a display that Windows isn't using
or duplicates stay registered, but pressing one changes nothing while that
lasts; its section in the popup says why.

## OLED protection

An OLED panel wears where the same picture stays for long. The system turns
the display off when nobody uses the computer, but any app can ask it not to,
and tools exist that do nothing else. OLED protection darkens the screen
anyway, except while you watch something.

To turn it on, open **Settings** from the popup, switch on **OLED protection**,
and choose **Save**. It works only while the app runs, so turn on **Start with
Windows** or **Start at login** as well.

Time counts as the system counts it: from the last key press, mouse movement or
click. Using a game controller counts too, which the system leaves out; on
Windows, only one that works like an Xbox controller. On macOS, a program that
moves the mouse to look like use doesn't count, but one that types or clicks
does, as when you control the Mac from another computer. Two things then
happen, each after a time of its own or never:

- **Show a black screen**, after 5 minutes unless you change it. Black pixels
  of an OLED are off, so the panel rests, but the display stays on and comes
  back at once. Any key, click or mouse movement brings it back, and the key
  press or click goes to no app. On Windows, the key also goes to the app in
  front when the black screen comes less than about 3 minutes after the last
  input, since Windows doesn't let another window take the keyboard before.
- **Turn the display off**, after 30 minutes unless you change it. This saves
  more power, and many OLED monitors only refresh their panel while off, but
  they take seconds to wake. For the display to turn off without a black
  screen before it, set the black screen to **Never**.

Before the first of the two, the screen dims as a warning. If you are still
reading, move the mouse or press a key: the screen brightens again, the time
starts anew, and the key or click works as usual. **Dim the screen first** sets
how long before that is, half a minute unless you change it, or turns it off.
If the screen goes dark in less than twice that time, it dims halfway through.
**How dark it dims** sets how much, 35% unless you change it; your choice shows
on the screen for two seconds.

The [configuration file](configuration.md#format) takes other times and other
shades than Settings offers. Settings then lists the ones set there, too.

Both apply to every connected display, unless you set one apart. A locked
computer's screen can't be covered, so it turns off at the time for the black
screen.

### One monitor unlike the others

Each monitor's own section in Settings has an **OLED protection** choice:

- **Same as above**: it follows the settings for all monitors.
- **Black after** a time of its own. If the displays turn off sooner, so does
  it.
- **Only turn off**: it shows no black screen, but turns off when the others do.
- **Not protected**: it stays on.

macOS and Windows turn all displays off together. So while a monitor that isn't
protected is connected, none turns off, and one set to only turn off stays on
as well. The others stay black instead, at the time for turning off if the
black screen is set to **Never**. That rests an OLED panel just as well but
doesn't let it refresh itself. Only a locked computer turns them all off.

Monitors that mirror each other show one picture, so if one of them is to go
black, all do.

Time counts for the whole computer: while you use one monitor, or an app may
keep the screen on, none goes dark. While one is black and another is on, your
next input still brings all of them back, but a key press goes to the app you
use, as only a click on the black screen is held back.

### Apps that keep the screen on

**What keeps the screen on** says which apps may:

- **Video, calls and games**: an app that asks the system to keep the screen on
  may, if it also plays sound or video or fills the screen. So may a game, or
  another app that plays sound, that fills the screen in front without asking.
  A tool that only keeps the computer awake is ignored.
- **Only apps allowed below**: a list of the apps that may.
- **All but apps blocked below**: any app that asks, as without OLED
  protection, but for a list of those that may not.

Below it, set an app to **Allow** or **Block**, whatever the rest does. The
list has the apps that asked to keep the screen on since the app started. **Add
an app** has the others that ran when Settings opened: on Windows those with a
window that isn't minimized, on macOS those in the Dock. The one you choose
there is allowed at first, or blocked with **All but apps blocked below**. An
allowed app keeps the screen on while it asks to, or while it fills the screen
in front, not for as long as it runs. Once an app stops, the time starts again
from there. What starts while the screen is black doesn't bring it back; your
next input does.

Windows tells only administrators which app asks. There, once some app asks, the
ones that fill the screen, or play sound in a window that isn't minimized,
count as asking, and so do those you allowed or blocked while they run. If music
in an open window then keeps the screen on, block the music player.

### In the popup

The popup says when the screen will go dark, or which app keeps it on, and
which it ignores. **Black screen now** darkens the screen until you next use
the computer, whatever keeps it on, but leaves alone the monitors set to only
turn off or not to be protected, unless there is no other. **Pause for an
hour** stops the protection for that long, or until the app restarts or you
choose **Resume protection**, which takes its place.

The computer itself sleeps when it would have before, unless you
[keep it awake](#keep-the-computer-awake). Downloads, music and
long tasks go on behind the black screen, and while an app asks to keep the
screen on, the computer stays awake behind a display that is off, too. If
something turns the displays on again while nobody uses the computer, the app
turns them off again, at most once a minute.

### If the screen goes dark at the wrong time, or never

The section in the popup says what the app waits for:

- **There is no such section**: the protection is off, or both times are
  **Never**. A change in Settings counts only after **Save**.
- **Kept on by** an app: if it shouldn't, set the app to **Block** in Settings.
- **An app keeps the screen on**, on Windows: some app asks, and Windows doesn't
  say which. Set **What keeps the screen on** to **Video, calls and games**.
- **Paused**: choose **Resume protection**.
- **No monitor in use is protected**: each one is set to **Not protected**, or
  its settings leave it nothing to do. A monitor that only turns off, for
  example, stays on while another in use is **Not protected**.
- **It gives a time, but the screen stays on past it**: something counts as use,
  such as a program that types or clicks, a held game controller, or, on
  Windows, a tool that moves the mouse.

If the screen goes black but the displays never turn off, **Turn the display
off** is **Never**, or a monitor in use is set to **Not protected**.

If the screen goes dark during a video, a call or a game, set that app to
**Allow**. On Windows, a game in a borderless window counts by itself only while
it plays sound.

The [log](#problems) names the apps the protection knew of each time the screen
went black.

## Keep the computer awake

**Keep the computer awake** in the popup stops the computer from going to sleep
when nobody uses it, so that long tasks finish and it stays reachable, as
`caffeinate` does on a Mac. It acts as soon as you switch it, without Settings,
and stays on until you switch it off, also after the app restarts. It works only
while the app runs.

It keeps the computer on, not the screen. The screen turns off when the system
would turn it off, and [OLED protection](#oled-protection) dims it, blackens it
and turns it off as it would otherwise.

The computer still sleeps when you choose **Sleep**, when you close a laptop's
lid, and when the battery runs out. On battery, a Windows laptop that uses
Modern Standby may also sleep some minutes after its usual time. On such a
laptop, turning the display off may itself put the computer to sleep. If yours
does so, keep the display on: set Windows to never turn off the screen and,
while OLED protection is on, set **Turn the display off** to **Never**. The black
screen rests the panel, too.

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
  shortcuts are active, OLED protection is off, the computer isn't kept awake, and
  the popup shows no aliases.
  Saving from Settings first copies the old file to a backup, `config.ron.bak`
  by default. See [Configuration](configuration.md).
- If your monitor profiles file has an error, Settings shows it and the app
  uses the built-in profiles. See
  [Monitor support](monitor-support.md#your-own-profiles).
- One monitor's error never hides the others.
- If the system can't list the displays at all, the popup says "Couldn't read
  the connected displays." with the system's error below it.

To log what the tray app does, set the environment variable
`MONITOR_AUTOMATION_TRAY_LOG` to a file path before starting it. The app
appends lines to that file. Without the variable, it logs nothing. On macOS,
`open --env MONITOR_AUTOMATION_TRAY_LOG=<path> <app>` passes it to the app. The
log holds the names of apps and inputs, so read it before you share it.

## Exit

**Exit**, or **Quit Monitor Automation** on macOS, removes the icon, releases
the shortcuts, ends OLED protection, lets the computer sleep again, waits for any
monitor command in progress to finish, and ends the process. The app still starts at the next sign-in if
you turned that on. Closing the popup or the Settings window leaves the app
running.
