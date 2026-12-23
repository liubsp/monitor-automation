use crate::support::{input_read, monitor_id, set_read_back};
use monitor_automation::{
    app::{DdcOperation, MonitorSummary, NOT_IN_USE, Problem},
    config::Config,
    input::Input,
    monitor::{DdcAccess, DdcError, DetectedMonitor, NoHandle},
    profile::ProfileRegistry,
    tray::settings_controller::WorkerTarget,
    tray::worker::{BetweenReads, CommandQueue, ReadBackWait, Worker, WorkerCommand, WorkerEvent},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError, TryRecvError},
    },
    thread,
    time::Duration,
};

mod device;

use device::{Devices, Gate, detected};

/// How long a test waits for the worker before it fails.
const PATIENCE: Duration = Duration::from_secs(5);

#[test]
fn enumeration_stays_on_worker_and_sends_structure_before_individual_reads() {
    let devices = Devices::showing([0x0f, 0x11]);
    let gate = devices.hold_first_read();
    let wakes = Arc::new(Mutex::new(Vec::new()));
    let worker = Worker::spawn(
        Config::default(),
        ProfileRegistry::default(),
        devices.enumerator(),
        {
            let wakes = Arc::clone(&wakes);
            move || wakes.lock().expect("wakes").push(thread::current().id())
        },
    );

    worker
        .send(WorkerCommand::Refresh {
            generation: 7,
            operations: BTreeMap::from([(monitor_id("ONE"), 3), (monitor_id("TWO"), 8)]),
        })
        .expect("refresh");

    let listed = next_monitors(&worker, 7);
    gate.open();
    assert_eq!(listed.len(), 2);
    assert_eq!(
        next(&worker),
        input_read(7, 3, "ONE", Ok(Input::standard(0x0f)))
    );
    assert_eq!(
        next(&worker),
        input_read(7, 8, "TWO", Ok(Input::standard(0x11)))
    );
    assert_eq!(worker.try_recv(), Err(TryRecvError::Empty));
    // The worker wakes after it sends; stopping it waits for the last wake.
    drop(worker);
    let wakes = wakes.lock().expect("wakes");
    assert_eq!(wakes.len(), 3);
    let worker_thread = wakes[0];
    assert_ne!(worker_thread, thread::current().id());
    assert!(wakes.iter().all(|thread| *thread == worker_thread));
    assert_eq!(devices.enumerations(), [worker_thread]);
}

#[test]
fn newer_refreshes_coalesce_between_reads_but_do_not_cancel_a_read_in_progress() {
    let devices = Devices::showing([0x0f, 0x11, 0x1a]);
    let gate = devices.hold_first_read();
    let worker = spawn(&devices);
    worker.send(refresh(1)).expect("first refresh");
    next_monitors(&worker, 1);

    worker.send(refresh(2)).expect("superseded refresh");
    worker.send(refresh(3)).expect("newest refresh");
    gate.open();

    assert!(
        matches!(next(&worker), WorkerEvent::InputRead { generation: 1, .. }),
        "the read in progress ends"
    );
    next_monitors(&worker, 3);
    for _ in 0..3 {
        assert!(matches!(
            next(&worker),
            WorkerEvent::InputRead { generation: 3, .. }
        ));
    }
    assert_eq!(devices.reads(), [2, 1, 1]);
}

#[test]
fn coalescing_keeps_the_latest_refresh_after_an_interleaved_set() {
    let devices = Devices::showing([0x0f, 0x11]);
    let gate = devices.hold_first_read();
    let worker = spawn(&devices);
    worker.send(refresh(1)).expect("first refresh");
    next_monitors(&worker, 1);

    worker.send(refresh(2)).expect("superseded refresh");
    worker
        .send(set(2, 2, "ONE", "input-0x1a"))
        .expect("interleaved set");
    worker.send(refresh(3)).expect("final refresh");
    gate.open();

    assert!(matches!(
        next(&worker),
        WorkerEvent::InputRead { generation: 1, .. }
    ));
    assert_eq!(
        next(&worker),
        set_read_back(2, 2, "ONE", Ok(Input::standard(0x1a)))
    );
    next_monitors(&worker, 3);
    assert_eq!(
        next(&worker),
        input_read(3, 1, "ONE", Ok(Input::standard(0x1a))),
        "the final read sees the set"
    );
}

#[test]
fn set_reenumerates_and_reports_the_actual_read_back_input() {
    let devices = Devices::showing([0x0f]);
    devices.get(0).read_after_write = Some(0x11);
    let worker = spawn_waiting(&devices, Duration::from_millis(20));

    worker.send(set(4, 9, "ONE", "input-0x1a")).expect("set");

    assert_eq!(
        next(&worker),
        set_read_back(4, 9, "ONE", Ok(Input::standard(0x11)))
    );
    assert_eq!(devices.get(0).writes, [(0x60, 0x1a)]);
    assert_eq!(devices.enumerations().len(), 1);
}

#[test]
fn a_set_waits_for_the_monitor_to_report_the_new_input() {
    let devices = Devices::showing([0x0f]);
    devices.get(0).stale_reads_after_write = 2;
    let worker = spawn_waiting(&devices, Duration::from_secs(2));

    worker.send(set(1, 2, "ONE", "input-0x1a")).expect("set");

    assert_eq!(
        next(&worker),
        set_read_back(1, 2, "ONE", Ok(Input::standard(0x1a)))
    );
    assert_eq!(devices.reads(), [3]);
}

#[test]
fn read_and_write_errors_are_plain_per_monitor_results() {
    let devices = Devices::showing([0x0f]);
    devices.get(0).read_error = Some(DdcError::new("synthetic read failure"));
    let worker = spawn(&devices);
    worker.send(refresh(1)).expect("refresh");
    next_monitors(&worker, 1);

    assert!(matches!(
        next(&worker),
        WorkerEvent::InputRead { result: Err(ref problem), .. }
            if problem.message == DdcOperation::ReadInput.failed()
                && detail(problem).contains("synthetic read failure")
    ));

    devices.get(0).read_error = None;
    devices.get(0).write_error = Some(DdcError::new("synthetic write failure"));
    worker.send(set(1, 2, "ONE", "input-0x1a")).expect("set");

    assert!(matches!(
        next(&worker),
        WorkerEvent::SetReadBack { result: Err(ref problem), .. }
            if problem.message == DdcOperation::WriteInput.failed()
                && detail(problem).contains("synthetic write failure")
    ));
}

#[test]
fn a_shortcut_for_a_display_windows_isnt_using_says_why_it_cant_switch() {
    let worker = spawn_with(Config::default(), || {
        let ddc = DdcAccess::Missing {
            description: "Synthetic TV".to_owned(),
            reason: NoHandle::NotInUse,
        };
        Ok(vec![detected("TV", None, ddc)])
    });

    // A shortcut press sends the same command as a click.
    worker.send(set(1, 2, "TV", "hdmi-1")).expect("set");

    let not_in_use = Problem {
        message: NOT_IN_USE.to_owned(),
        detail: None,
    };
    assert_eq!(next(&worker), set_read_back(1, 2, "TV", Err(not_in_use)));
}

#[test]
fn enumeration_error_is_reported_without_crossing_thread_boundaries() {
    let worker = spawn_with(Config::default(), || {
        Err("synthetic enumeration failure".to_owned())
    });
    worker.send(refresh(5)).expect("refresh");

    assert_eq!(
        next(&worker),
        WorkerEvent::EnumerationError {
            generation: 5,
            error: "synthetic enumeration failure".to_owned(),
        }
    );
}

#[test]
fn a_panic_while_running_a_command_is_reported_and_the_worker_keeps_going() {
    let mut calls = 0;
    let worker = spawn_with(Config::default(), move || {
        calls += 1;
        match calls {
            1 => panic!("synthetic enumeration panic"),
            2 => panic!("synthetic set panic"),
            _ => Ok(Vec::new()),
        }
    });
    worker.send(refresh(5)).expect("refresh");
    worker.send(set(5, 2, "ONE", "input-0x0f")).expect("set");
    worker.send(refresh(6)).expect("later refresh");

    assert!(matches!(
        next(&worker),
        WorkerEvent::EnumerationError { generation: 5, ref error }
            if error.contains("synthetic enumeration panic")
    ));
    assert!(matches!(
        next(&worker),
        WorkerEvent::SetReadBack { generation: 5, operation: 2, result: Err(ref problem), .. }
            if detail(problem).contains("synthetic set panic")
    ));
    next_monitors(&worker, 6);
}

#[test]
fn stop_ends_a_refresh_between_two_monitors_capabilities() {
    let devices = Devices::showing([0x0f, 0x11]);
    let gate = Arc::new(Gate::default());
    devices.get(0).capabilities_gate = Some(Arc::clone(&gate));
    let worker = spawn(&devices);
    worker.send(refresh(1)).expect("refresh");
    worker.send(WorkerCommand::Stop).expect("stop");
    gate.open();

    assert_eq!(
        worker.recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected),
        "the worker stops without finishing the refresh"
    );
    assert_eq!(devices.get(1).capability_reads, 0);
}

#[test]
fn a_configuration_reload_changes_aliases_for_later_refreshes() {
    let named = |alias| {
        let mut config = Config::default();
        config
            .set_alias(monitor_id("ONE"), alias, &[])
            .expect("alias");
        config
    };
    let worker = spawn_with(named("desk"), Devices::showing([0x0f]).enumerator());
    worker.send(refresh(1)).expect("first refresh");
    assert_eq!(next_monitors(&worker, 1)[0].alias.as_deref(), Some("desk"));
    next(&worker);

    let mut target = worker.command_target();
    target.reload_config(named("work")).expect("reload");
    worker.send(refresh(2)).expect("second refresh");

    assert_eq!(next_monitors(&worker, 2)[0].alias.as_deref(), Some("work"));
}

#[test]
fn capabilities_are_read_once_per_monitor_and_reused_by_later_refreshes_and_sets() {
    let devices = Devices::showing([0x0f, 0x11]);
    let worker = spawn(&devices);

    for generation in 1..=3 {
        worker.send(refresh(generation)).expect("refresh");
        let listed = next_monitors(&worker, generation);
        assert!(listed.iter().all(|monitor| monitor.inputs.len() == 3));
        for _ in 0..2 {
            assert!(matches!(
                next(&worker),
                WorkerEvent::InputRead { result: Ok(_), .. }
            ));
        }
    }
    worker.send(set(3, 2, "TWO", "displayport-1")).expect("set");
    assert_eq!(
        next(&worker),
        set_read_back(3, 2, "TWO", Ok(Input::standard(0x0f)))
    );

    assert_eq!(devices.get(0).capability_reads, 1);
    assert_eq!(devices.get(1).capability_reads, 1);
}

#[test]
fn a_failed_capabilities_read_is_retried_at_the_next_enumeration() {
    let devices = Devices::showing([0x0f]);
    devices.get(0).capabilities = Err(DdcError::new("synthetic capabilities failure"));
    let worker = spawn(&devices);

    worker.send(refresh(1)).expect("first refresh");
    let first = next_monitors(&worker, 1).remove(0);
    assert_eq!(first.inputs, []);
    let error = first.input_error.expect("an error").to_string();
    assert!(error.contains("synthetic capabilities failure"), "{error}");

    devices.get(0).capabilities = Ok("(prot(monitor)vcp(60(0f 11)))".to_owned());
    worker.send(refresh(2)).expect("second refresh");
    // A monitor without inputs is not read, so the next event is the new
    // structure.
    let second = next_monitors(&worker, 2).remove(0);
    assert_eq!(
        second.inputs,
        [Input::standard(0x0f), Input::standard(0x11)]
    );
    assert_eq!(second.input_error, None);
    assert!(matches!(
        next(&worker),
        WorkerEvent::InputRead {
            generation: 2,
            result: Ok(_),
            ..
        }
    ));
    assert_eq!(devices.get(0).capability_reads, 2);
}

#[test]
fn commands_queued_during_a_refresh_run_before_commands_sent_after_them() {
    let set = |operation, input| set(2, operation, "ONE", input);
    let (sender, receiver) = mpsc::channel();
    let mut queue = CommandQueue::new(receiver);
    // Sent while refresh 1 read a monitor: queued behind it.
    sender.send(refresh(2)).unwrap();
    sender.send(set(1, "input-0x0f")).unwrap();
    assert_eq!(queue.between_reads(1), BetweenReads::NewerRefresh);
    // Sent after that.
    sender.send(set(2, "input-0x11")).unwrap();
    sender.send(refresh(3)).unwrap();
    drop(sender);

    assert_eq!(
        queue.collect::<Vec<_>>(),
        [
            refresh(2),
            set(1, "input-0x0f"),
            set(2, "input-0x11"),
            refresh(3)
        ],
        "the last click is applied last"
    );
}

#[test]
fn a_refresh_absorbs_the_newer_refreshes_sent_right_after_it() {
    let (sender, receiver) = mpsc::channel();
    let queue = CommandQueue::new(receiver);
    for generation in 1..=3 {
        sender.send(refresh(generation)).unwrap();
    }
    drop(sender);

    assert_eq!(queue.collect::<Vec<_>>(), [refresh(3)]);
}

fn spawn(devices: &Devices) -> Worker {
    spawn_with(Config::default(), devices.enumerator())
}

fn spawn_with(
    config: Config,
    enumerate: impl FnMut() -> Result<Vec<DetectedMonitor>, String> + Send + 'static,
) -> Worker {
    Worker::spawn(config, ProfileRegistry::default(), enumerate, || {})
}

/// A worker that reads often after a switch, for up to `timeout`.
fn spawn_waiting(devices: &Devices, timeout: Duration) -> Worker {
    Worker::spawn_with_read_back_wait(
        Config::default(),
        ProfileRegistry::default(),
        devices.enumerator(),
        || {},
        ReadBackWait {
            interval: Duration::from_millis(1),
            timeout,
        },
    )
}

fn refresh(generation: u64) -> WorkerCommand {
    WorkerCommand::Refresh {
        generation,
        operations: BTreeMap::new(),
    }
}

fn set(generation: u64, operation: u64, serial: &str, input: &str) -> WorkerCommand {
    WorkerCommand::SetInput {
        generation,
        operation,
        monitor_id: monitor_id(serial),
        input: input.parse().expect("input name"),
    }
}

fn next(worker: &Worker) -> WorkerEvent {
    worker.recv_timeout(PATIENCE).expect("an event")
}

/// The monitors refresh `generation` lists, which must come next.
fn next_monitors(worker: &Worker, generation: u64) -> Vec<MonitorSummary> {
    match next(worker) {
        WorkerEvent::Structure {
            generation: listed,
            monitors,
        } if listed == generation => monitors,
        other => panic!("expected the monitors of refresh {generation}, got {other:?}"),
    }
}

fn detail(problem: &Problem) -> &str {
    problem.detail.as_deref().unwrap_or_default()
}
