//! The native half of the tray process: a hidden window on CPUI's UI thread
//! whose procedure turns tray, hotkey, and Explorer messages into queued plain
//! events, and the runtime that drains them into the coordinator.

use super::{
    hotkeys::{HotkeyRegistrarHandle, WindowsHotkeyApi},
    icon::{NIN_KEYSELECT, NotifyIcon, callback_point, decode_notify_callback},
    popup::double_click_time,
    startup::{Startup, WindowsRunStore, current_startup},
    wide::nul_terminated,
};
use crate::{
    backend,
    config::{Config, ConfigStore},
    profile::ProfileRegistry,
    tray::{
        coordinator::{Coordinator, CoordinatorWorker},
        geometry::{Point, Rect},
        popup_policy::Trigger,
        settings_controller::{HotkeyRegistrar, SettingsStorage, ShortcutBinding},
        startup::StartupTarget,
        worker::Worker,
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
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::NIN_SELECT,
            WindowsAndMessaging::{
                AllowSetForegroundWindow, CREATESTRUCTW, ChangeWindowMessageFilterEx,
                CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, GWLP_USERDATA,
                GetWindowLongPtrW, GetWindowThreadProcessId, MB_ICONERROR, MB_OK, MSGFLT_ALLOW,
                MessageBoxW, PostMessageW, RegisterClassW, RegisterWindowMessageW,
                SetForegroundWindow, SetWindowLongPtrW, UnregisterClassW, WINDOW_EX_STYLE,
                WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_HOTKEY,
                WM_LBUTTONDBLCLK, WM_MOUSEMOVE, WM_NCCREATE, WM_SETTINGCHANGE, WNDCLASSW,
            },
        },
    },
    core::{Error, PCWSTR},
};

pub const ICON_ID: u32 = 1;
pub const ICON_CALLBACK: u32 = WM_APP + 1;
/// Posted by a second launch: show the icon if it is missing, and the popup.
pub const REOPEN_MESSAGE: u32 = WM_APP + 2;

const WINDOW_CLASS: &str = "MonitorAutomationTrayWindow";
const WINDOW_TITLE: &str = "Monitor Automation Tray";
const TASKBAR_CREATED: &str = "TaskbarCreated";
const LOG_VARIABLE: &str = "MONITOR_AUTOMATION_TRAY_LOG";

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// A tray activation: the point the shell sent with it, in physical pixels,
/// and what triggered it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activation {
    pub point: Point,
    pub trigger: Trigger,
}

/// A plain event queued by the hidden window's procedure for `App::update`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeEvent {
    Activate(Activation),
    Hotkey(usize),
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

/// Events from the window procedure to `App::update`, on the one UI thread.
///
/// Every borrow ends inside `push` or `pop`, so a Win32 call that re-enters
/// the window procedure can always queue.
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

/// Turns the shell's tray callbacks into one activation per user action.
///
/// `NIN_SELECT`, `NIN_KEYSELECT`, and `WM_CONTEXTMENU` activate, and an
/// activation within the repeat window of the previous one is a repeat of it.
/// A double click's `WM_LBUTTONDBLCLK` always activates, as a double click,
/// and suppresses its trailing `NIN_SELECT`.
struct ActivationFilter {
    repeat: Duration,
    last: Option<Instant>,
    suppress_select_until: Option<Instant>,
}

impl ActivationFilter {
    fn accept(&mut self, event: u32, now: Instant) -> bool {
        match event {
            WM_LBUTTONDBLCLK => {
                self.suppress_select_until = Some(now + self.repeat);
                self.last = Some(now);
                true
            }
            NIN_SELECT
                if self
                    .suppress_select_until
                    .take()
                    .is_some_and(|until| now <= until) =>
            {
                false
            }
            NIN_SELECT | NIN_KEYSELECT | WM_CONTEXTMENU => {
                if self
                    .last
                    .is_some_and(|last| now.saturating_duration_since(last) <= self.repeat)
                {
                    return false;
                }
                self.last = Some(now);
                true
            }
            _ => false,
        }
    }
}

/// What the hidden window's procedure owns: it maps messages to events.
pub struct WindowState {
    queue: EventQueue,
    taskbar_created: u32,
    filter: ActivationFilter,
    log: Log,
}

impl WindowState {
    #[must_use]
    pub fn new(queue: EventQueue, taskbar_created: u32, repeat: Duration, log: Log) -> Self {
        Self {
            queue,
            taskbar_created,
            filter: ActivationFilter {
                repeat,
                last: None,
                suppress_select_until: None,
            },
            log,
        }
    }

    /// Queues the event for a message and reports whether the message was
    /// consumed; unconsumed messages go to `DefWindowProcW`.
    pub fn handle(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM, now: Instant) -> bool {
        let event = match message {
            ICON_CALLBACK => {
                let callback = decode_notify_callback(lparam.0);
                if callback.icon_id != ICON_ID {
                    return true;
                }
                let accepted = self.filter.accept(callback.event, now);
                if callback.event != WM_MOUSEMOVE {
                    (self.log)(&format!(
                        "tray callback {:#06x}{}",
                        callback.event,
                        if accepted {
                            " -> activation"
                        } else {
                            " ignored"
                        }
                    ));
                }
                if !accepted {
                    return true;
                }
                NativeEvent::Activate(Activation {
                    point: callback_point(wparam),
                    trigger: match callback.event {
                        NIN_KEYSELECT => Trigger::Keyboard,
                        WM_LBUTTONDBLCLK => Trigger::DoubleClick,
                        _ => Trigger::Click,
                    },
                })
            }
            WM_HOTKEY => NativeEvent::Hotkey(wparam.0),
            WM_CLOSE => NativeEvent::Exit,
            REOPEN_MESSAGE => NativeEvent::Reopen,
            WM_SETTINGCHANGE => NativeEvent::SettingsChanged,
            WM_DISPLAYCHANGE => NativeEvent::DisplaysChanged,
            message if message == self.taskbar_created => NativeEvent::TaskbarCreated,
            _ => return false,
        };
        self.queue.push(event);
        true
    }
}

/// Runs a window-procedure body so that no error or panic leaves it: either
/// becomes a queued `Fatal` event and the procedure returns `fallback`.
pub fn guarded<T>(queue: &EventQueue, fallback: T, body: impl FnOnce() -> Result<T, String>) -> T {
    let error = match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(value)) => return value,
        Ok(Err(error)) => error,
        Err(payload) => {
            let detail = payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_owned());
            format!("tray window procedure panicked: {detail}")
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
    /// The displays changed: a shown popup reads its monitors again and draws
    /// anew, since frames drawn while its display was gone never showed.
    DisplaysChanged,
    Exit,
    Fatal(String),
}

/// Owns the native resources and the coordinator, and tears them down in
/// Exit order: hotkeys, tray icon, worker, then the hidden window.
pub struct Runtime<Icon, Window, Storage, Worker, Registrar, Startup>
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
    window: Option<Window>,
}

impl<Icon, Window, Storage, Worker, Registrar, Startup>
    Runtime<Icon, Window, Storage, Worker, Registrar, Startup>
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
        window: Window,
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
            window: Some(window),
        };
        runtime.restore_icon();
        runtime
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
                NativeEvent::DisplaysChanged => requests.push(RuntimeRequest::DisplaysChanged),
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

impl<Icon, Window, Storage, Worker, Registrar, Startup> Drop
    for Runtime<Icon, Window, Storage, Worker, Registrar, Startup>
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
        self.window.take();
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

impl NativeRuntime {
    /// Takes the foreground for the process while a tray activation allows
    /// it, so the popup shown next can have the focus.
    pub fn claim_foreground(&self) {
        if let Some(window) = &self.window {
            let _ = unsafe { SetForegroundWindow(window.hwnd) };
        }
    }
}

pub type NativeRuntime = Runtime<
    NotifyIcon,
    HiddenWindow,
    ConfigStore,
    Worker,
    HotkeyRegistrarHandle<WindowsHotkeyApi>,
    Startup<WindowsRunStore>,
>;

/// Creates the native resources on the calling (CPUI) thread. `wake` must
/// make the UI thread drain the runtime.
pub fn start(
    wake: impl Fn() + Send + Sync + Clone + 'static,
    log: Log,
) -> Result<NativeRuntime, String> {
    let queue = EventQueue::new(wake.clone());
    let taskbar_created = register_taskbar_created()
        .map_err(|error| format!("failed to register TaskbarCreated: {error}"))?;
    let repeat = double_click_time();
    let window = HiddenWindow::create(Box::new(WindowState::new(
        queue.clone(),
        taskbar_created,
        repeat,
        Arc::clone(&log),
    )))
    .map_err(|error| format!("failed to create the tray window: {error}"))?;
    let _ =
        unsafe { ChangeWindowMessageFilterEx(window.hwnd, taskbar_created, MSGFLT_ALLOW, None) };
    let hotkeys = HotkeyRegistrarHandle::new(WindowsHotkeyApi::new(window.hwnd));
    let icon = NotifyIcon::new(window.hwnd, ICON_ID, ICON_CALLBACK);
    let store = ConfigStore::from_environment()
        .map_err(|error| format!("failed to locate the settings file: {error}"))?;
    let startup = current_startup()?;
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
    let coordinator = Coordinator::new(store, worker, hotkeys.clone(), startup, profile_error)?;
    Ok(Runtime::new(queue, log, window, icon, hotkeys, coordinator))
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

/// Asks the running instance to show itself. Nothing happens when its window
/// isn't there, as while it starts or exits.
pub fn notify_running_instance() -> Result<(), String> {
    let class_name = nul_terminated(WINDOW_CLASS);
    let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) }) else {
        return Ok(());
    };
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
    // The user just launched this process, so it may pass the foreground on:
    // the running instance's popup then takes the focus.
    let _ = unsafe { AllowSetForegroundWindow(process_id) };
    unsafe { PostMessageW(Some(hwnd), REOPEN_MESSAGE, WPARAM(0), LPARAM(0)) }
        .map_err(|error| format!("failed to reach the running tray app: {error}"))
}

pub fn show_error(message: &str) {
    let text = nul_terminated(message);
    let caption = nul_terminated(WINDOW_TITLE);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// A hidden top-level window, not `HWND_MESSAGE`, so it receives the
/// `TaskbarCreated` broadcast.
pub struct HiddenWindow {
    hwnd: HWND,
    instance: HINSTANCE,
    class_name: Vec<u16>,
    _state: Box<WindowState>,
}

impl HiddenWindow {
    fn create(mut state: Box<WindowState>) -> windows::core::Result<Self> {
        let class_name = nul_terminated(WINDOW_CLASS);
        let title = nul_terminated(WINDOW_TITLE);
        let module = unsafe { GetModuleHandleW(None) }?;
        let instance = HINSTANCE(module.0);
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        if unsafe { RegisterClassW(&window_class) } == 0 {
            return Err(Error::from_thread());
        }
        let state_pointer: *mut WindowState = &mut *state;
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                Some(state_pointer.cast()),
            )
        };
        match hwnd {
            Ok(hwnd) => Ok(Self {
                hwnd,
                instance,
                class_name,
                _state: state,
            }),
            Err(error) => {
                let _ = unsafe { UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(instance)) };
                Err(error)
            }
        }
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
        let _ = unsafe { UnregisterClassW(PCWSTR(self.class_name.as_ptr()), Some(self.instance)) };
    }
}

fn register_taskbar_created() -> windows::core::Result<u32> {
    let name = nul_terminated(TASKBAR_CREATED);
    let message = unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) };
    if message == 0 {
        Err(Error::from_thread())
    } else {
        Ok(message)
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
    }
    let state = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowState;
    // SAFETY: the pointer is the `HiddenWindow`'s boxed state, which outlives
    // the window, and the procedure runs only on the window's own thread.
    let Some(state) = (unsafe { state.as_mut() }) else {
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    let queue = state.queue.clone();
    let handled = guarded(&queue, true, || {
        Ok(state.handle(message, wparam, lparam, Instant::now()))
    });
    if handled {
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }
}
