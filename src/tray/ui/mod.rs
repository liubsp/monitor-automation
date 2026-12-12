//! The CPUI application shell. It owns the event loop, starts the native
//! runtime on its own thread in the first `update`, and presents the popup and
//! Settings windows.

pub mod components;
pub mod placement;
pub mod popup;
pub mod popup_window;
pub mod settings;
pub mod theme;

use self::{
    placement::Anchor,
    popup_window::{PopupNative, PopupRequest, PopupSource, PopupWindow, TrayActivation},
    settings::{MonitorCard, SettingsAction, SettingsView, ShortcutRow, StartupView},
    theme::{Accent, Look},
};
use crate::{
    identity::MonitorId,
    input::InputName,
    tray::{
        coordinator::{Coordinator, CoordinatorWorker},
        geometry::{Point, Screen, WindowFrame},
        popup_policy::PopupToggleAction,
        settings::{HotkeyRegistrar, RegistrationState, SettingsStorage, ShortcutRegistration},
        startup::StartupTarget,
        state::PopupState,
        windows::{
            appearance,
            popup::{NativePopup, cursor, double_click_time},
            runtime::{self, Log, NativeRuntime, RuntimeRequest},
        },
    },
};
use cpui::{
    App, AppControl, Options, Ui, Window,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Instant};

const APP_TITLE: &str = "Monitor Automation";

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
    window_options(APP_TITLE, look)
        .size(look.sizes.popup_width, look.sizes.popup_width)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
}

fn settings_options(look: &Look) -> Options {
    let (width, height) = look.sizes.settings_window;
    let (min_width, min_height) = look.sizes.settings_min;
    window_options(format!("{APP_TITLE} Settings"), look)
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
        settings: None,
        look_revision: 0,
        applied: HashMap::new(),
        look,
    };
    let options = window_options(APP_TITLE, &app.look);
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
    settings: Option<SettingsView>,
}

impl TrayApp {
    fn exit(&mut self, app: &mut AppControl<'_>, failure: Option<String>) {
        match &failure {
            Some(error) => (self.log)(&format!("fatal: {error}")),
            None => (self.log)("exit"),
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.exit();
        }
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
        if let Some(request) = request {
            self.request = Some(request);
            ui.waker().wake();
        }
    }

    // shortcut: Settings shows the current monitors and shortcuts read-only;
    // its edits, Save, and startup are wired in a later change.
    fn settings(&mut self, ui: &mut Ui<'_>) {
        let view = match &mut self.settings {
            Some(view) => view,
            None => {
                let Some(runtime) = self.runtime.as_ref() else {
                    return;
                };
                self.settings.insert(settings_view(runtime))
            }
        };
        if let Some(SettingsAction::Cancel) = settings::show(ui, &self.look, view) {
            self.settings = None;
            ui.close_window();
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

    // Never quits for having no window open; only Exit or a fatal error quits.
    fn update(&mut self, app: &mut AppControl<'_>) {
        if !std::mem::replace(&mut self.started, true) {
            let waker = app.waker();
            match runtime::start(move || waker.wake(), Rc::clone(&self.log)) {
                Ok(runtime) => {
                    (self.log)("tray runtime started");
                    self.runtime = Some(runtime);
                }
                Err(error) => return self.exit(app, Some(error)),
            }
        }
        if !app.windows().contains(&settings_window()) {
            self.settings = None;
        }
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        let mut requests = runtime.drain();
        match self.request.take() {
            Some(PopupRequest::Exit) => requests.push(RuntimeRequest::Exit),
            Some(PopupRequest::Fatal(error)) => requests.push(RuntimeRequest::Fatal(error)),
            None => {}
        }
        for request in requests {
            match request {
                RuntimeRequest::Activate { activation, icon } => {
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
                RuntimeRequest::SettingsChanged => self.refresh_look(app),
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

    fn shortcuts(&self) -> &[ShortcutRegistration] {
        self.settings().registrations()
    }

    fn open_popup(&mut self) -> Result<(), String> {
        Coordinator::open_popup(self)
    }

    fn set_input(&mut self, monitor_id: MonitorId, input: InputName) -> Result<(), String> {
        Coordinator::set_input(self, monitor_id, input)
    }
}

/// The Windows 11 look with the system accent.
fn system_look() -> Look {
    let accent = appearance::accent().map_or(Accent::WINDOWS_DEFAULT, |shades| {
        Accent::rgb(shades.light, shades.dark)
    });
    Look::windows_11(accent)
}

/// The raw handle of the window being drawn.
fn window_handle(ui: &Ui<'_>) -> Option<isize> {
    match ui.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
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

    fn move_to(&mut self, window: isize, at: Point) {
        NativePopup::move_to(window, at);
    }

    fn foreground(&mut self, window: isize) {
        NativePopup::foreground(window);
    }
}

/// Settings as the runtime currently has it.
fn settings_view(runtime: &NativeRuntime) -> SettingsView {
    let coordinator = runtime.coordinator();
    let startup = coordinator.read_startup();
    let registrations = coordinator.settings().registrations();
    let monitors = coordinator
        .popup()
        .monitors()
        .iter()
        .map(|monitor| {
            let summary = &monitor.summary;
            let shortcuts = summary
                .inputs
                .iter()
                .map(|&input| {
                    let registration = registrations.iter().find(|registration| {
                        registration.binding.monitor_id == summary.id
                            && registration.binding.input == input.name()
                    });
                    ShortcutRow {
                        input,
                        shortcut: registration.map(|registration| registration.binding.shortcut),
                        capturing: false,
                        error: registration.and_then(|registration| match &registration.state {
                            RegistrationState::Active => None,
                            RegistrationState::Failed(error) => Some(error.clone()),
                        }),
                    }
                })
                .collect();
            MonitorCard {
                model: summary
                    .identity
                    .model_name
                    .clone()
                    .unwrap_or_else(|| summary.description.clone()),
                monitor_id: summary.id.to_string(),
                alias: summary.alias.clone().unwrap_or_default(),
                shortcuts,
            }
        })
        .collect();
    SettingsView {
        startup: StartupView {
            enabled: startup.checked,
            status: startup.status,
        },
        banner: None,
        monitors,
    }
}
