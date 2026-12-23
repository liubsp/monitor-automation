//! OLED protection: once nobody has used the computer for a while, the
//! screen goes black or the displays turn off, also when an app keeps them
//! on that has no business doing so.
//!
//! The settings, the [`policy`] on apps, the [`guard`] that decides, and the
//! [`protector`] that runs it are portable. The tray app's native modules
//! watch the system and act on it.

pub mod guard;
pub mod policy;
pub mod protector;

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

/// The shortest delay. A shorter one would black out a screen being read.
pub const MIN_DELAY_SECONDS: u32 = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Protection {
    pub enabled: bool,
    /// When every display shows black, which wakes at once.
    pub black_after_seconds: Option<u32>,
    /// When the displays turn off, which lets a panel run its own care.
    pub off_after_seconds: Option<u32>,
    /// Whether the apps without a rule may keep the screen on.
    pub other_apps: OtherApps,
    /// The apps with a rule of their own.
    pub apps: BTreeMap<AppId, AppRule>,
}

impl Default for Protection {
    fn default() -> Self {
        Self {
            enabled: false,
            black_after_seconds: Some(5 * 60),
            off_after_seconds: Some(30 * 60),
            other_apps: OtherApps::WhenWatching,
            apps: BTreeMap::new(),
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

    /// When the first of the two happens.
    #[must_use]
    pub fn first_after(&self) -> Option<Duration> {
        self.black_after().into_iter().chain(self.off_after()).min()
    }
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
