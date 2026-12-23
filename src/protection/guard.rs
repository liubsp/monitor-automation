//! Decides when the screen goes black, turns off, and comes back. It runs in
//! ticks and asks for the next one, and sees the computer through [`System`].

use super::{
    App, Protection,
    policy::{Holder, allows},
};
use std::time::{Duration, Instant, SystemTime};

/// How long before it goes black the screen dims, for somebody who reads to
/// move the mouse. A delay shorter than twice this dims halfway.
const WARNING: Duration = Duration::from_secs(30);
/// How dark the dimmed screen is: noticeable, but still readable.
const DIM: f32 = 0.35;
/// How long the screen takes to dim.
const DIM_FADE: Duration = Duration::from_secs(1);
/// How often the apps are looked at while the screen is on.
const WATCH: Duration = Duration::from_secs(5);
/// How long the screen takes to go black, so that a move of the mouse still
/// keeps it on.
const FADE: Duration = Duration::from_millis(1500);
const FADE_STEP: Duration = Duration::from_millis(33);
/// How often input is looked for while the screen is black.
const WAKE_CHECK: Duration = Duration::from_millis(100);
/// How long input doesn't count after asking for a black screen, for the
/// hand to leave the mouse.
const SETTLE: Duration = Duration::from_millis(1500);
/// When the displays are told again to turn off, should something else have
/// turned them on.
const OFF_AGAIN: Duration = Duration::from_secs(60);
/// A gap between ticks that only a sleeping computer leaves.
const SLEPT: Duration = Duration::from_secs(60);
pub const PAUSE: Duration = Duration::from_secs(60 * 60);

/// What the user's session is up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    InUse,
    /// Nothing can cover the screen, and nobody watches it.
    Locked,
    /// Another user's session has the displays.
    Away,
}

/// The computer as the guard sees and changes it.
pub trait System {
    /// How long ago somebody last used the keyboard, the mouse, or a game
    /// controller.
    fn idle(&mut self) -> Duration;
    /// The apps that keep the screen on, and those that may with a rule.
    fn holders(&mut self, settings: &Protection) -> Vec<Holder>;
    fn session(&self) -> Session;
    fn displays_asleep(&self) -> bool;
    /// Darkens every display, from 0, clear, to 1, black, and lets the keyboard
    /// and the mouse through.
    fn dim(&mut self, opacity: f32);
    /// Covers every display with black, from 0, clear, to 1, opaque. Takes
    /// the keyboard, so that the key that wakes the screen types nothing.
    fn cover(&mut self, opacity: f32);
    fn uncover(&mut self);
    fn turn_off(&mut self);
    /// Keeps the computer itself from sleeping, or lets it again. An app that
    /// asks for the screen to stay on relies on that, too.
    fn keep_awake(&mut self, awake: bool);
}

/// What the guard is up to, for the popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    /// How much longer it is paused.
    Paused(Duration),
    /// These apps may keep the screen on, and do. Empty when the system
    /// doesn't say which app does.
    KeptOn(Vec<String>),
    /// What happens after how long without input.
    Ready {
        black: Option<Duration>,
        off: Option<Duration>,
        /// Apps that ask for the screen to stay on in vain.
        ignored: Vec<String>,
    },
}

/// An app that asked to keep the screen on since the guard started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenApp {
    pub app: App,
    pub asks_now: bool,
}

struct Blackout {
    since: Instant,
    /// How dark the screen was before.
    from: f32,
    /// Only input after this ends it.
    wakes_from: Instant,
    turned_off: Option<Instant>,
}

pub struct Guard {
    log: Box<dyn Fn(&str)>,
    settings: Protection,
    system: Box<dyn System>,
    holders: Vec<Holder>,
    seen: Vec<App>,
    looked: Option<Instant>,
    /// The time of day at the last tick, which goes on while the computer
    /// sleeps.
    ticked: Option<SystemTime>,
    /// When something other than input last kept the screen on: an app that
    /// may, or the protection being off.
    kept_on: Option<Instant>,
    paused_until: Option<Instant>,
    /// The screen is dimmed, as a warning.
    dimmed: bool,
    blackout: Option<Blackout>,
}

impl Guard {
    #[must_use]
    pub fn new(system: Box<dyn System>, log: Box<dyn Fn(&str)>) -> Self {
        Self {
            log,
            settings: Protection::default(),
            system,
            holders: Vec::new(),
            seen: Vec::new(),
            looked: None,
            ticked: None,
            kept_on: None,
            paused_until: None,
            dimmed: false,
            blackout: None,
        }
    }

    pub fn configure(&mut self, settings: Protection) {
        if settings != self.settings {
            self.settings = settings;
            self.looked = None;
        }
    }

    /// Looks at the computer and acts. Returns when to do so again.
    pub fn tick(&mut self, now: Instant, time: SystemTime) -> Duration {
        // Waking the computer is use, though it may come without input.
        let slept = self
            .ticked
            .replace(time)
            .and_then(|ticked| time.duration_since(ticked).ok())
            .is_some_and(|gap| gap >= SLEPT);
        let away = self.system.session() == Session::Away;
        if slept || away {
            self.wake();
            self.kept_on = Some(now);
        }
        if away {
            return WATCH;
        }
        if self.paused_until.is_some_and(|until| now >= until) {
            self.paused_until = None;
        }
        if self.blackout.is_some() {
            return self.tick_black(now);
        }
        let first = match self.settings.first_after() {
            Some(first) if self.settings.enabled && self.paused_until.is_none() => first,
            _ => {
                self.undim();
                self.kept_on = Some(now);
                return WATCH;
            }
        };
        let warn = first - WARNING.min(first / 2);
        if self.looked.is_none_or(|looked| now - looked >= WATCH) {
            self.look(now);
        }
        let mut quiet = self.quiet(now);
        if quiet >= first || (quiet >= warn && !self.dimmed) {
            // An app may have begun to keep the screen on since the last look.
            self.look(now);
            quiet = self.quiet(now);
        }
        if quiet >= first {
            self.begin(now, now);
            return self.tick_black(now);
        }
        if quiet < warn {
            self.undim();
            return (warn - quiet).min(WATCH);
        }
        self.dimmed = true;
        let shown = (quiet - warn).as_secs_f32() / DIM_FADE.as_secs_f32();
        self.system.dim(DIM * shown.min(1.0));
        let next = if shown < 1.0 { FADE_STEP } else { WAKE_CHECK };
        (first - quiet).min(next)
    }

    /// Covers the screen at once, whatever keeps it on.
    pub fn black_now(&mut self, now: Instant) {
        if self.blackout.is_none() {
            self.begin(now, now + SETTLE);
        }
    }

    pub fn pause(&mut self, now: Instant) {
        self.paused_until = Some(now + PAUSE);
    }

    pub fn resume(&mut self) {
        self.paused_until = None;
    }

    #[must_use]
    pub fn status(&self, now: Instant) -> Status {
        if !self.settings.enabled || self.settings.first_after().is_none() {
            return Status::Off;
        }
        if let Some(until) = self.paused_until {
            return Status::Paused(until.saturating_duration_since(now));
        }
        let names = |allowed: bool| {
            self.holders
                .iter()
                .filter(|holder| allows(&self.settings, holder) == allowed)
                .filter_map(|holder| holder.app.as_ref())
                .map(|app| app.name.clone())
                .collect::<Vec<_>>()
        };
        if self.holders.iter().any(|it| allows(&self.settings, it)) {
            return Status::KeptOn(names(true));
        }
        Status::Ready {
            black: self
                .settings
                .black_after()
                .filter(|black| self.settings.off_after().is_none_or(|off| *black < off)),
            off: self.settings.off_after(),
            ignored: names(false),
        }
    }

    /// The apps that asked since the guard started, by name.
    #[must_use]
    pub fn seen(&self) -> Vec<SeenApp> {
        self.seen
            .iter()
            .map(|app| SeenApp {
                app: app.clone(),
                asks_now: self
                    .holders
                    .iter()
                    .any(|holder| holder.asks && holder.app.as_ref() == Some(app)),
            })
            .collect()
    }

    /// Looks at the apps again, for windows about to show them.
    pub fn look(&mut self, now: Instant) {
        self.looked = Some(now);
        self.holders = self.system.holders(&self.settings);
        for app in self.holders.iter().filter(|holder| holder.asks) {
            if let Some(app) = &app.app
                && let Err(at) = self.seen.binary_search_by(|seen| {
                    (seen.name.to_lowercase(), &seen.id).cmp(&(app.name.to_lowercase(), &app.id))
                })
            {
                self.seen.insert(at, app.clone());
            }
        }
        // Nobody watches a locked computer.
        if self.system.session() != Session::Locked
            && self.holders.iter().any(|it| allows(&self.settings, it))
        {
            self.kept_on = Some(now);
        }
    }

    /// How long neither input nor an app that may has kept the screen on.
    fn quiet(&mut self, now: Instant) -> Duration {
        let idle = self.system.idle();
        self.kept_on
            .map_or(idle, |kept| idle.min(now.saturating_duration_since(kept)))
    }

    fn begin(&mut self, now: Instant, wakes_from: Instant) {
        (self.log)(&format!(
            "protection: the screen goes black; apps: {:?}",
            self.holders
        ));
        self.blackout = Some(Blackout {
            since: now,
            from: if std::mem::take(&mut self.dimmed) {
                DIM
            } else {
                0.0
            },
            wakes_from,
            turned_off: None,
        });
    }

    fn tick_black(&mut self, now: Instant) -> Duration {
        let Some(blackout) = &self.blackout else {
            return WATCH;
        };
        let (since, from, turned_off) = (blackout.since, blackout.from, blackout.turned_off);
        let can_wake = now.saturating_duration_since(blackout.wakes_from);
        if self.system.idle() < can_wake {
            self.wake();
            return WATCH;
        }
        let shown = now.saturating_duration_since(since);
        if shown < FADE {
            let faded = shown.as_secs_f32() / FADE.as_secs_f32();
            self.system.cover(from + (1.0 - from) * faded);
            return FADE_STEP;
        }
        // Each time, so that a display that joins is covered too.
        self.system.cover(1.0);
        let off_due = self.system.session() == Session::Locked
            || self
                .settings
                .off_after()
                .is_some_and(|off| self.quiet(now) >= off);
        if off_due
            && turned_off.is_none_or(|at| now - at >= OFF_AGAIN)
            && !self.system.displays_asleep()
        {
            (self.log)("protection: the displays turn off");
            self.system.turn_off();
            if let Some(blackout) = &mut self.blackout {
                blackout.turned_off = Some(now);
            }
            self.looked = None;
        }
        let off = self
            .blackout
            .as_ref()
            .is_some_and(|it| it.turned_off.is_some());
        if off && self.looked.is_none_or(|looked| now - looked >= WATCH) {
            self.looked = Some(now);
            self.holders = self.system.holders(&self.settings);
            let asked = self.holders.iter().any(|holder| holder.asks);
            self.system.keep_awake(asked);
        }
        WAKE_CHECK
    }

    fn undim(&mut self) {
        if std::mem::take(&mut self.dimmed) {
            self.system.uncover();
        }
    }

    /// Brings the screen back, if it is dimmed or black.
    fn wake(&mut self) {
        self.undim();
        if self.blackout.take().is_some() {
            self.kept_on = None;
            self.system.uncover();
            self.system.keep_awake(false);
            (self.log)("protection: the screen wakes");
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.wake();
    }
}
