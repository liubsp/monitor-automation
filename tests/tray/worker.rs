use monitor_automation::{
    config::Config,
    identity::{MonitorId, MonitorIdentity},
    monitor::{Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor},
    profile::{Input, MonitorProfile, ProfileRegistry},
    tray::settings::WorkerTarget,
    tray::worker::{Worker, WorkerCommand, WorkerEvent},
};
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::TryRecvError,
    },
    thread::{self, ThreadId},
    time::Duration,
};

#[test]
fn enumeration_stays_on_worker_and_sends_structure_before_individual_reads() {
    let gate = Arc::new(ReadGate::closed());
    let factory_threads = Arc::new(Mutex::new(Vec::new()));
    let devices = devices([0x0f, 0x11]);
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_count_for_worker = Arc::clone(&wake_count);
    let worker = Worker::spawn(
        Config::default(),
        registry(),
        enumerator(
            Arc::clone(&devices),
            Arc::clone(&factory_threads),
            Some(Arc::clone(&gate)),
        ),
        move || {
            wake_count_for_worker.fetch_add(1, Ordering::Relaxed);
        },
    );

    worker
        .send(WorkerCommand::Refresh {
            generation: 7,
            operations: BTreeMap::from([(monitor_id("ONE"), 3), (monitor_id("TWO"), 8)]),
        })
        .expect("refresh command");

    let structure = worker
        .recv_timeout(Duration::from_secs(2))
        .expect("structure before blocked DDC read");
    gate.open();
    assert!(matches!(
        structure,
        WorkerEvent::Structure {
            generation: 7,
            ref monitors,
        } if monitors.len() == 2
    ));
    assert_eq!(
        factory_threads.lock().expect("factory threads").as_slice(),
        &[worker.thread_id()]
    );
    assert_ne!(worker.thread_id(), thread::current().id());

    assert!(matches!(
        worker.recv_timeout(Duration::from_secs(2)).expect("first read"),
        WorkerEvent::InputRead {
            generation: 7,
            operation: 3,
            monitor_id: ref reported_id,
            result: Ok(Some(Input::DisplayPort)),
        } if reported_id == &monitor_id("ONE")
    ));
    assert!(matches!(
        worker.recv_timeout(Duration::from_secs(2)).expect("second read"),
        WorkerEvent::InputRead {
            generation: 7,
            operation: 8,
            monitor_id: ref reported_id,
            result: Ok(Some(Input::Hdmi1)),
        } if reported_id == &monitor_id("TWO")
    ));
    assert!(matches!(worker.try_recv(), Err(TryRecvError::Empty)));
    // The worker wakes after it sends; stopping it waits for the last wake.
    drop(worker);
    assert_eq!(wake_count.load(Ordering::Relaxed), 3);
}

#[test]
fn newer_refreshes_coalesce_between_reads_but_do_not_cancel_a_read_in_progress() {
    let gate = Arc::new(ReadGate::closed());
    let factory_threads = Arc::new(Mutex::new(Vec::new()));
    let devices = devices([0x0f, 0x11, 0x1a]);
    let worker = Worker::spawn(
        Config::default(),
        registry(),
        enumerator(
            Arc::clone(&devices),
            factory_threads,
            Some(Arc::clone(&gate)),
        ),
        || {},
    );
    worker.send(refresh(1)).expect("first refresh");
    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("old structure"),
        WorkerEvent::Structure { generation: 1, .. }
    ));

    worker
        .send(refresh(2))
        .and_then(|()| worker.send(refresh(3)))
        .expect("newer refreshes");
    gate.open();

    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("in-progress old read"),
        WorkerEvent::InputRead { generation: 1, .. }
    ));
    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("new structure"),
        WorkerEvent::Structure { generation: 3, .. }
    ));

    for _ in 0..3 {
        assert!(matches!(
            worker
                .recv_timeout(Duration::from_secs(2))
                .expect("new read"),
            WorkerEvent::InputRead { generation: 3, .. }
        ));
    }
    assert_eq!(
        devices
            .iter()
            .map(|device| device.lock().expect("device").reads)
            .sum::<usize>(),
        4
    );
}

#[test]
fn coalescing_keeps_the_latest_refresh_after_an_interleaved_set() {
    let gate = Arc::new(ReadGate::closed());
    let devices = devices([0x0f, 0x11]);
    let worker = Worker::spawn(
        Config::default(),
        registry(),
        enumerator(
            Arc::clone(&devices),
            Arc::new(Mutex::new(Vec::new())),
            Some(Arc::clone(&gate)),
        ),
        || {},
    );
    worker.send(refresh(1)).expect("first refresh");
    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("old structure"),
        WorkerEvent::Structure { generation: 1, .. }
    ));

    worker.send(refresh(2)).expect("superseded refresh");
    worker
        .send(WorkerCommand::SetInput {
            generation: 2,
            operation: 2,
            monitor_id: monitor_id("ONE"),
            input: Input::UsbC,
        })
        .expect("interleaved set");
    worker.send(refresh(3)).expect("final refresh");
    gate.open();

    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("in-progress old read"),
        WorkerEvent::InputRead { generation: 1, .. }
    ));
    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("set before final refresh"),
        WorkerEvent::SetReadBack {
            generation: 2,
            result: Ok(Some(Input::UsbC)),
            ..
        }
    ));
    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("final structure"),
        WorkerEvent::Structure { generation: 3, .. }
    ));
    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("final read observes set"),
        WorkerEvent::InputRead {
            generation: 3,
            monitor_id: ref reported_id,
            result: Ok(Some(Input::UsbC)),
            ..
        } if reported_id == &monitor_id("ONE")
    ));
}

#[test]
fn set_reenumerates_and_reports_the_actual_read_back_input() {
    let factory_threads = Arc::new(Mutex::new(Vec::new()));
    let devices = devices([0x0f]);
    devices[0].lock().expect("device").read_after_write = Some(0x11);
    let worker = Worker::spawn(
        Config::default(),
        registry(),
        enumerator(Arc::clone(&devices), Arc::clone(&factory_threads), None),
        || {},
    );

    worker
        .send(WorkerCommand::SetInput {
            generation: 4,
            operation: 9,
            monitor_id: monitor_id("ONE"),
            input: Input::UsbC,
        })
        .expect("set command");

    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("set result"),
        WorkerEvent::SetReadBack {
            generation: 4,
            operation: 9,
            result: Ok(Some(Input::Hdmi1)),
            ..
        }
    ));
    assert_eq!(
        devices[0].lock().expect("device").writes,
        vec![(0x60, 0x1a)]
    );
    assert_eq!(factory_threads.lock().expect("factory threads").len(), 1);
}

#[test]
fn read_and_write_errors_are_plain_per_monitor_results() {
    let devices = devices([0x0f]);
    devices[0].lock().expect("device").read_error = Some(DdcError::new("synthetic read failure"));
    let worker = Worker::spawn(
        Config::default(),
        registry(),
        enumerator(Arc::clone(&devices), Arc::new(Mutex::new(Vec::new())), None),
        || {},
    );
    worker.send(refresh(1)).expect("refresh");
    let _structure = worker
        .recv_timeout(Duration::from_secs(2))
        .expect("structure");

    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("read error"),
        WorkerEvent::InputRead {
            result: Err(ref error),
            ..
        } if error.contains("synthetic read failure")
    ));

    devices[0].lock().expect("device").read_error = None;
    devices[0].lock().expect("device").write_error = Some(DdcError::new("synthetic write failure"));
    worker
        .send(WorkerCommand::SetInput {
            generation: 1,
            operation: 2,
            monitor_id: monitor_id("ONE"),
            input: Input::UsbC,
        })
        .expect("set");

    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("write error"),
        WorkerEvent::SetReadBack {
            result: Err(ref error),
            ..
        } if error.contains("synthetic write failure")
    ));
}

#[test]
fn enumeration_error_is_reported_without_crossing_thread_boundaries() {
    let worker = Worker::spawn(
        Config::default(),
        registry(),
        || Err::<Vec<DetectedMonitor>, _>("synthetic enumeration failure"),
        || {},
    );
    worker.send(refresh(5)).expect("refresh");

    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("enumeration error"),
        WorkerEvent::EnumerationError {
            generation: 5,
            ref error,
        } if error == "synthetic enumeration failure"
    ));
}

#[test]
fn configuration_reload_changes_aliases_for_later_refreshes_without_restarting() {
    let devices = devices([0x0f]);
    let mut original = Config::default();
    original
        .set_alias(monitor_id("ONE"), "desk", &[])
        .expect("original alias");
    let worker = Worker::spawn(
        original,
        registry(),
        enumerator(Arc::clone(&devices), Arc::new(Mutex::new(Vec::new())), None),
        || {},
    );
    let worker_thread = worker.thread_id();
    worker.send(refresh(1)).expect("first refresh");
    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("original structure"),
        WorkerEvent::Structure {
            generation: 1,
            ref monitors,
        } if monitors[0].alias.as_deref() == Some("desk")
    ));
    let _original_read = worker
        .recv_timeout(Duration::from_secs(2))
        .expect("original input read");

    let mut replacement = Config::default();
    replacement
        .set_alias(monitor_id("ONE"), "work", &[])
        .expect("replacement alias");
    worker
        .send(WorkerCommand::ReloadConfig(replacement))
        .and_then(|()| worker.send(refresh(2)))
        .expect("reload and refresh");

    assert!(matches!(
        worker
            .recv_timeout(Duration::from_secs(2))
            .expect("updated structure"),
        WorkerEvent::Structure {
            generation: 2,
            ref monitors,
        } if monitors[0].alias.as_deref() == Some("work")
    ));
    assert_eq!(worker.thread_id(), worker_thread);
    let _updated_read = worker
        .recv_timeout(Duration::from_secs(2))
        .expect("updated input read");
}

#[test]
fn cloneable_command_targets_reload_the_owned_worker_without_taking_its_events_or_join() {
    let devices = devices([0x0f]);
    let worker = Worker::spawn(
        Config::default(),
        registry(),
        enumerator(Arc::clone(&devices), Arc::new(Mutex::new(Vec::new())), None),
        || {},
    );
    let mut first_target = worker.command_target();
    let mut second_target = first_target.clone();

    let mut desk = Config::default();
    desk.set_alias(monitor_id("ONE"), "desk", &[]).unwrap();
    first_target.reload_config(desk).unwrap();
    worker.send(refresh(1)).unwrap();
    assert!(matches!(
        worker.recv_timeout(Duration::from_secs(2)).unwrap(),
        WorkerEvent::Structure { ref monitors, .. }
            if monitors[0].alias.as_deref() == Some("desk")
    ));
    let _desk_read = worker.recv_timeout(Duration::from_secs(2)).unwrap();

    let mut work = Config::default();
    work.set_alias(monitor_id("ONE"), "work", &[]).unwrap();
    second_target.reload_config(work).unwrap();
    worker.send(refresh(2)).unwrap();
    assert!(matches!(
        worker.recv_timeout(Duration::from_secs(2)).unwrap(),
        WorkerEvent::Structure { ref monitors, .. }
            if monitors[0].alias.as_deref() == Some("work")
    ));
    let _work_read = worker.recv_timeout(Duration::from_secs(2)).unwrap();
}

fn refresh(generation: u64) -> WorkerCommand {
    WorkerCommand::Refresh {
        generation,
        operations: BTreeMap::new(),
    }
}

fn registry() -> ProfileRegistry {
    ProfileRegistry::new(vec![MonitorProfile::new(
        "Synthetic panel",
        "TST",
        0x1234,
        "PANEL",
        BTreeMap::from([
            (Input::UsbC, 0x1a),
            (Input::DisplayPort, 0x0f),
            (Input::Hdmi1, 0x11),
        ]),
    )])
}

fn enumerator(
    devices: Arc<Vec<Mutex<Device>>>,
    threads: Arc<Mutex<Vec<ThreadId>>>,
    first_read_gate: Option<Arc<ReadGate>>,
) -> impl FnMut() -> Result<Vec<DetectedMonitor>, String> + Send {
    let mut enumeration = 0;
    move || {
        threads
            .lock()
            .expect("factory threads")
            .push(thread::current().id());
        enumeration += 1;
        Ok(devices
            .iter()
            .enumerate()
            .map(|(index, _device)| {
                fake_monitor(
                    ["ONE", "TWO", "THREE"][index],
                    Arc::clone(&devices),
                    index,
                    (enumeration == 1 && index == 0)
                        .then(|| first_read_gate.clone())
                        .flatten(),
                )
            })
            .collect())
    }
}

fn fake_monitor(
    serial: &str,
    devices: Arc<Vec<Mutex<Device>>>,
    index: usize,
    read_gate: Option<Arc<ReadGate>>,
) -> DetectedMonitor {
    let identity = identity(serial);
    DetectedMonitor {
        id: MonitorId::from_identity(&identity),
        identity,
        connection: Connection {
            source_name: "SYNTHETIC".to_owned(),
            target_name: Some("Synthetic target".to_owned()),
        },
        ddc: DdcAccess::Available(Box::new(FakeHandle {
            description: "Synthetic panel".to_owned(),
            devices,
            index,
            read_gate,
            _thread_only: Rc::new(()),
        })),
    }
}

fn devices(values: impl IntoIterator<Item = u16>) -> Arc<Vec<Mutex<Device>>> {
    Arc::new(
        values
            .into_iter()
            .map(|current| {
                Mutex::new(Device {
                    current,
                    read_after_write: None,
                    read_error: None,
                    write_error: None,
                    reads: 0,
                    writes: Vec::new(),
                })
            })
            .collect(),
    )
}

struct Device {
    current: u16,
    read_after_write: Option<u16>,
    read_error: Option<DdcError>,
    write_error: Option<DdcError>,
    reads: usize,
    writes: Vec<(u8, u16)>,
}

struct FakeHandle {
    description: String,
    devices: Arc<Vec<Mutex<Device>>>,
    index: usize,
    read_gate: Option<Arc<ReadGate>>,
    _thread_only: Rc<()>,
}

impl DdcHandle for FakeHandle {
    fn description(&self) -> &str {
        &self.description
    }

    fn capabilities(&mut self) -> Result<String, DdcError> {
        Ok(String::new())
    }

    fn get_vcp_feature(&mut self, code: u8) -> Result<DdcValue, DdcError> {
        assert_eq!(code, 0x60);
        if let Some(gate) = self.read_gate.take() {
            gate.wait();
        }
        let mut device = self.devices[self.index].lock().expect("device");
        device.reads += 1;
        if let Some(error) = device.read_error.clone() {
            return Err(error);
        }
        Ok(DdcValue {
            current: device.current,
            maximum: 0x1a,
        })
    }

    fn set_vcp_feature(&mut self, code: u8, value: u16) -> Result<(), DdcError> {
        let mut device = self.devices[self.index].lock().expect("device");
        if let Some(error) = device.write_error.clone() {
            return Err(error);
        }
        device.writes.push((code, value));
        device.current = device.read_after_write.unwrap_or(value);
        Ok(())
    }
}

struct ReadGate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl ReadGate {
    fn closed() -> Self {
        Self {
            open: Mutex::new(false),
            changed: Condvar::new(),
        }
    }

    fn wait(&self) {
        let mut open = self.open.lock().expect("gate");
        while !*open {
            open = self.changed.wait(open).expect("gate");
        }
    }

    fn open(&self) {
        *self.open.lock().expect("gate") = true;
        self.changed.notify_all();
    }
}

fn monitor_id(serial: &str) -> MonitorId {
    MonitorId::from_identity(&identity(serial))
}

fn identity(serial: &str) -> MonitorIdentity {
    MonitorIdentity {
        manufacturer_id: "TST".to_owned(),
        product_code: 0x1234,
        model_name: Some("PANEL".to_owned()),
        serial_number: Some(serial.to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    }
}
