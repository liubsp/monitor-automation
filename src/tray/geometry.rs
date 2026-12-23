//! Screen geometry shared by the popup's placement and the platform backends,
//! in physical pixels, or in points on macOS, where every scale is 1.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// A monitor: its bounds, the work area that leaves out the taskbar, and its
/// scale (1.0 at 96 DPI).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub bounds: Rect,
    pub work_area: Rect,
    pub scale: f32,
}

/// A window as the system sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowFrame {
    pub rect: Rect,
    /// 1.0 at 96 DPI.
    pub scale: f32,
    pub visible: bool,
}

impl Rect {
    #[must_use]
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    #[must_use]
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    /// Width and height.
    #[must_use]
    pub fn size(&self) -> (i32, i32) {
        (self.width(), self.height())
    }

    #[must_use]
    pub fn contains(&self, point: Point) -> bool {
        (self.left..self.right).contains(&point.x) && (self.top..self.bottom).contains(&point.y)
    }

    /// Whether `other` is non-empty and wholly inside.
    #[must_use]
    pub fn contains_rect(&self, other: Rect) -> bool {
        other.left >= self.left
            && other.top >= self.top
            && other.right <= self.right
            && other.bottom <= self.bottom
            && other.left < other.right
            && other.top < other.bottom
    }

    #[must_use]
    pub fn center(&self) -> Point {
        Point {
            x: self.left + (self.right - self.left) / 2,
            y: self.top + (self.bottom - self.top) / 2,
        }
    }

    /// The squared distance from `point` to the rectangle, zero inside.
    #[must_use]
    pub fn distance(&self, point: Point) -> i64 {
        let dx = i64::from((self.left - point.x).max(point.x - self.right + 1).max(0));
        let dy = i64::from((self.top - point.y).max(point.y - self.bottom + 1).max(0));
        dx * dx + dy * dy
    }
}
