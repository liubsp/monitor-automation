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

    let listed = run(&["list"]);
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
        ["monitor-automation", "get", id.as_str()],
        &store,
        &mut enumerate,
    );
    let probe = invoke(
        ["monitor-automation", "probe", id.as_str()],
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
            ["monitor-automation", "probe", id.as_str()],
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
        ["monitor-automation", "probe", id.as_str()],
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
        (vec!["list"], 0),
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

    let listed = invoke(["monitor-automation", "list"], &store, &mut enumerate);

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
        ["monitor-automation", "probe", id.as_str()],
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

    let listed = run(&["list"]);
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

    let probe = run(&["probe", id.as_str()]);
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

    let listed = invoke(["monitor-automation", "list"], &store, &mut enumerate);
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

    let listed = invoke(["monitor-automation", "list"], &store, &mut enumerate);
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
    let listed = invoke(["monitor-automation", "list"], &store, &mut enumerate);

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
        ["monitor-automation", "set", id.as_str(), "input-0x1b"],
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
