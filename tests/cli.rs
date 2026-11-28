use clap::Parser;
use monitor_automation::{
    cli::{AliasCommand, Cli, Command, run},
    config::ConfigStore,
    identity::{MonitorId, MonitorIdentity},
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor},
    profile::{Input, MonitorProfile, ProfileRegistry},
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    sync::{Arc, Mutex},
};
use tempfile::TempDir;

#[derive(Default)]
struct FakeState {
    writes: Vec<(u8, u16)>,
}

struct FakeHandle {
    state: Arc<Mutex<FakeState>>,
}

impl DdcHandle for FakeHandle {
    fn description(&self) -> &str {
        "XG32UCWMG"
    }

    fn capabilities(&mut self) -> Result<String, DdcError> {
        Ok("(prot(monitor) vcp(60(0f 11 12 1b)))".to_owned())
    }

    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError> {
        assert_eq!(code, 0x60);
        Ok(DdcValue {
            current: 0x0f,
            maximum: 0x1b,
        })
    }

    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError> {
        self.state.lock().expect("state").writes.push((code, value));
        Ok(())
    }
}

fn fake_monitor() -> (DetectedMonitor, Arc<Mutex<FakeState>>) {
    let identity = MonitorIdentity {
        manufacturer_id: "AUS".to_owned(),
        product_code: 0xAA06,
        model_name: Some("XG32UCWMG".to_owned()),
        serial_number: Some("SYNTHETIC".to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    };
    let id = MonitorId::from_identity(&identity);
    let state = Arc::new(Mutex::new(FakeState::default()));
    (
        DetectedMonitor {
            id,
            identity,
            connection: Connection {
                source_name: r"\\.\DISPLAY1".to_owned(),
                target_name: Some("DisplayPort".to_owned()),
            },
            ddc: DdcAccess::Available(Box::new(FakeHandle {
                state: Arc::clone(&state),
            })),
        },
        state,
    )
}

fn config_store(temp: &TempDir) -> ConfigStore {
    ConfigStore::at(temp.path().join("config.ron"))
}

#[test]
fn every_command_shape_parses() {
    let monitor = "AUS-XG32UCWMG-SYNTHETIC";
    let commands = [
        vec!["monitor-automation", "list"],
        vec!["monitor-automation", "get", monitor],
        vec!["monitor-automation", "set", monitor, "usb-c"],
        vec!["monitor-automation", "probe", monitor],
        vec!["monitor-automation", "alias", "list"],
        vec!["monitor-automation", "alias", "set", monitor, "desk"],
        vec!["monitor-automation", "alias", "remove", "desk"],
    ];

    for command in commands {
        Cli::try_parse_from(command).expect("command should parse");
    }

    assert!(matches!(
        Cli::try_parse_from(["monitor-automation", "alias", "list"])
            .expect("alias list")
            .command,
        Command::Alias {
            command: AliasCommand::List
        }
    ));
}

#[test]
fn alias_commands_persist_list_and_remove_an_alias_without_enumerating() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let id = "AUS-XG32UCWMG-SYNTHETIC";
    let mut never_enumerate = || -> Result<Vec<DetectedMonitor>, String> {
        panic!("alias commands must not enumerate monitors")
    };

    let set = invoke(
        ["monitor-automation", "alias", "set", id, "desk"],
        &store,
        &mut never_enumerate,
    );
    assert_eq!(set.code, 0);
    assert!(set.stderr.is_empty());

    let listed = invoke(
        ["monitor-automation", "alias", "list"],
        &store,
        &mut never_enumerate,
    );
    assert_eq!(listed.code, 0);
    assert_eq!(listed.stdout, format!("desk\t{id}\n"));

    let removed = invoke(
        ["monitor-automation", "alias", "remove", "desk"],
        &store,
        &mut never_enumerate,
    );
    assert_eq!(removed.code, 0);
    assert!(
        store
            .load()
            .expect("config")
            .resolve_alias("desk")
            .is_none()
    );
}

#[test]
fn list_prints_a_row_for_each_detected_monitor() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mut monitor = Some(fake_monitor().0);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);

    let result = invoke(["monitor-automation", "list"], &store, &mut enumerate);

    assert_eq!(result.code, 0);
    assert!(result.stderr.is_empty());
    assert!(result.stdout.contains("AUS-XG32UCWMG-SYNTHETIC"));
    assert!(result.stdout.contains("supported=yes"));
    assert!(result.stdout.contains("connection=DisplayPort"));
}

#[test]
fn list_uses_the_alias_as_the_monitor_label_when_present() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let (detected, _) = fake_monitor();
    let id = detected.id.to_string();
    let mut never_enumerate = || -> Result<Vec<DetectedMonitor>, String> {
        panic!("alias commands must not enumerate monitors")
    };
    let set = invoke(
        ["monitor-automation", "alias", "set", id.as_str(), "desk"],
        &store,
        &mut never_enumerate,
    );
    assert_eq!(set.code, 0);

    let mut monitor = Some(detected);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);
    let listed = invoke(["monitor-automation", "list"], &store, &mut enumerate);

    assert_eq!(listed.code, 0);
    assert!(
        listed.stdout.starts_with("desk\t"),
        "unexpected list output: {}",
        listed.stdout
    );
}

#[test]
fn set_uses_the_explicit_monitor_id() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let (monitor, state) = fake_monitor();
    let id = monitor.id.to_string();
    let mut monitor = Some(monitor);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);

    let result = invoke_with_profiles(
        ["monitor-automation", "set", id.as_str(), "displayport"],
        &store,
        &mut enumerate,
        verified_registry(),
    );

    assert_eq!(result.code, 0);
    assert_eq!(state.lock().expect("state").writes, vec![(0x60, 0x0f)]);
    assert!(result.stderr.is_empty());
}

#[test]
fn invalid_input_is_a_usage_error_without_enumeration() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mut never_enumerate = || -> Result<Vec<DetectedMonitor>, String> {
        panic!("invalid command must not enumerate monitors")
    };

    let result = invoke(
        [
            "monitor-automation",
            "set",
            "AUS-XG32UCWMG-SYNTHETIC",
            "vga",
        ],
        &store,
        &mut never_enumerate,
    );

    assert_eq!(result.code, 2);
    assert!(result.stdout.is_empty());
    assert!(result.stderr.contains("unknown input 'vga'"));
}

#[test]
fn alias_target_must_be_a_stable_monitor_id() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mut never_enumerate = || -> Result<Vec<DetectedMonitor>, String> {
        panic!("invalid alias command must not enumerate monitors")
    };

    let result = invoke(
        [
            "monitor-automation",
            "alias",
            "set",
            "not-a-stable-id",
            "desk",
        ],
        &store,
        &mut never_enumerate,
    );

    assert_eq!(result.code, 2);
    assert!(result.stderr.contains("invalid stable monitor ID"));
    assert!(
        store
            .load()
            .expect("config")
            .resolve_alias("desk")
            .is_none()
    );
}

#[test]
fn unknown_monitor_selector_is_a_usage_error() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mut monitor = Some(fake_monitor().0);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);

    let result = invoke(
        ["monitor-automation", "get", "not-connected"],
        &store,
        &mut enumerate,
    );

    assert_eq!(result.code, 2);
    assert!(result.stderr.contains("unknown monitor or alias"));
}

#[test]
fn enumeration_failure_is_a_runtime_error() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mut enumerate = || Err::<Vec<DetectedMonitor>, _>("enumeration failed");

    let result = invoke(["monitor-automation", "list"], &store, &mut enumerate);

    assert_eq!(result.code, 1);
    assert!(result.stderr.contains("enumeration failed"));
}

struct Invocation {
    code: i32,
    stdout: String,
    stderr: String,
}

fn invoke<I, S, F, E>(args: I, store: &ConfigStore, enumerate: &mut F) -> Invocation
where
    I: IntoIterator<Item = S>,
    S: Into<OsString> + Clone,
    F: FnMut() -> Result<Vec<DetectedMonitor>, E>,
    E: std::fmt::Display,
{
    invoke_with_profiles(args, store, enumerate, ProfileRegistry::default())
}

fn invoke_with_profiles<I, S, F, E>(
    args: I,
    store: &ConfigStore,
    enumerate: &mut F,
    profiles: ProfileRegistry,
) -> Invocation
where
    I: IntoIterator<Item = S>,
    S: Into<OsString> + Clone,
    F: FnMut() -> Result<Vec<DetectedMonitor>, E>,
    E: std::fmt::Display,
{
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run(args, store, enumerate, profiles, &mut stdout, &mut stderr);
    Invocation {
        code,
        stdout: String::from_utf8(stdout).expect("stdout UTF-8"),
        stderr: String::from_utf8(stderr).expect("stderr UTF-8"),
    }
}

fn verified_registry() -> ProfileRegistry {
    ProfileRegistry::new(vec![MonitorProfile::new(
        "Test ASUS",
        "AUS",
        0xAA06,
        "XG32UCWMG",
        BTreeMap::from([
            (Input::DisplayPort, 0x0f),
            (Input::UsbC, 0x1b),
            (Input::Hdmi1, 0x11),
            (Input::Hdmi2, 0x12),
        ]),
    )])
}
