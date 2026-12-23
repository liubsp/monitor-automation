//! The Settings window's behavior: fresh edits from the active settings each
//! time it opens, shortcut capture, startup, and saving. Native calls go
//! through [`CaptureNative`], so the behavior runs without a window.

use super::{
    settings::{self, Banner, SettingsAction, SettingsView},
    theme::Look,
};
use crate::{
    config::Config,
    profile::ProfilesFileError,
    protection::protector::Protector,
    tray::{
        popup_state::PopupState,
        protection_view::ProtectionForm,
        settings_controller::{SettingsSaveError, SettingsUpdate, ShortcutRegistration},
        settings_model::{CaptureInput, CaptureOutcome, SettingsModel, StartupPresentation},
        wording,
    },
};
use cpui::{Shortcut, Ui};
use std::path::PathBuf;

/// What Settings reads and changes.
pub trait SettingsSource {
    fn popup(&self) -> &PopupState;
    fn protector(&self) -> &Protector;
    fn active_config(&self) -> Option<&Config>;
    /// Why the settings file couldn't be read, when it couldn't.
    fn load_error(&self) -> Option<&str>;
    /// Why the user's monitor profiles file was ignored, when it was.
    fn profile_error(&self) -> Option<&ProfilesFileError>;
    /// Where saving over an unreadable file first copies it.
    fn backup_path(&self) -> PathBuf;
    fn registrations(&self) -> &[ShortcutRegistration];
    /// Starts a fresh generation, which brings the connected monitors.
    fn open_popup(&mut self) -> Result<(), String>;
    /// Reads the settings file again and makes it the active settings.
    fn reload_settings(&mut self);
    fn save(&mut self, candidate: Config) -> Result<SettingsUpdate, SettingsSaveError>;
    fn read_startup(&self) -> StartupPresentation;
    fn change_startup(
        &mut self,
        current: &StartupPresentation,
        enable: bool,
    ) -> StartupPresentation;
    /// Unregisters every shortcut while one is captured.
    fn suspend_shortcuts(&mut self);
    fn resume_shortcuts(&mut self);
}

/// Takes the keys pressed in the application's windows while a shortcut is
/// captured, before the system or the window act on them.
pub trait CaptureNative {
    fn start(&mut self) -> Result<(), String>;
    fn stop(&mut self);
    /// The keys pressed since the last call.
    fn take(&mut self) -> Vec<CaptureInput>;
}

#[derive(Default)]
pub struct SettingsWindow {
    /// The open window's edits; `None` while it is closed.
    session: Option<Session>,
}

struct Session {
    model: SettingsModel,
    startup: StartupPresentation,
    protection: ProtectionForm,
    banner: Option<Banner>,
    saved: Option<String>,
    /// Whether capture holds the keyboard and the shortcuts are suspended.
    capturing: bool,
}

enum After {
    Stay,
    Close,
}

impl SettingsWindow {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the window is open: from its first frame until it closes.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// Draws Settings and runs it for one frame. Returns an error the
    /// application can't continue after.
    pub fn ui(
        &mut self,
        ui: &mut Ui<'_>,
        look: &Look,
        source: &mut dyn SettingsSource,
        native: &mut dyn CaptureNative,
    ) -> Option<String> {
        let mut fatal = None;
        let session = match &mut self.session {
            Some(session) => session,
            None => {
                // Another program, such as the command line, may have changed
                // the file since it was last read.
                source.reload_settings();
                fatal = source.open_popup().err();
                self.session.insert(Session::open(source))
            }
        };
        let monitors = source
            .popup()
            .monitors()
            .iter()
            .map(|monitor| monitor.summary.clone())
            .collect::<Vec<_>>();
        session
            .model
            .update_connected(&monitors, source.active_config());

        if session.capturing {
            if ui.window_focused() {
                for input in native.take() {
                    if session.model.capture(input) == CaptureOutcome::Ended {
                        session.end_capture(source, native);
                        break;
                    }
                }
            } else {
                // Keys pressed in another application never reach capture.
                session.end_capture(source, native);
            }
        }

        let mut view = session.view(source.popup(), source.profile_error());
        if let Some(action) = settings::show(ui, look, &mut view)
            && let After::Close = session.act(action, &view, source, native)
        {
            self.close(source, native);
            ui.close_window();
        } else if cfg!(target_os = "macos") && ui.shortcut_pressed(Shortcut::command('w')) {
            // The app has no menu bar, whose Close command would do this.
            self.close(source, native);
            ui.close_window();
        }
        fatal
    }

    /// Discards the edits and ends a capture, as the window closes.
    pub fn close(&mut self, source: &mut dyn SettingsSource, native: &mut dyn CaptureNative) {
        if let Some(mut session) = self.session.take() {
            session.end_capture(source, native);
        }
    }
}

impl Session {
    fn open(source: &dyn SettingsSource) -> Self {
        let mut model = SettingsModel::default();
        model.record_registrations(source.registrations());
        Self {
            model,
            startup: source.read_startup(),
            protection: ProtectionForm::open(
                source
                    .active_config()
                    .map_or_else(Default::default, |config| config.protection.clone()),
                source.protector(),
            ),
            banner: load_banner(source),
            saved: None,
            capturing: false,
        }
    }

    fn view(&self, popup: &PopupState, profile_error: Option<&ProfilesFileError>) -> SettingsView {
        let monitors = self.model.sections();
        let no_monitors = monitors.is_empty().then(|| match popup.error() {
            Some(_) => {
                "The monitors couldn't be listed. Close Settings and open it again to retry."
                    .to_owned()
            }
            None if popup.is_loading() => "Looking for monitors…".to_owned(),
            None => "No monitors are connected.".to_owned(),
        });
        SettingsView {
            startup: self.startup.clone(),
            protection: self.protection.clone(),
            banner: self.banner.clone(),
            profiles: profile_error.map(|ignored| Banner {
                title: "The monitor profiles file was ignored".to_owned(),
                message: format!(
                    "The built-in profiles are used until the file is fixed and the app \
                     restarts. Details: {}: {}",
                    ignored.path.display(),
                    ignored.error
                ),
            }),
            saved: self.saved.clone(),
            monitors,
            no_monitors,
        }
    }

    fn act(
        &mut self,
        action: SettingsAction,
        view: &SettingsView,
        source: &mut dyn SettingsSource,
        native: &mut dyn CaptureNative,
    ) -> After {
        // Every action but an alias edit ends a running capture.
        if !matches!(action, SettingsAction::AliasChanged { .. }) {
            self.end_capture(source, native);
        }
        let sections = self.model.sections();
        match action {
            SettingsAction::SetStartup(enable) => {
                self.startup = source.change_startup(&self.startup, enable);
            }
            SettingsAction::ProtectionChanged => {
                self.saved = None;
                let percent = view.protection.settings.dimming.percent;
                if percent != self.protection.settings.dimming.percent {
                    source.protector().preview(percent);
                }
                self.protection = view.protection.clone();
                self.protection.list_rules();
            }
            SettingsAction::AliasChanged { monitor } => {
                self.saved = None;
                if let (Some(section), Some(card)) =
                    (sections.get(monitor), view.monitors.get(monitor))
                {
                    self.model
                        .set_alias(&section.monitor_id, card.alias.clone());
                }
            }
            SettingsAction::StartCapture { monitor, input } => {
                let Some(section) = sections.get(monitor) else {
                    return After::Stay;
                };
                self.model.begin_capture(&section.monitor_id, &input);
                match native.start() {
                    Ok(()) => {
                        source.suspend_shortcuts();
                        self.capturing = true;
                    }
                    Err(_) => {
                        self.model.cancel_capture();
                        self.banner = Some(Banner {
                            title: "Shortcuts can't be recorded".to_owned(),
                            message: wording::CAPTURE_UNAVAILABLE.to_owned(),
                        });
                    }
                }
            }
            SettingsAction::CancelCapture => {}
            SettingsAction::ClearShortcut { monitor, input } => {
                self.saved = None;
                if let Some(section) = sections.get(monitor) {
                    self.model.set_shortcut(&section.monitor_id, &input, None);
                }
            }
            SettingsAction::Save => self.save(source),
            SettingsAction::Cancel => return After::Close,
        }
        After::Stay
    }

    fn save(&mut self, source: &mut dyn SettingsSource) {
        let candidate = Config {
            protection: self.protection.settings.clone(),
            ..self.model.candidate(source.active_config())
        };
        match source.save(candidate) {
            Ok(update) => {
                self.model.record_registrations(&update.registrations);
                self.banner = update.worker_error.as_ref().map(|_| Banner {
                    title: "Settings were saved but aren't in use yet".to_owned(),
                    message: "The popup and shortcuts still use the earlier settings. Restart \
                              Monitor Automation to use the new ones."
                        .to_owned(),
                });
                self.saved = Some(match &update.backup {
                    // The file name only: the full path, shown in the banner
                    // before saving, doesn't fit beside the buttons.
                    Some(backup) => format!(
                        "Settings saved. The unreadable file was kept as {}.",
                        backup.file_name().unwrap_or(backup.as_os_str()).display()
                    ),
                    None => "Settings saved.".to_owned(),
                });
            }
            Err(error) => {
                self.saved = None;
                let message = match error {
                    SettingsSaveError::Validation(invalid) => {
                        // A problem a row can show stays on that row.
                        if self.model.record_invalid(&invalid) {
                            self.banner = load_banner(source);
                            return;
                        }
                        format!("These settings can't be saved. Details: {invalid}")
                    }
                    SettingsSaveError::Storage(detail) => {
                        format!("The settings file couldn't be written. Details: {detail}")
                    }
                    SettingsSaveError::Changed => {
                        "The settings file changed while Settings was open. Close Settings and \
                         open it again to see the changes."
                            .to_owned()
                    }
                };
                self.banner = Some(Banner {
                    title: "Settings weren't saved".to_owned(),
                    message,
                });
            }
        }
    }

    /// Ends a capture and registers the shortcuts again.
    fn end_capture(&mut self, source: &mut dyn SettingsSource, native: &mut dyn CaptureNative) {
        self.model.cancel_capture();
        if std::mem::take(&mut self.capturing) {
            native.stop();
            native.take();
            source.resume_shortcuts();
        }
    }
}

/// Why the settings file couldn't be read, while it can't.
fn load_banner(source: &dyn SettingsSource) -> Option<Banner> {
    source.load_error().map(|error| Banner {
        title: "The settings file couldn't be read".to_owned(),
        message: format!(
            "No shortcuts are active until the file is fixed or replaced. Saving here replaces \
             it and first keeps a copy at {}. Details: {error}",
            source.backup_path().display()
        ),
    })
}
