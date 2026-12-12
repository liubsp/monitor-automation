//! Monitor inputs, identified by their VCP `0x60` input source value.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{borrow::Cow, fmt, str::FromStr};
use thiserror::Error;

/// One input a monitor can switch to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Input {
    value: u8,
    /// The name and label, unless the input is named by its code.
    naming: Option<(Cow<'static, str>, Cow<'static, str>)>,
}

impl Input {
    /// The input with its standard MCCS name, or named by its code when the
    /// value isn't standard.
    #[must_use]
    pub const fn standard(value: u8) -> Self {
        Self {
            value,
            naming: match standard_naming(value) {
                Some((name, label)) => Some((Cow::Borrowed(name), Cow::Borrowed(label))),
                None => None,
            },
        }
    }

    /// The input named by its code, even when the value is standard.
    #[must_use]
    pub const fn code(value: u8) -> Self {
        Self {
            value,
            naming: None,
        }
    }

    /// An input with a vendor-specific `name` and `label`. The name must be a
    /// valid [`InputName`].
    #[must_use]
    pub const fn named(value: u8, name: &'static str, label: &'static str) -> Self {
        Self {
            value,
            naming: Some((Cow::Borrowed(name), Cow::Borrowed(label))),
        }
    }

    /// An input named at run time, such as by a profile.
    #[must_use]
    pub fn with_name(value: u8, name: InputName, label: String) -> Self {
        Self {
            value,
            naming: Some((Cow::Owned(name.0), Cow::Owned(label))),
        }
    }

    /// The VCP `0x60` value that selects this input.
    #[must_use]
    pub const fn value(&self) -> u8 {
        self.value
    }

    /// The label people see.
    #[must_use]
    pub fn label(&self) -> Cow<'_, str> {
        match &self.naming {
            Some((_, label)) => Cow::Borrowed(label),
            None => Cow::Owned(format!("Input 0x{:02X}", self.value)),
        }
    }

    /// The stable name the command line and configuration use.
    #[must_use]
    pub fn name(&self) -> InputName {
        InputName(match &self.naming {
            Some((name, _)) => name.clone().into_owned(),
            None => format!("input-0x{:02x}", self.value),
        })
    }
}

/// The input source values MCCS defines (VESA MCCS v2.2a, VCP `0x60`). The
/// digital video values 3 and 4 are DVI; HDMI has its own values, 0x11 and 0x12.
const fn standard_naming(value: u8) -> Option<(&'static str, &'static str)> {
    Some(match value {
        0x01 => ("vga-1", "VGA 1"),
        0x02 => ("vga-2", "VGA 2"),
        0x03 => ("dvi-1", "DVI 1"),
        0x04 => ("dvi-2", "DVI 2"),
        0x05 => ("composite-1", "Composite 1"),
        0x06 => ("composite-2", "Composite 2"),
        0x07 => ("s-video-1", "S-Video 1"),
        0x08 => ("s-video-2", "S-Video 2"),
        0x09 => ("tuner-1", "Tuner 1"),
        0x0a => ("tuner-2", "Tuner 2"),
        0x0b => ("tuner-3", "Tuner 3"),
        0x0c => ("component-1", "Component 1"),
        0x0d => ("component-2", "Component 2"),
        0x0e => ("component-3", "Component 3"),
        0x0f => ("displayport-1", "DisplayPort 1"),
        0x10 => ("displayport-2", "DisplayPort 2"),
        0x11 => ("hdmi-1", "HDMI 1"),
        0x12 => ("hdmi-2", "HDMI 2"),
        _ => return None,
    })
}

/// An input's stable name, such as `hdmi-1` or `input-0x1b`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InputName(String);

impl InputName {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for InputName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for InputName {
    type Err = ParseInputNameError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let valid = !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if valid {
            Ok(Self(value.to_owned()))
        } else {
            Err(ParseInputNameError(value.to_owned()))
        }
    }
}

impl Serialize for InputName {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for InputName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error(
    "invalid input name '{0}'; use lowercase ASCII letters, digits, and '-', such as hdmi-1 or input-0x1b"
)]
pub struct ParseInputNameError(String);
