//! The words that name the system or its keys, for the system the app is
//! built for. The settings file and the command line write shortcuts the same
//! way everywhere.

use crate::shortcut::{Shortcut, ShortcutKey};

const MACOS: bool = cfg!(target_os = "macos");

const fn on(windows: &'static str, macos: &'static str) -> &'static str {
    if MACOS { macos } else { windows }
}

pub const APP_NAME: &str = "Monitor Automation";

pub const SETTINGS: &str = on("Settings", "Settings…");
pub const EXIT: &str = on("Exit", "Quit Monitor Automation");

pub const STARTUP: &str = on("Start with Windows", "Start at login");
pub const STARTUP_CAPTION: &str = on(
    "Open Monitor Automation in the tray when you sign in.",
    "Open Monitor Automation in the menu bar when you log in.",
);
pub const STARTUP_UNREADABLE: &str = on(
    "Whether the app starts with Windows couldn't be read.",
    "Whether the app starts at login couldn't be read.",
);
pub const STARTUP_NOT_ENABLED: &str = on(
    "The app couldn't be set to start with Windows.",
    "The app couldn't be set to start at login. It must run as Monitor Automation.app.",
);
pub const STARTUP_NOT_DISABLED: &str = on(
    "The app couldn't be removed from the apps that start with Windows.",
    "The app couldn't be removed from the login items.",
);
pub const STARTUP_STALE: &str = on(
    "Windows starts a copy of the app from another folder. Turn this on to start this copy \
     instead.",
    "macOS starts a copy of the app from another folder. Turn this on to start this copy instead.",
);
pub const STARTUP_FOREIGN: &str = "The startup entry for Monitor Automation runs another command. \
                                   Turning this on replaces it.";
/// Only a macOS login item can need approval.
pub const STARTUP_NEEDS_APPROVAL: &str =
    "macOS keeps the app from starting. Allow it in System Settings, under General > Login Items.";

pub const CAPTURE_UNAVAILABLE: &str = on(
    "Windows didn't let Settings read the keyboard. Try again.",
    "macOS didn't let Settings read the keyboard. Try again.",
);
pub const CAPTURE_HINT: &str = on(
    "Esc cancels, Backspace clears.",
    "Esc cancels, Delete clears.",
);
/// F12 is no shortcut anywhere, so one settings file works on every system.
pub const CAPTURE_F12: &str = on(
    "Windows keeps F12 for itself. Choose another key.",
    "F12 can't be a shortcut. Choose another key.",
);
pub const CAPTURE_KEYS: &str = on(
    "Use a letter, a digit, or a function key from F1 to F24.",
    "Use a letter, a digit, or a function key from F1 to F20.",
);
pub const CAPTURE_MODIFIERS: &str = on(
    "A shortcut must include Ctrl, Alt, Shift, or Win.",
    "A shortcut must include ⌃, ⌥, ⇧, or ⌘.",
);

/// The shortcut's keys as the system's keyboards and menus name them, in the
/// order its menus use.
#[must_use]
pub fn shortcut_keys(shortcut: Shortcut) -> Vec<String> {
    let modifiers = [
        (shortcut.has_control(), on("Ctrl", "⌃")),
        (shortcut.has_alt(), on("Alt", "⌥")),
        (shortcut.has_shift(), on("Shift", "⇧")),
        (shortcut.has_windows(), on("Win", "⌘")),
    ];
    let key = match shortcut.key() {
        ShortcutKey::Letter(key) | ShortcutKey::Digit(key) => key.to_string(),
        ShortcutKey::Function(number) => format!("F{number}"),
    };
    modifiers
        .into_iter()
        .filter(|(held, _)| *held)
        .map(|(_, name)| name.to_owned())
        .chain([key])
        .collect()
}

/// The shortcut as one label, as the system's menus write it.
#[must_use]
pub fn shortcut_label(shortcut: Shortcut) -> String {
    shortcut_keys(shortcut).join(on("+", ""))
}
