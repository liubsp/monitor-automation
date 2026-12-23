//! Where the windows go: the popup beside the tray icon, against the taskbar,
//! and Settings centred on the icon's monitor, both inside the work area.
//! Everything is in the units of [`crate::tray::geometry`].

use crate::tray::geometry::{Point, Rect, Screen};

/// What an activation tells about where the icon is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Anchor {
    /// The icon's rectangle from the shell, when it gave one.
    pub icon: Option<Rect>,
    /// The point the shell sent with the callback.
    pub point: Option<Point>,
    /// The cursor at activation.
    pub cursor: Point,
}

/// The taskbar edge the popup sits against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// Where a shown popup is anchored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub point: Point,
    pub screen: Screen,
    pub edge: Edge,
    /// The space between the popup and the taskbar or the screen edge, in
    /// logical pixels.
    pub margin: f32,
}

/// The anchor point and the screen and edge it belongs to, or `None` without
/// screens. The icon's rectangle counts only inside a screen; otherwise the
/// callback point does, and then the cursor. `margin` is in logical pixels.
#[must_use]
pub fn target(anchor: &Anchor, screens: &[Screen], margin: f32) -> Option<Target> {
    let on_screen = |point: Point| screens.iter().any(|s| s.bounds.contains(point));
    let point = anchor
        .icon
        .filter(|icon| screens.iter().any(|s| s.bounds.contains_rect(*icon)))
        .map(|icon| icon.center())
        .or(anchor.point.filter(|&point| on_screen(point)))
        .unwrap_or(anchor.cursor);
    let screen = *screens
        .iter()
        .min_by_key(|screen| screen.bounds.distance(point))?;
    Some(Target {
        point,
        screen,
        edge: taskbar_edge(&screen, point),
        margin,
    })
}

/// The side of the work area the point lies beyond, which is the taskbar it
/// is on, even beside a wider app bar; in a corner, the bottom and top come
/// first. For a point inside the work area, the side the work area leaves
/// the most room at; with none, as with a taskbar that hides itself, the
/// screen edge nearest the point.
fn taskbar_edge(screen: &Screen, point: Point) -> Edge {
    let (bounds, work) = (screen.bounds, screen.work_area);
    let beyond = [
        (Edge::Bottom, point.y >= work.bottom),
        (Edge::Top, point.y < work.top),
        (Edge::Left, point.x < work.left),
        (Edge::Right, point.x >= work.right),
    ];
    if let Some((edge, _)) = beyond.iter().find(|(_, beyond)| *beyond) {
        return *edge;
    }
    let reserved = [
        (Edge::Bottom, bounds.bottom - work.bottom),
        (Edge::Top, work.top - bounds.top),
        (Edge::Left, work.left - bounds.left),
        (Edge::Right, bounds.right - work.right),
    ];
    if let Some((edge, _)) = reserved
        .iter()
        .filter(|(_, size)| *size > 0)
        .max_by_key(|(_, size)| *size)
    {
        return *edge;
    }
    let nearest = [
        (Edge::Bottom, bounds.bottom - point.y),
        (Edge::Top, point.y - bounds.top),
        (Edge::Left, point.x - bounds.left),
        (Edge::Right, bounds.right - point.x),
    ];
    nearest
        .iter()
        .min_by_key(|(_, distance)| *distance)
        .map_or(Edge::Bottom, |(edge, _)| *edge)
}

impl Target {
    /// The margin at this screen's scale.
    fn margin_pixels(&self) -> i32 {
        (self.margin * self.screen.scale).round() as i32
    }

    /// The top-left corner of a popup of `width` by `height`: against the
    /// taskbar edge, centered on the anchor along it, and inside the work area.
    #[must_use]
    pub fn position(&self, width: i32, height: i32) -> Point {
        let (work, margin) = (self.screen.work_area, self.margin_pixels());
        let clamp = |value: i32, low: i32, high: i32| value.min(high).max(low);
        let x_range = (work.left + margin, work.right - margin - width);
        let y_range = (work.top + margin, work.bottom - margin - height);
        let centered_x = clamp(self.point.x - width / 2, x_range.0, x_range.1);
        let centered_y = clamp(self.point.y - height / 2, y_range.0, y_range.1);
        let (x, y) = match self.edge {
            Edge::Bottom => (centered_x, y_range.1),
            Edge::Top => (centered_x, y_range.0),
            Edge::Left => (x_range.0, centered_y),
            Edge::Right => (x_range.1, centered_y),
        };
        Point {
            x: x.max(work.left),
            y: y.max(work.top),
        }
    }

    /// The tallest popup that fits the work area with its margins.
    #[must_use]
    pub fn max_height(&self) -> i32 {
        let work = self.screen.work_area;
        (work.bottom - work.top - 2 * self.margin_pixels()).max(0)
    }
}

/// The monitor Settings opens on: the one the popup uses for `anchor`, or
/// else the primary monitor, whose bounds hold the origin.
#[must_use]
pub fn settings_screen(anchor: Option<&Anchor>, screens: &[Screen]) -> Option<Screen> {
    anchor
        .and_then(|anchor| target(anchor, screens, 0.0))
        .map(|target| target.screen)
        .or_else(|| {
            screens
                .iter()
                .find(|screen| screen.bounds.contains(Point { x: 0, y: 0 }))
                .or(screens.first())
                .copied()
        })
}

/// A window of `size` centred in `work`, made smaller where it doesn't fit.
#[must_use]
pub fn centered(work: Rect, (width, height): (i32, i32)) -> Rect {
    let size = (width.min(work.width()), height.min(work.height()));
    let Point { x: left, y: top } = centered_origin(work, size);
    Rect {
        left,
        top,
        right: left + size.0,
        bottom: top + size.1,
    }
}

/// Where a window of `size` goes to be centred in `work`. Along an axis it
/// doesn't fit, it starts at the work area's edge, so its title bar stays
/// on screen.
#[must_use]
pub fn centered_origin(work: Rect, (width, height): (i32, i32)) -> Point {
    Point {
        x: work.left + ((work.width() - width) / 2).max(0),
        y: work.top + ((work.height() - height) / 2).max(0),
    }
}
