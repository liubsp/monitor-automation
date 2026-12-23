//! The system's appearance settings: the accent color and whether the
//! taskbar is light.

use crate::tray::runtime::AccentShades;
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const ACCENT_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
const PERSONALIZE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// The system accent, or `None` when the palette is unreadable.
#[must_use]
pub fn accent() -> Option<AccentShades> {
    let palette = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(ACCENT_KEY)
        .and_then(|key| key.get_raw_value("AccentPalette"));
    // Eight RGBA entries, from the lightest shade to the darkest.
    let shade = |bytes: &[u8], index: usize| {
        let entry = bytes.get(index * 4..index * 4 + 3)?;
        Some(u32::from(entry[0]) << 16 | u32::from(entry[1]) << 8 | u32::from(entry[2]))
    };
    let value = palette.ok()?;
    // As Windows 11 fills with the accent: the first darker shade on light
    // surfaces, the second lighter one on dark.
    Some(AccentShades {
        light: shade(&value.bytes, 4)?,
        dark: shade(&value.bytes, 1)?,
    })
}

/// Whether the taskbar uses the light theme; dark when unreadable, as
/// Windows 11 defaults to.
#[must_use]
pub fn light_taskbar() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(PERSONALIZE_KEY)
        .and_then(|key| key.get_value::<u32, _>("SystemUsesLightTheme"))
        .is_ok_and(|value| value != 0)
}
