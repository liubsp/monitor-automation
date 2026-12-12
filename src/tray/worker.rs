use crate::{
    app::{CapabilityCache, MonitorService, MonitorSummary},
    config::Config,
    identity::MonitorId,
    input::{Input, InputName},
    monitor::DetectedMonitor,
    profile::ProfileRegistry,
};
use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    sync::mpsc::{self, Receiver, RecvError, RecvTimeoutError, SendError, Sender, TryRecvError},
    thread::{self, JoinHandle, ThreadId},
    time::Duration,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerCommand {
    ReloadConfig(Config),
    Refresh {
        generation: u64,
        operations: BTreeMap<MonitorId, u64>,
    },
    SetInput {
        generation: u64,
        operation: u64,
        monitor_id: MonitorId,
        input: InputName,
    },
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerEvent {
    Structure {
        generation: u64,
        monitors: Vec<MonitorSummary>,
    },
    InputRead {
        generation: u64,
        operation: u64,
        monitor_id: MonitorId,
        result: Result<Input, String>,
    },
    SetReadBack {
        generation: u64,
        operation: u64,
        monitor_id: MonitorId,
        result: Result<Input, String>,
    },
    EnumerationError {
        generation: u64,
        error: String,
    },
}

pub struct Worker {
    commands: Sender<WorkerCommand>,
    events: Receiver<WorkerEvent>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub struct WorkerCommandTarget {
    commands: Sender<WorkerCommand>,
}

impl WorkerCommandTarget {
    pub fn send(&self, command: WorkerCommand) -> Result<(), SendError<WorkerCommand>> {
        self.commands.send(command)
    }
}

impl Worker {
    pub fn spawn<E, EnumerateError, Wake>(
        config: Config,
        profiles: ProfileRegistry,
        mut enumerate: E,
        wake: Wake,
    ) -> Self
    where
        E: FnMut() -> Result<Vec<DetectedMonitor>, EnumerateError> + Send + 'static,
        EnumerateError: fmt::Display + 'static,
        Wake: Fn() + Send + 'static,
    {
        let (command_sender, command_receiver) = mpsc::channel();
        let (event_sender, event_receiver) = mpsc::channel();
        let thread = thread::spawn(move || {
            run_worker(
                config,
                profiles,
                &mut enumerate,
                command_receiver,
                event_sender,
                wake,
            );
        });

        Self {
            commands: command_sender,
            events: event_receiver,
            thread: Some(thread),
        }
    }

    pub fn send(&self, command: WorkerCommand) -> Result<(), SendError<WorkerCommand>> {
        self.commands.send(command)
    }

    #[must_use]
    pub fn command_target(&self) -> WorkerCommandTarget {
        WorkerCommandTarget {
            commands: self.commands.clone(),
        }
    }

    pub fn recv(&self) -> Result<WorkerEvent, RecvError> {
        self.events.recv()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<WorkerEvent, RecvTimeoutError> {
        self.events.recv_timeout(timeout)
    }

    pub fn try_recv(&self) -> Result<WorkerEvent, TryRecvError> {
        self.events.try_recv()
    }

    #[must_use]
    pub fn thread_id(&self) -> ThreadId {
        self.thread
            .as_ref()
            .expect("worker thread is present")
            .thread()
            .id()
    }

    pub fn shutdown(&mut self) {
        let _ = self.commands.send(WorkerCommand::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_worker<E, EnumerateError, Wake>(
    mut config: Config,
    profiles: ProfileRegistry,
    enumerate: &mut E,
    commands: Receiver<WorkerCommand>,
    events: Sender<WorkerEvent>,
    wake: Wake,
) where
    E: FnMut() -> Result<Vec<DetectedMonitor>, EnumerateError>,
    EnumerateError: fmt::Display,
    Wake: Fn(),
{
    let mut pending = VecDeque::new();
    // Capabilities are slow to read, so each monitor's are read once per
    // process; a failed read is not cached and is tried again.
    let mut capabilities = CapabilityCache::default();
    while let Some(command) = next_command(&commands, &mut pending) {
        match command {
            WorkerCommand::ReloadConfig(replacement) => config = replacement,
            WorkerCommand::Refresh {
                generation,
                operations,
            } => {
                let (generation, operations) =
                    coalesce_adjacent_refreshes(generation, operations, &commands, &mut pending);
                if !refresh(
                    generation,
                    &operations,
                    &config,
                    &profiles,
                    &mut capabilities,
                    enumerate,
                    &commands,
                    &mut pending,
                    &events,
                    &wake,
                ) {
                    return;
                }
            }
            WorkerCommand::SetInput {
                generation,
                operation,
                monitor_id,
                input,
            } => {
                let result = enumerate()
                    .map_err(|error| error.to_string())
                    .and_then(|monitors| {
                        let mut service =
                            MonitorService::new(monitors, config.clone(), profiles.clone())
                                .with_capability_cache(capabilities.clone());
                        let set = service.set_input(monitor_id.as_str(), &input);
                        capabilities = service.capability_cache().clone();
                        set.map_err(|error| error.to_string())?;
                        service
                            .get_input(monitor_id.as_str())
                            .map(|reading| reading.input)
                            .map_err(|error| error.to_string())
                    });
                if !send_event(
                    &events,
                    &wake,
                    WorkerEvent::SetReadBack {
                        generation,
                        operation,
                        monitor_id,
                        result,
                    },
                ) {
                    return;
                }
            }
            WorkerCommand::Stop => return,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn refresh<E, EnumerateError, Wake>(
    generation: u64,
    operations: &BTreeMap<MonitorId, u64>,
    config: &Config,
    profiles: &ProfileRegistry,
    capabilities: &mut CapabilityCache,
    enumerate: &mut E,
    commands: &Receiver<WorkerCommand>,
    pending: &mut VecDeque<WorkerCommand>,
    events: &Sender<WorkerEvent>,
    wake: &Wake,
) -> bool
where
    E: FnMut() -> Result<Vec<DetectedMonitor>, EnumerateError>,
    EnumerateError: fmt::Display,
    Wake: Fn(),
{
    let monitors = match enumerate() {
        Ok(monitors) => monitors,
        Err(error) => {
            return send_event(
                events,
                wake,
                WorkerEvent::EnumerationError {
                    generation,
                    error: error.to_string(),
                },
            );
        }
    };
    let mut service = MonitorService::new(monitors, config.clone(), profiles.clone())
        .with_capability_cache(capabilities.clone());
    let summaries = service.list();
    *capabilities = service.capability_cache().clone();
    if !send_event(
        events,
        wake,
        WorkerEvent::Structure {
            generation,
            monitors: summaries.clone(),
        },
    ) {
        return false;
    }

    let readable = summaries
        .into_iter()
        .filter(|summary| summary.ddc_error.is_none() && !summary.inputs.is_empty())
        .collect::<Vec<_>>();

    for (index, summary) in readable.into_iter().enumerate() {
        if index != 0 {
            match collect_pending(generation, commands, pending) {
                PendingAction::Continue => {}
                PendingAction::NewerRefresh => return true,
                PendingAction::Stop => return false,
            }
        }

        let operation = operations.get(&summary.id).copied().unwrap_or(1);
        let result = service
            .get_input(summary.id.as_str())
            .map(|reading| reading.input)
            .map_err(|error| error.to_string());
        if !send_event(
            events,
            wake,
            WorkerEvent::InputRead {
                generation,
                operation,
                monitor_id: summary.id,
                result,
            },
        ) {
            return false;
        }
    }
    true
}

fn next_command(
    commands: &Receiver<WorkerCommand>,
    pending: &mut VecDeque<WorkerCommand>,
) -> Option<WorkerCommand> {
    pending.pop_front().or_else(|| commands.recv().ok())
}

fn coalesce_adjacent_refreshes(
    mut generation: u64,
    mut operations: BTreeMap<MonitorId, u64>,
    commands: &Receiver<WorkerCommand>,
    pending: &mut VecDeque<WorkerCommand>,
) -> (u64, BTreeMap<MonitorId, u64>) {
    while let Ok(command) = commands.try_recv() {
        match command {
            WorkerCommand::Refresh {
                generation: next_generation,
                operations: next_operations,
            } => {
                generation = next_generation;
                operations = next_operations;
            }
            other => {
                pending.push_front(other);
                break;
            }
        }
    }
    (generation, operations)
}

enum PendingAction {
    Continue,
    NewerRefresh,
    Stop,
}

fn collect_pending(
    current_generation: u64,
    commands: &Receiver<WorkerCommand>,
    pending: &mut VecDeque<WorkerCommand>,
) -> PendingAction {
    let mut drained = Vec::new();
    while let Ok(command) = commands.try_recv() {
        drained.push(command);
    }

    if drained
        .iter()
        .any(|command| matches!(command, WorkerCommand::Stop))
    {
        return PendingAction::Stop;
    }

    let latest_refresh = drained.iter().rposition(|command| {
        matches!(
            command,
            WorkerCommand::Refresh {
                generation,
                ..
            } if *generation > current_generation
        )
    });

    if let Some(latest_refresh) = latest_refresh {
        for (index, command) in drained.into_iter().enumerate() {
            match command {
                refresh @ WorkerCommand::Refresh { .. } if index == latest_refresh => {
                    pending.push_back(refresh);
                }
                WorkerCommand::Refresh { .. } => {}
                WorkerCommand::Stop => unreachable!("stop handled above"),
                other => pending.push_back(other),
            }
        }
        PendingAction::NewerRefresh
    } else {
        pending.extend(drained);
        PendingAction::Continue
    }
}

fn send_event<Wake: Fn()>(events: &Sender<WorkerEvent>, wake: &Wake, event: WorkerEvent) -> bool {
    if events.send(event).is_err() {
        return false;
    }
    wake();
    true
}
