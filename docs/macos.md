# macOS plan

macOS support is planned for Apple Silicon Macs only. None of it exists yet,
and neither program runs on macOS today.

## What carries over

The shared core, the worker, and the coordinator have no platform code. CPUI
runs on macOS, so the popup and Settings views can be shared too; today they
are built only for Windows. The configuration format, the profile files, and
the worker commands stay the same.

## What macOS needs

- **DDC/CI backend.** A `backend` module that finds displays and reads and
  writes VCP codes on Apple Silicon, producing the same stable IDs and
  capabilities strings as on Windows.
- **Menu-bar item.** A status item in place of the notification-area icon,
  opening the popup as a dropdown below it. The app runs as an accessory, so
  it shows no Dock icon.
- **Global shortcuts.** A hotkey and capture module for macOS, with ⌘ shown
  in shortcut labels.
- **Login item.** Start at login through the system's login-item mechanism,
  with the same Settings switch and the same read-back rule as on Windows.
- **App bundle.** Packaging as an app bundle, signed and notarized.
- **macOS theme.** A theme over the same views: the system font, macOS colors,
  radii, and spacing, with small layout changes such as the dropdown.
  Window translucency is not a goal.
- **Hardware testing** on attached monitors, as on Windows.
