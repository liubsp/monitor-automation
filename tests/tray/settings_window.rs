use crate::support::{
    BACKUP, HDMI_1, HDMI_2, PROFILES, World, configured, label_containing, look, monitor_config,
    monitor_id, not_in_use, shortcut, summary, usb_c,
};
use cpui::accesskit::Toggled;
use cpui_test::Role;
use monitor_automation::{
    config::Config,
    profile::{ProfileError, ProfilesFileError},
    tray::{settings_model::CaptureInput, startup::StartupState, wording, worker::WorkerEvent},
};
use std::collections::BTreeMap;

pub(crate) mod app;
mod layout;

use app::{
    aliases, buttons, click_nth, label, labels_ending, labels_named, open, press, save, set_alias,
    settings, switch,
};

const KEY_CONTROL: u32 = 0x11;
const KEY_ESCAPE: u32 = 0x1b;
const KEY_F13: u32 = 0x7c;

#[test]
fn each_connected_monitor_shows_its_alias_and_shortcuts_and_a_withdrawn_input_can_be_cleared() {
    let mut config = configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1"), (HDMI_2, "Ctrl+Alt+9")],
    );
    config
        .monitors
        .insert(monitor_id("TWO"), monitor_config(None, &[]));
    let world = World::new(Ok(config));
    let mut harness = settings(&world, &["ONE", "TWO"]);

    assert!(label(&harness, wording::STARTUP).is_some());
    assert!(label(&harness, "Panel ONE").is_some());
    assert!(label(&harness, "Panel TWO").is_some());
    assert_eq!(aliases(&harness), ["desk", ""]);
    assert_eq!(
        labels_ending(&harness, " shortcut"),
        [
            "USB-C shortcut",
            "DisplayPort 1 shortcut",
            "HDMI 1 shortcut",
            "hdmi-2 shortcut",
            "USB-C shortcut",
            "DisplayPort 1 shortcut",
            "HDMI 1 shortcut",
        ]
    );
    assert!(label(&harness, "This monitor doesn't offer this input now.").is_some());
    for key in ["Ctrl+Alt+1", "Ctrl+Alt+9"]
        .into_iter()
        .flat_map(|text| wording::shortcut_keys(shortcut(text)))
    {
        assert!(!labels_named(&harness, &key).is_empty(), "{key}");
    }
    let change = buttons(&harness, "Change shortcut");
    assert_eq!(
        change
            .iter()
            .map(|button| button.node.is_disabled())
            .collect::<Vec<_>>(),
        [false, false, false, true, false, false, false],
        "a withdrawn input can't take a new shortcut"
    );

    click_nth(&mut harness, "Clear shortcut", 3);
    save(&mut harness);

    assert_eq!(
        world.saved().monitors[&monitor_id("ONE")].shortcuts,
        BTreeMap::from([(usb_c().name(), shortcut("Ctrl+Alt+1"))])
    );
    assert!(
        label(&harness, "hdmi-2 shortcut").is_none(),
        "a cleared and saved withdrawn row goes"
    );
}

#[test]
fn a_display_windows_isnt_using_keeps_an_editable_alias_and_its_saved_shortcuts() {
    let world = World::new(Ok(configured(
        "TV",
        Some("Living room"),
        &[(HDMI_1, "Ctrl+Alt+5")],
    )));
    let mut coordinator = world.coordinator();
    world.connect_monitors(&mut coordinator, vec![summary("ONE"), not_in_use("TV")]);
    let mut harness = open(coordinator, (look().sizes.settings_window.0, 1400.0));

    assert_eq!(aliases(&harness), ["", "Living room"]);
    assert_eq!(
        labels_ending(&harness, " shortcut"),
        [
            "USB-C shortcut",
            "DisplayPort 1 shortcut",
            "HDMI 1 shortcut"
        ],
        "a display Windows isn't using has no shortcut rows"
    );
    assert!(label_containing(
        &harness,
        "Windows isn't using this display"
    ));

    set_alias(&mut harness, 1, "TV");
    save(&mut harness);

    let saved = world.saved().monitors[&monitor_id("TV")].clone();
    assert_eq!(saved.alias.as_deref(), Some("TV"));
    assert_eq!(
        saved.shortcuts,
        BTreeMap::from([(HDMI_1.name(), shortcut("Ctrl+Alt+5"))]),
        "its shortcuts are kept as they were"
    );
}

#[test]
fn settings_opened_before_the_first_structure_offers_no_alias_field_until_it_arrives() {
    let world = World::new(Ok(configured("ONE", Some("desk"), &[])));
    let coordinator = world.coordinator();
    let mut harness = open(coordinator, look().sizes.settings_window);

    assert!(harness.all(Role::TextInput).is_empty());
    assert!(label(&harness, "Looking for monitors…").is_some());
    let refresh = world.refreshes().into_iter().max().unwrap();
    assert_eq!(
        world.refreshes(),
        [1, 2],
        "opening Settings asks for the monitors"
    );

    world.events.borrow_mut().push_back(WorkerEvent::Structure {
        generation: refresh,
        monitors: vec![summary("ONE")],
    });
    harness.app.coordinator.drain_worker_events();
    harness.frame();

    assert_eq!(aliases(&harness), ["desk"]);
}

#[test]
fn a_captured_shortcut_fills_its_row_and_hotkeys_pause_only_while_capturing() {
    let world = World::new(Ok(configured("ONE", None, &[(usb_c(), "Ctrl+Alt+1")])));
    let mut harness = settings(&world, &["ONE"]);
    let active = world.hotkeys.borrow().active.clone();
    assert_eq!(active.len(), 1);

    click_nth(&mut harness, "Change shortcut", 2);
    assert!(harness.app.native.running);
    assert!(world.hotkeys.borrow().active.is_empty(), "suspended");
    assert!(label(&harness, "Press a shortcut").is_some());

    press(&mut harness, CaptureInput::key(u32::from(b'A')));
    assert!(harness.app.native.running, "a rejected key keeps capturing");
    assert!(label(&harness, wording::CAPTURE_MODIFIERS).is_some());

    harness.app.native.keys.extend([
        CaptureInput {
            control: true,
            ..CaptureInput::key(KEY_CONTROL)
        },
        CaptureInput {
            windows: true,
            ..CaptureInput::key(KEY_F13)
        },
    ]);
    harness.frame();
    harness.frame();

    assert!(!harness.app.native.running);
    assert_eq!(world.hotkeys.borrow().active, active, "resumed");
    assert!(label(&harness, "Press a shortcut").is_none());
    assert!(
        label(&harness, wording::CAPTURE_MODIFIERS).is_none(),
        "the rejected key's message goes with a shortcut that is accepted"
    );
    assert!(!labels_named(&harness, &wording::shortcut_keys(shortcut("Win+F13"))[0]).is_empty());
    assert!(!labels_named(&harness, "F13").is_empty());

    click_nth(&mut harness, "Change shortcut", 0);
    press(&mut harness, CaptureInput::key(KEY_ESCAPE));
    assert!(!harness.app.native.running);
    assert_eq!(world.hotkeys.borrow().active, active);

    save(&mut harness);
    let saved = world.saved();
    assert_eq!(
        saved.monitors[&monitor_id("ONE")].shortcuts,
        BTreeMap::from([
            (usb_c().name(), shortcut("Ctrl+Alt+1")),
            (HDMI_1.name(), shortcut("Win+F13")),
        ])
    );
    assert_eq!(world.hotkeys.borrow().active.len(), 2);

    assert!(label(&harness, "Settings saved.").is_some());
    click_nth(&mut harness, "Change shortcut", 0);
    press(
        &mut harness,
        CaptureInput {
            windows: true,
            ..CaptureInput::key(KEY_F13 + 1)
        },
    );
    assert!(
        label(&harness, "Settings saved.").is_none(),
        "a new shortcut isn't saved yet"
    );
}

#[test]
fn a_recording_ends_and_hotkeys_resume_when_its_monitor_goes_away() {
    let world = World::new(Ok(configured("ONE", None, &[(usb_c(), "Ctrl+Alt+1")])));
    let mut harness = settings(&world, &["ONE", "TWO"]);
    let active = world.hotkeys.borrow().active.clone();
    let last = buttons(&harness, "Change shortcut").len() - 1;
    click_nth(&mut harness, "Change shortcut", last);
    assert!(harness.app.native.running);

    world.connect(&mut harness.app.coordinator, &["ONE"]);
    harness.frame();

    assert!(!harness.app.native.running);
    assert_eq!(world.hotkeys.borrow().active, active);
}

#[test]
fn a_failed_save_keeps_the_edits_and_the_active_hotkeys() {
    let original = configured("ONE", Some("desk"), &[(usb_c(), "Ctrl+Alt+1")]);
    let world = World::new(Ok(original.clone()));
    let mut harness = settings(&world, &["ONE", "TWO"]);
    let active = world.hotkeys.borrow().active.clone();

    world.storage.borrow_mut().save_error = Some("synthetic disk full".to_owned());
    set_alias(&mut harness, 0, "office");
    click_nth(&mut harness, "Change shortcut", 2);
    save(&mut harness);

    assert!(label(&harness, "Settings weren't saved").is_some());
    assert!(label_containing(&harness, "synthetic disk full"));
    assert_eq!(aliases(&harness), ["office", ""]);
    assert_eq!(world.hotkeys.borrow().active, active);
    assert!(!harness.app.native.running, "saving ends a capture");
    assert_eq!(
        harness.app.coordinator.settings().active_config(),
        Some(&original)
    );

    world.storage.borrow_mut().save_error = None;
    let other = monitor_id("TWO").as_str().to_ascii_lowercase();
    set_alias(&mut harness, 0, &other);
    save(&mut harness);

    assert!(label(&harness, "A monitor ID can't be used as a name.").is_some());
    assert_eq!(aliases(&harness), [other.as_str(), ""]);
    assert_eq!(world.hotkeys.borrow().active, active);
    assert!(world.storage.borrow().saved.is_empty());
}

#[test]
fn ordinary_names_save_and_a_name_already_in_use_is_refused_on_its_own_row() {
    let world = World::new(Ok(Config::default()));
    let mut harness = settings(&world, &["ONE", "TWO"]);

    set_alias(&mut harness, 0, "Asus");
    set_alias(&mut harness, 1, " Living room ");
    save(&mut harness);

    assert!(label(&harness, "Settings saved.").is_some());
    let saved = world.saved();
    assert_eq!(saved.alias_for(&monitor_id("ONE")), Some("Asus"));
    assert_eq!(saved.alias_for(&monitor_id("TWO")), Some("Living room"));

    set_alias(&mut harness, 1, "ASUS");
    save(&mut harness);

    assert_eq!(world.storage.borrow().saved.len(), 1, "nothing more saved");
    assert_eq!(aliases(&harness), ["Asus", "ASUS"], "the edits stay");
    assert!(label(&harness, "Settings weren't saved").is_none());
    let refused = labels_named(&harness, "Another monitor already uses this name.");
    assert_eq!(refused.len(), 1, "only on the edited row");
    let second_card = label(&harness, "Panel TWO").unwrap().rect();
    assert!(refused[0].rect().y > second_card.y);

    set_alias(&mut harness, 1, "Asus 2");
    assert!(
        label(&harness, "Another monitor already uses this name.").is_none(),
        "editing the name clears its message"
    );
    let first_id = monitor_id("ONE").as_str().to_lowercase();
    set_alias(&mut harness, 1, &first_id);
    save(&mut harness);

    assert!(label(&harness, "A monitor ID can't be used as a name.").is_some());
    assert_eq!(world.storage.borrow().saved.len(), 1);
}

#[test]
fn a_registration_conflict_shows_only_on_its_own_row() {
    let world = World::new(Ok(configured("ONE", None, &[(usb_c(), "Ctrl+Alt+1")])));
    world
        .hotkeys
        .borrow_mut()
        .conflicts
        .insert(shortcut("Ctrl+Alt+2"));
    let mut harness = settings(&world, &["ONE"]);

    click_nth(&mut harness, "Change shortcut", 1);
    press(
        &mut harness,
        CaptureInput {
            control: true,
            alt: true,
            ..CaptureInput::key(u32::from(b'2'))
        },
    );
    save(&mut harness);

    assert!(label(&harness, "Settings saved.").is_some());
    let conflicts = labels_named(
        &harness,
        "This shortcut couldn't be turned on. Another program may be using it.",
    );
    assert_eq!(conflicts.len(), 1);
    let conflict = conflicts[0].rect();
    let own = label(&harness, "DisplayPort 1 shortcut").unwrap().rect();
    let next = label(&harness, "HDMI 1 shortcut").unwrap().rect();
    assert!(
        own.y < conflict.y && conflict.y + conflict.h <= next.y,
        "{own:?} {conflict:?} {next:?}"
    );
}

#[test]
fn the_startup_switch_shows_the_verified_state_and_keeps_it_when_a_change_fails() {
    let world = World::new(Ok(Config::default()));
    let mut harness = settings(&world, &["ONE"]);
    assert_eq!(switch(&harness), Toggled::False);

    harness.click_at(harness.all(Role::Switch)[0].center());
    harness.frame();
    assert_eq!(switch(&harness), Toggled::True);
    assert_eq!(world.startup.borrow().state, StartupState::Enabled);

    world.startup.borrow_mut().fail = Some("synthetic registry failure".to_owned());
    harness.click_at(harness.all(Role::Switch)[0].center());
    harness.frame();
    assert_eq!(
        switch(&harness),
        Toggled::True,
        "a failed change keeps the state"
    );
    assert!(label(&harness, wording::STARTUP_NOT_DISABLED).is_some());
    assert!(!label_containing(&harness, "synthetic registry failure"));

    for (state, notice) in [
        (StartupState::StaleApplicationPath, wording::STARTUP_STALE),
        (StartupState::NeedsApproval, wording::STARTUP_NEEDS_APPROVAL),
    ] {
        let world = World::new(Ok(Config::default()));
        world.startup.borrow_mut().state = state;
        let harness = settings(&world, &["ONE"]);
        assert_eq!(switch(&harness), Toggled::False);
        assert!(label_containing(&harness, notice));
    }
}

#[test]
fn closing_discards_the_edits_and_ends_a_capture_and_reopening_shows_the_active_settings() {
    let world = World::new(Ok(configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1")],
    )));
    let mut harness = settings(&world, &["ONE"]);
    let active = world.hotkeys.borrow().active.clone();
    let opened = world.refreshes().len();

    set_alias(&mut harness, 0, "office");
    click_nth(&mut harness, "Change shortcut", 1);
    let cancel = buttons(&harness, "Cancel");
    assert_eq!(cancel.len(), 2, "the capture's and the window's");
    let output = harness.click_at(cancel[1].center());

    assert!(output.close_window);
    assert!(!harness.app.native.running);
    assert_eq!(world.hotkeys.borrow().active, active);

    harness.frame();
    assert_eq!(
        aliases(&harness),
        ["desk"],
        "reopened with the active settings"
    );
    assert_eq!(world.refreshes().len(), opened + 1);

    // Closed by the title bar while capturing.
    click_nth(&mut harness, "Change shortcut", 1);
    assert!(harness.app.native.running);
    let app = &mut harness.app;
    app.window.close(&mut app.coordinator, &mut app.native);
    assert!(!harness.app.native.running);
    assert_eq!(world.hotkeys.borrow().active, active);
}

#[test]
fn reopening_settings_shows_an_edit_another_program_made_to_the_file() {
    let world = World::new(Ok(configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1")],
    )));
    let mut harness = settings(&world, &["ONE"]);
    let edited = configured("ONE", Some("office"), &[(usb_c(), "Ctrl+Alt+3")]);
    world.storage.borrow_mut().load = Ok(edited.clone());
    harness.click(Role::Button, "Cancel");
    harness.frame();

    assert_eq!(aliases(&harness), ["office"]);
    assert!(label(&harness, "3").is_some(), "the new shortcut shows");
    assert_eq!(
        harness.app.coordinator.settings().active_config(),
        Some(&edited)
    );
}

#[test]
fn a_save_over_a_file_changed_since_opening_is_refused_and_keeps_the_edits() {
    let original = configured("ONE", Some("desk"), &[(usb_c(), "Ctrl+Alt+1")]);
    let world = World::new(Ok(original.clone()));
    let mut harness = settings(&world, &["ONE"]);
    let external = configured("ONE", Some("lab"), &[(usb_c(), "Ctrl+Alt+1")]);
    world.storage.borrow_mut().load = Ok(external.clone());

    set_alias(&mut harness, 0, "office");
    save(&mut harness);

    assert!(label(&harness, "Settings weren't saved").is_some());
    assert!(label_containing(
        &harness,
        "changed while Settings was open"
    ));
    assert_eq!(aliases(&harness), ["office"], "the edits stay");
    assert!(world.storage.borrow().saved.is_empty(), "the file stays");
}

#[test]
fn an_unreadable_settings_file_opens_settings_with_its_error_and_saving_keeps_a_copy() {
    let world = World::new(Err("synthetic parse error at 1:5".to_owned()));
    let coordinator = world.coordinator();
    assert!(coordinator.settings().should_open_settings());
    assert!(world.hotkeys.borrow().active.is_empty());
    let mut harness = open(coordinator, look().sizes.settings_window);
    world.connect(&mut harness.app.coordinator, &["ONE"]);
    harness.frame();

    assert!(label(&harness, "The settings file couldn't be read").is_some());
    assert!(label_containing(&harness, "synthetic parse error at 1:5"));
    assert!(label_containing(&harness, BACKUP));

    set_alias(&mut harness, 0, "desk");
    save(&mut harness);

    assert_eq!(world.storage.borrow().backups, 1);
    assert_eq!(
        world.storage.borrow().saved,
        [configured("ONE", Some("desk"), &[])],
        "the edits made over the unreadable file are saved"
    );
    assert!(label(&harness, "The settings file couldn't be read").is_none());
}

#[test]
fn an_ignored_profiles_file_is_shown_in_settings_and_stays_after_a_save() {
    let world = World::new(Ok(Config::default()));
    let coordinator = world.coordinator_with(Some(ProfilesFileError {
        path: PROFILES.into(),
        error: ProfileError::Invalid {
            profile: "Synthetic panel".to_owned(),
            problem: "names input 0x1B twice".to_owned(),
        },
    }));
    assert!(!coordinator.settings().should_open_settings());
    let mut harness = open(coordinator, look().sizes.settings_window);
    world.connect(&mut harness.app.coordinator, &["ONE"]);
    harness.frame();

    assert!(label(&harness, "The monitor profiles file was ignored").is_some());
    assert!(label_containing(
        &harness,
        "profile 'Synthetic panel' names input 0x1B twice"
    ));
    assert!(label_containing(&harness, PROFILES));
    assert!(label_containing(&harness, "built-in profiles"));
    assert!(!label_containing(&harness, "couldn't be read"));

    set_alias(&mut harness, 0, "desk");
    save(&mut harness);

    assert_eq!(world.storage.borrow().saved.len(), 1);
    assert!(label(&harness, "The monitor profiles file was ignored").is_some());
}
