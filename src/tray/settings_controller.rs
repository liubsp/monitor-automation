//! The active settings: loading them, saving them in one step with what depends
//! on them, and the shortcuts registered from them.

use crate::{
    config::{Config, ConfigStore, ValidationError},
    identity::MonitorId,
    input::InputName,
    shortcut::Shortcut,
    tray::worker::{WorkerCommand, WorkerCommandTarget},
};
use std::path::PathBuf;
use thiserror::Error;

pub trait SettingsStorage {
    fn load(&mut self) -> Result<Config, String>;
    fn save(&mut self, config: &Config) -> Result<(), String>;
    /// Where [`Self::back_up`] copies the stored file.
    fn backup_path(&self) -> PathBuf;
    /// Copies the stored file as it is, before a save replaces it.
    fn back_up(&mut self) -> Result<(), String>;
}

impl SettingsStorage for ConfigStore {
    fn load(&mut self) -> Result<Config, String> {
        ConfigStore::load(self).map_err(|error| error.to_string())
    }

    fn save(&mut self, config: &Config) -> Result<(), String> {
        ConfigStore::save(self, config).map_err(|error| error.to_string())
    }

    fn backup_path(&self) -> PathBuf {
        ConfigStore::backup_path(self)
    }

    fn back_up(&mut self) -> Result<(), String> {
        ConfigStore::back_up(self).map_err(|error| error.to_string())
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
    /// The copy of the unreadable file the save replaced.
    pub backup: Option<PathBuf>,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SettingsSaveError {
    #[error("invalid settings: {0}")]
    Validation(ValidationError),
    #[error("failed to save settings: {0}")]
    Storage(String),
    #[error("The settings file changed on disk. Reopen Settings to see the changes.")]
    Changed,
}

pub struct SettingsController<Storage, WorkerTarget, Registrar> {
    storage: Storage,
    worker: WorkerTarget,
    hotkeys: Registrar,
    active_config: Option<Config>,
    load_error: Option<String>,
    registrations: Vec<ShortcutRegistration>,
    suspended: bool,
}

impl<Storage, Target, Registrar> SettingsController<Storage, Target, Registrar>
where
    Storage: SettingsStorage,
    Target: WorkerTarget,
    Registrar: HotkeyRegistrar,
{
    #[must_use]
    pub fn load(mut storage: Storage, worker: Target, hotkeys: Registrar) -> Self {
        let loaded = storage.load();
        let mut controller = Self {
            storage,
            worker,
            hotkeys,
            active_config: None,
            load_error: None,
            registrations: Vec::new(),
            suspended: false,
        };
        controller.activate(loaded);
        controller
    }

    /// Reads the file again, so that edits made by another program, such as
    /// the command line, become the active settings.
    pub fn reload(&mut self) {
        let loaded = self.storage.load();
        if loaded != self.loaded() {
            self.activate(loaded);
        }
    }

    /// What the file held when it was last read or saved.
    fn loaded(&self) -> Result<Config, String> {
        match (&self.active_config, &self.load_error) {
            (Some(config), _) => Ok(config.clone()),
            (None, error) => Err(error.clone().unwrap_or_default()),
        }
    }

    /// Makes `loaded` the active settings. An unreadable file leaves no
    /// shortcut active, returns the worker to the default settings, and keeps
    /// its error for Settings to show.
    fn activate(&mut self, loaded: Result<Config, String>) {
        match loaded {
            Ok(config) => {
                self.reload_worker(config.clone());
                self.registrations = if self.suspended {
                    Vec::new()
                } else {
                    replace_registrations(&mut self.hotkeys, &config)
                };
                self.active_config = Some(config);
                self.load_error = None;
            }
            Err(error) => {
                self.reload_worker(Config::default());
                self.hotkeys.clear();
                self.registrations.clear();
                self.active_config = None;
                self.load_error = Some(error);
            }
        }
    }

    /// A worker that is gone fails the next listing of the monitors, which says
    /// so.
    fn reload_worker(&mut self, config: Config) {
        let _ = self.worker.reload_config(config);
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
            .map_err(SettingsSaveError::Validation)?;
        // The candidate was built from the active settings, so saving it over
        // a file another program changed since would erase that change.
        if self.storage.load() != self.loaded() {
            return Err(SettingsSaveError::Changed);
        }
        // The file couldn't be read, so it is never replaced without a copy.
        let backup = if self.load_error.is_some() {
            self.storage.back_up().map_err(SettingsSaveError::Storage)?;
            Some(self.storage.backup_path())
        } else {
            None
        };
        self.storage
            .save(&candidate)
            .map_err(SettingsSaveError::Storage)?;

        self.active_config = Some(candidate.clone());
        self.load_error = None;
        let worker_error = self.worker.reload_config(candidate.clone()).err();
        self.suspended = false;
        self.registrations = replace_registrations(&mut self.hotkeys, &candidate);

        Ok(SettingsUpdate {
            worker_error,
            registrations: self.registrations.clone(),
            backup,
        })
    }

    /// Makes one change outside Settings, in the file as it now is and in the
    /// active settings. What another program changed in the file meanwhile
    /// stays there and becomes active when the file is next read. While the
    /// file last read was unreadable, nothing changes: Settings may be open to
    /// replace it, which it does only with a copy.
    pub fn change(&mut self, change: impl Fn(&mut Config)) -> Result<(), String> {
        let mut stored = self.storage.load()?;
        let Some(active) = &mut self.active_config else {
            return Err(SettingsSaveError::Changed.to_string());
        };
        change(&mut stored);
        self.storage.save(&stored)?;
        change(active);
        Ok(())
    }

    /// Where saving over an unreadable file first copies it.
    #[must_use]
    pub fn backup_path(&self) -> PathBuf {
        self.storage.backup_path()
    }

    /// Unregisters every shortcut while one is being captured, so pressing a
    /// configured one reaches the capture rather than switching an input.
    pub fn suspend_shortcuts(&mut self) {
        self.hotkeys.clear();
        self.suspended = true;
    }

    /// Registers the active shortcuts again after [`Self::suspend_shortcuts`].
    pub fn resume_shortcuts(&mut self) {
        if !std::mem::take(&mut self.suspended) {
            return;
        }
        if let Some(config) = &self.active_config {
            self.registrations = replace_registrations(&mut self.hotkeys, config);
        }
    }
}

/// Clears the active shortcuts and registers every shortcut in config.
pub fn replace_registrations<Registrar: HotkeyRegistrar>(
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
