use monitor_automation::{
    app::{AppError, MonitorService},
    config::{Config, MonitorConfig},
    identity::{MonitorId, MonitorIdentity},
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor},
    profile::{Input, MonitorProfile, ProfileRegistry},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
struct FakeState {
    capabilities: Result<String, DdcError>,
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
        self.state.lock().expect("state").capabilities.clone()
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
        manufacturer_id: "AUS".to_owned(),
        product_code: 0xAA06,
        model_name: Some(model.to_owned()),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    }
}

fn fake_monitor(
    model: &str,
    serial: &str,
    raw_input: u16,
) -> (DetectedMonitor, Arc<Mutex<FakeState>>) {
    let identity = identity(model, serial);
    let id = MonitorId::from_identity(&identity);
    let state = Arc::new(Mutex::new(FakeState {
        capabilities: Ok("(prot(monitor) vcp(60(0f 11 12 1b)))".to_owned()),
        input: Ok(DdcValue {
            current: raw_input,
            maximum: 0x1b,
        }),
        write_error: None,
        writes: Vec::new(),
    }));
    let handle = FakeHandle {
        description: model.to_owned(),
        state: Arc::clone(&state),
    };
    (
        DetectedMonitor {
            id,
            identity,
            connection: Connection {
                source_name: r"\\.\DISPLAY1".to_owned(),
                target_name: Some("DisplayPort".to_owned()),
            },
            ddc: DdcAccess::Available(Box::new(handle)),
        },
        state,
    )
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

#[test]
fn explicit_ids_and_aliases_select_the_requested_duplicate_model() {
    let (first, _) = fake_monitor("XG32UCWMG", "ONE", 0x0f);
    let first_id = first.id.clone();
    let (second, _) = fake_monitor("XG32UCWMG", "TWO", 0x1b);
    let second_id = second.id.clone();
    let mut config = Config::default();
    config
        .set_alias(second_id.clone(), "desk", &[first_id.clone(), second_id])
        .expect("alias");
    let mut service = MonitorService::new(vec![first, second], config, verified_registry());

    let first_reading = service.get_input(first_id.as_str()).expect("first monitor");
    let aliased_reading = service.get_input("desk").expect("aliased monitor");

    assert_eq!(first_reading.monitor_id, first_id);
    assert_eq!(first_reading.input, Some(Input::DisplayPort));
    assert_eq!(aliased_reading.input, Some(Input::UsbC));
}

#[test]
fn stable_id_selection_cannot_be_shadowed_by_an_alias() {
    let (first, _) = fake_monitor("XG32UCWMG", "ONE", 0x0f);
    let first_id = first.id.clone();
    let (second, _) = fake_monitor("XG32UCWMG", "TWO", 0x1b);
    let mut config = Config::default();
    config.monitors.insert(
        second.id.clone(),
        MonitorConfig {
            alias: Some(first_id.to_string()),
            ..MonitorConfig::default()
        },
    );
    let mut service = MonitorService::new(vec![first, second], config, verified_registry());

    let reading = service
        .get_input(first_id.as_str())
        .expect("stable monitor ID");

    assert_eq!(reading.monitor_id, first_id);
    assert_eq!(reading.input, Some(Input::DisplayPort));
}

#[test]
fn alias_to_duplicate_stable_id_is_ambiguous() {
    let (first, _) = fake_monitor("XG32UCWMG", "DUPLICATE", 0x0f);
    let duplicate_id = first.id.clone();
    let (second, _) = fake_monitor("XG32UCWMG", "DUPLICATE", 0x1b);
    let mut config = Config::default();
    config
        .set_alias(
            duplicate_id.clone(),
            "desk",
            std::slice::from_ref(&duplicate_id),
        )
        .expect("alias");
    let mut service = MonitorService::new(vec![first, second], config, verified_registry());

    assert!(matches!(
        service.get_input("desk"),
        Err(AppError::AmbiguousMonitor(selector)) if selector == duplicate_id.as_str()
    ));
}

#[test]
fn unknown_selector_and_disconnected_alias_have_distinct_errors() {
    let (monitor, _) = fake_monitor("XG32UCWMG", "ONE", 0x0f);
    let mut config = Config::default();
    config
        .set_alias(monitor_id("MISSING"), "laptop", &[])
        .expect("alias");
    let mut service = MonitorService::new(vec![monitor], config, verified_registry());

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
fn unsupported_monitor_cannot_be_written() {
    let (monitor, state) = fake_monitor("UNSUPPORTED", "ONE", 0x0f);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), verified_registry());

    assert!(matches!(
        service.set_input(&selector, Input::DisplayPort),
        Err(AppError::UnsupportedMonitor { .. })
    ));
    assert!(state.lock().expect("state").writes.is_empty());
}

#[test]
fn default_asus_profile_round_trips_hardware_verified_inputs() {
    let identity = identity("XG32UCWMG", "ONE");
    let registry = ProfileRegistry::default();
    let profile = registry.profile_for(&identity).expect("ASUS profile");

    for (name, raw_value) in [
        ("usb-c", 0x1a),
        ("displayport", 0x0f),
        ("hdmi-1", 0x11),
        ("hdmi-2", 0x12),
    ] {
        let input = name.parse::<Input>().expect("input name");

        assert_eq!(profile.value_for(input), Some(raw_value));
        assert_eq!(profile.input_for(raw_value), Some(input));
        assert_eq!(profile.input_for(raw_value).map(Input::as_str), Some(name));
    }

    assert_eq!(profile.input_for(0x1b), None);
}

#[test]
fn profiles_iterate_verified_inputs_in_stable_ui_order_with_native_labels() {
    let identity = identity("XG32UCWMG", "ONE");
    let registry = ProfileRegistry::default();
    let profile = registry.profile_for(&identity).expect("ASUS profile");

    assert_eq!(
        profile.inputs().collect::<Vec<_>>(),
        vec![Input::UsbC, Input::DisplayPort, Input::Hdmi1, Input::Hdmi2,]
    );
    assert_eq!(
        profile
            .inputs()
            .map(Input::native_label)
            .collect::<Vec<_>>(),
        vec!["USB-C", "DisplayPort", "HDMI 1", "HDMI 2"]
    );
}

#[test]
fn default_asus_profile_rejects_a_different_product_code() {
    let mut identity = identity("XG32UCWMG", "ONE");
    identity.product_code = 0xAA07;

    assert!(ProfileRegistry::default().profile_for(&identity).is_none());
}

#[test]
fn setting_an_input_writes_only_the_selected_monitor() {
    let (first, first_state) = fake_monitor("XG32UCWMG", "ONE", 0x1b);
    let (second, second_state) = fake_monitor("XG32UCWMG", "TWO", 0x1b);
    let selector = second.id.to_string();
    let mut service =
        MonitorService::new(vec![first, second], Config::default(), verified_registry());

    service
        .set_input(&selector, Input::DisplayPort)
        .expect("set selected input");

    assert!(first_state.lock().expect("first state").writes.is_empty());
    assert_eq!(
        second_state.lock().expect("second state").writes,
        vec![(0x60, 0x0f)]
    );
}

#[test]
fn unknown_raw_input_is_retained_without_a_false_name() {
    let (monitor, _) = fake_monitor("XG32UCWMG", "ONE", 0x99);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), verified_registry());

    let reading = service.get_input(&selector).expect("input reading");

    assert_eq!(reading.raw_value, 0x99);
    assert_eq!(reading.input, None);
}

#[test]
fn read_and_write_errors_name_the_selected_monitor_and_operation() {
    let (read_monitor, read_state) = fake_monitor("XG32UCWMG", "READ", 0x0f);
    let read_id = read_monitor.id.clone();
    read_state.lock().expect("read state").input = Err(DdcError::new("read failed"));
    let mut read_service =
        MonitorService::new(vec![read_monitor], Config::default(), verified_registry());

    let read_error = read_service
        .get_input(read_id.as_str())
        .expect_err("read should fail");
    assert!(matches!(
        read_error,
        AppError::Ddc {
            monitor_id,
            operation: "read VCP 0x60",
            ..
        } if monitor_id == read_id
    ));

    let (write_monitor, write_state) = fake_monitor("XG32UCWMG", "WRITE", 0x0f);
    let write_id = write_monitor.id.clone();
    write_state.lock().expect("write state").write_error = Some(DdcError::new("write failed"));
    let mut write_service =
        MonitorService::new(vec![write_monitor], Config::default(), verified_registry());

    let write_error = write_service
        .set_input(write_id.as_str(), Input::UsbC)
        .expect_err("write should fail");
    assert!(matches!(
        write_error,
        AppError::Ddc {
            monitor_id,
            operation: "write VCP 0x60",
            ..
        } if monitor_id == write_id
    ));
}

#[test]
fn probe_returns_capabilities_and_the_raw_input_source() {
    let (monitor, _) = fake_monitor("XG32UCWMG", "ONE", 0x12);
    let selector = monitor.id.to_string();
    let mut service = MonitorService::new(vec![monitor], Config::default(), verified_registry());

    let result = service.probe(&selector).expect("probe");

    assert!(result.capabilities.contains("60(0f 11 12 1b)"));
    assert_eq!(result.input_source.current, 0x12);
}

#[test]
fn list_includes_supported_and_unavailable_displays_with_aliases() {
    let (asus, _) = fake_monitor("XG32UCWMG", "ONE", 0x0f);
    let asus_id = asus.id.clone();
    let tv_identity = MonitorIdentity {
        manufacturer_id: "TOL".to_owned(),
        product_code: 0x9653,
        model_name: Some("Beyond TV".to_owned()),
        serial_number: None,
        numeric_serial: Some(65536),
        os_instance_id: None,
    };
    let tv_id = MonitorId::from_identity(&tv_identity);
    let tv = DetectedMonitor {
        id: tv_id.clone(),
        identity: tv_identity,
        connection: Connection {
            source_name: r"\\.\DISPLAY2".to_owned(),
            target_name: Some("HDMI".to_owned()),
        },
        ddc: DdcAccess::Unavailable {
            description: "Beyond TV".to_owned(),
            error: DdcError::new("DDC unavailable"),
        },
    };
    let mut config = Config::default();
    config
        .set_alias(asus_id.clone(), "desk", &[asus_id, tv_id.clone()])
        .expect("alias");
    let service = MonitorService::new(vec![asus, tv], config, ProfileRegistry::default());

    let summaries = service.list();

    assert_eq!(summaries.len(), 2);
    assert_eq!(summaries[0].alias.as_deref(), Some("desk"));
    assert_eq!(
        summaries[0].verified_inputs,
        vec![Input::UsbC, Input::DisplayPort, Input::Hdmi1, Input::Hdmi2,]
    );
    assert!(summaries[0].supported);
    assert!(summaries[0].ddc_error.is_none());
    assert_eq!(summaries[1].id, tv_id);
    assert_eq!(summaries[1].alias, None);
    assert!(summaries[1].verified_inputs.is_empty());
    assert!(!summaries[1].supported);
    assert_eq!(summaries[1].ddc_error.as_deref(), Some("DDC unavailable"));
}

fn monitor_id(serial: &str) -> MonitorId {
    MonitorId::from_identity(&identity("XG32UCWMG", serial))
}
