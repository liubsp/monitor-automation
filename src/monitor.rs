//! A connected monitor as a backend finds it, and the DDC/CI calls the rest of
//! the app makes to it.

use crate::identity::{MonitorId, MonitorIdentity};
use std::{error::Error, fmt};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    /// The display source the system shows the monitor on, while it uses it.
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
    no_response: bool,
}

impl DdcError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            no_response: false,
        }
    }

    /// The error of a display that didn't answer at all.
    #[must_use]
    pub fn no_response(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            no_response: true,
        }
    }

    /// An error with Windows' error code. Windows reports an I2C failure,
    /// such as `ERROR_GRAPHICS_I2C_ERROR_TRANSMITTING_DATA`, when nothing
    /// replies on the bus DDC/CI uses.
    #[must_use]
    pub fn with_code(message: impl Into<String>, code: u32) -> Self {
        Self {
            message: message.into(),
            // ERROR_GRAPHICS_I2C_NOT_SUPPORTED, _I2C_DEVICE_DOES_NOT_EXIST,
            // _I2C_ERROR_TRANSMITTING_DATA and _I2C_ERROR_RECEIVING_DATA.
            no_response: (0xC026_2580..=0xC026_2583).contains(&code),
        }
    }

    /// Whether the display didn't answer at all.
    #[must_use]
    pub fn is_no_response(&self) -> bool {
        self.no_response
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
    Missing {
        description: String,
        reason: NoHandle,
    },
}

/// Why a monitor has no DDC/CI handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoHandle {
    Unavailable(DdcError),
    /// The display is connected but not part of the desktop, so Windows
    /// gives no DDC/CI access to it.
    NotInUse,
    /// Windows shows the same picture on this display as on another, and
    /// doesn't say which DDC/CI handle belongs to which.
    Mirrored,
    /// Windows gives several DDC/CI handles for this display and doesn't say
    /// which is its own.
    Ambiguous,
}

impl DdcAccess {
    #[must_use]
    pub fn description(&self) -> &str {
        match self {
            Self::Available(handle) => handle.description(),
            Self::Missing { description, .. } => description,
        }
    }

    pub fn handle_mut(&mut self) -> Result<&mut (dyn DdcHandle + '_), NoHandle> {
        match self {
            Self::Available(handle) => Ok(handle.as_mut()),
            Self::Missing { reason, .. } => Err(reason.clone()),
        }
    }

    /// Why there is no handle, if there isn't one.
    #[must_use]
    pub fn no_handle(&self) -> Option<&NoHandle> {
        match self {
            Self::Available(_) => None,
            Self::Missing { reason, .. } => Some(reason),
        }
    }
}

pub struct DetectedMonitor {
    pub id: MonitorId,
    pub identity: MonitorIdentity,
    pub connection: Connection,
    pub ddc: DdcAccess,
}
