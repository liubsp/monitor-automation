//! The CPUI application shell. It owns the event loop, starts the native
//! runtime on the UI thread in the first `update`, and presents the popup and
//! Settings windows. Only the monitor worker runs on a thread of its own.

pub mod components;
pub mod placement;
pub mod popup;
pub mod popup_window;
pub mod settings;
pub mod settings_window;
pub mod theme;

use self::{
    placement::Anchor,
    popup_window::{PopupNative, PopupRequest, PopupSource, PopupWindow, TrayActivation},
    settings_window::{CaptureNative, SettingsSource, SettingsWindow},
    theme::{Accent, Look},
};
use crate::{
    config::Config,
    identity::MonitorId,
    input::InputName,
    profile::ProfilesFileError,
    protection::protector::Protector,
    tray::{
        coordinator::{Coordinator, CoordinatorWorker, KeepAwake},
        geometry::{Point, Screen, WindowFrame},
        platform::{
            appearance,
            capture::KeyCapture,
            icon,
            popup::{NativePopup, cursor, double_click_time},
            runtime::{self, NativeRuntime},
            shell,
        },
        popup_policy::{PopupToggleAction, Trigger},
        popup_state::PopupState,
        runtime::{Log, RuntimeRequest},
        settings_controller::{
            HotkeyRegistrar, SettingsSaveError, SettingsStorage, SettingsUpdate,
            ShortcutRegistration,
        },
        settings_model::{CaptureInput, StartupPresentation},
        startup::StartupTarget,
        wording::APP_NAME,
    },
};
use cpui::{
    App, AppControl, Options, Ui, Waker, Window,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc, time::Instant};

fn popup_window() -> Window {
    Window::named("popup")
}

fn settings_window() -> Window {
    Window::named("settings")
}

/// Options every window shares: the look's themes and fonts.
fn window_options(title: impl Into<String>, look: &Look) -> Options {
    let (light, dark) = look.themes();
    Options::new(title)
        .themes(light, dark)
        .fonts(look.font_set())
}

/// The popup: no frame or taskbar button, never resized by the user, and
/// placed by [`PopupWindow`] rather than by CPUI, which also fits its height
/// to the content before it first shows.
fn popup_options(look: &Look) -> Options {
    window_options(APP_NAME, look)
        .size(look.sizes.popup_width, look.sizes.popup_width)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
}

fn settings_options(look: &Look) -> Options {
    let (width, height) = look.sizes.settings_window;
    let (min_width, min_height) = look.sizes.settings_min;
    window_options(format!("{APP_NAME} Settings"), look)
        .size(width, height)
        .min_size(min_width, min_height)
        .resizable(true)
}

/// Runs the tray until Exit. A fatal runtime error ends the loop and is
/// returned after it.
pub fn run(log: Log) -> Result<(), String> {
    let failure = Rc::new(RefCell::new(None));
    let look = system_look();
    let app = TrayApp {
        runtime: None,
        started: false,
        request: None,
        failure: Rc::clone(&failure),
        log,
        popup: PopupWindow::new(double_click_time()),
        settings: SettingsWindow::new(),
        settings_anchor: None,
        settings_icon_stale: false,
        capture: NativeCapture::default(),
        look_revision: 0,
        applied: HashMap::new(),
        look,
    };
    let options = window_options(APP_NAME, &app.look);
    cpui::run_in_background(options, app)
        .map_err(|error| format!("tray event loop failed: {error}"))?;
    failure.borrow_mut().take().map_or(Ok(()), Err)
}

struct TrayApp {
    runtime: Option<NativeRuntime>,
    started: bool,
    /// What a window asked for, handled in the next `update`.
    request: Option<PopupRequest>,
    failure: Rc<RefCell<Option<String>>>,
    log: Log,
    look: Look,
    /// Counts look changes, so each window applies a new look once.
    look_revision: u64,
    applied: HashMap<Window, u64>,
    popup: PopupWindow,
    settings: SettingsWindow,
    /// The popup's anchor when it asked for Settings, so a new Settings
    /// window opens on the icon's monitor.
    settings_anchor: Option<Anchor>,
    /// The system settings changed, so an open Settings window sets its icon
    /// again for the taskbar's theme.
    settings_icon_stale: bool,
    capture: NativeCapture,
}

impl TrayApp {
    fn exit(&mut self, app: &mut AppControl<'_>, failure: Option<String>) {
        match &failure {
            Some(error) => (self.log)(&format!("fatal: {error}")),
            None => (self.log)("exit"),
        }
        self.close_settings();
        // Dropping the runtime releases the native resources in Exit order.
        self.runtime = None;
        *self.failure.borrow_mut() = failure;
        app.quit();
    }

    fn activate(&mut self, app: &mut AppControl<'_>, activation: TrayActivation) {
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        let visible = app.is_window_visible(popup_window());
        let action = self.popup.activate(
            visible,
            activation,
            Instant::now(),
            runtime.coordinator_mut(),
        );
        match action {
            Ok(PopupToggleAction::RemainShown) => {
                runtime.claim_foreground();
                (self.log)("popup stays shown");
            }
            Ok(PopupToggleAction::Show) => {
                runtime.claim_foreground();
                if app.windows().contains(&popup_window()) {
                    app.show_window(popup_window());
                } else {
                    app.open_window(popup_window(), popup_options(&self.look));
                }
                (self.log)("popup shown");
            }
            Ok(PopupToggleAction::Hide) => {
                app.hide_window(popup_window());
                (self.log)("popup hidden");
            }
            Ok(PopupToggleAction::RemainHidden) => (self.log)("popup stays hidden"),
            Err(error) => self.exit(app, Some(error)),
        }
    }

    /// Follows the system accent color into the look, and has the open
    /// windows drawn again with it: a wake runs `update`, then draws every
    /// open window, and each applies the new look as it draws.
    fn refresh_look(&mut self, app: &AppControl<'_>) {
        let look = system_look();
        if look != self.look {
            self.look = look;
            self.look_revision += 1;
            app.waker().wake();
        }
    }

    /// Lists the monitors again while a window shows them; the windows list
    /// them as they open.
    fn refresh_monitors(&mut self, app: &mut AppControl<'_>) {
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        if !app.is_window_visible(popup_window()) && !self.settings.is_open() {
            return;
        }
        (self.log)("displays changed; monitors listed again");
        match runtime.coordinator_mut().open_popup() {
            Ok(()) => app.waker().wake(),
            Err(error) => self.exit(app, Some(error)),
        }
    }

    /// Applies a changed look to the window being drawn.
    fn apply_look(&mut self, ui: &mut Ui<'_>) {
        let applied = self.applied.entry(ui.window()).or_insert(0);
        if *applied != self.look_revision {
            *applied = self.look_revision;
            let (light, dark) = self.look.themes();
            ui.set_themes(light, dark);
        }
    }

    fn popup(&mut self, ui: &mut Ui<'_>) {
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        let handle = window_handle(ui);
        let request = self.popup.ui(
            ui,
            handle,
            &self.look,
            Instant::now(),
            runtime.coordinator_mut(),
            &mut NativePopup,
        );
        match request {
            // An open Settings window comes to the front where it is.
            Some(PopupRequest::SettingsOpened(anchor)) => {
                if !self.settings.is_open() {
                    self.settings_anchor = anchor;
                }
            }
            Some(PopupRequest::OpenDisplaySettings) => {
                if let Err(error) = shell::open_display_settings() {
                    (self.log)(&format!("Display settings didn't open: {error}"));
                }
            }
            Some(request) => {
                self.request = Some(request);
                ui.waker().wake();
            }
            None => {}
        }
    }

    fn settings(&mut self, ui: &mut Ui<'_>) {
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        self.capture.waker.get_or_insert_with(|| ui.waker());
        let opening = !self.settings.is_open();
        if (opening || self.settings_icon_stale)
            && let Some(window) = window_handle(ui)
        {
            icon::show_app_icon(window);
            if opening {
                place_settings(window, self.settings_anchor.take().as_ref());
            }
        }
        self.settings_icon_stale = false;
        let fatal = self
            .settings
            .ui(ui, &self.look, runtime.coordinator_mut(), &mut self.capture);
        if let Some(error) = fatal {
            self.request = Some(PopupRequest::Fatal(error));
            ui.waker().wake();
        }
    }

    /// Discards the Settings edits and ends a capture.
    fn close_settings(&mut self) {
        if let Some(runtime) = self.runtime.as_mut() {
            self.settings
                .close(runtime.coordinator_mut(), &mut self.capture);
        }
    }
}

impl App for TrayApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.apply_look(ui);
        match ui.window() {
            window if window == popup_window() => self.popup(ui),
            window if window == settings_window() => self.settings(ui),
            _ => {}
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        if window == settings_window() {
            self.close_settings();
        }
        true
    }

    // Never quits for having no window open; only Exit or a fatal error quits.
    fn update(&mut self, app: &mut AppControl<'_>) {
        if !std::mem::replace(&mut self.started, true) {
            let waker = app.waker();
            match runtime::start(move || waker.wake(), Arc::clone(&self.log)) {
                Ok(runtime) => {
                    (self.log)("tray runtime started");
                    // An unreadable settings file leaves no shortcut active,
                    // so Settings opens at once to say why.
                    if runtime.coordinator().settings().should_open_settings() {
                        app.open_window(settings_window(), settings_options(&self.look));
                    }
                    self.runtime = Some(runtime);
                }
                Err(error) => return self.exit(app, Some(error)),
            }
        }
        if !app.windows().contains(&settings_window()) {
            self.close_settings();
        }
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        if app.reopened() {
            runtime.reopen();
        }
        let mut requests = runtime.drain();
        match self.request.take() {
            Some(PopupRequest::Exit) => requests.push(RuntimeRequest::Exit),
            Some(PopupRequest::Fatal(error)) => requests.push(RuntimeRequest::Fatal(error)),
            // Handled as the popup draws.
            Some(PopupRequest::SettingsOpened(_) | PopupRequest::OpenDisplaySettings) | None => {}
        }
        for request in requests {
            match request {
                RuntimeRequest::Activate { activation, icon } => {
                    // With several displays, macOS shows the icon in each menu
                    // bar but gives the place of one: a click elsewhere counts.
                    let icon = icon.filter(|icon| {
                        !cfg!(target_os = "macos")
                            || activation.trigger == Trigger::Keyboard
                            || icon.contains(activation.point)
                    });
                    let anchor = Anchor {
                        icon,
                        point: Some(activation.point),
                        cursor: cursor(),
                    };
                    self.activate(
                        app,
                        TrayActivation {
                            anchor,
                            trigger: activation.trigger,
                        },
                    );
                }
                // Like a double click on the icon: the popup shows and stays.
                RuntimeRequest::Reopen { icon } => {
                    (self.log)("reopened by a second launch");
                    self.activate(
                        app,
                        TrayActivation {
                            anchor: Anchor {
                                icon,
                                point: None,
                                cursor: cursor(),
                            },
                            trigger: Trigger::DoubleClick,
                        },
                    );
                }
                RuntimeRequest::SettingsChanged => {
                    self.settings_icon_stale = true;
                    self.refresh_look(app);
                    app.waker().wake();
                }
                RuntimeRequest::DisplaysChanged => self.refresh_monitors(app),
                RuntimeRequest::Exit => return self.exit(app, None),
                RuntimeRequest::Fatal(error) => return self.exit(app, Some(error)),
            }
            if self.runtime.is_none() {
                return;
            }
        }
    }
}

impl<Storage, Worker, Registrar, Startup> PopupSource
    for Coordinator<Storage, Worker, Registrar, Startup>
where
    Storage: SettingsStorage,
    Worker: CoordinatorWorker,
    Registrar: HotkeyRegistrar,
    Startup: StartupTarget,
{
    fn popup(&self) -> &PopupState {
        Coordinator::popup(self)
    }

    fn protector(&self) -> &Protector {
        Coordinator::protector(self)
    }

    fn shortcuts(&self) -> &[ShortcutRegistration] {
        self.settings().registrations()
    }

    fn open_popup(&mut self) -> Result<(), String> {
        Coordinator::open_popup(self)
    }

    fn set_input(&mut self, monitor_id: MonitorId, input: InputName) -> Result<(), String> {
        Coordinator::set_input(self, monitor_id, input)
    }

    fn keep_awake(&self) -> KeepAwake {
        Coordinator::keep_awake(self)
    }

    fn set_keep_awake(&mut self, on: bool) {
        Coordinator::set_keep_awake(self, on);
    }
}

/// The look of the system the app runs on, with its accent.
fn system_look() -> Look {
    let accent = appearance::accent().map(|shades| Accent::rgb(shades.light, shades.dark));
    if cfg!(target_os = "macos") {
        Look::macos(accent.unwrap_or(Accent::MACOS_DEFAULT))
    } else {
        Look::windows_11(accent.unwrap_or(Accent::WINDOWS_DEFAULT))
    }
}

/// Centres a new Settings window in the work area of the icon's monitor, or
/// else the primary one, before it first shows. It moves onto that monitor
/// first, so its size is known at that monitor's scale.
fn place_settings(window: isize, anchor: Option<&Anchor>) {
    let Some(screen) = placement::settings_screen(anchor, &NativePopup::screens()) else {
        return;
    };
    let work = screen.work_area;
    let Some(frame) = NativePopup::frame(window) else {
        return;
    };
    NativePopup::move_to(
        window,
        Point {
            x: work.left,
            y: work.top,
        },
        frame.rect.size(),
    );
    let Some(frame) = NativePopup::frame(window) else {
        return;
    };
    let rect = placement::centered(work, frame.rect.size());
    NativePopup::set_rect(window, rect);
    // The system keeps the window at its minimum size where the work area is
    // smaller, so it is centred again at the size it really has.
    if let Some(frame) = NativePopup::frame(window)
        && frame.rect.size() != rect.size()
    {
        let size = frame.rect.size();
        NativePopup::move_to(window, placement::centered_origin(work, size), size);
    }
}

/// The raw handle of the window being drawn.
fn window_handle(ui: &Ui<'_>) -> Option<isize> {
    match ui.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr() as isize),
        _ => None,
    }
}

impl PopupNative for NativePopup {
    fn prepare(&mut self, window: isize) {
        NativePopup::prepare(window);
    }

    fn screens(&self) -> Vec<Screen> {
        NativePopup::screens()
    }

    fn frame(&self, window: isize) -> Option<WindowFrame> {
        NativePopup::frame(window)
    }

    fn move_to(&mut self, window: isize, at: Point, size: (i32, i32)) {
        NativePopup::move_to(window, at, size);
    }

    fn foreground(&mut self, window: isize) {
        NativePopup::foreground(window);
    }
}

impl<Storage, Worker, Registrar, Startup> SettingsSource
    for Coordinator<Storage, Worker, Registrar, Startup>
where
    Storage: SettingsStorage,
    Worker: CoordinatorWorker,
    Registrar: HotkeyRegistrar,
    Startup: StartupTarget,
{
    fn popup(&self) -> &PopupState {
        Coordinator::popup(self)
    }

    fn protector(&self) -> &Protector {
        Coordinator::protector(self)
    }

    fn active_config(&self) -> Option<&Config> {
        self.settings().active_config()
    }

    fn load_error(&self) -> Option<&str> {
        self.settings().load_error()
    }

    fn profile_error(&self) -> Option<&ProfilesFileError> {
        Coordinator::profile_error(self)
    }

    fn backup_path(&self) -> PathBuf {
        self.settings().backup_path()
    }

    fn registrations(&self) -> &[ShortcutRegistration] {
        self.settings().registrations()
    }

    fn open_popup(&mut self) -> Result<(), String> {
        Coordinator::open_popup(self)
    }

    fn reload_settings(&mut self) {
        Coordinator::reload_settings(self);
    }

    fn save(&mut self, candidate: Config) -> Result<SettingsUpdate, SettingsSaveError> {
        Coordinator::save(self, candidate)
    }

    fn read_startup(&self) -> StartupPresentation {
        Coordinator::read_startup(self)
    }

    fn change_startup(
        &mut self,
        current: &StartupPresentation,
        enable: bool,
    ) -> StartupPresentation {
        Coordinator::change_startup(self, current, enable)
    }

    fn suspend_shortcuts(&mut self) {
        Coordinator::suspend_shortcuts(self);
    }

    fn resume_shortcuts(&mut self) {
        Coordinator::resume_shortcuts(self);
    }
}

/// Capture through a keyboard hook on the UI thread, which queues each key
/// and wakes the UI to take it.
#[derive(Default)]
struct NativeCapture {
    keys: Rc<RefCell<Vec<CaptureInput>>>,
    waker: Option<Waker>,
    hook: Option<KeyCapture>,
}

impl CaptureNative for NativeCapture {
    fn start(&mut self) -> Result<(), String> {
        if self.hook.is_some() {
            return Ok(());
        }
        self.keys.borrow_mut().clear();
        let keys = Rc::clone(&self.keys);
        let waker = self.waker.clone();
        self.hook = Some(KeyCapture::start(move |input| {
            keys.borrow_mut().push(input);
            if let Some(waker) = &waker {
                waker.wake();
            }
        })?);
        Ok(())
    }

    fn stop(&mut self) {
        self.hook = None;
    }

    fn take(&mut self) -> Vec<CaptureInput> {
        std::mem::take(&mut *self.keys.borrow_mut())
    }
}
