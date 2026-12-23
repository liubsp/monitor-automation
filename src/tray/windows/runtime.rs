//! The native half of the tray process: a hidden window on CPUI's UI thread
//! whose procedure turns tray, hotkey, and Explorer messages into queued plain
//! events for the shared runtime.

use super::{
    hotkeys::WindowsHotkeyApi,
    icon::{NIN_KEYSELECT, NotifyIcon, callback_point, decode_notify_callback},
    popup::double_click_time,
    protection::{WindowsSystem, WindowsTimer, running_apps},
    startup::{Startup, WindowsRunStore, current_startup},
    wide::nul_terminated,
};
use crate::{
    config::ConfigStore,
    tray::{
        hotkeys::HotkeyRegistrarHandle,
        popup_policy::Trigger,
        runtime::{
            Activation, EventQueue, Log, NativeEvent, Runtime, assemble, guarded, start_protector,
        },
        worker::Worker,
    },
};
use std::{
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

impl NativeRuntime {
    /// Takes the foreground for the process while a tray activation allows
    /// it, so the popup shown next can have the focus.
    pub fn claim_foreground(&self) {
        if let Some(window) = self.source() {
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
    let startup = current_startup()?;
    let protector = start_protector(
        &queue,
        &log,
        WindowsSystem::new(Arc::clone(&log)),
        running_apps,
        WindowsTimer::new,
    );
    assemble(queue, log, window, icon, hotkeys, startup, protector, wake)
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
