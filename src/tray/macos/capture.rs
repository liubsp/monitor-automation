//! Shortcut capture: a monitor that takes every key pressed in the app's
//! windows, before the window or the menus act on it.

use super::keymap;
use crate::tray::settings_model::CaptureInput;
use block2::RcBlock;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::{self, NonNull},
};

/// A running capture; dropping it ends it.
pub struct KeyCapture {
    monitor: Retained<AnyObject>,
}

impl KeyCapture {
    /// Hands each key press to `sink` until the capture is dropped.
    pub fn start(sink: impl Fn(CaptureInput) + 'static) -> Result<Self, String> {
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // A panic must not unwind into the system.
            let _ = catch_unwind(AssertUnwindSafe(|| {
                // SAFETY: AppKit passes a live event.
                let event = unsafe { event.as_ref() };
                if !event.isARepeat() {
                    sink(capture_input(event));
                }
            }));
            // No event: the key goes no further.
            ptr::null_mut()
        });
        // SAFETY: the handler takes and returns events as the call requires.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler)
        };
        monitor
            .map(|monitor| Self { monitor })
            .ok_or_else(|| "the keyboard couldn't be captured".to_owned())
    }
}

impl Drop for KeyCapture {
    fn drop(&mut self) {
        // SAFETY: the monitor came from `start` and is removed once.
        unsafe { NSEvent::removeMonitor(&self.monitor) };
    }
}

fn capture_input(event: &NSEvent) -> CaptureInput {
    let held = event.modifierFlags();
    CaptureInput {
        virtual_key: keymap::virtual_key(event.keyCode()),
        control: held.contains(NSEventModifierFlags::Control),
        alt: held.contains(NSEventModifierFlags::Option),
        shift: held.contains(NSEventModifierFlags::Shift),
        windows: held.contains(NSEventModifierFlags::Command),
    }
}
