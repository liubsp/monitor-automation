//! The native half of the menu-bar app: an observer on the UI thread that
//! turns icon clicks and system notifications into queued plain events for
//! the shared runtime.

use super::{
    hotkeys::MacHotkeyApi,
    icon::MenuBarIcon,
    main_thread,
    popup::activate,
    protection::{MacSystem, MacTimer, running_apps},
    startup::LoginItem,
};
use crate::{
    config::ConfigStore,
    tray::{
        hotkeys::HotkeyRegistrarHandle,
        popup_policy::Trigger,
        runtime::{
            Activation, EventQueue, Log, NativeEvent, Runtime, assemble, guarded, start_protector,
        },
        worker::Worker,
    },
};
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy,
    NSApplicationDidChangeScreenParametersNotification, NSEventType,
    NSSystemColorsDidChangeNotification, NSWindowDidResignKeyNotification, NSWindowStyleMask,
};
use objc2_core_foundation::CFString;
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSString,
};
use std::{ffi::c_void, ptr, sync::Arc};

const APP_NAME: &str = "Monitor Automation";
/// Posted by a second launch: show the popup.
const REOPEN: &str = "monitor-automation-tray.reopen";

pub type NativeRuntime = Runtime<
    MenuBarIcon,
    Observation,
    ConfigStore,
    Worker,
    HotkeyRegistrarHandle<MacHotkeyApi>,
    LoginItem,
>;

impl NativeRuntime {
    /// Makes this the active app, so the popup shown next has the keyboard.
    pub fn claim_foreground(&self) {
        activate();
    }
}

define_class!(
    /// Receives the icon's clicks and the system's notifications.
    // SAFETY: `NSObject` has no subclassing requirements, and the class has
    // no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MonitorAutomationObserver"]
    #[ivars = EventQueue]
    pub struct Observer;

    impl Observer {
        #[unsafe(method(activated:))]
        fn activated(&self, _sender: Option<&AnyObject>) {
            self.queue_from(|| {
                let event = NSApplication::sharedApplication(main_thread()).currentEvent();
                let trigger = match event {
                    Some(event) if is_click(event.r#type()) => {
                        if event.clickCount() > 1 {
                            Trigger::DoubleClick
                        } else {
                            Trigger::Click
                        }
                    }
                    // VoiceOver or the keyboard pressed the button.
                    _ => Trigger::Keyboard,
                };
                NativeEvent::Activate(Activation {
                    point: super::popup::cursor(),
                    trigger,
                })
            });
        }

        #[unsafe(method(displaysChanged:))]
        fn displays_changed(&self, _: &NSNotification) {
            self.queue_from(|| NativeEvent::DisplaysChanged);
        }

        #[unsafe(method(colorsChanged:))]
        fn colors_changed(&self, _: &NSNotification) {
            self.queue_from(|| NativeEvent::SettingsChanged);
        }

        #[unsafe(method(reopened:))]
        fn reopened(&self, _: &NSNotification) {
            self.queue_from(|| NativeEvent::Reopen);
        }

        #[unsafe(method(windowResignedKey:))]
        fn window_resigned_key(&self, _: &NSNotification) {
            self.yield_focus_soon();
        }

        #[unsafe(method(yieldFocus))]
        fn yield_focus(&self) {
            guarded(self.ivars(), (), || {
                yield_focus();
                Ok(())
            });
        }
    }
);

impl Observer {
    fn new(queue: EventQueue) -> Retained<Self> {
        let this = Self::alloc(main_thread()).set_ivars(queue);
        // SAFETY: `init` of `NSObject` has this signature.
        unsafe { msg_send![super(this), init] }
    }

    fn queue_from(&self, event: impl FnOnce() -> NativeEvent) {
        let queue = self.ivars();
        guarded(queue, (), || {
            queue.push(event());
            Ok(())
        });
    }

    /// Yields the focus in a later turn of the event loop, when a window that
    /// takes over from the one going away exists.
    fn yield_focus_soon(&self) {
        // SAFETY: the method takes no argument; the run loop keeps the
        // observer until it ran.
        unsafe {
            let _: () = msg_send![
                self,
                performSelector: sel!(yieldFocus),
                withObject: ptr::null::<AnyObject>(),
                afterDelay: 0.0_f64
            ];
        }
    }
}

fn is_click(kind: NSEventType) -> bool {
    [
        NSEventType::LeftMouseDown,
        NSEventType::LeftMouseUp,
        NSEventType::RightMouseDown,
        NSEventType::RightMouseUp,
    ]
    .contains(&kind)
}

/// Gives the focus back to the app used before, once this one is active with
/// nothing to show: macOS leaves it active after its last window hides.
fn yield_focus() {
    let app = NSApplication::sharedApplication(main_thread());
    // Only Settings has a title bar. It counts before it shows, as when the
    // popup hides for it, but not in the Dock.
    let shows = app.windows().iter().any(|window| {
        window.isKeyWindow()
            || (window.styleMask().contains(NSWindowStyleMask::Titled) && !window.isMiniaturized())
    });
    if app.isActive() && !shows {
        app.hide(None);
    }
}

/// The observer while it is registered; dropping it unregisters it.
pub struct Observation {
    observer: Retained<Observer>,
}

impl Observation {
    fn start(observer: Retained<Observer>) -> Self {
        // SAFETY: the names are constants of AppKit, and the observer has
        // each method, taking a notification.
        unsafe {
            let center = NSNotificationCenter::defaultCenter();
            let observe = |selector: Sel, name: &NSString| {
                center.addObserver_selector_name_object(&observer, selector, Some(name), None);
            };
            observe(
                sel!(displaysChanged:),
                NSApplicationDidChangeScreenParametersNotification,
            );
            observe(sel!(colorsChanged:), NSSystemColorsDidChangeNotification);
            observe(sel!(windowResignedKey:), NSWindowDidResignKeyNotification);
            NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &observer,
                sel!(reopened:),
                Some(&NSString::from_str(REOPEN)),
                None,
            );
        }
        Self { observer }
    }
}

impl Drop for Observation {
    fn drop(&mut self) {
        // SAFETY: removing an observer has no requirements.
        unsafe {
            NSNotificationCenter::defaultCenter().removeObserver(&self.observer);
            NSDistributedNotificationCenter::defaultCenter().removeObserver(&self.observer);
        }
    }
}

/// Creates the native resources on the calling (CPUI) thread. `wake` must
/// make the UI thread drain the runtime.
pub fn start(
    wake: impl Fn() + Send + Sync + Clone + 'static,
    log: Log,
) -> Result<NativeRuntime, String> {
    // No Dock icon and no menu bar of its own, also when run without the
    // bundle that says so.
    NSApplication::sharedApplication(main_thread())
        .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let queue = EventQueue::new(wake.clone());
    let observer = Observer::new(queue.clone());
    // Launching made this the active app, with nothing to show.
    observer.yield_focus_soon();
    let hotkeys = HotkeyRegistrarHandle::new(MacHotkeyApi::new(queue.clone())?);
    let icon = MenuBarIcon::new(observer.clone());
    let source = Observation::start(observer);
    let protector = start_protector(
        &queue,
        &log,
        MacSystem::new(Arc::clone(&log)),
        running_apps,
        MacTimer::new,
    );
    assemble(
        queue, log, source, icon, hotkeys, LoginItem, protector, wake,
    )
}

/// Asks the running instance to show itself.
pub fn notify_running_instance() -> Result<(), String> {
    // SAFETY: the notification carries no object or data.
    unsafe {
        NSDistributedNotificationCenter::defaultCenter()
            .postNotificationName_object_userInfo_deliverImmediately(
                &NSString::from_str(REOPEN),
                None,
                None,
                true,
            );
    }
    Ok(())
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFUserNotificationDisplayAlert(
        timeout: f64,
        flags: usize,
        icon: *const c_void,
        sound: *const c_void,
        localization: *const c_void,
        header: &CFString,
        message: &CFString,
        default_button: *const c_void,
        alternate_button: *const c_void,
        other_button: *const c_void,
        response: *mut usize,
    ) -> i32;
}

/// Shows `message` in an alert, which needs no running event loop, and waits
/// for its OK button.
pub fn show_error(message: &str) {
    const STOP_ALERT: usize = 0;
    eprintln!("{APP_NAME}: {message}");
    let mut response = 0;
    // SAFETY: the strings live through the call; the rest may be null.
    unsafe {
        CFUserNotificationDisplayAlert(
            0.0,
            STOP_ALERT,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            &CFString::from_str(APP_NAME),
            &CFString::from_str(message),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            &mut response,
        );
    }
}
