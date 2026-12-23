//! What the popup shows, derived from the popup state, with no UI toolkit or
//! platform code.

use crate::{
    app::{AMBIGUOUS_HANDLE, DUPLICATED, DdcOperation, NO_DDC_RESPONSE, Problem},
    identity::MonitorId,
    input::Input,
    monitor::NoHandle,
    tray::{
        popup_state::{MonitorState, PopupState},
        settings_controller::{RegistrationState, ShortcutRegistration},
        wording::shortcut_label,
    },
};

/// The popup's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopupContent {
    /// A message in place of the monitors.
    Message { kind: MessageKind, note: Note },
    /// One section per connected monitor.
    Monitors(Vec<MonitorSection>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Loading,
    Empty,
    Error,
}

/// One monitor, or a connected display Windows isn't using.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorSection {
    pub monitor_id: MonitorId,
    /// The alias, or the stable ID when there is none.
    pub title: String,
    /// The model.
    pub subtitle: String,
    /// A failed read or write, shown above the inputs.
    pub error: Option<Note>,
    pub body: SectionBody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SectionBody {
    Inputs(Vec<InputRow>),
    /// Why the monitor offers no inputs.
    Notice(Note),
    /// The display is connected, but Windows isn't using it.
    NotInUse,
}

/// A short message in a monitor's card, with the error behind it as a
/// secondary detail where that helps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    pub detail: Option<String>,
}

impl Note {
    fn plain(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            detail: None,
        }
    }
}

impl From<&Problem> for Note {
    fn from(problem: &Problem) -> Self {
        Self {
            text: problem.message.clone(),
            detail: problem.detail.clone(),
        }
    }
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
    let message = |kind, text| PopupContent::Message {
        kind,
        note: Note::plain(text),
    };
    if let Some(error) = state.error() {
        return PopupContent::Message {
            kind: MessageKind::Error,
            note: Note {
                text: "Couldn't read the connected displays.".to_owned(),
                detail: Some(error.to_owned()),
            },
        };
    }
    if state.is_loading() {
        return message(MessageKind::Loading, "Loading monitors…");
    }
    if state.monitors().is_empty() {
        return message(MessageKind::Empty, "No monitors found.");
    }
    // Displays Windows isn't using go last.
    let (in_use, idle): (Vec<_>, Vec<_>) = state
        .monitors()
        .iter()
        .partition(|monitor| monitor.summary.in_use());
    PopupContent::Monitors(
        in_use
            .into_iter()
            .chain(idle)
            .map(|monitor| section(monitor, shortcuts))
            .collect(),
    )
}

fn section(monitor: &MonitorState, shortcuts: &[ShortcutRegistration]) -> MonitorSection {
    let summary = &monitor.summary;
    let body = match notice(monitor) {
        Some(body) => body,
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
        // The card of a display without DDC/CI already says why a shortcut
        // for it can't switch.
        error: monitor
            .error
            .as_ref()
            .filter(|_| summary.no_ddc.is_none())
            .map(Note::from),
        body,
    }
}

/// Why `monitor` offers no inputs, if it offers none.
fn notice(monitor: &MonitorState) -> Option<SectionBody> {
    let summary = &monitor.summary;
    let note = if let Some(reason) = &summary.no_ddc {
        match reason {
            NoHandle::NotInUse => return Some(SectionBody::NotInUse),
            NoHandle::Mirrored => Note::plain(DUPLICATED),
            NoHandle::Ambiguous => Note::plain(AMBIGUOUS_HANDLE),
            NoHandle::Unavailable(_) => Note::plain(NO_DDC_RESPONSE),
        }
    } else if let Some(error) = &summary.input_error {
        // A display that doesn't answer is fully explained without the error.
        let problem = Problem::ddc(DdcOperation::ReadCapabilities, error);
        Note {
            text: problem.message,
            detail: problem.detail.filter(|_| !error.is_no_response()),
        }
    } else if summary.inputs.is_empty() {
        Note::plain("This monitor doesn't report input switching.")
    } else {
        return None;
    };
    Some(SectionBody::Notice(note))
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
        .map(|registration| shortcut_label(registration.binding.shortcut))
}
