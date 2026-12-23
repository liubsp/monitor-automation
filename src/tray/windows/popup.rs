//! The tray windows' native side: the popup's tool-window style and rounded
//! corners, monitors and their scale, moving and sizing, and the foreground.

use super::from_rect;
use crate::tray::geometry::{Point, Rect, Screen, WindowFrame};
use std::{mem, time::Duration};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{
                DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
                DwmSetWindowAttribute,
            },
            Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
        },
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::GetDoubleClickTime,
            WindowsAndMessaging::{
                GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsWindowVisible,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, WS_EX_APPWINDOW,
                WS_EX_TOOLWINDOW,
            },
        },
    },
    core::BOOL,
};

/// Windows' DPI at a scale of 1.
const BASE_DPI: f32 = 96.0;

/// The popup window's native operations, on a window identified by its raw
/// handle.
pub struct NativePopup;

impl NativePopup {
    /// Makes a new window a tool window with rounded corners.
    pub fn prepare(window: isize) {
        let hwnd = hwnd(window);
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let style = (style | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let corners = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corners).cast(),
                mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            );
        }
    }

    /// The monitors with their work areas and scales.
    #[must_use]
    pub fn screens() -> Vec<Screen> {
        let mut screens = Vec::<Screen>::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(add_screen),
                LPARAM((&raw mut screens) as isize),
            );
        }
        screens
    }

    #[must_use]
    pub fn frame(window: isize) -> Option<WindowFrame> {
        let hwnd = hwnd(window);
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        Some(WindowFrame {
            rect: from_rect(rect),
            scale: if dpi == 0 { 1.0 } else { dpi as f32 / BASE_DPI },
            visible: unsafe { IsWindowVisible(hwnd) }.as_bool(),
        })
    }

    /// Moves the window without resizing or activating it. Its top left
    /// corner stays in place when its size changes, so `_size` doesn't matter.
    pub fn move_to(window: isize, at: Point, _size: (i32, i32)) {
        let _ = unsafe {
            SetWindowPos(
                hwnd(window),
                None,
                at.x,
                at.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }

    /// Moves and sizes the window without activating it.
    pub fn set_rect(window: isize, rect: Rect) {
        let _ = unsafe {
            SetWindowPos(
                hwnd(window),
                None,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }

    pub fn foreground(window: isize) {
        let _ = unsafe { SetForegroundWindow(hwnd(window)) };
    }
}

/// The cursor, in physical pixels.
#[must_use]
pub fn cursor() -> Point {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    Point {
        x: point.x,
        y: point.y,
    }
}

#[must_use]
pub fn double_click_time() -> Duration {
    Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }))
}

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut _)
}

unsafe extern "system" fn add_screen(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    screens: LPARAM,
) -> BOOL {
    // SAFETY: `screens` is the vector `NativePopup::screens` passes, alive for
    // the enumeration.
    let screens = unsafe { &mut *(screens.0 as *mut Vec<Screen>) };
    let mut info = MONITORINFO {
        cbSize: mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        let (mut dpi_x, mut dpi_y) = (0, 0);
        let scale =
            match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } {
                Ok(()) if dpi_x > 0 => dpi_x as f32 / BASE_DPI,
                _ => 1.0,
            };
        screens.push(Screen {
            bounds: from_rect(info.rcMonitor),
            work_area: from_rect(info.rcWork),
            scale,
        });
    }
    BOOL::from(true)
}
