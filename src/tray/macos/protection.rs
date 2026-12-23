//! OLED protection on macOS: input, the apps that keep the screen on, the
//! black cover, and display sleep.

mod apps;
pub mod assertions;
mod controllers;
mod cover;

pub use apps::running_apps;

use self::{assertions::Assertions, controllers::Controllers, cover::Cover};
use crate::{
    protection::{
        App, Protection,
        guard::{Session, Shade, System},
        policy::{Holder, names_playback},
        protector::Timer,
    },
    tray::runtime::Log,
};
use block2::RcBlock;
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{
    NSActivityOptions, NSDate, NSDictionary, NSObjectProtocol, NSProcessInfo, NSRunLoop,
    NSRunLoopCommonModes, NSString, NSTimer,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{CStr, c_char, c_void},
    process::Command,
    ptr::NonNull,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(source: i32, event: u32) -> f64;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayIsAsleep(display: u32) -> u32;
    fn CGSessionCopyCurrentDictionary() -> *mut NSDictionary;
}

unsafe extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// A function that macOS doesn't declare, so a version may do without it.
fn private_function(name: &CStr) -> Option<NonNull<c_void>> {
    /// Looks in every library loaded.
    const DEFAULT: *mut c_void = -2_isize as *mut c_void;
    // SAFETY: the name is a terminated string.
    NonNull::new(unsafe { dlsym(DEFAULT, name.as_ptr()) })
}

pub struct MacSystem {
    log: Log,
    controllers: Controllers,
    /// When a game controller was last used.
    controlled: Option<Instant>,
    cover: Cover,
    /// Keeps macOS from slowing the timer of an app without windows, which
    /// would leave the screen black after input.
    _prompt: Activity,
    awake: Option<Activity>,
}

impl MacSystem {
    #[must_use]
    pub fn new(log: Log) -> Self {
        Self {
            log,
            controllers: Controllers::new(),
            controlled: None,
            cover: Cover::default(),
            _prompt: Activity::begin(
                NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                "Watching for input",
            ),
            awake: None,
        }
    }
}

impl System for MacSystem {
    fn idle(&mut self) -> Duration {
        /// Keyboards and mice alone, not the events that programs post: a
        /// tool that jiggles the mouse is nobody.
        const HARDWARE: i32 = 1;
        /// Those that programs post, too.
        const ALL: i32 = 0;
        const ANY_INPUT: u32 = u32::MAX;
        const MOUSE_DOWN: u32 = 1;
        const KEY_DOWN: u32 = 10;
        let now = Instant::now();
        if self.controllers.in_use() {
            self.controlled = Some(now);
        }
        // Somebody who works on this computer from another one types and
        // clicks through a program.
        let seconds = [(HARDWARE, ANY_INPUT), (ALL, MOUSE_DOWN), (ALL, KEY_DOWN)]
            // SAFETY: the call takes these source states and event types.
            .map(|(source, event)| unsafe { CGEventSourceSecondsSinceLastEventType(source, event) })
            .into_iter()
            .fold(f64::INFINITY, f64::min);
        let idle = Duration::try_from_secs_f64(seconds).unwrap_or_default();
        self.controlled.map_or(idle, |used| idle.min(now - used))
    }

    fn holders(&mut self, _settings: &Protection) -> Vec<Holder> {
        let assertions = Assertions::read();
        let mut holders = BTreeMap::<App, Holder>::new();
        for request in &assertions.display {
            let Some(app) = apps::of_process(request.process) else {
                continue;
            };
            let holder = holders
                .entry(app.clone())
                .or_insert_with(|| Holder::of(app));
            holder.asks = true;
            holder.playing |= names_playback(&request.name);
        }
        // An app that didn't ask counts only in front and in full screen.
        let front = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|app| app.processIdentifier());
        let full_screen = apps::full_screen_processes();
        for process in full_screen {
            let Some(app) = apps::of_process(process) else {
                continue;
            };
            if Some(process) == front {
                holders
                    .entry(app.clone())
                    .or_insert_with(|| Holder::of(app.clone()))
                    .game = apps::is_game(process);
            }
            if let Some(holder) = holders.get_mut(&app) {
                holder.full_screen = true;
            }
        }
        if !holders.is_empty() {
            let sounding = assertions
                .sounding
                .iter()
                .filter_map(|process| apps::of_process(*process))
                .collect::<BTreeSet<_>>();
            for (app, holder) in &mut holders {
                holder.playing |= sounding.contains(app);
            }
        }
        holders.into_values().collect()
    }

    fn session(&self) -> Session {
        // SAFETY: the call returns null or a dictionary this owns.
        let session = unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary()) };
        let Some(session) = session else {
            return Session::Away;
        };
        let is = |key| assertions::number(&session, key).is_some_and(|value| value != 0);
        if !is("kCGSSessionOnConsoleKey") {
            Session::Away
        } else if is("CGSSessionScreenIsLocked") {
            Session::Locked
        } else {
            Session::InUse
        }
    }

    fn displays_asleep(&self) -> bool {
        // SAFETY: the calls have no requirements.
        unsafe { CGDisplayIsAsleep(CGMainDisplayID()) != 0 }
    }

    fn displays(&mut self) -> Vec<String> {
        cover::displays()
            .into_iter()
            .map(|display| display.source)
            .collect()
    }

    fn shade(&mut self, shades: &[Shade], keyboard: bool) {
        self.cover.show(shades, keyboard);
    }

    /// `pmset` puts the displays to sleep whatever keeps them on; macOS has
    /// no public call for it.
    fn turn_off(&mut self) {
        let log = Arc::clone(&self.log);
        thread::spawn(move || {
            let result = Command::new("/usr/bin/pmset")
                .arg("displaysleepnow")
                .status();
            if !result.as_ref().is_ok_and(|status| status.success()) {
                log(&format!("protection: pmset failed: {result:?}"));
            }
        });
    }

    fn keep_awake(&mut self, awake: bool) {
        if !awake {
            self.awake = None;
        } else if self.awake.is_none() {
            self.awake = Some(Activity::begin(
                NSActivityOptions::IdleSystemSleepDisabled,
                "An app keeps the computer awake while OLED protection has the display off",
            ));
        }
    }
}

/// What macOS lets the app do until this is dropped.
struct Activity(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl Activity {
    fn begin(options: NSActivityOptions, reason: &str) -> Self {
        let reason = NSString::from_str(reason);
        Self(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason))
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        // SAFETY: the activity came from `beginActivityWithOptions:reason:`.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

/// One timer that never fires on its own and is moved to when it should.
pub struct MacTimer(Retained<NSTimer>);

impl MacTimer {
    #[must_use]
    pub fn new(callback: Box<dyn Fn()>) -> Self {
        const NEVER: f64 = 1e10;
        let block = RcBlock::new(move |_: NonNull<NSTimer>| callback());
        // SAFETY: the timer runs on the run loop of this thread alone, the
        // main one, so its block needn't be sendable. The mode is a constant.
        let timer = unsafe {
            let timer = NSTimer::timerWithTimeInterval_repeats_block(NEVER, true, &block);
            // Also while a menu is open or a window is resized.
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        };
        Self(timer)
    }
}

impl Timer for MacTimer {
    fn set(&self, delay: Duration) {
        let date = NSDate::dateWithTimeIntervalSinceNow(delay.as_secs_f64());
        self.0.setFireDate(&date);
    }
}

impl Drop for MacTimer {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}
