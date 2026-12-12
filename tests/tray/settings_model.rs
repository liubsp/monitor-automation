use monitor_automation::{
    app::MonitorSummary,
    config::{Config, MonitorConfig},
    identity::{MonitorId, MonitorIdentity},
    input::Input,
    shortcut::Shortcut,
    tray::{
        settings::{
            HotkeyRegistrar, SettingsController, SettingsSaveError, SettingsStorage,
            ShortcutBinding, WorkerTarget,
        },
        settings_model::{
            CaptureInput, CaptureOutcome, SettingsModel, StartupPresentation, change_startup,
            read_startup,
        },
        startup::{StartupState, StartupTarget},
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
const KEY_BACKSPACE: u32 = 0x08;
const KEY_CONTROL: u32 = 0x11;
const KEY_DELETE: u32 = 0x2e;
const KEY_ESCAPE: u32 = 0x1b;
const KEY_F12: u32 = 0x7b;
const KEY_F13: u32 = 0x7c;
const KEY_F24: u32 = 0x87;

#[test]
fn connected_monitors_map_to_alias_and_verified_shortcut_fields() {
    let first = summary("ONE", &[USB_C, DISPLAYPORT]);
    let second = summary("TWO", &[HDMI_1]);

    let mut model = SettingsModel::default();
    model.update_connected(&[first.clone(), second.clone()], Some(&Config::default()));

    let sections = model.sections();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].monitor_id, first.id);
    assert_eq!(sections[0].model, "Synthetic ONE");
    assert_eq!(sections[0].alias, "");
    assert_eq!(
        sections[0]
            .shortcuts
            .iter()
            .map(|row| row.input.clone())
            .collect::<Vec<_>>(),
        vec![USB_C.name(), DISPLAYPORT.name()]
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
    let first = summary("ONE", &[USB_C]);
    let second = summary("TWO", &[HDMI_1]);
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
    let monitor = summary("ONE", &[USB_C]);
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&monitor), Some(&Config::default()));

    model.begin_capture(&monitor.id, &USB_C.name());
    assert_eq!(
        model.capture(CaptureInput::key(KEY_CONTROL)),
        CaptureOutcome::Ignored
    );
    assert!(model.is_capturing());

    assert_eq!(
        model.capture(CaptureInput::key(KEY_ESCAPE)),
        CaptureOutcome::Cancelled
    );
    assert!(!model.is_capturing());

    for clear_key in [KEY_BACKSPACE, KEY_DELETE] {
        model.set_shortcut(
            &monitor.id,
            &USB_C.name(),
            Some("Ctrl+Alt+1".parse().unwrap()),
        );
        model.begin_capture(&monitor.id, &USB_C.name());

        assert_eq!(
            model.capture(CaptureInput::key(clear_key)),
            CaptureOutcome::Cleared
        );
        assert_eq!(
            model.sections()[0].shortcuts[0].shortcut,
            None,
            "virtual key {clear_key:#x}"
        );
        assert!(!model.is_capturing());
    }
}

#[test]
fn shortcut_capture_uses_the_existing_domain_and_rejects_f12() {
    let monitor = summary("ONE", &[USB_C]);
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&monitor), Some(&Config::default()));

    model.begin_capture(&monitor.id, &USB_C.name());
    assert_eq!(
        model.capture(CaptureInput {
            virtual_key: u32::from(b'1'),
            control: true,
            alt: true,
            shift: false,
            windows: false,
        }),
        CaptureOutcome::Captured("Ctrl+Alt+1".parse().unwrap())
    );
    assert_eq!(
        model.sections()[0].shortcuts[0].shortcut,
        Some("Ctrl+Alt+1".parse().unwrap())
    );

    model.begin_capture(&monitor.id, &USB_C.name());
    let rejected = model.capture(CaptureInput {
        virtual_key: KEY_F12,
        control: true,
        alt: false,
        shift: false,
        windows: false,
    });
    assert!(matches!(rejected, CaptureOutcome::Rejected(message) if message.contains("F12")));
    assert!(model.is_capturing());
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
    let monitor = summary("ONE", &[USB_C]);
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
        model.begin_capture(&monitor.id, &USB_C.name());
        let outcome = model.capture(input);

        let CaptureOutcome::Captured(shortcut) = outcome else {
            panic!("{expected}: {outcome:?}");
        };
        assert_eq!(shortcut.to_string(), expected);
        assert_eq!(model.sections()[0].shortcuts[0].shortcut, Some(shortcut));
        assert!(!model.is_capturing());
    }
}

#[test]
fn the_row_being_captured_says_so_until_capture_ends() {
    let monitor = summary("ONE", &[USB_C, HDMI_1]);
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&monitor), Some(&Config::default()));

    model.begin_capture(&monitor.id, &HDMI_1.name());
    let capturing = |model: &SettingsModel| {
        model.sections()[0]
            .shortcuts
            .iter()
            .map(|row| row.capturing)
            .collect::<Vec<_>>()
    };
    assert_eq!(capturing(&model), [false, true]);

    model.cancel_capture();
    assert_eq!(capturing(&model), [false, false]);
    assert!(!model.is_capturing());
}

#[test]
fn a_shortcut_for_an_input_no_longer_offered_shows_by_its_stored_name_and_can_be_cleared() {
    let monitor = summary("ONE", &[DISPLAYPORT]);
    let config = Config {
        version: 2,
        monitors: BTreeMap::from([(
            monitor.id.clone(),
            MonitorConfig {
                alias: None,
                shortcuts: BTreeMap::from([
                    (DISPLAYPORT.name(), "Ctrl+Alt+2".parse().unwrap()),
                    (USB_C.name(), "Ctrl+Alt+1".parse().unwrap()),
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
    assert_eq!(rows[1].input, USB_C.name());
    assert_eq!(rows[1].shortcut, Some("Ctrl+Alt+1".parse().unwrap()));

    model.set_shortcut(&monitor.id, &USB_C.name(), None);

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
fn save_passes_one_complete_candidate_to_the_settings_controller() {
    let connected = summary("ONE", &[USB_C, HDMI_1]);
    let disconnected_id = monitor_id("TWO");
    let original = Config {
        version: 2,
        monitors: BTreeMap::from([
            (
                connected.id.clone(),
                MonitorConfig {
                    alias: Some("old".to_owned()),
                    shortcuts: BTreeMap::from([(USB_C.name(), "Ctrl+Alt+1".parse().unwrap())]),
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
    let harness = ControllerHarness::new(Ok(original.clone()));
    let mut controller = harness.controller();
    harness.saved.borrow_mut().clear();
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&connected), controller.active_config());
    model.set_alias(&connected.id, "");
    model.set_shortcut(&connected.id, &USB_C.name(), None);
    model.set_shortcut(
        &connected.id,
        &HDMI_1.name(),
        Some("Ctrl+Shift+2".parse().unwrap()),
    );

    let candidate = model.candidate(controller.active_config());
    controller
        .save(candidate.clone(), std::slice::from_ref(&connected.id))
        .expect("save complete edit");

    assert_eq!(
        harness.saved.borrow().as_slice(),
        std::slice::from_ref(&candidate)
    );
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

#[test]
fn portable_save_rejects_a_connected_stable_id_alias_before_side_effects() {
    let connected = summary("ONE", &[USB_C]);
    let original = Config::default();
    let harness = ControllerHarness::new(Ok(original.clone()));
    let mut controller = harness.controller();
    harness.saved.borrow_mut().clear();
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&connected), controller.active_config());
    model.set_alias(&connected.id, connected.id.to_string().to_ascii_lowercase());

    let error = controller
        .save(
            model.candidate(controller.active_config()),
            std::slice::from_ref(&connected.id),
        )
        .expect_err("a connected stable ID cannot be used as an alias");

    assert!(matches!(
        error,
        SettingsSaveError::Validation(message)
            if message.contains("alias matches a connected monitor ID")
    ));
    assert!(harness.saved.borrow().is_empty());
    assert_eq!(controller.active_config(), Some(&original));
    assert!(harness.hotkeys.borrow().is_empty());
}

#[test]
fn registration_conflicts_are_shown_only_on_the_matching_shortcut_row() {
    let connected = summary("ONE", &[USB_C, HDMI_1]);
    let harness = ControllerHarness::new(Ok(Config::default()));
    harness
        .conflicts
        .borrow_mut()
        .insert("Ctrl+Alt+2".parse().unwrap());
    let mut controller = harness.controller();
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&connected), controller.active_config());
    model.set_shortcut(
        &connected.id,
        &USB_C.name(),
        Some("Ctrl+Alt+1".parse().unwrap()),
    );
    model.set_shortcut(
        &connected.id,
        &HDMI_1.name(),
        Some("Ctrl+Alt+2".parse().unwrap()),
    );

    let update = controller
        .save(
            model.candidate(controller.active_config()),
            std::slice::from_ref(&connected.id),
        )
        .expect("configuration save succeeds despite registration conflict");
    model.record_save_success(&update);

    let rows = &model.sections()[0].shortcuts;
    assert_eq!(rows[0].input, USB_C.name());
    assert_eq!(rows[0].status, None);
    assert_eq!(rows[1].input, HDMI_1.name());
    assert_eq!(
        rows[1].status.as_deref(),
        Some("synthetic registration conflict")
    );
    assert_eq!(model.overall_status(), Some("Settings saved."));
}

#[test]
fn startup_checkbox_reports_actual_state_and_changes_only_after_verified_success() {
    for (state, checked, status_fragment) in [
        (StartupState::Disabled, false, None),
        (StartupState::Enabled, true, None),
        (StartupState::StaleApplicationPath, false, Some("stale")),
        (StartupState::ForeignValue, false, Some("foreign")),
    ] {
        let startup = FakeStartup::with_state(Ok(state));
        let presentation = read_startup(&startup);
        assert_eq!(presentation.checked, checked);
        match status_fragment {
            Some(fragment) => assert!(
                presentation
                    .status
                    .as_deref()
                    .is_some_and(|status| status.contains(fragment))
            ),
            None => assert_eq!(presentation.status, None),
        }
    }

    let previous = StartupPresentation {
        checked: false,
        status: None,
    };
    let mut successful = FakeStartup::with_state(Ok(StartupState::Disabled));
    successful.enable_result = Ok(StartupState::Enabled);
    let enabled = change_startup(&mut successful, &previous, true);
    assert_eq!(
        enabled,
        StartupPresentation {
            checked: true,
            status: None,
        }
    );

    let mut failed = FakeStartup::with_state(Ok(StartupState::Disabled));
    failed.enable_result = Err("synthetic adapter failure".to_owned());
    let unchanged = change_startup(&mut failed, &previous, true);
    assert!(!unchanged.checked);
    assert!(
        unchanged
            .status
            .as_deref()
            .is_some_and(|status| status.contains("synthetic adapter failure"))
    );
}

#[test]
fn malformed_configuration_requests_settings_and_displays_the_parse_error_with_no_hotkeys() {
    let harness = ControllerHarness::new(Err("synthetic parse error".to_owned()));
    let controller = harness.controller();
    let mut model = SettingsModel::default();

    model.record_load_error(controller.load_error());

    assert!(controller.should_open_settings());
    assert_eq!(controller.active_config(), None);
    assert!(controller.registrations().is_empty());
    assert!(harness.hotkeys.borrow().is_empty());
    assert_eq!(model.overall_status(), Some("synthetic parse error"));
    assert!(harness.saved.borrow().is_empty());
}

#[test]
fn malformed_load_candidates_start_empty_instead_of_reusing_unparsed_data() {
    let connected = summary("ONE", &[USB_C]);
    let mut model = SettingsModel::default();
    model.update_connected(std::slice::from_ref(&connected), None);
    model.set_alias(&connected.id, "repaired");

    let candidate = model.candidate(None);

    assert_eq!(candidate.version, 2);
    assert_eq!(
        candidate.monitors,
        BTreeMap::from([(
            connected.id,
            MonitorConfig {
                alias: Some("repaired".to_owned()),
                shortcuts: BTreeMap::new(),
            }
        )])
    );
}

#[test]
fn validation_and_storage_failures_keep_edits_and_active_registrations() {
    let connected = summary("ONE", &[USB_C]);
    let original = Config {
        version: 2,
        monitors: BTreeMap::from([(
            connected.id.clone(),
            MonitorConfig {
                alias: Some("old".to_owned()),
                shortcuts: BTreeMap::from([(USB_C.name(), "Ctrl+Alt+1".parse().unwrap())]),
            },
        )]),
    };

    let validation_harness = ControllerHarness::new(Ok(original.clone()));
    let mut validation_controller = validation_harness.controller();
    let mut validation_model = SettingsModel::default();
    validation_model.update_connected(
        std::slice::from_ref(&connected),
        validation_controller.active_config(),
    );
    validation_model.set_alias(&connected.id, "INVALID");
    let validation_error = validation_controller
        .save(
            validation_model.candidate(validation_controller.active_config()),
            std::slice::from_ref(&connected.id),
        )
        .expect_err("invalid alias");
    validation_model.record_save_error(&validation_error);

    assert_eq!(validation_model.sections()[0].alias, "INVALID");
    assert!(matches!(validation_error, SettingsSaveError::Validation(_)));
    assert!(
        validation_model
            .overall_status()
            .unwrap()
            .contains("invalid")
    );
    assert_eq!(validation_controller.active_config(), Some(&original));
    assert_eq!(
        validation_harness.hotkeys.borrow().clone(),
        BTreeSet::from([ShortcutBinding {
            monitor_id: connected.id.clone(),
            input: USB_C.name(),
            shortcut: "Ctrl+Alt+1".parse().unwrap(),
        }])
    );

    let storage_harness = ControllerHarness::new(Ok(original.clone()));
    let mut storage_controller = storage_harness.controller();
    *storage_harness.save_error.borrow_mut() = Some("synthetic disk failure".to_owned());
    let mut storage_model = SettingsModel::default();
    storage_model.update_connected(
        std::slice::from_ref(&connected),
        storage_controller.active_config(),
    );
    storage_model.set_alias(&connected.id, "edited");
    let storage_error = storage_controller
        .save(
            storage_model.candidate(storage_controller.active_config()),
            std::slice::from_ref(&connected.id),
        )
        .expect_err("disk failure");
    storage_model.record_save_error(&storage_error);

    assert_eq!(storage_model.sections()[0].alias, "edited");
    assert_eq!(
        storage_model.overall_status(),
        Some("failed to save settings: synthetic disk failure")
    );
    assert_eq!(storage_controller.active_config(), Some(&original));
    assert_eq!(
        storage_harness.hotkeys.borrow().clone(),
        validation_harness.hotkeys.borrow().clone()
    );
}

fn summary(serial: &str, inputs: &[Input]) -> MonitorSummary {
    let identity = MonitorIdentity {
        manufacturer_id: "TST".to_owned(),
        product_code: 0x1234,
        model_name: Some(format!("Synthetic {serial}")),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    };
    MonitorSummary {
        id: MonitorId::from_identity(&identity),
        identity,
        description: format!("Synthetic panel {serial}"),
        source_name: "SYNTHETIC".to_owned(),
        target_name: Some("Synthetic target".to_owned()),
        alias: None,
        inputs: inputs.to_vec(),
        input_error: None,
        ddc_error: None,
    }
}

fn monitor_id(serial: &str) -> MonitorId {
    summary(serial, &[]).id
}

struct ControllerHarness {
    load: Result<Config, String>,
    saved: Rc<RefCell<Vec<Config>>>,
    reloads: Rc<RefCell<Vec<Config>>>,
    hotkeys: Rc<RefCell<BTreeSet<ShortcutBinding>>>,
    save_error: Rc<RefCell<Option<String>>>,
    conflicts: Rc<RefCell<BTreeSet<Shortcut>>>,
}

impl ControllerHarness {
    fn new(load: Result<Config, String>) -> Self {
        Self {
            load,
            saved: Rc::new(RefCell::new(Vec::new())),
            reloads: Rc::new(RefCell::new(Vec::new())),
            hotkeys: Rc::new(RefCell::new(BTreeSet::new())),
            save_error: Rc::new(RefCell::new(None)),
            conflicts: Rc::new(RefCell::new(BTreeSet::new())),
        }
    }

    fn controller(
        &self,
    ) -> SettingsController<RecordingStorage, RecordingWorker, RecordingHotkeys> {
        SettingsController::load(
            RecordingStorage {
                load: self.load.clone(),
                saved: Rc::clone(&self.saved),
                save_error: Rc::clone(&self.save_error),
            },
            RecordingWorker {
                reloads: Rc::clone(&self.reloads),
            },
            RecordingHotkeys {
                active: Rc::clone(&self.hotkeys),
                conflicts: Rc::clone(&self.conflicts),
            },
        )
    }
}

struct RecordingStorage {
    load: Result<Config, String>,
    saved: Rc<RefCell<Vec<Config>>>,
    save_error: Rc<RefCell<Option<String>>>,
}

impl SettingsStorage for RecordingStorage {
    fn load(&mut self) -> Result<Config, String> {
        self.load.clone()
    }

    fn save(&mut self, config: &Config) -> Result<(), String> {
        if let Some(error) = self.save_error.borrow().clone() {
            return Err(error);
        }
        self.saved.borrow_mut().push(config.clone());
        Ok(())
    }

    fn backup_path(&self) -> std::path::PathBuf {
        "synthetic.bak".into()
    }

    fn back_up(&mut self) -> Result<(), String> {
        Ok(())
    }
}

struct RecordingWorker {
    reloads: Rc<RefCell<Vec<Config>>>,
}

impl WorkerTarget for RecordingWorker {
    fn reload_config(&mut self, config: Config) -> Result<(), String> {
        self.reloads.borrow_mut().push(config);
        Ok(())
    }
}

struct RecordingHotkeys {
    active: Rc<RefCell<BTreeSet<ShortcutBinding>>>,
    conflicts: Rc<RefCell<BTreeSet<Shortcut>>>,
}

impl HotkeyRegistrar for RecordingHotkeys {
    fn clear(&mut self) {
        self.active.borrow_mut().clear();
    }

    fn register(&mut self, binding: &ShortcutBinding) -> Result<(), String> {
        if self.conflicts.borrow().contains(&binding.shortcut) {
            return Err("synthetic registration conflict".to_owned());
        }
        self.active.borrow_mut().insert(binding.clone());
        Ok(())
    }
}

struct FakeStartup {
    state_result: Result<StartupState, String>,
    enable_result: Result<StartupState, String>,
    disable_result: Result<StartupState, String>,
}

impl FakeStartup {
    fn with_state(state_result: Result<StartupState, String>) -> Self {
        Self {
            state_result,
            enable_result: Ok(StartupState::Enabled),
            disable_result: Ok(StartupState::Disabled),
        }
    }
}

impl StartupTarget for FakeStartup {
    fn state(&self) -> Result<StartupState, String> {
        self.state_result.clone()
    }

    fn enable(&mut self) -> Result<StartupState, String> {
        self.enable_result.clone()
    }

    fn disable(&mut self) -> Result<StartupState, String> {
        self.disable_result.clone()
    }
}

const USB_C: Input = Input::named(0x1a, "usb-c", "USB-C");
const DISPLAYPORT: Input = Input::standard(0x0f);
const HDMI_1: Input = Input::standard(0x11);
