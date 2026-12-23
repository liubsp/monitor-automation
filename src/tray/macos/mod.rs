//! Native macOS menu-bar support. Coordinates are in points with the origin
//! at the top left of the primary screen, so every scale is 1.

pub mod appearance;
pub mod capture;
pub mod hotkeys;
pub mod icon;
pub mod instance;
pub mod keymap;
pub mod popup;
pub mod protection;
pub mod runtime;
pub mod shell;
pub mod startup;

use crate::tray::geometry::Rect;
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_foundation::NSRect;

/// The tray's native calls all run on the UI thread, which is the main one.
fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("the tray's UI runs on the main thread")
}

/// The height AppKit's coordinates, which run up from the bottom of the
/// primary screen, are measured in.
fn primary_height() -> f64 {
    NSScreen::screens(main_thread())
        .firstObject()
        .map_or(0.0, |screen| screen.frame().size.height)
}

fn from_ns_rect(rect: NSRect, primary_height: f64) -> Rect {
    let top = primary_height - (rect.origin.y + rect.size.height);
    Rect {
        left: rect.origin.x.round() as i32,
        top: top.round() as i32,
        right: (rect.origin.x + rect.size.width).round() as i32,
        bottom: (top + rect.size.height).round() as i32,
    }
}
