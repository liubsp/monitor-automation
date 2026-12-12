use monitor_automation::{
    app::MonitorSummary,
    config::{Config, MonitorConfig},
    identity::{MonitorId, MonitorIdentity},
    input::Input,
    shortcut::Shortcut,
    tray::{
        coordinator::{Coordinator, CoordinatorWorker},
        settings::{
            HotkeyRegistrar, RegistrationState, SettingsSaveError, SettingsStorage,
            ShortcutBinding, ShortcutRegistration, WorkerTarget,
        },
        startup::{StartupState, StartupTarget},
        worker::{WorkerCommand, WorkerEvent},
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
};

#[test]
fn startup_returns_valid_settings_and_bindings_or_a_retained_parse_error_without_writes() {
    let saved = configured("desk", &[(USB_C, "Ctrl+Alt+1")]);
    let valid = Harness::new(Ok(saved.clone()));
    let coordinator = valid.coordinator();
    let settings = coordinator.settings();

    assert_eq!(settings.active_config(), Some(&saved));
    assert_eq!(
        settings.active_config().map(|config| config.version),
        Some(2)
    );
    assert_eq!(settings.load_error(), None);
    assert!(!settings.should_open_settings());
    assert_eq!(
        settings.registrations(),
        &[registration(USB_C, "Ctrl+Alt+1", RegistrationState::Active)]
    );
    assert_eq!(
        valid.hotkeys.borrow().active,
        BTreeSet::from([binding(USB_C, "Ctrl+Alt+1")])
    );

    let malformed = Harness::new(Err("synthetic parse error".to_owned()));
    let coordinator = malformed.coordinator();
    let settings = coordinator.settings();

    assert_eq!(settings.active_config(), None);
    assert_eq!(settings.load_error(), Some("synthetic parse error"));
    assert!(settings.should_open_settings());
    assert!(settings.registrations().is_empty());
    assert!(malformed.hotkeys.borrow().active.is_empty());
    assert!(malformed.storage.borrow().saved.is_empty());
    assert!(
        !malformed
            .log
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Save(_) | Event::Reload(_)))
    );
}

#[test]
fn save_rejects_an_alias_matching_a_connected_stable_id_in_any_case_without_side_effects() {
    let original = configured("desk", &[(USB_C, "Ctrl+Alt+1")]);
    let harness = Harness::new(Ok(original.clone()));
    let mut coordinator = harness.coordinator();
    harness.connect(&mut coordinator, &["ONE", "TWO"]);
    harness.log.borrow_mut().clear();
    let commands_before = harness.commands.borrow().clone();
    let registrations_before = coordinator.settings().registrations().to_vec();
    let mut candidate = original.clone();
    candidate
        .monitors
        .get_mut(&monitor_id("ONE"))
        .expect("configured monitor")
        .alias = Some(monitor_id("TWO").as_str().to_ascii_lowercase());

    let error = coordinator
        .save(candidate)
        .expect_err("a connected stable ID cannot be used as an alias");

    assert!(matches!(
        error,
        SettingsSaveError::Validation(message)
            if message.contains("alias matches a connected monitor ID")
    ));
    assert!(
        harness.log.borrow().is_empty(),
        "no storage, worker, or hotkey side effect"
    );
    assert!(harness.storage.borrow().saved.is_empty());
    assert_eq!(coordinator.settings().active_config(), Some(&original));
    assert_eq!(coordinator.settings().registrations(), registrations_before);
    assert_eq!(harness.commands.borrow().as_slice(), commands_before);
    assert_eq!(
        harness.hotkeys.borrow().active,
        BTreeSet::from([binding(USB_C, "Ctrl+Alt+1")])
    );
}

#[test]
fn save_persists_then_reloads_the_worker_then_replaces_registrations_and_conflicts_keep_the_file() {
    let harness = Harness::new(Ok(Config::default()));
    let mut coordinator = harness.coordinator();
    harness.connect(&mut coordinator, &["ONE"]);
    harness.log.borrow_mut().clear();
    harness
        .hotkeys
        .borrow_mut()
        .conflicts
        .insert(shortcut("Ctrl+Alt+2"));
    let candidate = configured("desk", &[(USB_C, "Ctrl+Alt+1"), (HDMI_1, "Ctrl+Alt+2")]);

    let update = coordinator
        .save(candidate.clone())
        .expect("a registration conflict does not fail the save");

    assert_eq!(
        harness.log.borrow().as_slice(),
        &[
            Event::Save(candidate.clone()),
            Event::Reload(candidate.clone()),
            Event::ClearHotkeys,
            Event::Register(binding(HDMI_1, "Ctrl+Alt+2")),
            Event::Register(binding(USB_C, "Ctrl+Alt+1")),
        ]
    );
    let expected = vec![
        registration(
            HDMI_1,
            "Ctrl+Alt+2",
            RegistrationState::Failed("synthetic registration conflict".to_owned()),
        ),
        registration(USB_C, "Ctrl+Alt+1", RegistrationState::Active),
    ];
    assert_eq!(update.registrations, expected);
    assert_eq!(coordinator.settings().registrations(), expected);
    assert_eq!(harness.storage.borrow().saved, vec![candidate.clone()]);
    assert_eq!(coordinator.settings().active_config(), Some(&candidate));
}

#[test]
fn opening_keeps_cached_structure_with_cleared_markers_and_schedules_one_generation() {
    let harness = Harness::new(Ok(Config::default()));
    let mut coordinator = harness.coordinator();
    assert!(matches!(
        harness.commands.borrow().as_slice(),
        [WorkerCommand::Refresh { generation: 1, .. }]
    ));
    harness.events.borrow_mut().extend([
        WorkerEvent::Structure {
            generation: 1,
            monitors: vec![summary("ONE")],
        },
        WorkerEvent::InputRead {
            generation: 1,
            operation: 1,
            monitor_id: monitor_id("ONE"),
            result: Ok(DISPLAYPORT),
        },
    ]);
    assert!(coordinator.drain_worker_events());

    coordinator.open_popup().expect("open popup");

    let popup = coordinator.popup();
    assert_eq!(popup.generation(), 2);
    assert_eq!(popup.monitors().len(), 1);
    assert_eq!(popup.monitors()[0].current_input, None);
    assert!(matches!(
        harness.commands.borrow().last(),
        Some(WorkerCommand::Refresh { generation: 2, operations })
            if operations.get(&monitor_id("ONE")) == Some(&2)
    ));
}

#[test]
fn worker_events_change_state_only_for_the_matching_generation_and_operation() {
    let harness = Harness::new(Ok(Config::default()));
    let mut coordinator = harness.coordinator();
    harness.connect(&mut coordinator, &["ONE"]);
    coordinator.open_popup().unwrap();

    harness.events.borrow_mut().extend([
        WorkerEvent::InputRead {
            generation: 1,
            operation: 1,
            monitor_id: monitor_id("ONE"),
            result: Ok(USB_C),
        },
        WorkerEvent::InputRead {
            generation: 2,
            operation: 1,
            monitor_id: monitor_id("ONE"),
            result: Ok(USB_C),
        },
    ]);
    assert!(!coordinator.drain_worker_events());

    harness
        .events
        .borrow_mut()
        .push_back(WorkerEvent::InputRead {
            generation: 2,
            operation: 2,
            monitor_id: monitor_id("ONE"),
            result: Ok(DISPLAYPORT),
        });
    assert!(coordinator.drain_worker_events());
    assert_eq!(
        coordinator.popup().monitors()[0].current_input,
        Some(DISPLAYPORT)
    );
}

#[test]
fn set_input_targets_a_stable_id_and_applies_the_matching_read_back() {
    let harness = Harness::new(Ok(Config::default()));
    let mut coordinator = harness.coordinator();
    harness.connect(&mut coordinator, &["ONE"]);
    coordinator.open_popup().unwrap();

    coordinator
        .set_input(monitor_id("ONE"), USB_C.name())
        .expect("set input");
    assert_eq!(coordinator.popup().monitors()[0].current_input, None);
    let (generation, operation) = match harness.commands.borrow().last().unwrap() {
        WorkerCommand::SetInput {
            generation,
            operation,
            monitor_id: target,
            input,
        } if target == &monitor_id("ONE") && *input == USB_C.name() => (*generation, *operation),
        command => panic!("unexpected command: {command:?}"),
    };

    harness
        .events
        .borrow_mut()
        .push_back(WorkerEvent::SetReadBack {
            generation,
            operation,
            monitor_id: monitor_id("ONE"),
            result: Ok(USB_C),
        });
    assert!(coordinator.drain_worker_events());
    assert_eq!(coordinator.popup().monitors()[0].current_input, Some(USB_C));
}

#[test]
fn shutdown_stops_the_worker() {
    let harness = Harness::new(Ok(Config::default()));
    let coordinator = harness.coordinator();

    coordinator.shutdown();

    assert!(*harness.worker_shutdown.borrow());
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    Save(Config),
    Reload(Config),
    ClearHotkeys,
    Register(ShortcutBinding),
}

type TestCoordinator = Coordinator<FakeStorage, FakeWorker, FakeHotkeys, FakeStartup>;

struct Harness {
    log: Rc<RefCell<Vec<Event>>>,
    storage: Rc<RefCell<FakeStorageState>>,
    hotkeys: Rc<RefCell<FakeHotkeyState>>,
    commands: Rc<RefCell<Vec<WorkerCommand>>>,
    events: Rc<RefCell<VecDeque<WorkerEvent>>>,
    worker_shutdown: Rc<RefCell<bool>>,
}

impl Harness {
    fn new(load: Result<Config, String>) -> Self {
        Self {
            log: Rc::new(RefCell::new(Vec::new())),
            storage: Rc::new(RefCell::new(FakeStorageState {
                load,
                saved: Vec::new(),
            })),
            hotkeys: Rc::new(RefCell::new(FakeHotkeyState::default())),
            commands: Rc::new(RefCell::new(Vec::new())),
            events: Rc::new(RefCell::new(VecDeque::new())),
            worker_shutdown: Rc::new(RefCell::new(false)),
        }
    }

    fn coordinator(&self) -> TestCoordinator {
        Coordinator::new(
            FakeStorage {
                state: Rc::clone(&self.storage),
                log: Rc::clone(&self.log),
            },
            FakeWorker {
                commands: Rc::clone(&self.commands),
                events: Rc::clone(&self.events),
                shutdown: Rc::clone(&self.worker_shutdown),
                log: Rc::clone(&self.log),
            },
            FakeHotkeys {
                state: Rc::clone(&self.hotkeys),
                log: Rc::clone(&self.log),
            },
            FakeStartup,
        )
        .expect("coordinator")
    }

    fn connect(&self, coordinator: &mut TestCoordinator, serials: &[&str]) {
        self.events.borrow_mut().push_back(WorkerEvent::Structure {
            generation: coordinator.popup().generation(),
            monitors: serials.iter().map(|serial| summary(serial)).collect(),
        });
        assert!(coordinator.drain_worker_events());
    }
}

struct FakeStorageState {
    load: Result<Config, String>,
    saved: Vec<Config>,
}

struct FakeStorage {
    state: Rc<RefCell<FakeStorageState>>,
    log: Rc<RefCell<Vec<Event>>>,
}

impl SettingsStorage for FakeStorage {
    fn load(&mut self) -> Result<Config, String> {
        self.state.borrow().load.clone()
    }

    fn save(&mut self, config: &Config) -> Result<(), String> {
        self.log.borrow_mut().push(Event::Save(config.clone()));
        self.state.borrow_mut().saved.push(config.clone());
        Ok(())
    }

    fn backup_path(&self) -> std::path::PathBuf {
        "synthetic.bak".into()
    }

    fn back_up(&mut self) -> Result<(), String> {
        Ok(())
    }
}

struct FakeWorkerTarget {
    log: Rc<RefCell<Vec<Event>>>,
}

impl WorkerTarget for FakeWorkerTarget {
    fn reload_config(&mut self, config: Config) -> Result<(), String> {
        self.log.borrow_mut().push(Event::Reload(config));
        Ok(())
    }
}

struct FakeWorker {
    commands: Rc<RefCell<Vec<WorkerCommand>>>,
    events: Rc<RefCell<VecDeque<WorkerEvent>>>,
    shutdown: Rc<RefCell<bool>>,
    log: Rc<RefCell<Vec<Event>>>,
}

impl CoordinatorWorker for FakeWorker {
    type Target = FakeWorkerTarget;

    fn command_target(&self) -> Self::Target {
        FakeWorkerTarget {
            log: Rc::clone(&self.log),
        }
    }

    fn send(&self, command: WorkerCommand) -> Result<(), String> {
        self.commands.borrow_mut().push(command);
        Ok(())
    }

    fn try_recv(&self) -> Option<WorkerEvent> {
        self.events.borrow_mut().pop_front()
    }

    fn shutdown(&mut self) {
        *self.shutdown.borrow_mut() = true;
    }
}

#[derive(Default)]
struct FakeHotkeyState {
    active: BTreeSet<ShortcutBinding>,
    conflicts: BTreeSet<Shortcut>,
}

struct FakeHotkeys {
    state: Rc<RefCell<FakeHotkeyState>>,
    log: Rc<RefCell<Vec<Event>>>,
}

impl HotkeyRegistrar for FakeHotkeys {
    fn clear(&mut self) {
        self.log.borrow_mut().push(Event::ClearHotkeys);
        self.state.borrow_mut().active.clear();
    }

    fn register(&mut self, binding: &ShortcutBinding) -> Result<(), String> {
        self.log.borrow_mut().push(Event::Register(binding.clone()));
        if self.state.borrow().conflicts.contains(&binding.shortcut) {
            return Err("synthetic registration conflict".to_owned());
        }
        self.state.borrow_mut().active.insert(binding.clone());
        Ok(())
    }
}

struct FakeStartup;

impl StartupTarget for FakeStartup {
    fn state(&self) -> Result<StartupState, String> {
        Ok(StartupState::Disabled)
    }

    fn enable(&mut self) -> Result<StartupState, String> {
        Ok(StartupState::Enabled)
    }

    fn disable(&mut self) -> Result<StartupState, String> {
        Ok(StartupState::Disabled)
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

fn registration(input: Input, value: &str, state: RegistrationState) -> ShortcutRegistration {
    ShortcutRegistration {
        binding: binding(input, value),
        state,
    }
}

fn binding(input: Input, value: &str) -> ShortcutBinding {
    ShortcutBinding {
        monitor_id: monitor_id("ONE"),
        input: input.name(),
        shortcut: shortcut(value),
    }
}

fn shortcut(value: &str) -> Shortcut {
    value.parse().expect("synthetic shortcut")
}

fn summary(serial: &str) -> MonitorSummary {
    let identity = identity(serial);
    MonitorSummary {
        id: MonitorId::from_identity(&identity),
        identity,
        description: "Synthetic panel".to_owned(),
        source_name: "SYNTHETIC".to_owned(),
        target_name: Some("Synthetic target".to_owned()),
        alias: None,
        inputs: vec![USB_C, DISPLAYPORT, HDMI_1],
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

const USB_C: Input = Input::named(0x1a, "usb-c", "USB-C");
const DISPLAYPORT: Input = Input::standard(0x0f);
const HDMI_1: Input = Input::standard(0x11);
