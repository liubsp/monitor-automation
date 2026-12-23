//! Synthetic monitors and settings, and the fakes around the coordinator,
//! shared by the tray tests.

use cpui_test::{Harness, Role};
use monitor_automation::{
    app::{MonitorSummary, Problem},
    config::{Config, MonitorConfig},
    identity::{MonitorId, MonitorIdentity},
    input::Input,
    monitor::NoHandle,
    profile::ProfilesFileError,
    protection::{
        App, AppId, Protection,
        guard::{Session, Shade, System},
        policy::Holder,
        protector::{Protector, Timer},
    },
    shortcut::Shortcut,
    tray::{
        coordinator::{Coordinator, CoordinatorWorker},
        geometry::Rect,
        popup_state::PopupState,
        runtime::HotkeyBindings,
        settings_controller::{
            HotkeyRegistrar, RegistrationState, SettingsController, SettingsStorage,
            ShortcutBinding, ShortcutRegistration, WorkerTarget,
        },
        startup::{StartupState, StartupTarget},
        ui::theme::{Accent, Look},
        worker::{WorkerCommand, WorkerEvent},
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

pub const DISPLAYPORT: Input = Input::standard(0x0f);
pub const HDMI_1: Input = Input::standard(0x11);
pub const HDMI_2: Input = Input::standard(0x12);

/// A backup path as long as a real one. On Windows it has nowhere to break a
/// line.
pub const BACKUP: &str = if cfg!(windows) {
    r"C:\Users\someone\AppData\Roaming\monitor-automation\config\config.ron.bak"
} else {
    "/Users/someone/Library/Application Support/monitor-automation/config.ron.bak"
};
pub const PROFILES: &str = if cfg!(windows) {
    r"C:\Users\someone\AppData\Roaming\monitor-automation\config\profiles.ron"
} else {
    "/Users/someone/Library/Application Support/monitor-automation/profiles.ron"
};

/// The look of the system the tests run on.
pub fn look() -> Look {
    if cfg!(target_os = "macos") {
        Look::macos(Accent::MACOS_DEFAULT)
    } else {
        Look::windows_11(Accent::WINDOWS_DEFAULT)
    }
}

/// A vendor input, named the way a monitor profile names it.
pub fn usb_c() -> Input {
    Input::with_name(
        0x1a,
        "usb-c".parse().expect("synthetic input name"),
        "USB-C".to_owned(),
    )
}

pub fn identity(serial: &str) -> MonitorIdentity {
    MonitorIdentity {
        manufacturer_id: "TST".to_owned(),
        product_code: 0x1234,
        model_name: Some(format!("Panel {serial}")),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    }
}

pub fn monitor_id(serial: &str) -> MonitorId {
    MonitorId::from_identity(&identity(serial))
}

/// A monitor offering USB-C, DisplayPort 1, and HDMI 1.
pub fn summary(serial: &str) -> MonitorSummary {
    let identity = identity(serial);
    MonitorSummary {
        id: MonitorId::from_identity(&identity),
        identity,
        description: "Synthetic panel".to_owned(),
        source_name: Some("SYNTHETIC".to_owned()),
        target_name: None,
        alias: None,
        inputs: vec![usb_c(), DISPLAYPORT, HDMI_1],
        input_error: None,
        no_ddc: None,
    }
}

/// A display that is connected but not part of the desktop.
pub fn not_in_use(serial: &str) -> MonitorSummary {
    MonitorSummary {
        source_name: None,
        inputs: Vec::new(),
        no_ddc: Some(NoHandle::NotInUse),
        ..summary(serial)
    }
}

pub fn shortcut(value: &str) -> Shortcut {
    value.parse().expect("synthetic shortcut")
}

/// Settings for one monitor.
pub fn configured(serial: &str, alias: Option<&str>, shortcuts: &[(Input, &str)]) -> Config {
    Config {
        monitors: BTreeMap::from([(monitor_id(serial), monitor_config(alias, shortcuts))]),
        ..Config::default()
    }
}

pub fn monitor_config(alias: Option<&str>, shortcuts: &[(Input, &str)]) -> MonitorConfig {
    MonitorConfig {
        alias: alias.map(str::to_owned),
        shortcuts: shortcuts
            .iter()
            .map(|(input, value)| (input.name(), shortcut(value)))
            .collect(),
    }
}

/// A shortcut for an input of monitor `ONE`.
pub fn binding(input: Input, value: &str) -> ShortcutBinding {
    ShortcutBinding {
        monitor_id: monitor_id("ONE"),
        input: input.name(),
        shortcut: shortcut(value),
    }
}

pub fn registration(input: Input, value: &str, state: RegistrationState) -> ShortcutRegistration {
    ShortcutRegistration {
        binding: binding(input, value),
        state,
    }
}

/// The generation a refresh command starts.
pub fn generation(command: &WorkerCommand) -> u64 {
    match command {
        WorkerCommand::Refresh { generation, .. } => *generation,
        command => panic!("expected a refresh, got {command:?}"),
    }
}

/// The input read from the monitor `serial` during a refresh.
pub fn input_read(
    generation: u64,
    operation: u64,
    serial: &str,
    result: Result<Input, Problem>,
) -> WorkerEvent {
    WorkerEvent::InputRead {
        generation,
        operation,
        monitor_id: monitor_id(serial),
        result,
    }
}

/// The input the monitor `serial` reports after a switch.
pub fn set_read_back(
    generation: u64,
    operation: u64,
    serial: &str,
    result: Result<Input, Problem>,
) -> WorkerEvent {
    WorkerEvent::SetReadBack {
        generation,
        operation,
        monitor_id: monitor_id(serial),
        result,
    }
}

/// The popup after one opening whose structure arrived.
pub fn connected(monitors: Vec<MonitorSummary>) -> PopupState {
    let mut state = PopupState::default();
    let generation = generation(&state.open());
    state.apply(WorkerEvent::Structure {
        generation,
        monitors,
    });
    state
}

pub fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

/// Whether a label shown says `text`, maybe among more.
pub fn label_containing<A: cpui::App>(harness: &Harness<A>, text: &str) -> bool {
    harness
        .all(Role::Label)
        .iter()
        .any(|label| label.name().is_some_and(|name| name.contains(text)))
}

/// What the fakes did, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Load,
    Save(Config),
    Reload(Config),
    ClearHotkeys,
    Register(ShortcutBinding),
    IconRemoved,
    WorkerStopped,
    WindowDestroyed,
}

pub struct StorageState {
    pub load: Result<Config, String>,
    pub saved: Vec<Config>,
    pub save_error: Option<String>,
    pub backup_path: PathBuf,
    pub backups: usize,
}

#[derive(Default)]
pub struct HotkeyState {
    pub active: BTreeSet<ShortcutBinding>,
    pub conflicts: BTreeSet<Shortcut>,
}

pub struct StartupFake {
    pub state: StartupState,
    pub fail: Option<String>,
}

/// The coordinator's surroundings, shared with the test.
pub struct World {
    pub log: Rc<RefCell<Vec<Event>>>,
    pub storage: Rc<RefCell<StorageState>>,
    pub hotkeys: Rc<RefCell<HotkeyState>>,
    pub startup: Rc<RefCell<StartupFake>>,
    /// The settings each worker reload received.
    pub reloads: Rc<RefCell<Vec<Config>>>,
    /// Why worker reloads fail, while they do.
    pub reload_error: Rc<RefCell<Option<String>>>,
    pub commands: Rc<RefCell<Vec<WorkerCommand>>>,
    /// Worker events waiting for the coordinator.
    pub events: Rc<RefCell<VecDeque<WorkerEvent>>>,
    pub guarded: Guarded,
}

pub type TestController<Storage = FakeStorage> =
    SettingsController<Storage, FakeWorkerTarget, FakeHotkeys>;
pub type TestCoordinator = Coordinator<FakeStorage, FakeWorker, FakeHotkeys, FakeStartup>;

impl World {
    /// A world whose settings file loads as `load`.
    pub fn new(load: Result<Config, String>) -> Self {
        Self {
            log: Rc::default(),
            storage: Rc::new(RefCell::new(StorageState {
                load,
                saved: Vec::new(),
                save_error: None,
                backup_path: BACKUP.into(),
                backups: 0,
            })),
            hotkeys: Rc::default(),
            startup: Rc::new(RefCell::new(StartupFake {
                state: StartupState::Disabled,
                fail: None,
            })),
            reloads: Rc::default(),
            reload_error: Rc::default(),
            commands: Rc::default(),
            events: Rc::default(),
            guarded: Guarded::default(),
        }
    }

    pub fn storage(&self) -> FakeStorage {
        FakeStorage {
            state: Rc::clone(&self.storage),
            log: Rc::clone(&self.log),
        }
    }

    pub fn worker(&self) -> FakeWorker {
        FakeWorker {
            reloads: Rc::clone(&self.reloads),
            reload_error: Rc::clone(&self.reload_error),
            log: Rc::clone(&self.log),
            commands: Rc::clone(&self.commands),
            events: Rc::clone(&self.events),
        }
    }

    pub fn target(&self) -> FakeWorkerTarget {
        FakeWorkerTarget {
            reloads: Rc::clone(&self.reloads),
            error: Rc::clone(&self.reload_error),
            log: Rc::clone(&self.log),
        }
    }

    pub fn hotkeys(&self) -> FakeHotkeys {
        FakeHotkeys {
            state: Rc::clone(&self.hotkeys),
            log: Rc::clone(&self.log),
        }
    }

    pub fn startup(&self) -> FakeStartup {
        FakeStartup(Rc::clone(&self.startup))
    }

    pub fn controller(&self) -> TestController {
        self.controller_over(self.storage())
    }

    pub fn controller_over<Storage: SettingsStorage>(
        &self,
        storage: Storage,
    ) -> TestController<Storage> {
        SettingsController::load(storage, self.target(), self.hotkeys())
    }

    pub fn coordinator(&self) -> TestCoordinator {
        self.coordinator_with(None)
    }

    pub fn coordinator_with(&self, profile_error: Option<ProfilesFileError>) -> TestCoordinator {
        Coordinator::new(
            self.storage(),
            self.worker(),
            self.hotkeys(),
            self.startup(),
            profile_error,
            self.guarded.protector(),
        )
        .expect("coordinator")
    }

    /// The settings saved last.
    pub fn saved(&self) -> Config {
        let storage = self.storage.borrow();
        storage.saved.last().expect("a save").clone()
    }

    /// The generations of the refreshes sent to the worker.
    pub fn refreshes(&self) -> Vec<u64> {
        self.commands
            .borrow()
            .iter()
            .filter(|command| matches!(command, WorkerCommand::Refresh { .. }))
            .map(generation)
            .collect()
    }

    /// The generation of the latest refresh.
    pub fn generation(&self) -> u64 {
        *self.refreshes().last().expect("a refresh was sent")
    }

    /// Reports `serials` as the connected monitors of the latest refresh.
    pub fn connect<Storage, Worker, Registrar, Startup>(
        &self,
        coordinator: &mut Coordinator<Storage, Worker, Registrar, Startup>,
        serials: &[&str],
    ) where
        Storage: SettingsStorage,
        Worker: CoordinatorWorker,
        Registrar: HotkeyRegistrar,
        Startup: StartupTarget,
    {
        self.connect_monitors(
            coordinator,
            serials.iter().map(|serial| summary(serial)).collect(),
        );
    }

    pub fn connect_monitors<Storage, Worker, Registrar, Startup>(
        &self,
        coordinator: &mut Coordinator<Storage, Worker, Registrar, Startup>,
        monitors: Vec<MonitorSummary>,
    ) where
        Storage: SettingsStorage,
        Worker: CoordinatorWorker,
        Registrar: HotkeyRegistrar,
        Startup: StartupTarget,
    {
        self.events.borrow_mut().push_back(WorkerEvent::Structure {
            generation: self.generation(),
            monitors,
        });
        assert!(coordinator.drain_worker_events());
    }
}

pub struct FakeStorage {
    state: Rc<RefCell<StorageState>>,
    log: Rc<RefCell<Vec<Event>>>,
}

impl SettingsStorage for FakeStorage {
    fn load(&mut self) -> Result<Config, String> {
        self.log.borrow_mut().push(Event::Load);
        self.state.borrow().load.clone()
    }

    fn save(&mut self, config: &Config) -> Result<(), String> {
        self.log.borrow_mut().push(Event::Save(config.clone()));
        let mut state = self.state.borrow_mut();
        if let Some(error) = state.save_error.clone() {
            return Err(error);
        }
        state.saved.push(config.clone());
        state.load = Ok(config.clone());
        Ok(())
    }

    fn backup_path(&self) -> PathBuf {
        self.state.borrow().backup_path.clone()
    }

    fn back_up(&mut self) -> Result<(), String> {
        self.state.borrow_mut().backups += 1;
        Ok(())
    }
}

pub struct FakeWorkerTarget {
    reloads: Rc<RefCell<Vec<Config>>>,
    error: Rc<RefCell<Option<String>>>,
    log: Rc<RefCell<Vec<Event>>>,
}

impl WorkerTarget for FakeWorkerTarget {
    fn reload_config(&mut self, config: Config) -> Result<(), String> {
        self.log.borrow_mut().push(Event::Reload(config.clone()));
        if let Some(error) = self.error.borrow().clone() {
            return Err(error);
        }
        self.reloads.borrow_mut().push(config);
        Ok(())
    }
}

pub struct FakeWorker {
    reloads: Rc<RefCell<Vec<Config>>>,
    reload_error: Rc<RefCell<Option<String>>>,
    log: Rc<RefCell<Vec<Event>>>,
    commands: Rc<RefCell<Vec<WorkerCommand>>>,
    events: Rc<RefCell<VecDeque<WorkerEvent>>>,
}

impl CoordinatorWorker for FakeWorker {
    type Target = FakeWorkerTarget;

    fn command_target(&self) -> Self::Target {
        FakeWorkerTarget {
            reloads: Rc::clone(&self.reloads),
            error: Rc::clone(&self.reload_error),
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
        self.log.borrow_mut().push(Event::WorkerStopped);
    }
}

#[derive(Clone)]
pub struct FakeHotkeys {
    state: Rc<RefCell<HotkeyState>>,
    log: Rc<RefCell<Vec<Event>>>,
}

impl HotkeyRegistrar for FakeHotkeys {
    fn clear(&mut self) {
        self.log.borrow_mut().push(Event::ClearHotkeys);
        self.state.borrow_mut().active.clear();
    }

    fn register(&mut self, binding: &ShortcutBinding) -> Result<(), String> {
        self.log.borrow_mut().push(Event::Register(binding.clone()));
        let mut state = self.state.borrow_mut();
        if state.conflicts.contains(&binding.shortcut) {
            return Err("synthetic registration conflict".to_owned());
        }
        state.active.insert(binding.clone());
        Ok(())
    }
}

/// Native IDs count the active shortcuts from 1.
impl HotkeyBindings for FakeHotkeys {
    fn binding(&self, native_id: usize) -> Option<ShortcutBinding> {
        let state = self.state.borrow();
        state.active.iter().nth(native_id.checked_sub(1)?).cloned()
    }
}

pub struct FakeStartup(Rc<RefCell<StartupFake>>);

impl FakeStartup {
    fn change(&mut self, to: StartupState) -> Result<StartupState, String> {
        let mut fake = self.0.borrow_mut();
        if let Some(error) = &fake.fail {
            return Err(error.clone());
        }
        fake.state = to;
        Ok(to)
    }
}

impl StartupTarget for FakeStartup {
    fn state(&self) -> Result<StartupState, String> {
        Ok(self.0.borrow().state)
    }

    fn enable(&mut self) -> Result<StartupState, String> {
        self.change(StartupState::Enabled)
    }

    fn disable(&mut self) -> Result<StartupState, String> {
        self.change(StartupState::Disabled)
    }
}

type Tick = Box<dyn Fn()>;

/// The computer as OLED protection sees it, shared with the test.
#[derive(Clone, Default)]
pub struct Guarded {
    pub idle: Rc<Cell<Duration>>,
    pub holders: Rc<RefCell<Vec<Holder>>>,
    /// How black the screen is, while it is covered.
    pub cover: Rc<Cell<Option<f32>>>,
    pub kept_awake: Rc<Cell<bool>>,
    timer: Rc<RefCell<Option<Tick>>>,
}

impl Guarded {
    pub fn protector(&self) -> Rc<Protector> {
        Protector::start(
            Box::new(self.clone()),
            Box::new(|_| {}),
            || vec![app("Player"), app("Viewer")],
            |tick| {
                *self.timer.borrow_mut() = Some(tick);
                NoTimer
            },
        )
    }

    /// Runs what the timer does when it is due.
    pub fn tick(&self) {
        self.timer.borrow().as_ref().expect("a protector")();
    }

    /// Whether the screen darkens once nobody has used the computer for an
    /// hour.
    pub fn darkens_unused(&self) -> bool {
        self.idle.set(Duration::from_secs(60 * 60));
        self.tick();
        self.cover.get().is_some()
    }
}

/// An app whose identifier is its name in lower case.
pub fn app(name: &str) -> App {
    App {
        id: AppId::new(name.to_lowercase()),
        name: name.to_owned(),
    }
}

struct NoTimer;

impl Timer for NoTimer {
    fn set(&self, _: Duration) {}
}

impl System for Guarded {
    fn idle(&mut self) -> Duration {
        self.idle.get()
    }

    fn holders(&mut self, _: &Protection) -> Vec<Holder> {
        self.holders.borrow().clone()
    }

    fn session(&self) -> Session {
        Session::InUse
    }

    fn displays_asleep(&self) -> bool {
        false
    }

    fn displays(&mut self) -> Vec<String> {
        vec!["SYNTHETIC".to_owned()]
    }

    fn shade(&mut self, shades: &[Shade], _: bool) {
        self.cover.set(shades.first().map(|shade| shade.opacity));
    }

    fn turn_off(&mut self) {}

    fn keep_awake(&mut self, awake: bool) {
        self.kept_awake.set(awake);
    }
}
