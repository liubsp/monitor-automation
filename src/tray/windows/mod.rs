//! Native Windows tray-process support.

pub mod appearance;
pub mod capture;
pub mod hotkeys;
pub mod icon;
pub mod instance;
pub mod popup;
pub mod protection;
pub mod runtime;
pub mod shell;
pub mod startup;
mod wide;

use crate::tray::geometry::Rect;
use windows::Win32::Foundation::RECT;

fn from_rect(rect: RECT) -> Rect {
    Rect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}
