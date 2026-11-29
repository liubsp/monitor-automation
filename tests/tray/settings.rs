use monitor_automation::{
    config::{Config, MonitorConfig},
    identity::{MonitorId, MonitorIdentity},
    profile::Input,
    shortcut::Shortcut,
    tray::settings::{
        HotkeyRegistrar, RegistrationState, SettingsController, SettingsSaveError, SettingsStorage,
        ShortcutBinding, WorkerTarget,
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[test]
fn successful_load_exposes_saved_configuration_and_activates_its_shortcuts() {
    let saved = configured("desk", &[(Input::UsbC, "Ctrl+Alt+1")]);
    let harness = Harness::new(Ok(saved.clone()));

    let controller = harness.load();

    assert_eq!(controller.active_config(), Some(&saved));
    assert_eq!(controller.load_error(), None);
    assert!(!controller.should_open_settings());
    assert_eq!(
        controller.registrations(),
        &[registration(
            Input::UsbC,
            "Ctrl+Alt+1",
            RegistrationState::Active
        )]
    );
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[
            Event::Load,
            Event::WorkerReload(saved.clone()),
            Event::ClearHotkeys,
            Event::Register(binding(Input::UsbC, "Ctrl+Alt+1")),
        ]
    );
    assert_eq!(
        harness.hotkeys.borrow().active,
        BTreeSet::from([binding(Input::UsbC, "Ctrl+Alt+1")])
    );
}

#[test]
fn malformed_load_retains_error_opens_settings_and_activates_no_hotkeys_without_writing() {
    let harness = Harness::new(Err("synthetic parse error".to_owned()));

    let controller = harness.load();

    assert_eq!(controller.active_config(), None);
    assert_eq!(controller.load_error(), Some("synthetic parse error"));
    assert!(controller.should_open_settings());
    assert!(controller.registrations().is_empty());
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[Event::Load, Event::ClearHotkeys]
    );
    assert!(harness.storage.borrow().saved.is_empty());
    assert!(harness.worker.borrow().reloads.is_empty());
    assert!(harness.hotkeys.borrow().active.is_empty());
}

#[test]
fn save_validates_the_complete_candidate_before_any_side_effect() {
    let harness = Harness::new(Ok(Config::default()));
    let mut controller = harness.load();
    harness.events.borrow_mut().clear();
    let duplicate = shortcut("Ctrl+Alt+1");
    let candidate = Config {
        version: 2,
        monitors: BTreeMap::from([
            (
                monitor_id("ONE"),
                MonitorConfig {
                    alias: Some("first".to_owned()),
                    shortcuts: BTreeMap::from([(Input::UsbC, duplicate)]),
                },
            ),
            (
                monitor_id("TWO"),
                MonitorConfig {
                    alias: Some("second".to_owned()),
                    shortcuts: BTreeMap::from([(Input::Hdmi1, duplicate)]),
                },
            ),
        ]),
    };

    let error = controller
        .save(candidate, &[])
        .expect_err("duplicate shortcut should fail validation");

    assert!(
        matches!(error, SettingsSaveError::Validation(message) if message.contains("assigned more than once"))
    );
    assert_eq!(controller.active_config(), Some(&Config::default()));
    assert!(harness.events.borrow().is_empty());
    assert!(harness.storage.borrow().saved.is_empty());
    assert_eq!(harness.worker.borrow().reloads, vec![Config::default()]);
    assert!(harness.hotkeys.borrow().active.is_empty());
}

#[test]
fn failed_atomic_save_leaves_active_worker_and_registrations_unchanged() {
    let original = configured("desk", &[(Input::UsbC, "Ctrl+Alt+1")]);
    let replacement = configured("work", &[(Input::Hdmi1, "Ctrl+Alt+2")]);
    let harness = Harness::new(Ok(original.clone()));
    let mut controller = harness.load();
    harness.events.borrow_mut().clear();
    harness.storage.borrow_mut().save_error = Some("synthetic atomic replace failure".to_owned());

    let error = controller
        .save(replacement.clone(), &[])
        .expect_err("save should fail");

    assert_eq!(
        error,
        SettingsSaveError::Storage("synthetic atomic replace failure".to_owned())
    );
    assert_eq!(controller.active_config(), Some(&original));
    assert_eq!(
        harness.worker.borrow().reloads.last(),
        Some(&original),
        "worker must retain its previously loaded config"
    );
    assert_eq!(
        harness.hotkeys.borrow().active,
        BTreeSet::from([binding(Input::UsbC, "Ctrl+Alt+1")])
    );
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[Event::Save(replacement)]
    );
    assert!(harness.storage.borrow().saved.is_empty());
}

#[test]
fn successful_save_persists_then_reloads_worker_then_replaces_hotkeys() {
    let harness = Harness::new(Ok(Config::default()));
    let mut controller = harness.load();
    harness.events.borrow_mut().clear();
    let candidate = configured(
        "work",
        &[(Input::UsbC, "Ctrl+Alt+1"), (Input::Hdmi1, "Ctrl+Alt+2")],
    );

    let outcome = controller.save(candidate.clone(), &[]).expect("save");

    assert_eq!(controller.active_config(), Some(&candidate));
    assert_eq!(harness.storage.borrow().saved, vec![candidate.clone()]);
    assert_eq!(
        harness.worker.borrow().reloads.last(),
        Some(&candidate),
        "worker receives the committed candidate"
    );
    assert_eq!(outcome.worker_error, None);
    assert_eq!(
        outcome.registrations,
        vec![
            registration(Input::UsbC, "Ctrl+Alt+1", RegistrationState::Active),
            registration(Input::Hdmi1, "Ctrl+Alt+2", RegistrationState::Active),
        ]
    );
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[
            Event::Save(candidate.clone()),
            Event::WorkerReload(candidate),
            Event::ClearHotkeys,
            Event::Register(binding(Input::UsbC, "Ctrl+Alt+1")),
            Event::Register(binding(Input::Hdmi1, "Ctrl+Alt+2")),
        ]
    );
}

#[test]
fn registration_conflict_keeps_saved_shortcut_and_unrelated_registration_active() {
    let harness = Harness::new(Ok(Config::default()));
    let mut controller = harness.load();
    harness.events.borrow_mut().clear();
    harness
        .hotkeys
        .borrow_mut()
        .conflicts
        .insert(shortcut("Ctrl+Alt+2"));
    let candidate = configured(
        "desk",
        &[(Input::UsbC, "Ctrl+Alt+1"), (Input::Hdmi1, "Ctrl+Alt+2")],
    );

    let outcome = controller.save(candidate.clone(), &[]).expect("save");

    assert_eq!(harness.storage.borrow().saved, vec![candidate.clone()]);
    assert_eq!(controller.active_config(), Some(&candidate));
    assert_eq!(
        outcome.registrations,
        vec![
            registration(Input::UsbC, "Ctrl+Alt+1", RegistrationState::Active),
            registration(
                Input::Hdmi1,
                "Ctrl+Alt+2",
                RegistrationState::Failed("synthetic registration conflict".to_owned())
            ),
        ]
    );
    assert_eq!(
        harness.hotkeys.borrow().active,
        BTreeSet::from([binding(Input::UsbC, "Ctrl+Alt+1")])
    );
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[
            Event::Save(candidate.clone()),
            Event::WorkerReload(candidate),
            Event::ClearHotkeys,
            Event::Register(binding(Input::UsbC, "Ctrl+Alt+1")),
            Event::Register(binding(Input::Hdmi1, "Ctrl+Alt+2")),
        ]
    );
}

#[test]
fn alias_and_shortcut_clearing_are_persisted_as_removals() {
    let original = configured(
        "desk",
        &[(Input::UsbC, "Ctrl+Alt+1"), (Input::Hdmi1, "Ctrl+Alt+2")],
    );
    let harness = Harness::new(Ok(original));
    let mut controller = harness.load();
    harness.events.borrow_mut().clear();
    let cleared = Config {
        version: 2,
        monitors: BTreeMap::from([(monitor_id("ONE"), MonitorConfig::default())]),
    };

    let outcome = controller
        .save(cleared.clone(), &[])
        .expect("clear settings");

    assert_eq!(harness.storage.borrow().saved, vec![cleared.clone()]);
    assert_eq!(controller.active_config(), Some(&cleared));
    assert!(outcome.registrations.is_empty());
    assert!(harness.hotkeys.borrow().active.is_empty());
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[
            Event::Save(cleared.clone()),
            Event::WorkerReload(cleared),
            Event::ClearHotkeys,
        ]
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    Load,
    Save(Config),
    WorkerReload(Config),
    ClearHotkeys,
    Register(ShortcutBinding),
}

struct Harness {
    events: Rc<RefCell<Vec<Event>>>,
    storage: Rc<RefCell<FakeStorageState>>,
    worker: Rc<RefCell<FakeWorkerState>>,
    hotkeys: Rc<RefCell<FakeHotkeyState>>,
}

impl Harness {
    fn new(load_result: Result<Config, String>) -> Self {
        Self {
            events: Rc::new(RefCell::new(Vec::new())),
            storage: Rc::new(RefCell::new(FakeStorageState {
                load_result,
                save_error: None,
                saved: Vec::new(),
            })),
            worker: Rc::new(RefCell::new(FakeWorkerState::default())),
            hotkeys: Rc::new(RefCell::new(FakeHotkeyState::default())),
        }
    }

    fn load(&self) -> SettingsController<FakeStorage, FakeWorker, FakeHotkeys> {
        SettingsController::load(
            FakeStorage {
                state: Rc::clone(&self.storage),
                events: Rc::clone(&self.events),
            },
            FakeWorker {
                state: Rc::clone(&self.worker),
                events: Rc::clone(&self.events),
            },
            FakeHotkeys {
                state: Rc::clone(&self.hotkeys),
                events: Rc::clone(&self.events),
            },
        )
    }
}

struct FakeStorage {
    state: Rc<RefCell<FakeStorageState>>,
    events: Rc<RefCell<Vec<Event>>>,
}

struct FakeStorageState {
    load_result: Result<Config, String>,
    save_error: Option<String>,
    saved: Vec<Config>,
}

impl SettingsStorage for FakeStorage {
    fn load(&mut self) -> Result<Config, String> {
        self.events.borrow_mut().push(Event::Load);
        self.state.borrow().load_result.clone()
    }

    fn save(&mut self, config: &Config) -> Result<(), String> {
        self.events.borrow_mut().push(Event::Save(config.clone()));
        if let Some(error) = self.state.borrow().save_error.clone() {
            return Err(error);
        }
        self.state.borrow_mut().saved.push(config.clone());
        Ok(())
    }
}

struct FakeWorker {
    state: Rc<RefCell<FakeWorkerState>>,
    events: Rc<RefCell<Vec<Event>>>,
}

#[derive(Default)]
struct FakeWorkerState {
    reloads: Vec<Config>,
}

impl WorkerTarget for FakeWorker {
    fn reload_config(&mut self, config: Config) -> Result<(), String> {
        self.events
            .borrow_mut()
            .push(Event::WorkerReload(config.clone()));
        self.state.borrow_mut().reloads.push(config);
        Ok(())
    }
}

struct FakeHotkeys {
    state: Rc<RefCell<FakeHotkeyState>>,
    events: Rc<RefCell<Vec<Event>>>,
}

#[derive(Default)]
struct FakeHotkeyState {
    active: BTreeSet<ShortcutBinding>,
    conflicts: BTreeSet<Shortcut>,
}

impl HotkeyRegistrar for FakeHotkeys {
    fn clear(&mut self) {
        self.events.borrow_mut().push(Event::ClearHotkeys);
        self.state.borrow_mut().active.clear();
    }

    fn register(&mut self, binding: &ShortcutBinding) -> Result<(), String> {
        self.events
            .borrow_mut()
            .push(Event::Register(binding.clone()));
        if self.state.borrow().conflicts.contains(&binding.shortcut) {
            return Err("synthetic registration conflict".to_owned());
        }
        self.state.borrow_mut().active.insert(binding.clone());
        Ok(())
    }
}

fn configured(alias: &str, shortcuts: &[(Input, &str)]) -> Config {
    Config {
        version: 2,
        monitors: BTreeMap::from([(
            monitor_id("ONE"),
            MonitorConfig {
                alias: Some(alias.to_owned()),
                shortcuts: shortcuts
                    .iter()
                    .map(|(input, value)| (*input, shortcut(value)))
                    .collect(),
            },
        )]),
    }
}

fn registration(
    input: Input,
    shortcut_value: &str,
    state: RegistrationState,
) -> monitor_automation::tray::settings::ShortcutRegistration {
    monitor_automation::tray::settings::ShortcutRegistration {
        binding: binding(input, shortcut_value),
        state,
    }
}

fn binding(input: Input, shortcut_value: &str) -> ShortcutBinding {
    ShortcutBinding {
        monitor_id: monitor_id("ONE"),
        input,
        shortcut: shortcut(shortcut_value),
    }
}

fn shortcut(value: &str) -> Shortcut {
    value.parse().expect("synthetic shortcut")
}

fn monitor_id(serial: &str) -> MonitorId {
    MonitorId::from_identity(&MonitorIdentity {
        manufacturer_id: "TST".to_owned(),
        product_code: 0x1234,
        model_name: Some("PANEL".to_owned()),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    })
}
