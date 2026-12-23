use crate::policy::{app, caffeine, protection, video};
use monitor_automation::protection::{
    Access, OtherApps, Protection,
    guard::{Guard, PAUSE, Session, Status, System},
    policy::Holder,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);

struct Computer {
    now: Instant,
    input: Instant,
    holders: Vec<Holder>,
    session: Session,
    asleep: bool,
    /// How black the screen is.
    cover: f32,
    /// Whether the cover takes the keys and clicks.
    stops_input: bool,
    /// How often the displays were told to turn off.
    turned_off: usize,
    kept_awake: bool,
}

struct Fake(Rc<RefCell<Computer>>);

impl System for Fake {
    fn idle(&mut self) -> Duration {
        let computer = self.0.borrow();
        computer.now - computer.input
    }

    fn holders(&mut self, _: &Protection) -> Vec<Holder> {
        self.0.borrow().holders.clone()
    }

    fn session(&self) -> Session {
        self.0.borrow().session
    }

    fn displays_asleep(&self) -> bool {
        self.0.borrow().asleep
    }

    fn dim(&mut self, opacity: f32) {
        let mut computer = self.0.borrow_mut();
        computer.cover = opacity;
        computer.stops_input = false;
    }

    fn cover(&mut self, opacity: f32) {
        let mut computer = self.0.borrow_mut();
        computer.cover = opacity;
        computer.stops_input = true;
    }

    fn uncover(&mut self) {
        self.0.borrow_mut().cover = 0.0;
    }

    fn turn_off(&mut self) {
        let mut computer = self.0.borrow_mut();
        computer.turned_off += 1;
        computer.asleep = true;
    }

    fn keep_awake(&mut self, awake: bool) {
        self.0.borrow_mut().kept_awake = awake;
    }
}

/// A guarded computer that was just used, on a clock the test moves.
struct Simulation {
    computer: Rc<RefCell<Computer>>,
    guard: Guard,
    next: Instant,
    time: SystemTime,
}

impl Simulation {
    fn new(settings: Protection) -> Self {
        let now = Instant::now();
        let computer = Rc::new(RefCell::new(Computer {
            now,
            input: now,
            holders: Vec::new(),
            session: Session::InUse,
            asleep: false,
            cover: 0.0,
            stops_input: false,
            turned_off: 0,
            kept_awake: false,
        }));
        let mut guard = Guard::new(Box::new(Fake(Rc::clone(&computer))), Box::new(|_| {}));
        guard.configure(settings);
        Self {
            computer,
            guard,
            next: now,
            time: SystemTime::now(),
        }
    }

    fn now(&self) -> Instant {
        self.computer.borrow().now
    }

    /// Lets `time` pass, ticking the guard whenever it asked for it.
    fn pass(&mut self, time: Duration) {
        let end = self.now() + time;
        while self.next <= end {
            self.computer.borrow_mut().now = self.next;
            let wait = self.guard.tick(self.next, self.time);
            assert!(wait > Duration::ZERO, "the guard must not spin");
            self.next += wait;
            self.time += wait;
        }
        self.computer.borrow_mut().now = end;
    }

    fn use_mouse(&mut self) {
        let mut computer = self.computer.borrow_mut();
        computer.input = computer.now;
        computer.asleep = false;
    }

    fn hold(&mut self, holders: &[Holder]) {
        self.computer.borrow_mut().holders = holders.to_vec();
    }

    fn is_black(&self) -> bool {
        self.computer.borrow().cover == 1.0
    }

    fn is_clear(&self) -> bool {
        self.computer.borrow().cover == 0.0
    }

    /// Darker, but still in use.
    fn is_dimmed(&self) -> bool {
        let computer = self.computer.borrow();
        computer.cover > 0.0 && computer.cover < 0.5 && !computer.stops_input
    }

    fn turned_off(&self) -> usize {
        self.computer.borrow().turned_off
    }
}

/// Black after 5 minutes, off after 30.
fn defaults() -> Protection {
    protection(OtherApps::WhenWatching, &[])
}

#[test]
fn the_screen_goes_black_and_later_off_and_input_brings_it_back() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(5 * MINUTE - SECOND);
    assert!(!simulation.is_black());
    simulation.pass(4 * SECOND);
    assert!(simulation.is_black());

    simulation.use_mouse();
    simulation.pass(SECOND / 4);
    assert!(simulation.is_clear(), "it wakes at once");

    simulation.pass(30 * MINUTE - SECOND);
    assert!(simulation.is_black());
    assert_eq!(simulation.turned_off(), 0);
    simulation.pass(2 * SECOND);
    assert_eq!(simulation.turned_off(), 1);
    simulation.pass(60 * MINUTE);
    assert_eq!(
        simulation.turned_off(),
        1,
        "displays that are off are left alone"
    );

    simulation.use_mouse();
    simulation.pass(SECOND);
    assert!(simulation.is_clear());
}

#[test]
fn a_tool_that_keeps_the_computer_awake_does_not_save_the_screen_but_a_video_does() {
    let mut simulation = Simulation::new(defaults());
    simulation.hold(&[caffeine()]);
    simulation.pass(6 * MINUTE);
    assert!(simulation.is_black());

    simulation.use_mouse();
    simulation.hold(&[caffeine(), video()]);
    simulation.pass(3 * 60 * MINUTE);
    assert!(simulation.is_clear());
    assert_eq!(simulation.turned_off(), 0);
}

#[test]
fn the_time_starts_anew_when_a_video_ends() {
    let mut simulation = Simulation::new(defaults());
    simulation.hold(&[video()]);
    simulation.pass(2 * 60 * MINUTE);
    simulation.hold(&[]);
    simulation.pass(4 * MINUTE);
    assert!(simulation.is_clear());
    simulation.pass(2 * MINUTE);
    assert!(simulation.is_black());
}

#[test]
fn a_video_that_starts_just_before_the_screen_goes_black_keeps_it_on() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(5 * MINUTE - SECOND);
    simulation.hold(&[video()]);
    simulation.pass(5 * MINUTE);
    assert!(simulation.is_clear());
}

#[test]
fn the_screen_dims_half_a_minute_before_it_goes_black_and_any_input_undoes_it() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(4 * MINUTE + 29 * SECOND);
    assert!(simulation.is_clear());
    simulation.pass(3 * SECOND);
    assert!(simulation.is_dimmed());
    simulation.pass(27 * SECOND);
    assert!(simulation.is_dimmed());

    simulation.use_mouse();
    simulation.pass(SECOND / 4);
    assert!(simulation.is_clear());
    simulation.pass(4 * MINUTE);
    assert!(simulation.is_clear(), "the time starts anew");
}

#[test]
fn a_video_that_starts_while_the_screen_is_dimmed_brightens_it() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(4 * MINUTE + 35 * SECOND);
    assert!(simulation.is_dimmed());
    simulation.hold(&[video()]);
    simulation.pass(6 * SECOND);
    assert!(simulation.is_clear());
}

#[test]
fn a_dimmed_screen_only_gets_darker_on_its_way_to_black() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(4 * MINUTE + 40 * SECOND);
    let mut before = simulation.computer.borrow().cover;
    while !simulation.is_black() {
        simulation.pass(SECOND / 20);
        let cover = simulation.computer.borrow().cover;
        assert!(cover >= before, "{before} then {cover}");
        before = cover;
    }
}

#[test]
fn turning_protection_off_while_the_screen_is_dimmed_brightens_it() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(4 * MINUTE + 40 * SECOND);
    simulation.guard.configure(Protection::default());
    simulation.pass(SECOND);
    assert!(simulation.is_clear());
}

#[test]
fn moving_the_mouse_during_the_fade_keeps_the_screen_on() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(5 * MINUTE + SECOND / 2);
    assert!(!simulation.is_clear() && !simulation.is_black());
    simulation.use_mouse();
    simulation.pass(SECOND);
    assert!(simulation.is_clear());
}

#[test]
fn either_stage_works_without_the_other() {
    let mut black_only = Simulation::new(Protection {
        off_after_seconds: None,
        ..defaults()
    });
    black_only.pass(10 * 60 * MINUTE);
    assert!(black_only.is_black());
    assert_eq!(black_only.turned_off(), 0);

    let mut off_only = Simulation::new(Protection {
        black_after_seconds: None,
        off_after_seconds: Some(120),
        ..defaults()
    });
    off_only.pass(MINUTE);
    assert!(off_only.is_clear());
    off_only.pass(MINUTE + 3 * SECOND);
    assert_eq!(off_only.turned_off(), 1);

    let mut neither = Simulation::new(Protection {
        black_after_seconds: None,
        off_after_seconds: None,
        ..defaults()
    });
    neither.pass(10 * 60 * MINUTE);
    assert!(neither.is_clear());
}

#[test]
fn displays_something_else_turned_on_are_turned_off_again() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(31 * MINUTE);
    simulation.computer.borrow_mut().asleep = false;
    simulation.pass(2 * MINUTE);
    assert!(simulation.is_black(), "they show black meanwhile");
    assert_eq!(simulation.turned_off(), 2);
}

#[test]
fn a_locked_screen_turns_off_as_it_can_not_be_covered_whatever_plays() {
    let mut simulation = Simulation::new(defaults());
    simulation.hold(&[video()]);
    simulation.computer.borrow_mut().session = Session::Locked;
    simulation.pass(5 * MINUTE + 5 * SECOND);
    assert_eq!(simulation.turned_off(), 1);
}

#[test]
fn waking_the_computer_counts_as_use_also_without_input() {
    // One clock stops while the computer sleeps on macOS and runs on Windows.
    for runs in [false, true] {
        let mut simulation = Simulation::new(defaults());
        simulation.pass(6 * MINUTE);
        assert!(simulation.is_black());
        simulation.time += 8 * 60 * MINUTE;
        if runs {
            simulation.next += 8 * 60 * MINUTE;
            simulation.computer.borrow_mut().now = simulation.next;
        }
        simulation.pass(4 * MINUTE);
        assert!(simulation.is_clear());
        assert_eq!(simulation.turned_off(), 0);
        simulation.pass(2 * MINUTE);
        assert!(simulation.is_black());
    }
}

#[test]
fn another_users_session_is_left_alone() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(6 * MINUTE);
    simulation.computer.borrow_mut().session = Session::Away;
    simulation.pass(3 * 60 * MINUTE);
    assert!(simulation.is_clear());
    assert_eq!(simulation.turned_off(), 0);
}

#[test]
fn the_computer_stays_awake_behind_displays_turned_off_while_an_app_asks() {
    let mut simulation = Simulation::new(defaults());
    simulation.hold(&[caffeine()]);
    simulation.pass(31 * MINUTE);
    assert_eq!(simulation.turned_off(), 1);
    assert!(simulation.computer.borrow().kept_awake);
    simulation.hold(&[]);
    simulation.pass(10 * SECOND);
    assert!(!simulation.computer.borrow().kept_awake);

    simulation.hold(&[caffeine()]);
    simulation.pass(10 * SECOND);
    assert!(simulation.computer.borrow().kept_awake);
    simulation.use_mouse();
    simulation.pass(SECOND);
    assert!(!simulation.computer.borrow().kept_awake);
}

#[test]
fn a_black_screen_on_request_ignores_the_hand_leaving_the_mouse() {
    let mut simulation = Simulation::new(defaults());
    simulation.hold(&[video()]);
    simulation.pass(MINUTE);
    let now = simulation.now();
    simulation.guard.black_now(now);
    simulation.next = now;
    simulation.pass(SECOND);
    simulation.use_mouse();
    simulation.pass(MINUTE);
    assert!(simulation.is_black());
    simulation.use_mouse();
    simulation.pass(SECOND);
    assert!(simulation.is_clear());
    simulation.pass(MINUTE);
    assert!(simulation.is_clear());
}

#[test]
fn a_pause_holds_for_an_hour_and_the_time_starts_anew_after_it() {
    let mut simulation = Simulation::new(defaults());
    let now = simulation.now();
    simulation.guard.pause(now);
    simulation.pass(PAUSE - MINUTE);
    assert_eq!(
        simulation.guard.status(simulation.now()),
        Status::Paused(MINUTE)
    );
    simulation.pass(5 * MINUTE);
    assert!(simulation.is_clear());
    simulation.pass(3 * MINUTE);
    assert!(simulation.is_black());
}

#[test]
fn turned_off_protection_does_nothing_and_turning_it_on_starts_the_time() {
    let mut simulation = Simulation::new(Protection {
        enabled: false,
        ..defaults()
    });
    simulation.pass(60 * MINUTE);
    assert!(simulation.is_clear());
    assert_eq!(simulation.guard.status(simulation.now()), Status::Off);

    simulation.guard.configure(defaults());
    simulation.pass(4 * MINUTE);
    assert!(simulation.is_clear());
    simulation.pass(2 * MINUTE);
    assert!(simulation.is_black());
}

#[test]
fn the_status_names_the_apps_that_keep_the_screen_on_and_those_ignored() {
    let mut simulation = Simulation::new(defaults());
    simulation.hold(&[caffeine()]);
    simulation.pass(SECOND);
    assert_eq!(
        simulation.guard.status(simulation.now()),
        Status::Ready {
            black: Some(5 * MINUTE),
            off: Some(30 * MINUTE),
            ignored: vec!["Caffeine".to_owned()],
        }
    );
    simulation.hold(&[caffeine(), video()]);
    simulation.pass(6 * SECOND);
    assert_eq!(
        simulation.guard.status(simulation.now()),
        Status::KeptOn(vec!["Browser".to_owned()])
    );

    simulation.guard.configure(protection(
        OtherApps::WhenWatching,
        &[("Browser", Access::Block), ("Caffeine", Access::Allow)],
    ));
    assert_eq!(
        simulation.guard.status(simulation.now()),
        Status::KeptOn(vec!["Caffeine".to_owned()]),
        "a new rule counts at once"
    );
}

#[test]
fn apps_that_asked_stay_known_after_they_stop() {
    let mut simulation = Simulation::new(defaults());
    simulation.hold(&[video(), caffeine(), Holder::of(app("Terminal"))]);
    simulation.pass(SECOND);
    simulation.hold(&[caffeine()]);
    simulation.pass(10 * SECOND);
    let seen = simulation
        .guard
        .seen()
        .into_iter()
        .map(|seen| (seen.app.name, seen.asks_now))
        .collect::<Vec<_>>();
    assert_eq!(
        seen,
        [("Browser".to_owned(), false), ("Caffeine".to_owned(), true)]
    );
}

#[test]
fn quitting_uncovers_the_screen() {
    let mut simulation = Simulation::new(defaults());
    simulation.pass(6 * MINUTE);
    assert!(simulation.is_black());
    let computer = Rc::clone(&simulation.computer);
    drop(simulation);
    assert_eq!(computer.borrow().cover, 0.0);
}
