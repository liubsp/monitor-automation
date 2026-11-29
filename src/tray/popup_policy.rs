//! Platform-neutral popup placement and tray-activation rules.

use std::time::{Duration, Instant};

const CLICK_DEACTIVATION_WINDOW: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupToggleAction {
    Show,
    Hide,
    RemainHidden,
}

#[must_use]
pub fn popup_toggle_action(visible: bool, recently_deactivated: bool) -> PopupToggleAction {
    if visible {
        PopupToggleAction::Hide
    } else if recently_deactivated {
        PopupToggleAction::RemainHidden
    } else {
        PopupToggleAction::Show
    }
}

/// Remembers when the popup lost activation, so the tray click that caused it
/// does not immediately reopen the popup.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecentDeactivation {
    last: Option<Instant>,
}

impl RecentDeactivation {
    pub fn record(&mut self, at: Instant) {
        self.last = Some(at);
    }

    pub fn take(&mut self, now: Instant) -> bool {
        self.last
            .take()
            .is_some_and(|when| now.saturating_duration_since(when) <= CLICK_DEACTIVATION_WINDOW)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupSize {
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[must_use]
pub fn clamp_popup(anchor: PopupPoint, size: PopupSize, work_area: PopupRect) -> PopupPoint {
    let max_left = work_area
        .right
        .saturating_sub(size.width)
        .max(work_area.left);
    let max_top = work_area
        .bottom
        .saturating_sub(size.height)
        .max(work_area.top);
    PopupPoint {
        x: anchor
            .x
            .saturating_sub(size.width)
            .clamp(work_area.left, max_left),
        y: anchor
            .y
            .saturating_sub(size.height)
            .clamp(work_area.top, max_top),
    }
}
