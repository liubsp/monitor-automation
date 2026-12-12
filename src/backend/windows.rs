pub mod edid;
pub mod topology;

use self::{
    edid::{device_instance_from_path, load_edid_identity},
    topology::{
        GdiMonitorRecord, PathRecord, PhysicalHandleRecord, PhysicalMonitor, TargetRecord,
        TopologyError, associate_topology, inactive_targets,
    },
};
use crate::{
    identity::{MonitorId, MonitorIdentity},
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor},
};
use std::{
    collections::{HashMap, HashSet},
    mem, ptr,
};
use thiserror::Error;
use windows::{
    Win32::{
        Devices::Display::{
            CapabilitiesRequestAndCapabilitiesReply, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
            DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
            DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
            DISPLAYCONFIG_TARGET_DEVICE_NAME, DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY,
            DestroyPhysicalMonitor, DisplayConfigGetDeviceInfo, GetCapabilitiesStringLength,
            GetDisplayConfigBufferSizes, GetNumberOfPhysicalMonitorsFromHMONITOR,
            GetPhysicalMonitorsFromHMONITOR, GetVCPFeatureAndVCPFeatureReply, PHYSICAL_MONITOR,
            QDC_ALL_PATHS, QDC_ONLY_ACTIVE_PATHS, QUERY_DISPLAY_CONFIG_FLAGS, QueryDisplayConfig,
            SetVCPFeature,
        },
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LPARAM, RECT},
        Graphics::Gdi::{
            DISPLAYCONFIG_PATH_ACTIVE, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
            MONITORINFO, MONITORINFOEXW,
        },
    },
    core::{BOOL, Error as WindowsError},
};

/// The connected monitors. A failure that only leaves out the displays
/// Windows isn't using goes to `warn`, and the others are still listed.
pub fn enumerate(warn: &dyn Fn(&str)) -> Result<Vec<DetectedMonitor>, BackendError> {
    let path_details = query_active_paths()?;
    let native_monitors = enumerate_gdi_monitors()?;
    let mut physical_monitors = Vec::new();
    let mut physical_errors = HashMap::new();
    for monitor in &native_monitors {
        match acquire_ddc_handles(monitor.hmonitor, monitor.record.monitor_handle) {
            Ok(mut handles) => physical_monitors.append(&mut handles),
            Err(error) => {
                physical_errors.insert(monitor.record.monitor_handle, error);
            }
        }
    }
    let path_records = path_details
        .iter()
        .map(|details| details.record.clone())
        .collect::<Vec<_>>();
    let gdi_records = native_monitors
        .iter()
        .map(|monitor| monitor.record.clone())
        .collect::<Vec<_>>();
    let physical_records = physical_monitors
        .iter()
        .map(|monitor| monitor.record.clone())
        .collect::<Vec<_>>();
    let associations = associate_topology(&path_records, &gdi_records, &physical_records)?;
    let details_by_source = path_details
        .into_iter()
        .map(|details| (details.record.source_name.clone(), details))
        .collect::<HashMap<_, _>>();
    let mut ddc_by_handle = physical_monitors
        .into_iter()
        .map(|monitor| (monitor.record.physical_handle, monitor.handle))
        .collect::<HashMap<_, _>>();

    let mut monitors = associations
        .into_iter()
        .map(|association| {
            let details = &details_by_source
                .get(&association.source_name)
                .expect("association source came from path details")
                .target;
            let identity = identity(details);
            let id = MonitorId::from_identity(&identity);
            let ddc = match association.physical {
                PhysicalMonitor::Handle(physical_handle) => DdcAccess::Available(Box::new(
                    ddc_by_handle
                        .remove(&physical_handle)
                        .expect("association handle came from physical monitor enumeration"),
                )),
                // Its physical monitors' handles are closed when they drop.
                PhysicalMonitor::Mirrored => DdcAccess::Mirrored {
                    description: details.friendly_name.clone(),
                },
                PhysicalMonitor::Ambiguous => DdcAccess::Ambiguous {
                    description: details.friendly_name.clone(),
                },
                PhysicalMonitor::Missing => DdcAccess::Unavailable {
                    description: details.friendly_name.clone(),
                    error: physical_errors
                        .remove(&association.monitor_handle)
                        .unwrap_or_else(|| {
                            DdcError::new("Windows reported no physical DDC/CI monitor")
                        }),
                },
            };

            Ok(DetectedMonitor {
                id,
                identity,
                connection: Connection {
                    source_name: Some(association.source_name),
                    target_name: Some(connection_name(details.output_technology).to_owned()),
                },
                ddc,
            })
        })
        .collect::<Result<Vec<_>, BackendError>>()?;

    // The same monitor on a second cable has the same stable ID; it is
    // already listed by the cable Windows uses.
    let active_ids = monitors
        .iter()
        .map(|monitor| monitor.id.clone())
        .collect::<HashSet<_>>();
    let inactive = query_inactive_targets().unwrap_or_else(|error| {
        warn(&format!(
            "couldn't list the displays Windows isn't using: {error}"
        ));
        Vec::new()
    });
    let inactive = inactive
        .into_iter()
        .filter_map(|details| {
            let identity = identity(&details);
            let id = MonitorId::from_identity(&identity);
            (!active_ids.contains(&id)).then(|| DetectedMonitor {
                id,
                identity,
                connection: Connection {
                    source_name: None,
                    target_name: Some(connection_name(details.output_technology).to_owned()),
                },
                ddc: DdcAccess::NotInUse {
                    description: details.friendly_name,
                },
            })
        })
        .collect::<Vec<_>>();
    monitors.extend(inactive);
    Ok(monitors)
}

/// A display target and what Windows reports about the display on it.
struct TargetDetails {
    device_path: String,
    friendly_name: String,
    product_code: u16,
    manufacturer_code: u16,
    output_technology: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY,
}

struct PathDetails {
    record: PathRecord,
    target: TargetDetails,
}

fn query_active_paths() -> Result<Vec<PathDetails>, BackendError> {
    let paths = query_display_config(QDC_ONLY_ACTIVE_PATHS)?;
    paths
        .iter()
        .map(|path| {
            let source = source_name(path)?;
            let target = target_details(path)?;
            Ok(PathDetails {
                record: PathRecord {
                    source_name: wide_string(&source.viewGdiDeviceName),
                    target_device_path: target.device_path.clone(),
                },
                target,
            })
        })
        .collect()
}

/// The displays that are connected but on no active path, such as the
/// second screen in "PC screen only" mode.
fn query_inactive_targets() -> Result<Vec<TargetDetails>, BackendError> {
    let paths = query_display_config(QDC_ALL_PATHS)?;
    // Every source a target could show is a path of its own, so each target
    // is looked up once. One whose details can't be read is left out.
    let mut looked_up = HashSet::new();
    let (records, mut details): (Vec<_>, Vec<_>) = paths
        .iter()
        .filter(|path| path.targetInfo.targetAvailable.as_bool())
        .filter(|path| {
            let target = &path.targetInfo;
            looked_up.insert((
                target.adapterId.LowPart,
                target.adapterId.HighPart,
                target.id,
                path.flags & DISPLAYCONFIG_PATH_ACTIVE != 0,
            ))
        })
        .filter_map(|path| {
            target_details(path).ok().map(|details| {
                (
                    TargetRecord {
                        target_device_path: details.device_path.clone(),
                        available: true,
                        active: path.flags & DISPLAYCONFIG_PATH_ACTIVE != 0,
                    },
                    Some(details),
                )
            })
        })
        .unzip();
    Ok(inactive_targets(&records)
        .into_iter()
        .filter_map(|index| details[index].take())
        .collect())
}

fn target_details(path: &DISPLAYCONFIG_PATH_INFO) -> Result<TargetDetails, BackendError> {
    let target = target_name(path)?;
    Ok(TargetDetails {
        device_path: wide_string(&target.monitorDevicePath),
        friendly_name: wide_string(&target.monitorFriendlyDeviceName),
        product_code: target.edidProductCodeId,
        manufacturer_code: target.edidManufactureId,
        output_technology: path.targetInfo.outputTechnology,
    })
}

/// The identity from the display's EDID, or else from what Windows reports,
/// the same whether or not the display is in use.
fn identity(details: &TargetDetails) -> MonitorIdentity {
    load_edid_identity(&details.device_path).unwrap_or_else(|_| fallback_identity(details))
}

fn query_display_config(
    flags: QUERY_DISPLAY_CONFIG_FLAGS,
) -> Result<Vec<DISPLAYCONFIG_PATH_INFO>, BackendError> {
    loop {
        let mut path_count = 0;
        let mut mode_count = 0;
        let status =
            unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) };
        check_status("GetDisplayConfigBufferSizes", status.0)?;

        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let status = unsafe {
            QueryDisplayConfig(
                flags,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        if status == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        check_status("QueryDisplayConfig", status.0)?;
        paths.truncate(path_count as usize);
        return Ok(paths);
    }
}

fn source_name(
    path: &DISPLAYCONFIG_PATH_INFO,
) -> Result<DISPLAYCONFIG_SOURCE_DEVICE_NAME, BackendError> {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    check_status("DisplayConfigGetDeviceInfo(source)", status as u32)?;
    Ok(name)
}

fn target_name(
    path: &DISPLAYCONFIG_PATH_INFO,
) -> Result<DISPLAYCONFIG_TARGET_DEVICE_NAME, BackendError> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    check_status("DisplayConfigGetDeviceInfo(target)", status as u32)?;
    Ok(name)
}

struct NativeMonitor {
    record: GdiMonitorRecord,
    hmonitor: HMONITOR,
}

#[derive(Default)]
struct EnumState {
    monitors: Vec<NativeMonitor>,
    error: Option<BackendError>,
}

fn enumerate_gdi_monitors() -> Result<Vec<NativeMonitor>, BackendError> {
    unsafe extern "system" fn callback(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let state = unsafe { &mut *(data.0 as *mut EnumState) };
        match inspect_gdi_monitor(hmonitor) {
            Ok(monitor) => {
                state.monitors.push(monitor);
                BOOL::from(true)
            }
            Err(error) => {
                state.error = Some(error);
                BOOL::from(false)
            }
        }
    }

    let mut state = EnumState::default();
    let data = LPARAM(ptr::addr_of_mut!(state) as isize);
    let succeeded = unsafe { EnumDisplayMonitors(None, None, Some(callback), data) };
    if let Some(error) = state.error {
        return Err(error);
    }
    if !succeeded.as_bool() {
        return Err(BackendError::Windows {
            operation: "EnumDisplayMonitors",
            source: WindowsError::from_thread(),
        });
    }
    Ok(state.monitors)
}

fn inspect_gdi_monitor(hmonitor: HMONITOR) -> Result<NativeMonitor, BackendError> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = mem::size_of::<MONITORINFOEXW>() as u32;
    let succeeded =
        unsafe { GetMonitorInfoW(hmonitor, ptr::addr_of_mut!(info).cast::<MONITORINFO>()) };
    if !succeeded.as_bool() {
        return Err(BackendError::Windows {
            operation: "GetMonitorInfoW",
            source: WindowsError::from_thread(),
        });
    }

    Ok(NativeMonitor {
        record: GdiMonitorRecord {
            source_name: wide_string(&info.szDevice),
            monitor_handle: hmonitor.0 as usize,
        },
        hmonitor,
    })
}

struct NativePhysicalMonitor {
    record: PhysicalHandleRecord,
    handle: WindowsDdcHandle,
}

fn acquire_ddc_handles(
    hmonitor: HMONITOR,
    monitor_handle: usize,
) -> Result<Vec<NativePhysicalMonitor>, DdcError> {
    let mut count = 0;
    unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count) }
        .map_err(|error| ddc_error("GetNumberOfPhysicalMonitorsFromHMONITOR", &error))?;
    if count == 0 {
        return Ok(Vec::new());
    }

    let mut physical = vec![PHYSICAL_MONITOR::default(); count as usize];
    let result = unsafe { GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut physical) };
    let handles = physical
        .iter()
        .filter_map(|physical| {
            let handle = unsafe { ptr::addr_of!(physical.hPhysicalMonitor).read_unaligned() };
            if handle.is_invalid() {
                return None;
            }
            let description = unsafe {
                let description =
                    ptr::addr_of!(physical.szPhysicalMonitorDescription).read_unaligned();
                wide_string(&description)
            };
            Some(NativePhysicalMonitor {
                record: PhysicalHandleRecord {
                    monitor_handle,
                    physical_handle: handle.0 as usize,
                },
                handle: WindowsDdcHandle {
                    handle,
                    description,
                },
            })
        })
        .collect::<Vec<_>>();
    result.map_err(|error| ddc_error("GetPhysicalMonitorsFromHMONITOR", &error))?;
    if handles.len() != count as usize {
        return Err(DdcError::new(format!(
            "GetPhysicalMonitorsFromHMONITOR returned {} valid handles after reporting {count}",
            handles.len()
        )));
    }
    Ok(handles)
}

struct WindowsDdcHandle {
    handle: windows::Win32::Foundation::HANDLE,
    description: String,
}

impl DdcHandle for WindowsDdcHandle {
    fn description(&self) -> &str {
        &self.description
    }

    fn capabilities(&mut self) -> Result<String, DdcError> {
        let mut length = 0;
        check_ddc("GetCapabilitiesStringLength", unsafe {
            GetCapabilitiesStringLength(self.handle, &mut length)
        })?;
        let mut bytes = vec![0_u8; length as usize];
        check_ddc("CapabilitiesRequestAndCapabilitiesReply", unsafe {
            CapabilitiesRequestAndCapabilitiesReply(self.handle, &mut bytes)
        })?;
        if bytes.last() == Some(&0) {
            bytes.pop();
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError> {
        let mut current = 0;
        let mut maximum = 0;
        check_ddc("GetVCPFeatureAndVCPFeatureReply", unsafe {
            GetVCPFeatureAndVCPFeatureReply(
                self.handle,
                code,
                None,
                &mut current,
                Some(&mut maximum),
            )
        })?;
        Ok(DdcValue {
            current: current as u16,
            maximum: maximum as u16,
        })
    }

    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError> {
        check_ddc("SetVCPFeature", unsafe {
            SetVCPFeature(self.handle, code, u32::from(value))
        })
    }
}

impl Drop for WindowsDdcHandle {
    fn drop(&mut self) {
        let _ = unsafe { DestroyPhysicalMonitor(self.handle) };
    }
}

fn check_ddc(operation: &str, result: i32) -> Result<(), DdcError> {
    if result != 0 {
        Ok(())
    } else {
        Err(ddc_error(operation, &WindowsError::from_thread()))
    }
}

/// A failed DDC/CI call, with the Windows error code so that a display that
/// doesn't answer can be told from other failures.
fn ddc_error(operation: &str, error: &WindowsError) -> DdcError {
    DdcError::with_code(
        format!("{operation} failed: {error}"),
        error.code().0 as u32,
    )
}

fn check_status(operation: &'static str, status: u32) -> Result<(), BackendError> {
    if status == ERROR_SUCCESS.0 {
        Ok(())
    } else {
        Err(BackendError::Status {
            operation,
            code: status,
        })
    }
}

fn fallback_identity(details: &TargetDetails) -> MonitorIdentity {
    let instance = device_instance_from_path(&details.device_path)
        .unwrap_or_else(|_| details.device_path.clone());
    MonitorIdentity {
        manufacturer_id: decode_edid_manufacturer(details.manufacturer_code),
        product_code: details.product_code,
        model_name: (!details.friendly_name.is_empty()).then(|| details.friendly_name.clone()),
        serial_number: None,
        numeric_serial: None,
        os_instance_id: Some(instance),
    }
}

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

fn connection_name(technology: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> &'static str {
    match technology {
        value if value == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI => "HDMI",
        value if value == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL => "DisplayPort",
        value if value == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED => {
            "embedded DisplayPort"
        }
        value if value == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL => {
            "DisplayPort USB tunnel"
        }
        value if value == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI => "DVI",
        value if value == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15 => "VGA",
        value if value == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL => "internal",
        _ => "other",
    }
}

fn wide_string(value: &[u16]) -> String {
    let length = value
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(value.len());
    String::from_utf16_lossy(&value[..length])
}

#[derive(Debug, Error)]
pub enum BackendError {
    #[error(transparent)]
    Topology(#[from] TopologyError),
    #[error("{operation} failed with Windows status {code}")]
    Status { operation: &'static str, code: u32 },
    #[error("{operation} failed: {source}")]
    Windows {
        operation: &'static str,
        #[source]
        source: WindowsError,
    },
}
