//! Which rules the displays follow.

use super::{MonitorRule, Protection};
use crate::identity::MonitorId;
use std::{collections::BTreeMap, time::Duration};

/// The displays in use, by the name of the source the system shows them on,
/// and the monitors on them. One it doesn't know yet follows the settings for
/// all of them.
#[derive(Default)]
pub(super) struct Displays {
    pub in_use: Vec<String>,
    /// More than one monitor shows the same picture.
    monitors: BTreeMap<String, Vec<MonitorId>>,
}

/// What becomes of the displays once nobody uses the computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// When the displays turn off, unless one is to stay on.
    pub off: Option<Duration>,
    /// Each display in use, and when it darkens, if ever.
    pub displays: Vec<(String, Option<Duration>)>,
    /// How many displays stay on because one is to.
    pub left_on: usize,
}

impl Displays {
    /// Takes the monitors just listed. A display that wasn't listed keeps
    /// its own, since a monitor that is off may not answer.
    pub fn connect(&mut self, monitors: impl IntoIterator<Item = (String, MonitorId)>) {
        let mut listed = BTreeMap::<String, Vec<MonitorId>>::new();
        for (display, monitor) in monitors {
            listed.entry(display).or_default().push(monitor);
        }
        self.monitors.extend(listed);
    }

    pub fn plan(&self, settings: &Protection) -> Plan {
        // Before the system was asked, there is one like any other.
        let unknown = [String::new()];
        let in_use = if self.in_use.is_empty() {
            &unknown
        } else {
            self.in_use.as_slice()
        };
        let rules = in_use
            .iter()
            .map(|display| (display, self.rules(display, settings)))
            .collect::<Vec<_>>();
        let unprotected = rules
            .iter()
            .any(|(_, rules)| rules.iter().all(|it| *it == Some(MonitorRule::Unprotected)));
        let off = settings.off_after().filter(|_| !unprotected);
        let displays = rules
            .into_iter()
            .map(|(display, rules)| {
                let first = rules
                    .into_iter()
                    .filter_map(|rule| first_after(rule, settings, off))
                    .min();
                (display.clone(), first)
            })
            .collect::<Vec<_>>();
        let left_on = if unprotected {
            displays.iter().filter(|(_, first)| first.is_none()).count()
        } else {
            0
        };
        Plan {
            off,
            displays,
            left_on,
        }
    }

    /// Whether `display` ever shows black before the displays turn off.
    pub fn shows_black(&self, display: &str, settings: &Protection) -> bool {
        self.rules(display, settings)
            .iter()
            .any(|rule| !matches!(rule, Some(MonitorRule::OnlyOff | MonitorRule::Unprotected)))
    }

    /// The rule of each monitor on `display`, never empty.
    fn rules(&self, display: &str, settings: &Protection) -> Vec<Option<MonitorRule>> {
        match self.monitors.get(display) {
            Some(monitors) => monitors
                .iter()
                .map(|monitor| settings.monitors.get(monitor).copied())
                .collect(),
            None => vec![None],
        }
    }
}

/// When a monitor darkens: when it shows black or, sooner, when the displays
/// turn off. When they can't, for one that is to stay on, black takes the
/// place of off.
fn first_after(
    rule: Option<MonitorRule>,
    settings: &Protection,
    off: Option<Duration>,
) -> Option<Duration> {
    let black = match rule {
        None => settings.black_after(),
        Some(MonitorRule::BlackAfterSeconds(delay)) => Some(super::seconds(delay)),
        Some(MonitorRule::OnlyOff) => return off,
        Some(MonitorRule::Unprotected) => return None,
    };
    black.into_iter().chain(settings.off_after()).min()
}
