//! Black windows over the displays, one each.

use crate::{
    backend::windows::wide_string,
    protection::guard::Shade,
    tray::{
        geometry::Rect,
        windows::{from_rect, wide::nul_terminated},
    },
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            BLACK_BRUSH, EnumDisplayMonitors, GetMonitorInfoW, GetStockObject, HBRUSH, HDC,
            HMONITOR, MONITORINFOEXW,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GetForegroundWindow,
            LWA_ALPHA, MA_NOACTIVATE, PostMessageW, RegisterClassW, SC_MONITORPOWER,
            SW_SHOWNOACTIVATE, SetCursor, SetForegroundWindow, SetLayeredWindowAttributes,
            SetWindowLongPtrW, ShowCursor, ShowWindow, WINDOW_EX_STYLE, WM_CLOSE, WM_KEYDOWN,
            WM_KEYUP, WM_MOUSEACTIVATE, WM_SETCURSOR, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP,
            WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
            WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
    core::{BOOL, PCWSTR},
};

const CLASS: &str = "MonitorAutomationCover";
const STYLE: WINDOW_EX_STYLE =
    WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0);
const PASSES_INPUT: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0);

/// A display in use.
#[derive(Clone, PartialEq, Eq)]
pub struct Display {
    /// What [`Connection`](crate::monitor::Connection) calls its source.
    pub source: String,
    area: Rect,
}

pub fn displays() -> Vec<Display> {
    let mut displays = Vec::<Display>::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(add_display),
            LPARAM((&raw mut displays) as isize),
        );
    }
    displays
}

unsafe extern "system" fn add_display(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    displays: LPARAM,
) -> BOOL {
    // SAFETY: `displays` is the vector the function above passes, alive for
    // the enumeration.
    let displays = unsafe { &mut *(displays.0 as *mut Vec<Display>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.as_bool() {
        displays.push(Display {
            source: wide_string(&info.szDevice),
            area: from_rect(info.monitorInfo.rcMonitor),
        });
    }
    BOOL::from(true)
}

#[derive(Default)]
pub struct Cover {
    windows: Vec<Shown>,
    /// The window in front before the cover took the keyboard, which gets it
    /// back.
    before: Option<HWND>,
    /// The cover that has the keyboard.
    keyboard: Option<HWND>,
    cursor_hidden: bool,
}

struct Shown {
    display: Display,
    window: HWND,
    alpha: u8,
    /// It takes the clicks.
    black: bool,
}

impl Cover {
    /// Darkens these displays and uncovers the others. The keys stop here
    /// with `keyboard`.
    pub fn show(&mut self, shades: &[Shade], keyboard: bool) {
        let mut old = std::mem::take(&mut self.windows);
        for display in displays() {
            let Some(shade) = shades.iter().find(|it| it.display == display.source) else {
                continue;
            };
            let shown = match old.iter().position(|it| it.display == display) {
                Some(index) => Some(old.swap_remove(index)),
                None => create(display),
            };
            if let Some(mut shown) = shown {
                shown.darken(shade);
                self.windows.push(shown);
            }
        }
        if keyboard
            && !self
                .windows
                .iter()
                .any(|it| Some(it.window) == self.keyboard)
            && let Some(shown) = self.windows.first()
        {
            unsafe {
                self.before.get_or_insert_with(|| GetForegroundWindow());
                self.keyboard = Some(shown.window);
                // Takes the keyboard, which Windows allows once nobody has
                // used it for a while. When it doesn't, the key that wakes the
                // screen also reaches the window in front.
                let _ = SetForegroundWindow(shown.window);
            }
        }
        if !keyboard {
            self.give_keyboard_back(&old);
        }
        // Only now, since a window that closes may pass the keyboard on to
        // any other.
        for shown in old {
            let _ = unsafe { DestroyWindow(shown.window) };
        }
        // The mouse may lie still, and then the window is never asked for
        // its cursor.
        let hide = shades.iter().any(|it| it.black && it.opacity >= 1.0);
        if hide != self.cursor_hidden {
            self.cursor_hidden = hide;
            unsafe { ShowCursor(!hide) };
        }
    }

    /// Only the window that has the keyboard may pass it on. It may be among
    /// the `old` ones, about to go.
    fn give_keyboard_back(&mut self, old: &[Shown]) {
        self.keyboard = None;
        let Some(before) = self.before.take().filter(|before| !before.is_invalid()) else {
            return;
        };
        unsafe {
            let front = GetForegroundWindow();
            if old.iter().chain(&self.windows).any(|it| it.window == front) {
                let _ = SetForegroundWindow(before);
            }
        }
    }

    /// Asks through the cover, which is there whenever the displays turn off.
    pub fn turn_displays_off(&self) {
        const OFF: isize = 2;
        if let Some(shown) = self.windows.first() {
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

impl Shown {
    fn darken(&mut self, shade: &Shade) {
        let alpha = (shade.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        if self.alpha != alpha {
            self.alpha = alpha;
            let _ =
                unsafe { SetLayeredWindowAttributes(self.window, COLORREF(0), alpha, LWA_ALPHA) };
        }
        if self.black != shade.black {
            self.black = shade.black;
            let style = if shade.black {
                STYLE
            } else {
                STYLE | PASSES_INPUT
            };
            unsafe { SetWindowLongPtrW(self.window, GWL_EXSTYLE, style.0 as isize) };
        }
    }
}

/// Lets the input through until it is to stop.
fn create(display: Display) -> Option<Shown> {
    let class = nul_terminated(CLASS);
    let area = display.area;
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
            STYLE | PASSES_INPUT,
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
            display,
            window,
            alpha: 0,
            black: false,
        })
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
        // A click stops here, but the program in use on another display keeps
        // the keyboard.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => LRESULT(0),
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
