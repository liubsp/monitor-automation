//! The monitors as last listed and read. An answer from the worker counts only
//! while its listing, and for one monitor its operation, is still the latest.

use crate::{
    app::{MonitorSummary, Problem},
    identity::MonitorId,
    input::{Input, InputName},
    tray::worker::{FIRST_OPERATION, WorkerCommand, WorkerEvent},
};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct PopupState {
    generation: u64,
    loading: bool,
    has_structure: bool,
    monitors: Vec<MonitorState>,
    operations: BTreeMap<MonitorId, u64>,
    error: Option<String>,
}

impl PopupState {
    #[must_use]
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    #[must_use]
    pub fn monitors(&self) -> &[MonitorState] {
        &self.monitors
    }

    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn open(&mut self) -> WorkerCommand {
        self.generation = self.generation.wrapping_add(1);
        self.loading = !self.has_structure;
        self.error = None;

        for monitor in &mut self.monitors {
            let operation = self
                .operations
                .entry(monitor.summary.id.clone())
                .or_default();
            *operation = operation.wrapping_add(1);
            monitor.operation = *operation;
            monitor.current_input = None;
            monitor.error = None;
        }

        WorkerCommand::Refresh {
            generation: self.generation,
            operations: self.operations.clone(),
        }
    }

    pub fn request_set(&mut self, monitor_id: MonitorId, input: InputName) -> WorkerCommand {
        let operation = self
            .operations
            .entry(monitor_id.clone())
            .or_insert(FIRST_OPERATION);
        *operation = operation.wrapping_add(1);

        if let Some(monitor) = self
            .monitors
            .iter_mut()
            .find(|monitor| monitor.summary.id == monitor_id)
        {
            monitor.operation = *operation;
            monitor.current_input = None;
            monitor.error = None;
        }

        WorkerCommand::SetInput {
            generation: self.generation,
            operation: *operation,
            monitor_id,
            input,
        }
    }

    pub fn apply(&mut self, event: WorkerEvent) -> bool {
        match event {
            WorkerEvent::Structure {
                generation,
                monitors,
            } if generation == self.generation => {
                self.loading = false;
                self.has_structure = true;
                self.error = None;
                self.monitors = monitors
                    .into_iter()
                    .map(|summary| {
                        let operation = *self
                            .operations
                            .entry(summary.id.clone())
                            .or_insert(FIRST_OPERATION);
                        MonitorState {
                            summary,
                            operation,
                            current_input: None,
                            error: None,
                        }
                    })
                    .collect();
                true
            }
            WorkerEvent::InputRead {
                generation,
                operation,
                monitor_id,
                result,
            }
            | WorkerEvent::SetReadBack {
                generation,
                operation,
                monitor_id,
                result,
            } => self.apply_monitor_result(generation, operation, &monitor_id, result),
            WorkerEvent::EnumerationError { generation, error }
                if generation == self.generation =>
            {
                self.loading = false;
                self.error = Some(error);
                true
            }
            WorkerEvent::Structure { .. } | WorkerEvent::EnumerationError { .. } => false,
        }
    }

    fn apply_monitor_result(
        &mut self,
        generation: u64,
        operation: u64,
        monitor_id: &MonitorId,
        result: Result<Input, Problem>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        let Some(monitor) = self
            .monitors
            .iter_mut()
            .find(|monitor| &monitor.summary.id == monitor_id && monitor.operation == operation)
        else {
            return false;
        };

        match result {
            Ok(input) => {
                monitor.current_input = Some(input);
                monitor.error = None;
            }
            Err(error) => {
                monitor.current_input = None;
                monitor.error = Some(error);
            }
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorState {
    pub summary: MonitorSummary,
    pub operation: u64,
    pub current_input: Option<Input>,
    pub error: Option<Problem>,
}
