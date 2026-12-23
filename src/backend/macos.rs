//! Monitors on Apple Silicon Macs. Each external display has a display
//! service in the I/O registry, which gives its EDID and an I2C bus to it.
//! The calls that reach it are private to IOKit: macOS has no public ones for
//! DDC/CI on Apple Silicon.

mod ffi;

use self::ffi::{AvService, OnlineDisplay, RegistryEntry};
use crate::{
    backend::{
        ddcci::{self, Bus, DISPLAY_ADDRESS, HOST_ADDRESS},
        edid::{decode_edid_manufacturer, parse_edid_identity},
    },
    identity::{MonitorId, MonitorIdentity},
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor, NoHandle},
};
use std::{thread, time::Duration};
use thiserror::Error;

#[derive(Debug, Error)]
#[error("{operation} failed with macOS status {code:#x}")]
pub struct BackendError {
    operation: &'static str,
    code: i32,
}

/// The connected monitors: those with a display service, then the displays
/// without one, such as a built-in screen, which DDC/CI can't reach.
pub fn enumerate(warn: &dyn Fn(&str)) -> Result<Vec<DetectedMonitor>, BackendError> {
    let mut displays = ffi::online_displays()?;
    let mut monitors = external_services()?
        .into_iter()
        .filter_map(|service| match service.identity() {
            Some(Ok(identity)) => Some((service, identity)),
            Some(Err(error)) => {
                warn(&format!("couldn't read a display's EDID: {error}"));
                None
            }
            // A service stays behind on a port whose display is gone.
            None => None,
        })
        .map(|(service, identity)| {
            let display = take_display(&mut displays, &identity);
            let description = identity
                .model_name
                .clone()
                .unwrap_or_else(|| "External display".to_owned());
            DetectedMonitor {
                id: MonitorId::from_identity(&identity),
                identity,
                connection: Connection {
                    source_name: display.map(|display| source_name(display.shows)),
                    target_name: service.connection_name(),
                },
                ddc: DdcAccess::Available(Box::new(MacDdcHandle {
                    service: service.av,
                    description,
                })),
            }
        })
        .collect::<Vec<_>>();
    monitors.extend(displays.into_iter().map(without_service));
    Ok(monitors)
}

/// Takes the online display that is the monitor `identity` out of
/// `displays`. The serial number tells monitors of one model apart, but
/// counts only when it matches.
fn take_display(
    displays: &mut Vec<OnlineDisplay>,
    identity: &MonitorIdentity,
) -> Option<OnlineDisplay> {
    let same_model = |display: &OnlineDisplay| {
        display.product == u32::from(identity.product_code)
            && manufacturer(display) == identity.manufacturer_id
    };
    let index = displays
        .iter()
        .position(|display| same_model(display) && Some(display.serial) == identity.numeric_serial)
        .or_else(|| displays.iter().position(same_model))?;
    Some(displays.remove(index))
}

/// What [`Connection`] calls the display with this Core Graphics ID.
pub(crate) fn source_name(id: u32) -> String {
    format!("display {id}")
}

/// The three-letter manufacturer ID, or an empty string when macOS doesn't
/// know it.
fn manufacturer(display: &OnlineDisplay) -> String {
    u16::try_from(display.vendor)
        // CoreGraphics gives the EDID's word in its big-endian order.
        .map(|vendor| decode_edid_manufacturer(vendor.swap_bytes()))
        .unwrap_or_default()
}

fn without_service(display: OnlineDisplay) -> DetectedMonitor {
    let description = if display.built_in {
        "Built-in display"
    } else {
        "Display"
    };
    let identity = MonitorIdentity {
        manufacturer_id: manufacturer(&display),
        // Virtual displays may have numbers wider than an EDID's.
        product_code: display.product as u16,
        model_name: None,
        serial_number: None,
        numeric_serial: Some(display.serial),
        os_instance_id: Some(source_name(display.id)),
    };
    DetectedMonitor {
        id: MonitorId::from_identity(&identity),
        identity,
        connection: Connection {
            source_name: Some(source_name(display.shows)),
            target_name: display.built_in.then(|| "internal".to_owned()),
        },
        ddc: DdcAccess::Missing {
            description: description.to_owned(),
            reason: NoHandle::Unavailable(DdcError::no_response(
                "macOS has no DDC/CI connection for this display",
            )),
        },
    }
}

/// An external display's service, with the name of the display controller it
/// belongs to, such as `dispext0`. Ports outnumber controllers and share them,
/// so the name says nothing lasting about a display.
struct ExternalService {
    av: AvService,
    controller: String,
}

fn external_services() -> Result<Vec<ExternalService>, BackendError> {
    Ok(ffi::services(c"DCPAVServiceProxy")?
        .into_iter()
        .filter(|entry| entry.string(&["Location"]).as_deref() == Some("External"))
        .filter_map(|entry| {
            Some(ExternalService {
                av: AvService::open(&entry)?,
                controller: controller_name(&entry.path()?)?.to_owned(),
            })
        })
        .collect())
}

/// The display controller in a service's registry path, which has a component
/// such as `dispext0:dcpav-service-epic:0`.
fn controller_name(path: &str) -> Option<&str> {
    path.split('/')
        .filter_map(|component| component.split_once(':'))
        .map(|(name, _)| name)
        .find(|name| name.starts_with("disp"))
}

impl ExternalService {
    /// Who the display is, or `None` when no display answers. Monitors of one
    /// model without serial numbers stay alike, and are refused as ambiguous:
    /// macOS names nothing that would tell them apart after a replug.
    fn identity(&self) -> Option<Result<MonitorIdentity, String>> {
        let edid = self.av.edid()?;
        Some(parse_edid_identity(&edid, None).map_err(|error| error.to_string()))
    }

    /// How the display is connected, as its frame buffer reports it.
    fn connection_name(&self) -> Option<String> {
        let controller = format!("/{}@", self.controller);
        let transport = ffi::services(c"IOMobileFramebuffer")
            .ok()?
            .iter()
            .find(|entry| entry.path().is_some_and(|path| path.contains(&controller)))
            .and_then(|entry: &RegistryEntry| entry.string(&["Transport", "Downstream"]))?;
        Some(match transport.as_str() {
            "DP" => "DisplayPort".to_owned(),
            _ => transport,
        })
    }
}

struct MacDdcHandle {
    service: AvService,
    description: String,
}

impl DdcHandle for MacDdcHandle {
    fn description(&self) -> &str {
        &self.description
    }

    fn capabilities(&mut self) -> Result<String, DdcError> {
        ddcci::capabilities(&mut self.service)
    }

    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError> {
        ddcci::get_vcp_feature(&mut self.service, code)
    }

    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError> {
        ddcci::set_vcp_feature(&mut self.service, code, value)
    }
}

impl Bus for AvService {
    fn write(&mut self, message: &[u8]) -> Result<(), String> {
        self.write_i2c(DISPLAY_ADDRESS, HOST_ADDRESS, message)
            .map_err(|error| error.to_string())
    }

    fn read(&mut self, reply: &mut [u8]) -> Result<(), String> {
        self.read_i2c(DISPLAY_ADDRESS, HOST_ADDRESS, reply)
            .map_err(|error| error.to_string())
    }

    fn pause(&mut self, time: Duration) {
        thread::sleep(time);
    }
}
