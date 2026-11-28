use crate::{
    config::Config,
    identity::{MonitorId, MonitorIdentity},
    monitor::{DdcError, DdcValue, DetectedMonitor},
    profile::{Input, ProfileRegistry},
};
use thiserror::Error;

const INPUT_SOURCE_VCP_CODE: u8 = 0x60;

pub struct MonitorService {
    monitors: Vec<DetectedMonitor>,
    config: Config,
    profiles: ProfileRegistry,
}

impl MonitorService {
    #[must_use]
    pub fn new(monitors: Vec<DetectedMonitor>, config: Config, profiles: ProfileRegistry) -> Self {
        Self {
            monitors,
            config,
            profiles,
        }
    }

    #[must_use]
    pub fn list(&self) -> Vec<MonitorSummary> {
        self.monitors
            .iter()
            .map(|monitor| {
                let profile = self.profiles.profile_for(&monitor.identity);
                MonitorSummary {
                    id: monitor.id.clone(),
                    identity: monitor.identity.clone(),
                    description: monitor.ddc.description().to_owned(),
                    source_name: monitor.connection.source_name.clone(),
                    target_name: monitor.connection.target_name.clone(),
                    alias: self.config.alias_for(&monitor.id).map(ToOwned::to_owned),
                    verified_inputs: profile
                        .map(|profile| profile.inputs().collect())
                        .unwrap_or_default(),
                    supported: profile.is_some(),
                    ddc_error: monitor.ddc.error().map(ToString::to_string),
                }
            })
            .collect()
    }

    pub fn get_input(&mut self, selector: &str) -> Result<InputReading, AppError> {
        let index = self.resolve_index(selector)?;
        let monitor_id = self.monitors[index].id.clone();
        let raw_value = self.monitors[index]
            .ddc
            .handle_mut()
            .map_err(|source| AppError::DdcUnavailable {
                monitor_id: monitor_id.clone(),
                source: source.clone(),
            })?
            .get_vcp_feature(INPUT_SOURCE_VCP_CODE)
            .map_err(|source| AppError::Ddc {
                monitor_id: monitor_id.clone(),
                operation: "read VCP 0x60",
                source,
            })?
            .current;
        let input = self
            .profiles
            .profile_for(&self.monitors[index].identity)
            .and_then(|profile| profile.input_for(raw_value));

        Ok(InputReading {
            monitor_id,
            input,
            raw_value,
        })
    }

    pub fn set_input(&mut self, selector: &str, input: Input) -> Result<(), AppError> {
        let index = self.resolve_index(selector)?;
        let monitor = &self.monitors[index];
        let monitor_id = monitor.id.clone();
        let profile = self
            .profiles
            .profile_for(&monitor.identity)
            .ok_or_else(|| AppError::UnsupportedMonitor {
                monitor_id: monitor_id.clone(),
            })?;
        let value = profile
            .value_for(input)
            .ok_or_else(|| AppError::UnverifiedInput {
                monitor_id: monitor_id.clone(),
                input,
            })?;

        self.monitors[index]
            .ddc
            .handle_mut()
            .map_err(|source| AppError::DdcUnavailable {
                monitor_id: monitor_id.clone(),
                source: source.clone(),
            })?
            .set_vcp_feature(INPUT_SOURCE_VCP_CODE, value)
            .map_err(|source| AppError::Ddc {
                monitor_id,
                operation: "write VCP 0x60",
                source,
            })
    }

    pub fn probe(&mut self, selector: &str) -> Result<ProbeResult, AppError> {
        let index = self.resolve_index(selector)?;
        let monitor_id = self.monitors[index].id.clone();
        let handle =
            self.monitors[index]
                .ddc
                .handle_mut()
                .map_err(|source| AppError::DdcUnavailable {
                    monitor_id: monitor_id.clone(),
                    source: source.clone(),
                })?;
        let capabilities = handle.capabilities().map_err(|source| AppError::Ddc {
            monitor_id: monitor_id.clone(),
            operation: "read capabilities",
            source,
        })?;
        let input_source = handle
            .get_vcp_feature(INPUT_SOURCE_VCP_CODE)
            .map_err(|source| AppError::Ddc {
                monitor_id: monitor_id.clone(),
                operation: "read VCP 0x60",
                source,
            })?;

        Ok(ProbeResult {
            monitor_id,
            capabilities,
            input_source,
        })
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorSummary {
    pub id: MonitorId,
    pub identity: MonitorIdentity,
    pub description: String,
    pub source_name: String,
    pub target_name: Option<String>,
    pub alias: Option<String>,
    pub verified_inputs: Vec<Input>,
    pub supported: bool,
    pub ddc_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputReading {
    pub monitor_id: MonitorId,
    pub input: Option<Input>,
    pub raw_value: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeResult {
    pub monitor_id: MonitorId,
    pub capabilities: String,
    pub input_source: DdcValue,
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
    #[error("monitor {monitor_id} has no supported input profile")]
    UnsupportedMonitor { monitor_id: MonitorId },
    #[error("input {input} has not been verified for monitor {monitor_id}")]
    UnverifiedInput { monitor_id: MonitorId, input: Input },
    #[error("DDC/CI is unavailable for monitor {monitor_id}: {source}")]
    DdcUnavailable {
        monitor_id: MonitorId,
        #[source]
        source: DdcError,
    },
    #[error("failed to {operation} on monitor {monitor_id}: {source}")]
    Ddc {
        monitor_id: MonitorId,
        operation: &'static str,
        #[source]
        source: DdcError,
    },
    #[error("failed to write command output: {0}")]
    Output(String),
}
