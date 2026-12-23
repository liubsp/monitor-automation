//! Settings in a harness window, and what the tests do in it.

use crate::support::{TestCoordinator, World, look};
use cpui::{Key, Ui, accesskit::Toggled};
use cpui_test::{Element, Harness, Role, Setup};
use monitor_automation::tray::{
    settings_model::CaptureInput,
    ui::{
        settings_window::{CaptureNative, SettingsWindow},
        theme::Look,
    },
};

pub(crate) struct SettingsApp {
    pub(crate) window: SettingsWindow,
    pub(crate) coordinator: TestCoordinator,
    pub(crate) native: FakeCapture,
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

pub(crate) fn app(coordinator: TestCoordinator) -> SettingsApp {
    SettingsApp {
        window: SettingsWindow::new(),
        coordinator,
        native: FakeCapture::default(),
        look: look(),
    }
}

/// Settings over the monitors `serials`, in a window tall enough to show
/// every row.
pub(crate) fn settings(world: &World, serials: &[&str]) -> Harness<SettingsApp> {
    let mut coordinator = world.coordinator();
    world.connect(&mut coordinator, serials);
    let width = look().sizes.settings_window.0;
    open(coordinator, (width, 1400.0))
}

pub(crate) fn open(coordinator: TestCoordinator, size: (f32, f32)) -> Harness<SettingsApp> {
    let look = look();
    let setup = Setup::new().size(size.0, size.1).theme(look.themes().0);
    let mut harness = Harness::with(setup, app(coordinator));
    harness.frame();
    harness
}

/// Delivers a key to a running capture and draws its result.
pub(crate) fn press(harness: &mut Harness<SettingsApp>, input: CaptureInput) {
    assert!(harness.app.native.running, "capturing");
    harness.app.native.keys.push(input);
    harness.frame();
    harness.frame();
}

pub(crate) fn click_nth(harness: &mut Harness<SettingsApp>, name: &str, index: usize) {
    let button = buttons(harness, name).remove(index);
    harness.click_at(button.center());
    harness.frame();
}

pub(crate) fn set_alias(harness: &mut Harness<SettingsApp>, index: usize, alias: &str) {
    let field = harness.all(Role::TextInput).remove(index);
    harness.click_at(field.center());
    harness.shortcut(cpui::Shortcut::command('a'));
    harness.key(Key::Backspace);
    harness.type_text(alias);
    harness.frame();
}

pub(crate) fn save(harness: &mut Harness<SettingsApp>) {
    harness.click(Role::Button, "Save");
    harness.frame();
}

pub(crate) fn buttons(harness: &Harness<SettingsApp>, name: &str) -> Vec<Element> {
    harness
        .all(Role::Button)
        .into_iter()
        .filter(|button| button.name() == Some(name))
        .collect()
}

pub(crate) fn aliases(harness: &Harness<SettingsApp>) -> Vec<String> {
    harness
        .all(Role::TextInput)
        .iter()
        .map(|input| input.node.value().unwrap_or_default().to_owned())
        .collect()
}

pub(crate) fn switch(harness: &Harness<SettingsApp>) -> Toggled {
    harness.all(Role::Switch)[0]
        .node
        .toggled()
        .expect("switch state")
}

pub(crate) fn label(harness: &Harness<SettingsApp>, name: &str) -> Option<Element> {
    labels_named(harness, name).pop()
}

pub(crate) fn labels_named(harness: &Harness<SettingsApp>, name: &str) -> Vec<Element> {
    harness
        .all(Role::Label)
        .into_iter()
        .filter(|label| label.name() == Some(name))
        .collect()
}

pub(crate) fn labels_ending(harness: &Harness<SettingsApp>, suffix: &str) -> Vec<String> {
    harness
        .all(Role::Label)
        .iter()
        .filter_map(|label| label.name())
        .filter(|name| name.ends_with(suffix))
        .map(str::to_owned)
        .collect()
}

/// The keyboard hook, with the keys a test presses.
#[derive(Default)]
pub(crate) struct FakeCapture {
    pub(crate) running: bool,
    pub(crate) keys: Vec<CaptureInput>,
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
