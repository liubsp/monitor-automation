//! Which apps may keep the screen on.

use super::{Access, App, AppId, OtherApps, Protection};
use std::collections::{BTreeMap, BTreeSet};

/// An app that keeps the screen on, or would have a reason to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// `None` when the system tells that some app does, but not which.
    pub app: Option<App>,
    /// It asked the system to keep the screen on.
    pub asks: bool,
    /// It is in front and fills a display.
    pub full_screen: bool,
    /// It plays sound or says it plays a video.
    pub playing: bool,
    pub game: bool,
}

impl Holder {
    #[must_use]
    pub fn of(app: App) -> Self {
        Self {
            app: Some(app),
            asks: false,
            full_screen: false,
            playing: false,
            game: false,
        }
    }

    fn id(&self) -> Option<&AppId> {
        self.app.as_ref().map(|app| &app.id)
    }

    /// Somebody follows it without touching the computer: a video, a call,
    /// or a game. A full-screen game may forget to ask.
    fn is_watched(&self) -> bool {
        if self.full_screen {
            self.asks || self.playing || self.game
        } else {
            self.asks && self.playing
        }
    }
}

/// Whether `holder` may keep the screen on.
#[must_use]
pub fn allows(settings: &Protection, holder: &Holder) -> bool {
    let rule = holder.id().and_then(|id| settings.apps.get(id));
    match (rule.map(|rule| rule.access), settings.other_apps) {
        (Some(Access::Block), _) | (None, OtherApps::Never) => false,
        (Some(Access::Allow), _) => holder.asks || holder.full_screen,
        (None, OtherApps::WhenWatching) => holder.is_watched(),
        (None, OtherApps::Always) => holder.asks || holder.is_watched(),
    }
}

/// What can be seen where the system tells only that some app keeps the
/// screen on, as Windows does to programs without administrator rights.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signs {
    /// Some app asked to keep the screen on.
    pub asked: bool,
    /// The app in front, when it fills a display, and whether it is a game.
    pub full_screen: Option<(App, bool)>,
    /// The apps that play sound and have a window to watch.
    pub playing: Vec<App>,
    pub running: Vec<App>,
}

/// Works out who may have asked: the apps somebody would watch, and those
/// with a rule that run. When there is none, some unnamed app has.
#[must_use]
pub fn infer(settings: &Protection, signs: Signs) -> Vec<Holder> {
    let asked = signs.asked;
    let mut holders = BTreeMap::<AppId, Holder>::new();
    if let Some((app, game)) = signs.full_screen {
        let holder = Holder {
            full_screen: true,
            game,
            ..Holder::of(app.clone())
        };
        holders.insert(app.id, holder);
    }
    for app in signs.playing {
        if asked || holders.contains_key(&app.id) {
            let holder = holders
                .entry(app.id.clone())
                .or_insert_with(|| Holder::of(app));
            holder.playing = true;
        }
    }
    if asked {
        for app in signs.running {
            if settings.apps.contains_key(&app.id) {
                holders
                    .entry(app.id.clone())
                    .or_insert_with(|| Holder::of(app));
            }
        }
        if holders.is_empty() {
            return vec![Holder {
                app: None,
                asks: true,
                full_screen: false,
                playing: false,
                game: false,
            }];
        }
    }
    holders
        .into_values()
        .map(|holder| Holder {
            asks: asked,
            ..holder
        })
        .collect()
}

/// Whether a request's name says that its app plays a video, as browsers and
/// players name theirs. Whole words only: "display" is no "play".
#[must_use]
pub fn names_playback(request: &str) -> bool {
    let words = request
        .split(|character: char| !character.is_alphanumeric())
        .map(str::to_lowercase)
        .collect::<BTreeSet<_>>();
    ["video", "playback", "playing"]
        .into_iter()
        .any(|word| words.contains(word))
}
