use crate::policy::{app, caffeine, protection, video};
use monitor_automation::{
    identity::MonitorId,
    protection::{
        Access, Dimming, MonitorRule, OtherApps, Protection,
        guard::{Guard, PAUSE, Session, Shade, Status, System},
        policy::Holder,
    },
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);
/// The display every test has, and one that some add.
const LEFT: &str = "left";
const RIGHT: &str = "right";

struct Computer {
    now: Instant,
    input: Instant,
    holders: Vec<Holder>,
    session: Session,
    asleep: bool,
    displays: Vec<String>,
    shades: Vec<Shade>,
    takes_keyboard: bool,
    /// How often the displays were told to turn off.
    turned_off: usize,
    kept_awake: bool,
}

impl Computer {
    fn shade(&self, display: &str) -> Option<&Shade> {
        self.shades.iter().find(|shade| shade.display == display)
    }

    fn opacity(&self, display: &str) -> f32 {
        self.shade(display).map_or(0.0, |shade| shade.opacity)
    }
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

    fn displays(&mut self) -> Vec<String> {
        self.0.borrow().displays.clone()
    }

    fn shade(&mut self, shades: &[Shade], keyboard: bool) {
        let mut computer = self.0.borrow_mut();
        computer.shades = shades.to_vec();
        computer.takes_keyboard = keyboard;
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
            displays: vec![LEFT.to_owned()],
            shades: Vec::new(),
            takes_keyboard: false,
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

    /// Every display is black, and no key reaches an app.
    fn is_black(&self) -> bool {
        let computer = self.computer.borrow();
        computer.takes_keyboard && computer.displays.iter().all(|it| self.black(it))
    }

    fn is_clear(&self) -> bool {
        self.computer.borrow().shades.is_empty()
    }

    /// Darker, but still in use.
    fn is_dimmed(&self) -> bool {
        let computer = self.computer.borrow();
        !computer.takes_keyboard && computer.displays.iter().all(|it| self.dimmed(it))
    }

    fn black(&self, display: &str) -> bool {
        let computer = self.computer.borrow();
        let shade = computer.shade(display);
        shade.is_some_and(|shade| shade.black && shade.opacity == 1.0)
    }

    fn dimmed(&self, display: &str) -> bool {
        let computer = self.computer.borrow();
        let shade = computer.shade(display);
        shade.is_some_and(|shade| !shade.black && shade.opacity < 0.5)
    }

    fn clear(&self, display: &str) -> bool {
        self.computer.borrow().shade(display).is_none()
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
fn the_screen_dims_as_early_and_as_much_as_set_or_not_at_all() {
    let dimming = |seconds_before, percent| Protection {
        dimming: Dimming {
            seconds_before,
            percent,
        },
        ..defaults()
    };
    let mut early = Simulation::new(dimming(Some(120), 50));
    early.pass(3 * MINUTE - SECOND);
    assert!(early.is_clear());
    early.pass(3 * SECOND);
    assert_eq!(early.computer.borrow().opacity(LEFT), 0.5);
    early.pass(2 * MINUTE + 2 * SECOND);
    assert!(early.is_black());

    let mut never = Simulation::new(dimming(None, 50));
    never.pass(5 * MINUTE - SECOND);
    assert!(never.is_clear());
    never.pass(4 * SECOND);
    assert!(never.is_black());
}

#[test]
fn a_preview_of_the_dimming_shows_for_a_moment_while_the_mouse_moves() {
    let mut simulation = Simulation::new(Protection::default());
    let now = simulation.now();
    simulation.guard.preview(now, 80);
    simulation.pass(SECOND);
    simulation.use_mouse();
    simulation.pass(SECOND / 2);
    assert_eq!(simulation.computer.borrow().opacity(LEFT), 0.8);
    assert!(!simulation.computer.borrow().takes_keyboard);
    simulation.pass(SECOND);
    assert!(simulation.is_clear());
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
    let mut before = simulation.computer.borrow().opacity(LEFT);
    while !simulation.is_black() {
        simulation.pass(SECOND / 20);
        let cover = simulation.computer.borrow().opacity(LEFT);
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
fn a_computer_kept_awake_goes_black_and_turns_its_displays_off_all_the_same() {
    let mut simulation = Simulation::new(defaults());
    simulation.guard.stay_awake(true);
    let awake = |simulation: &Simulation| simulation.computer.borrow().kept_awake;
    simulation.pass(5 * MINUTE + 4 * SECOND);
    assert!(simulation.is_black());
    simulation.pass(26 * MINUTE);
    assert_eq!(simulation.turned_off(), 1);
    assert!(awake(&simulation), "though no app asks");

    simulation.use_mouse();
    simulation.pass(SECOND);
    assert!(simulation.is_clear());
    assert!(awake(&simulation), "after the screen came back");

    simulation.guard.stay_awake(false);
    assert!(!awake(&simulation));
}

#[test]
fn an_app_that_needs_the_computer_awake_keeps_it_so_when_the_user_stops() {
    let mut simulation = Simulation::new(defaults());
    simulation.guard.stay_awake(true);
    simulation.hold(&[caffeine()]);
    simulation.pass(31 * MINUTE);
    assert_eq!(simulation.turned_off(), 1);
    simulation.guard.stay_awake(false);
    assert!(simulation.computer.borrow().kept_awake);
}

#[test]
fn a_guard_that_ends_lets_the_computer_sleep() {
    let mut simulation = Simulation::new(Protection::default());
    simulation.guard.stay_awake(true);
    let computer = Rc::clone(&simulation.computer);
    assert!(computer.borrow().kept_awake);
    drop(simulation);
    assert!(!computer.borrow().kept_awake);
}

#[test]
fn a_computer_the_user_had_sleep_is_kept_awake_again_once_it_wakes() {
    let mut simulation = Simulation::new(defaults());
    simulation.guard.stay_awake(true);
    simulation.pass(SECOND);
    // The system dropped the request.
    simulation.computer.borrow_mut().kept_awake = false;
    simulation.time += 20 * SECOND;
    simulation.pass(MINUTE);
    assert!(simulation.computer.borrow().kept_awake);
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
            black: vec![5 * MINUTE],
            off: Some(30 * MINUTE),
            left_on: 0,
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
    assert!(computer.borrow().shades.is_empty());
}

/// Two monitors under the default times, the right one with `rule`.
fn two_monitors(rule: MonitorRule) -> Simulation {
    let mut simulation = Simulation::new(with_rule(rule));
    simulation.computer.borrow_mut().displays.push(RIGHT.into());
    simulation.guard.connect(both());
    simulation
}

fn with_rule(rule: MonitorRule) -> Protection {
    let mut settings = defaults();
    settings.monitors.insert(monitor(RIGHT), rule);
    settings
}

fn both() -> [(String, MonitorId); 2] {
    [LEFT, RIGHT].map(|display| (display.to_owned(), monitor(display)))
}

fn monitor(display: &str) -> MonitorId {
    let id = format!("XEX-EXAMPLE-{}", display.to_uppercase());
    id.parse().expect("a valid monitor ID")
}

#[test]
fn a_monitor_goes_black_at_its_own_time_and_input_wakes_all() {
    let mut simulation = two_monitors(MonitorRule::BlackAfterSeconds(10 * 60));
    simulation.pass(6 * MINUTE);
    assert!(simulation.black(LEFT) && simulation.clear(RIGHT));
    assert!(
        !simulation.computer.borrow().takes_keyboard,
        "one can type on the display that is on"
    );
    simulation.pass(4 * MINUTE - 10 * SECOND);
    assert!(simulation.black(LEFT) && simulation.dimmed(RIGHT));
    simulation.pass(MINUTE);
    assert!(simulation.is_black());
    simulation.pass(20 * MINUTE);
    assert_eq!(simulation.turned_off(), 1);

    simulation.use_mouse();
    simulation.pass(SECOND);
    assert!(simulation.is_clear());
}

#[test]
fn a_video_that_starts_while_one_monitor_is_black_keeps_the_other_on() {
    let mut simulation = two_monitors(MonitorRule::BlackAfterSeconds(10 * 60));
    simulation.pass(6 * MINUTE);
    simulation.hold(&[video()]);
    simulation.pass(60 * MINUTE);
    assert!(simulation.black(LEFT) && simulation.clear(RIGHT));
    assert_eq!(simulation.turned_off(), 0);
}

#[test]
fn a_monitor_that_is_not_protected_stays_on_and_the_others_black() {
    let mut simulation = two_monitors(MonitorRule::Unprotected);
    simulation.pass(3 * 60 * MINUTE);
    assert!(simulation.black(LEFT) && simulation.clear(RIGHT));
    assert_eq!(simulation.turned_off(), 0);

    simulation.computer.borrow_mut().session = Session::Locked;
    simulation.pass(SECOND);
    assert_eq!(simulation.turned_off(), 1, "nobody watches a locked one");
}

#[test]
fn black_takes_the_place_of_off_when_a_monitor_is_to_stay_on() {
    let mut simulation = two_monitors(MonitorRule::Unprotected);
    let mut settings = with_rule(MonitorRule::Unprotected);
    settings.black_after_seconds = None;
    simulation.guard.configure(settings);
    simulation.pass(29 * MINUTE);
    assert!(simulation.is_clear());
    simulation.pass(2 * MINUTE);
    assert!(simulation.black(LEFT) && simulation.clear(RIGHT));
}

#[test]
fn a_monitor_that_only_turns_off_shows_no_black_screen_before() {
    let mut simulation = two_monitors(MonitorRule::OnlyOff);
    simulation.pass(29 * MINUTE);
    assert!(simulation.black(LEFT) && simulation.clear(RIGHT));
    simulation.pass(2 * MINUTE);
    assert_eq!(simulation.turned_off(), 1);
}

#[test]
fn a_black_screen_on_request_leaves_the_monitors_on_that_never_show_one() {
    let mut simulation = two_monitors(MonitorRule::Unprotected);
    let ask = |simulation: &mut Simulation| {
        let now = simulation.now();
        simulation.guard.black_now(now);
        simulation.next = now;
        simulation.pass(5 * SECOND);
    };
    ask(&mut simulation);
    assert!(simulation.black(LEFT) && simulation.clear(RIGHT));

    simulation.use_mouse();
    simulation.pass(SECOND);
    simulation.computer.borrow_mut().displays = vec![RIGHT.to_owned()];
    ask(&mut simulation);
    assert!(simulation.is_black(), "there is no other to darken");
}

#[test]
fn a_monitor_left_out_of_a_black_screen_on_request_stays_out_when_the_other_goes() {
    let mut simulation = two_monitors(MonitorRule::Unprotected);
    let now = simulation.now();
    simulation.guard.black_now(now);
    simulation.pass(5 * SECOND);
    assert!(simulation.black(LEFT) && simulation.clear(RIGHT));
    simulation.computer.borrow_mut().displays = vec![RIGHT.to_owned()];
    simulation.pass(MINUTE);
    assert!(simulation.clear(RIGHT));
}

#[test]
fn a_monitor_that_only_turns_off_stays_on_beside_one_that_is_not_protected() {
    let mut settings = with_rule(MonitorRule::Unprotected);
    settings
        .monitors
        .insert(monitor(LEFT), MonitorRule::OnlyOff);
    let mut simulation = two_monitors(MonitorRule::Unprotected);
    simulation.guard.configure(settings);
    simulation.pass(60 * MINUTE);
    assert!(simulation.is_clear());
    assert_eq!(simulation.turned_off(), 0);
    assert!(matches!(
        simulation.guard.status(simulation.now()),
        Status::Ready { left_on: 2, .. }
    ));
}

#[test]
fn a_monitor_that_joins_black_ones_follows_its_own_rule_once_known() {
    let mut simulation = Simulation::new(with_rule(MonitorRule::Unprotected));
    simulation.pass(6 * MINUTE);
    simulation.computer.borrow_mut().displays.push(RIGHT.into());
    simulation.pass(SECOND / 2);
    assert!(simulation.is_black(), "it is like any other at first");
    simulation.guard.connect(both());
    simulation.pass(SECOND / 2);
    assert!(simulation.black(LEFT) && simulation.clear(RIGHT));
}

#[test]
fn monitors_that_show_the_same_picture_are_protected_as_the_most_delicate_needs() {
    let mut simulation = Simulation::new(with_rule(MonitorRule::Unprotected));
    simulation
        .guard
        .connect(both().map(|(_, id)| (LEFT.to_owned(), id)));
    simulation.pass(6 * MINUTE);
    assert!(simulation.is_black());
}

#[test]
fn the_status_tells_the_times_of_all_monitors() {
    let ready = |simulation: &mut Simulation| {
        simulation.pass(SECOND);
        match simulation.guard.status(simulation.now()) {
            Status::Ready {
                black,
                off,
                left_on,
                ..
            } => (black, off, left_on),
            other => panic!("{other:?}"),
        }
    };
    let mut own = two_monitors(MonitorRule::BlackAfterSeconds(10 * 60));
    assert_eq!(
        ready(&mut own),
        (vec![5 * MINUTE, 10 * MINUTE], Some(30 * MINUTE), 0)
    );
    let mut left_on = two_monitors(MonitorRule::Unprotected);
    assert_eq!(ready(&mut left_on), (vec![5 * MINUTE], None, 1));
}
