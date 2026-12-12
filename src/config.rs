use crate::{identity::MonitorId, input::InputName, shortcut::Shortcut};
use directories_next::ProjectDirs;
use ron::{extensions::Extensions, ser::PrettyConfig};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use thiserror::Error;

pub const CONFIG_VERSION: u32 = 2;
/// Names a config file to use instead of the default location.
pub const CONFIG_VARIABLE: &str = "MONITOR_AUTOMATION_CONFIG";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Config {
    pub version: u32,
    pub monitors: BTreeMap<MonitorId, MonitorConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            monitors: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitorConfig {
    pub alias: Option<String>,
    pub shortcuts: BTreeMap<InputName, Shortcut>,
}

impl Config {
    pub fn set_alias(
        &mut self,
        target: MonitorId,
        alias: &str,
        connected_ids: &[MonitorId],
    ) -> Result<Option<String>, ConfigError> {
        let mut candidate = self.clone();
        let previous = candidate
            .monitors
            .entry(target)
            .or_default()
            .alias
            .replace(alias.to_owned());
        candidate.validate_with_connected_ids(connected_ids)?;
        *self = candidate;
        Ok(previous)
    }

    pub fn remove_alias(&mut self, alias: &str) -> Option<MonitorId> {
        let target = self.monitors.iter().find_map(|(id, monitor)| {
            (monitor.alias.as_deref() == Some(alias)).then(|| id.clone())
        })?;
        let monitor = self
            .monitors
            .get_mut(&target)
            .expect("alias target came from the monitor map");
        monitor.alias = None;
        if monitor.shortcuts.is_empty() {
            self.monitors.remove(&target);
        }
        Some(target)
    }

    #[must_use]
    pub fn resolve_alias(&self, alias: &str) -> Option<&MonitorId> {
        self.monitors
            .iter()
            .find_map(|(id, monitor)| (monitor.alias.as_deref() == Some(alias)).then_some(id))
    }

    #[must_use]
    pub fn alias_for(&self, monitor_id: &MonitorId) -> Option<&str> {
        self.monitors
            .get(monitor_id)
            .and_then(|monitor| monitor.alias.as_deref())
    }

    #[must_use]
    pub fn monitor_label<'a>(&'a self, monitor_id: &'a MonitorId) -> &'a str {
        self.alias_for(monitor_id)
            .unwrap_or_else(|| monitor_id.as_str())
    }

    pub fn set_shortcut(
        &mut self,
        monitor_id: MonitorId,
        input: InputName,
        shortcut: Shortcut,
    ) -> Result<Option<Shortcut>, ConfigError> {
        let duplicate = self.monitors.iter().any(|(candidate_id, monitor)| {
            monitor.shortcuts.iter().any(|(candidate_input, value)| {
                *value == shortcut && (candidate_id != &monitor_id || *candidate_input != input)
            })
        });
        if duplicate {
            return Err(ConfigError::DuplicateShortcut(shortcut));
        }

        Ok(self
            .monitors
            .entry(monitor_id)
            .or_default()
            .shortcuts
            .insert(input, shortcut))
    }

    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        self.validate_with_connected_ids(&[])
    }

    pub(crate) fn validate_with_connected_ids(
        &self,
        connected_ids: &[MonitorId],
    ) -> Result<(), ConfigError> {
        if self.version != CONFIG_VERSION {
            return Err(ConfigError::InvalidVersion(self.version));
        }

        let mut aliases = BTreeSet::new();
        let mut shortcuts = BTreeSet::new();
        for monitor in self.monitors.values() {
            if let Some(alias) = &monitor.alias {
                validate_alias(alias)?;
                if connected_ids
                    .iter()
                    .any(|id| id.as_str().eq_ignore_ascii_case(alias))
                {
                    return Err(ConfigError::AliasMatchesMonitor(alias.clone()));
                }
                if !aliases.insert(alias) {
                    return Err(ConfigError::DuplicateAlias(alias.clone()));
                }
            }
            for shortcut in monitor.shortcuts.values() {
                if !shortcuts.insert(*shortcut) {
                    return Err(ConfigError::DuplicateShortcut(*shortcut));
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SerializedConfig {
    version: u32,
    monitors: BTreeMap<MonitorId, MonitorConfig>,
}

impl<'de> Deserialize<'de> for Config {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let serialized = SerializedConfig::deserialize(deserializer)?;
        let config = Self {
            version: serialized.version,
            monitors: serialized.monitors,
        };
        config.validate().map_err(serde::de::Error::custom)?;
        Ok(config)
    }
}

/// Only the version of a configuration file, whatever its other fields.
#[derive(Deserialize)]
struct VersionOnly {
    version: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    #[must_use]
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    /// The file named by `MONITOR_AUTOMATION_CONFIG`, for development runs,
    /// or else the default location.
    pub fn from_environment() -> Result<Self, ConfigError> {
        Self::located(std::env::var_os(CONFIG_VARIABLE))
    }

    /// The `override_path` if given and not empty, or else the default location.
    pub fn located(override_path: Option<OsString>) -> Result<Self, ConfigError> {
        match override_path.filter(|path| !path.is_empty()) {
            Some(path) => Ok(Self::at(path.into())),
            None => Self::from_default_location(),
        }
    }

    pub fn from_default_location() -> Result<Self, ConfigError> {
        let project_dirs = ProjectDirs::from("", "", "monitor-automation")
            .ok_or(ConfigError::NoConfigDirectory)?;
        Ok(Self::at(project_dirs.config_dir().join("config.ron")))
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The user's monitor profiles, beside the config file.
    #[must_use]
    pub fn profiles_path(&self) -> PathBuf {
        self.path.with_file_name("profiles.ron")
    }

    /// The file's path with `.bak` added.
    #[must_use]
    pub fn backup_path(&self) -> PathBuf {
        let mut path = self.path.clone().into_os_string();
        path.push(".bak");
        path.into()
    }

    /// Copies the file to [`Self::backup_path`], replacing an older copy.
    pub fn back_up(&self) -> Result<(), ConfigError> {
        let backup = self.backup_path();
        fs::copy(&self.path, &backup)
            .map(drop)
            .map_err(|source| ConfigError::Io {
                path: backup,
                source,
            })
    }

    pub fn load(&self) -> Result<Config, ConfigError> {
        let contents = match fs::read_to_string(&self.path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(source) => {
                return Err(ConfigError::Io {
                    path: self.path.clone(),
                    source,
                });
            }
        };

        // Name the version first, so a file in an older format isn't reported
        // as a field-by-field mismatch.
        let peek = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
        if let Ok(VersionOnly { version }) = peek.from_str(&contents) {
            match version {
                None => return Err(ConfigError::MissingVersion(self.path.clone())),
                Some(version) if version != CONFIG_VERSION => {
                    return Err(ConfigError::UnsupportedVersion {
                        path: self.path.clone(),
                        version,
                    });
                }
                Some(_) => {}
            }
        }
        ron::from_str(&contents).map_err(|source| ConfigError::Parse {
            path: self.path.clone(),
            source: Box::new(source),
        })
    }

    pub fn save(&self, config: &Config) -> Result<(), ConfigError> {
        config.validate()?;
        let parent = nonempty_parent(&self.path);
        fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
            path: parent.to_owned(),
            source,
        })?;

        let serialized = ron::ser::to_string_pretty(config, PrettyConfig::default())
            .map_err(ConfigError::Serialize)?;
        let mut temporary = NamedTempFile::new_in(parent).map_err(|source| ConfigError::Io {
            path: parent.to_owned(),
            source,
        })?;
        temporary
            .write_all(serialized.as_bytes())
            .and_then(|()| temporary.as_file().sync_all())
            .map_err(|source| ConfigError::Io {
                path: temporary.path().to_owned(),
                source,
            })?;

        temporary
            .persist(&self.path)
            .map_err(|error| ConfigError::Io {
                path: self.path.clone(),
                source: error.error,
            })?;
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error(
        "configuration version {0} is unsupported; expected configuration version {CONFIG_VERSION}"
    )]
    InvalidVersion(u32),
    #[error(
        "configuration file {path} has unsupported version {version}; expected configuration version {CONFIG_VERSION}"
    )]
    UnsupportedVersion { path: PathBuf, version: u32 },
    #[error(
        "configuration file {0} has no version; expected configuration version {CONFIG_VERSION}"
    )]
    MissingVersion(PathBuf),
    #[error("alias must contain only lowercase ASCII letters, digits, '-' or '_': {0}")]
    InvalidAlias(String),
    #[error("alias matches a connected monitor ID: {0}")]
    AliasMatchesMonitor(String),
    #[error("alias is already assigned to another monitor: {0}")]
    DuplicateAlias(String),
    #[error("shortcut is assigned more than once: {0}")]
    DuplicateShortcut(Shortcut),
    #[error("the per-user configuration directory is unavailable")]
    NoConfigDirectory,
    #[error("failed to access configuration path {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to parse configuration file {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    #[error("failed to serialize configuration: {0}")]
    Serialize(ron::Error),
}

fn validate_alias(alias: &str) -> Result<(), ConfigError> {
    let valid = !alias.is_empty()
        && alias.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        });
    if valid {
        Ok(())
    } else {
        Err(ConfigError::InvalidAlias(alias.to_owned()))
    }
}

fn nonempty_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}
