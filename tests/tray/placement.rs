use monitor_automation::tray::{
    geometry::{Point, Rect, Screen},
    ui::placement::{Anchor, Edge, centered, centered_origin, settings_screen, target},
};

const POPUP: (i32, i32) = (540, 600);
const MARGIN: f32 = 12.0;

#[test]
fn the_popup_sits_beside_the_icon_against_any_taskbar_edge_inside_the_work_area() {
    let bounds = rect(0, 0, 2560, 1440);
    let cases = [
        (
            Edge::Bottom,
            rect(0, 0, 2560, 1380),
            rect(2300, 1390, 2340, 1430),
        ),
        (Edge::Top, rect(0, 60, 2560, 1440), rect(2300, 10, 2340, 50)),
        (
            Edge::Left,
            rect(60, 0, 2560, 1440),
            rect(10, 1200, 50, 1240),
        ),
        (
            Edge::Right,
            rect(0, 0, 2500, 1440),
            rect(2510, 1200, 2550, 1240),
        ),
    ];
    for (edge, work_area, icon) in cases {
        let screens = [Screen {
            bounds,
            work_area,
            scale: 1.0,
        }];
        let target = target(&anchor(Some(icon), None), &screens, MARGIN).expect("target");
        assert_eq!(target.edge, edge);

        let popup = placed(&target, POPUP);
        assert!(inside(popup, work_area), "{edge:?}: {popup:?}");
        let gap = match edge {
            Edge::Bottom => work_area.bottom - popup.bottom,
            Edge::Top => popup.top - work_area.top,
            Edge::Left => popup.left - work_area.left,
            Edge::Right => work_area.right - popup.right,
        };
        assert!(
            (0..=16).contains(&gap),
            "{edge:?} sits against the taskbar: {gap}"
        );
        let (center_x, center_y) = ((icon.left + icon.right) / 2, (icon.top + icon.bottom) / 2);
        let near = match edge {
            Edge::Bottom | Edge::Top => {
                popup.left <= center_x && center_x <= popup.right
                    || work_area.right - popup.right <= 16
            }
            Edge::Left | Edge::Right => {
                popup.top <= center_y && center_y <= popup.bottom
                    || work_area.bottom - popup.bottom <= 16
            }
        };
        assert!(near, "{edge:?}: {popup:?} is beside icon {icon:?}");
    }
}

#[test]
fn the_taskbar_edge_is_the_one_the_icon_lies_beyond_even_beside_a_wider_app_bar() {
    // A 48-pixel taskbar at the bottom and a 200-pixel app bar on the left.
    let work_area = rect(200, 0, 2560, 1392);
    let screens = [Screen {
        bounds: rect(0, 0, 2560, 1440),
        work_area,
        scale: 1.0,
    }];

    let by_icon = target(
        &anchor(Some(rect(2300, 1400, 2332, 1432)), None),
        &screens,
        MARGIN,
    )
    .unwrap();
    assert_eq!(by_icon.edge, Edge::Bottom);
    let by_point = target(&anchor(None, Some(point(2300, 1420))), &screens, MARGIN).unwrap();
    assert_eq!(by_point.edge, Edge::Bottom);
    let popup = placed(&by_icon, POPUP);
    assert!(
        (0..=16).contains(&(work_area.bottom - popup.bottom)),
        "{popup:?}"
    );
}

#[test]
fn the_popup_follows_the_scale_of_the_monitor_it_opens_on() {
    let screens = [
        Screen {
            bounds: rect(0, 0, 1920, 1080),
            work_area: rect(0, 0, 1920, 1032),
            scale: 1.0,
        },
        Screen {
            bounds: rect(1920, 0, 5760, 2160),
            work_area: rect(1920, 0, 5760, 2088),
            scale: 2.0,
        },
    ];
    let small = target(
        &anchor(Some(rect(1800, 1040, 1824, 1072)), None),
        &screens,
        MARGIN,
    )
    .unwrap();
    let large = target(
        &anchor(Some(rect(5500, 2100, 5548, 2148)), None),
        &screens,
        MARGIN,
    )
    .unwrap();

    assert_eq!(large.screen, screens[1]);
    let small_gap = screens[0].work_area.bottom - placed(&small, POPUP).bottom;
    let large_gap = screens[1].work_area.bottom - placed(&large, POPUP).bottom;
    assert!(small_gap > 0);
    assert_eq!(
        large_gap,
        small_gap * 2,
        "the margin scales with the monitor"
    );
    assert_eq!(
        large.max_height() + 2 * large_gap,
        screens[1].work_area.bottom - screens[1].work_area.top
    );
}

#[test]
fn an_icon_rectangle_outside_every_monitor_falls_back_to_the_callback_point_then_the_cursor() {
    let screens = [
        Screen {
            bounds: rect(0, 0, 1920, 1080),
            work_area: rect(0, 0, 1920, 1032),
            scale: 1.0,
        },
        Screen {
            bounds: rect(1920, 0, 3840, 1080),
            work_area: rect(1920, 0, 3840, 1032),
            scale: 1.0,
        },
    ];
    let hidden_icon = Some(rect(-32000, -32000, -31976, -31976));

    let by_point = target(
        &anchor(hidden_icon, Some(point(3000, 1050))),
        &screens,
        MARGIN,
    )
    .unwrap();
    assert_eq!(by_point.point, point(3000, 1050));
    assert_eq!(by_point.screen, screens[1]);

    let mut by_cursor = anchor(hidden_icon, Some(point(-5, 5000)));
    by_cursor.cursor = point(100, 1050);
    let by_cursor = target(&by_cursor, &screens, MARGIN).unwrap();
    assert_eq!(by_cursor.point, point(100, 1050));
    assert_eq!(by_cursor.screen, screens[0]);
}

#[test]
fn a_height_change_keeps_the_anchored_edge_and_tall_content_fits_the_work_area() {
    let work_area = rect(0, 0, 1920, 1032);
    let screens = [Screen {
        bounds: rect(0, 0, 1920, 1080),
        work_area,
        scale: 1.0,
    }];
    let target = target(
        &anchor(Some(rect(1700, 1040, 1724, 1072)), None),
        &screens,
        MARGIN,
    )
    .unwrap();

    let short = placed(&target, (360, 200));
    let tall = placed(&target, (360, 640));
    assert_eq!(short.bottom, tall.bottom);
    assert_eq!(short.left, tall.left);

    let tallest = placed(&target, (360, target.max_height()));
    assert!(inside(tallest, work_area), "{tallest:?}");
    assert_eq!(tallest.bottom, short.bottom);
}

#[test]
fn settings_opens_centred_on_the_icons_monitor_or_else_the_primary_one() {
    let secondary = Screen {
        bounds: rect(2560, -200, 5440, 1420),
        work_area: rect(2560, -200, 5440, 1372),
        scale: 1.5,
    };
    let primary = Screen {
        bounds: rect(0, 0, 2560, 1440),
        work_area: rect(0, 0, 2560, 1392),
        scale: 1.0,
    };
    let screens = [secondary, primary];
    let window = (1440, 1500);

    let icon = anchor(Some(rect(5000, 1380, 5036, 1416)), None);
    let on_icon = settings_screen(Some(&icon), &screens).expect("a screen");
    assert_eq!(on_icon, secondary);
    let placed = centered(on_icon.work_area, window);
    assert!(inside(placed, secondary.work_area), "{placed:?}");
    assert_eq!(placed.size(), window);
    let work = secondary.work_area;
    assert!((placed.left - work.left - (work.right - placed.right)).abs() <= 1);
    assert!((placed.top - work.top - (work.bottom - placed.bottom)).abs() <= 1);

    assert_eq!(
        settings_screen(None, &screens),
        Some(primary),
        "without an icon, the primary monitor"
    );
    assert_eq!(settings_screen(None, &[]), None);
}

#[test]
fn settings_larger_than_the_work_area_shrinks_to_fit_it() {
    let work = rect(-1280, 40, 0, 760);
    for window in [(1440, 1650), (1440, 600), (900, 1650)] {
        let placed = centered(work, window);
        assert!(inside(placed, work), "{window:?}: {placed:?}");
        assert_eq!(
            placed.size(),
            (window.0.min(work.width()), window.1.min(work.height()))
        );
    }
}

#[test]
fn settings_kept_larger_than_a_small_work_area_starts_at_its_top_left() {
    // Windows keeps Settings at its minimum size even where that doesn't fit.
    let work = rect(-1280, 40, 0, 400);
    let window = (1440, 300);

    let origin = centered_origin(work, window);

    assert_eq!(
        origin.x, work.left,
        "the title bar's left end stays on screen"
    );
    assert_eq!(origin.y, work.top + 30, "the axis that fits stays centred");
    let tall = centered_origin(work, (600, 900));
    assert_eq!(tall.y, work.top, "the title bar stays on screen");
    assert_eq!(tall.x, work.left + 340);
}

fn placed(target: &monitor_automation::tray::ui::placement::Target, (w, h): (i32, i32)) -> Rect {
    let at = target.position(w, h);
    rect(at.x, at.y, at.x + w, at.y + h)
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.left >= outer.left
        && inner.top >= outer.top
        && inner.right <= outer.right
        && inner.bottom <= outer.bottom
}

fn anchor(icon: Option<Rect>, point: Option<Point>) -> Anchor {
    Anchor {
        icon,
        point,
        cursor: Point::default(),
    }
}

fn point(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}
