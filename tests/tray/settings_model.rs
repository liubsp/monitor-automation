use crate::support::{DISPLAYPORT, HDMI_1, monitor_id, summary, usb_c};
use monitor_automation::{
    app::MonitorSummary,
    config::{Config, MonitorConfig},
    input::Input,
    protection::Protection,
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
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&first), Some(&Config::default()));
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
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&monitor), Some(&Config::default()));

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
        model.set_shortcut(
            &monitor.id,
            &usb_c().name(),
            Some("Ctrl+Alt+1".parse().unwrap()),
        );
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
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&monitor), Some(&Config::default()));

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
        Some("Ctrl+Alt+1".parse().unwrap())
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
        Some("Ctrl+Alt+1".parse().unwrap())
    );
}

#[test]
fn shortcut_capture_accepts_win_and_f13_to_f24_and_writes_modifiers_in_canonical_order() {
    let monitor = offering("ONE", &[usb_c()]);
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&monitor), Some(&Config::default()));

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
        let shortcut = model.sections()[0].shortcuts[0].shortcut;
        assert_eq!(
            shortcut.map(|shortcut| shortcut.to_string()).as_deref(),
            Some(expected)
        );
        assert!(!capturing(&model));
    }
}

#[test]
fn the_row_being_captured_says_so_until_capture_ends() {
    let monitor = offering("ONE", &[usb_c(), HDMI_1]);
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&monitor), Some(&Config::default()));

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
    let config = Config {
        protection: Protection::default(),
        version: 2,
        monitors: BTreeMap::from([(
            monitor.id.clone(),
            MonitorConfig {
                alias: None,
                shortcuts: BTreeMap::from([
                    (DISPLAYPORT.name(), "Ctrl+Alt+2".parse().unwrap()),
                    (usb_c().name(), "Ctrl+Alt+1".parse().unwrap()),
                ]),
            },
        )]),
    };
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&monitor), Some(&config));

    let rows = model.sections()[0].shortcuts.clone();
    assert_eq!(
        rows.iter()
            .map(|row| (row.label.as_str(), row.offered))
            .collect::<Vec<_>>(),
        [("DisplayPort 1", true), ("usb-c", false)]
    );
    assert_eq!(rows[1].input, usb_c().name());
    assert_eq!(rows[1].shortcut, Some("Ctrl+Alt+1".parse().unwrap()));

    model.set_shortcut(&monitor.id, &usb_c().name(), None);

    let candidate = model.candidate(Some(&config));
    assert_eq!(
        candidate.monitors[&monitor.id].shortcuts,
        BTreeMap::from([(DISPLAYPORT.name(), "Ctrl+Alt+2".parse().unwrap())])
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
    let original = Config {
        protection: Protection::default(),
        version: 2,
        monitors: BTreeMap::from([
            (
                connected.id.clone(),
                MonitorConfig {
                    alias: Some("old".to_owned()),
                    shortcuts: BTreeMap::from([(usb_c().name(), "Ctrl+Alt+1".parse().unwrap())]),
                },
            ),
            (
                disconnected_id.clone(),
                MonitorConfig {
                    alias: Some("away".to_owned()),
                    shortcuts: BTreeMap::from([(
                        DISPLAYPORT.name(),
                        "Ctrl+Alt+9".parse().unwrap(),
                    )]),
                },
            ),
        ]),
    };
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&connected), Some(&original));
    model.set_alias(&connected.id, "");
    model.set_shortcut(&connected.id, &usb_c().name(), None);
    model.set_shortcut(
        &connected.id,
        &HDMI_1.name(),
        Some("Ctrl+Shift+2".parse().unwrap()),
    );

    let candidate = model.candidate(Some(&original));

    assert_eq!(
        candidate.monitors.get(&disconnected_id),
        original.monitors.get(&disconnected_id),
        "settings for a disconnected monitor must survive"
    );
    assert_eq!(
        candidate.monitors.get(&connected.id),
        Some(&MonitorConfig {
            alias: None,
            shortcuts: BTreeMap::from([(HDMI_1.name(), "Ctrl+Shift+2".parse().unwrap())]),
        })
    );
}

/// A monitor offering only `inputs`.
fn offering(serial: &str, inputs: &[Input]) -> MonitorSummary {
    MonitorSummary {
        inputs: inputs.to_vec(),
        ..summary(serial)
    }
}

/// Whether any row waits for a shortcut.
fn capturing(model: &SettingsModel) -> bool {
    model
        .sections()
        .iter()
        .flat_map(|section| &section.shortcuts)
        .any(|row| row.capturing)
}
