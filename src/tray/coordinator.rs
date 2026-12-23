//! UI-neutral owner of the tray's settings, worker, popup state, startup entry,
//! OLED protection, and keeping the computer awake.

use crate::{
    config::Config,
    identity::MonitorId,
    input::InputName,
    profile::ProfilesFileError,
    protection::protector::Protector,
    tray::{
        popup_state::PopupState,
        settings_controller::{
            HotkeyRegistrar, SettingsController, SettingsSaveError, SettingsStorage,
            SettingsUpdate, WorkerTarget,
        },
        settings_model::{StartupPresentation, change_startup, read_startup},
        startup::StartupTarget,
        worker::{Worker, WorkerCommand, WorkerCommandTarget, WorkerEvent},
    },
};
use std::rc::Rc;

pub trait CoordinatorWorker {
    type Target: WorkerTarget;

    fn command_target(&self) -> Self::Target;
    fn send(&self, command: WorkerCommand) -> Result<(), String>;
    fn try_recv(&self) -> Option<WorkerEvent>;
    fn shutdown(&mut self);
}

impl CoordinatorWorker for Worker {
    type Target = WorkerCommandTarget;

    fn command_target(&self) -> Self::Target {
        self.command_target()
    }

    fn send(&self, command: WorkerCommand) -> Result<(), String> {
        self.send(command)
            .map_err(|_| "tray worker is no longer available".to_owned())
    }

    fn try_recv(&self) -> Option<WorkerEvent> {
        self.try_recv().ok()
    }

    fn shutdown(&mut self) {
        self.shutdown();
    }
}

/// The switch that keeps the computer awake.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeepAwake {
    pub on: bool,
    /// Why it couldn't be changed the last time.
    pub error: Option<String>,
}

pub struct Coordinator<Storage, Worker, Registrar, Startup>
where
    Worker: CoordinatorWorker,
{
    settings: SettingsController<Storage, Worker::Target, Registrar>,
    worker: Worker,
    startup: Startup,
    popup: PopupState,
    profile_error: Option<ProfilesFileError>,
    protector: Rc<Protector>,
    keep_awake_error: Option<String>,
}

impl<Storage, Worker, Registrar, Startup> Coordinator<Storage, Worker, Registrar, Startup>
where
    Storage: SettingsStorage,
    Worker: CoordinatorWorker,
    Registrar: HotkeyRegistrar,
    Startup: StartupTarget,
{
    /// Loads the saved settings, activates their shortcuts, and requests the
    /// first monitor refresh. `profile_error` says why the user's monitor
    /// profiles file was ignored, for Settings to show.
    pub fn new(
        storage: Storage,
        worker: Worker,
        registrar: Registrar,
        startup: Startup,
        profile_error: Option<ProfilesFileError>,
        protector: Rc<Protector>,
    ) -> Result<Self, String> {
        let settings = SettingsController::load(storage, worker.command_target(), registrar);
        let mut popup = PopupState::default();
        worker.send(popup.open())?;
        let coordinator = Self {
            settings,
            worker,
            startup,
            popup,
            profile_error,
            protector,
            keep_awake_error: None,
        };
        coordinator.protect();
        Ok(coordinator)
    }

    /// Has OLED protection, and whether the computer sleeps, follow the active
    /// settings.
    fn protect(&self) {
        let settings = self.settings.active_config();
        self.protector
            .configure(settings.map_or_else(Default::default, |config| config.protection.clone()));
        self.protector.stay_awake(self.keep_awake().on);
    }

    #[must_use]
    pub fn keep_awake(&self) -> KeepAwake {
        KeepAwake {
            on: self
                .settings
                .active_config()
                .is_some_and(|config| config.keep_awake),
            error: self.keep_awake_error.clone(),
        }
    }

    /// Keeps the computer awake from now on, or lets it sleep again, and saves
    /// that. A change that can't be saved isn't made.
    pub fn set_keep_awake(&mut self, on: bool) {
        let changed = self.settings.change(|config| config.keep_awake = on);
        self.keep_awake_error = changed.err();
        self.protect();
    }

    #[must_use]
    pub fn protector(&self) -> &Protector {
        &self.protector
    }

    #[must_use]
    pub fn profile_error(&self) -> Option<&ProfilesFileError> {
        self.profile_error.as_ref()
    }

    #[must_use]
    pub fn settings(&self) -> &SettingsController<Storage, Worker::Target, Registrar> {
        &self.settings
    }

    #[must_use]
    pub fn popup(&self) -> &PopupState {
        &self.popup
    }

    /// Reads again what a window that opens shows.
    pub fn open_popup(&mut self) -> Result<(), String> {
        self.protector.look();
        self.keep_awake_error = None;
        let command = self.popup.open();
        self.worker.send(command)
    }

    /// Applies pending worker events and reports whether the popup state changed.
    pub fn drain_worker_events(&mut self) -> bool {
        let mut changed = false;
        while let Some(event) = self.worker.try_recv() {
            changed |= self.popup.apply(event);
        }
        if changed {
            let monitors = self.popup.monitors().iter().map(|it| &it.summary);
            self.protector.connect(
                monitors
                    .filter_map(|it| Some((it.source_name.clone()?, it.id.clone())))
                    .collect(),
            );
        }
        changed
    }

    /// Lists the monitors again after the displays changed, if OLED protection
    /// treats some unlike the others and so has to know which is where.
    pub fn follow_displays(&mut self) -> Result<(), String> {
        let config = self.settings.active_config();
        if config.is_some_and(|config| !config.protection.monitors.is_empty()) {
            let command = self.popup.open();
            self.worker.send(command)?;
        }
        Ok(())
    }

    pub fn set_input(&mut self, monitor_id: MonitorId, input: InputName) -> Result<(), String> {
        let command = self.popup.request_set(monitor_id, input);
        self.worker.send(command)
    }

    /// Saves through the settings controller, which validates against the
    /// connected stable IDs, persists atomically, reloads the worker, and then
    /// replaces the native shortcut registrations.
    pub fn save(&mut self, candidate: Config) -> Result<SettingsUpdate, SettingsSaveError> {
        let connected_ids = self
            .popup
            .monitors()
            .iter()
            .map(|monitor| monitor.summary.id.clone())
            .collect::<Vec<_>>();
        let result = self.settings.save(candidate, &connected_ids);
        self.protect();
        result
    }

    /// Reads the settings file again, so that edits another program made
    /// become active: the worker, the shortcuts and the protection follow it.
    pub fn reload_settings(&mut self) {
        self.settings.reload();
        self.protect();
    }

    /// Unregisters every shortcut while one is being captured.
    pub fn suspend_shortcuts(&mut self) {
        self.settings.suspend_shortcuts();
    }

    pub fn resume_shortcuts(&mut self) {
        self.settings.resume_shortcuts();
    }

    #[must_use]
    pub fn read_startup(&self) -> StartupPresentation {
        read_startup(&self.startup)
    }

    pub fn change_startup(
        &mut self,
        current: &StartupPresentation,
        enable: bool,
    ) -> StartupPresentation {
        change_startup(&mut self.startup, current, enable)
    }

    pub fn shutdown(mut self) {
        self.worker.shutdown();
    }
}
