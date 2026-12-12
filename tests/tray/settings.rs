use monitor_automation::{
    config::{Config, ConfigStore, MonitorConfig},
    identity::{MonitorId, MonitorIdentity},
    input::Input,
    shortcut::Shortcut,
    tray::settings::{
        HotkeyRegistrar, RegistrationState, SettingsController, SettingsSaveError, SettingsStorage,
        ShortcutBinding, WorkerTarget,
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    rc::Rc,
};

#[test]
fn successful_load_exposes_saved_configuration_and_activates_its_shortcuts() {
    let saved = configured("desk", &[(USB_C, "Ctrl+Alt+1")]);
    let harness = Harness::new(Ok(saved.clone()));

    let controller = harness.load();

    assert_eq!(controller.active_config(), Some(&saved));
    assert_eq!(controller.load_error(), None);
    assert!(!controller.should_open_settings());
    assert_eq!(
        controller.registrations(),
        &[registration(USB_C, "Ctrl+Alt+1", RegistrationState::Active)]
    );
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[
            Event::Load,
            Event::WorkerReload(saved.clone()),
            Event::ClearHotkeys,
            Event::Register(binding(USB_C, "Ctrl+Alt+1")),
        ]
    );
    assert_eq!(
        harness.hotkeys.borrow().active,
        BTreeSet::from([binding(USB_C, "Ctrl+Alt+1")])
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
                    shortcuts: BTreeMap::from([(USB_C.name(), duplicate)]),
                },
            ),
            (
                monitor_id("TWO"),
                MonitorConfig {
                    alias: Some("second".to_owned()),
                    shortcuts: BTreeMap::from([(HDMI_1.name(), duplicate)]),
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
    let original = configured("desk", &[(USB_C, "Ctrl+Alt+1")]);
    let replacement = configured("work", &[(HDMI_1, "Ctrl+Alt+2")]);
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
        BTreeSet::from([binding(USB_C, "Ctrl+Alt+1")])
    );
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[Event::Load, Event::Save(replacement)]
    );
    assert!(harness.storage.borrow().saved.is_empty());
}

#[test]
fn successful_save_persists_then_reloads_worker_then_replaces_hotkeys() {
    let harness = Harness::new(Ok(Config::default()));
    let mut controller = harness.load();
    harness.events.borrow_mut().clear();
    let candidate = configured("work", &[(USB_C, "Ctrl+Alt+1"), (HDMI_1, "Ctrl+Alt+2")]);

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
            registration(HDMI_1, "Ctrl+Alt+2", RegistrationState::Active),
            registration(USB_C, "Ctrl+Alt+1", RegistrationState::Active),
        ]
    );
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[
            Event::Load,
            Event::Save(candidate.clone()),
            Event::WorkerReload(candidate),
            Event::ClearHotkeys,
            Event::Register(binding(HDMI_1, "Ctrl+Alt+2")),
            Event::Register(binding(USB_C, "Ctrl+Alt+1")),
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
    let candidate = configured("desk", &[(USB_C, "Ctrl+Alt+1"), (HDMI_1, "Ctrl+Alt+2")]);

    let outcome = controller.save(candidate.clone(), &[]).expect("save");

    assert_eq!(harness.storage.borrow().saved, vec![candidate.clone()]);
    assert_eq!(controller.active_config(), Some(&candidate));
    assert_eq!(
        outcome.registrations,
        vec![
            registration(
                HDMI_1,
                "Ctrl+Alt+2",
                RegistrationState::Failed("synthetic registration conflict".to_owned())
            ),
            registration(USB_C, "Ctrl+Alt+1", RegistrationState::Active),
        ]
    );
    assert_eq!(
        harness.hotkeys.borrow().active,
        BTreeSet::from([binding(USB_C, "Ctrl+Alt+1")])
    );
    assert_eq!(
        harness.events.borrow().as_slice(),
        &[
            Event::Load,
            Event::Save(candidate.clone()),
            Event::WorkerReload(candidate),
            Event::ClearHotkeys,
            Event::Register(binding(HDMI_1, "Ctrl+Alt+2")),
            Event::Register(binding(USB_C, "Ctrl+Alt+1")),
        ]
    );
}

#[test]
fn alias_and_shortcut_clearing_are_persisted_as_removals() {
    let original = configured("desk", &[(USB_C, "Ctrl+Alt+1"), (HDMI_1, "Ctrl+Alt+2")]);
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
            Event::Load,
            Event::Save(cleared.clone()),
            Event::WorkerReload(cleared),
            Event::ClearHotkeys,
        ]
    );
}

#[test]
fn suspending_for_capture_unregisters_every_shortcut_and_resuming_restores_the_same_ones() {
    let saved = configured("desk", &[(USB_C, "Ctrl+Alt+1"), (HDMI_1, "Win+F13")]);
    let harness = Harness::new(Ok(saved));
    let mut controller = harness.load();
    let active = harness.hotkeys.borrow().active.clone();
    let registrations = controller.registrations().to_vec();
    assert_eq!(active.len(), 2);

    controller.suspend_shortcuts();
    assert!(harness.hotkeys.borrow().active.is_empty());

    controller.resume_shortcuts();
    assert_eq!(harness.hotkeys.borrow().active, active);
    assert_eq!(controller.registrations(), registrations);

    harness.events.borrow_mut().clear();
    controller.resume_shortcuts();
    assert!(
        harness.events.borrow().is_empty(),
        "resuming when not suspended changes nothing"
    );
}

#[test]
fn saving_over_a_malformed_file_first_keeps_a_bak_copy_of_it() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    let malformed = "this is not RON";
    std::fs::write(&path, malformed).expect("write malformed config");
    let harness = Harness::new(Ok(Config::default()));
    let mut controller = SettingsController::load(
        ConfigStore::at(path.clone()),
        FakeWorker {
            state: Rc::clone(&harness.worker),
            events: Rc::clone(&harness.events),
        },
        FakeHotkeys {
            state: Rc::clone(&harness.hotkeys),
            events: Rc::clone(&harness.events),
        },
    );
    let backup = temp.path().join("config.ron.bak");
    assert!(controller.load_error().is_some());
    assert_eq!(controller.backup_path(), backup);

    let candidate = configured("desk", &[(USB_C, "Ctrl+Alt+1")]);
    let update = controller.save(candidate.clone(), &[]).expect("save");

    assert_eq!(update.backup.as_deref(), Some(backup.as_path()));
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), malformed);
    assert_eq!(ConfigStore::at(path.clone()).load().unwrap(), candidate);
    assert_eq!(controller.load_error(), None);

    let again = controller.save(Config::default(), &[]).expect("save again");
    assert_eq!(again.backup, None, "a readable file is not backed up");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), malformed);
}

#[test]
fn a_failed_backup_leaves_the_malformed_file_in_place() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let path = temp.path().join("config.ron");
    let malformed = "this is not RON";
    std::fs::write(&path, malformed).expect("write malformed config");
    std::fs::create_dir(temp.path().join("config.ron.bak")).expect("block the backup");
    let harness = Harness::new(Ok(Config::default()));
    let mut controller = SettingsController::load(
        ConfigStore::at(path.clone()),
        FakeWorker {
            state: Rc::clone(&harness.worker),
            events: Rc::clone(&harness.events),
        },
        FakeHotkeys {
            state: Rc::clone(&harness.hotkeys),
            events: Rc::clone(&harness.events),
        },
    );

    let error = controller
        .save(configured("desk", &[]), &[])
        .expect_err("the backup fails");

    assert!(matches!(error, SettingsSaveError::Storage(_)), "{error}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), malformed);
    assert!(controller.load_error().is_some());
}

#[test]
fn reloading_picks_up_an_edit_made_to_the_file_by_another_program() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let store = ConfigStore::at(temp.path().join("config.ron"));
    store
        .save(&configured("desk", &[(USB_C, "Ctrl+Alt+1")]))
        .expect("write config");
    let harness = Harness::new(Ok(Config::default()));
    let mut controller = harness.load_from(ConfigStore::at(store.path().to_owned()));

    let edited = configured("office", &[(DISPLAYPORT, "Ctrl+Alt+2")]);
    store.save(&edited).expect("another program edits the file");
    controller.reload();

    assert_eq!(controller.active_config(), Some(&edited));
    assert_eq!(harness.worker.borrow().reloads.last(), Some(&edited));
    assert_eq!(
        harness.hotkeys.borrow().active,
        BTreeSet::from([binding(DISPLAYPORT, "Ctrl+Alt+2")])
    );

    std::fs::write(store.path(), "this is not RON").expect("break the file");
    controller.reload();

    assert_eq!(controller.active_config(), None);
    assert!(controller.load_error().is_some());
    assert!(controller.should_open_settings());
    assert!(controller.registrations().is_empty());
    assert!(harness.hotkeys.borrow().active.is_empty());
}

#[test]
fn a_save_over_a_file_changed_since_settings_opened_is_refused_and_keeps_both_sides() {
    let temp = tempfile::TempDir::new().expect("temporary directory");
    let store = ConfigStore::at(temp.path().join("config.ron"));
    let original = configured("desk", &[(USB_C, "Ctrl+Alt+1")]);
    store.save(&original).expect("write config");
    let harness = Harness::new(Ok(Config::default()));
    let mut controller = harness.load_from(ConfigStore::at(store.path().to_owned()));
    let mut external = original.clone();
    external.monitors.insert(
        monitor_id("TWO"),
        MonitorConfig {
            alias: Some("office".to_owned()),
            shortcuts: BTreeMap::new(),
        },
    );
    store
        .save(&external)
        .expect("another program edits the file");

    let error = controller
        .save(configured("lab", &[(USB_C, "Ctrl+Alt+1")]), &[])
        .expect_err("the file changed");

    assert_eq!(error, SettingsSaveError::Changed);
    assert!(error.to_string().contains("changed on disk"), "{error}");
    assert_eq!(
        store.load().unwrap(),
        external,
        "the other program's edit stays"
    );
    assert_eq!(controller.active_config(), Some(&original));
    assert_eq!(
        harness.hotkeys.borrow().active,
        BTreeSet::from([binding(USB_C, "Ctrl+Alt+1")])
    );

    controller.reload();
    let update = controller.save(configured("lab", &[(USB_C, "Ctrl+Alt+1")]), &[]);
    assert!(
        update.is_ok(),
        "after a reload the save goes through: {update:?}"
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

    fn load_from(
        &self,
        store: ConfigStore,
    ) -> SettingsController<ConfigStore, FakeWorker, FakeHotkeys> {
        SettingsController::load(
            store,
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
        let mut state = self.state.borrow_mut();
        state.saved.push(config.clone());
        state.load_result = Ok(config.clone());
        Ok(())
    }

    fn backup_path(&self) -> PathBuf {
        PathBuf::from("synthetic.bak")
    }

    fn back_up(&mut self) -> Result<(), String> {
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
                    .map(|(input, value)| (input.name(), shortcut(value)))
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
        input: input.name(),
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

const USB_C: Input = Input::named(0x1a, "usb-c", "USB-C");
const HDMI_1: Input = Input::standard(0x11);
const DISPLAYPORT: Input = Input::standard(0x0f);
