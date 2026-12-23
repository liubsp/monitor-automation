//! Opening pages of System Settings.

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

const DISPLAYS: &str = "x-apple.systempreferences:com.apple.Displays-Settings.extension";

pub fn open_display_settings() -> Result<(), String> {
    let opened = NSURL::URLWithString(&NSString::from_str(DISPLAYS))
        .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url));
    opened
        .then_some(())
        .ok_or_else(|| "System Settings didn't open".to_owned())
}
