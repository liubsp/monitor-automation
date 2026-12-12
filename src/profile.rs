//! Optional per-model overrides for monitors whose capabilities leave out
//! input names or report the wrong inputs.

use crate::{identity::MonitorIdentity, input::Input};

#[derive(Clone, Debug)]
pub struct MonitorProfile {
    pub name: String,
    manufacturer_id: String,
    product_code: u16,
    model_name: String,
    input_names: Vec<Input>,
    inputs: Option<Vec<u8>>,
}

impl MonitorProfile {
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        manufacturer_id: impl Into<String>,
        product_code: u16,
        model_name: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            manufacturer_id: manufacturer_id.into(),
            product_code,
            model_name: model_name.into(),
            input_names: Vec::new(),
            inputs: None,
        }
    }

    /// Names vendor-specific input values, replacing their standard or code names.
    #[must_use]
    pub fn with_input_names(mut self, inputs: impl IntoIterator<Item = Input>) -> Self {
        self.input_names.extend(inputs);
        self
    }

    /// The inputs to offer, in order, instead of those the monitor's
    /// capabilities report.
    #[must_use]
    pub fn with_inputs(mut self, values: impl IntoIterator<Item = u8>) -> Self {
        self.inputs = Some(values.into_iter().collect());
        self
    }

    #[must_use]
    pub fn matches(&self, identity: &MonitorIdentity) -> bool {
        identity.manufacturer_id == self.manufacturer_id
            && identity.product_code == self.product_code
            && identity.model_name.as_deref() == Some(self.model_name.as_str())
    }

    /// The input for `value`, with this profile's name when it has one.
    #[must_use]
    pub fn input(&self, value: u8) -> Input {
        self.input_names
            .iter()
            .copied()
            .find(|input| input.value() == value)
            .unwrap_or_else(|| Input::standard(value))
    }

    /// The input values this profile supplies in place of the capabilities.
    #[must_use]
    pub fn inputs(&self) -> Option<&[u8]> {
        self.inputs.as_deref()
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

    /// The input for `value` on the monitor with `identity`.
    #[must_use]
    pub fn input(&self, identity: &MonitorIdentity, value: u8) -> Input {
        self.profile_for(identity)
            .map_or_else(|| Input::standard(value), |profile| profile.input(value))
    }
}

impl Default for ProfileRegistry {
    fn default() -> Self {
        Self::new(vec![
            MonitorProfile::new("ASUS ROG Strix OLED XG32UCWMG", "AUS", 0xAA06, "XG32UCWMG")
                .with_input_names([Input::named(0x1a, "usb-c", "USB-C")]),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::ProfileRegistry;
    use crate::input::InputName;
    use std::collections::BTreeSet;

    #[test]
    fn every_built_in_profile_gives_each_input_value_its_own_valid_config_name() {
        for profile in ProfileRegistry::default().profiles {
            let names = (0..=u8::MAX)
                .map(|value| profile.input(value).name())
                .collect::<BTreeSet<_>>();

            assert_eq!(names.len(), 256, "{} reuses an input name", profile.name);
            for name in names {
                assert_eq!(
                    name.as_str().parse::<InputName>(),
                    Ok(name.clone()),
                    "{}",
                    profile.name
                );
            }
        }
    }
}
