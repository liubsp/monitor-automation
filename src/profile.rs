//! Optional per-model overrides for monitors whose capabilities leave out
//! input names or report the wrong inputs. Profiles are data: the built-in
//! ones ship in `profiles.ron`, and a user `profiles.ron` beside the config
//! file adds models or replaces a built-in profile for the same model.

use crate::{
    identity::MonitorIdentity,
    input::{Input, InputName},
};
use ron::extensions::Extensions;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};
use thiserror::Error;

pub const PROFILES_VERSION: u32 = 1;

const BUILT_IN_PROFILES: &str = include_str!("../profiles.ron");

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitorProfile {
    name: String,
    manufacturer_id: String,
    product_code: u16,
    /// `None` matches only monitors that report no model name.
    #[serde(default)]
    model_name: Option<String>,
    /// Names for input values, replacing their standard or code names. A
    /// standard value whose name a profile gives to another value falls back
    /// to its code name. Named values the capabilities omit are offered after
    /// the reported ones.
    #[serde(default)]
    names: Vec<NamedInput>,
    /// The inputs to offer, in order, instead of those the capabilities report.
    #[serde(default)]
    inputs: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedInput {
    value: u8,
    name: InputName,
    label: String,
}

impl MonitorProfile {
    /// The name people know the model by.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn matches(&self, identity: &MonitorIdentity) -> bool {
        identity.manufacturer_id == self.manufacturer_id
            && identity.product_code == self.product_code
            && identity.model_name == self.model_name
    }

    /// The input for `value`, with this profile's name when it has one, and
    /// named by its code when the profile gave its standard name away.
    #[must_use]
    pub fn input(&self, value: u8) -> Input {
        if let Some(named) = self.names.iter().find(|named| named.value == value) {
            return Input::with_name(value, named.name.clone(), named.label.clone());
        }
        let standard = Input::standard(value);
        let name = standard.name();
        if self.names.iter().any(|named| named.name == name) {
            Input::code(value)
        } else {
            standard
        }
    }

    /// The input values this profile supplies in place of the capabilities.
    #[must_use]
    pub fn inputs(&self) -> Option<&[u8]> {
        self.inputs.as_deref()
    }

    /// The values to offer for a monitor that reports `reported`: those,
    /// then the named values they leave out.
    #[must_use]
    pub fn complete(&self, mut reported: Vec<u8>) -> Vec<u8> {
        for named in &self.names {
            if !reported.contains(&named.value) {
                reported.push(named.value);
            }
        }
        reported
    }

    fn key(&self) -> (&str, u16, Option<&str>) {
        (
            &self.manufacturer_id,
            self.product_code,
            self.model_name.as_deref(),
        )
    }

    fn validate(&self) -> Result<(), ProfileError> {
        let invalid = |problem: String| ProfileError::Invalid {
            profile: self.name.clone(),
            problem,
        };
        let mut named = BTreeSet::new();
        for input in &self.names {
            if !named.insert(input.value) {
                return Err(invalid(format!("names input 0x{:02X} twice", input.value)));
            }
            if input.label.trim().is_empty() {
                return Err(invalid(format!(
                    "gives input 0x{:02X} an empty label",
                    input.value
                )));
            }
            if let Some(code) = input.name.as_str().strip_prefix("input-0x")
                && input.name != Input::code(input.value).name()
            {
                let holder = (code.len() == 2)
                    .then(|| u8::from_str_radix(code, 16).ok())
                    .flatten()
                    .filter(|value| Input::code(*value).name() == input.name);
                return Err(invalid(match holder {
                    Some(holder) => format!(
                        "names input 0x{:02X} '{}', which is the code name of input 0x{holder:02X}",
                        input.value, input.name
                    ),
                    None => format!(
                        "names input 0x{:02X} '{}', which has the form of a code name; only \
                         input-0x{:02x} may be used for it",
                        input.value, input.name, input.value
                    ),
                }));
            }
        }
        let mut holders = BTreeMap::new();
        for value in 0..=u8::MAX {
            if let Some(other) = holders.insert(self.input(value).name(), value) {
                // Report the value the profile named; a standard or code name
                // is never the one in the wrong.
                let (named_value, holder) = if named.contains(&value) {
                    (value, other)
                } else {
                    (other, value)
                };
                return Err(invalid(format!(
                    "names input 0x{named_value:02X} '{}', which is already the name of input \
                     0x{holder:02X}",
                    self.input(value).name()
                )));
            }
        }
        if let Some(inputs) = &self.inputs {
            let mut listed = BTreeSet::new();
            if let Some(value) = inputs.iter().find(|value| !listed.insert(**value)) {
                return Err(invalid(format!("lists input 0x{value:02X} twice")));
            }
            if let Some(value) = named.difference(&listed).next() {
                return Err(invalid(format!(
                    "names input 0x{value:02X}, which its inputs list leaves out"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProfileRegistry {
    profiles: Vec<MonitorProfile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfilesFile {
    version: u32,
    profiles: Vec<MonitorProfile>,
}

/// Only the version of a profiles file, whatever its other fields.
#[derive(Deserialize)]
struct VersionOnly {
    version: Option<u32>,
}

impl ProfileRegistry {
    /// The profiles that ship with the application.
    #[must_use]
    pub fn built_in() -> Self {
        Self::from_ron(BUILT_IN_PROFILES).expect("the built-in profiles are valid")
    }

    /// The built-in profiles, with those in `user_file` added or replacing a
    /// built-in profile for the same model. A missing file is normal; an
    /// unreadable or invalid one is returned as the error and ignored.
    #[must_use]
    pub fn load(user_file: &Path) -> (Self, Option<ProfilesFileError>) {
        let mut registry = Self::built_in();
        let user = match fs::read_to_string(user_file) {
            Ok(contents) => Self::from_ron(&contents),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return (registry, None),
            Err(error) => Err(ProfileError::Io(error)),
        };
        match user {
            Ok(user) => {
                for profile in user.profiles {
                    registry
                        .profiles
                        .retain(|built_in| built_in.key() != profile.key());
                    registry.profiles.push(profile);
                }
                (registry, None)
            }
            Err(error) => (
                registry,
                Some(ProfilesFileError {
                    path: user_file.to_owned(),
                    error,
                }),
            ),
        }
    }

    /// Reads a profiles file's contents.
    pub fn from_ron(contents: &str) -> Result<Self, ProfileError> {
        let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
        // Name the version first, so a file in another format isn't reported
        // as a field-by-field mismatch.
        if let Ok(VersionOnly { version }) = options.from_str(contents) {
            match version {
                None => return Err(ProfileError::MissingVersion),
                Some(version) if version != PROFILES_VERSION => {
                    return Err(ProfileError::UnsupportedVersion(version));
                }
                Some(_) => {}
            }
        }
        let file: ProfilesFile = options
            .from_str(contents)
            .map_err(|error| ProfileError::Parse(Box::new(error)))?;
        if file.version != PROFILES_VERSION {
            return Err(ProfileError::UnsupportedVersion(file.version));
        }
        let mut models = BTreeSet::new();
        for profile in &file.profiles {
            profile.validate()?;
            if !models.insert(profile.key()) {
                let (manufacturer_id, product_code, model_name) = profile.key();
                return Err(ProfileError::DuplicateModel(format!(
                    "{manufacturer_id} 0x{product_code:04X} {}",
                    model_name.unwrap_or("without a model name")
                )));
            }
        }
        Ok(Self {
            profiles: file.profiles,
        })
    }

    #[must_use]
    pub fn profiles(&self) -> &[MonitorProfile] {
        &self.profiles
    }

    #[must_use]
    pub fn profile_for(&self, identity: &MonitorIdentity) -> Option<&MonitorProfile> {
        self.profiles
            .iter()
            .find(|profile| profile.matches(identity))
    }

    /// The input for `value` on the monitor with `identity`.
    #[must_use]
    pub fn input(&self, identity: &MonitorIdentity, value: u8) -> Input {
        self.profile_for(identity)
            .map_or_else(|| Input::standard(value), |profile| profile.input(value))
    }
}

#[derive(Debug, Error)]
pub enum ProfileError {
    #[error("the profiles have no version; expected profiles version {PROFILES_VERSION}")]
    MissingVersion,
    #[error("profiles version {0} is unsupported; expected profiles version {PROFILES_VERSION}")]
    UnsupportedVersion(u32),
    #[error("{0}")]
    Parse(Box<ron::error::SpannedError>),
    #[error("profile '{profile}' {problem}")]
    Invalid { profile: String, problem: String },
    #[error("more than one profile is for the model {0}")]
    DuplicateModel(String),
    #[error("{0}")]
    Io(io::Error),
}

/// A user profiles file that was ignored.
#[derive(Debug, Error)]
#[error("monitor profiles file {path} was ignored: {error}")]
pub struct ProfilesFileError {
    pub path: PathBuf,
    #[source]
    pub error: ProfileError,
}
