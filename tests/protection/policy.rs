use monitor_automation::protection::{
    Access, App, AppId, AppRule, OtherApps, Protection,
    policy::{Holder, Signs, allows, infer, names_playback},
};

pub fn app(name: &str) -> App {
    App {
        id: AppId::new(format!("test.{name}")),
        name: name.to_owned(),
    }
}

/// A tool that keeps the computer awake for no picture.
pub fn caffeine() -> Holder {
    Holder {
        asks: true,
        ..Holder::of(app("Caffeine"))
    }
}

/// A video or a call in a window.
pub fn video() -> Holder {
    Holder {
        asks: true,
        playing: true,
        ..Holder::of(app("Browser"))
    }
}

pub fn protection(other_apps: OtherApps, rules: &[(&str, Access)]) -> Protection {
    Protection {
        enabled: true,
        other_apps,
        apps: rules
            .iter()
            .map(|(name, access)| {
                let App { id, name } = app(name);
                let rule = AppRule {
                    name,
                    access: *access,
                };
                (id, rule)
            })
            .collect(),
        ..Protection::default()
    }
}

#[test]
fn by_default_only_what_somebody_watches_keeps_the_screen_on() {
    let settings = protection(OtherApps::WhenWatching, &[]);
    let full_screen = |holder: Holder| Holder {
        full_screen: true,
        ..holder
    };
    let game = Holder {
        game: true,
        ..Holder::of(app("Game"))
    };
    let silent_app = Holder::of(app("Terminal"));
    let music = Holder {
        playing: true,
        ..Holder::of(app("Music"))
    };

    assert!(allows(&settings, &video()));
    assert!(
        allows(&settings, &full_screen(caffeine())),
        "a film without sound"
    );
    assert!(
        allows(&settings, &full_screen(game.clone())),
        "a game that doesn't ask"
    );
    assert!(
        allows(&settings, &full_screen(music.clone())),
        "a game not known as one"
    );

    assert!(!allows(&settings, &caffeine()));
    assert!(!allows(&settings, &music), "music needs no screen");
    assert!(!allows(&settings, &full_screen(silent_app)));
    assert!(!allows(&settings, &game), "a game behind other windows");
}

#[test]
fn an_allow_list_lets_only_its_apps_keep_the_screen_on() {
    let settings = protection(OtherApps::Never, &[("Caffeine", Access::Allow)]);

    assert!(allows(&settings, &caffeine()));
    assert!(!allows(&settings, &video()));
    let quiet = Holder {
        asks: false,
        ..caffeine()
    };
    assert!(
        !allows(&settings, &quiet),
        "an allowed app that doesn't ask"
    );
    assert!(
        allows(
            &settings,
            &Holder {
                full_screen: true,
                ..quiet
            }
        ),
        "an allowed app that fills the screen needn't ask"
    );
}

#[test]
fn a_deny_list_leaves_out_only_its_apps() {
    let settings = protection(OtherApps::Always, &[("Browser", Access::Block)]);

    assert!(allows(&settings, &caffeine()));
    assert!(!allows(&settings, &video()));
    let unnamed = Holder {
        app: None,
        ..caffeine()
    };
    assert!(allows(&settings, &unnamed));
    assert!(!allows(&protection(OtherApps::WhenWatching, &[]), &unnamed));
}

#[test]
fn a_blocked_app_stays_blocked_in_full_screen() {
    let settings = protection(OtherApps::WhenWatching, &[("Browser", Access::Block)]);
    let film = Holder {
        full_screen: true,
        ..video()
    };
    assert!(!allows(&settings, &film));
}

#[test]
fn a_request_names_playback_only_in_whole_words() {
    for name in ["Video Wake Lock", "video-playing", "WebKit Media Playback"] {
        assert!(names_playback(name), "{name}");
    }
    for name in [
        "Keep the display on",
        "displaying a page",
        "Blink Wake Lock",
        "",
    ] {
        assert!(!names_playback(name), "{name}");
    }
}

/// Whether the screen stays on where only signs tell who keeps it on.
fn stays_on(settings: &Protection, signs: Signs) -> bool {
    infer(settings, signs)
        .iter()
        .any(|holder| allows(settings, holder))
}

#[test]
fn where_the_system_names_no_app_what_is_watched_still_keeps_the_screen_on() {
    let settings = protection(OtherApps::WhenWatching, &[]);
    let asked = Signs {
        asked: true,
        running: vec![app("Caffeine"), app("Browser")],
        ..Signs::default()
    };
    assert!(!stays_on(&settings, asked.clone()));
    let video = Signs {
        playing: vec![app("Browser")],
        ..asked.clone()
    };
    assert!(stays_on(&settings, video));
    let film = Signs {
        full_screen: Some((app("Player"), false)),
        ..asked
    };
    assert!(stays_on(&settings, film));

    let music = Signs {
        playing: vec![app("Music")],
        ..Signs::default()
    };
    assert!(!stays_on(&settings, music), "nobody asked");
    let game = Signs {
        full_screen: Some((app("Game"), true)),
        ..Signs::default()
    };
    assert!(stays_on(&settings, game));
}

#[test]
fn where_the_system_names_no_app_the_rules_count_for_the_apps_that_run() {
    let asked = |running: &[&str]| Signs {
        asked: true,
        running: running.iter().map(|name| app(name)).collect(),
        ..Signs::default()
    };
    let allowed = protection(OtherApps::Never, &[("Caffeine", Access::Allow)]);
    assert!(stays_on(&allowed, asked(&["Caffeine"])));
    assert!(!stays_on(&allowed, asked(&["Browser"])));
    let blocked = protection(OtherApps::Always, &[("Caffeine", Access::Block)]);
    assert!(!stays_on(&blocked, asked(&["Caffeine", "Browser"])));
    assert!(stays_on(&blocked, asked(&["Browser"])));
}
