//! The hidden window's messages.

use super::*;
use ::windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::{
        Shell::NIN_SELECT,
        WindowsAndMessaging::{
            MSG, PM_REMOVE, PeekMessageW, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_HOTKEY,
            WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
            WM_SETTINGCHANGE,
        },
    },
};
use monitor_automation::tray::windows::{
    icon::NIN_KEYSELECT,
    runtime::{ICON_CALLBACK, ICON_ID, REOPEN_MESSAGE, WindowState},
};
use std::time::{Duration, Instant};

const TASKBAR_CREATED: u32 = 0xc123;
const REPEAT_WINDOW: Duration = Duration::from_millis(500);

#[test]
fn system_changes_and_a_second_launch_are_queued_as_plain_events() {
    for (message, event) in [
        (WM_SETTINGCHANGE, NativeEvent::SettingsChanged),
        (WM_DISPLAYCHANGE, NativeEvent::DisplaysChanged),
        (REOPEN_MESSAGE, NativeEvent::Reopen),
    ] {
        let queue = EventQueue::new(|| {});
        let mut window = window_state(&queue);
        assert!(window.handle(message, WPARAM(0), LPARAM(0), Instant::now()));
        assert_eq!(drain(&queue), vec![event]);
    }
}

#[test]
fn a_failed_callback_posts_no_quit_message() {
    let queue = EventQueue::new(|| {});
    guarded(&queue, (), || Err("synthetic failure".to_owned()));
    guarded(&queue, (), || panic!("synthetic panic"));

    let mut message = MSG::default();
    assert!(!unsafe { PeekMessageW(&mut message, None, WM_QUIT, WM_QUIT, PM_REMOVE) }.as_bool());
}

#[test]
fn tray_hotkey_and_taskbar_messages_are_queued_as_plain_events_and_each_push_wakes() {
    let wakes = Rc::new(RefCell::new(0));
    let queue = EventQueue::new({
        let wakes = Rc::clone(&wakes);
        move || *wakes.borrow_mut() += 1
    });
    let mut window = window_state(&queue);
    let now = Instant::now();

    assert!(window.handle(ICON_CALLBACK, point(1700, 1390), notify(NIN_SELECT), now));
    assert!(window.handle(WM_HOTKEY, WPARAM(7), LPARAM(0), now));
    assert!(window.handle(TASKBAR_CREATED, WPARAM(0), LPARAM(0), now));
    assert!(window.handle(WM_CLOSE, WPARAM(0), LPARAM(0), now));

    assert_eq!(
        drain(&queue),
        vec![
            NativeEvent::Activate(Activation {
                point: Point { x: 1700, y: 1390 },
                trigger: Trigger::Click,
            }),
            NativeEvent::Hotkey(7),
            NativeEvent::TaskbarCreated,
            NativeEvent::Exit,
        ]
    );
    assert_eq!(*wakes.borrow(), 4);
}

#[test]
fn each_real_tray_message_sequence_produces_one_activation_per_click() {
    let left = [WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT];
    let right = [
        WM_RBUTTONDOWN,
        WM_RBUTTONUP,
        WM_SETTINGCHANGE,
        WM_CONTEXTMENU,
    ];
    let double = [
        WM_LBUTTONDOWN,
        WM_LBUTTONUP,
        NIN_SELECT,
        WM_LBUTTONDBLCLK,
        WM_LBUTTONUP,
        NIN_SELECT,
    ];
    let enter = [NIN_KEYSELECT, NIN_KEYSELECT];

    for (sequence, triggers) in [
        (&left[..], &[Trigger::Click][..]),
        (&right[..], &[Trigger::Click]),
        (&double[..], &[Trigger::Click, Trigger::DoubleClick]),
        (&enter[..], &[Trigger::Keyboard]),
    ] {
        let queue = EventQueue::new(|| {});
        let mut window = window_state(&queue);
        let start = Instant::now();
        for (step, event) in sequence.iter().enumerate() {
            let at = start + Duration::from_millis(40 * step as u64);
            window.handle(ICON_CALLBACK, point(1700, 1390), notify(*event), at);
        }
        let activations = triggers
            .iter()
            .map(|&trigger| {
                NativeEvent::Activate(Activation {
                    point: Point { x: 1700, y: 1390 },
                    trigger,
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(drain(&queue), activations, "sequence {sequence:x?}");
    }
}

#[test]
fn a_double_clicks_trailing_select_is_dropped_even_after_the_repeat_window() {
    let queue = EventQueue::new(|| {});
    let mut window = window_state(&queue);
    let start = Instant::now();
    let later = |ms| start + Duration::from_millis(ms);

    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), later(0));
    window.handle(
        ICON_CALLBACK,
        WPARAM(0),
        notify(WM_LBUTTONDBLCLK),
        later(450),
    );
    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), later(600));

    assert_eq!(triggers(&queue), [Trigger::Click, Trigger::DoubleClick]);
}

#[test]
fn a_right_click_soon_after_a_left_click_repeats_it() {
    let queue = EventQueue::new(|| {});
    let mut window = window_state(&queue);
    let start = Instant::now();

    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), start);
    window.handle(
        ICON_CALLBACK,
        WPARAM(0),
        notify(WM_CONTEXTMENU),
        start + Duration::from_millis(200),
    );

    assert_eq!(drain(&queue).len(), 1);
}

#[test]
fn activations_beyond_the_repeat_window_each_count_and_double_click_suppression_expires() {
    let queue = EventQueue::new(|| {});
    let mut window = window_state(&queue);
    let start = Instant::now();
    let later = |ms| start + Duration::from_millis(ms);

    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), later(0));
    window.handle(ICON_CALLBACK, WPARAM(0), notify(WM_CONTEXTMENU), later(600));
    window.handle(
        ICON_CALLBACK,
        WPARAM(0),
        notify(WM_LBUTTONDBLCLK),
        later(1200),
    );
    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), later(1800));

    assert_eq!(
        triggers(&queue),
        [
            Trigger::Click,
            Trigger::Click,
            Trigger::DoubleClick,
            Trigger::Click
        ]
    );
}

fn window_state(queue: &EventQueue) -> WindowState {
    WindowState::new(queue.clone(), TASKBAR_CREATED, REPEAT_WINDOW, quiet_log())
}

fn point(x: u16, y: u16) -> WPARAM {
    WPARAM(((usize::from(y)) << 16) | usize::from(x))
}

fn notify(event: u32) -> LPARAM {
    LPARAM(((ICON_ID << 16) | event) as isize)
}

fn triggers(queue: &EventQueue) -> Vec<Trigger> {
    drain(queue)
        .into_iter()
        .map(|event| match event {
            NativeEvent::Activate(activation) => activation.trigger,
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}
