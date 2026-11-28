use crate::identity::MonitorId;
use directories_next::ProjectDirs;
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use thiserror::Error;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    #[serde(deserialize_with = "deserialize_aliases")]
    pub aliases: BTreeMap<String, MonitorId>,
}

impl Config {
    pub fn set_alias(
        &mut self,
        target: MonitorId,
        alias: &str,
        connected_ids: &[MonitorId],
    ) -> Result<Option<MonitorId>, ConfigError> {
        validate_alias(alias)?;

        if connected_ids
            .iter()
            .any(|id| id.as_str().eq_ignore_ascii_case(alias))
        {
            return Err(ConfigError::AliasMatchesMonitor(alias.to_owned()));
        }

        Ok(self.aliases.insert(alias.to_owned(), target))
    }

    pub fn remove_alias(&mut self, alias: &str) -> Option<MonitorId> {
        self.aliases.remove(alias)
    }

    #[must_use]
    pub fn resolve_alias(&self, alias: &str) -> Option<&MonitorId> {
        self.aliases.get(alias)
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

    pub fn from_default_location() -> Result<Self, ConfigError> {
        let project_dirs = ProjectDirs::from("", "", "monitor-automation")
            .ok_or(ConfigError::NoConfigDirectory)?;
        Ok(Self::at(project_dirs.config_dir().join("config.ron")))
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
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

        ron::from_str(&contents).map_err(|source| ConfigError::Parse {
            path: self.path.clone(),
            source: Box::new(source),
        })
    }

    pub fn save(&self, config: &Config) -> Result<(), ConfigError> {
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
    #[error("alias must contain only lowercase ASCII letters, digits, '-' or '_': {0}")]
    InvalidAlias(String),
    #[error("alias matches a connected monitor ID: {0}")]
    AliasMatchesMonitor(String),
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

fn deserialize_aliases<'de, D>(deserializer: D) -> Result<BTreeMap<String, MonitorId>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let aliases = BTreeMap::<String, MonitorId>::deserialize(deserializer)?;
    for alias in aliases.keys() {
        validate_alias(alias).map_err(serde::de::Error::custom)?;
    }
    Ok(aliases)
}

fn nonempty_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}
