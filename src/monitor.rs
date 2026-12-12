use crate::identity::{MonitorId, MonitorIdentity};
use std::{error::Error, fmt};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    /// The display source Windows shows the monitor on, while it uses it.
    pub source_name: Option<String>,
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
    /// The operating system's error code, when it gave one.
    code: Option<u32>,
}

impl DdcError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: None,
        }
    }

    /// An error with the operating system's error code.
    #[must_use]
    pub fn with_code(message: impl Into<String>, code: u32) -> Self {
        Self {
            message: message.into(),
            code: Some(code),
        }
    }

    /// Whether the display didn't answer at all: Windows reports an I2C
    /// failure, such as `ERROR_GRAPHICS_I2C_ERROR_TRANSMITTING_DATA`, when
    /// nothing replies on the bus DDC/CI uses.
    #[must_use]
    pub fn is_no_response(&self) -> bool {
        // ERROR_GRAPHICS_I2C_NOT_SUPPORTED, _I2C_DEVICE_DOES_NOT_EXIST,
        // _I2C_ERROR_TRANSMITTING_DATA and _I2C_ERROR_RECEIVING_DATA.
        self.code
            .is_some_and(|code| (0xC026_2580..=0xC026_2583).contains(&code))
    }
}

impl fmt::Display for DdcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for DdcError {}

pub trait DdcHandle {
    fn description(&self) -> &str;
    fn capabilities(&mut self) -> Result<String, DdcError>;
    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError>;
    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError>;
}

pub enum DdcAccess {
    Available(Box<dyn DdcHandle>),
    Unavailable {
        description: String,
        error: DdcError,
    },
    /// The display is connected but not part of the desktop, so Windows
    /// gives no DDC/CI access to it.
    NotInUse {
        description: String,
    },
}

/// Why a monitor has no DDC/CI handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoHandle {
    Unavailable(DdcError),
    NotInUse,
}

impl DdcAccess {
    #[must_use]
    pub fn description(&self) -> &str {
        match self {
            Self::Available(handle) => handle.description(),
            Self::Unavailable { description, .. } | Self::NotInUse { description } => description,
        }
    }

    pub fn handle_mut(&mut self) -> Result<&mut (dyn DdcHandle + '_), NoHandle> {
        match self {
            Self::Available(handle) => Ok(handle.as_mut()),
            Self::Unavailable { error, .. } => Err(NoHandle::Unavailable(error.clone())),
            Self::NotInUse { .. } => Err(NoHandle::NotInUse),
        }
    }

    #[must_use]
    pub fn error(&self) -> Option<&DdcError> {
        match self {
            Self::Unavailable { error, .. } => Some(error),
            Self::Available(_) | Self::NotInUse { .. } => None,
        }
    }

    /// Whether the display is part of the desktop.
    #[must_use]
    pub fn in_use(&self) -> bool {
        !matches!(self, Self::NotInUse { .. })
    }
}

pub struct DetectedMonitor {
    pub id: MonitorId,
    pub identity: MonitorIdentity,
    pub connection: Connection,
    pub ddc: DdcAccess,
}
