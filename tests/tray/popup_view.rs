use crate::support::{
    HDMI_1, connected, generation, monitor_id, not_in_use, registration, summary, usb_c,
};
use monitor_automation::{
    app::{NOT_IN_USE, Problem},
    monitor::DdcError,
    tray::{
        popup_state::PopupState,
        popup_view::{
            InputRow, MessageKind, MonitorSection, Note, PopupContent, SectionBody, popup_content,
        },
        settings_controller::RegistrationState,
        worker::WorkerEvent,
    },
};

#[test]
fn loading_shows_until_a_structure_arrives_and_an_empty_one_says_no_monitors() {
    let mut state = PopupState::default();
    let generation = generation(&state.open());

    assert_eq!(message(&state).0, MessageKind::Loading);

    state.apply(WorkerEvent::Structure {
        generation,
        monitors: Vec::new(),
    });

    assert_eq!(message(&state).0, MessageKind::Empty);
}

#[test]
fn an_enumeration_error_is_shown_in_place_of_the_monitors() {
    let mut state = PopupState::default();
    let generation = generation(&state.open());
    state.apply(WorkerEvent::EnumerationError {
        generation,
        error: "synthetic enumeration failure".to_owned(),
    });

    let (kind, note) = message(&state);
    assert_eq!(kind, MessageKind::Error);
    assert_eq!(
        note,
        Note {
            text: "Couldn't read the connected displays.".to_owned(),
            detail: Some("synthetic enumeration failure".to_owned()),
        }
    );
}

#[test]
fn the_header_is_the_alias_or_else_the_stable_id_above_the_model() {
    let mut aliased = summary("ONE");
    aliased.alias = Some("Desk".to_owned());
    let state = connected(vec![aliased, summary("TWO")]);

    let sections = sections(&state);
    assert_eq!(sections[0].title, "Desk");
    assert_eq!(sections[1].title, monitor_id("TWO").to_string());
    assert_eq!(sections[1].monitor_id, monitor_id("TWO"));
    assert_eq!(sections[1].subtitle, "Panel TWO");
}

#[test]
fn monitors_without_ddc_or_input_switching_each_show_one_message_and_no_inputs() {
    let mut no_switching = summary("ONE");
    no_switching.inputs.clear();
    let mut no_ddc = summary("TWO");
    no_ddc.inputs.clear();
    no_ddc.ddc_error = Some("synthetic DDC failure".to_owned());
    let mut unreadable = summary("THREE");
    unreadable.inputs.clear();
    unreadable.input_error = Some(DdcError::new("synthetic capabilities failure"));
    let mut silent = summary("FIVE");
    silent.inputs.clear();
    silent.input_error = Some(DdcError::with_code(
        "GetCapabilitiesStringLength failed: synthetic I2C failure",
        0xC026_2582,
    ));
    let state = connected(vec![
        no_switching,
        no_ddc,
        unreadable,
        silent,
        summary("FOUR"),
    ]);

    let sections = sections(&state);
    let notices = sections[..4]
        .iter()
        .map(|section| match &section.body {
            SectionBody::Notice(note) => note.clone(),
            other => panic!("expected a notice, got {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        notices[0].text,
        "This monitor doesn't report input switching."
    );
    assert_eq!(
        notices[1], notices[3],
        "a display without DDC/CI reads the same as one that doesn't answer"
    );
    assert_eq!(
        notices[2],
        Note {
            text: "This monitor's inputs couldn't be read.".to_owned(),
            detail: Some("synthetic capabilities failure".to_owned()),
        },
        "another failure leads with a plain sentence and keeps the error as a detail"
    );
    assert_eq!(
        notices[3],
        Note {
            text: "This display doesn't respond to DDC/CI, so its input can't be switched. Some \
                   displays have a DDC/CI setting in their menu."
                .to_owned(),
            detail: None,
        }
    );
    assert!(sections[..4].iter().all(|section| section.error.is_none()));
    assert_eq!(
        rows(&sections[4].body).len(),
        3,
        "other monitors keep their inputs"
    );
}

#[test]
fn a_shortcut_pressed_for_a_display_windows_isnt_using_adds_no_second_explanation() {
    let mut state = connected(vec![not_in_use("TV")]);
    let command = state.request_set(monitor_id("TV"), HDMI_1.name());
    let monitor_automation::tray::worker::WorkerCommand::SetInput { operation, .. } = command
    else {
        panic!("expected a set, got {command:?}");
    };
    state.apply(WorkerEvent::SetReadBack {
        generation: 1,
        operation,
        monitor_id: monitor_id("TV"),
        result: Err(Problem {
            message: NOT_IN_USE.to_owned(),
            detail: None,
        }),
    });

    let sections = sections(&state);
    assert_eq!(sections[0].body, SectionBody::NotInUse);
    assert_eq!(sections[0].error, None, "the card already says why");
}

#[test]
fn only_active_shortcuts_appear_as_input_hints() {
    let state = connected(vec![summary("ONE")]);
    let shortcuts = [
        registration(usb_c(), "Ctrl+Alt+1", RegistrationState::Active),
        registration(
            HDMI_1,
            "Ctrl+Alt+3",
            RegistrationState::Failed("synthetic conflict".to_owned()),
        ),
    ];

    let PopupContent::Monitors(sections) = popup_content(&state, &shortcuts) else {
        panic!("expected monitors");
    };
    let hints = rows(&sections[0].body)
        .iter()
        .map(|row| row.shortcut.clone())
        .collect::<Vec<_>>();
    assert_eq!(hints, [Some("Ctrl+Alt+1".to_owned()), None, None]);
}

fn message(state: &PopupState) -> (MessageKind, Note) {
    match popup_content(state, &[]) {
        PopupContent::Message { kind, note } => (kind, note),
        other => panic!("expected a message, got {other:?}"),
    }
}

fn sections(state: &PopupState) -> Vec<MonitorSection> {
    match popup_content(state, &[]) {
        PopupContent::Monitors(sections) => sections,
        other => panic!("expected monitors, got {other:?}"),
    }
}

fn rows(body: &SectionBody) -> &[InputRow] {
    match body {
        SectionBody::Inputs(rows) => rows,
        other => panic!("expected inputs, got {other:?}"),
    }
}
