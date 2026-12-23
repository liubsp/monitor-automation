//! Where the popup's native window goes as it opens, grows and changes scale.

use super::{FakeNative, PopupApp, popup_of, show_for};
use crate::support::{look, rect, summary};
use cpui::Key;
use cpui_test::Harness;
use monitor_automation::tray::{
    geometry::{Point, Rect, Screen},
    popup_policy::Trigger,
    ui::{placement::Anchor, popup_window::TrayActivation},
    worker::WorkerEvent,
};
use std::time::Duration;

pub const SCREEN: Screen = Screen {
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
fn the_popup_opens_beside_the_icon_keeps_its_taskbar_edge_as_it_grows_and_asks_for_focus_once() {
    let mut harness = popup_of(&["ONE"]);
    let native = FakeNative::with_window(vec![SCREEN], (360, 400));
    harness.app.native = native.clone();
    harness.ctx.set_window_focused(false);
    let icon = rect(1700, 1048, 1724, 1072);
    show_for(&mut harness, click_on(icon));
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

    find_second_monitor(&mut harness);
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
fn below_a_menu_bar_the_popup_keeps_its_top_edge_when_the_system_resizes_it_upward() {
    let screen = Screen {
        bounds: rect(0, 0, 1920, 1080),
        work_area: rect(0, 30, 1920, 1080),
        scale: 1.0,
    };
    let mut harness = popup_of(&["ONE"]);
    let native = FakeNative::with_window(vec![screen], (360, 400));
    native.0.borrow_mut().grows_upward = true;
    harness.app.native = native.clone();
    let top = screen.work_area.top + look().sizes.popup_margin as i32;

    show_for(&mut harness, click_on(rect(1200, 0, 1234, 30)));
    let output = harness.output().clone();
    native.after(&output);
    settle(&mut harness, output);
    let small = native.rect();
    assert_eq!(small.top, top);

    find_second_monitor(&mut harness);
    let output = harness.frame();
    native.after(&output);
    settle(&mut harness, output);
    let large = native.rect();
    assert!(large.height() > small.height(), "{small:?} {large:?}");
    assert_eq!(large.top, top);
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
    let mut harness = popup_of(&["ONE"]);
    let native = FakeNative::with_window(screens.clone(), (360, 400));
    harness.app.native = native.clone();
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
    show_for(&mut harness, click_on(rect(4500, 1560, 4536, 1596)));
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
    show_for(&mut harness, click_on(rect(1800, 1040, 1824, 1064)));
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
    find_second_monitor(&mut harness);
    let output = harness.frame();
    assert!(output.window_size.is_some(), "the popup grows");
    native.after(&output);
    against_taskbar(&rescaled);
    settle(&mut harness, output);
    against_taskbar(&rescaled);
}

/// A click on the tray icon at `icon`.
fn click_on(icon: Rect) -> TrayActivation {
    TrayActivation {
        anchor: Anchor {
            icon: Some(icon),
            point: None,
            cursor: Point::default(),
        },
        trigger: Trigger::Click,
    }
}

/// Connects monitor `TWO`, which makes the popup taller.
fn find_second_monitor(harness: &mut Harness<PopupApp>) {
    let generation = harness.app.source.generation();
    harness.app.source.apply(WorkerEvent::Structure {
        generation,
        monitors: vec![summary("ONE"), summary("TWO")],
    });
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
