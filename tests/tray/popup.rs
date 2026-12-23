use crate::support::{
    DISPLAYPORT, Guarded, app, connected, generation, input_read, label_containing, look,
    monitor_id, not_in_use, summary, usb_c,
};
use cpui::{Key, Ui, Window, accesskit::AriaCurrent};
use cpui_test::{Harness, Role, Setup};
use monitor_automation::{
    app::{MonitorSummary, Problem},
    identity::MonitorId,
    input::{Input, InputName},
    monitor::{DdcError, NoHandle},
    protection::{Protection, policy::Holder, protector::Protector},
    tray::{
        coordinator::KeepAwake,
        popup_policy::{PopupToggleAction, Trigger},
        popup_state::PopupState,
        settings_controller::ShortcutRegistration,
        ui::{
            placement::Anchor,
            popup_window::{PopupRequest, PopupSource, PopupWindow, TrayActivation},
            theme::Look,
        },
        wording,
        worker::{WorkerCommand, WorkerEvent},
    },
};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

mod native;
mod window;
#[cfg(windows)]
mod windows;

use native::FakeNative;
use window::SCREEN;

const DOUBLE_CLICK: Duration = Duration::from_millis(500);
#[test]
fn cached_sections_show_at_once_unmarked_until_a_matching_fresh_read() {
    let mut source = FakeSource::connected(vec![summary("ONE"), summary("TWO")]);
    let generation = source.generation();
    source.apply(input_read(generation, 2, "ONE", Ok(DISPLAYPORT)));
    let mut harness = popup(source);
    show(&mut harness, false);

    assert_eq!(
        harness.all(Role::Link).len(),
        6,
        "cached inputs show at once"
    );
    assert_eq!(current_links(&harness), Vec::<String>::new());

    let fresh = harness.app.source.generation();
    receive(&mut harness, input_read(fresh, 2, "ONE", Ok(DISPLAYPORT)));
    assert_eq!(current_links(&harness), ["DisplayPort 1"]);

    receive(&mut harness, input_read(fresh - 1, 2, "TWO", Ok(usb_c())));
    assert_eq!(current_links(&harness), ["DisplayPort 1"]);
}

#[test]
fn unknown_and_failed_reads_keep_inputs_enabled_and_unusable_monitors_only_explain() {
    let mut unsupported = summary("THREE");
    unsupported.inputs.clear();
    let mut no_ddc = summary("FOUR");
    no_ddc.no_ddc = Some(NoHandle::Unavailable(DdcError::new(
        "synthetic DDC failure",
    )));
    let mut harness = popup(FakeSource::connected(vec![
        summary("ONE"),
        summary("TWO"),
        unsupported,
        no_ddc,
    ]));
    show(&mut harness, false);
    let generation = harness.app.source.generation();
    receive(
        &mut harness,
        input_read(generation, 2, "ONE", Ok(Input::standard(0x99))),
    );
    let problem = Problem {
        message: "The current input couldn't be read.".to_owned(),
        detail: Some("synthetic read failure".to_owned()),
    };
    receive(&mut harness, input_read(generation, 2, "TWO", Err(problem)));

    let links = harness.all(Role::Link);
    assert_eq!(links.len(), 6, "only the two usable monitors offer inputs");
    assert!(links.iter().all(|link| !link.node.is_disabled()));
    assert!(
        harness
            .find(Role::Label, "The current input couldn't be read.")
            .is_some(),
        "the plain sentence leads"
    );
    assert!(
        harness
            .find(Role::Label, "synthetic read failure")
            .is_some(),
        "the error follows as its own detail"
    );
    assert!(label_containing(&harness, "input switching"));
    assert!(label_containing(&harness, "DDC/CI"));
}

#[test]
fn a_display_windows_isnt_using_shows_last_with_why_and_a_link_to_display_settings() {
    let mut harness = popup(FakeSource::connected(vec![
        not_in_use("TV"),
        summary("ONE"),
    ]));
    show(&mut harness, false);

    let labels = harness
        .all(Role::Label)
        .iter()
        .filter_map(|label| label.name().map(|name| name.to_string()))
        .collect::<Vec<_>>();
    let position = |text: &str| labels.iter().position(|label| label == text);
    assert!(
        position("Panel ONE") < position("Panel TV") && position("Panel ONE").is_some(),
        "{labels:?}"
    );
    assert!(label_containing(
        &harness,
        "Windows isn't using this display."
    ));
    let links = harness
        .all(Role::Link)
        .iter()
        .filter_map(|link| link.name().map(|name| name.to_string()))
        .collect::<Vec<_>>();
    assert_eq!(
        links,
        ["USB-C", "DisplayPort 1", "HDMI 1", "Display settings"],
        "no inputs for the display Windows isn't using"
    );

    harness.click(Role::Link, "Display settings");
    assert_eq!(harness.app.requests, [PopupRequest::OpenDisplaySettings]);
}

#[test]
fn an_input_click_keeps_the_popup_open_clears_the_marker_and_sets_by_stable_id() {
    let mut harness = popup_of(&["ONE"]);
    show(&mut harness, false);
    let generation = harness.app.source.generation();
    receive(
        &mut harness,
        input_read(generation, 2, "ONE", Ok(DISPLAYPORT)),
    );

    let output = harness.click(Role::Link, "USB-C");

    assert!(!output.hide_window);
    assert_eq!(current_links(&harness), Vec::<String>::new());
    assert_eq!(
        harness.app.source.sets(),
        [(monitor_id("ONE"), usb_c().name())]
    );
}

#[test]
fn settings_opens_the_settings_window_and_exit_asks_to_shut_down() {
    let mut harness = popup_of(&["ONE"]);
    show(&mut harness, false);

    let output = harness.click(Role::Button, wording::SETTINGS);
    assert!(
        output
            .open_windows
            .iter()
            .any(|(window, _)| *window == Window::named("settings")),
        "{:?}",
        output.open_windows
    );
    assert_eq!(
        harness.app.requests,
        [PopupRequest::SettingsOpened(Some(
            opening(Trigger::Click).anchor
        ))],
        "Settings opens on the icon's monitor"
    );

    harness.app.requests.clear();
    show(&mut harness, false);
    harness.click(Role::Button, wording::EXIT);
    assert_eq!(harness.app.requests, [PopupRequest::Exit]);
}

#[test]
fn settings_and_exit_answer_the_keyboard() {
    for (name, key, request) in [
        (
            wording::SETTINGS,
            Key::Enter,
            PopupRequest::SettingsOpened(Some(Anchor::default())),
        ),
        (wording::EXIT, Key::Space, PopupRequest::Exit),
    ] {
        let mut harness = popup_of(&["ONE"]);
        show(&mut harness, true);
        for _ in 0..20 {
            if harness.focused().is_some_and(|at| at.name() == Some(name)) {
                break;
            }
            harness.key(Key::Tab);
        }
        harness.key(key);
        assert_eq!(harness.app.requests, [request], "{name}");
    }
}

#[test]
fn escape_and_losing_focus_hide_but_a_popup_never_focused_stays_open() {
    let mut harness = popup_of(&["ONE"]);
    harness.ctx.set_window_focused(false);
    show(&mut harness, false);
    assert!(!harness.frame().hide_window, "not focused yet, so it stays");

    harness.ctx.set_window_focused(true);
    assert!(!harness.frame().hide_window);
    harness.ctx.set_window_focused(false);
    assert!(harness.frame().hide_window, "focus moved away");

    harness.app.now += Duration::from_secs(5);
    show(&mut harness, false);
    harness.ctx.set_window_focused(true);
    harness.frame();
    assert!(harness.key(Key::Escape).hide_window);
}

#[test]
fn a_tray_click_that_took_the_focus_away_does_not_reopen_the_popup() {
    let mut harness = popup_of(&["ONE"]);
    show(&mut harness, false);
    harness.ctx.set_window_focused(true);
    harness.frame();
    harness.ctx.set_window_focused(false);
    assert!(harness.frame().hide_window);
    let refreshes = harness.app.source.refreshes().len();

    let now = harness.app.now + DOUBLE_CLICK / 2;
    let action = activate(&mut harness, opening(Trigger::Click), now);

    assert_eq!(action, PopupToggleAction::RemainHidden);
    assert_eq!(harness.app.source.refreshes().len(), refreshes);

    let action = activate(&mut harness, opening(Trigger::Click), now);
    assert_eq!(
        action,
        PopupToggleAction::Show,
        "only one click is held back"
    );

    harness.frame();
    harness.ctx.set_window_focused(true);
    harness.frame();
    harness.ctx.set_window_focused(false);
    assert!(harness.frame().hide_window);
    let later = harness.app.now + 2 * DOUBLE_CLICK;
    let action = activate(&mut harness, opening(Trigger::Click), later);
    assert_eq!(
        action,
        PopupToggleAction::Show,
        "a click after the double-click time opens the popup again"
    );
}

#[test]
fn keyboard_activation_focuses_the_first_input_row() {
    let mut harness = popup_of(&["ONE", "TWO"]);
    show(&mut harness, false);
    let focused = harness.focused();
    assert!(
        focused.is_none_or(|element| element.node.role() != Role::Link),
        "a click opens without moving the focus"
    );

    harness.app.now += Duration::from_secs(5);
    show(&mut harness, true);
    let focused = harness.focused().expect("a focused row");
    let first = harness.all(Role::Link).remove(0);
    assert_eq!(focused.id, first.id);
}

#[test]
fn the_popup_shows_what_keeps_the_screen_on_and_can_darken_it_at_once() {
    let guarded = Guarded::default();
    let mut source = FakeSource::connected(vec![summary("ONE")]);
    source.protector = guarded.protector();
    let mut harness = popup(source);
    show(&mut harness, false);
    let button = |harness: &Harness<PopupApp>, name| harness.find(Role::Button, name).is_some();
    assert!(!button(&harness, "Black screen now"), "protection is off");

    harness.app.source.protector.configure(Protection {
        enabled: true,
        ..Protection::default()
    });
    *guarded.holders.borrow_mut() = vec![Holder {
        asks: true,
        playing: true,
        ..Holder::of(app("Player"))
    }];
    harness.app.source.protector.look();
    harness.frame();
    harness.get(Role::Label, "Kept on by Player");

    harness.click(Role::Button, "Pause for an hour");
    harness.frame();
    harness.click(Role::Button, "Resume protection");
    harness.frame();
    assert!(button(&harness, "Pause for an hour"));

    harness.click(Role::Button, "Black screen now");
    harness.frame();
    guarded.tick();
    assert!(guarded.cover.get().is_some());
}

#[test]
fn the_popup_switches_whether_the_computer_stays_awake_and_says_why_it_could_not() {
    let mut harness = popup_of(&["ONE"]);
    show(&mut harness, false);
    let on = |harness: &Harness<PopupApp>| harness.app.source.keep_awake.on;

    harness.click(Role::Switch, "Keep the computer awake");
    harness.frame();
    assert!(on(&harness));
    harness.click(Role::Switch, "Keep the computer awake");
    harness.frame();
    assert!(!on(&harness));

    harness.app.source.keep_awake.error = Some("the disk is full".to_owned());
    harness.frame();
    label_containing(&harness, "the disk is full");
}

struct PopupApp {
    window: PopupWindow,
    source: FakeSource,
    look: Look,
    now: Instant,
    requests: Vec<PopupRequest>,
    native: FakeNative,
}

impl cpui::App for PopupApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let handle = self.native.0.borrow().handle;
        if let Some(request) = self.window.ui(
            ui,
            handle,
            &self.look,
            self.now,
            &mut self.source,
            &mut self.native,
        ) {
            self.requests.push(request);
        }
    }
}

fn popup_of(serials: &[&str]) -> Harness<PopupApp> {
    popup(FakeSource::connected(
        serials.iter().map(|serial| summary(serial)).collect(),
    ))
}

fn popup(source: FakeSource) -> Harness<PopupApp> {
    let look = look();
    let setup = Setup::new()
        .size(look.sizes.popup_width, 640)
        .theme(look.themes().0);
    Harness::with(
        setup,
        PopupApp {
            window: PopupWindow::new(DOUBLE_CLICK),
            source,
            look,
            now: Instant::now(),
            requests: Vec::new(),
            native: FakeNative::default(),
        },
    )
}

/// Delivers a worker event and draws what it changes.
fn receive(harness: &mut Harness<PopupApp>, event: WorkerEvent) {
    harness.app.source.apply(event);
    harness.frame();
}

/// Activates the popup as a tray click or Enter does, and draws it.
fn show(harness: &mut Harness<PopupApp>, keyboard: bool) {
    let trigger = if keyboard {
        Trigger::Keyboard
    } else {
        Trigger::Click
    };
    show_for(harness, opening(trigger));
}

fn show_for(harness: &mut Harness<PopupApp>, activation: TrayActivation) {
    let now = harness.app.now;
    assert_eq!(activate(harness, activation, now), PopupToggleAction::Show);
    harness.frame();
}

/// Activates the hidden popup at `now`.
fn activate(
    harness: &mut Harness<PopupApp>,
    activation: TrayActivation,
    now: Instant,
) -> PopupToggleAction {
    let app = &mut harness.app;
    app.window
        .activate(false, activation, now, &mut app.source)
        .expect("activation")
}

fn current_links(harness: &Harness<PopupApp>) -> Vec<String> {
    harness
        .all(Role::Link)
        .into_iter()
        .filter(|link| link.node.aria_current() == Some(AriaCurrent::Page))
        .filter_map(|link| link.name().map(str::to_owned))
        .collect()
}

fn opening(trigger: Trigger) -> TrayActivation {
    TrayActivation {
        anchor: Anchor::default(),
        trigger,
    }
}

/// The popup state with the coordinator's commands recorded.
struct FakeSource {
    state: PopupState,
    commands: Vec<WorkerCommand>,
    generation: u64,
    protector: Rc<Protector>,
    keep_awake: KeepAwake,
}

impl FakeSource {
    fn connected(monitors: Vec<MonitorSummary>) -> Self {
        Self {
            state: connected(monitors),
            commands: Vec::new(),
            generation: 1,
            protector: Guarded::default().protector(),
            keep_awake: KeepAwake::default(),
        }
    }

    /// The generation of the latest opening.
    fn generation(&self) -> u64 {
        self.generation
    }

    fn apply(&mut self, event: WorkerEvent) {
        self.state.apply(event);
    }

    fn refreshes(&self) -> Vec<u64> {
        self.commands
            .iter()
            .filter_map(|command| match command {
                WorkerCommand::Refresh { generation, .. } => Some(*generation),
                _ => None,
            })
            .collect()
    }

    fn sets(&self) -> Vec<(MonitorId, InputName)> {
        self.commands
            .iter()
            .filter_map(|command| match command {
                WorkerCommand::SetInput {
                    monitor_id, input, ..
                } => Some((monitor_id.clone(), input.clone())),
                _ => None,
            })
            .collect()
    }
}

impl PopupSource for FakeSource {
    fn popup(&self) -> &PopupState {
        &self.state
    }

    fn protector(&self) -> &Protector {
        &self.protector
    }

    fn keep_awake(&self) -> KeepAwake {
        self.keep_awake.clone()
    }

    fn set_keep_awake(&mut self, on: bool) {
        self.keep_awake.on = on;
    }

    fn shortcuts(&self) -> &[ShortcutRegistration] {
        &[]
    }

    fn open_popup(&mut self) -> Result<(), String> {
        let command = self.state.open();
        self.generation = generation(&command);
        self.commands.push(command);
        Ok(())
    }

    fn set_input(&mut self, monitor_id: MonitorId, input: InputName) -> Result<(), String> {
        let command = self.state.request_set(monitor_id, input);
        self.commands.push(command);
        Ok(())
    }
}
