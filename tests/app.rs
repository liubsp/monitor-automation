use monitor_automation::{
    app::{AppError, DdcOperation, MonitorService, ProbeInputs},
    capabilities::{InputValues, input_values},
    config::{Config, MonitorConfig},
    identity::{MonitorId, MonitorIdentity},
    input::{Input, InputName},
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor, NoHandle},
    profile::ProfileRegistry,
};
use std::{
    collections::BTreeSet,
    fs,
    sync::{Arc, Mutex},
};
use tempfile::TempDir;

const CAPABILITIES: &str = "(prot(monitor)type(lcd)vcp(10 12 60(0f 11 1b) b6)mccs_ver(2.2))";

#[derive(Clone)]
struct FakeState {
    capabilities: Result<String, DdcError>,
    capability_reads: usize,
    input: Result<DdcValue, DdcError>,
    write_error: Option<DdcError>,
    writes: Vec<(u8, u16)>,
}

struct FakeHandle {
    description: String,
    state: Arc<Mutex<FakeState>>,
}

impl DdcHandle for FakeHandle {
    fn description(&self) -> &str {
        &self.description
    }

    fn capabilities(&mut self) -> Result<String, DdcError> {
        let mut state = self.state.lock().expect("state");
        state.capability_reads += 1;
        state.capabilities.clone()
    }

    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError> {
        assert_eq!(code, 0x60);
        self.state.lock().expect("state").input.clone()
    }

    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError> {
        let mut state = self.state.lock().expect("state");
        if let Some(error) = state.write_error.clone() {
            return Err(error);
        }
        state.writes.push((code, value));
        Ok(())
    }
}

fn identity(model: &str, serial: &str) -> MonitorIdentity {
    MonitorIdentity {
        manufacturer_id: "SYN".to_owned(),
        product_code: 0x0001,
        model_name: Some(model.to_owned()),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    }
}

fn asus_identity(serial: &str) -> MonitorIdentity {
    MonitorIdentity {
        manufacturer_id: "AUS".to_owned(),
        product_code: 0xAA06,
        ..identity("XG32UCWMG", serial)
    }
}

fn fake_monitor(
    model: &str,
    serial: &str,
    raw_input: u16,
) -> (DetectedMonitor, Arc<Mutex<FakeState>>) {
    monitor_with(
        identity(model, serial),
        Ok(CAPABILITIES.to_owned()),
        raw_input,
    )
}

fn monitor_with(
    identity: MonitorIdentity,
    capabilities: Result<String, DdcError>,
    raw_input: u16,
) -> (DetectedMonitor, Arc<Mutex<FakeState>>) {
    let id = MonitorId::from_identity(&identity);
    let state = Arc::new(Mutex::new(FakeState {
        capabilities,
        capability_reads: 0,
        input: Ok(DdcValue {
            current: raw_input,
            maximum: 0x1b,
        }),
        write_error: None,
        writes: Vec::new(),
    }));
    let handle = FakeHandle {
        description: identity.model_name.clone().unwrap_or_default(),
        state: Arc::clone(&state),
    };
    (
        DetectedMonitor {
            id,
            identity,
            connection: Connection {
                source_name: Some(r"\\.\DISPLAY1".to_owned()),
                target_name: Some("DisplayPort".to_owned()),
            },
            ddc: DdcAccess::Available(Box::new(handle)),
        },
        state,
    )
}

fn no_ddc_monitor(serial: &str) -> DetectedMonitor {
    let identity = identity("PANEL", serial);
    DetectedMonitor {
        id: MonitorId::from_identity(&identity),
        identity,
        connection: Connection {
            source_name: Some(r"\\.\DISPLAY2".to_owned()),
            target_name: Some("HDMI".to_owned()),
        },
        ddc: DdcAccess::Unavailable {
            description: "PANEL".to_owned(),
            error: DdcError::new("DDC unavailable"),
        },
    }
}

fn no_profiles() -> ProfileRegistry {
    ProfileRegistry::default()
}

/// A version 1 profiles file with `entries`.
fn profiles_file(entries: &str) -> String {
    format!("(version: 1, profiles: [{entries}])")
}

fn profiles(entries: &str) -> ProfileRegistry {
    ProfileRegistry::from_ron(&profiles_file(entries)).expect("synthetic profiles")
}

/// A profile for the synthetic `PANEL` model.
fn panel_profile(fields: &str) -> String {
    format!(
        "(name: \"Synthetic panel\", manufacturer_id: \"SYN\", product_code: 0x0001, \
         model_name: \"PANEL\", {fields})"
    )
}

fn listed_inputs(
    profiles: ProfileRegistry,
    identity: MonitorIdentity,
    capabilities: &str,
) -> Vec<String> {
    let (monitor, _) = monitor_with(identity, Ok(capabilities.to_owned()), 0x0f);
    let mut service = MonitorService::new(vec![monitor], Config::default(), profiles);
    names(&service.list()[0].inputs)
}

fn names(inputs: &[Input]) -> Vec<String> {
    inputs
        .iter()
        .map(|input| input.name().to_string())
        .collect()
}

fn labels(inputs: &[Input]) -> Vec<String> {
    inputs
        .iter()
        .map(|input| input.label().into_owned())
        .collect()
}

fn name(text: &str) -> InputName {
    text.parse().expect("input name")
}

#[test]
fn explicit_ids_and_aliases_select_the_requested_duplicate_model() {
    let (first, _) = fake_monitor("PANEL", "ONE", 0x0f);
    let first_id = first.id.clone();
    let (second, _) = fake_monitor("PANEL", "TWO", 0x1b);
    let second_id = second.id.clone();
    let mut config = Config::default();
    config
        .set_alias(second_id.clone(), "desk", &[first_id.clone(), second_id])
        .expect("alias");
    let mut service = MonitorService::new(vec![first, second], config, no_profiles());

    let first_reading = service.get_input(first_id.as_str()).expect("first monitor");
    let aliased_reading = service.get_input("desk").expect("aliased monitor");

    assert_eq!(first_reading.monitor_id, first_id);
    assert_eq!(first_reading.input, Input::standard(0x0f));
    assert_eq!(aliased_reading.input, Input::standard(0x1b));
}

#[test]
fn stable_id_selection_cannot_be_shadowed_by_an_alias() {
    let (first, _) = fake_monitor("PANEL", "ONE", 0x0f);
    let first_id = first.id.clone();
    let (second, _) = fake_monitor("PANEL", "TWO", 0x1b);
    let mut config = Config::default();
    config.monitors.insert(
        second.id.clone(),
        MonitorConfig {
            alias: Some(first_id.to_string()),
            ..MonitorConfig::default()
        },
    );
    let mut service = MonitorService::new(vec![first, second], config, no_profiles());

    let reading = service
        .get_input(first_id.as_str())
        .expect("stable monitor ID");

    assert_eq!(reading.monitor_id, first_id);
    assert_eq!(reading.input, Input::standard(0x0f));
}

#[test]
fn alias_to_duplicate_stable_id_is_ambiguous() {
    let (first, _) = fake_monitor("PANEL", "DUPLICATE", 0x0f);
    let duplicate_id = first.id.clone();
    let (second, _) = fake_monitor("PANEL", "DUPLICATE", 0x1b);
    let mut config = Config::default();
    config
        .set_alias(
            duplicate_id.clone(),
            "desk",
            std::slice::from_ref(&duplicate_id),
        )
        .expect("alias");
    let mut service = MonitorService::new(vec![first, second], config, no_profiles());

    assert!(matches!(
        service.get_input("desk"),
        Err(AppError::AmbiguousMonitor(selector)) if selector == duplicate_id.as_str()
    ));
}

#[test]
fn unknown_selector_and_disconnected_alias_have_distinct_errors() {
    let (monitor, _) = fake_monitor("PANEL", "ONE", 0x0f);
    let mut config = Config::default();
    config
        .set_alias(monitor_id("MISSING"), "laptop", &[])
        .expect("alias");
    let mut service = MonitorService::new(vec![monitor], config, no_profiles());

    assert!(matches!(
        service.get_input("not-there"),
        Err(AppError::UnknownMonitor(selector)) if selector == "not-there"
    ));
    assert!(matches!(
        service.get_input("laptop"),
        Err(AppError::DisconnectedAlias { alias, .. }) if alias == "laptop"
    ));
}

#[test]
fn a_monitor_without_a_profile_offers_the_inputs_its_capabilities_report() {
    let (monitor, _) = fake_monitor("PANEL", "ONE", 0x0f);
    let mut service = MonitorService::new(vec![monitor], Config::default(), no_profiles());

    let summaries = service.list();

    assert_eq!(
        names(&summaries[0].inputs),
        ["displayport-1", "hdmi-1", "input-0x1b"]
    );
    assert_eq!(
        labels(&summaries[0].inputs),
        ["DisplayPort 1", "HDMI 1", "Input 0x1B"]
    );
    assert_eq!(summaries[0].input_error, None);
}

#[test]
fn a_generic_monitor_switches_to_an_input_by_its_config_name() {
    let (first, first_state) = fake_monitor("PANEL", "ONE", 0x0f);
    let (second, second_state) = fake_monitor("PANEL", "TWO", 0x0f);
    let selector = second.id.to_string();
    let mut service = MonitorService::new(vec![first, second], Config::default(), no_profiles());

    service
        .set_input(&selector, &name("input-0x1b"))
        .expect("set non-standard input");
    service
        .set_input(&selector, &name("hdmi-1"))
        .expect("set standard input");

    assert!(first_state.lock().expect("first state").writes.is_empty());
    assert_eq!(
        second_state.lock().expect("second state").writes,
        [(0x60, 0x1b), (0x60, 0x11)]
    );
}

#[test]
fn an_input_the_monitor_does_not_report_cannot_be_written() {
    let (monitor, state) = fake_monitor("PANEL", "ONE", 0x0f);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), no_profiles());

    for unreported in ["hdmi-2", "input-0x1a", "usb-c"] {
        let error = service
            .set_input(&selector, &name(unreported))
            .expect_err("unreported input");
        assert!(
            matches!(&error, AppError::UnknownInput { input, .. } if input.as_str() == unreported),
            "{error}"
        );
        assert!(error.to_string().contains("displayport-1"), "{error}");
    }
    assert!(state.lock().expect("state").writes.is_empty());
}

#[test]
fn a_monitor_that_does_not_report_input_switching_cannot_be_written() {
    let (monitor, state) = monitor_with(
        identity("PANEL", "ONE"),
        Ok("(prot(monitor)vcp(10 12))".to_owned()),
        0x0f,
    );
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), no_profiles());

    assert!(matches!(
        service.set_input(&selector, &name("displayport-1")),
        Err(AppError::NoInputSwitching { .. })
    ));
    assert!(state.lock().expect("state").writes.is_empty());
}

#[test]
fn monitors_without_input_switching_offer_no_inputs_and_leave_others_unaffected() {
    let (generic, _) = fake_monitor("PANEL", "ONE", 0x0f);
    let (no_input_entry, _) = monitor_with(
        identity("PANEL", "TWO"),
        Ok("(prot(monitor)vcp(10 12))".to_owned()),
        0x0f,
    );
    let (unreadable, _) = monitor_with(
        identity("PANEL", "THREE"),
        Err(DdcError::new("synthetic capabilities failure")),
        0x0f,
    );
    let mut service = MonitorService::new(
        vec![generic, no_input_entry, unreadable, no_ddc_monitor("FOUR")],
        Config::default(),
        no_profiles(),
    );

    let summaries = service.list();

    assert_eq!(summaries.len(), 4);
    assert_eq!(summaries[0].inputs.len(), 3);
    assert!(summaries[1].inputs.is_empty());
    assert_eq!(summaries[1].input_error, None);
    assert_eq!(summaries[1].no_ddc, None);
    assert!(summaries[2].inputs.is_empty());
    assert!(
        summaries[2]
            .input_error
            .as_ref()
            .is_some_and(|error| error.to_string() == "synthetic capabilities failure")
    );
    assert!(summaries[3].inputs.is_empty());
    assert_eq!(
        summaries[3].no_ddc,
        Some(NoHandle::Unavailable(DdcError::new("DDC unavailable")))
    );
}

#[test]
fn the_asus_profile_offers_its_verified_inputs_whatever_the_capabilities_report() {
    let (monitor, state) = monitor_with(
        asus_identity("ONE"),
        Ok("(prot(monitor)vcp(10 60(05 06) b6))".to_owned()),
        0x1a,
    );
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(
        vec![monitor],
        Config::default(),
        ProfileRegistry::built_in(),
    );

    let summaries = service.list();
    assert_eq!(
        names(&summaries[0].inputs),
        ["usb-c", "displayport-1", "hdmi-1", "hdmi-2"]
    );
    assert_eq!(
        labels(&summaries[0].inputs),
        ["USB-C", "DisplayPort 1", "HDMI 1", "HDMI 2"]
    );
    assert_eq!(
        service.get_input(&selector).expect("reading").input.label(),
        "USB-C"
    );

    service
        .set_input(&selector, &name("usb-c"))
        .expect("set vendor input");
    assert_eq!(state.lock().expect("state").writes, [(0x60, 0x1a)]);
}

#[test]
fn the_asus_profile_does_not_apply_to_a_different_product_code() {
    let mut identity = asus_identity("ONE");
    identity.product_code = 0xAA07;

    assert_eq!(
        listed_inputs(
            ProfileRegistry::built_in(),
            identity,
            "(prot(monitor)vcp(60(1a 0f)))"
        ),
        ["input-0x1a", "displayport-1"]
    );
}

#[test]
fn the_built_in_profiles_parse_and_give_every_input_value_its_own_valid_name() {
    let registry = ProfileRegistry::built_in();

    assert!(!registry.profiles().is_empty());
    for profile in registry.profiles() {
        let names = (0..=u8::MAX)
            .map(|value| profile.input(value).name())
            .collect::<BTreeSet<_>>();
        assert_eq!(names.len(), 256, "{} reuses an input name", profile.name());
        for name in names {
            assert_eq!(
                name.as_str().parse::<InputName>(),
                Ok(name.clone()),
                "{}",
                profile.name()
            );
        }
    }
}

#[test]
fn a_profile_applies_only_to_its_exact_manufacturer_product_code_and_model() {
    let registry = || {
        profiles(&panel_profile(
            "names: [(value: 0x1B, name: \"usb-c\", label: \"USB-C\")]",
        ))
    };
    let mut other_manufacturer = identity("PANEL", "ONE");
    other_manufacturer.manufacturer_id = "SYM".to_owned();
    let mut other_product = identity("PANEL", "ONE");
    other_product.product_code = 0x0002;
    let mut no_model = identity("PANEL", "ONE");
    no_model.model_name = None;

    assert_eq!(
        listed_inputs(registry(), identity("PANEL", "ONE"), CAPABILITIES),
        ["displayport-1", "hdmi-1", "usb-c"]
    );
    for other in [
        other_manufacturer,
        other_product,
        identity("PANEL 2", "ONE"),
        no_model,
    ] {
        assert_eq!(
            listed_inputs(registry(), other.clone(), CAPABILITIES),
            ["displayport-1", "hdmi-1", "input-0x1b"],
            "{other:?}"
        );
    }
}

#[test]
fn a_profile_renames_reported_values_and_adds_values_the_monitor_omits() {
    let registry = profiles(&panel_profile(
        "names: [\
            (value: 0x1B, name: \"usb-c\", label: \"USB-C\"),\
            (value: 0x11, name: \"hdmi-front\", label: \"HDMI (front)\"),\
            (value: 0x1D, name: \"thunderbolt\", label: \"Thunderbolt\"),\
         ]",
    ));
    let (monitor, state) = fake_monitor("PANEL", "ONE", 0x1d);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), registry);

    let summaries = service.list();
    assert_eq!(
        names(&summaries[0].inputs),
        ["displayport-1", "hdmi-front", "usb-c", "thunderbolt"]
    );
    assert_eq!(
        labels(&summaries[0].inputs),
        ["DisplayPort 1", "HDMI (front)", "USB-C", "Thunderbolt"]
    );
    assert_eq!(
        service.get_input(&selector).expect("reading").input.label(),
        "Thunderbolt"
    );
    service
        .set_input(&selector, &name("thunderbolt"))
        .expect("set added input");
    assert_eq!(state.lock().expect("state").writes, [(0x60, 0x1d)]);
}

#[test]
fn a_profile_can_give_a_vendor_code_a_standard_name_which_the_standard_value_then_gives_up() {
    let registry = profiles(&panel_profile(
        "names: [(value: 0x1D, name: \"hdmi-1\", label: \"HDMI 1\")]",
    ));
    let (monitor, state) = fake_monitor("PANEL", "ONE", 0x0f);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), registry);

    let summaries = service.list();
    assert_eq!(
        names(&summaries[0].inputs),
        ["displayport-1", "input-0x11", "input-0x1b", "hdmi-1"]
    );
    assert_eq!(
        labels(&summaries[0].inputs),
        ["DisplayPort 1", "Input 0x11", "Input 0x1B", "HDMI 1"]
    );
    service
        .set_input(&selector, &name("hdmi-1"))
        .expect("set the renamed port");
    service
        .set_input(&selector, &name("input-0x11"))
        .expect("set the displaced standard value");
    assert_eq!(
        state.lock().expect("state").writes,
        [(0x60, 0x1d), (0x60, 0x11)]
    );
}

#[test]
fn a_profile_name_that_collides_with_another_input_is_rejected_with_a_clear_error() {
    for (names, taken_by) in [
        (
            "(value: 0x1B, name: \"input-0x11\", label: \"USB-C\"), \
             (value: 0x1D, name: \"hdmi-1\", label: \"HDMI 1\")",
            "0x11",
        ),
        (
            "(value: 0x1B, name: \"input-0x1c\", label: \"USB-C\")",
            "0x1C",
        ),
        (
            "(value: 0x1B, name: \"usb-c\", label: \"USB-C\"), \
             (value: 0x1D, name: \"usb-c\", label: \"USB-C 2\")",
            "0x1D",
        ),
    ] {
        let error =
            ProfileRegistry::from_ron(&profiles_file(&panel_profile(&format!("names: [{names}]"))))
                .expect_err("colliding name");
        let message = error.to_string();
        assert!(message.contains("Synthetic panel"), "{message}");
        assert!(message.contains(taken_by), "{names}: {message}");
    }
}

#[test]
fn a_profile_may_give_a_code_name_only_to_its_own_value() {
    for (name, reason) in [
        ("input-0x11", "code name of input 0x11"),
        ("input-0x1", "form of a code name"),
        ("input-0x01b", "form of a code name"),
        ("input-0xzz", "form of a code name"),
    ] {
        let contents = profiles_file(&panel_profile(&format!(
            "names: [(value: 0x1B, name: \"{name}\", label: \"USB-C\")]"
        )));
        let error = ProfileRegistry::from_ron(&contents)
            .expect_err(name)
            .to_string();
        assert!(error.contains("Synthetic panel"), "{name}: {error}");
        assert!(error.contains(reason), "{name}: {error}");
    }

    ProfileRegistry::from_ron(&profiles_file(&panel_profile(
        "names: [(value: 0x1B, name: \"input-0x1b\", label: \"USB-C\")]",
    )))
    .expect("a value's own code name");
}

#[test]
fn invalid_profile_files_are_rejected() {
    let panel = panel_profile("");
    for (contents, reason) in [
        ("this is not RON".to_owned(), ""),
        (
            format!("(profiles: [{panel}])"),
            "expected profiles version 1",
        ),
        (
            format!("(version: 2, profiles: [{panel}])"),
            "expected profiles version 1",
        ),
        (
            profiles_file(&panel_profile(
                "names: [(value: 0x1B, name: \"USB C\", label: \"USB-C\")]",
            )),
            "invalid input name",
        ),
        (
            profiles_file(&panel_profile(
                "names: [(value: 0x1B, name: \"usb-c\", label: \"\")]",
            )),
            "empty label",
        ),
        (
            profiles_file(&panel_profile(
                "names: [(value: 0x1B, name: \"usb-c\", label: \"USB-C\"), \
                 (value: 0x1B, name: \"usb-c-2\", label: \"USB-C 2\")]",
            )),
            "0x1B twice",
        ),
        (
            profiles_file(&panel_profile("inputs: Some([0x0F, 0x0F])")),
            "0x0F twice",
        ),
        (
            profiles_file(&panel_profile(
                "names: [(value: 0x1D, name: \"usb-c\", label: \"USB-C\")], \
                 inputs: [0x0F, 0x11]",
            )),
            "names input 0x1D, which its inputs list leaves out",
        ),
        (
            profiles_file(&panel_profile("brand_default: true")),
            "brand_default",
        ),
        (
            profiles_file(&format!("{panel}, {panel}")),
            "SYN 0x0001 PANEL",
        ),
    ] {
        let error = ProfileRegistry::from_ron(&contents)
            .expect_err(&contents)
            .to_string();
        assert!(error.contains(reason), "{contents}: {error}");
    }
}

#[test]
fn a_profile_without_a_model_name_matches_only_monitors_without_one() {
    let registry = || {
        profiles(
            "(name: \"Nameless panel\", manufacturer_id: \"SYN\", product_code: 0x0001, \
             names: [(value: 0x1B, name: \"usb-c\", label: \"USB-C\")])",
        )
    };
    let mut nameless = identity("PANEL", "ONE");
    nameless.model_name = None;

    assert_eq!(
        listed_inputs(registry(), nameless, CAPABILITIES),
        ["displayport-1", "hdmi-1", "usb-c"]
    );
    assert_eq!(
        listed_inputs(registry(), identity("PANEL", "ONE"), CAPABILITIES),
        ["displayport-1", "hdmi-1", "input-0x1b"]
    );
}

#[test]
fn a_user_profiles_file_adds_models_and_replaces_built_in_ones() {
    let temp = TempDir::new().expect("temp");
    let path = temp.path().join("profiles.ron");
    fs::write(
        &path,
        profiles_file(&format!(
            "{}, (name: \"Replaced ASUS\", manufacturer_id: \"AUS\", product_code: 0xAA06, \
             model_name: \"XG32UCWMG\", names: [(value: 0x1A, name: \"usb-c-dp\", label: \"USB-C DP\")])",
            panel_profile("names: [(value: 0x1B, name: \"usb-c\", label: \"USB-C\")]")
        )),
    )
    .expect("write profiles");

    let (registry, error) = ProfileRegistry::load(&path);

    assert!(error.is_none(), "{error:?}");
    assert_eq!(
        listed_inputs(registry.clone(), identity("PANEL", "ONE"), CAPABILITIES),
        ["displayport-1", "hdmi-1", "usb-c"]
    );
    assert_eq!(
        listed_inputs(registry, asus_identity("ONE"), "(vcp(60(1a 0f)))"),
        ["usb-c-dp", "displayport-1"]
    );
}

#[test]
fn a_missing_user_profiles_file_is_normal_and_a_bad_one_is_reported_and_ignored() {
    let temp = TempDir::new().expect("temp");
    let path = temp.path().join("profiles.ron");

    let built_in = ["usb-c", "displayport-1", "hdmi-1", "hdmi-2"];
    let (registry, error) = ProfileRegistry::load(&path);
    assert!(error.is_none(), "{error:?}");
    assert_eq!(
        listed_inputs(registry, asus_identity("ONE"), "(vcp(60(1a 0f)))"),
        built_in
    );

    for contents in [
        "this is not RON".to_owned(),
        "(version: 9, profiles: [])".to_owned(),
        profiles_file(&panel_profile(
            "names: [(value: 0x1B, name: \"input-0x1c\", label: \"USB-C\")]",
        )),
    ] {
        fs::write(&path, &contents).expect("write profiles");

        let (registry, error) = ProfileRegistry::load(&path);

        let error = error.expect("a bad file is reported").to_string();
        assert!(error.contains("profiles.ron"), "{contents}: {error}");
        assert_eq!(
            listed_inputs(registry, asus_identity("ONE"), "(vcp(60(1a 0f)))"),
            built_in,
            "built-ins still apply: {contents}"
        );
    }
}

#[test]
fn a_profile_input_list_replaces_missing_or_wrong_capabilities() {
    let profiles = profiles(&panel_profile(
        "names: [(value: 0x1D, name: \"usb-c\", label: \"USB-C\")], inputs: Some([0x1D, 0x0F])",
    ));
    let (missing, missing_state) = monitor_with(
        identity("PANEL", "ONE"),
        Ok("(prot(monitor)vcp(10 12))".to_owned()),
        0x0f,
    );
    let (wrong, _) = fake_monitor("PANEL", "TWO", 0x0f);
    let (unreadable, _) = monitor_with(
        identity("PANEL", "THREE"),
        Err(DdcError::new("synthetic capabilities failure")),
        0x0f,
    );
    let selector = missing.id.to_string();
    let mut service = MonitorService::new(
        vec![missing, wrong, unreadable],
        Config::default(),
        profiles,
    );

    for summary in service.list() {
        assert_eq!(names(&summary.inputs), ["usb-c", "displayport-1"]);
        assert_eq!(summary.input_error, None);
    }
    service
        .set_input(&selector, &name("usb-c"))
        .expect("set profile input");
    assert_eq!(missing_state.lock().expect("state").writes, [(0x60, 0x1d)]);
}

#[test]
fn a_reading_outside_the_reported_list_is_still_named_by_its_code() {
    let (monitor, _) = fake_monitor("PANEL", "ONE", 0x99);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), no_profiles());

    let reading = service.get_input(&selector).expect("input reading");

    assert_eq!(reading.raw_value, 0x99);
    assert_eq!(reading.input.name().as_str(), "input-0x99");
}

#[test]
fn read_and_write_errors_name_the_selected_monitor_and_operation() {
    let (read_monitor, read_state) = fake_monitor("PANEL", "READ", 0x0f);
    let read_id = read_monitor.id.clone();
    read_state.lock().expect("read state").input = Err(DdcError::new("read failed"));
    let mut read_service =
        MonitorService::new(vec![read_monitor], Config::default(), no_profiles());

    let read_error = read_service
        .get_input(read_id.as_str())
        .expect_err("read should fail");
    assert!(matches!(
        read_error,
        AppError::Ddc {
            monitor_id,
            operation: DdcOperation::ReadInput,
            ..
        } if monitor_id == read_id
    ));

    let (write_monitor, write_state) = fake_monitor("PANEL", "WRITE", 0x0f);
    let write_id = write_monitor.id.clone();
    write_state.lock().expect("write state").write_error = Some(DdcError::new("write failed"));
    let mut write_service =
        MonitorService::new(vec![write_monitor], Config::default(), no_profiles());

    let write_error = write_service
        .set_input(write_id.as_str(), &name("hdmi-1"))
        .expect_err("write should fail");
    assert!(matches!(
        write_error,
        AppError::Ddc {
            monitor_id,
            operation: DdcOperation::WriteInput,
            ..
        } if monitor_id == write_id
    ));
}

#[test]
fn probe_returns_capabilities_the_inputs_they_report_and_the_raw_input_source() {
    let (monitor, _) = fake_monitor("PANEL", "ONE", 0x12);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), no_profiles());

    let result = service.probe(&selector).expect("probe");

    let capabilities = result.capabilities.expect("capabilities");
    assert_eq!(capabilities.text, CAPABILITIES);
    let ProbeInputs::Listed(inputs) = &capabilities.inputs else {
        panic!("the inputs are listed: {:?}", capabilities.inputs);
    };
    assert_eq!(names(inputs), ["displayport-1", "hdmi-1", "input-0x1b"]);
    assert_eq!(result.input_source.expect("input source").current, 0x12);
}

#[test]
fn list_includes_aliases_and_unavailable_displays() {
    let (panel, _) = fake_monitor("PANEL", "ONE", 0x0f);
    let panel_id = panel.id.clone();
    let tv = no_ddc_monitor("TV");
    let tv_id = tv.id.clone();
    let mut config = Config::default();
    config
        .set_alias(panel_id.clone(), "desk", &[panel_id, tv_id.clone()])
        .expect("alias");
    let mut service = MonitorService::new(vec![panel, tv], config, no_profiles());

    let summaries = service.list();

    assert_eq!(summaries.len(), 2);
    assert_eq!(summaries[0].alias.as_deref(), Some("desk"));
    assert!(summaries[0].no_ddc.is_none());
    assert_eq!(summaries[1].id, tv_id);
    assert_eq!(summaries[1].alias, None);
    assert!(summaries[1].inputs.is_empty());
    assert_eq!(
        summaries[1].no_ddc,
        Some(NoHandle::Unavailable(DdcError::new("DDC unavailable")))
    );
}

#[test]
fn capabilities_are_read_once_per_monitor_by_one_service() {
    let (monitor, state) = fake_monitor("PANEL", "ONE", 0x0f);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), no_profiles());

    service.list();
    service
        .set_input(&selector, &name("hdmi-1"))
        .expect("set input");
    service.list();

    assert_eq!(state.lock().expect("state").capability_reads, 1);
}

#[test]
fn capabilities_report_input_values_in_the_order_the_monitor_lists_them() {
    let capabilities = "(prot(monitor)type(lcd)model(SYN1)cmds(01 02 03 0C)vcp(02 04 10 12 14(05 08 0B) \
         60(0F 03 11) 62 D6(01 04))mccs_ver(2.2))";

    assert_eq!(
        input_values(capabilities),
        InputValues::Listed(vec![0x0f, 0x03, 0x11])
    );
}

#[test]
fn capabilities_tolerate_odd_spacing_lowercase_hex_and_unspaced_codes() {
    for capabilities in [
        "( prot(monitor) vcp( 10  12 60(  0f\t11   03 ) b6 ) )",
        "(prot(monitor)vcp(021012 60(0f1103)b6))",
        "(vcp(60( 0F 11 03 )))",
    ] {
        assert_eq!(
            input_values(capabilities),
            InputValues::Listed(vec![0x0f, 0x11, 0x03]),
            "{capabilities}"
        );
    }
}

#[test]
fn capabilities_skip_nested_groups_and_sections_other_than_vcp() {
    let capabilities = "(prot(monitor)cmds(01 60(1B))vcp(14(05 (08 0B)) 60(11 0F) DC(00 01))\
                        vcpname(60(Source)))";

    assert_eq!(
        input_values(capabilities),
        InputValues::Listed(vec![0x11, 0x0f])
    );
}

#[test]
fn quirks_outside_the_input_entry_do_not_hide_it() {
    for capabilities in [
        "(prot(monitor)vcp(10 X 60(11 0F) 12))",
        "(prot(monitor)vcp(10 12G 60(11 0F) B6))",
        "(prot(monitor)vcp(102 60(11 0F) 12))",
        "(prot(monitor)vcp(14(05 8) 60(11 0F)))",
        "(prot(monitor)vcp(60(11 0F) DC(00 (01) 0Z) (02) *3))",
    ] {
        assert_eq!(
            input_values(capabilities),
            InputValues::Listed(vec![0x11, 0x0f]),
            "{capabilities}"
        );
    }
}

#[test]
fn well_formed_capabilities_without_an_input_list_report_no_input_switching() {
    for capabilities in [
        "",
        "(prot(monitor)type(lcd))",
        "(prot(monitor)vcp(10 12 B6))",
        "(prot(monitor)vcp(10 60 12))",
        "(prot(monitor)vcp(10 60() 12))",
    ] {
        assert_eq!(
            input_values(capabilities),
            InputValues::NotReported,
            "{capabilities}"
        );
    }
}

#[test]
fn a_malformed_input_entry_or_unreadable_list_is_never_guessed_at() {
    for capabilities in [
        "(prot(monitor)vcp(10 60(0F 1G) 12))",
        "(prot(monitor)vcp(10 60(0F 11",
        "(prot(monitor)vcp(10 60(0F (11)) 12))",
        "(prot(monitor)vcp(10 60(0F1) 12))",
        "(prot(monitor)vcp(10 X 12))",
    ] {
        assert_eq!(
            input_values(capabilities),
            InputValues::Unreadable,
            "{capabilities}"
        );
    }
}

#[test]
fn the_same_unreadable_capabilities_read_twice_are_kept_as_unreadable() {
    let (monitor, state) = monitor_with(
        identity("PANEL", "ONE"),
        Ok("(prot(monitor)vcp(10 60(0F 1G)))".to_owned()),
        0x0f,
    );
    let mut service = MonitorService::new(vec![monitor], Config::default(), no_profiles());

    service.list();
    state.lock().expect("state").capabilities = Ok("(prot(monitor)vcp(60(0F 1H)))".to_owned());
    service.list();
    service.list();
    let reads_before_settling = state.lock().expect("state").capability_reads;
    let summaries = (0..3).map(|_| service.list()).collect::<Vec<_>>();

    assert_eq!(
        reads_before_settling, 3,
        "a changed unreadable string is read again"
    );
    assert_eq!(
        state.lock().expect("state").capability_reads,
        3,
        "the same unreadable string twice is not read again"
    );
    for summary in summaries.iter().flatten() {
        assert!(summary.inputs.is_empty());
        assert!(summary.input_error.is_some());
    }
}

#[test]
fn unreadable_capabilities_are_read_again_while_well_formed_ones_are_kept() {
    let (unreadable, unreadable_state) = monitor_with(
        identity("PANEL", "ONE"),
        Ok("(prot(monitor)vcp(10 60(0F 1G)))".to_owned()),
        0x0f,
    );
    let (no_inputs, no_inputs_state) = monitor_with(
        identity("PANEL", "TWO"),
        Ok("(prot(monitor)vcp(10 12))".to_owned()),
        0x0f,
    );
    let mut service = MonitorService::new(
        vec![unreadable, no_inputs],
        Config::default(),
        no_profiles(),
    );

    service.list();
    let summaries = service.list();

    assert!(summaries.iter().all(|summary| summary.inputs.is_empty()));
    assert!(summaries[0].input_error.is_some());
    assert_eq!(summaries[1].input_error, None);
    assert_eq!(unreadable_state.lock().expect("state").capability_reads, 2);
    assert_eq!(no_inputs_state.lock().expect("state").capability_reads, 1);
}

#[test]
fn the_input_is_read_from_the_low_byte_of_the_input_source_value() {
    let (monitor, _) = fake_monitor("PANEL", "ONE", 0x010f);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), no_profiles());

    let reading = service.get_input(&selector).expect("input reading");

    assert_eq!(reading.raw_value, 0x010f);
    assert_eq!(reading.input.name().as_str(), "displayport-1");
}

#[test]
fn standard_input_values_get_standard_labels_and_config_names() {
    for (value, label, name) in [
        (0x01, "VGA 1", "vga-1"),
        (0x03, "DVI 1", "dvi-1"),
        (0x0f, "DisplayPort 1", "displayport-1"),
        (0x10, "DisplayPort 2", "displayport-2"),
        (0x11, "HDMI 1", "hdmi-1"),
        (0x12, "HDMI 2", "hdmi-2"),
    ] {
        let input = Input::standard(value);

        assert_eq!(input.value(), value);
        assert_eq!(input.label(), label);
        assert_eq!(input.name().as_str(), name);
    }
}

#[test]
fn non_standard_input_values_are_named_by_their_code() {
    let input = Input::standard(0x1b);

    assert_eq!(input.label(), "Input 0x1B");
    assert_eq!(input.name().as_str(), "input-0x1b");
}

#[test]
fn every_input_value_has_its_own_valid_config_name() {
    let names = (0..=u8::MAX)
        .map(|value| Input::standard(value).name())
        .collect::<std::collections::BTreeSet<_>>();

    assert_eq!(names.len(), 256);
    for name in names {
        assert_eq!(name.as_str().parse::<InputName>(), Ok(name.clone()));
    }
}

#[test]
fn input_names_reject_text_a_config_could_not_round_trip() {
    for name in ["", "HDMI-1", "hdmi 1", "hdmi_1"] {
        assert!(name.parse::<InputName>().is_err(), "{name:?}");
    }
}

fn monitor_id(serial: &str) -> MonitorId {
    MonitorId::from_identity(&identity("PANEL", serial))
}
