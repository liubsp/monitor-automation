//! The windows' native side: the popup's rounded corners and Spaces, screens,
//! moving and sizing, and the foreground. A window is identified by its raw
//! handle, the content view's address.

use super::{from_ns_rect, main_thread, primary_height};
use crate::tray::geometry::{Point, Rect, Screen, WindowFrame};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSColor, NSEvent, NSScreen, NSStatusBar, NSView, NSWindow,
    NSWindowCollectionBehavior,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::time::Duration;

/// The corner radius of the system's own menu-bar panels.
const CORNER_RADIUS: f64 = 12.0;

/// The popup window's native operations.
pub struct NativePopup;

impl NativePopup {
    /// Rounds a new window's corners and has it open on the Space in use,
    /// over full-screen apps too.
    pub fn prepare(handle: isize) {
        let Some(window) = window(handle) else {
            return;
        };
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::MoveToActiveSpace
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        if let Some(view) = window.contentView() {
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                layer.setCornerRadius(CORNER_RADIUS);
                layer.setMasksToBounds(true);
            }
        }
        window.setHasShadow(true);
    }

    /// The screens with their work areas, which leave out the menu bar also
    /// where it hides itself.
    #[must_use]
    pub fn screens() -> Vec<Screen> {
        let height = primary_height();
        let menu_bar = NSStatusBar::systemStatusBar().thickness();
        NSScreen::screens(main_thread())
            .iter()
            .map(|screen| {
                let bounds = from_ns_rect(screen.frame(), height);
                let mut work_area = from_ns_rect(screen.visibleFrame(), height);
                // Beside a camera housing, the menu bar is as tall as that.
                let menu_bar = menu_bar.max(screen.safeAreaInsets().top).ceil() as i32;
                work_area.top = work_area.top.max(bounds.top + menu_bar);
                Screen {
                    bounds,
                    work_area,
                    scale: 1.0,
                }
            })
            .collect()
    }

    #[must_use]
    pub fn frame(handle: isize) -> Option<WindowFrame> {
        let window = window(handle)?;
        Some(WindowFrame {
            rect: from_ns_rect(window.frame(), primary_height()),
            scale: 1.0,
            visible: window.isVisible(),
        })
    }

    /// Moves the window without resizing or activating it, so that its top
    /// left corner is `at` once it has `size`. The system keeps a window's
    /// bottom left corner in place when its size changes.
    pub fn move_to(handle: isize, at: Point, size: (i32, i32)) {
        if let Some(window) = window(handle) {
            window.setFrameOrigin(NSPoint::new(
                f64::from(at.x),
                primary_height() - f64::from(at.y + size.1),
            ));
            // The system draws the shadow around what the window last showed.
            window.invalidateShadow();
        }
    }

    /// Moves and sizes the window without activating it.
    pub fn set_rect(handle: isize, rect: Rect) {
        if let Some(window) = window(handle) {
            let origin = NSPoint::new(
                f64::from(rect.left),
                primary_height() - f64::from(rect.bottom),
            );
            let size = NSSize::new(f64::from(rect.width()), f64::from(rect.height()));
            window.setFrame_display(NSRect::new(origin, size), true);
        }
    }

    pub fn foreground(handle: isize) {
        activate();
        if let Some(window) = window(handle) {
            window.makeKeyAndOrderFront(None);
        }
    }
}

/// Makes this the active app, unhiding it.
pub fn activate() {
    let app = NSApplication::sharedApplication(main_thread());
    app.unhideWithoutActivation();
    // `activate` leaves the choice to the app in front, which knows nothing
    // of a click in the menu bar.
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

/// The cursor, in points.
#[must_use]
pub fn cursor() -> Point {
    let at = NSEvent::mouseLocation();
    Point {
        x: at.x.floor() as i32,
        y: (primary_height() - at.y).floor() as i32,
    }
}

#[must_use]
pub fn double_click_time() -> Duration {
    Duration::from_secs_f64(NSEvent::doubleClickInterval())
}

fn window(handle: isize) -> Option<Retained<NSWindow>> {
    // SAFETY: the handle comes from the window being drawn, so its view is
    // alive, and this is the main thread.
    unsafe { (handle as *const NSView).as_ref() }?.window()
}
