//! Black windows over every display.

use super::private_function;
use crate::tray::macos::main_thread;
use objc2::{MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSScreen, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_core_foundation::CFString;
use objc2_foundation::{NSObjectProtocol, NSRect};
use std::{
    ffi::c_void,
    mem::transmute,
    ptr::{self, NonNull},
};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    fn CGShieldingWindowLevel() -> i32;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
}

define_class!(
    /// A window that takes the keyboard without making this the active app,
    /// and lets no key or click through.
    // SAFETY: the overridden methods have the signatures of `NSWindow` and
    // `NSResponder`, and the class has no `Drop`.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "MonitorAutomationCover"]
    struct CoverPanel;

    unsafe impl NSObjectProtocol for CoverPanel {}

    impl CoverPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, _: &NSEvent) {}

        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, _: &NSEvent) -> bool {
            true
        }
    }
);

impl CoverPanel {
    fn over(screen: NSRect) -> Retained<Self> {
        let this = Self::alloc(main_thread()).set_ivars(());
        // SAFETY: the initialiser of `NSWindow` has this signature.
        let panel: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithContentRect: screen,
                styleMask: NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        // SAFETY: this keeps the panel, so closing it must not release it.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setBackgroundColor(Some(&NSColor::blackColor()));
        panel.setOpaque(false);
        panel.setHasShadow(false);
        panel.setAlphaValue(0.0);
        // Above everything, the menu bar and full-screen apps included, and
        // there also while this app is hidden.
        // SAFETY: the call has no requirements.
        panel.setLevel(unsafe { CGShieldingWindowLevel() } as isize);
        panel.setHidesOnDeactivate(false);
        panel.setCanHide(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setFrame_display(screen, true);
        panel
    }
}

/// What becomes of the keys and clicks while the cover shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Input {
    /// They go on to the apps.
    #[default]
    Passes,
    Stops,
}

#[derive(Default)]
pub struct Cover {
    input: Input,
    panels: Vec<(NSRect, Retained<CoverPanel>)>,
    cursor_hidden: bool,
}

impl Cover {
    /// Covers the displays there are now, clear at 0 and black at 1.
    pub fn show(&mut self, opacity: f32, input: Input) {
        let screens = NSScreen::screens(main_thread())
            .iter()
            .map(|screen| screen.frame())
            .collect::<Vec<_>>();
        let new = !self.panels.iter().map(|(frame, _)| frame).eq(&screens);
        if new {
            let old = std::mem::take(&mut self.panels);
            self.panels = screens
                .into_iter()
                .map(|screen| (screen, CoverPanel::over(screen)))
                .collect();
            for (_, panel) in &self.panels {
                panel.setAlphaValue(opacity.into());
                panel.orderFrontRegardless();
            }
            for (_, panel) in old {
                panel.orderOut(None);
            }
        }
        if new || input != self.input {
            self.input = input;
            for (_, panel) in &self.panels {
                panel.setIgnoresMouseEvents(input == Input::Passes);
            }
            if input == Input::Stops
                && let Some((_, panel)) = self.panels.first()
            {
                panel.makeKeyWindow();
            }
        }
        for (_, panel) in &self.panels {
            if panel.alphaValue() != f64::from(opacity) {
                panel.setAlphaValue(opacity.into());
            }
        }
        if opacity >= 1.0 && !self.cursor_hidden {
            self.cursor_hidden = true;
            hide_cursor();
        }
    }

    pub fn hide(&mut self) {
        if std::mem::take(&mut self.cursor_hidden) {
            // SAFETY: the calls have no requirements.
            unsafe { CGDisplayShowCursor(CGMainDisplayID()) };
        }
        for (_, panel) in self.panels.drain(..) {
            panel.orderOut(None);
        }
    }
}

/// Hides the cursor although another app is active, which takes a private
/// setting of the connection to the window server. Without it the cursor
/// stays on the black screen.
fn hide_cursor() {
    type Connection = unsafe extern "C" fn() -> i32;
    type SetProperty = unsafe extern "C" fn(i32, i32, *const c_void, *const c_void) -> i32;
    let key = CFString::from_static_str("SetsCursorInBackground");
    // SAFETY: the functions, where they exist, have these signatures, and the
    // key lives through the call.
    unsafe {
        if let Some(connection) = private_function(c"_CGSDefaultConnection")
            && let Some(set_property) = private_function(c"CGSSetConnectionProperty")
        {
            let connection = transmute::<NonNull<c_void>, Connection>(connection)();
            transmute::<NonNull<c_void>, SetProperty>(set_property)(
                connection,
                connection,
                ptr::from_ref::<CFString>(&key).cast(),
                kCFBooleanTrue,
            );
        }
        CGDisplayHideCursor(CGMainDisplayID());
    }
}
