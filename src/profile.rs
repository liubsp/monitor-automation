use crate::identity::MonitorIdentity;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, str::FromStr};
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Input {
    #[serde(rename = "usb-c")]
    UsbC,
    #[serde(rename = "displayport")]
    DisplayPort,
    #[serde(rename = "hdmi-1")]
    Hdmi1,
    #[serde(rename = "hdmi-2")]
    Hdmi2,
}

impl Input {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UsbC => "usb-c",
            Self::DisplayPort => "displayport",
            Self::Hdmi1 => "hdmi-1",
            Self::Hdmi2 => "hdmi-2",
        }
    }

    #[must_use]
    pub const fn native_label(self) -> &'static str {
        match self {
            Self::UsbC => "USB-C",
            Self::DisplayPort => "DisplayPort",
            Self::Hdmi1 => "HDMI 1",
            Self::Hdmi2 => "HDMI 2",
        }
    }
}

impl fmt::Display for Input {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for Input {
    type Err = ParseInputError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "usb-c" => Ok(Self::UsbC),
            "displayport" => Ok(Self::DisplayPort),
            "hdmi-1" => Ok(Self::Hdmi1),
            "hdmi-2" => Ok(Self::Hdmi2),
            _ => Err(ParseInputError(value.to_owned())),
        }
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("unknown input '{0}'")]
pub struct ParseInputError(String);

#[derive(Clone, Debug)]
pub struct MonitorProfile {
    pub name: String,
    manufacturer_id: String,
    product_code: u16,
    model_name: String,
    input_values: BTreeMap<Input, u16>,
}

impl MonitorProfile {
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        manufacturer_id: impl Into<String>,
        product_code: u16,
        model_name: impl Into<String>,
        input_values: BTreeMap<Input, u16>,
    ) -> Self {
        Self {
            name: name.into(),
            manufacturer_id: manufacturer_id.into(),
            product_code,
            model_name: model_name.into(),
            input_values,
        }
    }

    #[must_use]
    pub fn matches(&self, identity: &MonitorIdentity) -> bool {
        identity.manufacturer_id == self.manufacturer_id
            && identity.product_code == self.product_code
            && identity.model_name.as_deref() == Some(self.model_name.as_str())
    }

    #[must_use]
    pub fn value_for(&self, input: Input) -> Option<u16> {
        self.input_values.get(&input).copied()
    }

    #[must_use]
    pub fn input_for(&self, value: u16) -> Option<Input> {
        self.input_values
            .iter()
            .find_map(|(input, candidate)| (*candidate == value).then_some(*input))
    }

    pub fn inputs(&self) -> impl Iterator<Item = Input> + '_ {
        [Input::UsbC, Input::DisplayPort, Input::Hdmi1, Input::Hdmi2]
            .into_iter()
            .filter(|input| self.input_values.contains_key(input))
    }
}

#[derive(Clone, Debug)]
pub struct ProfileRegistry {
    profiles: Vec<MonitorProfile>,
}

impl ProfileRegistry {
    #[must_use]
    pub fn new(profiles: Vec<MonitorProfile>) -> Self {
        Self { profiles }
    }

    #[must_use]
    pub fn profile_for(&self, identity: &MonitorIdentity) -> Option<&MonitorProfile> {
        self.profiles
            .iter()
            .find(|profile| profile.matches(identity))
    }
}

impl Default for ProfileRegistry {
    fn default() -> Self {
        Self::new(vec![MonitorProfile::new(
            "ASUS ROG Strix OLED XG32UCWMG",
            "AUS",
            0xAA06,
            "XG32UCWMG",
            BTreeMap::from([
                (Input::UsbC, 0x1a),
                (Input::DisplayPort, 0x0f),
                (Input::Hdmi1, 0x11),
                (Input::Hdmi2, 0x12),
            ]),
        )])
    }
}
