use crate::{
    identity::MonitorId,
    input::InputName,
    protection::{DIM_PERCENT, MIN_DELAY_SECONDS, Protection},
    shortcut::Shortcut,
};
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
/// The longest alias, in characters.
pub const ALIAS_MAX_CHARS: usize = 64;
/// Names a config file to use instead of the default location.
pub const CONFIG_VARIABLE: &str = "MONITOR_AUTOMATION_CONFIG";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Config {
    pub version: u32,
    pub monitors: BTreeMap<MonitorId, MonitorConfig>,
    /// Left out of the file until it is set up, as a monitor without an
    /// alias or shortcut is.
    #[serde(skip_serializing_if = "Protection::is_default")]
    pub protection: Protection,
    /// The computer doesn't go to sleep while the tray app runs. Left out of
    /// the file while it is off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_awake: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            monitors: BTreeMap::new(),
            protection: Protection::default(),
            keep_awake: false,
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
    /// Gives `target` the alias `alias` with surrounding whitespace trimmed.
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
            .replace(alias.trim().to_owned());
        candidate.validate_with_connected_ids(connected_ids)?;
        *self = candidate;
        Ok(previous)
    }

    /// Removes the alias that matches `alias` ignoring case.
    pub fn remove_alias(&mut self, alias: &str) -> Option<MonitorId> {
        let target = self.resolve_alias(alias)?.clone();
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

    /// The monitor whose alias matches `alias` ignoring case and surrounding
    /// whitespace.
    #[must_use]
    pub fn resolve_alias(&self, alias: &str) -> Option<&MonitorId> {
        let wanted = alias.trim().to_lowercase();
        self.monitors.iter().find_map(|(id, monitor)| {
            monitor
                .alias
                .as_deref()
                .is_some_and(|alias| alias.to_lowercase() == wanted)
                .then_some(id)
        })
    }

    #[must_use]
    pub fn alias_for(&self, monitor_id: &MonitorId) -> Option<&str> {
        self.monitors
            .get(monitor_id)
            .and_then(|monitor| monitor.alias.as_deref())
    }

    pub(crate) fn validate(&self) -> Result<(), ValidationError> {
        self.validate_with_connected_ids(&[])
    }

    /// Checks the settings, treating `connected_ids` as monitor IDs that no
    /// alias may take, besides those the settings name.
    pub fn validate_with_connected_ids(
        &self,
        connected_ids: &[MonitorId],
    ) -> Result<(), ValidationError> {
        if self.version != CONFIG_VERSION {
            return Err(ValidationError::Version(self.version));
        }

        let monitor_ids = self
            .monitors
            .keys()
            .chain(connected_ids)
            .map(|id| id.as_str().to_lowercase())
            .collect::<BTreeSet<_>>();
        let mut aliases = BTreeSet::new();
        let mut shortcuts = BTreeSet::new();
        for monitor in self.monitors.values() {
            if let Some(alias) = &monitor.alias {
                let folded = alias.to_lowercase();
                let problem = alias_problem(alias).or_else(|| {
                    if monitor_ids.contains(&folded) {
                        Some(AliasProblem::MonitorId)
                    } else if !aliases.insert(folded) {
                        Some(AliasProblem::Duplicate)
                    } else {
                        None
                    }
                });
                if let Some(problem) = problem {
                    return Err(ValidationError::Alias {
                        alias: alias.clone(),
                        problem,
                    });
                }
            }
            for shortcut in monitor.shortcuts.values() {
                if !shortcuts.insert(*shortcut) {
                    return Err(ValidationError::DuplicateShortcut(*shortcut));
                }
            }
        }
        if let Some(delay) = self
            .protection
            .delays()
            .find(|delay| *delay < MIN_DELAY_SECONDS)
        {
            return Err(ValidationError::ProtectionDelay(delay));
        }
        let percent = self.protection.dimming.percent;
        if !DIM_PERCENT.contains(&percent) {
            return Err(ValidationError::DimPercent(percent));
        }
        Ok(())
    }
}

/// Why settings can't be saved as they are.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ValidationError {
    #[error(
        "configuration version {0} is unsupported; expected configuration version {CONFIG_VERSION}"
    )]
    Version(u32),
    #[error("alias '{alias}' can't be used: {problem}")]
    Alias {
        alias: String,
        problem: AliasProblem,
    },
    #[error("shortcut is assigned more than once: {0}")]
    DuplicateShortcut(Shortcut),
    #[error(
        "the screen can't go black or turn off after {0} seconds; the least is {MIN_DELAY_SECONDS}"
    )]
    ProtectionDelay(u32),
    #[error(
        "the screen can't dim by {0} percent; it takes {least} to {most}",
        least = DIM_PERCENT.start(),
        most = DIM_PERCENT.end()
    )]
    DimPercent(u32),
}

/// Why a name can't be an alias. The messages are for people.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum AliasProblem {
    #[error("A name can't be empty.")]
    Empty,
    #[error("A name can't start or end with a space.")]
    Untrimmed,
    #[error("A name can't contain tabs, line breaks or other control characters.")]
    ControlCharacter,
    #[error("A name can't be longer than {ALIAS_MAX_CHARS} characters.")]
    TooLong,
    #[error("A monitor ID can't be used as a name.")]
    MonitorId,
    #[error("Another monitor already uses this name.")]
    Duplicate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SerializedConfig {
    version: u32,
    monitors: BTreeMap<MonitorId, MonitorConfig>,
    #[serde(default)]
    protection: Protection,
    #[serde(default)]
    keep_awake: bool,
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
            protection: serialized.protection,
            keep_awake: serialized.keep_awake,
        };
        config.validate().map_err(serde::de::Error::custom)?;
        Ok(config)
    }
}

/// Checks the `version` of a RON file before the whole file is parsed, so a
/// file in another format is reported by its version rather than as a
/// field-by-field mismatch. Contents that aren't a struct pass, for the full
/// parse to report.
pub(crate) fn check_version<E>(
    contents: &str,
    expected: u32,
    missing: impl FnOnce() -> E,
    unsupported: impl FnOnce(u32) -> E,
) -> Result<(), E> {
    /// Only the version, whatever the other fields.
    #[derive(Deserialize)]
    struct VersionOnly {
        version: Option<u32>,
    }

    let peek = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
    match peek.from_str(contents) {
        Ok(VersionOnly { version: None }) => Err(missing()),
        Ok(VersionOnly {
            version: Some(version),
        }) if version != expected => Err(unsupported(version)),
        _ => Ok(()),
    }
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

    /// The file named by `MONITOR_AUTOMATION_CONFIG`, or else the default
    /// location.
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

        check_version(
            &contents,
            CONFIG_VERSION,
            || ConfigError::MissingVersion(self.path.clone()),
            |version| ConfigError::UnsupportedVersion {
                path: self.path.clone(),
                version,
            },
        )?;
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
    #[error(transparent)]
    Invalid(#[from] ValidationError),
    #[error(
        "configuration file {path} has unsupported version {version}; expected configuration version {CONFIG_VERSION}"
    )]
    UnsupportedVersion { path: PathBuf, version: u32 },
    #[error(
        "configuration file {0} has no version; expected configuration version {CONFIG_VERSION}"
    )]
    MissingVersion(PathBuf),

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

/// What is wrong with `alias` on its own, if anything.
fn alias_problem(alias: &str) -> Option<AliasProblem> {
    if alias.trim().is_empty() {
        Some(AliasProblem::Empty)
    } else if alias.trim() != alias {
        Some(AliasProblem::Untrimmed)
    } else if alias.chars().any(char::is_control) {
        Some(AliasProblem::ControlCharacter)
    } else if alias.chars().count() > ALIAS_MAX_CHARS {
        Some(AliasProblem::TooLong)
    } else {
        None
    }
}

fn nonempty_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}
