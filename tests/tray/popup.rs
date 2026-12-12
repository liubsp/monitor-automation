use crate::support::{DISPLAYPORT, connected, generation, monitor_id, not_in_use, summary, usb_c};
use cpui::{Key, Ui, Window, accesskit::AriaCurrent};
use cpui_test::{Harness, Role, Setup};
use monitor_automation::{
    app::{MonitorSummary, Problem},
    identity::MonitorId,
    input::{Input, InputName},
    monitor::{DdcError, NoHandle},
    tray::{
        geometry::{Point, Rect, Screen, WindowFrame},
        popup_policy::{PopupToggleAction, Trigger},
        popup_state::PopupState,
        settings_controller::ShortcutRegistration,
        ui::{
            placement::Anchor,
            popup_window::{PopupNative, PopupRequest, PopupSource, PopupWindow, TrayActivation},
            theme::{Accent, Look},
        },
        windows::{
            icon::NIN_KEYSELECT,
            runtime::{EventQueue, ICON_CALLBACK, ICON_ID, NativeEvent, WindowState},
        },
        worker::{WorkerCommand, WorkerEvent},
    },
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::{
        Shell::NIN_SELECT,
        WindowsAndMessaging::{
            WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN,
            WM_RBUTTONUP,
        },
    },
};

const DOUBLE_CLICK: Duration = Duration::from_millis(500);
const SCREEN: Screen = Screen {
    bounds: Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    },
    work_area: Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    },
    scale: 1.0,
};

#[test]
fn each_tray_activation_opens_the_popup_and_starts_exactly_one_fresh_generation() {
    let left = [WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT];
    let right = [WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU];
    let double = [
        WM_LBUTTONDOWN,
        WM_LBUTTONUP,
        NIN_SELECT,
        WM_LBUTTONDBLCLK,
        WM_LBUTTONUP,
        NIN_SELECT,
    ];
    let enter = [NIN_KEYSELECT, NIN_KEYSELECT];

    for sequence in [&left[..], &right[..], &double[..], &enter[..]] {
        let mut source = FakeSource::connected(vec![summary("ONE")]);
        let before = source.generation();
        let mut window = PopupWindow::new(DOUBLE_CLICK);
        let start = Instant::now();

        let mut visible = false;
        let actions = activations(sequence, start)
            .into_iter()
            .map(|trigger| {
                let action = window
                    .activate(visible, opening(trigger), start, &mut source)
                    .expect("activation");
                visible |= action == PopupToggleAction::Show;
                action
            })
            .collect::<Vec<_>>();

        let shows = actions
            .iter()
            .filter(|&&action| action == PopupToggleAction::Show)
            .count();
        assert_eq!(shows, 1, "{sequence:x?}: {actions:?}");
        assert!(
            !actions.contains(&PopupToggleAction::Hide),
            "{sequence:x?}: {actions:?}"
        );
        assert_eq!(source.refreshes(), [before + 1], "{sequence:x?}");
    }
}

#[test]
fn cached_sections_show_at_once_unmarked_until_a_matching_fresh_read() {
    let mut source = FakeSource::connected(vec![summary("ONE"), summary("TWO")]);
    let generation = source.generation();
    source.apply(read("ONE", generation, DISPLAYPORT));
    let mut harness = popup(source);
    show(&mut harness, false);

    assert_eq!(
        harness.all(Role::Link).len(),
        6,
        "cached inputs show at once"
    );
    assert_eq!(current_links(&harness), Vec::<String>::new());

    let fresh = harness.app.source.generation();
    harness.app.source.apply(read("ONE", fresh, DISPLAYPORT));
    harness.frame();
    assert_eq!(current_links(&harness), ["DisplayPort 1"]);

    harness.app.source.apply(read("TWO", fresh - 1, usb_c()));
    harness.frame();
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
    harness.app.source.apply(WorkerEvent::InputRead {
        generation,
        operation: 2,
        monitor_id: monitor_id("ONE"),
        result: Ok(Input::standard(0x99)),
    });
    harness.app.source.apply(WorkerEvent::InputRead {
        generation,
        operation: 2,
        monitor_id: monitor_id("TWO"),
        result: Err(Problem {
            message: "The current input couldn't be read.".to_owned(),
            detail: Some("synthetic read failure".to_owned()),
        }),
    });
    harness.frame();

    let links = harness.all(Role::Link);
    assert_eq!(links.len(), 6, "only the two usable monitors offer inputs");
    assert!(links.iter().all(|link| !link.node.is_disabled()));
    assert!(
        label_is(&harness, "The current input couldn't be read."),
        "the plain sentence leads"
    );
    assert!(
        label_is(&harness, "synthetic read failure"),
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
    let mut harness = popup(FakeSource::connected(vec![summary("ONE")]));
    show(&mut harness, false);
    let generation = harness.app.source.generation();
    harness
        .app
        .source
        .apply(read("ONE", generation, DISPLAYPORT));
    harness.frame();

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
    let mut harness = popup(FakeSource::connected(vec![summary("ONE")]));
    show(&mut harness, false);

    let output = harness.click(Role::Button, "Settings");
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
    harness.click(Role::Button, "Exit");
    assert_eq!(harness.app.requests, [PopupRequest::Exit]);
}

#[test]
fn escape_and_losing_focus_hide_but_a_popup_never_focused_stays_open() {
    let mut harness = popup(FakeSource::connected(vec![summary("ONE")]));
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
    let mut harness = popup(FakeSource::connected(vec![summary("ONE")]));
    show(&mut harness, false);
    harness.ctx.set_window_focused(true);
    harness.frame();
    harness.ctx.set_window_focused(false);
    assert!(harness.frame().hide_window);
    let refreshes = harness.app.source.refreshes().len();

    let now = harness.app.now + DOUBLE_CLICK / 2;
    let app = &mut harness.app;
    let action = app
        .window
        .activate(false, opening(Trigger::Click), now, &mut app.source)
        .unwrap();

    assert_eq!(action, PopupToggleAction::RemainHidden);
    assert_eq!(harness.app.source.refreshes().len(), refreshes);

    let app = &mut harness.app;
    let action = app
        .window
        .activate(false, opening(Trigger::Click), now, &mut app.source)
        .unwrap();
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
    let app = &mut harness.app;
    let action = app
        .window
        .activate(false, opening(Trigger::Click), later, &mut app.source)
        .unwrap();
    assert_eq!(
        action,
        PopupToggleAction::Show,
        "a click after the double-click time opens the popup again"
    );
}

#[test]
fn a_double_click_ends_with_the_popup_open_and_a_click_on_the_open_popup_closes_it() {
    let mut harness = popup(FakeSource::connected(vec![summary("ONE")]));
    let native = FakeNative::with_window(vec![SCREEN], (360, 400));
    harness.app.native = native.clone();
    let mut tray = Tray::new();
    let start = harness.app.now;
    let at = |ms| start + Duration::from_millis(ms);

    // The first click opens the popup, which takes the focus.
    harness.ctx.set_window_focused(false);
    tray.send(&mut harness, WM_LBUTTONDOWN, at(0));
    tray.send(&mut harness, WM_LBUTTONUP, at(90));
    assert_eq!(
        tray.send(&mut harness, NIN_SELECT, at(90)),
        [PopupToggleAction::Show]
    );
    harness.ctx.set_window_focused(true);
    tray.frame(&mut harness, at(120));
    assert!(tray.visible);

    let foregrounds = native.0.borrow().foregrounds;

    // The second press takes the focus away, then completes the double click.
    harness.ctx.set_window_focused(false);
    tray.frame(&mut harness, at(200));
    tray.send(&mut harness, WM_LBUTTONDBLCLK, at(200));
    tray.send(&mut harness, WM_LBUTTONUP, at(290));
    tray.send(&mut harness, NIN_SELECT, at(290));
    tray.frame(&mut harness, at(320));
    assert!(tray.visible, "a double click leaves the popup open");
    assert_eq!(
        native.0.borrow().foregrounds,
        foregrounds + 1,
        "the reopened popup asks for the focus"
    );
    harness.ctx.set_window_focused(true);
    tray.frame(&mut harness, at(340));
    assert!(tray.visible, "and keeps it once focused");

    // A single click on the icon while the popup is open closes it.
    harness.ctx.set_window_focused(false);
    tray.send(&mut harness, WM_LBUTTONDOWN, at(3000));
    assert!(!tray.visible, "the press took the focus away");
    tray.send(&mut harness, WM_LBUTTONUP, at(3090));
    assert_eq!(
        tray.send(&mut harness, NIN_SELECT, at(3090)),
        [PopupToggleAction::RemainHidden]
    );
    assert!(!tray.visible);
}

#[test]
fn a_double_click_handled_before_the_popup_sees_its_focus_loss_leaves_it_open() {
    let mut harness = popup(FakeSource::connected(vec![summary("ONE")]));
    let native = FakeNative::with_window(vec![SCREEN], (360, 400));
    harness.app.native = native.clone();
    let mut tray = Tray::new();
    let start = harness.app.now;
    let at = |ms| start + Duration::from_millis(ms);

    harness.ctx.set_window_focused(false);
    tray.send(&mut harness, WM_LBUTTONDOWN, at(0));
    tray.send(&mut harness, WM_LBUTTONUP, at(90));
    tray.send(&mut harness, NIN_SELECT, at(90));
    harness.ctx.set_window_focused(true);
    tray.frame(&mut harness, at(120));
    let foregrounds = native.0.borrow().foregrounds;

    // The second press takes the focus away, but the double click and its
    // trailing select arrive before the popup draws again.
    harness.ctx.set_window_focused(false);
    assert_eq!(
        tray.deliver(&mut harness, WM_LBUTTONDBLCLK, at(200)),
        [PopupToggleAction::RemainShown]
    );
    tray.deliver(&mut harness, WM_LBUTTONUP, at(290));
    assert_eq!(tray.deliver(&mut harness, NIN_SELECT, at(290)), []);
    tray.frame(&mut harness, at(320));
    tray.frame(&mut harness, at(340));
    assert!(tray.visible, "a double click leaves the popup open");
    assert_eq!(
        native.0.borrow().foregrounds,
        foregrounds + 1,
        "the popup asks for the focus once"
    );
    harness.ctx.set_window_focused(true);
    tray.frame(&mut harness, at(360));
    assert!(tray.visible, "and keeps it once focused");
}

#[test]
fn keyboard_activation_focuses_the_first_input_row() {
    let mut harness = popup(FakeSource::connected(vec![summary("ONE"), summary("TWO")]));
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
fn the_popup_opens_beside_the_icon_keeps_its_taskbar_edge_as_it_grows_and_asks_for_focus_once() {
    let mut harness = popup(FakeSource::connected(vec![summary("ONE")]));
    let native = FakeNative::with_window(vec![SCREEN], (360, 400));
    harness.app.native = native.clone();
    harness.ctx.set_window_focused(false);
    let icon = Rect {
        left: 1700,
        top: 1048,
        right: 1724,
        bottom: 1072,
    };
    show_for(
        &mut harness,
        TrayActivation {
            anchor: Anchor {
                icon: Some(icon),
                point: None,
                cursor: Point::default(),
            },
            trigger: Trigger::Click,
        },
    );
    let settle = |harness: &mut Harness<PopupApp>| {
        for _ in 0..4 {
            let output = harness.frame();
            native.after(&output);
        }
    };
    settle(&mut harness);
    let small = native.rect();
    let work = SCREEN.work_area;
    assert!(
        small.bottom <= work.bottom && small.bottom >= work.bottom - 24,
        "against the taskbar: {small:?}"
    );
    assert!(
        small.left <= icon.left && icon.right <= small.right,
        "{small:?}"
    );
    assert!(small.left >= work.left && small.right <= work.right);

    let generation = harness.app.source.generation();
    harness.app.source.apply(WorkerEvent::Structure {
        generation,
        monitors: vec![summary("ONE"), summary("TWO")],
    });
    settle(&mut harness);
    let large = native.rect();
    assert!(large.height() > small.height(), "{small:?} {large:?}");
    assert_eq!(large.bottom, small.bottom, "the taskbar edge stays");
    assert_eq!(
        native.0.borrow().foregrounds,
        1,
        "an unfocused popup asks for the foreground once"
    );
}

#[test]
fn the_popup_takes_the_scale_of_the_monitor_it_opens_on_and_follows_a_scale_change() {
    let screens = vec![
        Screen {
            bounds: rect(0, 0, 1920, 1080),
            work_area: rect(0, 0, 1920, 1032),
            scale: 1.0,
        },
        Screen {
            bounds: rect(1920, 0, 4800, 1620),
            work_area: rect(1920, 0, 4800, 1548),
            scale: 1.5,
        },
    ];
    let mut harness = popup(FakeSource::connected(vec![summary("ONE")]));
    let native = FakeNative::with_window(screens.clone(), (360, 400));
    harness.app.native = native.clone();
    let on = |icon: Rect| TrayActivation {
        anchor: Anchor {
            icon: Some(icon),
            point: None,
            cursor: Point::default(),
        },
        trigger: Trigger::Click,
    };
    let look = look();
    let against_taskbar = |screen: &Screen| {
        let placed = native.rect();
        let scale = native.scale();
        let work = screen.work_area;
        assert_eq!(scale, screen.scale, "{placed:?}");
        assert!(
            work.left <= placed.left && placed.right <= work.right && work.top <= placed.top,
            "{placed:?} inside {work:?}"
        );
        assert_eq!(
            work.bottom - placed.bottom,
            (look.sizes.popup_margin * scale).round() as i32,
            "{placed:?} against the taskbar of {work:?}"
        );
        let (width, height) = native.0.borrow().logical;
        let physical = |length: f32| (length * scale).round() as i32;
        assert_eq!(placed.size(), (physical(width), physical(height)));
    };

    // The first opening, on the high-DPI monitor. CPUI holds a new window
    // back for the frame that first resized it, then shows it.
    show_for(&mut harness, on(rect(4500, 1560, 4536, 1596)));
    let first = harness.output().clone();
    native.after(&first);
    let size = first.window_size.expect("a new window is sized");
    let second = harness.resize(size.0, size.1);
    native.after(&second);
    native.0.borrow_mut().visible = true;
    against_taskbar(&screens[1]);
    settle(&mut harness, second);
    against_taskbar(&screens[1]);

    // Shown again on the other monitor, after one frame.
    harness.key(Key::Escape);
    native.0.borrow_mut().visible = false;
    harness.app.now += Duration::from_secs(5);
    show_for(&mut harness, on(rect(1800, 1040, 1824, 1064)));
    let shown = harness.output().clone();
    native.after(&shown);
    native.0.borrow_mut().visible = true;
    against_taskbar(&screens[0]);
    settle(&mut harness, shown);
    against_taskbar(&screens[0]);

    // Its monitor's scale changes while it is open: the next frame follows.
    native.rescale(0, 1.25);
    let mut rescaled = screens[0];
    rescaled.scale = 1.25;
    let output = harness.frame();
    native.after(&output);
    against_taskbar(&rescaled);
    settle(&mut harness, output);
    against_taskbar(&rescaled);

    // It grows at that scale, placed for its new size as that applies.
    let generation = harness.app.source.generation();
    harness.app.source.apply(WorkerEvent::Structure {
        generation,
        monitors: vec![summary("ONE"), summary("TWO")],
    });
    let output = harness.frame();
    assert!(output.window_size.is_some(), "the popup grows");
    native.after(&output);
    against_taskbar(&rescaled);
    settle(&mut harness, output);
    against_taskbar(&rescaled);
}

/// Applies the resizes the popup asks for, from `output` on, to the window
/// CPUI draws, until it stops resizing.
fn settle(harness: &mut Harness<PopupApp>, mut output: cpui::FrameOutput) {
    for _ in 0..8 {
        let Some((width, height)) = output.window_size else {
            return;
        };
        output = harness.resize(width, height);
        harness.app.native.after(&output);
    }
    panic!("the popup keeps resizing");
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

/// Feeds `sequence` to the tray window and returns each activation's
/// trigger.
fn activations(sequence: &[u32], start: Instant) -> Vec<Trigger> {
    let queue = EventQueue::new(|| {});
    let mut window = WindowState::new(queue.clone(), 0xc123, DOUBLE_CLICK, Arc::new(|_: &str| {}));
    for (step, event) in sequence.iter().enumerate() {
        let at = start + Duration::from_millis(40 * step as u64);
        let lparam = LPARAM(((ICON_ID << 16) | event) as isize);
        window.handle(ICON_CALLBACK, WPARAM(0), lparam, at);
    }
    std::iter::from_fn(|| queue.pop())
        .map(|event| match event {
            NativeEvent::Activate(activation) => activation.trigger,
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

/// The tray icon's window and the popup as the application drives them:
/// tray messages become activations of a popup that is visible or not.
struct Tray {
    queue: EventQueue,
    state: WindowState,
    visible: bool,
}

impl Tray {
    fn new() -> Self {
        let queue = EventQueue::new(|| {});
        let state = WindowState::new(queue.clone(), 0xc123, DOUBLE_CLICK, Arc::new(|_: &str| {}));
        Self {
            queue,
            state,
            visible: false,
        }
    }

    /// Delivers a tray message at `at`, after a frame for the focus change a
    /// mouse press brings, and returns what its activations did.
    fn send(
        &mut self,
        harness: &mut Harness<PopupApp>,
        event: u32,
        at: Instant,
    ) -> Vec<PopupToggleAction> {
        self.frame(harness, at);
        self.deliver(harness, event, at)
    }

    /// Delivers a tray message at `at` before the popup draws a frame for
    /// any focus change, as when the system handles the message first, and
    /// returns what its activations did. A popup that shows draws its first
    /// frame, as CPUI draws one before it shows a window.
    fn deliver(
        &mut self,
        harness: &mut Harness<PopupApp>,
        event: u32,
        at: Instant,
    ) -> Vec<PopupToggleAction> {
        let lparam = LPARAM(((ICON_ID << 16) | event) as isize);
        self.state.handle(ICON_CALLBACK, WPARAM(0), lparam, at);
        let mut actions = Vec::new();
        while let Some(event) = self.queue.pop() {
            let NativeEvent::Activate(activation) = event else {
                panic!("unexpected {event:?}");
            };
            let app = &mut harness.app;
            let action = app
                .window
                .activate(
                    self.visible,
                    opening(activation.trigger),
                    at,
                    &mut app.source,
                )
                .expect("activation");
            match action {
                PopupToggleAction::Show => self.visible = true,
                PopupToggleAction::Hide => self.visible = false,
                _ => {}
            }
            actions.push(action);
            if action == PopupToggleAction::Show {
                self.frame(harness, at);
            }
        }
        actions
    }

    /// Draws the popup at `at` while it is visible.
    fn frame(&mut self, harness: &mut Harness<PopupApp>, at: Instant) {
        if !self.visible {
            return;
        }
        harness.app.now = at;
        let output = harness.frame();
        harness.app.native.after(&output);
        if output.hide_window {
            self.visible = false;
            harness.app.native.0.borrow_mut().visible = false;
        }
    }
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
    let app = &mut harness.app;
    let action = app
        .window
        .activate(false, activation, app.now, &mut app.source)
        .expect("activation");
    assert_eq!(action, PopupToggleAction::Show);
    harness.frame();
}

fn current_links(harness: &Harness<PopupApp>) -> Vec<String> {
    harness
        .all(Role::Link)
        .into_iter()
        .filter(|link| link.node.aria_current() == Some(AriaCurrent::Page))
        .filter_map(|link| link.name().map(str::to_owned))
        .collect()
}

fn label_is(harness: &Harness<PopupApp>, text: &str) -> bool {
    harness
        .all(Role::Label)
        .iter()
        .any(|label| label.name().is_some_and(|name| name == text))
}

fn label_containing(harness: &Harness<PopupApp>, text: &str) -> bool {
    harness
        .all(Role::Label)
        .iter()
        .any(|label| label.name().is_some_and(|name| name.contains(text)))
}

fn opening(trigger: Trigger) -> TrayActivation {
    TrayActivation {
        anchor: Anchor::default(),
        trigger,
    }
}

fn look() -> Look {
    Look::windows_11(Accent::WINDOWS_DEFAULT)
}

/// A native popup window that the system sizes and shows as CPUI asks, on
/// monitors with their own scales, as a per-monitor DPI-aware window: moved
/// onto a monitor of another scale, or when its monitor's scale changes, the
/// window keeps its logical size.
#[derive(Clone)]
struct FakeNative(Rc<RefCell<NativeState>>);

struct NativeState {
    /// `None` without a native window.
    handle: Option<isize>,
    screens: Vec<Screen>,
    rect: Rect,
    scale: f32,
    /// The last size CPUI asked for, in logical pixels.
    logical: (f32, f32),
    visible: bool,
    foregrounds: usize,
}

impl Default for FakeNative {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(NativeState {
            handle: None,
            screens: vec![SCREEN],
            rect: Rect::default(),
            scale: 1.0,
            logical: (0.0, 0.0),
            visible: false,
            foregrounds: 0,
        })))
    }
}

impl FakeNative {
    /// A window of `size` physical pixels at the top left of the first of
    /// `screens`.
    fn with_window(screens: Vec<Screen>, size: (i32, i32)) -> Self {
        let native = Self::default();
        {
            let mut state = native.0.borrow_mut();
            let corner = screens[0].work_area;
            state.handle = Some(1);
            state.scale = screens[0].scale;
            state.screens = screens;
            state.rect = Rect {
                left: corner.left,
                top: corner.top,
                right: corner.left + size.0,
                bottom: corner.top + size.1,
            };
        }
        native
    }

    fn rect(&self) -> Rect {
        self.0.borrow().rect
    }

    fn scale(&self) -> f32 {
        self.0.borrow().scale
    }

    /// Applies a frame's resize at the window's scale and shows the window,
    /// as CPUI does after a frame.
    fn after(&self, output: &cpui::FrameOutput) {
        let mut state = self.0.borrow_mut();
        if let Some((width, height)) = output.window_size {
            state.logical = (width, height);
            let scale = state.scale;
            let physical = |length: f32| (length * scale).round() as i32;
            state.rect.right = state.rect.left + physical(width);
            state.rect.bottom = state.rect.top + physical(height);
        }
        state.visible = true;
    }

    /// Changes the scale of the monitor at `index`, as the display settings
    /// do.
    fn rescale(&self, index: usize, scale: f32) {
        let mut state = self.0.borrow_mut();
        state.screens[index].scale = scale;
        state.follow_scale();
    }
}

impl NativeState {
    /// Rescales the window to the scale of the monitor its top left is on.
    fn follow_scale(&mut self) {
        let corner = Point {
            x: self.rect.left,
            y: self.rect.top,
        };
        let Some(screen) = self.screens.iter().find(|s| s.bounds.contains(corner)) else {
            return;
        };
        if screen.scale != self.scale {
            let ratio = screen.scale / self.scale;
            let (width, height) = self.rect.size();
            self.rect.right = self.rect.left + (width as f32 * ratio).round() as i32;
            self.rect.bottom = self.rect.top + (height as f32 * ratio).round() as i32;
            self.scale = screen.scale;
        }
    }
}

impl PopupNative for FakeNative {
    fn prepare(&mut self, _window: isize) {}

    fn screens(&self) -> Vec<Screen> {
        self.0.borrow().screens.clone()
    }

    fn frame(&self, _window: isize) -> Option<WindowFrame> {
        let state = self.0.borrow();
        Some(WindowFrame {
            rect: state.rect,
            scale: state.scale,
            visible: state.visible,
        })
    }

    fn move_to(&mut self, _window: isize, at: Point) {
        let mut state = self.0.borrow_mut();
        let (width, height) = state.rect.size();
        state.rect = Rect {
            left: at.x,
            top: at.y,
            right: at.x + width,
            bottom: at.y + height,
        };
        state.follow_scale();
    }

    fn foreground(&mut self, _window: isize) {
        self.0.borrow_mut().foregrounds += 1;
    }
}

/// The popup state with the coordinator's commands recorded.
struct FakeSource {
    state: PopupState,
    commands: Vec<WorkerCommand>,
    generation: u64,
}

impl FakeSource {
    fn connected(monitors: Vec<MonitorSummary>) -> Self {
        Self {
            state: connected(monitors),
            commands: Vec::new(),
            generation: 1,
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

/// A fresh read for the monitor's operation after one popup opening.
fn read(serial: &str, generation: u64, input: Input) -> WorkerEvent {
    WorkerEvent::InputRead {
        generation,
        operation: 2,
        monitor_id: monitor_id(serial),
        result: Ok(input),
    }
}
