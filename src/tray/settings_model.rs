use crate::{
    app::MonitorSummary,
    config::{Config, MonitorConfig},
    identity::MonitorId,
    input::{Input, InputName},
    shortcut::Shortcut,
    tray::{
        settings::{RegistrationState, SettingsSaveError, SettingsUpdate, ShortcutRegistration},
        startup::{StartupState, StartupTarget},
    },
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutSettingsRow {
    pub input: InputName,
    pub label: String,
    /// Whether the monitor offers the input now. A shortcut saved for an
    /// input it no longer offers shows under its stored name, to be cleared.
    pub offered: bool,
    pub shortcut: Option<Shortcut>,
    /// Waiting for the user to press a shortcut.
    pub capturing: bool,
    pub status: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorSettingsSection {
    pub monitor_id: MonitorId,
    pub model: String,
    pub alias: String,
    pub shortcuts: Vec<ShortcutSettingsRow>,
}

#[derive(Clone, Debug)]
struct ConnectedMonitor {
    monitor_id: MonitorId,
    model: String,
    inputs: Vec<Input>,
    /// The inputs the active configuration holds a shortcut for.
    saved: Vec<InputName>,
}

#[derive(Clone, Debug, Default)]
struct MonitorDraft {
    alias: String,
    shortcuts: BTreeMap<InputName, Option<Shortcut>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CaptureTarget {
    monitor_id: MonitorId,
    input: InputName,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureInput {
    pub virtual_key: u32,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub windows: bool,
}

impl CaptureInput {
    #[must_use]
    pub const fn key(virtual_key: u32) -> Self {
        Self {
            virtual_key,
            control: false,
            alt: false,
            shift: false,
            windows: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureOutcome {
    Ignored,
    Cancelled,
    Cleared,
    Captured(Shortcut),
    Rejected(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartupPresentation {
    pub checked: bool,
    pub status: Option<String>,
}

#[must_use]
pub fn read_startup<Target: StartupTarget>(startup: &Target) -> StartupPresentation {
    match startup.state() {
        Ok(state) => startup_state_presentation(state),
        Err(error) => StartupPresentation {
            checked: false,
            status: Some(error),
        },
    }
}

#[must_use]
pub fn change_startup<Target: StartupTarget>(
    startup: &mut Target,
    current: &StartupPresentation,
    enable: bool,
) -> StartupPresentation {
    let result = if enable {
        startup.enable()
    } else {
        startup.disable()
    };
    let expected = if enable {
        StartupState::Enabled
    } else {
        StartupState::Disabled
    };
    match result {
        Ok(state) if state == expected => startup_state_presentation(state),
        Ok(state) => StartupPresentation {
            checked: current.checked,
            status: Some(format!(
                "failed to verify startup change; read-back state was {state:?}"
            )),
        },
        Err(error) => StartupPresentation {
            checked: current.checked,
            status: Some(error),
        },
    }
}

fn startup_state_presentation(state: StartupState) -> StartupPresentation {
    match state {
        StartupState::Disabled => StartupPresentation {
            checked: false,
            status: None,
        },
        StartupState::Enabled => StartupPresentation {
            checked: true,
            status: None,
        },
        StartupState::StaleApplicationPath => StartupPresentation {
            checked: false,
            status: Some("The startup entry has a stale application path.".to_owned()),
        },
        StartupState::ForeignValue => StartupPresentation {
            checked: false,
            status: Some("The startup entry contains a foreign command.".to_owned()),
        },
    }
}

#[derive(Debug, Default)]
pub struct SettingsModel {
    connected: Vec<ConnectedMonitor>,
    drafts: BTreeMap<MonitorId, MonitorDraft>,
    capture: Option<CaptureTarget>,
    overall_status: Option<String>,
    row_statuses: BTreeMap<(MonitorId, InputName), String>,
}

impl SettingsModel {
    pub fn update_connected(&mut self, monitors: &[MonitorSummary], config: Option<&Config>) {
        for monitor in monitors {
            self.drafts
                .entry(monitor.id.clone())
                .or_insert_with(|| draft_from_config(config, &monitor.id));
        }
        self.connected = monitors
            .iter()
            .map(|monitor| ConnectedMonitor {
                monitor_id: monitor.id.clone(),
                model: monitor
                    .identity
                    .model_name
                    .clone()
                    .unwrap_or_else(|| monitor.description.clone()),
                inputs: monitor.inputs.clone(),
                saved: config
                    .and_then(|config| config.monitors.get(&monitor.id))
                    .map(|saved| saved.shortcuts.keys().cloned().collect())
                    .unwrap_or_default(),
            })
            .collect();
    }

    #[must_use]
    pub fn sections(&self) -> Vec<MonitorSettingsSection> {
        self.connected
            .iter()
            .map(|monitor| {
                let draft = self
                    .drafts
                    .get(&monitor.monitor_id)
                    .expect("connected monitor has a settings draft");
                let offered = monitor
                    .inputs
                    .iter()
                    .map(|input| (input.name(), input.label().into_owned(), true));
                // A withdrawn input shows while the edits or the active
                // configuration still hold a shortcut for it.
                let withdrawn = draft
                    .shortcuts
                    .iter()
                    .filter(|(name, shortcut)| {
                        !monitor.inputs.iter().any(|input| input.name() == **name)
                            && (shortcut.is_some() || monitor.saved.contains(name))
                    })
                    .map(|(name, _)| (name.clone(), name.to_string(), false));
                MonitorSettingsSection {
                    monitor_id: monitor.monitor_id.clone(),
                    model: monitor.model.clone(),
                    alias: draft.alias.clone(),
                    shortcuts: offered
                        .chain(withdrawn)
                        .map(|(name, label, offered)| {
                            let key = (monitor.monitor_id.clone(), name);
                            ShortcutSettingsRow {
                                shortcut: draft.shortcuts.get(&key.1).copied().flatten(),
                                capturing: self.capture.as_ref().is_some_and(|target| {
                                    target.monitor_id == key.0 && target.input == key.1
                                }),
                                status: self.row_statuses.get(&key).cloned(),
                                input: key.1,
                                label,
                                offered,
                            }
                        })
                        .collect(),
                }
            })
            .collect()
    }

    pub fn set_alias(&mut self, monitor_id: &MonitorId, alias: impl Into<String>) {
        if let Some(draft) = self.drafts.get_mut(monitor_id) {
            draft.alias = alias.into();
        }
    }

    #[must_use]
    pub fn overall_status(&self) -> Option<&str> {
        self.overall_status.as_deref()
    }

    pub fn record_save_error(&mut self, error: &SettingsSaveError) {
        self.overall_status = Some(error.to_string());
    }

    pub fn record_load_error(&mut self, error: Option<&str>) {
        self.overall_status = error.map(ToOwned::to_owned);
    }

    pub fn record_save_success(&mut self, update: &SettingsUpdate) {
        self.record_registrations(&update.registrations);
        self.overall_status = Some(match &update.worker_error {
            Some(error) => format!("Settings saved, but the worker reload failed: {error}"),
            None => "Settings saved.".to_owned(),
        });
    }

    pub fn record_registrations(&mut self, registrations: &[ShortcutRegistration]) {
        self.row_statuses.clear();
        for registration in registrations {
            if let RegistrationState::Failed(error) = &registration.state {
                self.row_statuses.insert(
                    (
                        registration.binding.monitor_id.clone(),
                        registration.binding.input.clone(),
                    ),
                    error.clone(),
                );
            }
        }
    }

    pub fn set_shortcut(
        &mut self,
        monitor_id: &MonitorId,
        input: &InputName,
        shortcut: Option<Shortcut>,
    ) {
        self.set_named_shortcut(monitor_id, input.clone(), shortcut);
    }

    fn set_named_shortcut(
        &mut self,
        monitor_id: &MonitorId,
        input: InputName,
        shortcut: Option<Shortcut>,
    ) {
        if let Some(draft) = self.drafts.get_mut(monitor_id) {
            draft.shortcuts.insert(input, shortcut);
        }
    }

    pub fn cancel_capture(&mut self) {
        self.capture = None;
    }

    pub fn begin_capture(&mut self, monitor_id: &MonitorId, input: &InputName) {
        if self.drafts.contains_key(monitor_id) {
            let input = input.clone();
            self.row_statuses
                .remove(&(monitor_id.clone(), input.clone()));
            self.capture = Some(CaptureTarget {
                monitor_id: monitor_id.clone(),
                input,
            });
        }
    }

    #[must_use]
    pub fn is_capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub fn capture(&mut self, input: CaptureInput) -> CaptureOutcome {
        let Some(target) = self.capture.clone() else {
            return CaptureOutcome::Ignored;
        };
        match input.virtual_key {
            0x10 | 0x11 | 0x12 | 0x5b | 0x5c => return CaptureOutcome::Ignored,
            0x1b => {
                self.capture = None;
                return CaptureOutcome::Cancelled;
            }
            0x08 | 0x2e => {
                self.set_named_shortcut(&target.monitor_id, target.input, None);
                self.capture = None;
                return CaptureOutcome::Cleared;
            }
            _ => {}
        }

        let key = match input.virtual_key {
            key @ 0x30..=0x39 | key @ 0x41..=0x5a => {
                char::from_u32(key).expect("ASCII virtual key").to_string()
            }
            0x70..=0x87 if input.virtual_key != 0x7b => {
                format!("F{}", input.virtual_key - 0x70 + 1)
            }
            0x7b => {
                return self.capture_rejected(
                    &target,
                    "F12 is reserved by Windows and cannot be registered",
                );
            }
            _ => {
                return self.capture_rejected(
                    &target,
                    "Use a letter, digit, or function key from F1 through F24",
                );
            }
        };

        let mut parts = Vec::new();
        if input.control {
            parts.push("Ctrl");
        }
        if input.alt {
            parts.push("Alt");
        }
        if input.shift {
            parts.push("Shift");
        }
        if input.windows {
            parts.push("Win");
        }
        if parts.is_empty() {
            return self
                .capture_rejected(&target, "A shortcut must include Ctrl, Alt, Shift, or Win");
        }
        parts.push(&key);
        let shortcut_text = parts.join("+");
        let shortcut = shortcut_text
            .parse()
            .expect("capture emits the existing shortcut syntax");
        self.set_named_shortcut(&target.monitor_id, target.input, Some(shortcut));
        self.capture = None;
        CaptureOutcome::Captured(shortcut)
    }

    fn capture_rejected(&mut self, target: &CaptureTarget, message: &str) -> CaptureOutcome {
        self.row_statuses.insert(
            (target.monitor_id.clone(), target.input.clone()),
            message.to_owned(),
        );
        CaptureOutcome::Rejected(message.to_owned())
    }

    #[must_use]
    pub fn candidate(&self, active_config: Option<&Config>) -> Config {
        let mut candidate = active_config.cloned().unwrap_or_default();
        for connected in &self.connected {
            let draft = self
                .drafts
                .get(&connected.monitor_id)
                .expect("connected monitor has a settings draft");
            let monitor = candidate
                .monitors
                .entry(connected.monitor_id.clone())
                .or_insert_with(MonitorConfig::default);
            monitor.alias = (!draft.alias.is_empty()).then(|| draft.alias.clone());
            for (name, shortcut) in &draft.shortcuts {
                match shortcut {
                    Some(shortcut) => {
                        monitor.shortcuts.insert(name.clone(), *shortcut);
                    }
                    None => {
                        monitor.shortcuts.remove(name);
                    }
                }
            }
            if monitor.alias.is_none() && monitor.shortcuts.is_empty() {
                candidate.monitors.remove(&connected.monitor_id);
            }
        }
        candidate
    }
}

fn draft_from_config(config: Option<&Config>, monitor_id: &MonitorId) -> MonitorDraft {
    let Some(monitor) = config.and_then(|config| config.monitors.get(monitor_id)) else {
        return MonitorDraft::default();
    };
    MonitorDraft {
        alias: monitor.alias.clone().unwrap_or_default(),
        shortcuts: monitor
            .shortcuts
            .iter()
            .map(|(input, shortcut)| (input.clone(), Some(*shortcut)))
            .collect(),
    }
}
