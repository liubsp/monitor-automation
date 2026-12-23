//! OLED protection on Windows: input, the signs of apps that keep the screen
//! on, the black cover, and turning the displays off.

mod apps;
mod controllers;
mod cover;

pub use apps::running_apps;

use self::{controllers::Controllers, cover::Cover};
use crate::{
    protection::{
        Protection,
        guard::{Session, Shade, System},
        policy::{Holder, Signs, infer},
        protector::Timer,
    },
    tray::runtime::Log,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::HWND,
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            Power::{
                CallNtPowerInformation, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
                SetThreadExecutionState, SystemExecutionState,
            },
            RemoteDesktop::{
                WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSActive, WTSFreeMemory, WTSINFOEXW,
                WTSQuerySessionInformationW, WTSSessionInfoEx,
            },
            SystemInformation::GetTickCount,
        },
        UI::{
            Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
            WindowsAndMessaging::{KillTimer, SetTimer},
        },
    },
    core::PWSTR,
};

pub struct WindowsSystem {
    log: Log,
    controllers: Controllers,
    /// When a game controller was last used.
    controlled: Option<Instant>,
    cover: Cover,
}

impl WindowsSystem {
    #[must_use]
    pub fn new(log: Log) -> Self {
        // Listing the sounds takes COM, which this thread otherwise has only
        // once a window opened. It stays until the thread ends.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self {
            log,
            controllers: Controllers::default(),
            controlled: None,
            cover: Cover::default(),
        }
    }
}

impl System for WindowsSystem {
    fn idle(&mut self) -> Duration {
        let now = Instant::now();
        if self.controllers.in_use(now) {
            self.controlled = Some(now);
        }
        let mut last = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        let idle = if unsafe { GetLastInputInfo(&mut last) }.as_bool() {
            // Both count milliseconds and wrap together.
            let idle = unsafe { GetTickCount() }.wrapping_sub(last.dwTime);
            // A program that posts input gives it a time of its own, which
            // may be ahead.
            let idle = if idle > u32::MAX / 2 { 0 } else { idle };
            Duration::from_millis(idle.into())
        } else {
            Duration::ZERO
        };
        self.controlled.map_or(idle, |used| idle.min(now - used))
    }

    fn holders(&mut self, settings: &Protection) -> Vec<Holder> {
        let asked = display_required();
        let full_screen = apps::full_screen();
        // Listing the sounds and the processes takes a while, and tells
        // nothing when no app could keep the screen on.
        let playing = if asked || full_screen.is_some() {
            apps::playing().unwrap_or_else(|error| {
                (self.log)(&format!("protection: the sounds can't be listed: {error}"));
                Vec::new()
            })
        } else {
            Vec::new()
        };
        let running = if asked && !settings.apps.is_empty() {
            apps::processes()
        } else {
            Vec::new()
        };
        infer(
            settings,
            Signs {
                asked,
                full_screen,
                playing,
                running,
            },
        )
    }

    fn session(&self) -> Session {
        let mut info = PWSTR::null();
        let mut length = 0;
        let result = unsafe {
            WTSQuerySessionInformationW(
                None,
                WTS_CURRENT_SESSION,
                WTSSessionInfoEx,
                &mut info,
                &mut length,
            )
        };
        if result.is_err() || info.is_null() {
            return Session::InUse;
        }
        // SAFETY: for this question the buffer holds a `WTSINFOEXW`, whose
        // only level is the first.
        let (state, flags) = unsafe {
            let info = info.0.cast::<WTSINFOEXW>().read_unaligned();
            let level = info.Data.WTSInfoExLevel1;
            (level.SessionState, level.SessionFlags)
        };
        unsafe { WTSFreeMemory(info.0.cast()) };
        if state != WTSActive {
            Session::Away
        } else if flags == WTS_SESSIONSTATE_LOCK as i32 {
            Session::Locked
        } else {
            Session::InUse
        }
    }

    /// Windows has no call that tells. Turning displays off that are off
    /// already does nothing.
    fn displays_asleep(&self) -> bool {
        false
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

    fn turn_off(&mut self) {
        self.cover.turn_displays_off();
    }

    fn keep_awake(&mut self, awake: bool) {
        let state = if awake {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        unsafe { SetThreadExecutionState(state) };
    }
}

/// Whether some app asked Windows to keep the displays on. Which one, Windows
/// tells only administrators.
fn display_required() -> bool {
    let mut state = 0_u32;
    let status = unsafe {
        CallNtPowerInformation(
            SystemExecutionState,
            None,
            0,
            Some((&raw mut state).cast()),
            size_of::<u32>() as u32,
        )
    };
    status.is_ok() && state & ES_DISPLAY_REQUIRED.0 != 0
}

type Callback = Rc<dyn Fn()>;

thread_local! {
    /// What the UI thread's timer calls: a timer without a window passes
    /// its procedure nothing of the program's own.
    static CALLBACK: RefCell<Option<Callback>> = const { RefCell::new(None) };
}

/// The one timer on the UI thread.
pub struct WindowsTimer(Cell<usize>);

impl WindowsTimer {
    #[must_use]
    pub fn new(callback: Box<dyn Fn()>) -> Self {
        CALLBACK.with_borrow_mut(|slot| *slot = Some(callback.into()));
        Self(Cell::new(0))
    }
}

impl Timer for WindowsTimer {
    fn set(&self, delay: Duration) {
        let delay = u32::try_from(delay.as_millis()).unwrap_or(u32::MAX);
        let timer = unsafe { SetTimer(None, self.0.get(), delay, Some(timer_proc)) };
        self.0.set(timer);
    }
}

impl Drop for WindowsTimer {
    fn drop(&mut self) {
        let _ = unsafe { KillTimer(None, self.0.get()) };
        CALLBACK.with_borrow_mut(|slot| *slot = None);
    }
}

unsafe extern "system" fn timer_proc(_: HWND, _: u32, _: usize, _: u32) {
    let callback = CALLBACK.with_borrow(Clone::clone);
    if let Some(callback) = callback {
        callback();
    }
}
