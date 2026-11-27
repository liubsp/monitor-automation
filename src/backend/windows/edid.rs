use crate::identity::MonitorIdentity;
use edid_info::{
    base::{descriptor::monitor::DisplayDescriptor, descriptors::Descriptor},
    edid::Edid,
};
use std::io;
use thiserror::Error;
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

pub fn parse_edid_identity(
    bytes: &[u8],
    os_instance_id: &str,
) -> Result<MonitorIdentity, EdidError> {
    if bytes.len() < 128 {
        return Err(EdidError::TooShort(bytes.len()));
    }
    if bytes[..128]
        .iter()
        .fold(0_u8, |sum, byte| sum.wrapping_add(*byte))
        != 0
    {
        return Err(EdidError::InvalidChecksum);
    }

    let parsed =
        Edid::parse(&bytes[..128]).map_err(|error| EdidError::Parse(format!("{error:?}")))?;
    let base = parsed.base();
    let header = base.header();
    let mut model_name = None;
    let mut serial_number = None;
    for descriptor in base.descriptors().iter() {
        if let Descriptor::Display(monitor) = descriptor {
            match monitor.descriptor() {
                DisplayDescriptor::ProductName(value) if !value.text().is_empty() => {
                    model_name = Some(value.text().to_owned());
                }
                DisplayDescriptor::SerialNumber(value) if !value.text().is_empty() => {
                    serial_number = Some(value.text().to_owned());
                }
                _ => {}
            }
        }
    }

    Ok(MonitorIdentity {
        manufacturer_id: header.manufacturer().iter().collect(),
        product_code: header.product(),
        model_name,
        serial_number,
        numeric_serial: Some(header.serial()),
        os_instance_id: Some(os_instance_id.to_owned()),
    })
}

pub fn load_edid_identity(monitor_device_path: &str) -> Result<MonitorIdentity, EdidLoadError> {
    let instance = device_instance_from_path(monitor_device_path)?;
    let key_path = format!(r"SYSTEM\CurrentControlSet\Enum\{instance}\Device Parameters");
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(&key_path)
        .map_err(|source| EdidLoadError::Registry {
            key: key_path.clone(),
            source,
        })?;
    let value = key
        .get_raw_value("EDID")
        .map_err(|source| EdidLoadError::Registry {
            key: format!(r"{key_path}\EDID"),
            source,
        })?;
    parse_edid_identity(&value.bytes, &instance).map_err(EdidLoadError::Edid)
}

pub fn device_instance_from_path(monitor_device_path: &str) -> Result<String, DevicePathError> {
    let without_prefix = monitor_device_path
        .strip_prefix(r"\\?\")
        .ok_or_else(|| DevicePathError(monitor_device_path.to_owned()))?;
    let mut parts = without_prefix.split('#');
    let enumerator = parts.next();
    let device = parts.next();
    let instance = parts.next();
    if !matches!(enumerator, Some(value) if value.eq_ignore_ascii_case("DISPLAY"))
        || device.is_none_or(str::is_empty)
        || instance.is_none_or(str::is_empty)
    {
        return Err(DevicePathError(monitor_device_path.to_owned()));
    }

    Ok(format!(
        r"DISPLAY\{}\{}",
        device.expect("checked above"),
        instance.expect("checked above")
    ))
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum EdidError {
    #[error("EDID is shorter than 128 bytes: {0}")]
    TooShort(usize),
    #[error("EDID checksum is invalid")]
    InvalidChecksum,
    #[error("failed to parse EDID: {0}")]
    Parse(String),
}

#[derive(Debug, Error)]
pub enum EdidLoadError {
    #[error(transparent)]
    DevicePath(#[from] DevicePathError),
    #[error("failed to read registry key '{key}': {source}")]
    Registry {
        key: String,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Edid(#[from] EdidError),
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("invalid Windows monitor device path '{0}'")]
pub struct DevicePathError(String);
