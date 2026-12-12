//! What the popup shows, derived from the popup state, with no UI toolkit or
//! platform code.

use crate::{
    identity::MonitorId,
    input::Input,
    tray::{
        popup_state::{MonitorState, PopupState},
        settings_controller::{RegistrationState, ShortcutRegistration},
    },
};

/// The popup's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopupContent {
    /// A message in place of the monitors.
    Message { kind: MessageKind, text: String },
    /// One section per connected monitor.
    Monitors(Vec<MonitorSection>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Loading,
    Empty,
    Error,
}

/// One monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorSection {
    pub monitor_id: MonitorId,
    /// The alias, or the stable ID when there is none.
    pub title: String,
    /// The model.
    pub subtitle: String,
    /// A failed read or write, shown above the inputs.
    pub error: Option<String>,
    pub body: SectionBody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SectionBody {
    Inputs(Vec<InputRow>),
    /// Why the monitor offers no inputs.
    Notice(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputRow {
    pub input: Input,
    /// Marked by a matching fresh read.
    pub current: bool,
    /// The active shortcut for this input, shown as a hint.
    pub shortcut: Option<String>,
}

/// The content for `state`, with the active `shortcuts` as input hints.
#[must_use]
pub fn popup_content(state: &PopupState, shortcuts: &[ShortcutRegistration]) -> PopupContent {
    let message = |kind, text: String| PopupContent::Message { kind, text };
    if let Some(error) = state.error() {
        return message(
            MessageKind::Error,
            format!("Could not refresh monitors: {error}"),
        );
    }
    if state.is_loading() {
        return message(MessageKind::Loading, "Loading monitors…".to_owned());
    }
    if state.monitors().is_empty() {
        return message(MessageKind::Empty, "No monitors found.".to_owned());
    }
    PopupContent::Monitors(
        state
            .monitors()
            .iter()
            .map(|monitor| section(monitor, shortcuts))
            .collect(),
    )
}

fn section(monitor: &MonitorState, shortcuts: &[ShortcutRegistration]) -> MonitorSection {
    let summary = &monitor.summary;
    let body = match notice(monitor) {
        Some(text) => SectionBody::Notice(text),
        None => SectionBody::Inputs(
            summary
                .inputs
                .iter()
                .map(|input| InputRow {
                    current: monitor.current_input.as_ref() == Some(input),
                    shortcut: shortcut_for(shortcuts, &summary.id, input),
                    input: input.clone(),
                })
                .collect(),
        ),
    };
    MonitorSection {
        monitor_id: summary.id.clone(),
        title: summary
            .alias
            .clone()
            .unwrap_or_else(|| summary.id.to_string()),
        subtitle: summary
            .identity
            .model_name
            .clone()
            .unwrap_or_else(|| summary.description.clone()),
        error: monitor
            .error
            .as_ref()
            .map(|error| format!("Current input unavailable: {error}")),
        body,
    }
}

/// Why `monitor` offers no inputs, if it offers none.
fn notice(monitor: &MonitorState) -> Option<String> {
    let summary = &monitor.summary;
    if summary.ddc_error.is_some() {
        Some("This monitor doesn't answer DDC/CI.".to_owned())
    } else if let Some(error) = &summary.input_error {
        Some(format!("Couldn't read this monitor's inputs: {error}"))
    } else if summary.inputs.is_empty() {
        Some("This monitor doesn't report input switching.".to_owned())
    } else {
        None
    }
}

fn shortcut_for(
    shortcuts: &[ShortcutRegistration],
    monitor_id: &MonitorId,
    input: &Input,
) -> Option<String> {
    let name = input.name();
    shortcuts
        .iter()
        .find(|registration| {
            registration.state == RegistrationState::Active
                && registration.binding.monitor_id == *monitor_id
                && registration.binding.input == name
        })
        .map(|registration| registration.binding.shortcut.to_string())
}
