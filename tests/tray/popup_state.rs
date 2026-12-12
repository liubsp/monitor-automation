use crate::support::{DISPLAYPORT, HDMI_1, connected, monitor_id, summary, usb_c};
use monitor_automation::{
    app::Problem,
    tray::{
        popup_state::PopupState,
        worker::{WorkerCommand, WorkerEvent},
    },
};

#[test]
fn opening_advances_generation_clears_markers_and_stops_loading_at_structure() {
    let mut state = PopupState::default();

    let first_refresh = state.open();

    assert!(state.is_loading());
    assert!(matches!(
        first_refresh,
        WorkerCommand::Refresh { generation: 1, .. }
    ));

    state.apply(WorkerEvent::Structure {
        generation: 1,
        monitors: vec![summary("ONE")],
    });
    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(DISPLAYPORT),
    });

    assert!(!state.is_loading());
    assert_eq!(state.monitors()[0].current_input, Some(DISPLAYPORT));

    let second_refresh = state.open();

    assert!(!state.is_loading());
    assert_eq!(state.monitors()[0].current_input, None);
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
    let mut state = connected(vec![summary("ONE"), summary("TWO")]);

    state.apply(WorkerEvent::InputRead {
        generation: 0,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(usb_c()),
    });
    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(DISPLAYPORT),
    });
    assert_eq!(state.monitors()[0].current_input, Some(DISPLAYPORT));
    assert_eq!(state.monitors()[1].current_input, None);

    let command = state.request_set(monitor_id("ONE"), usb_c().name());
    assert!(matches!(
        command,
        WorkerCommand::SetInput {
            generation: 1,
            operation: 2,
            ref input,
            ..
        } if *input == usb_c().name()
    ));
    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(usb_c()),
    });
    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: 2,
        monitor_id: monitor_id("ONE"),
        result: Ok(HDMI_1),
    });
    assert_eq!(state.monitors()[0].current_input, Some(HDMI_1));
}

#[test]
fn hotkey_uses_the_same_counter_and_supersedes_older_results() {
    let mut state = connected(vec![summary("ONE"), summary("TWO")]);
    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(DISPLAYPORT),
    });

    let click = state.request_set(monitor_id("ONE"), HDMI_1.name());
    let hotkey = state.request_set(monitor_id("ONE"), usb_c().name());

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
            result: Ok(DISPLAYPORT),
        },
        WorkerEvent::SetReadBack {
            generation: 1,
            operation: 2,
            monitor_id: monitor_id("ONE"),
            result: Ok(HDMI_1),
        },
    ] {
        state.apply(stale);
    }
    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: 3,
        monitor_id: monitor_id("ONE"),
        result: Ok(usb_c()),
    });
    assert_eq!(state.monitors()[0].current_input, Some(usb_c()));
}

#[test]
fn hotkey_before_structure_supersedes_the_opening_refresh_result() {
    let mut state = PopupState::default();
    state.open();
    let set_operation = match state.request_set(monitor_id("ONE"), usb_c().name()) {
        WorkerCommand::SetInput { operation, .. } => operation,
        command => panic!("unexpected command: {command:?}"),
    };
    state.apply(WorkerEvent::Structure {
        generation: 1,
        monitors: vec![summary("ONE")],
    });

    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Ok(DISPLAYPORT),
    });

    assert_eq!(state.monitors()[0].current_input, None);

    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: set_operation,
        monitor_id: monitor_id("ONE"),
        result: Ok(usb_c()),
    });
    assert_eq!(state.monitors()[0].current_input, Some(usb_c()));
}

#[test]
fn read_or_write_failure_unmarks_only_the_matching_monitor() {
    let mut state = connected(vec![summary("ONE"), summary("TWO")]);
    for serial in ["ONE", "TWO"] {
        state.apply(WorkerEvent::InputRead {
            generation: 1,
            operation: 1,
            monitor_id: monitor_id(serial),
            result: Ok(DISPLAYPORT),
        });
    }

    state.apply(WorkerEvent::InputRead {
        generation: 1,
        operation: 1,
        monitor_id: monitor_id("ONE"),
        result: Err(problem("read failed")),
    });

    assert_eq!(state.monitors()[0].current_input, None);
    assert_eq!(state.monitors()[0].error, Some(problem("read failed")));
    assert_eq!(state.monitors()[1].current_input, Some(DISPLAYPORT));
    assert_eq!(state.monitors()[1].error, None);

    state.request_set(monitor_id("TWO"), HDMI_1.name());
    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation: 2,
        monitor_id: monitor_id("TWO"),
        result: Err(problem("write failed")),
    });

    assert_eq!(state.monitors()[1].current_input, None);
    assert_eq!(state.monitors()[1].error, Some(problem("write failed")));
}

fn problem(message: &str) -> Problem {
    Problem {
        message: message.to_owned(),
        detail: None,
    }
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
