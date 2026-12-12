use monitor_automation::{
    app::MonitorSummary,
    identity::{MonitorId, MonitorIdentity},
    input::Input,
    tray::{
        popup_view::{InputRow, MessageKind, PopupContent, SectionBody, popup_content},
        settings::{RegistrationState, ShortcutBinding, ShortcutRegistration},
        state::PopupState,
        worker::WorkerEvent,
    },
};

#[test]
fn loading_shows_until_a_structure_arrives_and_an_empty_one_says_no_monitors() {
    let mut state = PopupState::default();
    state.open();

    assert_eq!(message(&state).0, MessageKind::Loading);

    state.apply(WorkerEvent::Structure {
        generation: state.generation(),
        monitors: Vec::new(),
    });

    assert_eq!(message(&state).0, MessageKind::Empty);
}

#[test]
fn an_enumeration_error_is_shown_in_place_of_the_monitors() {
    let mut state = PopupState::default();
    state.open();
    state.apply(WorkerEvent::EnumerationError {
        generation: state.generation(),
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
    assert_eq!(sections[1].subtitle, "PANEL");
}

#[test]
fn only_a_matching_fresh_read_marks_one_input_current() {
    let mut state = connected(vec![summary("ONE"), summary("TWO")]);
    assert_eq!(current_inputs(&state), [None, None]);

    state.apply(read("ONE", state.generation(), Ok(DISPLAYPORT)));
    assert_eq!(current_inputs(&state), [Some(DISPLAYPORT), None]);

    state.apply(read("TWO", state.generation() - 1, Ok(VENDOR)));
    state.apply(read("TWO", state.generation(), Ok(Input::standard(0x12))));
    assert_eq!(
        current_inputs(&state),
        [Some(DISPLAYPORT), None],
        "stale results and inputs that are not verified mark nothing"
    );
}

#[test]
fn unknown_and_failed_reads_keep_every_verified_input_and_show_the_failure() {
    let mut state = connected(vec![summary("ONE"), summary("TWO")]);
    state.apply(read("ONE", state.generation(), Ok(Input::standard(0x99))));
    state.apply(read(
        "TWO",
        state.generation(),
        Err("synthetic read failure".to_owned()),
    ));

    for section in sections(&state) {
        assert_eq!(
            rows(&section.body)
                .iter()
                .map(|row| row.input.clone())
                .collect::<Vec<_>>(),
            [VENDOR, DISPLAYPORT, HDMI]
        );
    }
    assert_eq!(sections(&state)[0].error, None);
    let error = sections(&state)[1].error.clone().expect("read error shown");
    assert!(error.contains("synthetic read failure"), "{error}");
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
        registration(VENDOR, "Ctrl+Alt+1", RegistrationState::Active),
        registration(
            HDMI,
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

const VENDOR: Input = Input::named(0x1a, "usb-c", "USB-C");
const DISPLAYPORT: Input = Input::standard(0x0f);
const HDMI: Input = Input::standard(0x11);

fn message(state: &PopupState) -> (MessageKind, String) {
    match popup_content(state, &[]) {
        PopupContent::Message { kind, text } => (kind, text),
        other => panic!("expected a message, got {other:?}"),
    }
}

fn sections(state: &PopupState) -> Vec<monitor_automation::tray::popup_view::MonitorSection> {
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

fn current_inputs(state: &PopupState) -> Vec<Option<Input>> {
    sections(state)
        .iter()
        .map(|section| {
            let current = rows(&section.body)
                .iter()
                .filter(|row| row.current)
                .map(|row| row.input.clone())
                .collect::<Vec<_>>();
            assert!(current.len() <= 1, "{current:?}");
            current.first().cloned()
        })
        .collect()
}

fn connected(monitors: Vec<MonitorSummary>) -> PopupState {
    let mut state = PopupState::default();
    state.open();
    state.apply(WorkerEvent::Structure {
        generation: state.generation(),
        monitors,
    });
    state
}

fn read(serial: &str, generation: u64, result: Result<Input, String>) -> WorkerEvent {
    WorkerEvent::InputRead {
        generation,
        operation: 1,
        monitor_id: monitor_id(serial),
        result,
    }
}

fn registration(input: Input, shortcut: &str, state: RegistrationState) -> ShortcutRegistration {
    ShortcutRegistration {
        binding: ShortcutBinding {
            monitor_id: monitor_id("ONE"),
            input: input.name(),
            shortcut: shortcut.parse().expect("synthetic shortcut"),
        },
        state,
    }
}

fn summary(serial: &str) -> MonitorSummary {
    let identity = identity(serial);
    MonitorSummary {
        id: MonitorId::from_identity(&identity),
        identity,
        description: "Synthetic panel".to_owned(),
        source_name: "SYNTHETIC".to_owned(),
        target_name: None,
        alias: None,
        inputs: vec![VENDOR, DISPLAYPORT, HDMI],
        input_error: None,
        ddc_error: None,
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
