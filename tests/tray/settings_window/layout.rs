//! That everything in Settings fits, and that the keyboard reaches it.

use super::app::{SettingsApp, app, label, save, set_alias, settings};
use crate::support::{World, configured, look, shortcut, usb_c};
use cpui::Key;
use cpui_test::{Element, Harness, Role, Setup};
use monitor_automation::tray::wording;

#[test]
fn settings_fits_its_default_and_minimum_sizes_in_both_themes_and_at_high_scale() {
    let look = look();
    let (light, dark) = look.themes();
    for size in [look.sizes.settings_window, look.sizes.settings_min] {
        for theme in [light, dark] {
            for scale in [1.0, 1.5] {
                let world = World::new(Err(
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
                save(&mut harness);
                let case = format!("{case} saved");
                fits(&harness, size, &case);
                within(&find_label(&harness, "Settings saved", &case), size, &case);
            }
        }
    }
}

#[test]
fn tab_reaches_every_control() {
    let world = World::new(Ok(configured(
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

    assert_eq!(count(Role::Switch, None), 2, "{reached:?}");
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
    let world = World::new(Ok(configured(
        "ONE",
        Some("desk"),
        &[(usb_c(), "Ctrl+Alt+1")],
    )));
    let mut harness = settings(&world, &["ONE"]);
    for scale in [1.0, 1.5, 2.0, 3.0] {
        harness.ctx.set_system_text_scale(scale);
        harness.frame();
        let text = label(&harness, &wording::shortcut_keys(shortcut("Ctrl+Alt+1"))[0])
            .expect("key cap")
            .rect();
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
