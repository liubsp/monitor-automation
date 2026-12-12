use crate::support::{HDMI_1, connected, generation, monitor_id, registration, summary, usb_c};
use monitor_automation::tray::{
    popup_state::PopupState,
    popup_view::{InputRow, MessageKind, MonitorSection, PopupContent, SectionBody, popup_content},
    settings_controller::RegistrationState,
    worker::WorkerEvent,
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

    let (kind, text) = message(&state);
    assert_eq!(kind, MessageKind::Error);
    assert!(text.contains("synthetic enumeration failure"), "{text}");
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
    unreadable.input_error = Some("synthetic capabilities failure".to_owned());
    let state = connected(vec![no_switching, no_ddc, unreadable, summary("FOUR")]);

    let sections = sections(&state);
    let notices = sections[..3]
        .iter()
        .map(|section| match &section.body {
            SectionBody::Notice(text) => text.clone(),
            SectionBody::Inputs(rows) => panic!("expected a notice, got {rows:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(notices[0], "This monitor doesn't report input switching.");
    assert!(notices[1].contains("DDC/CI"), "{}", notices[1]);
    assert!(
        notices[2].contains("synthetic capabilities failure"),
        "{}",
        notices[2]
    );
    assert!(sections[..3].iter().all(|section| section.error.is_none()));
    assert_eq!(
        rows(&sections[3].body).len(),
        3,
        "other monitors keep their inputs"
    );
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

fn message(state: &PopupState) -> (MessageKind, String) {
    match popup_content(state, &[]) {
        PopupContent::Message { kind, text } => (kind, text),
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
        SectionBody::Notice(text) => panic!("expected inputs, got notice {text:?}"),
    }
}
