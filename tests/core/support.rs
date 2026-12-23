//! A monitor without hardware, and the files a test keeps its settings in.

use monitor_automation::{
    app::MonitorService,
    config::{Config, ConfigStore},
    identity::{MonitorId, MonitorIdentity},
    input::Input,
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor, NoHandle},
    profile::ProfileRegistry,
};
use std::sync::{Arc, Mutex, MutexGuard};
use tempfile::TempDir;

/// What a [`Panel`] reports unless a test says otherwise.
pub const CAPABILITIES: &str = "(prot(monitor)type(lcd)vcp(10 12 60(0f 11 1b) b6)mccs_ver(2.2))";
/// Capabilities of a monitor whose input can't be switched.
pub const NO_INPUT_LIST: &str = "(prot(monitor)vcp(10 12))";

/// What a simulated monitor answers over DDC/CI, and what it was asked.
pub struct Ddc {
    pub capabilities: Result<String, DdcError>,
    pub capability_reads: usize,
    pub input: Result<u16, DdcError>,
    pub write_error: Option<DdcError>,
    pub writes: Vec<(u8, u16)>,
}

/// A simulated monitor. It can be detected again and again, as a real one is
/// by each command, and remembers what it was asked.
#[derive(Clone)]
pub struct Panel {
    pub identity: MonitorIdentity,
    no_handle: Option<NoHandle>,
    ddc: Arc<Mutex<Ddc>>,
}

impl Panel {
    /// A monitor no built-in profile knows, on `displayport-1`.
    pub fn new(serial: &str) -> Self {
        Self::with_identity(identity("PANEL", serial))
    }

    pub fn with_identity(identity: MonitorIdentity) -> Self {
        Self {
            identity,
            no_handle: None,
            ddc: Arc::new(Mutex::new(Ddc {
                capabilities: Ok(CAPABILITIES.to_owned()),
                capability_reads: 0,
                // Only the low byte is the input.
                input: Ok(0x010f),
                write_error: None,
                writes: Vec::new(),
            })),
        }
    }

    pub fn reporting(self, capabilities: &str) -> Self {
        self.ddc().capabilities = Ok(capabilities.to_owned());
        self
    }

    pub fn showing(self, raw_input: u16) -> Self {
        self.ddc().input = Ok(raw_input);
        self
    }

    /// Makes every DDC/CI call fail with `error`.
    pub fn failing(self, error: DdcError) -> Self {
        {
            let mut ddc = self.ddc();
            ddc.capabilities = Err(error.clone());
            ddc.input = Err(error.clone());
            ddc.write_error = Some(error);
        }
        self
    }

    /// The system finds the monitor, but gives no DDC/CI access to it.
    pub fn without_handle(mut self, reason: NoHandle) -> Self {
        self.no_handle = Some(reason);
        self
    }

    pub fn id(&self) -> MonitorId {
        MonitorId::from_identity(&self.identity)
    }

    pub fn ddc(&self) -> MutexGuard<'_, Ddc> {
        self.ddc.lock().expect("simulated monitor")
    }

    pub fn detected(&self) -> DetectedMonitor {
        let description = self.identity.model_name.clone().unwrap_or_default();
        let on_desktop = self.no_handle != Some(NoHandle::NotInUse);
        DetectedMonitor {
            id: self.id(),
            identity: self.identity.clone(),
            connection: Connection {
                source_name: on_desktop.then(|| r"\\.\DISPLAY1".to_owned()),
                target_name: Some("DisplayPort".to_owned()),
            },
            ddc: match self.no_handle.clone() {
                Some(reason) => no_access(description, reason),
                None => DdcAccess::Available(Box::new(Handle {
                    description,
                    ddc: Arc::clone(&self.ddc),
                })),
            },
        }
    }
}

fn no_access(description: String, reason: NoHandle) -> DdcAccess {
    match reason {
        NoHandle::Unavailable(error) => DdcAccess::Unavailable { description, error },
        NoHandle::NotInUse => DdcAccess::NotInUse { description },
        NoHandle::Mirrored => DdcAccess::Mirrored { description },
        NoHandle::Ambiguous => DdcAccess::Ambiguous { description },
    }
}

struct Handle {
    description: String,
    ddc: Arc<Mutex<Ddc>>,
}

impl DdcHandle for Handle {
    fn description(&self) -> &str {
        &self.description
    }

    fn capabilities(&mut self) -> Result<String, DdcError> {
        let mut ddc = self.ddc.lock().expect("simulated monitor");
        ddc.capability_reads += 1;
        ddc.capabilities.clone()
    }

    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError> {
        assert_eq!(code, 0x60);
        let input = self.ddc.lock().expect("simulated monitor").input.clone();
        input.map(|current| DdcValue {
            current,
            maximum: 0x1b,
        })
    }

    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError> {
        let mut ddc = self.ddc.lock().expect("simulated monitor");
        if let Some(error) = ddc.write_error.clone() {
            return Err(error);
        }
        ddc.writes.push((code, value));
        Ok(())
    }
}

pub fn identity(model: &str, serial: &str) -> MonitorIdentity {
    MonitorIdentity {
        manufacturer_id: "SYN".to_owned(),
        product_code: 0x0001,
        model_name: Some(model.to_owned()),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    }
}

pub fn service(panels: &[&Panel], config: Config, profiles: ProfileRegistry) -> MonitorService {
    let monitors = panels.iter().map(|panel| panel.detected()).collect();
    MonitorService::new(monitors, config, profiles)
}

pub fn names(inputs: &[Input]) -> Vec<String> {
    inputs
        .iter()
        .map(|input| input.name().to_string())
        .collect()
}

pub fn labels(inputs: &[Input]) -> Vec<String> {
    inputs
        .iter()
        .map(|input| input.label().into_owned())
        .collect()
}

/// Names one of the inputs in [`CAPABILITIES`], in a [`panel_profile`].
pub const NAMES_USB_C: &str = "names: [(value: 0x1B, name: \"usb-c\", label: \"USB-C\")]";

/// A version 1 profiles file with `entries`.
pub fn profiles_file(entries: &str) -> String {
    format!("(version: 1, profiles: [{entries}])")
}

/// A profile for the model [`Panel::new`] makes.
pub fn panel_profile(fields: &str) -> String {
    format!(
        "(name: \"Synthetic panel\", manufacturer_id: \"SYN\", product_code: 0x0001, \
         model_name: \"PANEL\", {fields})"
    )
}

/// A configuration that isn't saved yet, in a folder of its own that lasts as
/// long as the first value.
pub fn config_store() -> (TempDir, ConfigStore) {
    let folder = TempDir::new().expect("temporary directory");
    let store = ConfigStore::at(folder.path().join("config.ron"));
    (folder, store)
}
