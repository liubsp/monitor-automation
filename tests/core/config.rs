use monitor_automation::{
    config::{AliasProblem, Config, ConfigError, ConfigStore, ValidationError},
    identity::{MonitorId, MonitorIdentity},
    input::InputName,
    protection::{Access, AppId, AppRule, Dimming, MonitorRule, OtherApps, Protection},
    shortcut::Shortcut,
};
use std::{collections::BTreeMap, fs};
use tempfile::TempDir;

fn input(name: &str) -> InputName {
    name.parse().expect("input name")
}

fn monitor_id(serial: &str) -> MonitorId {
    MonitorId::from_identity(&MonitorIdentity {
        manufacturer_id: "ACM".to_owned(),
        product_code: 0x1234,
        model_name: Some("Desk Display".to_owned()),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    })
}

#[test]
fn a_monitor_owns_one_unique_alias_that_can_be_renamed_and_cleared() {
    let first = monitor_id("ONE");
    let second = monitor_id("TWO");
    let mut config = Config::default();

    config
        .set_alias(first.clone(), "desk", &[])
        .expect("initial alias");
    config
        .set_alias(first.clone(), "work", &[])
        .expect("renamed alias");

    assert_eq!(config.resolve_alias("desk"), None);
    assert_eq!(config.resolve_alias("work"), Some(&first));
    assert_eq!(config.alias_for(&first), Some("work"));

    let error = config
        .set_alias(second, "work", &[])
        .expect_err("aliases must be unique");
    assert!(matches!(
        error,
        ConfigError::Invalid(ValidationError::Alias { alias, problem: AliasProblem::Duplicate })
            if alias == "work"
    ));

    assert_eq!(config.remove_alias("work"), Some(first.clone()));
    assert_eq!(config.resolve_alias("work"), None);
    assert_eq!(config.alias_for(&first), None);
}

#[test]
fn ordinary_names_are_aliases_and_round_trip_through_the_file() {
    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    let store = ConfigStore::at(path.clone());
    let (asus, living_room, screen) = (monitor_id("ONE"), monitor_id("TWO"), monitor_id("THREE"));
    let mut config = Config::default();
    config
        .set_alias(asus.clone(), "Asus", &[])
        .expect("capitals");
    config
        .set_alias(living_room.clone(), "  Living room ", &[])
        .expect("spaces");
    config
        .set_alias(screen.clone(), "Écran 2", &[])
        .expect("non-ASCII letters");

    store.save(&config).expect("save config");
    let loaded = store.load().expect("load config");

    assert_eq!(loaded, config);
    assert_eq!(loaded.alias_for(&asus), Some("Asus"));
    assert_eq!(
        loaded.alias_for(&living_room),
        Some("Living room"),
        "stored trimmed"
    );
    assert_eq!(loaded.alias_for(&screen), Some("Écran 2"));
    assert_eq!(loaded.resolve_alias("ASUS"), Some(&asus));
    assert_eq!(loaded.resolve_alias("living ROOM"), Some(&living_room));
    assert_eq!(loaded.resolve_alias("écran 2"), Some(&screen));
}

#[test]
fn an_alias_is_a_short_single_line_name_unique_ignoring_case_and_never_a_monitor_id() {
    let target = monitor_id("ONE");
    let other = monitor_id("TWO");
    let longest = "x".repeat(64);
    Config::default()
        .set_alias(target.clone(), &longest, &[])
        .expect("64 characters fit");
    for (alias, expected) in [
        ("   ", AliasProblem::Empty),
        ("Desk\tleft", AliasProblem::ControlCharacter),
        ("Desk\nleft", AliasProblem::ControlCharacter),
        (&*"é".repeat(65), AliasProblem::TooLong),
    ] {
        let error = Config::default()
            .set_alias(target.clone(), alias, &[])
            .expect_err("alias should be rejected");
        assert!(
            matches!(&error, ConfigError::Invalid(ValidationError::Alias { problem, .. }) if *problem == expected),
            "{alias:?}: {error}"
        );
    }

    let mut config = Config::default();
    config.set_alias(other.clone(), "Asus", &[]).expect("first");
    let error = config
        .set_alias(target.clone(), "ASUS", &[])
        .expect_err("names differing only in case");
    assert!(matches!(
        error,
        ConfigError::Invalid(ValidationError::Alias {
            problem: AliasProblem::Duplicate,
            ..
        })
    ));

    for (alias, connected) in [
        // A monitor the file names.
        (other.as_str().to_lowercase(), Vec::new()),
        // A monitor that is connected but not yet in the file.
        (
            monitor_id("THREE").as_str().to_uppercase(),
            vec![monitor_id("THREE")],
        ),
    ] {
        let error = config
            .clone()
            .set_alias(target.clone(), &alias, &connected)
            .expect_err("monitor IDs stay unambiguous");
        assert!(
            matches!(
                error,
                ConfigError::Invalid(ValidationError::Alias {
                    problem: AliasProblem::MonitorId,
                    ..
                })
            ),
            "{alias}"
        );
    }
}

#[test]
fn version_two_round_trips_monitor_settings_with_command_input_names() {
    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    let store = ConfigStore::at(path.clone());
    let target = monitor_id("DISCONNECTED");
    let shortcut = "Ctrl+Alt+2".parse::<Shortcut>().expect("shortcut");
    let mut config = Config::default();
    config
        .set_alias(target.clone(), "laptop", &[])
        .expect("valid alias");
    config
        .monitors
        .get_mut(&target)
        .expect("aliased monitor")
        .shortcuts
        .insert(input("input-0x1b"), shortcut);

    store.save(&config).expect("save config");
    let persisted = fs::read_to_string(path).expect("read config");
    let loaded = store.load().expect("load config");

    assert_eq!(loaded.version, 2);
    assert!(persisted.contains("\"input-0x1b\""), "{persisted}");
    assert!(persisted.contains(target.as_str()), "{persisted}");
    assert_eq!(loaded.resolve_alias("laptop"), Some(&target));
    assert_eq!(
        loaded.monitors[&target].shortcuts.get(&input("input-0x1b")),
        Some(&shortcut)
    );
}

#[test]
fn oled_protection_is_in_the_file_once_it_is_set_and_refuses_a_delay_too_short_to_read_in() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config.ron");
    let store = ConfigStore::at(path.clone());
    store.save(&Config::default()).unwrap();
    assert!(!fs::read_to_string(&path).unwrap().contains("protection"));

    let rule = AppRule {
        name: "Player".to_owned(),
        access: Access::Allow,
    };
    let mut config = Config {
        protection: Protection {
            enabled: true,
            black_after_seconds: Some(90),
            off_after_seconds: None,
            dimming: Dimming {
                seconds_before: None,
                percent: 50,
            },
            other_apps: OtherApps::Never,
            apps: BTreeMap::from([(AppId::new("test.player"), rule)]),
            monitors: BTreeMap::from([
                (monitor_id("ONE"), MonitorRule::BlackAfterSeconds(600)),
                (monitor_id("TWO"), MonitorRule::Unprotected),
            ]),
        },
        ..Config::default()
    };
    store.save(&config).unwrap();
    assert_eq!(store.load().unwrap(), config);

    let mut short = config.clone();
    short.protection.black_after_seconds = Some(1);
    assert!(store.save(&short).is_err());
    let mut opaque = config.clone();
    opaque.protection.dimming.percent = 100;
    assert!(store.save(&opaque).is_err());
    let own = MonitorRule::BlackAfterSeconds(1);
    config.protection.monitors.insert(monitor_id("ONE"), own);
    assert!(store.save(&config).is_err());
    assert_eq!(
        store.load().unwrap().protection.black_after_seconds,
        Some(90)
    );
}

#[test]
fn shortcut_input_names_that_are_not_valid_config_names_are_rejected() {
    let target = monitor_id("ONE");
    let contents = format!(
        "(version: 2, monitors: {{\"{target}\": (alias: None, shortcuts: {{\"HDMI 1\": \"Ctrl+Alt+1\"}})}})"
    );
    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    fs::write(&path, &contents).expect("write config");

    let error = ConfigStore::at(path)
        .load()
        .expect_err("invalid input name");

    assert!(error.to_string().contains("invalid input name"), "{error}");
}

#[test]
fn an_override_path_replaces_the_default_location() {
    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("override.ron");

    let store = ConfigStore::located(Some(path.clone().into_os_string())).expect("override");

    assert_eq!(store.path(), path);
}

#[test]
fn an_empty_override_is_treated_as_unset() {
    let store = ConfigStore::located(Some("".into())).expect("default location");

    assert_eq!(
        store.path(),
        ConfigStore::from_default_location().unwrap().path()
    );
}

#[test]
fn the_user_profiles_file_sits_beside_the_active_config_file() {
    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("override.ron");

    let store = ConfigStore::located(Some(path.into_os_string())).expect("override");

    assert_eq!(store.profiles_path(), temp.path().join("profiles.ron"));
}

#[test]
fn missing_old_and_unknown_versions_are_rejected_without_replacing_the_file() {
    let target = monitor_id("ONE");
    let cases = [
        "(monitors: {})".to_owned(),
        format!("(aliases: {{\"desk\": \"{target}\"}})"),
        format!("(version: 1, aliases: {{\"desk\": \"{target}\"}})"),
        "(version: 1, monitors: {})".to_owned(),
        "(version: 3, monitors: {})".to_owned(),
    ];

    for contents in cases {
        let temp = TempDir::new().expect("temporary directory");
        let path = temp.path().join("config.ron");
        fs::write(&path, &contents).expect("write unsupported config");
        let store = ConfigStore::at(path.clone());

        let error = store.load().expect_err("unsupported config is rejected");
        let message = error.to_string();
        assert!(
            message.contains("expected configuration version 2"),
            "{contents}: {error}"
        );
        assert!(
            message.contains(&path.display().to_string()),
            "the error names the file: {contents}: {error}"
        );
        assert_eq!(
            fs::read_to_string(path).expect("read original file"),
            contents
        );
    }
}

#[test]
fn duplicate_shortcuts_fail_validation_and_alias_renames_keep_targets_stable() {
    let first = monitor_id("ONE");
    let second = monitor_id("TWO");
    let shortcut = "Ctrl+Alt+1".parse::<Shortcut>().expect("shortcut");
    let mut config = Config::default();
    config
        .set_alias(first.clone(), "desk", &[])
        .expect("initial alias");
    config
        .monitors
        .get_mut(&first)
        .expect("aliased monitor")
        .shortcuts
        .insert(input("displayport-1"), shortcut);

    config
        .set_alias(first.clone(), "work", &[])
        .expect("renamed alias");

    assert_eq!(
        config.monitors[&first]
            .shortcuts
            .get(&input("displayport-1")),
        Some(&shortcut)
    );
    config
        .monitors
        .entry(second)
        .or_default()
        .shortcuts
        .insert(input("hdmi-1"), shortcut);
    let temp = TempDir::new().expect("temporary directory");
    let error = ConfigStore::at(temp.path().join("config.ron"))
        .save(&config)
        .expect_err("duplicate shortcut");
    assert!(matches!(
        error,
        ConfigError::Invalid(ValidationError::DuplicateShortcut(value)) if value == shortcut
    ));
}

#[test]
fn malformed_and_invalid_version_two_configs_are_reported_without_replacement() {
    for contents in [
        "this is not RON",
        "(version: 2, monitors: {\"ACM-DESK-DISPLAY-ONE\": (alias: Some(\"Desk\\n\"), shortcuts: {})})",
        "(version: 2, monitors: {\"not-a-stable-id\": (alias: None, shortcuts: {})})",
    ] {
        let temp = TempDir::new().expect("temporary directory");
        let path = temp.path().join("config.ron");
        fs::write(&path, contents).expect("write invalid config");
        let store = ConfigStore::at(path.clone());

        let error = store.load().expect_err("invalid config should fail");

        assert!(matches!(error, ConfigError::Parse { .. }));
        assert_eq!(
            fs::read_to_string(path).expect("read original file"),
            contents
        );
    }
}

#[cfg(windows)]
#[test]
fn failed_atomic_replace_preserves_the_previous_config() {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};

    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    let store = ConfigStore::at(path.clone());

    let mut original = Config::default();
    original
        .set_alias(monitor_id("ONE"), "desk", &[])
        .expect("valid original alias");
    store.save(&original).expect("save original config");

    let exclusive_lock = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&path)
        .expect("lock original config");

    let mut replacement = Config::default();
    replacement
        .set_alias(monitor_id("TWO"), "desk", &[])
        .expect("valid replacement alias");

    assert!(matches!(
        store.save(&replacement),
        Err(ConfigError::Io { .. })
    ));
    drop(exclusive_lock);
    assert_file_still_contains_alias(&path, "ONE");
}

#[cfg(windows)]
fn assert_file_still_contains_alias(path: &std::path::Path, serial: &str) {
    let contents = fs::read_to_string(path).expect("read preserved config");
    assert!(
        contents.contains(serial),
        "preserved config did not contain {serial}: {contents}"
    );
}

#[test]
fn shortcuts_accept_supported_modifiers_and_keys() {
    for shortcut in [
        "Ctrl+A",
        "Alt+0",
        "Shift+F1",
        "Win+F24",
        "Ctrl+Alt+Shift+Win+Z",
    ] {
        assert_eq!(
            shortcut
                .parse::<Shortcut>()
                .expect("supported shortcut")
                .to_string(),
            shortcut
        );
    }
}

#[test]
fn shortcuts_require_a_modifier_and_reject_reserved_f12() {
    for shortcut in ["A", "1", "F1", "Ctrl", "Ctrl+F12", "Alt+Ctrl"] {
        assert!(
            shortcut.parse::<Shortcut>().is_err(),
            "{shortcut} should be rejected"
        );
    }
}

#[test]
fn shortcuts_serialize_in_canonical_modifier_order() {
    let shortcut = "Win+Shift+Alt+Ctrl+z"
        .parse::<Shortcut>()
        .expect("supported shortcut");

    assert_eq!(shortcut.to_string(), "Ctrl+Alt+Shift+Win+Z");
    assert_eq!(
        ron::to_string(&shortcut).expect("serialize shortcut"),
        "\"Ctrl+Alt+Shift+Win+Z\""
    );
    assert_eq!(
        ron::from_str::<Shortcut>("\"Win+Alt+Ctrl+Shift+Z\"")
            .expect("deserialize shortcut")
            .to_string(),
        "Ctrl+Alt+Shift+Win+Z"
    );
}
