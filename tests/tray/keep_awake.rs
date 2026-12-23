//! Keeping the computer awake, as the tray app switches and remembers it.

use crate::support::{TestCoordinator, World};
use monitor_automation::{
    config::{Config, ConfigStore},
    protection::Protection,
    tray::settings_controller::SettingsSaveError,
};

#[test]
fn the_switch_acts_at_once_and_is_remembered_the_next_time_the_app_starts() {
    let world = World::new(Ok(Config::default()));
    let mut coordinator = world.coordinator();
    assert!(!world.guarded.kept_awake.get());

    coordinator.set_keep_awake(true);
    assert!(world.guarded.kept_awake.get());
    assert!(coordinator.keep_awake().on);

    let restarted = World::new(Ok(world.saved()));
    let mut coordinator = restarted.coordinator();
    assert!(restarted.guarded.kept_awake.get());
    coordinator.set_keep_awake(false);
    assert!(!restarted.guarded.kept_awake.get());
    assert_eq!(restarted.saved(), Config::default());
}

#[test]
fn a_switch_that_cannot_be_saved_stays_as_it_was_and_says_why_until_the_popup_opens_again() {
    let world = World::new(Ok(Config::default()));
    world.storage.borrow_mut().save_error = Some("the disk is full".to_owned());
    let mut coordinator = world.coordinator();

    coordinator.set_keep_awake(true);
    assert!(!world.guarded.kept_awake.get());
    let shown = coordinator.keep_awake();
    assert!(!shown.on);
    assert!(
        shown
            .error
            .is_some_and(|error| error.contains("the disk is full"))
    );

    coordinator.open_popup().expect("the popup opens");
    assert_eq!(coordinator.keep_awake().error, None);
}

#[test]
fn oled_protection_runs_the_same_beside_it() {
    let world = World::new(Ok(Config {
        protection: Protection {
            enabled: true,
            ..Protection::default()
        },
        ..Config::default()
    }));
    let mut coordinator = world.coordinator();
    coordinator.set_keep_awake(true);
    assert!(world.guarded.darkens_unused());
    assert!(world.guarded.kept_awake.get());
}

#[test]
fn an_unreadable_file_is_left_alone_even_once_it_was_repaired_under_open_settings() {
    let world = World::new(Err("a bracket is missing".to_owned()));
    let mut coordinator = world.coordinator();
    let repaired = Config {
        protection: Protection {
            enabled: true,
            ..Protection::default()
        },
        ..Config::default()
    };
    let switch = |coordinator: &mut TestCoordinator| {
        coordinator.set_keep_awake(true);
        assert!(!world.guarded.kept_awake.get());
        coordinator.keep_awake().error.expect("why it can't")
    };
    assert_eq!(switch(&mut coordinator), "a bracket is missing");
    world.storage.borrow_mut().load = Ok(repaired);
    assert!(switch(&mut coordinator).contains("Reopen Settings"));

    let settings = coordinator.save(Config::default());
    assert_eq!(settings, Err(SettingsSaveError::Changed));
    assert!(world.storage.borrow().saved.is_empty());
}

#[test]
fn switching_keeps_what_another_program_wrote_to_the_file_meanwhile() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let store = ConfigStore::at(temp.path().join("config.ron"));
    let world = World::new(Ok(Config::default()));
    let mut controller = world.controller_over(ConfigStore::at(store.path().to_owned()));
    let external = Config {
        protection: Protection {
            enabled: true,
            ..Protection::default()
        },
        ..Config::default()
    };
    store
        .save(&external)
        .expect("another program edits the file");

    controller
        .change(|config| config.keep_awake = true)
        .expect("the change is saved");

    let expected = Config {
        keep_awake: true,
        ..external
    };
    assert_eq!(store.load().unwrap(), expected);
    controller.reload();
    assert_eq!(controller.active_config(), Some(&expected));
}
