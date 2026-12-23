//! A monitor's identity from its EDID.

use crate::identity::MonitorIdentity;
use edid_info::{
    base::{descriptor::monitor::DisplayDescriptor, descriptors::Descriptor},
    edid::Edid,
};
use thiserror::Error;

/// `os_instance_id` is what the system tells this monitor from others of its
/// model by, for one without a serial number.
pub fn parse_edid_identity(
    bytes: &[u8],
    os_instance_id: Option<&str>,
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
        os_instance_id: os_instance_id.map(str::to_owned),
    })
}

/// The three-letter manufacturer ID from its EDID word, read little-endian.
#[must_use]
pub fn decode_edid_manufacturer(encoded: u16) -> String {
    let encoded = encoded.swap_bytes();
    [
        ((encoded >> 10) & 0x1f) as u8,
        ((encoded >> 5) & 0x1f) as u8,
        (encoded & 0x1f) as u8,
    ]
    .into_iter()
    .map(|value| {
        if (1..=26).contains(&value) {
            char::from(b'A' + value - 1)
        } else {
            '?'
        }
    })
    .collect()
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
