//! What the popup and Settings say of OLED protection, with no UI toolkit or
//! platform code.

use crate::protection::{
    App, AppRule, MonitorRule, OtherApps, Protection, guard::Status, protector::Protector,
};
use std::time::Duration;

/// OLED protection in the popup, which leaves it out while it is off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectionSection {
    pub text: String,
    pub detail: Option<String>,
    pub paused: bool,
}

/// The delays Settings offers.
const DELAYS: [u32; 9] = [60, 120, 180, 300, 600, 900, 1200, 1800, 3600];

/// How long before Settings offers to dim, and how much.
const DIM_BEFORE: [u32; 5] = [10, 20, 30, 60, 120];
const DIM_PERCENTS: [u32; 7] = [20, 35, 50, 60, 70, 80, 90];

#[must_use]
pub fn protection_section(status: &Status) -> Option<ProtectionSection> {
    let mut detail = None;
    let text = match status {
        Status::Off => return None,
        Status::Paused(left) => {
            format!("Paused for {} min", left.as_secs().div_ceil(60).max(1))
        }
        Status::KeptOn(apps) if apps.is_empty() => "An app keeps the screen on".to_owned(),
        Status::KeptOn(apps) => format!("Kept on by {}", list(apps, "and")),
        Status::Ready {
            black,
            off,
            left_on,
            ignored,
        } => {
            let ignoring =
                (!ignored.is_empty()).then(|| format!("Ignoring {}", list(ignored, "and")));
            let left_on = match left_on {
                0 => None,
                1 => Some("1 monitor isn't protected".to_owned()),
                count => Some(format!("{count} monitors aren't protected")),
            };
            let details = [ignoring, left_on].into_iter().flatten();
            detail = details.reduce(|first, second| format!("{first} · {second}"));
            let black = black.iter().copied().map(short).collect::<Vec<_>>();
            let black = (!black.is_empty()).then(|| list(&black, "or"));
            match (black, off) {
                (Some(black), Some(off)) => {
                    format!("Black after {black}, off after {}", short(*off))
                }
                (Some(black), None) => format!("Black after {black} without input"),
                (None, Some(off)) => format!("Off after {} without input", short(*off)),
                (None, None) => "No monitor in use is protected".to_owned(),
            }
        }
    };
    Some(ProtectionSection {
        text,
        detail,
        paused: matches!(status, Status::Paused(_)),
    })
}

/// OLED protection in Settings, which edits `settings` in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectionForm {
    pub settings: Protection,
    /// The apps to set a rule for: those with one, and those that asked to
    /// keep the screen on.
    pub apps: Vec<AppRow>,
    /// The other apps that run.
    pub addable: Vec<App>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRow {
    pub app: App,
    pub status: Option<&'static str>,
}

impl ProtectionForm {
    #[must_use]
    pub fn open(settings: Protection, protector: &Protector) -> Self {
        let mut form = Self {
            settings,
            apps: protector
                .seen()
                .into_iter()
                .map(|seen| AppRow {
                    app: seen.app,
                    status: Some(if seen.asks_now {
                        "Asks to keep the screen on now."
                    } else {
                        "Asked to keep the screen on."
                    }),
                })
                .collect(),
            addable: protector.running_apps(),
        };
        form.list_rules();
        form
    }

    /// Lists every app with a rule. One whose rule goes stays listed until
    /// Settings closes, to set another.
    pub fn list_rules(&mut self) {
        for (id, AppRule { name, .. }) in &self.settings.apps {
            if !self.apps.iter().any(|row| row.app.id == *id) {
                self.apps.push(AppRow {
                    app: App {
                        id: id.clone(),
                        name: name.clone(),
                    },
                    status: None,
                });
            }
        }
        let apps = &self.apps;
        self.addable
            .retain(|app| !apps.iter().any(|row| row.app.id == app.id));
    }
}

fn delays(set: Option<u32>) -> Vec<u32> {
    offered(&DELAYS, set)
}

/// The values to choose from, with the one that is set.
fn offered(values: &[u32], set: Option<u32>) -> Vec<u32> {
    let mut values = values.to_vec();
    if let Some(set) = set
        && let Err(at) = values.binary_search(&set)
    {
        values.insert(at, set);
    }
    values
}

/// How long before the screen goes dark it can dim.
#[must_use]
pub fn dim_choices(set: Option<u32>) -> Vec<(Option<u32>, String)> {
    offered(&DIM_BEFORE, set)
        .into_iter()
        .map(|before| (Some(before), format!("{} before", words(before.into()))))
        .chain([(None, "Never".to_owned())])
        .collect()
}

#[must_use]
pub fn percent_choices(set: u32) -> Vec<(u32, String)> {
    offered(&DIM_PERCENTS, Some(set))
        .into_iter()
        .map(|percent| (percent, format!("{percent}%")))
        .collect()
}

/// What one monitor can do instead of what is set for all.
#[must_use]
pub fn rule_choices(set: Option<MonitorRule>) -> Vec<(Option<MonitorRule>, String)> {
    let set = match set {
        Some(MonitorRule::BlackAfterSeconds(delay)) => Some(delay),
        _ => None,
    };
    let own = delays(set).into_iter().map(|delay| {
        (
            Some(MonitorRule::BlackAfterSeconds(delay)),
            format!("Black after {}", words(delay.into())),
        )
    });
    [(None, "Same as above".to_owned())]
        .into_iter()
        .chain(own)
        .chain([
            (Some(MonitorRule::OnlyOff), "Only turn off".to_owned()),
            (Some(MonitorRule::Unprotected), "Not protected".to_owned()),
        ])
        .collect()
}

#[must_use]
pub fn rule_caption(rule: Option<MonitorRule>) -> &'static str {
    match rule {
        None => "Follows the settings for all monitors.",
        Some(MonitorRule::BlackAfterSeconds(_)) => "Goes black after a time of its own.",
        Some(MonitorRule::OnlyOff) => "Shows no black screen, but turns off when the others do.",
        Some(MonitorRule::Unprotected) => {
            "Stays on. The others then go black, but no display turns off."
        }
    }
}

/// The delays to choose from, with the one that is set.
#[must_use]
pub fn delay_choices(set: Option<u32>) -> Vec<(Option<u32>, String)> {
    delays(set)
        .into_iter()
        .map(|delay| (Some(delay), words(delay.into())))
        .chain([(None, "Never".to_owned())])
        .collect()
}

pub const OTHER_APPS: [(OtherApps, &str); 3] = [
    (OtherApps::WhenWatching, "Video, calls and games"),
    (OtherApps::Never, "Only apps allowed below"),
    (OtherApps::Always, "All but apps blocked below"),
];

fn short(duration: Duration) -> String {
    let (count, unit) = largest_unit(duration.as_secs());
    let unit = match unit {
        "hour" => "h",
        "minute" => "min",
        _ => "s",
    };
    format!("{count} {unit}")
}

fn words(seconds: u64) -> String {
    let (count, unit) = largest_unit(seconds);
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural}")
}

/// A length of time in the largest unit that holds it whole.
fn largest_unit(seconds: u64) -> (u64, &'static str) {
    match seconds {
        _ if seconds >= 3600 && seconds.is_multiple_of(3600) => (seconds / 3600, "hour"),
        _ if seconds >= 60 && seconds.is_multiple_of(60) => (seconds / 60, "minute"),
        _ => (seconds, "second"),
    }
}

/// "A", "A and B", "A, B and C", with `and` or another word.
fn list(names: &[String], and: &str) -> String {
    match names {
        [] => String::new(),
        [name] => name.clone(),
        [names @ .., last] => format!("{} {and} {last}", names.join(", ")),
    }
}
