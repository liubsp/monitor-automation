//! What Windows is asked to register.

use super::shortcut;
use ::windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use monitor_automation::tray::windows::hotkeys::registration_parameters;

#[test]
fn registration_maps_every_modifier_and_key_family_without_repeats() {
    for (text, modifiers, key) in [
        ("Ctrl+Alt+1", MOD_CONTROL | MOD_ALT, u32::from(b'1')),
        ("Alt+A", MOD_ALT, u32::from(b'A')),
        (
            "Ctrl+Shift+Win+F24",
            MOD_CONTROL | MOD_SHIFT | MOD_WIN,
            0x87,
        ),
    ] {
        assert_eq!(
            registration_parameters(shortcut(text)),
            (modifiers | MOD_NOREPEAT, key),
            "{text}"
        );
    }
}
