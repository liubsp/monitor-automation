use monitor_automation::{
    app::MonitorSummary,
    identity::{MonitorId, MonitorIdentity},
    profile::Input,
    tray::{
        state::PopupState,
        worker::{WorkerCommand, WorkerEvent},
    },
};

#[test]
fn opening_advances_generation_clears_markers_and_stops_loading_at_structure() {
    let mut state = PopupState::default();

    let first_refresh = state.open();

    assert_eq!(state.generation(), 1);
    assert!(state.is_loading());
    assert!(matches!(
        first_refresh,
        WorkerCommand::Refresh { generation: 1, .. }
    ));

    state.apply(WorkerEvent::Structure {
        generation: 1,
        monitors: vec![summary("ONE", true, None)],
    });
    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::DisplayPort)),
    });

    assert!(!state.is_loading());
    assert_eq!(state.monitors()[0].current_input, Some(Input::DisplayPort));

    let second_refresh = state.open();

    assert_eq!(state.generation(), 2);
    assert!(!state.is_loading());
    assert_eq!(state.monitors()[0].current_input, None);
    assert!(state.monitors()[0].write_actions_enabled());
    assert!(matches!(
        second_refresh,
        WorkerCommand::Refresh {
            generation: 2,
            ref operations,
        } if operations.get(&monitor_id("ONE")) == Some(&2)
    ));
}

#[test]
fn only_fresh_generation_and_operation_results_change_a_monitor() {
    let mut state = state_with_two_monitors();

    state.apply(WorkerEvent::InputRead {
        generation: 0,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::UsbC)),
    });
    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::DisplayPort)),
    });
    assert_eq!(state.monitors()[0].current_input, Some(Input::DisplayPort));
    assert_eq!(state.monitors()[1].current_input, None);

    let command = state.request_set(monitor_id("ONE"), Input::UsbC);
    assert!(matches!(
        command,
        WorkerCommand::SetInput {
            generation: 1,
            operation: 2,
            input: Input::UsbC,
            ..
        }
    ));
    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::UsbC)),
    });
    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: 2,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::Hdmi1)),
    });
    assert_eq!(state.monitors()[0].current_input, Some(Input::Hdmi1));
}

#[test]
fn hotkey_uses_the_same_counter_and_supersedes_older_results() {
    let mut state = state_with_two_monitors();
    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::DisplayPort)),
    });

    let click = state.request_set(monitor_id("ONE"), Input::Hdmi1);
    let hotkey = state.request_set(monitor_id("ONE"), Input::UsbC);

    assert!(matches!(
        click,
        WorkerCommand::SetInput { operation: 2, .. }
    ));
    assert!(matches!(
        hotkey,
        WorkerCommand::SetInput { operation: 3, .. }
    ));
    assert_eq!(state.monitors()[0].current_input, None);

    for stale in [
        WorkerEvent::InputRead {
            generation: 1,
            operation: 1,
            monitor_id: monitor_id("ONE"),
            result: Ok(Some(Input::DisplayPort)),
        },
        WorkerEvent::SetReadBack {
            generation: 1,
            operation: 2,
            monitor_id: monitor_id("ONE"),
            result: Ok(Some(Input::Hdmi1)),
        },
    ] {
        state.apply(stale);
    }
    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: 3,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::UsbC)),
    });
    assert_eq!(state.monitors()[0].current_input, Some(Input::UsbC));
}

#[test]
fn hotkey_before_structure_supersedes_the_opening_refresh_result() {
    let mut state = PopupState::default();
    state.open();
    let set_operation = match state.request_set(monitor_id("ONE"), Input::UsbC) {
        WorkerCommand::SetInput { operation, .. } => operation,
        command => panic!("unexpected command: {command:?}"),
    };
    state.apply(WorkerEvent::Structure {
        generation: 1,
        monitors: vec![summary("ONE", true, None)],
    });

    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::DisplayPort)),
    });

    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: set_operation,
        monitor_id: monitor_id("ONE"),
        result: Ok(Some(Input::UsbC)),
    });
    assert_eq!(state.monitors()[0].current_input, Some(Input::UsbC));
}

#[test]
fn read_or_write_failure_unmarks_only_the_matching_monitor() {
    let mut state = state_with_two_monitors();
    for serial in ["ONE", "TWO"] {
        state.apply(WorkerEvent::InputRead {
            generation: 1,
            operation: 1,
            monitor_id: monitor_id(serial),
            result: Ok(Some(Input::DisplayPort)),
        });
    }

    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Err("read failed".to_owned()),
    });

    assert_eq!(state.monitors()[0].current_input, None);
    assert_eq!(state.monitors()[0].error.as_deref(), Some("read failed"));
    assert_eq!(state.monitors()[1].current_input, Some(Input::DisplayPort));
    assert_eq!(state.monitors()[1].error, None);

    state.request_set(monitor_id("TWO"), Input::Hdmi1);
    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: 2,
        monitor_id: monitor_id("TWO"),
        result: Err("write failed".to_owned()),
    });

    assert_eq!(state.monitors()[1].current_input, None);
    assert_eq!(state.monitors()[1].error.as_deref(), Some("write failed"));
}

#[test]
fn unsupported_and_ddc_unavailable_monitors_have_no_write_actions() {
    let mut state = PopupState::default();
    state.open();
    state.apply(WorkerEvent::Structure {
        generation: 1,
        monitors: vec![
            summary("UNSUPPORTED", false, None),
            summary("NO-DDC", true, Some("DDC unavailable")),
        ],
    });

    assert_eq!(state.monitors().len(), 2);
    assert!(!state.monitors()[0].write_actions_enabled());
    assert!(!state.monitors()[1].write_actions_enabled());
}

#[test]
fn enumeration_failure_ends_loading_with_a_plain_error() {
    let mut state = PopupState::default();
    state.open();

    state.apply(WorkerEvent::EnumerationError {
        generation: 1,
        error: "synthetic enumeration failure".to_owned(),
    });

    assert!(!state.is_loading());
    assert_eq!(state.error(), Some("synthetic enumeration failure"));
}

fn state_with_two_monitors() -> PopupState {
    let mut state = PopupState::default();
    state.open();
    state.apply(WorkerEvent::Structure {
        generation: 1,
        monitors: vec![summary("ONE", true, None), summary("TWO", true, None)],
    });
    state
}

fn summary(serial: &str, supported: bool, ddc_error: Option<&str>) -> MonitorSummary {
    let identity = identity(serial);
    MonitorSummary {
        id: MonitorId::from_identity(&identity),
        identity,
        description: "Synthetic panel".to_owned(),
        source_name: "SYNTHETIC".to_owned(),
        target_name: Some("Synthetic target".to_owned()),
        alias: None,
        verified_inputs: supported
            .then_some(vec![Input::UsbC, Input::DisplayPort, Input::Hdmi1])
            .unwrap_or_default(),
        supported,
        ddc_error: ddc_error.map(ToOwned::to_owned),
    }
}

fn monitor_id(serial: &str) -> MonitorId {
    MonitorId::from_identity(&identity(serial))
}

fn identity(serial: &str) -> MonitorIdentity {
    MonitorIdentity {
        manufacturer_id: "TST".to_owned(),
        product_code: 0x1234,
        model_name: Some("PANEL".to_owned()),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    }
}
