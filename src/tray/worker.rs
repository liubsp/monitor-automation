//! The thread that owns the monitors: it takes commands, since DDC/CI calls are
//! slow, and sends back plain results.

use crate::{
    app::{CapabilityCache, DdcOperation, MonitorService, MonitorSummary, Problem},
    config::Config,
    identity::MonitorId,
    input::{Input, InputName},
    monitor::DetectedMonitor,
    profile::ProfileRegistry,
};
use std::{
    any::Any,
    collections::{BTreeMap, VecDeque},
    fmt,
    panic::{self, AssertUnwindSafe},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SendError, Sender, TryRecvError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// The operation of a monitor when it is first listed. Each refresh and switch
/// takes the next.
pub const FIRST_OPERATION: u64 = 1;

/// How a switch's read-back waits for the monitor to report the new input.
#[derive(Clone, Copy, Debug)]
pub struct ReadBackWait {
    pub interval: Duration,
    pub timeout: Duration,
}

impl Default for ReadBackWait {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(250),
            timeout: Duration::from_secs(3),
        }
    }
}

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
        result: Result<Input, Problem>,
    },
    SetReadBack {
        generation: u64,
        operation: u64,
        monitor_id: MonitorId,
        result: Result<Input, Problem>,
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
        enumerate: E,
        wake: Wake,
    ) -> Self
    where
        E: FnMut() -> Result<Vec<DetectedMonitor>, EnumerateError> + Send + 'static,
        EnumerateError: fmt::Display + 'static,
        Wake: Fn() + Send + 'static,
    {
        Self::spawn_with_read_back_wait(config, profiles, enumerate, wake, ReadBackWait::default())
    }

    pub fn spawn_with_read_back_wait<E, EnumerateError, Wake>(
        config: Config,
        profiles: ProfileRegistry,
        mut enumerate: E,
        wake: Wake,
        read_back_wait: ReadBackWait,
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
                read_back_wait,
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

    pub fn recv_timeout(&self, timeout: Duration) -> Result<WorkerEvent, RecvTimeoutError> {
        self.events.recv_timeout(timeout)
    }

    pub fn try_recv(&self) -> Result<WorkerEvent, TryRecvError> {
        self.events.try_recv()
    }

    pub fn shutdown(&mut self) {
        // shortcut: the join has no bound. Stop is checked between monitors,
        // but the DDC/CI call in progress can't be interrupted, so a stalled
        // call blocks Exit. The fix is a bounded join, then exiting anyway;
        // it matters once a monitor or driver is seen to hang a call.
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
    read_back_wait: ReadBackWait,
) where
    E: FnMut() -> Result<Vec<DetectedMonitor>, EnumerateError>,
    EnumerateError: fmt::Display,
    Wake: Fn(),
{
    let mut queue = CommandQueue::new(commands);
    // Capabilities are slow to read, so each monitor's are read once per
    // process; a failed read is not cached and is tried again.
    let mut capabilities = CapabilityCache::default();
    while let Some(command) = queue.next() {
        match command {
            WorkerCommand::ReloadConfig(replacement) => config = replacement,
            WorkerCommand::Refresh {
                generation,
                operations,
            } => {
                let refreshed = caught(|| {
                    refresh(
                        generation,
                        &operations,
                        &config,
                        &profiles,
                        &mut capabilities,
                        enumerate,
                        &mut queue,
                        &events,
                        &wake,
                    )
                });
                let running = match refreshed {
                    Ok(running) => running,
                    Err(error) => send_event(
                        &events,
                        &wake,
                        WorkerEvent::EnumerationError { generation, error },
                    ),
                };
                if !running {
                    return;
                }
            }
            WorkerCommand::SetInput {
                generation,
                operation,
                monitor_id,
                input,
            } => {
                let switch_failed = |detail: String| Problem {
                    message: DdcOperation::WriteInput.failed().to_owned(),
                    detail: Some(detail),
                };
                let result = caught(|| {
                    enumerate()
                        .map_err(|error| switch_failed(error.to_string()))
                        .and_then(|monitors| {
                            let mut service =
                                MonitorService::new(monitors, config.clone(), profiles.clone())
                                    .with_capability_cache(capabilities.clone());
                            let set = service.set_input(monitor_id.as_str(), &input);
                            capabilities = service.capability_cache().clone();
                            set.map_err(|error| error.problem())?;
                            read_back(&mut service, &monitor_id, &input, read_back_wait, || {
                                queue.stop_requested()
                            })
                        })
                })
                .map_err(switch_failed)
                .and_then(|result| result);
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

/// Reads the input after a switch until the monitor reports `requested`, as
/// it may report the old input for a while as it switches. On timeout or a
/// stop request, the last read stands: the tray shows only what the monitor
/// reports.
fn read_back(
    service: &mut MonitorService,
    monitor_id: &MonitorId,
    requested: &InputName,
    wait: ReadBackWait,
    mut stop_requested: impl FnMut() -> bool,
) -> Result<Input, Problem> {
    let deadline = Instant::now() + wait.timeout;
    let mut last_input = None;
    loop {
        let read = service
            .get_input(monitor_id.as_str())
            .map(|reading| reading.input)
            .map_err(|error| error.problem());
        if let Ok(input) = &read {
            if input.name() == *requested {
                return read;
            }
            last_input = Some(input.clone());
        }
        if Instant::now() + wait.interval > deadline || stop_requested() {
            return last_input.map_or(read, Ok);
        }
        thread::sleep(wait.interval);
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
    queue: &mut CommandQueue,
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
    let Some(summaries) = service.list_until(|| queue.stop_requested()) else {
        return false;
    };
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
        .filter(|summary| summary.no_ddc.is_none() && !summary.inputs.is_empty())
        .collect::<Vec<_>>();

    for (index, summary) in readable.into_iter().enumerate() {
        if index != 0 {
            match queue.between_reads(generation) {
                BetweenReads::Continue => {}
                BetweenReads::NewerRefresh => return true,
                BetweenReads::Stop => return false,
            }
        }

        let operation = operations
            .get(&summary.id)
            .copied()
            .unwrap_or(FIRST_OPERATION);
        let result = service
            .get_input(summary.id.as_str())
            .map(|reading| reading.input)
            .map_err(|error| error.problem());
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

/// The worker's commands in the order they run: the order they were sent,
/// except that refreshes made stale by a newer one are dropped.
pub struct CommandQueue {
    commands: Receiver<WorkerCommand>,
    /// Commands taken from the channel during a refresh and not yet run.
    pending: VecDeque<WorkerCommand>,
}

impl Iterator for CommandQueue {
    type Item = WorkerCommand;

    fn next(&mut self) -> Option<WorkerCommand> {
        self.next_command()
    }
}

/// What a refresh does after taking the commands sent during its last read.
#[derive(Debug, PartialEq, Eq)]
pub enum BetweenReads {
    Continue,
    /// A newer refresh is queued: this one stops.
    NewerRefresh,
    Stop,
}

impl CommandQueue {
    #[must_use]
    pub fn new(commands: Receiver<WorkerCommand>) -> Self {
        Self {
            commands,
            pending: VecDeque::new(),
        }
    }

    /// The next command to run, waiting for one; `None` once every sender is
    /// gone.
    fn next_command(&mut self) -> Option<WorkerCommand> {
        let command = match self.pending.pop_front() {
            Some(command) => command,
            None => self.commands.recv().ok()?,
        };
        Some(match command {
            // The channel holds only commands sent after the queued ones, so
            // merging from it is safe only once nothing is queued.
            WorkerCommand::Refresh {
                generation,
                operations,
            } if self.pending.is_empty() => self.coalesce(generation, operations),
            other => other,
        })
    }

    /// The refresh to run in place of `generation`'s: the newest of the
    /// refreshes sent right after it. A command sent between them stays
    /// next.
    fn coalesce(
        &mut self,
        mut generation: u64,
        mut operations: BTreeMap<MonitorId, u64>,
    ) -> WorkerCommand {
        while let Ok(command) = self.commands.try_recv() {
            match command {
                WorkerCommand::Refresh {
                    generation: next_generation,
                    operations: next_operations,
                } => {
                    generation = next_generation;
                    operations = next_operations;
                }
                other => {
                    self.pending.push_front(other);
                    break;
                }
            }
        }
        WorkerCommand::Refresh {
            generation,
            operations,
        }
    }

    /// Whether `Stop` was sent, so that a long refresh ends early.
    pub fn stop_requested(&mut self) -> bool {
        self.pending.extend(self.commands.try_iter());
        self.pending
            .iter()
            .any(|command| matches!(command, WorkerCommand::Stop))
    }

    /// Takes the commands sent during a read of refresh `current_generation`.
    /// The queued commands count too: [`Self::stop_requested`] moves what was
    /// sent while capabilities were read into the queue.
    pub fn between_reads(&mut self, current_generation: u64) -> BetweenReads {
        let mut drained = self.pending.drain(..).collect::<Vec<_>>();
        drained.extend(self.commands.try_iter());

        if drained
            .iter()
            .any(|command| matches!(command, WorkerCommand::Stop))
        {
            return BetweenReads::Stop;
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
                        self.pending.push_back(refresh);
                    }
                    WorkerCommand::Refresh { .. } => {}
                    WorkerCommand::Stop => unreachable!("stop handled above"),
                    other => self.pending.push_back(other),
                }
            }
            BetweenReads::NewerRefresh
        } else {
            self.pending.extend(drained);
            BetweenReads::Continue
        }
    }
}

/// Runs `run`, turning a panic into an error naming it, so that one failing
/// command can't stop the worker and leave the tray waiting for an answer.
fn caught<T>(run: impl FnOnce() -> T) -> Result<T, String> {
    panic::catch_unwind(AssertUnwindSafe(run))
        .map_err(|payload| format!("the monitor worker failed: {}", panic_text(&*payload)))
}

/// What a caught panic said.
pub(crate) fn panic_text(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown cause")
}

fn send_event<Wake: Fn()>(events: &Sender<WorkerEvent>, wake: &Wake, event: WorkerEvent) -> bool {
    if events.send(event).is_err() {
        return false;
    }
    wake();
    true
}
