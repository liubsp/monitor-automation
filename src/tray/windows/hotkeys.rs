//! Global hotkeys, sent to the tray window as messages.

use crate::{
    shortcut::{Shortcut, ShortcutKey},
    tray::hotkeys::HotkeyApi,
};
use windows::Win32::{
    Foundation::HWND,
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
        UnregisterHotKey,
    },
};

pub struct WindowsHotkeyApi {
    hwnd: HWND,
}

impl WindowsHotkeyApi {
    #[must_use]
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd }
    }
}

impl HotkeyApi for WindowsHotkeyApi {
    fn register(&mut self, id: i32, shortcut: Shortcut) -> Result<(), String> {
        let (modifiers, key) = registration_parameters(shortcut);
        unsafe { RegisterHotKey(Some(self.hwnd), id, modifiers, key) }
            .map_err(|error| format!("failed to register global shortcut: {error}"))
    }

    fn unregister(&mut self, id: i32) {
        let _ = unsafe { UnregisterHotKey(Some(self.hwnd), id) };
    }
}

/// The modifiers and virtual key `RegisterHotKey` takes for a shortcut.
#[must_use]
pub fn registration_parameters(shortcut: Shortcut) -> (HOT_KEY_MODIFIERS, u32) {
    let mut modifiers = MOD_NOREPEAT;
    if shortcut.has_control() {
        modifiers |= MOD_CONTROL;
    }
    if shortcut.has_alt() {
        modifiers |= MOD_ALT;
    }
    if shortcut.has_shift() {
        modifiers |= MOD_SHIFT;
    }
    if shortcut.has_windows() {
        modifiers |= MOD_WIN;
    }

    let key = match shortcut.key() {
        ShortcutKey::Letter(letter) | ShortcutKey::Digit(letter) => u32::from(letter),
        ShortcutKey::Function(number) => 0x70 + u32::from(number - 1),
    };
    (modifiers, key)
}
