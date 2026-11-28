use monitor_automation::{
    config::{Config, ConfigError, ConfigStore},
    identity::{MonitorId, MonitorIdentity},
};
use std::{fs, path::Path};
use tempfile::TempDir;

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
fn valid_alias_resolves_to_its_monitor() {
    let target = monitor_id("ONE");
    let mut config = Config::default();

    let replaced = config
        .set_alias(target.clone(), "desk", &[])
        .expect("valid alias");

    assert_eq!(replaced, None);
    assert_eq!(config.resolve_alias("desk"), Some(&target));
}

#[test]
fn alias_rejects_characters_outside_the_portable_format() {
    let target = monitor_id("ONE");

    for alias in ["", "Desk", "desk monitor", "desk.1", "desk/one"] {
        let error = Config::default()
            .set_alias(target.clone(), alias, &[])
            .expect_err("alias should be rejected");

        assert!(matches!(error, ConfigError::InvalidAlias(value) if value == alias));
    }
}

#[test]
fn alias_cannot_equal_a_connected_monitor_id() {
    let target = monitor_id("ONE");
    let conflicting_id = MonitorId::from_identity(&MonitorIdentity {
        manufacturer_id: "desk".to_owned(),
        product_code: 0,
        model_name: None,
        serial_number: None,
        numeric_serial: None,
        os_instance_id: None,
    });
    let alias = conflicting_id.as_str().to_ascii_lowercase();

    let error = Config::default()
        .set_alias(target, &alias, &[conflicting_id])
        .expect_err("monitor IDs are reserved");

    assert!(matches!(error, ConfigError::AliasMatchesMonitor(value) if value == alias));
}

#[test]
fn setting_an_existing_alias_returns_and_replaces_its_old_target() {
    let first = monitor_id("ONE");
    let second = monitor_id("TWO");
    let mut config = Config::default();
    config
        .set_alias(first.clone(), "desk", &[])
        .expect("first target");

    let replaced = config
        .set_alias(second.clone(), "desk", &[])
        .expect("replacement target");

    assert_eq!(replaced, Some(first));
    assert_eq!(config.resolve_alias("desk"), Some(&second));
}

#[test]
fn removing_an_alias_returns_its_target() {
    let target = monitor_id("ONE");
    let mut config = Config::default();
    config
        .set_alias(target.clone(), "desk", &[])
        .expect("valid alias");

    assert_eq!(config.remove_alias("desk"), Some(target));
    assert_eq!(config.resolve_alias("desk"), None);
}

#[test]
fn disconnected_monitor_alias_survives_a_ron_round_trip() {
    let temp = TempDir::new().expect("temporary directory");
    let store = ConfigStore::at(temp.path().join("config.ron"));
    let target = monitor_id("DISCONNECTED");
    let mut config = Config::default();
    config
        .set_alias(target.clone(), "laptop", &[])
        .expect("valid alias");

    store.save(&config).expect("save config");
    let loaded = store.load().expect("load config");

    assert_eq!(loaded.resolve_alias("laptop"), Some(&target));
}

#[test]
fn malformed_config_is_reported_and_not_replaced() {
    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    fs::write(&path, "this is not RON").expect("write malformed config");
    let store = ConfigStore::at(path.clone());

    let error = store.load().expect_err("malformed config should fail");

    assert!(matches!(error, ConfigError::Parse { path: error_path, .. } if error_path == path));
    assert_eq!(
        fs::read_to_string(&path).expect("read original file"),
        "this is not RON"
    );
}

#[test]
fn persisted_aliases_are_validated_when_loaded() {
    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    fs::write(&path, r#"(aliases: {"Desk": "ACM-DESK-DISPLAY-ONE"})"#)
        .expect("write invalid alias config");
    let store = ConfigStore::at(path);

    let error = store.load().expect_err("invalid alias should fail");

    assert!(matches!(error, ConfigError::Parse { .. }));
    assert!(
        error
            .to_string()
            .contains("alias must contain only lowercase ASCII letters")
    );
}

#[test]
fn persisted_monitor_ids_are_validated_when_loaded() {
    let temp = TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    fs::write(&path, r#"(aliases: {"desk": "not-a-stable-id"})"#)
        .expect("write invalid monitor ID config");
    let store = ConfigStore::at(path);

    let error = store.load().expect_err("invalid monitor ID should fail");

    assert!(matches!(error, ConfigError::Parse { .. }));
    assert!(error.to_string().contains("invalid stable monitor ID"));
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

fn assert_file_still_contains_alias(path: &Path, serial: &str) {
    let contents = fs::read_to_string(path).expect("read preserved config");
    assert!(
        contents.contains(serial),
        "preserved config did not contain {serial}: {contents}"
    );
}
