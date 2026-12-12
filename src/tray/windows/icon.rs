use super::{appearance, runtime::TrayIcon, wide::nul_terminated};
use crate::tray::geometry::{Point, Rect};
use std::mem;
use windows::Win32::UI::Shell::{NIN_SELECT, NINF_KEY};
use windows::{
    Win32::{
        Foundation::{HWND, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{LIM_SMALL, LoadIconMetric},
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
                Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{DestroyIcon, HICON},
        },
    },
    core::{Error, PCWSTR, Result},
};

/// The icon resources, drawn for a light and a dark taskbar.
const ICON_LIGHT_TASKBAR: u16 = 101;
const ICON_DARK_TASKBAR: u16 = 102;

pub const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotifyCallback {
    pub event: u32,
    pub icon_id: u32,
}

#[must_use]
pub fn decode_notify_callback(lparam: isize) -> NotifyCallback {
    let value = lparam as u32;
    NotifyCallback {
        event: value & 0xffff,
        icon_id: value >> 16,
    }
}

pub struct NotifyIcon {
    data: NOTIFYICONDATAW,
    present: bool,
}

impl NotifyIcon {
    /// Prepares the icon without showing it; `TrayIcon::restore` adds it.
    #[must_use]
    pub fn new(hwnd: HWND, id: u32, callback_message: u32) -> Self {
        Self {
            data: make_data(hwnd, id, callback_message, HICON::default()),
            present: false,
        }
    }

    /// Loads the image for the taskbar's theme at the small-icon size for the
    /// current DPI, keeping the previous one if loading fails.
    fn load_image(&mut self) {
        let resource = if appearance::light_taskbar() {
            ICON_LIGHT_TASKBAR
        } else {
            ICON_DARK_TASKBAR
        };
        let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
            return;
        };
        // MAKEINTRESOURCE: the ID in place of a name.
        let name = PCWSTR(usize::from(resource) as *const u16);
        if let Ok(icon) = unsafe { LoadIconMetric(Some(module.into()), name, LIM_SMALL) } {
            self.destroy_image();
            self.data.hIcon = icon;
        }
    }

    fn destroy_image(&mut self) {
        let icon = std::mem::take(&mut self.data.hIcon);
        if !icon.is_invalid() {
            let _ = unsafe { DestroyIcon(icon) };
        }
    }
}

impl TrayIcon for NotifyIcon {
    fn restore(&mut self) -> std::result::Result<(), String> {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
        self.present = false;
        self.load_image();
        add_version_four(&mut self.data).map_err(|error| error.to_string())?;
        self.present = true;
        Ok(())
    }

    fn refresh(&mut self) {
        self.load_image();
        if self.present {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data);
            }
        }
    }

    fn rect(&self) -> Option<Rect> {
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.data.hWnd,
            uID: self.data.uID,
            ..Default::default()
        };
        let rect = unsafe { Shell_NotifyIconGetRect(&identifier) }.ok()?;
        Some(Rect {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        })
    }

    fn remove(&mut self) {
        if std::mem::take(&mut self.present) {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            }
        }
    }
}

impl Drop for NotifyIcon {
    fn drop(&mut self) {
        self.remove();
        self.destroy_image();
    }
}
fn make_data(hwnd: HWND, id: u32, callback_message: u32, icon: HICON) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: id,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: callback_message,
        hIcon: icon,
        ..Default::default()
    };
    let tip = nul_terminated("Monitor Automation");
    let length = tip.len().min(data.szTip.len());
    data.szTip[..length].copy_from_slice(&tip[..length]);
    data
}

fn add_version_four(data: &mut NOTIFYICONDATAW) -> Result<()> {
    if !unsafe { Shell_NotifyIconW(NIM_ADD, data) }.as_bool() {
        return Err(Error::from_thread());
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    if !unsafe { Shell_NotifyIconW(NIM_SETVERSION, data) }.as_bool() {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, data);
        }
        return Err(Error::from_thread());
    }
    Ok(())
}

/// The anchor point a version 4 callback carries in `wParam`, in physical
/// pixels.
#[must_use]
pub fn callback_point(value: WPARAM) -> Point {
    let value = value.0 as u32;
    Point {
        x: i32::from((value as u16) as i16),
        y: i32::from(((value >> 16) as u16) as i16),
    }
}
