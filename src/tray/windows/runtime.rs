use super::{
    hotkeys::{HotkeyApi, HotkeyRegistrarHandle, WindowsHotkeyApi, dispatch_hotkey},
    icon::{NotifyAction, NotifyIcon, decode_notify_callback, notify_action},
    instance::{InstanceMutex, StartupAction, startup_action},
    wide::nul_terminated,
};
use crate::{
    backend,
    config::{Config, ConfigStore},
    profile::ProfileRegistry,
    tray::{
        settings::{HotkeyRegistrar, ShortcutRegistration},
        state::PopupState,
        worker::Worker,
    },
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
            GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, MSG, PostMessageW, PostQuitMessage,
            RegisterClassW, RegisterWindowMessageW, SetWindowLongPtrW, TranslateMessage,
            UnregisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY,
            WM_HOTKEY, WM_NCCREATE, WNDCLASSW,
        },
    },
    core::{Error, PCWSTR, Result as WindowsResult},
};

const WINDOW_CLASS: &str = "MonitorAutomationTrayWindow";
const WINDOW_TITLE: &str = "Monitor Automation Tray";
const TASKBAR_CREATED: &str = "TaskbarCreated";
const ICON_ID: u32 = 1;
const ICON_CALLBACK: u32 = WM_APP + 1;
const WORKER_WAKE: u32 = WM_APP + 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    RestoreIcon,
    Dispatch,
}

#[must_use]
pub fn window_action(message: u32, taskbar_created: u32) -> WindowAction {
    if message == taskbar_created {
        WindowAction::RestoreIcon
    } else {
        WindowAction::Dispatch
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanupResource {
    InstanceMutex,
    MessageWindow,
    Worker,
    NotifyIcon,
    Hotkeys,
}

#[derive(Debug, Default)]
pub struct Lifecycle {
    resources: Vec<CleanupResource>,
}

#[derive(Debug)]
pub struct StartupConfig {
    pub config: Config,
    pub load_error: Option<String>,
}

#[must_use]
pub fn startup_config(result: Result<Config, String>) -> StartupConfig {
    match result {
        Ok(config) => StartupConfig {
            config,
            load_error: None,
        },
        Err(error) => StartupConfig {
            config: Config::default(),
            load_error: Some(error),
        },
    }
}

impl Lifecycle {
    pub fn acquire(&mut self, resource: CleanupResource) {
        self.resources.push(resource);
    }

    pub fn shutdown_order(&mut self) -> Vec<CleanupResource> {
        self.resources.drain(..).rev().collect()
    }
}

pub fn run() -> Result<(), String> {
    let (instance_state, instance) = InstanceMutex::claim()
        .map_err(|error| format!("failed to claim tray instance: {error}"))?;
    if startup_action(instance_state) == StartupAction::Exit {
        return Ok(());
    }
    let instance = instance.expect("acquired state includes the mutex");

    let startup = startup_config(
        ConfigStore::from_default_location()
            .and_then(|store| store.load())
            .map_err(|error| error.to_string()),
    );
    let hotkey_config = startup.load_error.is_none().then(|| startup.config.clone());
    let taskbar_created = register_taskbar_created()
        .map_err(|error| format!("failed to register TaskbarCreated: {error}"))?;
    let mut state = Box::new(RuntimeState::new(taskbar_created, startup.load_error));
    let window = MessageWindow::create(ptr::addr_of_mut!(*state))
        .map_err(|error| format!("failed to create tray message window: {error}"))?;
    state.hwnd = window.hwnd;

    let mut runtime = Runtime {
        state,
        window: Some(window),
        instance: Some(instance),
        lifecycle: Lifecycle {
            resources: vec![
                CleanupResource::InstanceMutex,
                CleanupResource::MessageWindow,
            ],
        },
    };
    let hwnd = runtime.state.hwnd.0 as isize;
    runtime.state.worker = Some(Worker::spawn(
        startup.config,
        ProfileRegistry::default(),
        backend::enumerate,
        move || {
            let hwnd = HWND(hwnd as *mut _);
            let _ = unsafe { PostMessageW(Some(hwnd), WORKER_WAKE, WPARAM(0), LPARAM(0)) };
        },
    ));
    runtime.lifecycle.acquire(CleanupResource::Worker);
    runtime.state.icon = Some(
        NotifyIcon::add(runtime.state.hwnd, ICON_ID, ICON_CALLBACK)
            .map_err(|error| format!("failed to add tray icon: {error}"))?,
    );
    runtime.lifecycle.acquire(CleanupResource::NotifyIcon);
    let mut hotkeys = HotkeyRegistrarHandle::new(WindowsHotkeyApi::new(runtime.state.hwnd));
    runtime.state._hotkey_registrations =
        initial_hotkey_registrations(&mut hotkeys, hotkey_config.as_ref());
    runtime.state.hotkeys = Some(hotkeys);
    runtime.lifecycle.acquire(CleanupResource::Hotkeys);

    message_loop().map_err(|error| format!("tray message loop failed: {error}"))
}

struct Runtime {
    state: Box<RuntimeState>,
    window: Option<MessageWindow>,
    instance: Option<InstanceMutex>,
    lifecycle: Lifecycle,
}

impl Drop for Runtime {
    fn drop(&mut self) {
        for resource in self.lifecycle.shutdown_order() {
            match resource {
                CleanupResource::Hotkeys => {
                    if let Some(hotkeys) = &mut self.state.hotkeys {
                        hotkeys.clear();
                    }
                    self.state.hotkeys.take();
                }
                CleanupResource::NotifyIcon => {
                    self.state.icon.take();
                }
                CleanupResource::Worker => {
                    if let Some(worker) = self.state.worker.take() {
                        drop(worker);
                    }
                }
                CleanupResource::MessageWindow => {
                    if let Some(mut window) = self.window.take() {
                        window.destroy();
                    }
                }
                CleanupResource::InstanceMutex => {
                    self.instance.take();
                }
            }
        }
    }
}

struct RuntimeState {
    hwnd: HWND,
    taskbar_created: u32,
    icon: Option<NotifyIcon>,
    worker: Option<Worker>,
    hotkeys: Option<HotkeyRegistrarHandle<WindowsHotkeyApi>>,
    popup: PopupState,
    _hotkey_registrations: Vec<ShortcutRegistration>,
    _startup_error: Option<String>,
}

impl RuntimeState {
    fn new(taskbar_created: u32, startup_error: Option<String>) -> Self {
        Self {
            hwnd: HWND::default(),
            taskbar_created,
            icon: None,
            worker: None,
            hotkeys: None,
            popup: PopupState::default(),
            _hotkey_registrations: Vec::new(),
            _startup_error: startup_error,
        }
    }

    fn process_message(
        &mut self,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> WindowsResult<Option<LRESULT>> {
        if window_action(message, self.taskbar_created) == WindowAction::RestoreIcon {
            if let Some(icon) = &mut self.icon {
                icon.restore()?;
            }
            return Ok(Some(LRESULT(0)));
        }
        match message {
            WM_HOTKEY => {
                self.handle_hotkey(wparam)?;
                Ok(Some(LRESULT(0)))
            }
            WORKER_WAKE => {
                self.drain_worker();
                Ok(Some(LRESULT(0)))
            }
            ICON_CALLBACK => {
                self.handle_notify(wparam, lparam)?;
                Ok(Some(LRESULT(0)))
            }
            WM_CLOSE => {
                unsafe { PostQuitMessage(0) };
                Ok(Some(LRESULT(0)))
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                Ok(Some(LRESULT(0)))
            }
            _ => Ok(None),
        }
    }

    fn drain_worker(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        while let Ok(event) = worker.try_recv() {
            self.popup.apply(event);
        }
    }

    fn handle_hotkey(&mut self, wparam: WPARAM) -> WindowsResult<()> {
        let Some(hotkeys) = &self.hotkeys else {
            return Ok(());
        };
        let Some(command) = dispatch_hotkey(&mut self.popup, hotkeys, wparam) else {
            return Ok(());
        };
        if let Some(worker) = &self.worker {
            worker
                .send(command)
                .map_err(|_| Error::new(E_FAIL, "tray worker is no longer available"))?;
        }
        Ok(())
    }

    fn handle_notify(&mut self, wparam: WPARAM, lparam: LPARAM) -> WindowsResult<()> {
        let callback = decode_notify_callback(lparam.0);
        if callback.icon_id != ICON_ID
            || notify_action(callback.event) != Some(NotifyAction::OpenPopup)
        {
            return Ok(());
        }
        if let Some(icon) = &self.icon {
            let _activation_point = icon.activation_point(callback.event, wparam)?;
        }
        if let Some(worker) = &self.worker {
            worker
                .send(self.popup.open())
                .map_err(|_| Error::new(E_FAIL, "tray worker is no longer available"))?;
        }
        Ok(())
    }
}

pub fn initial_hotkey_registrations<Api>(
    hotkeys: &mut HotkeyRegistrarHandle<Api>,
    config: Option<&Config>,
) -> Vec<ShortcutRegistration>
where
    Api: HotkeyApi,
{
    match config {
        Some(config) => hotkeys.replace_config(config),
        None => {
            hotkeys.clear();
            Vec::new()
        }
    }
}

struct MessageWindow {
    hwnd: HWND,
    instance: HINSTANCE,
    class_name: Vec<u16>,
}

impl MessageWindow {
    fn create(state: *mut RuntimeState) -> WindowsResult<Self> {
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
                Some(state.cast()),
            )
        };
        match hwnd {
            Ok(hwnd) => Ok(Self {
                hwnd,
                instance,
                class_name,
            }),
            Err(error) => {
                let _ = unsafe { UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(instance)) };
                Err(error)
            }
        }
    }

    fn destroy(&mut self) {
        if !self.hwnd.is_invalid() {
            let _ = unsafe { DestroyWindow(self.hwnd) };
            self.hwnd = HWND::default();
        }
        let _ = unsafe { UnregisterClassW(PCWSTR(self.class_name.as_ptr()), Some(self.instance)) };
    }
}

impl Drop for MessageWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn register_taskbar_created() -> WindowsResult<u32> {
    let name = nul_terminated(TASKBAR_CREATED);
    let message = unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) };
    if message == 0 {
        Err(Error::from_thread())
    } else {
        Ok(message)
    }
}

fn message_loop() -> WindowsResult<()> {
    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 == -1 {
            return Err(Error::from_thread());
        }
        if !result.as_bool() {
            return quit_result(message.wParam.0);
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

pub fn quit_result(code: usize) -> WindowsResult<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::new(
            E_FAIL,
            format!("tray message loop quit with code {code}"),
        ))
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match catch_unwind(AssertUnwindSafe(|| {
        window_proc_inner(hwnd, message, wparam, lparam)
    })) {
        Ok(Ok(result)) => result,
        Ok(Err(_)) | Err(_) => {
            unsafe { PostQuitMessage(1) };
            LRESULT(0)
        }
    }
}

fn window_proc_inner(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> WindowsResult<LRESULT> {
    if message == WM_NCCREATE {
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
    }
    let state = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut RuntimeState;
    if let Some(state) = unsafe { state.as_mut() }
        && let Some(result) = state.process_message(message, wparam, lparam)?
    {
        return Ok(result);
    }
    Ok(unsafe { DefWindowProcW(hwnd, message, wparam, lparam) })
}
