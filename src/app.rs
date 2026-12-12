use crate::{
    capabilities::{self, InputValues},
    config::Config,
    identity::{MonitorId, MonitorIdentity},
    input::{Input, InputName},
    monitor::{Connection, DdcError, DdcValue, DetectedMonitor, NoHandle},
    profile::ProfileRegistry,
};
use std::{collections::BTreeMap, fmt};
use thiserror::Error;

const INPUT_SOURCE_VCP_CODE: u8 = 0x60;

/// What people are told about a display that doesn't answer DDC/CI.
pub const NO_DDC_RESPONSE: &str = "This display doesn't respond to DDC/CI, so its input can't \
                                   be switched. Some displays have a DDC/CI setting in their menu.";

/// What people are told about a display that Windows isn't using.
pub const NOT_IN_USE: &str =
    "Windows isn't using this display. Turn it on in Display settings to control it.";

/// What people are told about a display Windows shows the same picture on
/// as on another.
pub const DUPLICATED: &str = "Windows is duplicating this display, so its input can't be switched.";

/// What people are told about a display Windows gives several DDC/CI
/// handles for.
pub const AMBIGUOUS_HANDLE: &str = "Windows reports more than one DDC/CI connection for this \
                                    display and doesn't say which is its own, so its input \
                                    can't be switched.";

/// A failure as people read it: a plain sentence, then the error behind it
/// for diagnosis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
    pub detail: Option<String>,
}

impl Problem {
    /// A failed DDC/CI `operation`, or a display that doesn't answer at all.
    #[must_use]
    pub fn ddc(operation: DdcOperation, error: &DdcError) -> Self {
        let message = if error.is_no_response() {
            NO_DDC_RESPONSE
        } else {
            operation.failed()
        };
        Self {
            message: message.to_owned(),
            detail: Some(error.to_string()),
        }
    }

    /// Why a monitor without a DDC/CI handle can't be reached.
    #[must_use]
    pub fn no_handle(reason: &NoHandle) -> Self {
        match reason {
            NoHandle::NotInUse => Self {
                message: NOT_IN_USE.to_owned(),
                detail: None,
            },
            NoHandle::Mirrored => Self {
                message: DUPLICATED.to_owned(),
                detail: None,
            },
            NoHandle::Ambiguous => Self {
                message: AMBIGUOUS_HANDLE.to_owned(),
                detail: None,
            },
            NoHandle::Unavailable(error) => Self {
                message: NO_DDC_RESPONSE.to_owned(),
                detail: Some(error.to_string()),
            },
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)?;
        match &self.detail {
            Some(detail) => write!(formatter, " Details: {detail}"),
            None => Ok(()),
        }
    }
}

/// A DDC/CI call the app makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DdcOperation {
    ReadCapabilities,
    ReadInput,
    WriteInput,
}

impl DdcOperation {
    /// The plain sentence for when it fails.
    #[must_use]
    pub fn failed(self) -> &'static str {
        match self {
            Self::ReadCapabilities => "This monitor's inputs couldn't be read.",
            Self::ReadInput => "The current input couldn't be read.",
            Self::WriteInput => "The input couldn't be switched.",
        }
    }
}

/// The input values each monitor's capabilities report, by stable ID. Failed
/// reads are not kept, so they are tried again. An unreadable input list is
/// tried again too, until the monitor returns the same string twice.
#[derive(Clone, Debug, Default)]
pub struct CapabilityCache {
    input_values: BTreeMap<MonitorId, CachedInputs>,
    /// The last unreadable capabilities string of each monitor.
    unreadable: BTreeMap<MonitorId, String>,
}

#[derive(Clone, Debug)]
enum CachedInputs {
    /// The values, or `None` when the monitor doesn't report input switching.
    Readable(Option<Vec<u8>>),
    Unreadable,
}

pub struct MonitorService {
    monitors: Vec<DetectedMonitor>,
    config: Config,
    profiles: ProfileRegistry,
    capabilities: CapabilityCache,
}

impl MonitorService {
    #[must_use]
    pub fn new(monitors: Vec<DetectedMonitor>, config: Config, profiles: ProfileRegistry) -> Self {
        Self {
            monitors,
            config,
            profiles,
            capabilities: CapabilityCache::default(),
        }
    }

    /// Reuses capabilities an earlier service read, since reading them is slow.
    #[must_use]
    pub fn with_capability_cache(mut self, cache: CapabilityCache) -> Self {
        self.capabilities = cache;
        self
    }

    /// The capabilities read so far, to hand to a later service.
    #[must_use]
    pub fn capability_cache(&self) -> &CapabilityCache {
        &self.capabilities
    }

    /// Summarizes every monitor, reading the capabilities of those not read before.
    pub fn list(&mut self) -> Vec<MonitorSummary> {
        self.list_until(|| false)
            .expect("a list that never stops is complete")
    }

    /// Like [`Self::list`], but asks `stop` before each monitor, since
    /// reading capabilities can take seconds per monitor. `None` once it
    /// says to stop.
    pub fn list_until(&mut self, mut stop: impl FnMut() -> bool) -> Option<Vec<MonitorSummary>> {
        (0..self.monitors.len())
            .map(|index| {
                if stop() {
                    return None;
                }
                let (inputs, input_error) = match self.inputs(index) {
                    Ok(inputs) => (inputs, None),
                    Err(InputsError::NoHandle(_)) => (Vec::new(), None),
                    Err(InputsError::Capabilities(error)) => (Vec::new(), Some(error)),
                };
                let monitor = &self.monitors[index];
                Some(MonitorSummary {
                    id: monitor.id.clone(),
                    identity: monitor.identity.clone(),
                    description: monitor.ddc.description().to_owned(),
                    source_name: monitor.connection.source_name.clone(),
                    target_name: monitor.connection.target_name.clone(),
                    alias: self.config.alias_for(&monitor.id).map(ToOwned::to_owned),
                    inputs,
                    input_error,
                    no_ddc: monitor.ddc.no_handle(),
                })
            })
            .collect()
    }

    pub fn get_input(&mut self, selector: &str) -> Result<InputReading, AppError> {
        let index = self.resolve_index(selector)?;
        let monitor_id = self.monitors[index].id.clone();
        let raw_value = self.monitors[index]
            .ddc
            .handle_mut()
            .map_err(|reason| AppError::NoDdc {
                monitor_id: monitor_id.clone(),
                reason,
            })?
            .get_vcp_feature(INPUT_SOURCE_VCP_CODE)
            .map_err(|source| AppError::Ddc {
                monitor_id: monitor_id.clone(),
                operation: DdcOperation::ReadInput,
                source,
            })?
            .current;

        Ok(InputReading {
            input: self.input(index, input_value(raw_value)),
            monitor_id,
            raw_value,
        })
    }

    /// Switches to the input called `name`, which must be one the monitor offers.
    pub fn set_input(&mut self, selector: &str, name: &InputName) -> Result<(), AppError> {
        let index = self.resolve_index(selector)?;
        let monitor_id = self.monitors[index].id.clone();
        let inputs = self.inputs(index).map_err(|error| match error {
            InputsError::NoHandle(reason) => AppError::NoDdc {
                monitor_id: monitor_id.clone(),
                reason,
            },
            InputsError::Capabilities(source) => AppError::Ddc {
                monitor_id: monitor_id.clone(),
                operation: DdcOperation::ReadCapabilities,
                source,
            },
        })?;
        if inputs.is_empty() {
            return Err(AppError::NoInputSwitching { monitor_id });
        }
        let Some(input) = inputs.iter().find(|input| input.name() == *name) else {
            return Err(AppError::UnknownInput {
                monitor_id,
                input: name.clone(),
                available: inputs
                    .iter()
                    .map(|input| input.name().to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            });
        };

        self.monitors[index]
            .ddc
            .handle_mut()
            .map_err(|reason| AppError::NoDdc {
                monitor_id: monitor_id.clone(),
                reason,
            })?
            .set_vcp_feature(INPUT_SOURCE_VCP_CODE, u16::from(input.value()))
            .map_err(|source| AppError::Ddc {
                monitor_id,
                operation: DdcOperation::WriteInput,
                source,
            })
    }

    /// Reads what it can of the monitor; a read that fails is reported in
    /// the result, so the identity is there even when DDC/CI is not.
    pub fn probe(&mut self, selector: &str) -> Result<ProbeResult, AppError> {
        let index = self.resolve_index(selector)?;
        let monitor = &mut self.monitors[index];
        let (capabilities, input_source) = match monitor.ddc.handle_mut() {
            Ok(handle) => (
                handle
                    .capabilities()
                    .map_err(|error| Problem::ddc(DdcOperation::ReadCapabilities, &error)),
                handle
                    .get_vcp_feature(INPUT_SOURCE_VCP_CODE)
                    .map_err(|error| Problem::ddc(DdcOperation::ReadInput, &error)),
            ),
            Err(reason) => (
                Err(Problem::no_handle(&reason)),
                Err(Problem::no_handle(&reason)),
            ),
        };
        let capabilities = capabilities.map(|text| {
            let inputs = match capabilities::input_values(&text) {
                InputValues::Listed(values) => ProbeInputs::Listed(
                    values
                        .into_iter()
                        .map(|value| self.input(index, value))
                        .collect(),
                ),
                InputValues::NotReported => ProbeInputs::NotReported,
                InputValues::Unreadable => ProbeInputs::Unreadable,
            };
            ProbeCapabilities { text, inputs }
        });
        let monitor = &self.monitors[index];

        Ok(ProbeResult {
            monitor_id: monitor.id.clone(),
            identity: monitor.identity.clone(),
            connection: monitor.connection.clone(),
            capabilities,
            input_source,
        })
    }

    /// The inputs the monitor at `index` offers: its profile's list, or else
    /// the list its capabilities report with the profile's named values they
    /// leave out. Empty when there are none.
    fn inputs(&mut self, index: usize) -> Result<Vec<Input>, InputsError> {
        let monitor = &mut self.monitors[index];
        // A profile's list would offer inputs that can't be reached.
        if let Some(reason @ (NoHandle::NotInUse | NoHandle::Mirrored | NoHandle::Ambiguous)) =
            monitor.ddc.no_handle()
        {
            return Err(InputsError::NoHandle(reason));
        }
        let profile = self.profiles.profile_for(&monitor.identity);
        let profile_values = profile
            .and_then(|profile| profile.inputs())
            .map(<[u8]>::to_vec);
        let values = match profile_values {
            Some(values) => values,
            None => {
                let unreadable = || {
                    InputsError::Capabilities(DdcError::new(
                        "the capabilities have no readable input list",
                    ))
                };
                let cached = self.capabilities.input_values.get(&monitor.id).cloned();
                let values = match cached {
                    Some(CachedInputs::Readable(values)) => values,
                    Some(CachedInputs::Unreadable) => return Err(unreadable()),
                    None => {
                        let handle = monitor.ddc.handle_mut().map_err(InputsError::NoHandle)?;
                        let capabilities =
                            handle.capabilities().map_err(InputsError::Capabilities)?;
                        let values = match capabilities::input_values(&capabilities) {
                            InputValues::Listed(values) => Some(values),
                            InputValues::NotReported => None,
                            // A garbled read may come right the next time, so
                            // only the same string twice is kept as unreadable.
                            InputValues::Unreadable => {
                                let cache = &mut self.capabilities;
                                if cache.unreadable.get(&monitor.id) == Some(&capabilities) {
                                    cache
                                        .input_values
                                        .insert(monitor.id.clone(), CachedInputs::Unreadable);
                                } else {
                                    cache.unreadable.insert(monitor.id.clone(), capabilities);
                                }
                                return Err(unreadable());
                            }
                        };
                        self.capabilities
                            .input_values
                            .insert(monitor.id.clone(), CachedInputs::Readable(values.clone()));
                        values
                    }
                };
                let values = values.unwrap_or_default();
                match profile {
                    Some(profile) => profile.complete(values),
                    None => values,
                }
            }
        };
        Ok(values
            .into_iter()
            .map(|value| self.input(index, value))
            .collect())
    }

    /// The stable ID of the monitor `selector` names.
    pub fn resolve(&self, selector: &str) -> Result<MonitorId, AppError> {
        self.resolve_index(selector)
            .map(|index| self.monitors[index].id.clone())
    }

    #[must_use]
    pub fn alias_for(&self, monitor_id: &MonitorId) -> Option<&str> {
        self.config.alias_for(monitor_id)
    }

    fn input(&self, index: usize, value: u8) -> Input {
        self.profiles.input(&self.monitors[index].identity, value)
    }

    fn resolve_index(&self, selector: &str) -> Result<usize, AppError> {
        match self.matching_indices(selector).as_slice() {
            [index] => return Ok(*index),
            [_, _, ..] => return Err(AppError::AmbiguousMonitor(selector.to_owned())),
            [] => {}
        }

        if let Some(target) = self.config.resolve_alias(selector) {
            return match self.matching_indices(target.as_str()).as_slice() {
                [] => Err(AppError::DisconnectedAlias {
                    alias: selector.to_owned(),
                    monitor_id: target.clone(),
                }),
                [index] => Ok(*index),
                _ => Err(AppError::AmbiguousMonitor(target.to_string())),
            };
        }

        Err(AppError::UnknownMonitor(selector.to_owned()))
    }

    fn matching_indices(&self, stable_id: &str) -> Vec<usize> {
        self.monitors
            .iter()
            .enumerate()
            .filter_map(|(index, monitor)| (monitor.id.as_str() == stable_id).then_some(index))
            .collect()
    }
}

/// The input source value in a VCP `0x60` reading. MCCS puts a non-continuous
/// value in the low byte, and some monitors fill the high byte.
fn input_value(raw_value: u16) -> u8 {
    raw_value.to_le_bytes()[0]
}

enum InputsError {
    NoHandle(NoHandle),
    Capabilities(DdcError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorSummary {
    pub id: MonitorId,
    pub identity: MonitorIdentity,
    pub description: String,
    pub source_name: Option<String>,
    pub target_name: Option<String>,
    pub alias: Option<String>,
    /// The inputs the monitor can switch to, in its order. Empty when it has
    /// no DDC/CI, doesn't report input switching, or its capabilities failed.
    pub inputs: Vec<Input>,
    /// Why the capabilities couldn't be read.
    pub input_error: Option<DdcError>,
    /// Why the monitor has no DDC/CI handle, if it has none.
    pub no_ddc: Option<NoHandle>,
}

impl MonitorSummary {
    /// Whether the display is part of the desktop. One that isn't is
    /// connected but can't be controlled.
    #[must_use]
    pub fn in_use(&self) -> bool {
        self.no_ddc != Some(NoHandle::NotInUse)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputReading {
    pub monitor_id: MonitorId,
    pub input: Input,
    pub raw_value: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeResult {
    pub monitor_id: MonitorId,
    /// What a profile for the monitor matches on.
    pub identity: MonitorIdentity,
    pub connection: Connection,
    pub capabilities: Result<ProbeCapabilities, Problem>,
    pub input_source: Result<DdcValue, Problem>,
}

impl ProbeResult {
    /// The input value the monitor is on, when it could be read.
    #[must_use]
    pub fn current_value(&self) -> Option<u8> {
        self.input_source
            .as_ref()
            .ok()
            .map(|value| input_value(value.current))
    }
}

/// The capabilities string and the inputs it lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeCapabilities {
    pub text: String,
    pub inputs: ProbeInputs,
}

/// What the capabilities say about the inputs, named as the monitor's
/// profile names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeInputs {
    Listed(Vec<Input>),
    /// Well-formed capabilities without an input list.
    NotReported,
    /// An input list that can't be read.
    Unreadable,
}

#[derive(Debug, Error)]
pub enum AppError {
    #[error("unknown monitor or alias '{0}'")]
    UnknownMonitor(String),
    #[error("monitor ID '{0}' matches more than one connected display")]
    AmbiguousMonitor(String),
    #[error("alias '{alias}' points to disconnected monitor {monitor_id}")]
    DisconnectedAlias {
        alias: String,
        monitor_id: MonitorId,
    },
    #[error("monitor {monitor_id} doesn't report input switching")]
    NoInputSwitching { monitor_id: MonitorId },
    #[error("monitor {monitor_id} has no input '{input}'; its inputs are {available}")]
    UnknownInput {
        monitor_id: MonitorId,
        input: InputName,
        available: String,
    },
    #[error("monitor {monitor_id}: {}", self.problem())]
    NoDdc {
        monitor_id: MonitorId,
        reason: NoHandle,
    },
    #[error("monitor {monitor_id}: {}", self.problem())]
    Ddc {
        monitor_id: MonitorId,
        operation: DdcOperation,
        #[source]
        source: DdcError,
    },
    #[error("failed to write command output: {0}")]
    Output(String),
}

impl AppError {
    /// The error as people read it. Errors that already read plainly have no
    /// detail.
    #[must_use]
    pub fn problem(&self) -> Problem {
        match self {
            Self::Ddc {
                operation, source, ..
            } => Problem::ddc(*operation, source),
            Self::NoDdc { reason, .. } => Problem::no_handle(reason),
            other => Problem {
                message: other.to_string(),
                detail: None,
            },
        }
    }
}
