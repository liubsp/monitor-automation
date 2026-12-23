//! The platform-neutral half of the tray process: the queue of plain events
//! the native callbacks fill, and the runtime that drains them into the
//! coordinator and owns the native resources.

use crate::{
    backend,
    config::{Config, ConfigStore},
    profile::ProfileRegistry,
    protection::{
        guard::System,
        protector::{Protector, RunningApps, Timer},
    },
    tray::{
        coordinator::{Coordinator, CoordinatorWorker},
        geometry::{Point, Rect},
        popup_policy::Trigger,
        settings_controller::{HotkeyRegistrar, SettingsStorage, ShortcutBinding},
        startup::StartupTarget,
        worker::{Worker, panic_text},
    },
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    fs::OpenOptions,
    io::Write,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

const LOG_VARIABLE: &str = "MONITOR_AUTOMATION_TRAY_LOG";

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// The system's accent color for light and for dark surfaces, as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccentShades {
    pub light: u32,
    pub dark: u32,
}

/// A tray activation: the point the system sent with it, or the mouse is at,
/// and what triggered it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activation {
    pub point: Point,
    pub trigger: Trigger,
}

/// A plain event queued by the native callbacks for `App::update`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeEvent {
    Activate(Activation),
    Hotkey(usize),
    /// Explorer started again, and its icons are gone.
    TaskbarCreated,
    /// The app was launched again while running.
    Reopen,
    /// A system setting changed, such as the theme or the accent color.
    SettingsChanged,
    /// A display was added, removed, or changed mode, as when a monitor
    /// switches away from this computer's input and back.
    DisplaysChanged,
    Exit,
    Fatal(String),
}

/// Events from the native callbacks to `App::update`, on the one UI thread.
///
/// Every borrow ends inside `push` or `pop`, so a system call that re-enters
/// a callback can always queue.
#[derive(Clone)]
pub struct EventQueue {
    events: Rc<RefCell<VecDeque<NativeEvent>>>,
    wake: Rc<dyn Fn()>,
}

impl EventQueue {
    pub fn new(wake: impl Fn() + 'static) -> Self {
        Self {
            events: Rc::new(RefCell::new(VecDeque::new())),
            wake: Rc::new(wake),
        }
    }

    pub fn push(&self, event: NativeEvent) {
        self.events.borrow_mut().push_back(event);
        (self.wake)();
    }

    #[must_use]
    pub fn pop(&self) -> Option<NativeEvent> {
        self.events.borrow_mut().pop_front()
    }
}

/// Runs a native callback's body so that no error or panic leaves it: either
/// becomes a queued `Fatal` event and the callback returns `fallback`.
pub fn guarded<T>(queue: &EventQueue, fallback: T, body: impl FnOnce() -> Result<T, String>) -> T {
    let error = match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(value)) => return value,
        Ok(Err(error)) => error,
        Err(payload) => {
            format!("a tray callback panicked: {}", panic_text(&*payload))
        }
    };
    queue.push(NativeEvent::Fatal(error));
    fallback
}

pub trait TrayIcon {
    /// Shows the icon, replacing any copy the shell still holds.
    fn restore(&mut self) -> Result<(), String>;
    /// Reloads the image for the current taskbar theme.
    fn refresh(&mut self);
    /// Where the shell shows the icon, if it says.
    fn rect(&self) -> Option<Rect>;
    fn remove(&mut self);
}

pub trait HotkeyBindings: HotkeyRegistrar + Clone {
    fn binding(&self, native_id: usize) -> Option<ShortcutBinding>;
}

/// What the presentation must do after a drain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeRequest {
    /// A tray activation, with where the icon was when it was handled.
    Activate {
        activation: Activation,
        icon: Option<Rect>,
    },
    /// The app was launched again: the popup shows, by the icon if the shell
    /// says where it is.
    Reopen {
        icon: Option<Rect>,
    },
    /// A system setting changed; the look may follow it.
    SettingsChanged,
    /// The displays changed: a shown popup or Settings lists the monitors again
    /// and draws anew, since frames drawn while its display was gone never
    /// showed.
    DisplaysChanged,
    Exit,
    Fatal(String),
}

/// Owns the native resources and the coordinator, and tears them down in
/// Exit order: hotkeys, tray icon, worker, then the event source.
pub struct Runtime<Icon, Source, Storage, Worker, Registrar, Startup>
where
    Icon: TrayIcon,
    Storage: SettingsStorage,
    Worker: CoordinatorWorker,
    Registrar: HotkeyBindings,
    Startup: StartupTarget,
{
    queue: EventQueue,
    log: Log,
    hotkeys: Option<Registrar>,
    icon: Option<Icon>,
    coordinator: Option<Coordinator<Storage, Worker, Registrar, Startup>>,
    source: Option<Source>,
}

impl<Icon, Source, Storage, Worker, Registrar, Startup>
    Runtime<Icon, Source, Storage, Worker, Registrar, Startup>
where
    Icon: TrayIcon,
    Storage: SettingsStorage,
    Worker: CoordinatorWorker,
    Registrar: HotkeyBindings,
    Startup: StartupTarget,
{
    /// Adds the tray icon; a failure leaves the runtime running without one
    /// until the next `TaskbarCreated`.
    pub fn new(
        queue: EventQueue,
        log: Log,
        source: Source,
        icon: Icon,
        hotkeys: Registrar,
        coordinator: Coordinator<Storage, Worker, Registrar, Startup>,
    ) -> Self {
        let mut runtime = Self {
            queue,
            log,
            hotkeys: Some(hotkeys),
            icon: Some(icon),
            coordinator: Some(coordinator),
            source: Some(source),
        };
        runtime.restore_icon();
        runtime
    }

    /// The hidden window the native events come from.
    #[cfg(windows)]
    pub(crate) fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    #[must_use]
    pub fn coordinator(&self) -> &Coordinator<Storage, Worker, Registrar, Startup> {
        self.coordinator
            .as_ref()
            .expect("coordinator lives until exit")
    }

    pub fn coordinator_mut(&mut self) -> &mut Coordinator<Storage, Worker, Registrar, Startup> {
        self.coordinator
            .as_mut()
            .expect("coordinator lives until exit")
    }

    /// Queues what a second launch asks for, where the system itself tells
    /// the running app of it.
    pub fn reopen(&self) {
        self.queue.push(NativeEvent::Reopen);
    }

    /// Handles every queued event, including those queued while handling,
    /// then applies pending worker results.
    pub fn drain(&mut self) -> Vec<RuntimeRequest> {
        let mut requests = Vec::new();
        while let Some(event) = self.queue.pop() {
            match event {
                NativeEvent::Activate(activation) => requests.push(RuntimeRequest::Activate {
                    activation,
                    icon: self.icon.as_ref().and_then(TrayIcon::rect),
                }),
                NativeEvent::Hotkey(native_id) => {
                    if let Err(error) = self.hotkey(native_id) {
                        requests.push(RuntimeRequest::Fatal(error));
                    }
                }
                NativeEvent::TaskbarCreated => self.restore_icon(),
                NativeEvent::Reopen => {
                    // The icon may have failed to show, as at sign-in, leaving
                    // no way to the popup but launching the app again.
                    self.restore_icon();
                    requests.push(RuntimeRequest::Reopen {
                        icon: self.icon.as_ref().and_then(TrayIcon::rect),
                    });
                }
                NativeEvent::SettingsChanged => {
                    if let Some(icon) = self.icon.as_mut() {
                        icon.refresh();
                    }
                    requests.push(RuntimeRequest::SettingsChanged);
                }
                NativeEvent::DisplaysChanged => {
                    if let Err(error) = self.coordinator_mut().follow_displays() {
                        requests.push(RuntimeRequest::Fatal(error));
                    }
                    requests.push(RuntimeRequest::DisplaysChanged);
                }
                NativeEvent::Exit => requests.push(RuntimeRequest::Exit),
                NativeEvent::Fatal(error) => requests.push(RuntimeRequest::Fatal(error)),
            }
        }
        self.coordinator_mut().drain_worker_events();
        requests
    }

    fn hotkey(&mut self, native_id: usize) -> Result<(), String> {
        let binding = self
            .hotkeys
            .as_ref()
            .and_then(|hotkeys| hotkeys.binding(native_id));
        let Some(binding) = binding else {
            (self.log)(&format!("hotkey {native_id} has no binding"));
            return Ok(());
        };
        (self.log)(&format!("hotkey {native_id} -> {:?}", binding.input));
        self.coordinator_mut()
            .set_input(binding.monitor_id, binding.input)
    }

    fn restore_icon(&mut self) {
        let Some(icon) = self.icon.as_mut() else {
            return;
        };
        match icon.restore() {
            Ok(()) => (self.log)("tray icon shown"),
            Err(error) => (self.log)(&format!("tray icon unavailable: {error}")),
        }
    }
}

impl<Icon, Source, Storage, Worker, Registrar, Startup> Drop
    for Runtime<Icon, Source, Storage, Worker, Registrar, Startup>
where
    Icon: TrayIcon,
    Storage: SettingsStorage,
    Worker: CoordinatorWorker,
    Registrar: HotkeyBindings,
    Startup: StartupTarget,
{
    fn drop(&mut self) {
        if let Some(mut hotkeys) = self.hotkeys.take() {
            hotkeys.clear();
        }
        if let Some(mut icon) = self.icon.take() {
            icon.remove();
        }
        if let Some(coordinator) = self.coordinator.take() {
            coordinator.shutdown();
        }
        self.source.take();
    }
}

/// Exits for a second instance before any UI resource exists, after asking
/// the running one to show itself; otherwise runs the UI and releases the
/// instance guard only after it returns.
pub fn launch<Guard>(
    claim: impl FnOnce() -> Result<Option<Guard>, String>,
    notify_running: impl FnOnce() -> Result<(), String>,
    run_ui: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let Some(guard) = claim()? else {
        return notify_running();
    };
    let result = run_ui();
    drop(guard);
    result
}

/// Starts OLED protection on the native `system` and `timer`, off until the
/// coordinator gives it settings.
pub fn start_protector<T: Timer + 'static>(
    queue: &EventQueue,
    log: &Log,
    system: impl System + 'static,
    running: RunningApps,
    timer: fn(Box<dyn Fn()>) -> T,
) -> Rc<Protector> {
    let (queue, log) = (queue.clone(), Arc::clone(log));
    Protector::start(
        Box::new(system),
        Box::new(move |line| log(line)),
        running,
        |tick| {
            timer(Box::new(move || {
                guarded(&queue, (), || {
                    tick();
                    Ok(())
                });
            }))
        },
    )
}

/// Builds the runtime from the native parts, with the saved settings, the
/// monitor profiles, and the worker behind it. `wake` must make the UI thread
/// drain the runtime.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn assemble<Icon, Source, Registrar, Startup>(
    queue: EventQueue,
    log: Log,
    source: Source,
    icon: Icon,
    hotkeys: Registrar,
    startup: Startup,
    protector: Rc<Protector>,
    wake: impl Fn() + Send + 'static,
) -> Result<Runtime<Icon, Source, ConfigStore, Worker, Registrar, Startup>, String>
where
    Icon: TrayIcon,
    Registrar: HotkeyBindings,
    Startup: StartupTarget,
{
    let store = ConfigStore::from_environment()
        .map_err(|error| format!("failed to locate the settings file: {error}"))?;
    // shortcut: profiles load once per run, so an edit to the profiles file
    // takes a restart, as the docs say. Reloading them with the settings
    // would matter once people edit profiles often.
    let (profiles, profile_error) = ProfileRegistry::load(&store.profiles_path());
    let warn = Arc::clone(&log);
    let worker = Worker::spawn(
        Config::default(),
        profiles,
        move || backend::enumerate(&*warn),
        wake,
    );
    let coordinator = Coordinator::new(
        store,
        worker,
        hotkeys.clone(),
        startup,
        profile_error,
        protector,
    )?;
    Ok(Runtime::new(queue, log, source, icon, hotkeys, coordinator))
}

/// Appends lines to the file named by `MONITOR_AUTOMATION_TRAY_LOG`; without
/// it, logging does nothing.
#[must_use]
pub fn log_from_environment() -> Log {
    let Some(path) = std::env::var_os(LOG_VARIABLE) else {
        return Arc::new(|_: &str| {});
    };
    let started = Instant::now();
    Arc::new(move |line: &str| {
        // One write per line, so lines from the UI and worker threads don't
        // interleave in the appended file.
        let entry = format!("[{:>8} ms] {line}\n", started.elapsed().as_millis());
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = file.write_all(entry.as_bytes());
        }
    })
}
