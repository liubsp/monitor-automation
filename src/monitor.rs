use crate::identity::{MonitorId, MonitorIdentity};
use std::{error::Error, fmt};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub source_name: String,
    pub target_name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DdcValue {
    pub current: u16,
    pub maximum: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DdcError {
    message: String,
}

impl DdcError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for DdcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for DdcError {}

pub trait DdcHandle: Send {
    fn description(&self) -> &str;
    fn capabilities(&mut self) -> Result<String, DdcError>;
    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError>;
    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError>;
}

pub struct DetectedMonitor {
    pub id: MonitorId,
    pub identity: MonitorIdentity,
    pub connection: Connection,
    pub handle: Box<dyn DdcHandle>,
}
