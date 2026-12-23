//! One black window over every display.

use crate::tray::{geometry::Rect, windows::wide::nul_terminated};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GetForegroundWindow,
            GetSystemMetrics, HWND_TOPMOST, LWA_ALPHA, PostMessageW, RegisterClassW,
            SC_MONITORPOWER, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetCursor, SetForegroundWindow,
            SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowCursor, ShowWindow,
            WINDOW_EX_STYLE, WM_CLOSE, WM_KEYDOWN, WM_KEYUP, WM_SETCURSOR, WM_SYSCOMMAND,
            WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
    core::PCWSTR,
};

const CLASS: &str = "MonitorAutomationCover";
const STYLE: WINDOW_EX_STYLE =
    WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0);

/// What becomes of the keys and clicks while the cover shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// They go on to the programs.
    Passes,
    Stops,
}

#[derive(Default)]
pub struct Cover {
    shown: Option<Shown>,
}

struct Shown {
    window: HWND,
    area: Rect,
    alpha: u8,
    cursor_hidden: bool,
    /// The window in front before the cover took the keyboard, which gets it
    /// back. None while the input passes.
    before: Option<HWND>,
}

impl Cover {
    /// Covers the displays there are now, clear at 0 and black at 1.
    pub fn show(&mut self, opacity: f32, input: Input) {
        let area = every_display();
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        if self.shown.is_none() {
            self.shown = create(area);
        }
        let Some(shown) = &mut self.shown else {
            return;
        };
        if shown.area != area {
            shown.area = area;
            let _ = unsafe {
                SetWindowPos(
                    shown.window,
                    Some(HWND_TOPMOST),
                    area.left,
                    area.top,
                    area.width(),
                    area.height(),
                    SWP_NOACTIVATE,
                )
            };
        }
        if shown.alpha != alpha {
            shown.alpha = alpha;
            let _ =
                unsafe { SetLayeredWindowAttributes(shown.window, COLORREF(0), alpha, LWA_ALPHA) };
        }
        if input == Input::Stops && shown.before.is_none() {
            unsafe {
                shown.before = Some(GetForegroundWindow());
                SetWindowLongPtrW(shown.window, GWL_EXSTYLE, STYLE.0 as isize);
                // Takes the keyboard, which Windows allows once nobody has
                // used it for a while. When it doesn't, the key that wakes the
                // screen also reaches the window in front.
                let _ = SetForegroundWindow(shown.window);
            }
        }
        // The mouse may lie still, and then the window is never asked for
        // its cursor.
        if alpha == u8::MAX && !shown.cursor_hidden {
            shown.cursor_hidden = true;
            unsafe { ShowCursor(false) };
        }
    }

    pub fn hide(&mut self) {
        let Some(shown) = self.shown.take() else {
            return;
        };
        unsafe {
            if shown.cursor_hidden {
                ShowCursor(true);
            }
            // Only the window that has the keyboard may pass it on.
            if let Some(before) = shown.before
                && GetForegroundWindow() == shown.window
                && !before.is_invalid()
            {
                let _ = SetForegroundWindow(before);
            }
            let _ = DestroyWindow(shown.window);
        }
    }

    /// Asks through the cover, which is there whenever the displays turn off.
    pub fn turn_displays_off(&self) {
        const OFF: isize = 2;
        if let Some(shown) = &self.shown {
            let _ = unsafe {
                PostMessageW(
                    Some(shown.window),
                    WM_SYSCOMMAND,
                    WPARAM(SC_MONITORPOWER as usize),
                    LPARAM(OFF),
                )
            };
        }
    }
}

/// Lets the input through until it is to stop.
fn create(area: Rect) -> Option<Shown> {
    let class = nul_terminated(CLASS);
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None).ok()?.0);
        // Fails once the class is there, from the first cover on.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        });
        let window = CreateWindowExW(
            STYLE | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            area.left,
            area.top,
            area.width(),
            area.height(),
            None,
            None,
            Some(instance),
            None,
        )
        .ok()?;
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA);
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Some(Shown {
            window,
            area,
            alpha: 0,
            cursor_hidden: false,
            before: None,
        })
    }
}

fn every_display() -> Rect {
    let metric = |index| unsafe { GetSystemMetrics(index) };
    let (left, top) = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN));
    Rect {
        left,
        top,
        right: left + metric(SM_CXVIRTUALSCREEN),
        bottom: top + metric(SM_CYVIRTUALSCREEN),
    }
}

/// Shows no cursor, swallows the keys, and stays until it is destroyed.
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_SETCURSOR => {
            unsafe { SetCursor(None) };
            LRESULT(1)
        }
        WM_CLOSE | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => LRESULT(0),
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
