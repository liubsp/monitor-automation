//! Runs the guard: ticks it when it asked for it, and hands it to the
//! windows and the settings.

use super::{
    App, Protection,
    guard::{Guard, SeenApp, Status, System},
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    time::{Duration, Instant, SystemTime},
};

/// What happens after a call that found the guard busy.
const RETRY: Duration = Duration::from_millis(50);

/// A native timer on the UI thread, which calls back once after each `set`.
pub trait Timer {
    /// Calls back after `delay` instead of when it was to before.
    fn set(&self, delay: Duration);
}

/// Lists the apps a rule can be made for before they ever ask.
pub type RunningApps = fn() -> Vec<App>;

/// The guard and its timer. Everything runs on the one UI thread, but a
/// native call inside a tick, such as showing a window, can run a window's
/// procedure and so come back here: what finds the guard busy then leaves it,
/// but for new settings, which wait.
pub struct Protector {
    guard: RefCell<Guard>,
    /// Settings that came while the guard was busy.
    pending: RefCell<Option<Protection>>,
    timer: Box<dyn Timer>,
    running: RunningApps,
}

impl Protector {
    /// `timer` makes the timer from what it is to call.
    pub fn start<T: Timer + 'static>(
        system: Box<dyn System>,
        log: Box<dyn Fn(&str)>,
        running: RunningApps,
        timer: impl FnOnce(Box<dyn Fn()>) -> T,
    ) -> Rc<Self> {
        let protector = Rc::new_cyclic(|this: &Weak<Self>| {
            let this = this.clone();
            let timer = timer(Box::new(move || {
                if let Some(protector) = this.upgrade() {
                    protector.tick();
                }
            }));
            Self {
                guard: RefCell::new(Guard::new(system, log)),
                pending: RefCell::default(),
                timer: Box::new(timer),
                running,
            }
        });
        protector.timer.set(Duration::ZERO);
        protector
    }

    fn tick(&self) {
        let next = match self.guard.try_borrow_mut() {
            Ok(mut guard) => {
                if let Some(settings) = self.pending.take() {
                    guard.configure(settings);
                }
                guard.tick(Instant::now(), SystemTime::now())
            }
            Err(_) => RETRY,
        };
        self.timer.set(next);
    }

    /// Changes the guard, which then acts on it at once.
    fn change(&self, change: impl FnOnce(&mut Guard, Instant)) {
        if let Ok(mut guard) = self.guard.try_borrow_mut() {
            change(&mut guard, Instant::now());
        }
        self.timer.set(Duration::ZERO);
    }

    pub fn configure(&self, settings: Protection) {
        match self.guard.try_borrow_mut() {
            Ok(mut guard) => guard.configure(settings),
            Err(_) => *self.pending.borrow_mut() = Some(settings),
        }
        self.timer.set(Duration::ZERO);
    }

    pub fn black_now(&self) {
        self.change(Guard::black_now);
    }

    pub fn pause(&self) {
        self.change(Guard::pause);
    }

    pub fn resume(&self) {
        self.change(|guard, _| guard.resume());
    }

    /// Looks at the apps again, for a window about to show them.
    pub fn look(&self) {
        self.change(Guard::look);
    }

    #[must_use]
    pub fn status(&self) -> Status {
        self.guard
            .try_borrow()
            .map_or(Status::Off, |guard| guard.status(Instant::now()))
    }

    #[must_use]
    pub fn seen(&self) -> Vec<SeenApp> {
        self.guard
            .try_borrow()
            .map_or_else(|_| Vec::new(), |guard| guard.seen())
    }

    #[must_use]
    pub fn running_apps(&self) -> Vec<App> {
        (self.running)()
    }
}
