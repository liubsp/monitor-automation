use crate::support::{
    HDMI_1, HDMI_2, TestCoordinator, World, configured, monitor_config, monitor_id, not_in_use,
    shortcut, summary, usb_c,
};
use cpui::{Key, Ui, accesskit::Toggled};
use cpui_test::{Element, Harness, Role, Setup};
use monitor_automation::{
    config::Config,
    profile::{ProfileError, ProfilesFileError},
    tray::{
        settings_model::CaptureInput,
        startup::StartupState,
        ui::{
            settings_window::{CaptureNative, SettingsWindow},
            theme::{Accent, Look},
        },
        worker::WorkerEvent,
    },
};
use std::collections::BTreeMap;
const KEY_CONTROL: u32 = 0x11;
const KEY_ESCAPE: u32 = 0x1b;
const KEY_F13: u32 = 0x7c;
/// A backup path as long as a real one, with nowhere to break a line.
const BACKUP: &str = r"C:\Users\someone\AppData\Roaming\monitor-automation\config\config.ron.bak";
const PROFILES: &str = r"C:\Users\someone\AppData\Roaming\monitor-automation\config\profiles.ron";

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
    let world = new_world(Ok(config));
    let mut harness = settings(&world, &["ONE", "TWO"]);

    assert!(label(&harness, "Start with Windows").is_some());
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
    for key in ["Ctrl", "Alt", "1", "9"] {
        assert!(!labels_named(&harness, key).is_empty(), "{key}");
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
    harness.click(Role::Button, "Save");

    assert_eq!(
        world.storage.borrow().saved.last().unwrap().monitors[&monitor_id("ONE")].shortcuts,
        BTreeMap::from([(usb_c().name(), shortcut("Ctrl+Alt+1"))])
    );
    harness.frame();
    assert!(
        label(&harness, "hdmi-2 shortcut").is_none(),
        "a cleared and saved withdrawn row goes"
    );
}

#[test]
fn a_display_windows_isnt_using_keeps_an_editable_alias_and_its_saved_shortcuts() {
    let world = new_world(Ok(configured(
        "TV",
        Some("Living room"),
        &[(HDMI_1, "Ctrl+Alt+5")],
    )));
    let mut coordinator = world.coordinator();
    world.connect_monitors(&mut coordinator, vec![summary("ONE"), not_in_use("TV")]);
    let mut harness = open(
        &world,
        coordinator,
        (look().sizes.settings_window.0, 1400.0),
    );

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
    harness.click(Role::Button, "Save");

    let saved = world.storage.borrow().saved.last().unwrap().monitors[&monitor_id("TV")].clone();
    assert_eq!(saved.alias.as_deref(), Some("TV"));
    assert_eq!(
        saved.shortcuts,
        BTreeMap::from([(HDMI_1.name(), shortcut("Ctrl+Alt+5"))]),
        "its shortcuts are kept as they were"
    );
}

#[test]
fn settings_opened_before_the_first_structure_offers_no_alias_field_until_it_arrives() {
    let world = new_world(Ok(configured("ONE", Some("desk"), &[])));
    let coordinator = world.coordinator();
    let mut harness = open(&world, coordinator, look().sizes.settings_window);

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
    let world = new_world(Ok(configured("ONE", None, &[(usb_c(), "Ctrl+Alt+1")])));
    let mut harness = settings(&world, &["ONE"]);
    let active = world.hotkeys.borrow().active.clone();
    assert_eq!(active.len(), 1);

    click_nth(&mut harness, "Change shortcut", 2);
    assert!(harness.app.native.running);
    assert!(world.hotkeys.borrow().active.is_empty(), "suspended");
    assert!(label(&harness, "Press a shortcut").is_some());

    press(&mut harness, CaptureInput::key(u32::from(b'A')));
    assert!(harness.app.native.running, "a rejected key keeps capturing");
    assert!(
        label(
            &harness,
            "A shortcut must include Ctrl, Alt, Shift, or Win."
        )
        .is_some()
    );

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
    assert!(!labels_named(&harness, "Win").is_empty());
    assert!(!labels_named(&harness, "F13").is_empty());

    click_nth(&mut harness, "Change shortcut", 0);
    press(&mut harness, CaptureInput::key(KEY_ESCAPE));
    assert!(!harness.app.native.running);
    assert_eq!(world.hotkeys.borrow().active, active);

    harness.click(Role::Button, "Save");
    let saved = world.storage.borrow().saved.last().unwrap().clone();
    assert_eq!(
        saved.monitors[&monitor_id("ONE")].shortcuts,
        BTreeMap::from([
            (usb_c().name(), shortcut("Ctrl+Alt+1")),
            (HDMI_1.name(), shortcut("Win+F13")),
        ])
    );
    assert_eq!(world.hotkeys.borrow().active.len(), 2);
}

#[test]
fn a_failed_save_keeps_the_edits_and_the_active_hotkeys() {
    let original = configured("ONE", Some("desk"), &[(usb_c(), "Ctrl+Alt+1")]);
    let world = new_world(Ok(original.clone()));
    let mut harness = settings(&world, &["ONE", "TWO"]);
    let active = world.hotkeys.borrow().active.clone();

    world.storage.borrow_mut().save_error = Some("synthetic disk full".to_owned());
    set_alias(&mut harness, 0, "office");
    click_nth(&mut harness, "Change shortcut", 2);
    harness.click(Role::Button, "Save");
    harness.frame();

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
    harness.click(Role::Button, "Save");
    harness.frame();

    assert!(label(&harness, "A monitor ID can't be used as a name.").is_some());
    assert_eq!(aliases(&harness), [other.as_str(), ""]);
    assert_eq!(world.hotkeys.borrow().active, active);
    assert!(world.storage.borrow().saved.is_empty());
}

#[test]
fn ordinary_names_save_and_a_name_already_in_use_is_refused_on_its_own_row() {
    let world = new_world(Ok(Config::default()));
    let mut harness = settings(&world, &["ONE", "TWO"]);

    set_alias(&mut harness, 0, "Asus");
    set_alias(&mut harness, 1, " Living room ");
    harness.click(Role::Button, "Save");
    harness.frame();

    assert!(label(&harness, "Settings saved.").is_some());
    let saved = world.storage.borrow().saved.last().unwrap().clone();
    assert_eq!(saved.alias_for(&monitor_id("ONE")), Some("Asus"));
    assert_eq!(saved.alias_for(&monitor_id("TWO")), Some("Living room"));

    set_alias(&mut harness, 1, "ASUS");
    harness.click(Role::Button, "Save");
    harness.frame();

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
    harness.click(Role::Button, "Save");
    harness.frame();

    assert!(label(&harness, "A monitor ID can't be used as a name.").is_some());
    assert_eq!(world.storage.borrow().saved.len(), 1);
}

#[test]
fn a_registration_conflict_shows_only_on_its_own_row() {
    let world = new_world(Ok(configured("ONE", None, &[(usb_c(), "Ctrl+Alt+1")])));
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
    harness.click(Role::Button, "Save");
    harness.frame();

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
    let world = new_world(Ok(Config::default()));
    let mut harness = settings(&world, &["ONE"]);
    assert_eq!(switch(&harness), Toggled::False);

    harness.click_at(harness.only(Role::Switch).center());
    harness.frame();
    assert_eq!(switch(&harness), Toggled::True);
    assert_eq!(world.startup.borrow().state, StartupState::Enabled);

    world.startup.borrow_mut().fail = Some("synthetic registry failure".to_owned());
    harness.click_at(harness.only(Role::Switch).center());
    harness.frame();
    assert_eq!(
        switch(&harness),
        Toggled::True,
        "a failed change keeps the state"
    );
    assert!(
        label(
            &harness,
            "The app couldn't be removed from the apps that start with Windows."
        )
        .is_some()
    );
    assert!(!label_containing(&harness, "synthetic registry failure"));

    let stale = new_world(Ok(Config::default()));
    stale.startup.borrow_mut().state = StartupState::StaleApplicationPath;
    let harness = settings(&stale, &["ONE"]);
    assert_eq!(switch(&harness), Toggled::False);
    assert!(label_containing(
        &harness,
        "Windows starts a copy of the app from another folder."
    ));
}

#[test]
fn closing_discards_the_edits_and_ends_a_capture_and_reopening_shows_the_active_settings() {
    let world = new_world(Ok(configured(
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
    let world = new_world(Ok(configured(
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
    let world = new_world(Ok(original.clone()));
    let mut harness = settings(&world, &["ONE"]);
    let external = configured("ONE", Some("lab"), &[(usb_c(), "Ctrl+Alt+1")]);
    world.storage.borrow_mut().load = Ok(external.clone());

    set_alias(&mut harness, 0, "office");
    harness.click(Role::Button, "Save");
    harness.frame();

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
    let world = new_world(Err("synthetic parse error at 1:5".to_owned()));
    let coordinator = world.coordinator();
    assert!(coordinator.settings().should_open_settings());
    assert!(world.hotkeys.borrow().active.is_empty());
    let mut harness = open(&world, coordinator, look().sizes.settings_window);
    world.connect(&mut harness.app.coordinator, &["ONE"]);
    harness.frame();

    assert!(label(&harness, "The settings file couldn't be read").is_some());
    assert!(label_containing(&harness, "synthetic parse error at 1:5"));
    assert!(label_containing(&harness, BACKUP));

    set_alias(&mut harness, 0, "desk");
    harness.click(Role::Button, "Save");
    harness.frame();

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
    let world = new_world(Ok(Config::default()));
    let coordinator = world.coordinator_with(Some(ProfilesFileError {
        path: PROFILES.into(),
        error: ProfileError::Invalid {
            profile: "Synthetic panel".to_owned(),
            problem: "names input 0x1B twice".to_owned(),
        },
    }));
    assert!(!coordinator.settings().should_open_settings());
    let mut harness = open(&world, coordinator, look().sizes.settings_window);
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
    harness.click(Role::Button, "Save");
    harness.frame();

    assert_eq!(world.storage.borrow().saved.len(), 1);
    assert!(label(&harness, "The monitor profiles file was ignored").is_some());
}

#[test]
fn settings_fits_its_default_and_minimum_sizes_in_both_themes_and_at_high_scale() {
    let look = look();
    let (light, dark) = look.themes();
    for size in [look.sizes.settings_window, look.sizes.settings_min] {
        for theme in [light, dark] {
            for scale in [1.0, 1.5] {
                let world = new_world(Err(
                    "synthetic parse error with a long explanation of where the file went wrong"
                        .to_owned(),
                ));
                let coordinator = world.coordinator();
                let setup = Setup::new()
                    .size(size.0, size.1)
                    .scale(scale)
                    .theme(theme)
                    .fonts(look.font_set());
                let mut harness = Harness::with(setup, app(coordinator));
                world.connect(&mut harness.app.coordinator, &["ONE"]);
                harness.frame();
                let case = format!("{size:?} {scale} dark={}", theme == dark);

                fits(&harness, size, &case);
                within(
                    &find_label(&harness, "long explanation", &case),
                    size,
                    &case,
                );

                set_alias(&mut harness, 0, "desk");
                harness.click(Role::Button, "Save");
                harness.frame();
                let case = format!("{case} saved");
                fits(&harness, size, &case);
                within(&find_label(&harness, "Settings saved", &case), size, &case);
            }
        }
    }
}

#[test]
fn tab_reaches_every_control() {
    let world = new_world(Ok(configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1")],
    )));
    let mut harness = settings(&world, &["ONE"]);
    let mut reached = Vec::new();
    for _ in 0..40 {
        harness.key(Key::Tab);
        if let Some(focused) = harness.focused() {
            if reached.iter().any(|(id, _)| *id == focused.id) {
                continue;
            }
            reached.push((
                focused.id,
                (focused.node.role(), focused.name().map(str::to_owned)),
            ));
        }
    }
    let reached = reached
        .into_iter()
        .map(|(_, control)| control)
        .collect::<Vec<_>>();
    let count = |role: Role, name: Option<&str>| {
        reached
            .iter()
            .filter(|(r, n)| *r == role && (name.is_none() || n.as_deref() == name))
            .count()
    };

    assert_eq!(count(Role::Switch, None), 1, "{reached:?}");
    assert_eq!(count(Role::TextInput, None), 1, "{reached:?}");
    assert_eq!(
        count(Role::Button, Some("Change shortcut")),
        3,
        "{reached:?}"
    );
    assert_eq!(
        count(Role::Button, Some("Clear shortcut")),
        1,
        "{reached:?}"
    );
    assert_eq!(count(Role::Button, Some("Save")), 1, "{reached:?}");
    assert_eq!(count(Role::Button, Some("Cancel")), 1, "{reached:?}");
}

#[test]
fn key_caps_hold_their_text_at_any_windows_text_size() {
    let world = new_world(Ok(configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1")],
    )));
    let mut harness = settings(&world, &["ONE"]);
    for scale in [1.0, 1.5, 2.0, 3.0] {
        harness.ctx.set_system_text_scale(scale);
        harness.frame();
        let text = label(&harness, "Ctrl").expect("key cap").rect();
        let snapshot = harness.snapshot();
        let pixel =
            |x: f32, y: f32| snapshot.pixels[y as usize * snapshot.width as usize + x as usize];
        // Beside the text, inside the cap's padding.
        let x = text.x - 2.0;
        let cap = pixel(x, text.y + text.h / 2.0);
        assert_eq!(
            [pixel(x, text.y + 1.0), pixel(x, text.y + text.h - 2.0)],
            [cap, cap],
            "text scale {scale}: the key cap is as tall as its text at {text:?}"
        );
    }
}

/// Save and Cancel show in full, and no label on screen runs past the right
/// edge.
fn fits(harness: &Harness<SettingsApp>, size: (f32, f32), case: &str) {
    for name in ["Save", "Cancel"] {
        within(&harness.get(Role::Button, name), size, case);
    }
    for element in harness.all(Role::Label) {
        let rect = element.rect();
        if rect.y + rect.h <= size.1 {
            assert!(rect.x + rect.w <= size.0 + 0.5, "{case}: {element:?}");
        }
    }
}

fn find_label(harness: &Harness<SettingsApp>, part: &str, case: &str) -> Element {
    harness
        .all(Role::Label)
        .into_iter()
        .find(|label| label.name().is_some_and(|name| name.contains(part)))
        .unwrap_or_else(|| panic!("{case}: {part:?} shows"))
}

fn within(element: &Element, size: (f32, f32), case: &str) {
    let rect = element.rect();
    assert!(
        rect.w > 0.0
            && rect.h > 0.0
            && rect.x >= 0.0
            && rect.y >= 0.0
            && rect.x + rect.w <= size.0 + 0.5
            && rect.y + rect.h <= size.1 + 0.5,
        "{case}: {:?} at {rect:?}",
        element.name()
    );
}

struct SettingsApp {
    window: SettingsWindow,
    coordinator: TestCoordinator,
    native: FakeCapture,
    look: Look,
}

impl cpui::App for SettingsApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let fatal = self
            .window
            .ui(ui, &self.look, &mut self.coordinator, &mut self.native);
        assert_eq!(fatal, None);
    }
}

fn app(coordinator: TestCoordinator) -> SettingsApp {
    SettingsApp {
        window: SettingsWindow::new(),
        coordinator,
        native: FakeCapture::default(),
        look: look(),
    }
}

/// Settings over the monitors `serials`, in a window tall enough to show
/// every row.
fn settings(world: &World, serials: &[&str]) -> Harness<SettingsApp> {
    let mut coordinator = world.coordinator();
    world.connect(&mut coordinator, serials);
    let width = look().sizes.settings_window.0;
    open(world, coordinator, (width, 1400.0))
}

fn open(_world: &World, coordinator: TestCoordinator, size: (f32, f32)) -> Harness<SettingsApp> {
    let look = look();
    let setup = Setup::new().size(size.0, size.1).theme(look.themes().0);
    let mut harness = Harness::with(setup, app(coordinator));
    harness.frame();
    harness
}

fn look() -> Look {
    Look::windows_11(Accent::WINDOWS_DEFAULT)
}

/// Delivers a key to a running capture and draws its result.
fn press(harness: &mut Harness<SettingsApp>, input: CaptureInput) {
    assert!(harness.app.native.running, "capturing");
    harness.app.native.keys.push(input);
    harness.frame();
    harness.frame();
}

fn click_nth(harness: &mut Harness<SettingsApp>, name: &str, index: usize) {
    let button = buttons(harness, name).remove(index);
    harness.click_at(button.center());
    harness.frame();
}

fn set_alias(harness: &mut Harness<SettingsApp>, index: usize, alias: &str) {
    let field = harness.all(Role::TextInput).remove(index);
    harness.click_at(field.center());
    harness.shortcut(cpui::Shortcut::command('a'));
    harness.key(Key::Backspace);
    harness.type_text(alias);
    harness.frame();
}

fn buttons(harness: &Harness<SettingsApp>, name: &str) -> Vec<Element> {
    harness
        .all(Role::Button)
        .into_iter()
        .filter(|button| button.name() == Some(name))
        .collect()
}

fn aliases(harness: &Harness<SettingsApp>) -> Vec<String> {
    harness
        .all(Role::TextInput)
        .iter()
        .map(|input| input.node.value().unwrap_or_default().to_owned())
        .collect()
}

fn switch(harness: &Harness<SettingsApp>) -> Toggled {
    harness
        .only(Role::Switch)
        .node
        .toggled()
        .expect("switch state")
}

fn label(harness: &Harness<SettingsApp>, name: &str) -> Option<Element> {
    labels_named(harness, name).pop()
}

fn labels_named(harness: &Harness<SettingsApp>, name: &str) -> Vec<Element> {
    harness
        .all(Role::Label)
        .into_iter()
        .filter(|label| label.name() == Some(name))
        .collect()
}

fn labels_ending(harness: &Harness<SettingsApp>, suffix: &str) -> Vec<String> {
    harness
        .all(Role::Label)
        .iter()
        .filter_map(|label| label.name())
        .filter(|name| name.ends_with(suffix))
        .map(str::to_owned)
        .collect()
}

fn label_containing(harness: &Harness<SettingsApp>, text: &str) -> bool {
    harness
        .all(Role::Label)
        .iter()
        .any(|label| label.name().is_some_and(|name| name.contains(text)))
}

/// The keyboard hook, with the keys a test presses.
#[derive(Default)]
struct FakeCapture {
    running: bool,
    keys: Vec<CaptureInput>,
}

impl CaptureNative for FakeCapture {
    fn start(&mut self) -> Result<(), String> {
        self.running = true;
        Ok(())
    }

    fn stop(&mut self) {
        self.running = false;
    }

    fn take(&mut self) -> Vec<CaptureInput> {
        if self.running {
            std::mem::take(&mut self.keys)
        } else {
            Vec::new()
        }
    }
}

/// A world whose backup path is as long as a real one.
fn new_world(load: Result<Config, String>) -> World {
    let world = World::new(load);
    world.storage.borrow_mut().backup_path = BACKUP.into();
    world
}
