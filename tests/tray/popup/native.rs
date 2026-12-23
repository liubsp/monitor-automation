//! The popup's native window as the system would run it.

use super::SCREEN;
use monitor_automation::tray::{
    geometry::{Point, Rect, Screen, WindowFrame},
    ui::popup_window::PopupNative,
};
use std::{cell::RefCell, rc::Rc};

/// A native popup window that the system sizes and shows as CPUI asks, on
/// monitors with their own scales, as a per-monitor DPI-aware window: moved
/// onto a monitor of another scale, or when its monitor's scale changes, the
/// window keeps its logical size.
#[derive(Clone)]
pub struct FakeNative(pub Rc<RefCell<NativeState>>);

pub struct NativeState {
    /// `None` without a native window.
    pub handle: Option<isize>,
    pub screens: Vec<Screen>,
    pub rect: Rect,
    pub scale: f32,
    /// The last size CPUI asked for, in logical pixels.
    pub logical: (f32, f32),
    pub visible: bool,
    pub foregrounds: usize,
    /// Whether a resize keeps the bottom left corner in place, as on macOS,
    /// rather than the top left one.
    pub grows_upward: bool,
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
            grows_upward: false,
        })))
    }
}

impl FakeNative {
    /// A window of `size` physical pixels at the top left of the first of
    /// `screens`.
    pub fn with_window(screens: Vec<Screen>, size: (i32, i32)) -> Self {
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

    pub fn rect(&self) -> Rect {
        self.0.borrow().rect
    }

    pub fn scale(&self) -> f32 {
        self.0.borrow().scale
    }

    /// Applies a frame's resize at the window's scale and shows the window,
    /// as CPUI does after a frame.
    pub fn after(&self, output: &cpui::FrameOutput) {
        let mut state = self.0.borrow_mut();
        if let Some((width, height)) = output.window_size {
            state.logical = (width, height);
            let scale = state.scale;
            let physical = |length: f32| (length * scale).round() as i32;
            state.rect.right = state.rect.left + physical(width);
            if state.grows_upward {
                state.rect.top = state.rect.bottom - physical(height);
            } else {
                state.rect.bottom = state.rect.top + physical(height);
            }
        }
        state.visible = true;
    }

    /// Changes the scale of the monitor at `index`, as the display settings
    /// do.
    pub fn rescale(&self, index: usize, scale: f32) {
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

    fn move_to(&mut self, _window: isize, at: Point, size: (i32, i32)) {
        let mut state = self.0.borrow_mut();
        let (width, height) = state.rect.size();
        let top = if state.grows_upward {
            at.y + size.1 - height
        } else {
            at.y
        };
        state.rect = Rect {
            left: at.x,
            top,
            right: at.x + width,
            bottom: top + height,
        };
        state.follow_scale();
    }

    fn foreground(&mut self, _window: isize) {
        self.0.borrow_mut().foregrounds += 1;
    }
}
