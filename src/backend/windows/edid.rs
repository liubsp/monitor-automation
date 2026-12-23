//! A monitor's EDID, which Windows keeps in the registry.

use crate::{
    backend::edid::{EdidError, parse_edid_identity},
    identity::MonitorIdentity,
};
use std::io;
use thiserror::Error;
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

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
    parse_edid_identity(&value.bytes, Some(&instance)).map_err(EdidLoadError::Edid)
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
