use crate::support::{
    DISPLAYPORT, Event, HDMI_1, World, binding, configured, monitor_id, registration, shortcut,
    usb_c,
};
use monitor_automation::{
    config::{Config, ConfigStore, MonitorConfig, ValidationError},
    protection::Protection,
    tray::settings_controller::{RegistrationState, SettingsSaveError},
};
use std::collections::{BTreeMap, BTreeSet};
#[test]
fn successful_load_exposes_saved_configuration_and_activates_its_shortcuts() {
    let saved = configured("ONE", Some("desk"), &[(usb_c(), "Ctrl+Alt+1")]);
    let world = World::new(Ok(saved.clone()));

    let controller = world.controller();

    assert_eq!(controller.active_config(), Some(&saved));
    assert_eq!(controller.load_error(), None);
    assert!(!controller.should_open_settings());
    assert_eq!(
        controller.registrations(),
        &[registration(
            usb_c(),
            "Ctrl+Alt+1",
            RegistrationState::Active
        )]
    );
    assert_eq!(
        world.log.borrow().as_slice(),
        &[
            Event::Load,
            Event::Reload(saved.clone()),
            Event::ClearHotkeys,
            Event::Register(binding(usb_c(), "Ctrl+Alt+1")),
        ]
    );
    assert_eq!(
        world.hotkeys.borrow().active,
        BTreeSet::from([binding(usb_c(), "Ctrl+Alt+1")])
    );
}

#[test]
fn malformed_load_retains_error_opens_settings_and_activates_no_hotkeys_without_writing() {
    let world = World::new(Err("synthetic parse error".to_owned()));

    let controller = world.controller();

    assert_eq!(controller.active_config(), None);
    assert_eq!(controller.load_error(), Some("synthetic parse error"));
    assert!(controller.should_open_settings());
    assert!(controller.registrations().is_empty());
    assert_eq!(
        world.log.borrow().as_slice(),
        &[
            Event::Load,
            Event::Reload(Config::default()),
            Event::ClearHotkeys
        ]
    );
    assert!(world.storage.borrow().saved.is_empty());
    assert!(world.hotkeys.borrow().active.is_empty());
}

#[test]
fn save_validates_the_complete_candidate_before_any_side_effect() {
    let world = World::new(Ok(Config::default()));
    let mut controller = world.controller();
    world.log.borrow_mut().clear();
    let duplicate = shortcut("Ctrl+Alt+1");
    let candidate = Config {
        protection: Protection::default(),
        version: 2,
        monitors: BTreeMap::from([
            (
                monitor_id("ONE"),
                MonitorConfig {
                    alias: Some("first".to_owned()),
                    shortcuts: BTreeMap::from([(usb_c().name(), duplicate)]),
                },
            ),
            (
                monitor_id("TWO"),
                MonitorConfig {
                    alias: Some("second".to_owned()),
                    shortcuts: BTreeMap::from([(HDMI_1.name(), duplicate)]),
                },
            ),
        ]),
    };

    let error = controller
        .save(candidate, &[])
        .expect_err("duplicate shortcut should fail validation");

    assert_eq!(
        error,
        SettingsSaveError::Validation(ValidationError::DuplicateShortcut(duplicate))
    );
    assert_eq!(controller.active_config(), Some(&Config::default()));
    assert!(world.log.borrow().is_empty());
    assert!(world.storage.borrow().saved.is_empty());
    assert_eq!(*world.reloads.borrow(), [Config::default()]);
    assert!(world.hotkeys.borrow().active.is_empty());
}

#[test]
fn failed_atomic_save_leaves_active_worker_and_registrations_unchanged() {
    let original = configured("ONE", Some("desk"), &[(usb_c(), "Ctrl+Alt+1")]);
    let replacement = configured("ONE", Some("work"), &[(HDMI_1, "Ctrl+Alt+2")]);
    let world = World::new(Ok(original.clone()));
    let mut controller = world.controller();
    world.log.borrow_mut().clear();
    world.storage.borrow_mut().save_error = Some("synthetic atomic replace failure".to_owned());

    let error = controller
        .save(replacement.clone(), &[])
        .expect_err("save should fail");

    assert_eq!(
        error,
        SettingsSaveError::Storage("synthetic atomic replace failure".to_owned())
    );
    assert_eq!(controller.active_config(), Some(&original));
    assert_eq!(
        world.reloads.borrow().last(),
        Some(&original),
        "worker must retain its previously loaded config"
    );
    assert_eq!(
        world.hotkeys.borrow().active,
        BTreeSet::from([binding(usb_c(), "Ctrl+Alt+1")])
    );
    assert_eq!(
        world.log.borrow().as_slice(),
        &[Event::Load, Event::Save(replacement)]
    );
    assert!(world.storage.borrow().saved.is_empty());
}

#[test]
fn successful_save_persists_then_reloads_worker_then_replaces_hotkeys() {
    let world = World::new(Ok(Config::default()));
    let mut controller = world.controller();
    world.log.borrow_mut().clear();
    let candidate = configured(
        "ONE",
        Some("work"),
        &[(usb_c(), "Ctrl+Alt+1"), (HDMI_1, "Ctrl+Alt+2")],
    );

    let outcome = controller.save(candidate.clone(), &[]).expect("save");

    assert_eq!(controller.active_config(), Some(&candidate));
    assert_eq!(world.storage.borrow().saved, vec![candidate.clone()]);
    assert_eq!(
        world.reloads.borrow().last(),
        Some(&candidate),
        "worker receives the committed candidate"
    );
    assert_eq!(outcome.worker_error, None);
    assert_eq!(
        outcome.registrations,
        vec![
            registration(HDMI_1, "Ctrl+Alt+2", RegistrationState::Active),
            registration(usb_c(), "Ctrl+Alt+1", RegistrationState::Active),
        ]
    );
    assert_eq!(
        world.log.borrow().as_slice(),
        &[
            Event::Load,
            Event::Save(candidate.clone()),
            Event::Reload(candidate),
            Event::ClearHotkeys,
            Event::Register(binding(HDMI_1, "Ctrl+Alt+2")),
            Event::Register(binding(usb_c(), "Ctrl+Alt+1")),
        ]
    );
}

#[test]
fn registration_conflict_keeps_saved_shortcut_and_unrelated_registration_active() {
    let world = World::new(Ok(Config::default()));
    let mut controller = world.controller();
    world.log.borrow_mut().clear();
    world
        .hotkeys
        .borrow_mut()
        .conflicts
        .insert(shortcut("Ctrl+Alt+2"));
    let candidate = configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1"), (HDMI_1, "Ctrl+Alt+2")],
    );

    let outcome = controller.save(candidate.clone(), &[]).expect("save");

    assert_eq!(world.storage.borrow().saved, vec![candidate.clone()]);
    assert_eq!(controller.active_config(), Some(&candidate));
    assert_eq!(
        outcome.registrations,
        vec![
            registration(
                HDMI_1,
                "Ctrl+Alt+2",
                RegistrationState::Failed("synthetic registration conflict".to_owned())
            ),
            registration(usb_c(), "Ctrl+Alt+1", RegistrationState::Active),
        ]
    );
    assert_eq!(
        world.hotkeys.borrow().active,
        BTreeSet::from([binding(usb_c(), "Ctrl+Alt+1")])
    );
    assert_eq!(
        world.log.borrow().as_slice(),
        &[
            Event::Load,
            Event::Save(candidate.clone()),
            Event::Reload(candidate),
            Event::ClearHotkeys,
            Event::Register(binding(HDMI_1, "Ctrl+Alt+2")),
            Event::Register(binding(usb_c(), "Ctrl+Alt+1")),
        ]
    );
}

#[test]
fn alias_and_shortcut_clearing_are_persisted_as_removals() {
    let original = configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1"), (HDMI_1, "Ctrl+Alt+2")],
    );
    let world = World::new(Ok(original));
    let mut controller = world.controller();
    world.log.borrow_mut().clear();
    let cleared = Config {
        protection: Protection::default(),
        version: 2,
        monitors: BTreeMap::from([(monitor_id("ONE"), MonitorConfig::default())]),
    };

    let outcome = controller
        .save(cleared.clone(), &[])
        .expect("clear settings");

    assert_eq!(world.storage.borrow().saved, vec![cleared.clone()]);
    assert_eq!(controller.active_config(), Some(&cleared));
    assert!(outcome.registrations.is_empty());
    assert!(world.hotkeys.borrow().active.is_empty());
    assert_eq!(
        world.log.borrow().as_slice(),
        &[
            Event::Load,
            Event::Save(cleared.clone()),
            Event::Reload(cleared),
            Event::ClearHotkeys,
        ]
    );
}

#[test]
fn suspending_for_capture_unregisters_every_shortcut_and_resuming_restores_the_same_ones() {
    let saved = configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1"), (HDMI_1, "Win+F13")],
    );
    let world = World::new(Ok(saved));
    let mut controller = world.controller();
    let active = world.hotkeys.borrow().active.clone();
    let registrations = controller.registrations().to_vec();
    assert_eq!(active.len(), 2);

    controller.suspend_shortcuts();
    assert!(world.hotkeys.borrow().active.is_empty());

    controller.resume_shortcuts();
    assert_eq!(world.hotkeys.borrow().active, active);
    assert_eq!(controller.registrations(), registrations);

    world.log.borrow_mut().clear();
    controller.resume_shortcuts();
    assert!(
        world.log.borrow().is_empty(),
        "resuming when not suspended changes nothing"
    );
}

#[test]
fn saving_over_a_malformed_file_first_keeps_a_bak_copy_of_it() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    let malformed = "this is not RON";
    std::fs::write(&path, malformed).expect("write malformed config");
    let world = World::new(Ok(Config::default()));
    let mut controller = world.controller_over(ConfigStore::at(path.clone()));
    let backup = temp.path().join("config.ron.bak");
    assert!(controller.load_error().is_some());
    assert_eq!(controller.backup_path(), backup);

    let candidate = configured("ONE", Some("desk"), &[(usb_c(), "Ctrl+Alt+1")]);
    let update = controller.save(candidate.clone(), &[]).expect("save");

    assert_eq!(update.backup.as_deref(), Some(backup.as_path()));
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), malformed);
    assert_eq!(ConfigStore::at(path.clone()).load().unwrap(), candidate);
    assert_eq!(controller.load_error(), None);

    let again = controller.save(Config::default(), &[]).expect("save again");
    assert_eq!(again.backup, None, "a readable file is not backed up");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), malformed);
}

#[test]
fn a_failed_backup_leaves_the_malformed_file_in_place() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    let malformed = "this is not RON";
    std::fs::write(&path, malformed).expect("write malformed config");
    std::fs::create_dir(temp.path().join("config.ron.bak")).expect("block the backup");
    let world = World::new(Ok(Config::default()));
    let mut controller = world.controller_over(ConfigStore::at(path.clone()));

    let error = controller
        .save(configured("ONE", Some("desk"), &[]), &[])
        .expect_err("the backup fails");

    assert!(matches!(error, SettingsSaveError::Storage(_)), "{error}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), malformed);
    assert!(controller.load_error().is_some());
}

#[test]
fn reloading_picks_up_an_edit_made_to_the_file_by_another_program() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let store = ConfigStore::at(temp.path().join("config.ron"));
    store
        .save(&configured("ONE", Some("desk"), &[(usb_c(), "Ctrl+Alt+1")]))
        .expect("write config");
    let world = World::new(Ok(Config::default()));
    let mut controller = world.controller_over(ConfigStore::at(store.path().to_owned()));

    let edited = configured("ONE", Some("office"), &[(DISPLAYPORT, "Ctrl+Alt+2")]);
    store.save(&edited).expect("another program edits the file");
    controller.reload();

    assert_eq!(controller.active_config(), Some(&edited));
    assert_eq!(world.reloads.borrow().last(), Some(&edited));
    assert_eq!(
        world.hotkeys.borrow().active,
        BTreeSet::from([binding(DISPLAYPORT, "Ctrl+Alt+2")])
    );

    std::fs::write(store.path(), "this is not RON").expect("break the file");
    controller.reload();

    assert_eq!(controller.active_config(), None);
    assert!(controller.load_error().is_some());
    assert!(controller.should_open_settings());
    assert!(controller.registrations().is_empty());
    assert!(world.hotkeys.borrow().active.is_empty());
}

#[test]
fn a_file_that_becomes_unreadable_returns_the_worker_to_the_default_settings() {
    let world = World::new(Ok(configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1")],
    )));
    let mut controller = world.controller();
    world.storage.borrow_mut().load = Err("synthetic parse error".to_owned());

    controller.reload();

    assert_eq!(
        world.reloads.borrow().last(),
        Some(&Config::default()),
        "the popup no longer shows the unreadable file's aliases"
    );
    assert_eq!(controller.worker_error(), None);

    *world.reload_error.borrow_mut() = Some("synthetic worker failure".to_owned());
    world.storage.borrow_mut().load = Err("another parse error".to_owned());
    controller.reload();

    assert_eq!(controller.worker_error(), Some("synthetic worker failure"));
}

#[test]
fn a_save_over_a_file_changed_since_settings_opened_is_refused_and_keeps_both_sides() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let store = ConfigStore::at(temp.path().join("config.ron"));
    let original = configured("ONE", Some("desk"), &[(usb_c(), "Ctrl+Alt+1")]);
    store.save(&original).expect("write config");
    let world = World::new(Ok(Config::default()));
    let mut controller = world.controller_over(ConfigStore::at(store.path().to_owned()));
    let mut external = original.clone();
    external.monitors.insert(
        monitor_id("TWO"),
        MonitorConfig {
            alias: Some("office".to_owned()),
            shortcuts: BTreeMap::new(),
        },
    );
    store
        .save(&external)
        .expect("another program edits the file");

    let error = controller
        .save(
            configured("ONE", Some("lab"), &[(usb_c(), "Ctrl+Alt+1")]),
            &[],
        )
        .expect_err("the file changed");

    assert_eq!(error, SettingsSaveError::Changed);
    assert!(error.to_string().contains("changed on disk"), "{error}");
    assert_eq!(
        store.load().unwrap(),
        external,
        "the other program's edit stays"
    );
    assert_eq!(controller.active_config(), Some(&original));
    assert_eq!(
        world.hotkeys.borrow().active,
        BTreeSet::from([binding(usb_c(), "Ctrl+Alt+1")])
    );

    controller.reload();
    let update = controller.save(
        configured("ONE", Some("lab"), &[(usb_c(), "Ctrl+Alt+1")]),
        &[],
    );
    assert!(
        update.is_ok(),
        "after a reload the save goes through: {update:?}"
    );
}
