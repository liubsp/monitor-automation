//! The popup driven by the tray messages Windows sends.

use super::*;
use ::windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::{
        Shell::NIN_SELECT,
        WindowsAndMessaging::{
            WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN,
            WM_RBUTTONUP,
        },
    },
};
use monitor_automation::tray::{
    runtime::{EventQueue, NativeEvent},
    windows::{
        icon::NIN_KEYSELECT,
        runtime::{ICON_CALLBACK, ICON_ID, WindowState},
    },
};
use std::sync::Arc;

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
