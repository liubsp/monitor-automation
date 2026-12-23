//! OLED protection: once nobody has used the computer for a while, the
//! screen goes black or the displays turn off, also when an app keeps them
//! on that has no business doing so.
//!
//! The settings, the [`policy`] on apps, `displays` (which settings each one
//! follows), the [`guard`] that decides, and the [`protector`] that runs it are
//! portable. The tray app's native modules
//! watch the system and act on it.

mod displays;
pub mod guard;
pub mod policy;
pub mod protector;

use crate::identity::MonitorId;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::RangeInclusive, time::Duration};

/// The shortest delay. A shorter one would black out a screen being read.
pub const MIN_DELAY_SECONDS: u32 = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Protection {
    pub enabled: bool,
    /// When a display shows black, which wakes at once.
    pub black_after_seconds: Option<u32>,
    /// When the displays turn off, which lets a panel run its own care.
    pub off_after_seconds: Option<u32>,
    /// The warning before either. Left out of the file while it is as it
    /// comes.
    #[serde(default, skip_serializing_if = "Dimming::is_default")]
    pub dimming: Dimming,
    /// Whether the apps without a rule may keep the screen on.
    pub other_apps: OtherApps,
    /// The apps with a rule of their own.
    pub apps: BTreeMap<AppId, AppRule>,
    /// The monitors with a rule of their own. Left out of the file while
    /// there are none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub monitors: BTreeMap<MonitorId, MonitorRule>,
}

impl Default for Protection {
    fn default() -> Self {
        Self {
            enabled: false,
            black_after_seconds: Some(5 * 60),
            off_after_seconds: Some(30 * 60),
            dimming: Dimming::default(),
            other_apps: OtherApps::WhenWatching,
            apps: BTreeMap::new(),
            monitors: BTreeMap::new(),
        }
    }
}

impl Protection {
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    #[must_use]
    pub fn black_after(&self) -> Option<Duration> {
        self.black_after_seconds.map(seconds)
    }

    #[must_use]
    pub fn off_after(&self) -> Option<Duration> {
        self.off_after_seconds.map(seconds)
    }

    /// The delays set, whatever for.
    pub fn delays(&self) -> impl Iterator<Item = u32> {
        let own = self.monitors.values().filter_map(|rule| match rule {
            MonitorRule::BlackAfterSeconds(delay) => Some(*delay),
            MonitorRule::OnlyOff | MonitorRule::Unprotected => None,
        });
        [self.black_after_seconds, self.off_after_seconds]
            .into_iter()
            .flatten()
            .chain(own)
    }
}

/// How the screen dims before it goes black or off, for somebody who reads to
/// move the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimming {
    /// How long before, or never. A delay shorter than twice this dims
    /// halfway.
    pub seconds_before: Option<u32>,
    /// How dark: clear at 0, black at 100.
    pub percent: u32,
}

/// Lighter, one wouldn't notice; darker, one couldn't read on.
pub const DIM_PERCENT: RangeInclusive<u32> = 5..=90;

impl Default for Dimming {
    fn default() -> Self {
        Self {
            seconds_before: Some(30),
            percent: 35,
        }
    }
}

impl Dimming {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// When a display dims that darkens after `first`.
    fn starts(&self, first: Duration) -> Duration {
        let before = self.seconds_before.map(seconds).unwrap_or_default();
        first - before.min(first / 2)
    }
}

/// How a monitor differs from the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorRule {
    /// It goes black after a time of its own.
    BlackAfterSeconds(u32),
    /// It never shows black, but turns off with the others.
    OnlyOff,
    /// It stays on, and so no display turns off, since the system only turns
    /// off all of them.
    Unprotected,
}

fn seconds(seconds: u32) -> Duration {
    Duration::from_secs(seconds.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OtherApps {
    /// While they play a video, hold a call, or run a game.
    WhenWatching,
    /// Never: the rules are a list of the apps that may.
    Never,
    /// Always, as without this app: the rules are a list of those that may not.
    Always,
}

/// What an app is known by: its bundle identifier on macOS, the name of its
/// program for a macOS command-line tool and on Windows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppId(String);

impl AppId {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppRule {
    /// The app's name when the rule was made, to show it while it isn't running.
    pub name: String,
    pub access: Access,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    Allow,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct App {
    pub id: AppId,
    pub name: String,
}
