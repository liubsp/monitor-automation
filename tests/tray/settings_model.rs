use crate::support::{
    DISPLAYPORT, HDMI_1, configured, monitor_config, monitor_id, shortcut, summary, usb_c,
};
use monitor_automation::{
    app::MonitorSummary,
    config::{Config, ValidationError},
    input::Input,
    tray::settings_model::{CaptureInput, CaptureOutcome, SettingsModel},
};
use std::collections::BTreeMap;

const KEY_BACKSPACE: u32 = 0x08;
const KEY_CONTROL: u32 = 0x11;
const KEY_DELETE: u32 = 0x2e;
const KEY_ESCAPE: u32 = 0x1b;
const KEY_F12: u32 = 0x7b;
const KEY_F13: u32 = 0x7c;
const KEY_F24: u32 = 0x87;

#[test]
fn connected_monitors_map_to_alias_and_verified_shortcut_fields() {
    let first = offering("ONE", &[usb_c(), DISPLAYPORT]);
    let second = offering("TWO", &[HDMI_1]);

    let mut model = SettingsModel::default();
    model.update_connected(&[first.clone(), second.clone()], Some(&Config::default()));

    let sections = model.sections();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].monitor_id, first.id);
    assert_eq!(sections[0].model, "Panel ONE");
    assert_eq!(sections[0].alias, "");
    assert_eq!(
        sections[0]
            .shortcuts
            .iter()
            .map(|row| row.input.clone())
            .collect::<Vec<_>>(),
        vec![usb_c().name(), DISPLAYPORT.name()]
    );
    assert!(
        sections[0]
            .shortcuts
            .iter()
            .all(|row| row.shortcut.is_none())
    );
    assert_eq!(sections[1].monitor_id, second.id);
    assert_eq!(
        sections[1]
            .shortcuts
            .iter()
            .map(|row| row.input.clone())
            .collect::<Vec<_>>(),
        vec![HDMI_1.name()]
    );
}

#[test]
fn structure_updates_preserve_in_progress_alias_edits() {
    let first = offering("ONE", &[usb_c()]);
    let second = offering("TWO", &[HDMI_1]);
    let mut model = model_of(&first, &Config::default());
    model.set_alias(&first.id, "in_progress");

    model.update_connected(&[first.clone(), second], Some(&Config::default()));

    let first_section = model
        .sections()
        .into_iter()
        .find(|section| section.monitor_id == first.id)
        .expect("first monitor remains connected");
    assert_eq!(first_section.alias, "in_progress");
}

#[test]
fn shortcut_capture_ignores_modifiers_cancels_and_clears_without_hiding_settings() {
    let monitor = offering("ONE", &[usb_c()]);
    let mut model = model_of(&monitor, &Config::default());

    model.begin_capture(&monitor.id, &usb_c().name());
    assert_eq!(
        model.capture(CaptureInput::key(KEY_CONTROL)),
        CaptureOutcome::Waiting
    );
    assert!(capturing(&model));

    assert_eq!(
        model.capture(CaptureInput::key(KEY_ESCAPE)),
        CaptureOutcome::Ended
    );
    assert!(!capturing(&model));

    for clear_key in [KEY_BACKSPACE, KEY_DELETE] {
        model.set_shortcut(&monitor.id, &usb_c().name(), Some(shortcut("Ctrl+Alt+1")));
        model.begin_capture(&monitor.id, &usb_c().name());

        assert_eq!(
            model.capture(CaptureInput::key(clear_key)),
            CaptureOutcome::Ended
        );
        assert_eq!(
            model.sections()[0].shortcuts[0].shortcut,
            None,
            "virtual key {clear_key:#x}"
        );
        assert!(!capturing(&model));
    }
}

#[test]
fn shortcut_capture_uses_the_existing_domain_and_rejects_f12() {
    let monitor = offering("ONE", &[usb_c()]);
    let mut model = model_of(&monitor, &Config::default());

    model.begin_capture(&monitor.id, &usb_c().name());
    assert_eq!(
        model.capture(CaptureInput {
            virtual_key: u32::from(b'1'),
            control: true,
            alt: true,
            shift: false,
            windows: false,
        }),
        CaptureOutcome::Ended
    );
    assert_eq!(
        model.sections()[0].shortcuts[0].shortcut,
        Some(shortcut("Ctrl+Alt+1"))
    );

    model.begin_capture(&monitor.id, &usb_c().name());
    let rejected = model.capture(CaptureInput {
        virtual_key: KEY_F12,
        control: true,
        alt: false,
        shift: false,
        windows: false,
    });
    assert_eq!(rejected, CaptureOutcome::Waiting);
    assert!(capturing(&model));
    assert!(
        model.sections()[0].shortcuts[0]
            .status
            .as_deref()
            .is_some_and(|status| status.contains("F12"))
    );
    assert_eq!(
        model.sections()[0].shortcuts[0].shortcut,
        Some(shortcut("Ctrl+Alt+1"))
    );
}

#[test]
fn shortcut_capture_accepts_win_and_f13_to_f24_and_writes_modifiers_in_canonical_order() {
    let monitor = offering("ONE", &[usb_c()]);
    let mut model = model_of(&monitor, &Config::default());

    for (input, expected) in [
        (
            CaptureInput {
                windows: true,
                ..CaptureInput::key(KEY_F13)
            },
            "Win+F13",
        ),
        (
            CaptureInput {
                control: true,
                ..CaptureInput::key(KEY_F24)
            },
            "Ctrl+F24",
        ),
        (
            CaptureInput {
                virtual_key: u32::from(b'A'),
                control: true,
                alt: true,
                shift: true,
                windows: true,
            },
            "Ctrl+Alt+Shift+Win+A",
        ),
    ] {
        model.begin_capture(&monitor.id, &usb_c().name());
        let outcome = model.capture(input);

        assert_eq!(outcome, CaptureOutcome::Ended, "{expected}");
        let captured = model.sections()[0].shortcuts[0].shortcut;
        assert_eq!(
            captured.map(|shortcut| shortcut.to_string()).as_deref(),
            Some(expected)
        );
        assert!(!capturing(&model));
    }
}

#[test]
fn a_duplicates_message_goes_from_a_monitor_that_is_away_when_the_other_changes() {
    let [first, second] = ["ONE", "TWO"].map(|serial| offering(serial, &[usb_c()]));
    let both = [first.clone(), second.clone()];
    let taken = shortcut("Ctrl+Alt+1");
    let mut model = SettingsModel::default();
    model.update_connected(&both, None);
    for monitor in &both {
        model.set_shortcut(&monitor.id, &usb_c().name(), Some(taken));
    }
    assert!(model.record_invalid(&ValidationError::DuplicateShortcut(taken)));

    model.update_connected(&both[..1], None);
    model.set_shortcut(&first.id, &usb_c().name(), None);
    model.update_connected(&both, None);

    assert!(
        model
            .sections()
            .iter()
            .all(|monitor| monitor.shortcuts[0].status.is_none())
    );
}

#[test]
fn a_rows_message_goes_with_the_shortcut_it_is_about() {
    let monitor = offering("ONE", &[usb_c(), HDMI_1, DISPLAYPORT]);
    let taken = shortcut("Ctrl+Alt+1");
    let refused = || {
        let mut model = model_of(&monitor, &Config::default());
        for input in [usb_c(), HDMI_1] {
            model.set_shortcut(&monitor.id, &input.name(), Some(taken));
        }
        assert!(model.record_invalid(&ValidationError::DuplicateShortcut(taken)));
        assert_eq!(rows_with_messages(&model), [true, true, false]);
        model
    };

    let mut model = refused();
    model.set_shortcut(&monitor.id, &DISPLAYPORT.name(), Some(shortcut("Win+F13")));
    assert_eq!(
        rows_with_messages(&model),
        [true, true, false],
        "the two still share a shortcut"
    );
    model.set_shortcut(&monitor.id, &usb_c().name(), None);
    assert_eq!(rows_with_messages(&model), [false; 3]);

    let mut model = refused();
    model.begin_capture(&monitor.id, &HDMI_1.name());
    model.capture(CaptureInput::key(u32::from(b'A')));
    assert_eq!(rows_with_messages(&model), [true, true, false]);
    model.cancel_capture();
    assert_eq!(
        rows_with_messages(&model),
        [true, false, false],
        "what a cancelled recording said goes with it"
    );
}

#[test]
fn the_row_being_captured_says_so_until_capture_ends() {
    let monitor = offering("ONE", &[usb_c(), HDMI_1]);
    let mut model = model_of(&monitor, &Config::default());

    model.begin_capture(&monitor.id, &HDMI_1.name());
    let rows = |model: &SettingsModel| {
        model.sections()[0]
            .shortcuts
            .iter()
            .map(|row| row.capturing)
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&model), [false, true]);

    model.cancel_capture();
    assert_eq!(rows(&model), [false, false]);
}

#[test]
fn a_shortcut_for_an_input_no_longer_offered_shows_by_its_stored_name_and_can_be_cleared() {
    let monitor = offering("ONE", &[DISPLAYPORT]);
    let config = configured(
        "ONE",
        None,
        &[(DISPLAYPORT, "Ctrl+Alt+2"), (usb_c(), "Ctrl+Alt+1")],
    );
    let mut model = model_of(&monitor, &config);

    let rows = model.sections()[0].shortcuts.clone();
    assert_eq!(
        rows.iter()
            .map(|row| (row.label.as_str(), row.offered))
            .collect::<Vec<_>>(),
        [("DisplayPort 1", true), ("usb-c", false)]
    );
    assert_eq!(rows[1].input, usb_c().name());
    assert_eq!(rows[1].shortcut, Some(shortcut("Ctrl+Alt+1")));

    model.set_shortcut(&monitor.id, &usb_c().name(), None);

    let candidate = model.candidate(Some(&config));
    assert_eq!(
        candidate.monitors[&monitor.id].shortcuts,
        BTreeMap::from([(DISPLAYPORT.name(), shortcut("Ctrl+Alt+2"))])
    );
    let withdrawn = |model: &SettingsModel| {
        model.sections()[0]
            .shortcuts
            .iter()
            .filter(|row| !row.offered)
            .map(|row| row.shortcut)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        withdrawn(&model),
        [None],
        "a cleared row stays until the clearing is saved"
    );

    model.update_connected(std::slice::from_ref(&monitor), Some(&candidate));
    assert_eq!(
        withdrawn(&model),
        [],
        "once saved, nothing holds the shortcut and the row goes"
    );
}

#[test]
fn a_candidate_keeps_the_settings_of_monitors_not_connected() {
    let connected = offering("ONE", &[usb_c(), HDMI_1]);
    let disconnected_id = monitor_id("TWO");
    let mut original = configured("ONE", Some("old"), &[(usb_c(), "Ctrl+Alt+1")]);
    original.monitors.insert(
        disconnected_id.clone(),
        monitor_config(Some("away"), &[(DISPLAYPORT, "Ctrl+Alt+9")]),
    );
    let mut model = model_of(&connected, &original);
    model.set_alias(&connected.id, "");
    model.set_shortcut(&connected.id, &usb_c().name(), None);
    model.set_shortcut(
        &connected.id,
        &HDMI_1.name(),
        Some(shortcut("Ctrl+Shift+2")),
    );

    let candidate = model.candidate(Some(&original));

    assert_eq!(
        candidate.monitors.get(&disconnected_id),
        original.monitors.get(&disconnected_id),
        "settings for a disconnected monitor must survive"
    );
    assert_eq!(
        candidate.monitors.get(&connected.id),
        Some(&monitor_config(None, &[(HDMI_1, "Ctrl+Shift+2")]))
    );
}

/// A monitor offering only `inputs`.
fn offering(serial: &str, inputs: &[Input]) -> MonitorSummary {
    MonitorSummary {
        inputs: inputs.to_vec(),
        ..summary(serial)
    }
}

/// The model over one connected monitor and the active settings.
fn model_of(monitor: &MonitorSummary, active: &Config) -> SettingsModel {
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(monitor), Some(active));
    model
}

/// Whether any row waits for a shortcut.
/// Which rows of the only monitor say that something is wrong.
fn rows_with_messages(model: &SettingsModel) -> Vec<bool> {
    let [monitor] = &model.sections()[..] else {
        panic!("one monitor");
    };
    monitor
        .shortcuts
        .iter()
        .map(|row| row.status.is_some())
        .collect()
}

fn capturing(model: &SettingsModel) -> bool {
    model
        .sections()
        .iter()
        .flat_map(|section| &section.shortcuts)
        .any(|row| row.capturing)
}
