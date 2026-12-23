//! OLED protection in Settings, and as the tray app runs it.

use crate::support::{World, app, look, monitor_id};
use cpui::Ui;
use cpui_test::{Harness, Role, Setup};
use monitor_automation::{
    config::Config,
    protection::{
        Access, AppRule, Dimming, MonitorRule, OtherApps, Protection, guard::Status, policy::Holder,
    },
    tray::{
        protection_view::protection_section,
        settings_model::CaptureInput,
        ui::settings_window::{CaptureNative, SettingsWindow},
    },
};
use std::{collections::BTreeMap, time::Duration};

#[test]
fn protection_turned_on_in_settings_applies_once_it_is_saved() {
    let world = World::new(Ok(Config::default()));
    let mut harness = settings(&world);
    let switch = harness.all(Role::Switch)[1].center();
    harness.click_at(switch);
    harness.frame();
    let status = |harness: &Harness<SettingsApp>| harness.app.coordinator.protector().status();
    assert_eq!(status(&harness), Status::Off);

    harness.click(Role::Button, "Save");
    assert!(world.storage.borrow().saved[0].protection.enabled);
    assert!(matches!(status(&harness), Status::Ready { .. }));
}

#[test]
fn an_app_that_asked_can_be_blocked_and_another_added() {
    let world = World::new(Ok(enabled(Protection::default())));
    *world.guarded.holders.borrow_mut() = vec![Holder {
        asks: true,
        ..Holder::of(app("Caffeine"))
    }];
    let mut harness = settings(&world);
    harness.get(Role::Label, "Caffeine");
    harness.get(Role::Label, "Asks to keep the screen on now.");

    choose(&mut harness, 5, "Block");
    choose(&mut harness, 6, "Player");
    harness.click(Role::Button, "Save");

    let rule = |name: &str, access| {
        let app = app(name);
        let rule = AppRule {
            name: app.name,
            access,
        };
        (app.id, rule)
    };
    assert_eq!(
        world.storage.borrow().saved[0].protection.apps,
        BTreeMap::from([
            rule("Caffeine", Access::Block),
            rule("Player", Access::Allow)
        ])
    );
}

#[test]
fn a_rule_can_be_taken_back_and_the_delays_changed() {
    let app = app("Player");
    let rule = AppRule {
        name: app.name,
        access: Access::Allow,
    };
    let world = World::new(Ok(enabled(Protection {
        black_after_seconds: Some(90),
        apps: BTreeMap::from([(app.id, rule)]),
        ..Protection::default()
    })));
    let mut harness = settings(&world);
    choose(&mut harness, 0, "2 minutes");
    choose(&mut harness, 1, "Never");
    choose(&mut harness, 4, "Only apps allowed below");
    choose(&mut harness, 5, "Default");
    harness.click(Role::Button, "Save");

    assert_eq!(
        world.storage.borrow().saved[0].protection,
        Protection {
            enabled: true,
            black_after_seconds: Some(120),
            off_after_seconds: None,
            dimming: Dimming::default(),
            other_apps: OtherApps::Never,
            apps: BTreeMap::new(),
            monitors: BTreeMap::new(),
        }
    );
}

#[test]
fn the_dimming_can_be_set_and_its_strength_shows_at_once() {
    let world = World::new(Ok(enabled(Protection::default())));
    let mut harness = settings(&world);
    choose(&mut harness, 2, "1 minute before");
    world.guarded.tick();
    assert_eq!(world.guarded.cover.get(), None);
    choose(&mut harness, 3, "50%");
    world.guarded.tick();
    assert_eq!(world.guarded.cover.get(), Some(0.5));
    harness.click(Role::Button, "Save");
    assert_eq!(
        world.storage.borrow().saved[0].protection.dimming,
        Dimming {
            seconds_before: Some(60),
            percent: 50,
        }
    );

    choose(&mut harness, 2, "Never");
    let labels = harness.all(Role::Label);
    assert!(
        !labels
            .iter()
            .any(|it| it.name() == Some("How dark it dims"))
    );
}

#[test]
fn a_monitor_set_apart_in_settings_is_left_on() {
    let world = World::new(Ok(enabled(Protection::default())));
    let mut harness = settings(&world);
    world.connect(&mut harness.app.coordinator, &["0001"]);
    harness.settle();
    let last = harness.all(Role::ComboBox).len() - 1;
    choose(&mut harness, last, "Not protected");
    harness.click(Role::Button, "Save");
    assert_eq!(
        world.storage.borrow().saved[0].protection.monitors,
        BTreeMap::from([(monitor_id("0001"), MonitorRule::Unprotected)])
    );

    world.guarded.idle.set(Duration::from_secs(60 * 60));
    world.guarded.tick();
    assert_eq!(world.guarded.cover.get(), None);
}

#[test]
fn settings_read_again_are_followed() {
    let world = World::new(Ok(Config::default()));
    let mut coordinator = world.coordinator();
    assert_eq!(coordinator.protector().status(), Status::Off);
    world.storage.borrow_mut().load = Ok(enabled(Protection::default()));
    coordinator.reload_settings();
    assert!(matches!(
        coordinator.protector().status(),
        Status::Ready { .. }
    ));
}

#[test]
fn the_popup_says_when_the_screen_darkens_and_why_not() {
    let minutes = |count: u64| Duration::from_secs(count * 60);
    let text = |status| protection_section(&status).map(|section| (section.text, section.detail));
    let names = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(text(Status::Off), None);
    assert_eq!(
        text(Status::Ready {
            black: vec![minutes(5)],
            off: Some(minutes(60)),
            left_on: 0,
            ignored: names(&["A", "B", "C"]),
        }),
        Some((
            "Black after 5 min, off after 1 h".to_owned(),
            Some("Ignoring A, B and C".to_owned())
        ))
    );
    assert_eq!(
        text(Status::Ready {
            black: vec![minutes(5), minutes(10)],
            off: None,
            left_on: 1,
            ignored: names(&["A"]),
        }),
        Some((
            "Black after 5 min or 10 min without input".to_owned(),
            Some("Ignoring A · 1 monitor isn't protected".to_owned())
        ))
    );
    assert_eq!(
        text(Status::Paused(Duration::from_secs(61))),
        Some(("Paused for 2 min".to_owned(), None))
    );
    assert_eq!(
        text(Status::KeptOn(Vec::new())),
        Some(("An app keeps the screen on".to_owned(), None))
    );
}

fn enabled(protection: Protection) -> Config {
    Config {
        protection: Protection {
            enabled: true,
            ..protection
        },
        ..Config::default()
    }
}

struct SettingsApp {
    window: SettingsWindow,
    coordinator: crate::support::TestCoordinator,
}

impl cpui::App for SettingsApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.window
            .ui(ui, &look(), &mut self.coordinator, &mut NoCapture);
    }
}

struct NoCapture;

impl CaptureNative for NoCapture {
    fn start(&mut self) -> Result<(), String> {
        Err("no capture here".to_owned())
    }

    fn stop(&mut self) {}

    fn take(&mut self) -> Vec<CaptureInput> {
        Vec::new()
    }
}

fn settings(world: &World) -> Harness<SettingsApp> {
    let look = look();
    let setup = Setup::new()
        .size(look.sizes.settings_window.0, 1400.0)
        .theme(look.themes().0);
    let mut harness = Harness::with(
        setup,
        SettingsApp {
            window: SettingsWindow::new(),
            coordinator: world.coordinator(),
        },
    );
    harness.frame();
    harness
}

/// Opens the select at `index` and chooses the option that says `option`.
fn choose(harness: &mut Harness<SettingsApp>, index: usize, option: &str) {
    let select = harness.all(Role::ComboBox)[index].center();
    harness.click_at(select);
    harness.settle();
    harness.click(Role::ListBoxOption, option);
    harness.settle();
}
