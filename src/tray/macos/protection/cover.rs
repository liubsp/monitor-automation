//! Black windows over the displays, one each.

use super::private_function;
use crate::{backend::macos::source_name, protection::guard::Shade, tray::macos::main_thread};
use objc2::{MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSScreen, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_core_foundation::CFString;
use objc2_foundation::{NSNumber, NSObjectProtocol, NSRect, ns_string};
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
        panel.setIgnoresMouseEvents(true);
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

/// A display in use.
pub struct Display {
    /// What [`Connection`](crate::monitor::Connection) calls its source.
    pub source: String,
    area: NSRect,
}

pub fn displays() -> Vec<Display> {
    NSScreen::screens(main_thread())
        .iter()
        .filter_map(|screen| {
            let description = screen.deviceDescription();
            let id = description.objectForKey(ns_string!("NSScreenNumber"))?;
            Some(Display {
                source: source_name(id.downcast_ref::<NSNumber>()?.as_u32()),
                area: screen.frame(),
            })
        })
        .collect()
}

#[derive(Default)]
pub struct Cover {
    panels: Vec<(Display, Retained<CoverPanel>)>,
    has_keyboard: bool,
    cursor_hidden: bool,
}

impl Cover {
    /// Darkens these displays and uncovers the others. The keys stop here
    /// with `keyboard`.
    pub fn show(&mut self, shades: &[Shade], keyboard: bool) {
        let mut old = std::mem::take(&mut self.panels);
        let mut added = false;
        for display in displays() {
            let Some(shade) = shades.iter().find(|it| it.display == display.source) else {
                continue;
            };
            let same = |(covered, _): &(Display, _)| {
                covered.source == display.source && covered.area == display.area
            };
            let panel = match old.iter().position(same) {
                Some(index) => old.swap_remove(index).1,
                None => {
                    added = true;
                    CoverPanel::over(display.area)
                }
            };
            let opacity = f64::from(shade.opacity);
            if panel.alphaValue() != opacity {
                panel.setAlphaValue(opacity);
            }
            if panel.ignoresMouseEvents() == shade.black {
                panel.setIgnoresMouseEvents(!shade.black);
            }
            if !panel.isVisible() {
                panel.orderFrontRegardless();
            }
            self.panels.push((display, panel));
        }
        for (_, panel) in old {
            panel.orderOut(None);
        }
        if keyboard
            && (added || !self.has_keyboard)
            && let Some((_, panel)) = self.panels.first()
        {
            panel.makeKeyWindow();
        }
        self.has_keyboard = keyboard;
        // Also while another display stays on: at rest on a black one, the
        // cursor would wear it.
        let hide = shades.iter().any(|it| it.black && it.opacity >= 1.0);
        if hide != self.cursor_hidden {
            self.cursor_hidden = hide;
            if hide {
                hide_cursor();
            } else {
                // SAFETY: the calls have no requirements.
                unsafe { CGDisplayShowCursor(CGMainDisplayID()) };
            }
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
