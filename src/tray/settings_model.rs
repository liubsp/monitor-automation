//! The edits in an open Settings window, the capture of a shortcut, and what
//! Settings says about starting with the system.

use crate::{
    app::MonitorSummary,
    config::{Config, MonitorConfig, ValidationError},
    identity::MonitorId,
    input::{Input, InputName},
    shortcut::Shortcut,
    tray::{
        settings_controller::{RegistrationState, ShortcutRegistration},
        startup::{StartupState, StartupTarget},
        wording,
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
    /// Why the alias can't be saved.
    pub alias_status: Option<String>,
    /// Whether the system uses the display. One it doesn't use shows no
    /// shortcuts, since its inputs are unknown, and keeps its saved ones.
    pub in_use: bool,
    pub shortcuts: Vec<ShortcutSettingsRow>,
}

#[derive(Clone, Debug)]
struct ConnectedMonitor {
    in_use: bool,
    monitor_id: MonitorId,
    model: String,
    inputs: Vec<Input>,
    /// The inputs the active configuration holds a shortcut for.
    saved: Vec<InputName>,
    saved_alias: Option<String>,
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
    /// The key by its Windows virtual-key code, on every system.
    pub virtual_key: u32,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows key, or Command on a Mac.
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
    /// Still waiting for a shortcut; a rejected key says why on its row.
    Waiting,
    /// The capture is over: cancelled, cleared, or captured.
    Ended,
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
        Err(_) => StartupPresentation {
            checked: false,
            status: Some(wording::STARTUP_UNREADABLE.to_owned()),
        },
    }
}

#[must_use]
pub fn change_startup<Target: StartupTarget>(
    startup: &mut Target,
    current: &StartupPresentation,
    enable: bool,
) -> StartupPresentation {
    // Enabling and disabling fail unless the entry reads back as asked.
    let result = if enable {
        startup.enable()
    } else {
        startup.disable()
    };
    match result {
        Ok(state) => startup_state_presentation(state),
        Err(_) => StartupPresentation {
            checked: current.checked,
            status: Some(
                if enable {
                    wording::STARTUP_NOT_ENABLED
                } else {
                    wording::STARTUP_NOT_DISABLED
                }
                .to_owned(),
            ),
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
            status: Some(wording::STARTUP_STALE.to_owned()),
        },
        StartupState::ForeignValue => StartupPresentation {
            checked: false,
            status: Some(wording::STARTUP_FOREIGN.to_owned()),
        },
        StartupState::NeedsApproval => StartupPresentation {
            checked: false,
            status: Some(wording::STARTUP_NEEDS_APPROVAL.to_owned()),
        },
    }
}

const DUPLICATE: &str = "Another input already uses this shortcut.";

#[derive(Debug, Default)]
pub struct SettingsModel {
    connected: Vec<ConnectedMonitor>,
    drafts: BTreeMap<MonitorId, MonitorDraft>,
    capture: Option<CaptureTarget>,
    row_statuses: BTreeMap<(MonitorId, InputName), String>,
    alias_statuses: BTreeMap<MonitorId, String>,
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
                in_use: monitor.in_use(),
                monitor_id: monitor.id.clone(),
                model: monitor.model().to_owned(),
                inputs: monitor.inputs.clone(),
                saved: config
                    .and_then(|config| config.monitors.get(&monitor.id))
                    .map(|saved| saved.shortcuts.keys().cloned().collect())
                    .unwrap_or_default(),
                saved_alias: config
                    .and_then(|config| config.alias_for(&monitor.id))
                    .map(ToOwned::to_owned),
            })
            .collect();
        if self
            .capture
            .as_ref()
            .is_some_and(|target| !self.shows_rows_of(&target.monitor_id))
        {
            self.cancel_capture();
        }
    }

    #[must_use]
    pub fn is_capturing(&self) -> bool {
        self.capture.is_some()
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
                    alias_status: self.alias_statuses.get(&monitor.monitor_id).cloned(),
                    in_use: monitor.in_use,
                    shortcuts: offered
                        .chain(withdrawn)
                        .filter(|_| monitor.in_use)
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
            self.alias_statuses.remove(monitor_id);
        }
    }

    /// Shows the outcome of opening or saving: each shortcut that couldn't
    /// be turned on says so on its row, and earlier problems clear.
    pub fn record_registrations(&mut self, registrations: &[ShortcutRegistration]) {
        self.row_statuses.clear();
        self.alias_statuses.clear();
        for registration in registrations {
            if let RegistrationState::Failed(_) = &registration.state {
                self.row_statuses.insert(
                    (
                        registration.binding.monitor_id.clone(),
                        registration.binding.input.clone(),
                    ),
                    "This shortcut couldn't be turned on. Another program may be using it."
                        .to_owned(),
                );
            }
        }
    }

    /// Shows why a save was refused on the rows it concerns. Returns `false`
    /// when no shown row is concerned.
    pub fn record_invalid(&mut self, error: &ValidationError) -> bool {
        self.alias_statuses.clear();
        match error {
            ValidationError::Alias { alias, problem } => {
                let wanted = alias.to_lowercase();
                let named = self
                    .connected
                    .iter()
                    .filter_map(|monitor| {
                        let draft = self.drafts.get(&monitor.monitor_id)?.alias.trim();
                        (draft.to_lowercase() == wanted)
                            .then(|| (monitor, monitor.saved_alias.as_deref() != Some(draft)))
                    })
                    .collect::<Vec<_>>();
                // A name two monitors share is refused on the one edited.
                let edited = named.iter().any(|(_, edited)| *edited);
                let rows = named
                    .into_iter()
                    .filter(|(_, changed)| *changed || !edited)
                    .map(|(monitor, _)| monitor.monitor_id.clone())
                    .collect::<Vec<_>>();
                for monitor_id in &rows {
                    self.alias_statuses
                        .insert(monitor_id.clone(), problem.to_string());
                }
                !rows.is_empty()
            }
            ValidationError::DuplicateShortcut(shortcut) => {
                let mut rows = self.rows_with(*shortcut);
                rows.retain(|(monitor_id, _)| self.shows_rows_of(monitor_id));
                for row in &rows {
                    self.row_statuses.insert(row.clone(), DUPLICATE.to_owned());
                }
                !rows.is_empty()
            }
            ValidationError::Version(_)
            | ValidationError::ProtectionDelay(_)
            | ValidationError::DimPercent(_) => false,
        }
    }

    fn shows_rows_of(&self, monitor_id: &MonitorId) -> bool {
        self.connected
            .iter()
            .any(|monitor| monitor.monitor_id == *monitor_id)
    }

    /// The rows that hold `shortcut`, also of monitors no longer connected.
    fn rows_with(&self, shortcut: Shortcut) -> Vec<(MonitorId, InputName)> {
        self.drafts
            .iter()
            .flat_map(|(monitor_id, draft)| {
                draft
                    .shortcuts
                    .iter()
                    .filter(|(_, set)| **set == Some(shortcut))
                    .map(|(input, _)| (monitor_id.clone(), input.clone()))
            })
            .collect()
    }

    /// Changes a row's shortcut. What its status said is about the earlier
    /// one, and so is a duplicate's on the one other row that had it.
    pub fn set_shortcut(
        &mut self,
        monitor_id: &MonitorId,
        input: &InputName,
        shortcut: Option<Shortcut>,
    ) {
        let Some(draft) = self.drafts.get_mut(monitor_id) else {
            return;
        };
        let earlier = draft.shortcuts.insert(input.clone(), shortcut).flatten();
        self.row_statuses
            .remove(&(monitor_id.clone(), input.clone()));
        if let Some(earlier) = earlier
            && let [only] = self.rows_with(earlier).as_slice()
            && self
                .row_statuses
                .get(only)
                .is_some_and(|it| it == DUPLICATE)
        {
            self.row_statuses.remove(only);
        }
    }

    /// Ends a capture, and with it what its row said about the keys pressed.
    pub fn cancel_capture(&mut self) {
        if let Some(target) = self.capture.take() {
            self.row_statuses.remove(&(target.monitor_id, target.input));
        }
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

    pub fn capture(&mut self, input: CaptureInput) -> CaptureOutcome {
        let Some(target) = self.capture.clone() else {
            return CaptureOutcome::Waiting;
        };
        match input.virtual_key {
            0x10 | 0x11 | 0x12 | 0x5b | 0x5c => return CaptureOutcome::Waiting,
            0x1b => {
                self.cancel_capture();
                return CaptureOutcome::Ended;
            }
            0x08 | 0x2e => {
                self.set_shortcut(&target.monitor_id, &target.input, None);
                self.capture = None;
                return CaptureOutcome::Ended;
            }
            _ => {}
        }

        let key = match input.virtual_key {
            key @ 0x30..=0x39 | key @ 0x41..=0x5a => {
                char::from_u32(key).expect("ASCII virtual key").to_string()
            }
            0x7b => return self.capture_rejected(&target, wording::CAPTURE_F12),
            key @ 0x70..=0x87 => format!("F{}", key - 0x70 + 1),
            _ => return self.capture_rejected(&target, wording::CAPTURE_KEYS),
        };

        let mut parts = [
            (input.control, "Ctrl"),
            (input.alt, "Alt"),
            (input.shift, "Shift"),
            (input.windows, "Win"),
        ]
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
        .collect::<Vec<_>>();
        if parts.is_empty() {
            return self.capture_rejected(&target, wording::CAPTURE_MODIFIERS);
        }
        parts.push(&key);
        let shortcut = parts
            .join("+")
            .parse()
            .expect("capture emits the existing shortcut syntax");
        self.set_shortcut(&target.monitor_id, &target.input, Some(shortcut));
        self.capture = None;
        CaptureOutcome::Ended
    }

    fn capture_rejected(&mut self, target: &CaptureTarget, message: &str) -> CaptureOutcome {
        self.row_statuses.insert(
            (target.monitor_id.clone(), target.input.clone()),
            message.to_owned(),
        );
        CaptureOutcome::Waiting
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
            let alias = draft.alias.trim();
            monitor.alias = (!alias.is_empty()).then(|| alias.to_owned());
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
