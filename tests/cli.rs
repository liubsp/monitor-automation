use clap::Parser;
use monitor_automation::{
    cli::{AliasCommand, Cli, Command, run},
    config::ConfigStore,
    identity::{MonitorId, MonitorIdentity},
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor},
};
use std::{
    ffi::OsString,
    sync::{Arc, Mutex},
};
use tempfile::TempDir;

#[derive(Default)]
struct FakeState {
    writes: Vec<(u8, u16)>,
    /// Replaces the default capabilities string.
    capabilities: Option<String>,
    /// Makes every DDC/CI call fail.
    error: Option<DdcError>,
    /// Makes reading the current input fail.
    read_error: Option<DdcError>,
}

struct FakeHandle {
    state: Arc<Mutex<FakeState>>,
}

impl DdcHandle for FakeHandle {
    fn description(&self) -> &str {
        "PANEL"
    }

    fn capabilities(&mut self) -> Result<String, DdcError> {
        self.fail()?;
        let replacement = self.state.lock().expect("state").capabilities.clone();
        Ok(replacement.unwrap_or_else(|| "(prot(monitor)vcp(10 60(0f 11 1b)))".to_owned()))
    }

    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError> {
        assert_eq!(code, 0x60);
        self.fail()?;
        if let Some(error) = self.state.lock().expect("state").read_error.clone() {
            return Err(error);
        }
        Ok(DdcValue {
            current: 0x010f,
            maximum: 0x1b,
        })
    }

    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError> {
        self.fail()?;
        self.state.lock().expect("state").writes.push((code, value));
        Ok(())
    }
}

impl FakeHandle {
    fn fail(&self) -> Result<(), DdcError> {
        self.state
            .lock()
            .expect("state")
            .error
            .clone()
            .map_or(Ok(()), Err)
    }
}

/// What Windows reports for a display that doesn't answer on the I2C bus.
const I2C_TRANSMIT_FAILED: u32 = 0xC026_2582;
const RAW_I2C_FAILURE: &str = "GetCapabilitiesStringLength failed: synthetic I2C failure";
const NO_RESPONSE: &str = "This display doesn't respond to DDC/CI, so its input can't be switched. \
                           Some displays have a DDC/CI setting in their menu.";

/// A monitor whose every DDC/CI call fails with `error`.
fn failing_monitor(error: DdcError) -> DetectedMonitor {
    let (monitor, state) = fake_monitor();
    state.lock().expect("state").error = Some(error);
    monitor
}

/// A monitor that is connected but not part of the desktop.
fn idle_monitor() -> DetectedMonitor {
    let (mut monitor, _) = fake_monitor();
    monitor.ddc = DdcAccess::NotInUse {
        description: "PANEL".to_owned(),
    };
    monitor.connection.source_name = None;
    monitor
}

const NOT_IN_USE: &str =
    "Windows isn't using this display. Turn it on in Display settings to control it.";

/// A display that Windows shows the same picture on as another.
fn mirrored_monitor() -> DetectedMonitor {
    let (mut monitor, _) = fake_monitor();
    monitor.identity.serial_number = Some("MIRROR".to_owned());
    monitor.id = MonitorId::from_identity(&monitor.identity);
    monitor.ddc = DdcAccess::Mirrored {
        description: "PANEL".to_owned(),
    };
    monitor
}

const DUPLICATED: &str = "Windows is duplicating this display, so its input can't be switched.";

#[test]
fn a_duplicated_display_is_listed_and_says_why_it_cant_switch_while_others_still_work() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mirrored = mirrored_monitor().id.to_string();
    let other = fake_monitor().0.id.to_string();
    let run = |args: &[&str]| {
        let mut monitors = Some(vec![fake_monitor().0, mirrored_monitor()]);
        let mut enumerate = || Ok::<_, String>(monitors.take().expect("one enumeration"));
        invoke(
            std::iter::once("monitor-automation").chain(args.iter().copied()),
            &store,
            &mut enumerate,
        )
    };

    let listed = run(&["list", "--porcelain"]);
    assert_eq!(listed.code, 0, "{}", listed.stderr);
    let line = |id: &str| {
        listed
            .stdout
            .lines()
            .find(|line| line.starts_with(id))
            .unwrap_or_else(|| panic!("{id} is listed: {}", listed.stdout))
            .to_owned()
    };
    assert!(
        line(&mirrored).contains("\tinputs=-\tddc=duplicated\t"),
        "{}",
        listed.stdout
    );
    assert!(
        line(&other).contains("\tddc=available\t"),
        "{}",
        listed.stdout
    );

    for args in [
        vec!["get", mirrored.as_str()],
        vec!["set", mirrored.as_str(), "hdmi-1"],
    ] {
        let result = run(&args);
        assert_eq!(result.code, 1, "{args:?}");
        assert!(
            result.stderr.contains(DUPLICATED),
            "{args:?}: {}",
            result.stderr
        );
    }
    assert_eq!(
        run(&["get", other.as_str()]).code,
        0,
        "the other monitor still works"
    );
}

fn silent_monitor() -> DetectedMonitor {
    failing_monitor(DdcError::with_code(RAW_I2C_FAILURE, I2C_TRANSMIT_FAILED))
}

fn fake_monitor() -> (DetectedMonitor, Arc<Mutex<FakeState>>) {
    let identity = MonitorIdentity {
        manufacturer_id: "SYN".to_owned(),
        product_code: 0x0001,
        model_name: Some("PANEL".to_owned()),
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
                source_name: Some(r"\\.\DISPLAY1".to_owned()),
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
        ["monitor-automation", "--porcelain", "alias", "list"],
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

    let result = invoke(
        ["monitor-automation", "list", "--porcelain"],
        &store,
        &mut enumerate,
    );

    assert_eq!(result.code, 0);
    assert!(result.stderr.is_empty());
    assert!(result.stdout.contains("SYN-PANEL-SYNTHETIC"));
    assert!(
        result
            .stdout
            .contains("\tinputs=displayport-1,hdmi-1,input-0x1b\tddc="),
        "{}",
        result.stdout
    );
    assert!(result.stdout.contains("connection=DisplayPort"));
}

#[test]
fn get_and_probe_name_a_generic_monitor_inputs_by_their_config_names_from_the_low_byte() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mut monitors = vec![fake_monitor().0, fake_monitor().0];
    let id = monitors[0].id.to_string();
    let mut enumerate = || Ok::<_, String>(vec![monitors.pop().expect("one per command")]);

    let get = invoke(
        ["monitor-automation", "get", id.as_str(), "--porcelain"],
        &store,
        &mut enumerate,
    );
    let probe = invoke(
        ["monitor-automation", "--porcelain", "probe", id.as_str()],
        &store,
        &mut enumerate,
    );

    assert_eq!(get.code, 0, "{}", get.stderr);
    assert_eq!(
        get.stdout,
        format!("{id}\tinput=displayport-1\traw=0x010f\n")
    );
    assert_eq!(probe.code, 0, "{}", probe.stderr);
    assert!(
        probe
            .stdout
            .contains("\tinputs=displayport-1,hdmi-1,input-0x1b\t"),
        "{}",
        probe.stdout
    );
}

#[test]
fn probe_tells_an_unreadable_input_list_from_one_not_reported() {
    for (capabilities, expected) in [
        ("(prot(monitor)vcp(10 60(0F 1G)))", "\tinputs=unreadable\t"),
        ("(prot(monitor)vcp(10 12))", "\tinputs=-\t"),
    ] {
        let temp = TempDir::new().expect("temp");
        let store = config_store(&temp);
        let (monitor, state) = fake_monitor();
        state.lock().expect("state").capabilities = Some(capabilities.to_owned());
        let id = monitor.id.to_string();
        let mut monitor = Some(monitor);
        let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);

        let probe = invoke(
            ["monitor-automation", "probe", id.as_str(), "--porcelain"],
            &store,
            &mut enumerate,
        );

        assert_eq!(probe.code, 0, "{}", probe.stderr);
        assert!(probe.stdout.contains(expected), "{}", probe.stdout);
    }
}

#[test]
fn probe_prints_everything_a_profile_entry_needs() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let (monitor, _) = fake_monitor();
    let id = monitor.id.to_string();
    let mut monitor = Some(monitor);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);

    let probe = invoke(
        ["monitor-automation", "probe", id.as_str(), "--porcelain"],
        &store,
        &mut enumerate,
    );

    assert_eq!(probe.code, 0, "{}", probe.stderr);
    for field in [
        "\tmanufacturer=SYN\t",
        "\tproduct=0x0001\t",
        "\tmodel=PANEL\t",
        "\tconnection=DisplayPort\t",
        "\treported=0x0F,0x11,0x1B\t",
        "\tcurrent=0x0F\t",
    ] {
        assert!(probe.stdout.contains(field), "{field}: {}", probe.stdout);
    }
}

#[test]
fn a_display_that_doesnt_answer_ddc_ci_is_explained_before_the_raw_error() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let id = fake_monitor().0.id.to_string();

    for (args, code) in [
        (vec!["list", "--porcelain"], 0),
        (vec!["get", id.as_str()], 1),
        (vec!["set", id.as_str(), "hdmi-1"], 1),
    ] {
        let mut monitor = Some(silent_monitor());
        let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);
        let result = invoke(
            std::iter::once("monitor-automation").chain(args.iter().copied()),
            &store,
            &mut enumerate,
        );

        assert_eq!(result.code, code, "{args:?}: {}", result.stderr);
        let plain = result.stderr.find(NO_RESPONSE);
        let raw = result.stderr.find(RAW_I2C_FAILURE);
        assert!(
            plain.is_some() && raw.is_some() && plain < raw,
            "{args:?}: {}",
            result.stderr
        );
        assert!(
            !result.stdout.contains(RAW_I2C_FAILURE),
            "{}",
            result.stdout
        );
    }
}

#[test]
fn list_names_a_failed_input_read_in_plain_words() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mut monitors = vec![
        failing_monitor(DdcError::with_code("synthetic bus failure", 0x8000_4005)),
        silent_monitor(),
    ];
    let mut enumerate = || Ok::<_, String>(std::mem::take(&mut monitors));

    let listed = invoke(
        ["monitor-automation", "list", "--porcelain"],
        &store,
        &mut enumerate,
    );

    assert_eq!(listed.code, 0, "{}", listed.stderr);
    let rows = listed.stdout.lines().collect::<Vec<_>>();
    assert!(
        rows[0].contains("\tinputs=error:This monitor's inputs couldn't be read.\t"),
        "{}",
        rows[0]
    );
    assert!(
        rows[1].contains(&format!("\tinputs=error:{NO_RESPONSE}\t")),
        "{}",
        rows[1]
    );
    assert!(
        listed.stderr.contains("synthetic bus failure"),
        "{}",
        listed.stderr
    );
}

#[test]
fn probe_of_a_display_that_doesnt_answer_still_prints_its_identity() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let monitor = silent_monitor();
    let id = monitor.id.to_string();
    let mut monitor = Some(monitor);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);

    let probe = invoke(
        ["monitor-automation", "probe", id.as_str(), "--porcelain"],
        &store,
        &mut enumerate,
    );

    assert_eq!(probe.code, 1, "{}", probe.stderr);
    assert!(
        probe.stdout.starts_with(&format!("{id}\t")),
        "{}",
        probe.stdout
    );
    for field in [
        "\tmanufacturer=SYN\t".to_owned(),
        "\tproduct=0x0001\t".to_owned(),
        "\tmodel=PANEL\t".to_owned(),
        "\tconnection=DisplayPort\t".to_owned(),
        format!("\tcurrent=error:{NO_RESPONSE}\t"),
        format!("\tcapabilities=error:{NO_RESPONSE}\n"),
    ] {
        assert!(probe.stdout.contains(&field), "{field}: {}", probe.stdout);
    }
    assert!(probe.stderr.contains(RAW_I2C_FAILURE), "{}", probe.stderr);
}

#[test]
fn a_display_windows_isnt_using_is_listed_and_commands_on_it_say_why_they_cant() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let id = idle_monitor().id.to_string();
    let run = |args: &[&str]| {
        let mut monitor = Some(idle_monitor());
        let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);
        invoke(
            std::iter::once("monitor-automation").chain(args.iter().copied()),
            &store,
            &mut enumerate,
        )
    };

    let listed = run(&["list", "--porcelain"]);
    assert_eq!(listed.code, 0, "{}", listed.stderr);
    assert!(
        listed
            .stdout
            .contains("\tinputs=-\tddc=not-in-use\tconnection=DisplayPort\n"),
        "{}",
        listed.stdout
    );

    for args in [vec!["get", id.as_str()], vec!["set", id.as_str(), "hdmi-1"]] {
        let result = run(&args);
        assert_eq!(result.code, 1, "{args:?}");
        assert!(
            result.stderr.contains(NOT_IN_USE),
            "{args:?}: {}",
            result.stderr
        );
    }

    let probe = run(&["probe", id.as_str(), "--porcelain"]);
    for field in [
        "\tmanufacturer=SYN\t",
        "\tproduct=0x0001\t",
        "\tmodel=PANEL\t",
        "\tconnection=DisplayPort\t",
    ] {
        assert!(probe.stdout.contains(field), "{field}: {}", probe.stdout);
    }
    assert_eq!(
        probe.stderr.matches(NOT_IN_USE).count(),
        1,
        "the reason is given once: {}",
        probe.stderr
    );
}

const PANEL_PROFILE: &str = "(version: 1, profiles: [(name: \"Synthetic panel\", \
    manufacturer_id: \"SYN\", product_code: 0x0001, model_name: \"PANEL\", \
    names: [(value: 0x1B, name: \"usb-c\", label: \"USB-C\")])])";

#[test]
fn a_user_profiles_file_beside_the_config_names_the_monitor_inputs() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    std::fs::write(temp.path().join("profiles.ron"), PANEL_PROFILE).expect("write profiles");
    let (monitor, state) = fake_monitor();
    let id = monitor.id.to_string();
    let mut monitors = vec![monitor, fake_monitor().0];
    let mut enumerate = || Ok::<_, String>(vec![monitors.pop().expect("one per command")]);

    let listed = invoke(
        ["monitor-automation", "list", "--porcelain"],
        &store,
        &mut enumerate,
    );
    let set = invoke(
        ["monitor-automation", "set", id.as_str(), "usb-c"],
        &store,
        &mut enumerate,
    );

    assert!(listed.stderr.is_empty(), "{}", listed.stderr);
    assert!(
        listed
            .stdout
            .contains("\tinputs=displayport-1,hdmi-1,usb-c\t"),
        "{}",
        listed.stdout
    );
    assert_eq!(set.code, 0, "{}", set.stderr);
    assert_eq!(state.lock().expect("state").writes, vec![(0x60, 0x1b)]);
}

#[test]
fn a_bad_user_profiles_file_is_reported_without_failing_commands() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    std::fs::write(temp.path().join("profiles.ron"), "this is not RON").expect("write profiles");
    let mut monitor = Some(fake_monitor().0);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);
    let mut never_enumerate = || -> Result<Vec<DetectedMonitor>, String> {
        panic!("alias commands must not enumerate monitors")
    };

    let listed = invoke(
        ["monitor-automation", "list", "--porcelain"],
        &store,
        &mut enumerate,
    );
    let aliased = invoke(
        [
            "monitor-automation",
            "alias",
            "set",
            "SYN-PANEL-SYNTHETIC",
            "desk",
        ],
        &store,
        &mut never_enumerate,
    );

    assert_eq!(listed.code, 0, "{}", listed.stderr);
    assert!(listed.stderr.contains("profiles.ron"), "{}", listed.stderr);
    assert!(
        listed
            .stdout
            .contains("\tinputs=displayport-1,hdmi-1,input-0x1b\t"),
        "{}",
        listed.stdout
    );
    assert_eq!(aliased.code, 0, "{}", aliased.stderr);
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
    let listed = invoke(
        ["monitor-automation", "list", "--porcelain"],
        &store,
        &mut enumerate,
    );

    assert_eq!(listed.code, 0);
    assert!(
        listed.stdout.starts_with("desk\t"),
        "unexpected list output: {}",
        listed.stdout
    );
}

#[test]
fn an_ordinary_name_selects_its_monitor_ignoring_case() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let id = fake_monitor().0.id.to_string();
    let mut never_enumerate = || -> Result<Vec<DetectedMonitor>, String> {
        panic!("alias commands must not enumerate monitors")
    };

    for (alias, selector) in [("Asus", "asus"), ("Living room", "LIVING ROOM")] {
        let set = invoke(
            ["monitor-automation", "alias", "set", id.as_str(), alias],
            &store,
            &mut never_enumerate,
        );
        assert_eq!(set.code, 0, "{}", set.stderr);

        let (monitor, state) = fake_monitor();
        let mut monitor = Some(monitor);
        let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);
        let result = invoke(
            ["monitor-automation", "set", selector, "hdmi-1"],
            &store,
            &mut enumerate,
        );

        assert_eq!(result.code, 0, "{selector}: {}", result.stderr);
        assert_eq!(state.lock().expect("state").writes, vec![(0x60, 0x11)]);
    }
}

#[test]
fn set_uses_the_explicit_monitor_id() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let (monitor, state) = fake_monitor();
    let id = monitor.id.to_string();
    let mut monitor = Some(monitor);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);

    let result = invoke(
        [
            "monitor-automation",
            "set",
            id.as_str(),
            "input-0x1b",
            "--porcelain",
        ],
        &store,
        &mut enumerate,
    );

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(state.lock().expect("state").writes, vec![(0x60, 0x1b)]);
    assert_eq!(result.stdout, format!("{id}\tinput=input-0x1b\n"));
    assert!(result.stderr.is_empty());
}

#[test]
fn an_input_the_monitor_does_not_report_is_a_usage_error_naming_its_inputs() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let (monitor, state) = fake_monitor();
    let id = monitor.id.to_string();
    let mut monitor = Some(monitor);
    let mut enumerate = || Ok::<_, String>(vec![monitor.take().expect("one enumeration")]);

    let result = invoke(
        ["monitor-automation", "set", id.as_str(), "hdmi-2"],
        &store,
        &mut enumerate,
    );

    assert_eq!(result.code, 2);
    assert!(result.stderr.contains("'hdmi-2'"), "{}", result.stderr);
    assert!(
        result.stderr.contains("displayport-1, hdmi-1, input-0x1b"),
        "{}",
        result.stderr
    );
    assert!(state.lock().expect("state").writes.is_empty());
}

#[test]
fn malformed_input_name_is_a_usage_error_without_enumeration() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let mut never_enumerate = || -> Result<Vec<DetectedMonitor>, String> {
        panic!("invalid command must not enumerate monitors")
    };

    let result = invoke(
        ["monitor-automation", "set", "SYN-PANEL-SYNTHETIC", "HDMI 1"],
        &store,
        &mut never_enumerate,
    );

    assert_eq!(result.code, 2);
    assert!(result.stdout.is_empty());
    assert!(result.stderr.contains("invalid input name 'HDMI 1'"));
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

/// `monitor` as a different display, with its own stable ID.
fn with_serial(mut monitor: DetectedMonitor, serial: &str) -> DetectedMonitor {
    monitor.identity.serial_number = Some(serial.to_owned());
    monitor.id = MonitorId::from_identity(&monitor.identity);
    monitor
}

fn set_alias(store: &ConfigStore, id: &MonitorId, alias: &str) {
    let mut never_enumerate = || -> Result<Vec<DetectedMonitor>, String> {
        panic!("alias commands must not enumerate monitors")
    };
    let set = invoke(
        ["monitor-automation", "alias", "set", id.as_str(), alias],
        store,
        &mut never_enumerate,
    );
    assert_eq!(set.code, 0, "{}", set.stderr);
}

/// Runs `args` against a fresh enumeration of `monitors`.
fn invoke_with(
    store: &ConfigStore,
    monitors: impl FnOnce() -> Vec<DetectedMonitor>,
    args: &[&str],
) -> Invocation {
    let mut monitors = Some(monitors());
    let mut enumerate = || Ok::<_, String>(monitors.take().expect("one enumeration"));
    invoke(
        std::iter::once("monitor-automation").chain(args.iter().copied()),
        store,
        &mut enumerate,
    )
}

#[test]
fn list_is_a_table_aligned_by_display_width_with_the_current_input_marked() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let desk = fake_monitor().0;
    let side = with_serial(silent_monitor(), "SIDE");
    // Three characters two columns wide each, so wider than they are long.
    set_alias(&store, &desk.id, "デスク");
    set_alias(&store, &side.id, "Side");

    let listed = invoke_with(
        &store,
        || vec![fake_monitor().0, with_serial(silent_monitor(), "SIDE")],
        &["list"],
    );

    assert_eq!(listed.code, 0, "{}", listed.stderr);
    assert_eq!(
        listed.stdout,
        "MONITOR  MODEL  CONNECTION   INPUTS\n\
         デスク   PANEL  DisplayPort  displayport-1 (current), hdmi-1, input-0x1b\n\
         Side     PANEL  DisplayPort  doesn't respond to DDC/CI\n"
    );
    assert!(listed.stderr.is_empty(), "no detail: {}", listed.stderr);
}

#[test]
fn list_leaves_the_current_input_unmarked_when_reading_it_fails() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);

    let listed = invoke_with(
        &store,
        || {
            let (monitor, state) = fake_monitor();
            state.lock().expect("state").read_error = Some(DdcError::new("synthetic read failure"));
            vec![monitor]
        },
        &["list"],
    );

    assert_eq!(listed.code, 0, "{}", listed.stderr);
    assert!(
        listed
            .stdout
            .ends_with("  displayport-1, hdmi-1, input-0x1b\n"),
        "{}",
        listed.stdout
    );
    assert!(!listed.stdout.contains("(current)"), "{}", listed.stdout);
    assert!(listed.stderr.is_empty(), "{}", listed.stderr);
}

#[test]
fn list_gives_a_short_reason_for_each_monitor_that_cant_switch() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let no_list = || {
        let (monitor, state) = fake_monitor();
        state.lock().expect("state").capabilities = Some("(prot(monitor)vcp(10 12))".to_owned());
        with_serial(monitor, "NOLIST")
    };
    let ambiguous = || {
        let mut monitor = with_serial(fake_monitor().0, "AMBIGUOUS");
        monitor.ddc = DdcAccess::Ambiguous {
            description: "PANEL".to_owned(),
        };
        monitor
    };
    let no_handle = || {
        let mut monitor = with_serial(fake_monitor().0, "NOHANDLE");
        monitor.ddc = DdcAccess::Unavailable {
            description: "PANEL".to_owned(),
            error: DdcError::new("synthetic: no physical monitor"),
        };
        monitor
    };
    let broken = || {
        with_serial(
            failing_monitor(DdcError::with_code("synthetic bus failure", 0x8000_4005)),
            "BROKEN",
        )
    };
    let monitors = || {
        vec![
            idle_monitor(),
            mirrored_monitor(),
            ambiguous(),
            no_handle(),
            with_serial(silent_monitor(), "SILENT"),
            broken(),
            no_list(),
        ]
    };
    let ids = monitors()
        .iter()
        .map(|monitor| monitor.id.to_string())
        .collect::<Vec<_>>();

    let listed = invoke_with(&store, monitors, &["list"]);

    assert_eq!(listed.code, 0, "{}", listed.stderr);
    assert!(listed.stderr.is_empty(), "{}", listed.stderr);
    let reasons = ids
        .iter()
        .map(|id| {
            let row = listed
                .stdout
                .lines()
                .find(|row| row.starts_with(id.as_str()))
                .unwrap_or_else(|| panic!("{id} is listed: {}", listed.stdout));
            row.rsplit("  ")
                .next()
                .expect("an INPUTS column")
                .to_owned()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        reasons,
        [
            "not in use by Windows",
            "duplicated by Windows",
            "Windows can't tell which connection is its own",
            "doesn't respond to DDC/CI",
            "doesn't respond to DDC/CI",
            "This monitor's inputs couldn't be read.",
            "no input list",
        ]
    );
}

#[test]
fn get_and_set_name_the_monitor_by_its_alias_or_else_its_stable_id() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let id = fake_monitor().0.id.to_string();

    let get = invoke_with(&store, || vec![fake_monitor().0], &["get", id.as_str()]);
    assert_eq!(get.code, 0, "{}", get.stderr);
    assert_eq!(get.stdout, format!("{id}: displayport-1\n"));

    set_alias(&store, &fake_monitor().0.id, "Asus");
    let get = invoke_with(&store, || vec![fake_monitor().0], &["get", id.as_str()]);
    let set = invoke_with(
        &store,
        || vec![fake_monitor().0],
        &["set", "asus", "hdmi-1"],
    );

    assert_eq!(get.stdout, "Asus: displayport-1\n");
    assert_eq!(set.code, 0, "{}", set.stderr);
    assert_eq!(set.stdout, "Asus: switched to hdmi-1\n");
}

#[test]
fn probe_prints_one_aligned_field_per_line() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let id = fake_monitor().0.id.to_string();

    let probe = invoke_with(&store, || vec![fake_monitor().0], &["probe", id.as_str()]);

    assert_eq!(probe.code, 0, "{}", probe.stderr);
    let lines = probe.stdout.lines().collect::<Vec<_>>();
    for expected in [
        format!("monitor:      {id}"),
        "manufacturer: SYN".to_owned(),
        "product:      0x0001".to_owned(),
        "model:        PANEL".to_owned(),
        "connection:   DisplayPort".to_owned(),
        "reported:     0x0F, 0x11, 0x1B".to_owned(),
        "current:      0x0F".to_owned(),
        "input-source: 0x010f".to_owned(),
        "maximum:      0x001b".to_owned(),
        "inputs:       displayport-1, hdmi-1, input-0x1b".to_owned(),
        "capabilities: (prot(monitor)vcp(10 60(0f 11 1b)))".to_owned(),
    ] {
        assert!(
            lines.contains(&expected.as_str()),
            "{expected}: {}",
            probe.stdout
        );
    }
    assert_eq!(lines.len(), 11, "{}", probe.stdout);
}

#[test]
fn alias_list_is_a_table() {
    let temp = TempDir::new().expect("temp");
    let store = config_store(&temp);
    let id = fake_monitor().0.id;
    set_alias(&store, &id, "Asus");

    let listed = invoke_with(&store, Vec::new, &["alias", "list"]);

    assert_eq!(listed.code, 0, "{}", listed.stderr);
    assert_eq!(listed.stdout, format!("ALIAS  MONITOR ID\nAsus   {id}\n"));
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
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run(args, store, enumerate, &mut stdout, &mut stderr);
    Invocation {
        code,
        stdout: String::from_utf8(stdout).expect("stdout UTF-8"),
        stderr: String::from_utf8(stderr).expect("stderr UTF-8"),
    }
}
