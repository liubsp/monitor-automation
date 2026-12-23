//! Monitors the worker can list, read and switch, watched by the test.

use crate::support::identity;
use monitor_automation::{
    identity::MonitorId,
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor},
};
use std::{
    rc::Rc,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread::{self, ThreadId},
};

/// Up to three monitors, `ONE`, `TWO` and `THREE`.
#[derive(Clone)]
pub struct Devices {
    devices: Arc<Vec<Mutex<Device>>>,
    /// The thread of each enumeration.
    enumerations: Arc<Mutex<Vec<ThreadId>>>,
}

impl Devices {
    /// One monitor showing each input of `values`.
    pub fn showing(values: impl IntoIterator<Item = u16>) -> Self {
        let device = |current| {
            Mutex::new(Device {
                capabilities: Ok("(prot(monitor)vcp(10 60(1a 0f 11)))".to_owned()),
                capability_reads: 0,
                capabilities_gate: None,
                current,
                read_after_write: None,
                stale_reads_after_write: 0,
                switching: None,
                read_gate: None,
                read_error: None,
                write_error: None,
                reads: 0,
                writes: Vec::new(),
            })
        };
        Self {
            devices: Arc::new(values.into_iter().map(device).collect()),
            enumerations: Arc::default(),
        }
    }

    pub fn get(&self, index: usize) -> MutexGuard<'_, Device> {
        self.devices[index].lock().expect("device")
    }

    /// Holds the first monitor's next input read until the gate opens.
    pub fn hold_first_read(&self) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        self.get(0).read_gate = Some(Arc::clone(&gate));
        gate
    }

    /// How often each monitor's input was read.
    pub fn reads(&self) -> Vec<usize> {
        (0..self.devices.len())
            .map(|index| self.get(index).reads)
            .collect()
    }

    pub fn enumerations(&self) -> Vec<ThreadId> {
        self.enumerations.lock().expect("enumerations").clone()
    }

    /// What the worker calls to list the monitors.
    pub fn enumerator(
        &self,
    ) -> impl FnMut() -> Result<Vec<DetectedMonitor>, String> + Send + 'static {
        let devices = self.clone();
        move || {
            devices
                .enumerations
                .lock()
                .expect("enumerations")
                .push(thread::current().id());
            Ok(["ONE", "TWO", "THREE"][..devices.devices.len()]
                .iter()
                .enumerate()
                .map(|(index, serial)| {
                    let handle = FakeHandle {
                        devices: devices.clone(),
                        index,
                        _thread_only: Rc::new(()),
                    };
                    let ddc = DdcAccess::Available(Box::new(handle));
                    detected(serial, Some("SYNTHETIC"), ddc)
                })
                .collect())
        }
    }
}

/// The monitor `serial`, which the system shows on `source`.
pub fn detected(serial: &str, source: Option<&str>, ddc: DdcAccess) -> DetectedMonitor {
    let identity = identity(serial);
    DetectedMonitor {
        id: MonitorId::from_identity(&identity),
        identity,
        connection: Connection {
            source_name: source.map(str::to_owned),
            target_name: Some("Synthetic target".to_owned()),
        },
        ddc,
    }
}

pub struct Device {
    pub capabilities: Result<String, DdcError>,
    pub capability_reads: usize,
    /// Holds the next capabilities read until it opens.
    pub capabilities_gate: Option<Arc<Gate>>,
    current: u16,
    /// The input a write leads to, where that isn't the written one.
    pub read_after_write: Option<u16>,
    /// How many reads after a write still report the old input, as a monitor
    /// does while it switches.
    pub stale_reads_after_write: usize,
    /// The input being switched to and the stale reads left.
    switching: Option<(u16, usize)>,
    /// Holds the next input read until it opens.
    read_gate: Option<Arc<Gate>>,
    pub read_error: Option<DdcError>,
    pub write_error: Option<DdcError>,
    reads: usize,
    pub writes: Vec<(u8, u16)>,
}

struct FakeHandle {
    devices: Devices,
    index: usize,
    /// Keeps the handle on its thread, as a native one is.
    _thread_only: Rc<()>,
}

impl DdcHandle for FakeHandle {
    fn description(&self) -> &str {
        "Synthetic panel"
    }

    fn capabilities(&mut self) -> Result<String, DdcError> {
        let gate = self.devices.get(self.index).capabilities_gate.take();
        if let Some(gate) = gate {
            gate.wait();
        }
        let mut device = self.devices.get(self.index);
        device.capability_reads += 1;
        device.capabilities.clone()
    }

    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError> {
        assert_eq!(code, 0x60);
        let gate = self.devices.get(self.index).read_gate.take();
        if let Some(gate) = gate {
            gate.wait();
        }
        let mut device = self.devices.get(self.index);
        device.reads += 1;
        if let Some(error) = device.read_error.clone() {
            return Err(error);
        }
        match device.switching {
            Some((target, 0)) => {
                device.current = target;
                device.switching = None;
            }
            Some((target, left)) => device.switching = Some((target, left - 1)),
            None => {}
        }
        Ok(DdcValue {
            current: device.current,
            maximum: 0x1a,
        })
    }

    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError> {
        let mut device = self.devices.get(self.index);
        if let Some(error) = device.write_error.clone() {
            return Err(error);
        }
        device.writes.push((code, value));
        let target = device.read_after_write.unwrap_or(value);
        if device.stale_reads_after_write == 0 {
            device.current = target;
        } else {
            device.switching = Some((target, device.stale_reads_after_write));
        }
        Ok(())
    }
}

/// Closed until the test opens it.
#[derive(Default)]
pub struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn wait(&self) {
        let mut open = self.open.lock().expect("gate");
        while !*open {
            open = self.changed.wait(open).expect("gate");
        }
    }

    pub fn open(&self) {
        *self.open.lock().expect("gate") = true;
        self.changed.notify_all();
    }
}
