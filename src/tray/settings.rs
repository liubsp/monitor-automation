use crate::{
    config::{Config, ConfigStore},
    identity::MonitorId,
    input::InputName,
    shortcut::Shortcut,
    tray::worker::{WorkerCommand, WorkerCommandTarget},
};
use thiserror::Error;

pub trait SettingsStorage {
    fn load(&mut self) -> Result<Config, String>;
    fn save(&mut self, config: &Config) -> Result<(), String>;
}

impl SettingsStorage for ConfigStore {
    fn load(&mut self) -> Result<Config, String> {
        ConfigStore::load(self).map_err(|error| error.to_string())
    }

    fn save(&mut self, config: &Config) -> Result<(), String> {
        ConfigStore::save(self, config).map_err(|error| error.to_string())
    }
}

pub trait WorkerTarget {
    fn reload_config(&mut self, config: Config) -> Result<(), String>;
}

impl WorkerTarget for WorkerCommandTarget {
    fn reload_config(&mut self, config: Config) -> Result<(), String> {
        self.send(WorkerCommand::ReloadConfig(config))
            .map_err(|_| "tray worker is no longer available".to_owned())
    }
}

pub trait HotkeyRegistrar {
    fn clear(&mut self);
    fn register(&mut self, binding: &ShortcutBinding) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShortcutBinding {
    pub monitor_id: MonitorId,
    pub input: InputName,
    pub shortcut: Shortcut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRegistration {
    pub binding: ShortcutBinding,
    pub state: RegistrationState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistrationState {
    Active,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsUpdate {
    pub worker_error: Option<String>,
    pub registrations: Vec<ShortcutRegistration>,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SettingsSaveError {
    #[error("invalid settings: {0}")]
    Validation(String),
    #[error("failed to save settings: {0}")]
    Storage(String),
}

pub struct SettingsController<Storage, WorkerTarget, Registrar> {
    storage: Storage,
    worker: WorkerTarget,
    hotkeys: Registrar,
    active_config: Option<Config>,
    load_error: Option<String>,
    worker_error: Option<String>,
    registrations: Vec<ShortcutRegistration>,
}

impl<Storage, Target, Registrar> SettingsController<Storage, Target, Registrar>
where
    Storage: SettingsStorage,
    Target: WorkerTarget,
    Registrar: HotkeyRegistrar,
{
    #[must_use]
    pub fn load(mut storage: Storage, mut worker: Target, mut hotkeys: Registrar) -> Self {
        match storage.load() {
            Ok(config) => {
                let worker_error = worker.reload_config(config.clone()).err();
                let registrations = replace_registrations(&mut hotkeys, &config);
                Self {
                    storage,
                    worker,
                    hotkeys,
                    active_config: Some(config),
                    load_error: None,
                    worker_error,
                    registrations,
                }
            }
            Err(error) => {
                hotkeys.clear();
                Self {
                    storage,
                    worker,
                    hotkeys,
                    active_config: None,
                    load_error: Some(error),
                    worker_error: None,
                    registrations: Vec::new(),
                }
            }
        }
    }

    #[must_use]
    pub fn active_config(&self) -> Option<&Config> {
        self.active_config.as_ref()
    }

    #[must_use]
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    #[must_use]
    pub fn worker_error(&self) -> Option<&str> {
        self.worker_error.as_deref()
    }

    #[must_use]
    pub fn should_open_settings(&self) -> bool {
        self.load_error.is_some()
    }

    #[must_use]
    pub fn registrations(&self) -> &[ShortcutRegistration] {
        &self.registrations
    }

    pub fn save(
        &mut self,
        candidate: Config,
        connected_ids: &[MonitorId],
    ) -> Result<SettingsUpdate, SettingsSaveError> {
        candidate
            .validate_with_connected_ids(connected_ids)
            .map_err(|error| SettingsSaveError::Validation(error.to_string()))?;
        self.storage
            .save(&candidate)
            .map_err(SettingsSaveError::Storage)?;

        self.active_config = Some(candidate.clone());
        self.load_error = None;
        self.worker_error = self.worker.reload_config(candidate.clone()).err();
        self.registrations = replace_registrations(&mut self.hotkeys, &candidate);

        Ok(SettingsUpdate {
            worker_error: self.worker_error.clone(),
            registrations: self.registrations.clone(),
        })
    }
}

pub(crate) fn replace_registrations<Registrar: HotkeyRegistrar>(
    registrar: &mut Registrar,
    config: &Config,
) -> Vec<ShortcutRegistration> {
    registrar.clear();
    config
        .monitors
        .iter()
        .flat_map(|(monitor_id, monitor)| {
            monitor
                .shortcuts
                .iter()
                .map(move |(input, shortcut)| ShortcutBinding {
                    monitor_id: monitor_id.clone(),
                    input: input.clone(),
                    shortcut: *shortcut,
                })
        })
        .map(|binding| {
            let state = match registrar.register(&binding) {
                Ok(()) => RegistrationState::Active,
                Err(error) => RegistrationState::Failed(error),
            };
            ShortcutRegistration { binding, state }
        })
        .collect()
}
