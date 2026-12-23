//! What Settings says of OLED protection, with no UI toolkit or
//! platform code.

use crate::protection::{App, AppRule, MonitorRule, OtherApps, Protection, protector::Protector};

/// The delays Settings offers.
const DELAYS: [u32; 9] = [60, 120, 180, 300, 600, 900, 1200, 1800, 3600];

/// How long before Settings offers to dim, and how much.
const DIM_BEFORE: [u32; 5] = [10, 20, 30, 60, 120];
const DIM_PERCENTS: [u32; 7] = [20, 35, 50, 60, 70, 80, 90];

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
        protector.look();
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

/// A length of time in the largest unit that holds it whole.
fn words(seconds: u64) -> String {
    let (count, unit) = match seconds {
        _ if seconds >= 3600 && seconds.is_multiple_of(3600) => (seconds / 3600, "hour"),
        _ if seconds >= 60 && seconds.is_multiple_of(60) => (seconds / 60, "minute"),
        _ => (seconds, "second"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural}")
}
