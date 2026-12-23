//! What a monitor says it is, and the stable ID made from that.

use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use thiserror::Error;

/// What a monitor's EDID says, with what the system calls it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorIdentity {
    pub manufacturer_id: String,
    pub product_code: u16,
    pub model_name: Option<String>,
    pub serial_number: Option<String>,
    pub numeric_serial: Option<u32>,
    /// The system's own ID for the display where it is connected, which tells
    /// two monitors without a serial number apart.
    pub os_instance_id: Option<String>,
}

/// Names a monitor in the configuration: its maker, its model and a serial
/// part. That is the serial number as text, or else the number the EDID header
/// holds unless it is 0, or else the system's ID, or else `UNIDENTIFIED`. An ID
/// that rests on the system's can change with the connection.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct MonitorId(String);

impl MonitorId {
    #[must_use]
    pub fn from_identity(identity: &MonitorIdentity) -> Self {
        let manufacturer = nonempty_component(&identity.manufacturer_id, "UNKNOWN");
        let model = identity
            .model_name
            .as_deref()
            .map(sanitize_id_component)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| format!("{:04X}", identity.product_code));

        let serial = identity
            .serial_number
            .as_deref()
            .filter(|value| usable_text_serial(value))
            .map(sanitize_id_component)
            .or_else(|| {
                identity
                    .numeric_serial
                    .filter(|serial| *serial != 0)
                    .map(|serial| serial.to_string())
            })
            .or_else(|| {
                identity
                    .os_instance_id
                    .as_deref()
                    .map(sanitize_id_component)
                    .filter(|value| !value.is_empty())
            })
            .unwrap_or_else(|| "UNIDENTIFIED".to_owned());

        Self(format!("{manufacturer}-{model}-{serial}"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for MonitorId {
    type Err = ParseMonitorIdError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let valid_characters = value
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'-');
        let segments = value.split('-').collect::<Vec<_>>();
        let valid_segments =
            segments.len() >= 3 && segments.iter().all(|segment| !segment.is_empty());

        if valid_characters && valid_segments {
            Ok(Self(value.to_owned()))
        } else {
            Err(ParseMonitorIdError(value.to_owned()))
        }
    }
}

impl<'de> Deserialize<'de> for MonitorId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::from_str(&value).map_err(serde::de::Error::custom)
    }
}

impl fmt::Display for MonitorId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("invalid stable monitor ID '{0}'")]
pub struct ParseMonitorIdError(String);

fn sanitize_id_component(value: &str) -> String {
    let mut sanitized = String::with_capacity(value.len());
    let mut needs_separator = false;

    for character in value.trim_matches([' ', '\0']).chars() {
        if character.is_ascii_alphanumeric() {
            if needs_separator && !sanitized.is_empty() {
                sanitized.push('-');
            }
            sanitized.push(character.to_ascii_uppercase());
            needs_separator = false;
        } else {
            needs_separator = true;
        }
    }

    sanitized
}

fn nonempty_component(value: &str, fallback: &str) -> String {
    let value = sanitize_id_component(value);
    if value.is_empty() {
        fallback.to_owned()
    } else {
        value
    }
}

fn usable_text_serial(value: &str) -> bool {
    let value = value.trim_matches([' ', '\0']);
    !value.is_empty() && value != "0" && !sanitize_id_component(value).is_empty()
}
