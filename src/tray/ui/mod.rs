//! The CPUI application shell. It owns the event loop, starts the native
//! runtime on its own thread in the first `update`, and presents the popup and
//! Settings windows.

use crate::tray::windows::runtime::{self, Log, NativeRuntime, RuntimeRequest};
use cpui::{App, AppControl, Key, Options, Ui, Window};
use std::{cell::RefCell, rc::Rc};

const APP_TITLE: &str = "Monitor Automation";

fn popup_window() -> Window {
    Window::named("popup")
}

fn settings_window() -> Window {
    Window::named("settings")
}

fn popup_options() -> Options {
    Options::new(APP_TITLE)
        .size(320, 160)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
}

fn settings_options() -> Options {
    Options::new(format!("{APP_TITLE} Settings"))
        .size(520, 420)
        .min_size(420, 320)
        .resizable(true)
}

/// Runs the tray until Exit. A fatal runtime error ends the loop and is
/// returned after it.
pub fn run(log: Log) -> Result<(), String> {
    let failure = Rc::new(RefCell::new(None));
    let app = TrayApp {
        runtime: None,
        started: false,
        exit_requested: false,
        failure: Rc::clone(&failure),
        log,
    };
    cpui::run_in_background(Options::new(APP_TITLE), app)
        .map_err(|error| format!("tray event loop failed: {error}"))?;
    failure.borrow_mut().take().map_or(Ok(()), Err)
}

struct TrayApp {
    runtime: Option<NativeRuntime>,
    started: bool,
    exit_requested: bool,
    failure: Rc<RefCell<Option<String>>>,
    log: Log,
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

    fn toggle_popup(&mut self, app: &mut AppControl<'_>) {
        if app.is_window_visible(popup_window()) {
            (self.log)("popup hidden");
            app.hide_window(popup_window());
            return;
        }
        if app.windows().contains(&popup_window()) {
            app.show_window(popup_window());
        } else {
            app.open_window(popup_window(), popup_options());
        }
        (self.log)("popup shown");
        if let Some(runtime) = self.runtime.as_mut()
            && let Err(error) = runtime.coordinator_mut().open_popup()
        {
            self.exit(app, Some(error));
        }
    }

    // shortcut: placeholder popup with only Settings and Exit; the monitor
    // sections, placement beside the icon, and focus handling are still missing.
    fn popup(&mut self, ui: &mut Ui<'_>) {
        if ui.key_pressed(Key::Escape) {
            ui.hide_window();
        }
        ui.column().fill().p(16).gap(10).children(|ui| {
            ui.heading(APP_TITLE);
            ui.row().gap(8).children(|ui| {
                if ui.button("Settings…").clicked() {
                    ui.open_window(settings_window(), settings_options());
                }
                if ui.button("Exit").clicked() {
                    self.exit_requested = true;
                    ui.waker().wake();
                }
            });
        });
    }

    // shortcut: placeholder Settings window; the settings view is still missing.
    fn settings(&mut self, ui: &mut Ui<'_>) {
        ui.column().fill().p(20).gap(12).children(|ui| {
            ui.heading("Settings");
            if ui.button("Close").clicked() {
                ui.close_window();
            }
        });
    }
}

impl App for TrayApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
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
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        let mut requests = runtime.drain();
        if std::mem::take(&mut self.exit_requested) {
            requests.push(RuntimeRequest::Exit);
        }
        for request in requests {
            match request {
                RuntimeRequest::TogglePopup => self.toggle_popup(app),
                RuntimeRequest::Exit => return self.exit(app, None),
                RuntimeRequest::Fatal(error) => return self.exit(app, Some(error)),
            }
            if self.runtime.is_none() {
                return;
            }
        }
    }
}
