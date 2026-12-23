//! Decides when the screen goes black, turns off, and comes back. It runs in
//! ticks and asks for the next one, and sees the computer through [`System`].

use super::{
    App, Protection,
    displays::Displays,
    policy::{Holder, allows},
};
use crate::identity::MonitorId;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant, SystemTime},
};

/// How long a choice of how dark to dim shows.
const PREVIEW: Duration = Duration::from_secs(2);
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
/// A gap that a short sleep leaves, or a busy computer.
const NAPPED: Duration = Duration::from_secs(10);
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
    /// The displays in use, by the name of the source that
    /// [`Connection`](crate::monitor::Connection) gives.
    fn displays(&mut self) -> Vec<String>;
    /// Darkens these displays and leaves every other one clear. `keyboard`
    /// takes the keyboard, so that the key that wakes the screen types
    /// nothing.
    fn shade(&mut self, shades: &[Shade], keyboard: bool);
    fn turn_off(&mut self);
    /// Keeps the computer itself from sleeping, or lets it again. The displays
    /// may turn off all the same.
    fn keep_awake(&mut self, awake: bool);
}

/// How dark a display is.
#[derive(Clone, Debug, PartialEq)]
pub struct Shade {
    pub display: String,
    /// From 0, clear, to 1, black.
    pub opacity: f32,
    /// It goes black, and takes the clicks on it. One that is only dimmed as
    /// a warning lets them through.
    pub black: bool,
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
        /// When displays go black, soonest first.
        black: Vec<Duration>,
        off: Option<Duration>,
        /// How many displays aren't protected.
        left_on: usize,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    Quiet,
    /// Somebody asked for it. `every` display goes black when none was one
    /// that shows black.
    Asked {
        every: bool,
    },
}

/// Some displays are black, or on their way to it.
struct Blackout {
    why: Why,
    /// Only input after this ends it.
    wakes_from: Instant,
    turned_off: Option<Instant>,
    displays: BTreeMap<String, Fade>,
}

#[derive(Clone, Copy)]
struct Fade {
    since: Instant,
    /// How dark the display was before.
    from: f32,
}

impl Fade {
    fn opacity(self, now: Instant) -> f32 {
        let faded = now.saturating_duration_since(self.since).as_secs_f32() / FADE.as_secs_f32();
        self.from + (1.0 - self.from) * faded.min(1.0)
    }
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
    displays: Displays,
    /// The displays that are dimmed as a warning, and how much.
    dimmed: BTreeMap<String, f32>,
    blackout: Option<Blackout>,
    /// How dark dimming is to be shown, and until when.
    preview: Option<(f32, Instant)>,
    /// Whether any display is darkened.
    shaded: bool,
    /// The user wants the computer kept awake, protected or not.
    stay_awake: bool,
    /// An app that asked for the screen to stay on relies on the computer
    /// staying awake, too, behind displays that are off.
    app_needs_awake: bool,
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
            displays: Displays::default(),
            dimmed: BTreeMap::new(),
            blackout: None,
            preview: None,
            shaded: false,
            stay_awake: false,
            app_needs_awake: false,
        }
    }

    pub fn configure(&mut self, settings: Protection) {
        if settings != self.settings {
            self.settings = settings;
            self.looked = None;
        }
    }

    /// Keeps the computer from sleeping, or lets it again. The screen goes dark
    /// as it would otherwise.
    pub fn stay_awake(&mut self, on: bool) {
        self.stay_awake = on;
        self.keep_awake();
    }

    fn keep_awake(&mut self) {
        self.system
            .keep_awake(self.stay_awake || self.app_needs_awake);
    }

    /// Takes the monitors just listed, each with the source it is shown on.
    pub fn connect(&mut self, monitors: impl IntoIterator<Item = (String, MonitorId)>) {
        self.displays.connect(monitors);
    }

    /// Looks at the computer and acts. Returns when to do so again.
    pub fn tick(&mut self, now: Instant, time: SystemTime) -> Duration {
        let gap = self
            .ticked
            .replace(time)
            .and_then(|ticked| time.duration_since(ticked).ok())
            .unwrap_or_default();
        // Waking the computer is use, though it may come without input.
        let slept = gap >= SLEPT;
        let away = self.system.session() == Session::Away;
        if slept || away {
            self.wake();
            self.kept_on = Some(now);
        }
        if gap >= NAPPED {
            // The system may drop the request when the user has it sleep.
            self.keep_awake();
        }
        if away {
            return WATCH;
        }
        if self.paused_until.is_some_and(|until| now >= until) {
            self.paused_until = None;
        }
        if let Some(blackout) = &self.blackout {
            let can_wake = now.saturating_duration_since(blackout.wakes_from);
            if self.system.idle() < can_wake {
                self.wake();
                return WATCH;
            }
        }
        self.displays.in_use = self.system.displays();
        let next = self.darken(now);
        if self.preview.is_some_and(|(_, until)| now >= until) {
            self.preview = None;
        }
        self.shade(now);
        let next = next.min(self.tick_black(now));
        self.preview
            .map_or(next, |(_, until)| next.min(until - now))
    }

    /// Dims and blackens the displays whose time has come. Returns when the
    /// next one is due.
    fn darken(&mut self, now: Instant) -> Duration {
        let plan = self.displays.plan(&self.settings);
        // A display that joins black ones is black at once.
        let undimmed = if self.is_black() { 1.0 } else { 0.0 };
        if let Some(blackout) = &mut self.blackout {
            for (display, first) in &plan.displays {
                let darkens = match blackout.why {
                    Why::Quiet => first.is_some(),
                    Why::Asked { every } => {
                        every || self.displays.shows_black(display, &self.settings)
                    }
                };
                if !darkens {
                    // It turned out to be a monitor that is to stay on.
                    blackout.displays.remove(display);
                } else if blackout.why != Why::Quiet && self.displays.in_use.contains(display) {
                    let fade = Fade {
                        since: now,
                        from: undimmed,
                    };
                    blackout.displays.entry(display.clone()).or_insert(fade);
                }
            }
            if blackout.displays.is_empty() && !self.displays.in_use.is_empty() {
                self.wake();
            }
        }
        let active = self.settings.enabled && self.paused_until.is_none();
        // The displays still to darken, with when they dim and go black.
        let waiting = plan
            .displays
            .into_iter()
            .filter(|(display, _)| active && self.fade(display).is_none())
            .filter_map(|(display, first)| {
                let first = first?;
                Some((display, self.settings.dimming.starts(first), first))
            })
            .collect::<Vec<_>>();
        let dimmed = std::mem::take(&mut self.dimmed);
        if waiting.is_empty() {
            if self.blackout.is_none() {
                self.kept_on = Some(now);
            }
            return WATCH;
        }
        if self.looked.is_none_or(|looked| now - looked >= WATCH) {
            self.look(now);
        }
        let mut quiet = self.quiet(now);
        let due = waiting.iter().any(|(display, warn, first)| {
            quiet >= *first || (quiet >= *warn && !dimmed.contains_key(display))
        });
        if due {
            // An app may have begun to keep the screen on since the last look.
            self.look(now);
            quiet = self.quiet(now);
        }
        let mut next = WATCH;
        for (display, warn, first) in waiting {
            if quiet >= first {
                let from = dimmed.get(&display).copied().unwrap_or(undimmed);
                self.begin(now, Why::Quiet)
                    .insert(display, Fade { since: now, from });
            } else if quiet >= warn {
                let shown = (quiet - warn).as_secs_f32() / DIM_FADE.as_secs_f32();
                let dim = opacity(self.settings.dimming.percent);
                self.dimmed.insert(display, dim * shown.min(1.0));
                let step = if shown < 1.0 { FADE_STEP } else { WAKE_CHECK };
                next = next.min(first - quiet).min(step);
            } else {
                next = next.min(warn - quiet);
            }
        }
        next
    }

    /// Shows the displays as dark as they now are.
    fn shade(&mut self, now: Instant) {
        let in_use = &self.displays.in_use;
        let shades = in_use
            .iter()
            .filter_map(|display| {
                let (opacity, black) = match self.fade(display) {
                    Some(fade) => (fade.opacity(now), true),
                    None => {
                        let dimmed = self.dimmed.get(display).copied();
                        let preview = self.preview.map(|(opacity, _)| opacity);
                        (preview.or(dimmed)?, false)
                    }
                };
                Some(Shade {
                    display: display.clone(),
                    opacity,
                    black,
                })
            })
            .collect::<Vec<_>>();
        if shades.is_empty() {
            self.clear();
            return;
        }
        // While a display stays on, somebody may type there.
        let keyboard = in_use.iter().all(|display| self.fade(display).is_some());
        self.system.shade(&shades, keyboard);
        self.shaded = true;
    }

    fn clear(&mut self) {
        if std::mem::take(&mut self.shaded) {
            self.system.shade(&[], false);
        }
    }

    fn fade(&self, display: &str) -> Option<Fade> {
        self.blackout.as_ref()?.displays.get(display).copied()
    }

    fn is_black(&self) -> bool {
        self.blackout
            .as_ref()
            .is_some_and(|blackout| !blackout.displays.is_empty())
    }

    /// Covers the screen at once, whatever keeps it on, but for the monitors
    /// that never show black.
    pub fn black_now(&mut self, now: Instant) {
        if self.blackout.is_none() {
            self.displays.in_use = self.system.displays();
            let every = !self
                .displays
                .in_use
                .iter()
                .any(|display| self.displays.shows_black(display, &self.settings));
            self.begin(now + SETTLE, Why::Asked { every });
        }
    }

    /// Dims the screen for a moment, to show how dark `percent` is.
    pub fn preview(&mut self, now: Instant, percent: u32) {
        self.preview = Some((opacity(percent), now + PREVIEW));
    }

    pub fn pause(&mut self, now: Instant) {
        self.paused_until = Some(now + PAUSE);
    }

    pub fn resume(&mut self) {
        self.paused_until = None;
    }

    #[must_use]
    pub fn status(&self, now: Instant) -> Status {
        let plan = self.displays.plan(&self.settings);
        let mut black = plan
            .displays
            .iter()
            .filter_map(|(_, first)| *first)
            .collect::<Vec<_>>();
        if !self.settings.enabled || (black.is_empty() && plan.left_on == 0) {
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
        black.retain(|black| plan.off.is_none_or(|off| *black < off));
        black.sort_unstable();
        black.dedup();
        Status::Ready {
            black,
            off: plan.off,
            left_on: plan.left_on,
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

    /// Begins a black screen, unless there is one. Returns the displays that
    /// show it.
    fn begin(&mut self, wakes_from: Instant, why: Why) -> &mut BTreeMap<String, Fade> {
        if self.blackout.is_none() {
            (self.log)(&format!(
                "protection: the screen goes black; apps: {:?}",
                self.holders
            ));
        }
        let blackout = self.blackout.get_or_insert_with(|| Blackout {
            why,
            wakes_from,
            turned_off: None,
            displays: BTreeMap::new(),
        });
        &mut blackout.displays
    }

    /// Turns the displays off once it is time.
    fn tick_black(&mut self, now: Instant) -> Duration {
        let Some(blackout) = &self.blackout else {
            return WATCH;
        };
        let turned_off = blackout.turned_off;
        if blackout.displays.values().any(|it| it.opacity(now) < 1.0) {
            return FADE_STEP;
        }
        let off = self.displays.plan(&self.settings).off;
        // Nobody watches a locked computer, nor a monitor that is to stay on.
        let off_due = self.system.session() == Session::Locked
            || off.is_some_and(|off| self.quiet(now) >= off);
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
        if off {
            if self.looked.is_none_or(|looked| now - looked >= WATCH) {
                self.looked = Some(now);
                // Not `look`: an app that keeps the screen on would start the
                // time to turning off again.
                self.holders = self.system.holders(&self.settings);
            }
            if self.looked == Some(now) {
                self.app_needs_awake = self.holders.iter().any(|holder| holder.asks);
                self.keep_awake();
            }
        }
        WAKE_CHECK
    }

    /// Brings the screen back, if it is dimmed or black.
    fn wake(&mut self) {
        self.dimmed.clear();
        self.clear();
        if self.blackout.take().is_some() {
            self.kept_on = None;
            self.app_needs_awake = false;
            self.keep_awake();
            (self.log)("protection: the screen wakes");
        }
    }
}

fn opacity(percent: u32) -> f32 {
    percent as f32 / 100.0
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.wake();
        self.stay_awake(false);
    }
}
