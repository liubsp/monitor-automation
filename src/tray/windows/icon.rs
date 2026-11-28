use super::wide::nul_terminated;
use std::mem;
use windows::Win32::UI::{
    Shell::{NIN_SELECT, NINF_KEY},
    WindowsAndMessaging::{WM_CONTEXTMENU, WM_LBUTTONUP, WM_RBUTTONUP},
};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT, WPARAM},
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
                NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
                Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{HICON, IDI_APPLICATION, LoadIconW},
        },
    },
    core::{Error, Result},
};

pub const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyAction {
    OpenPopup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationAnchor {
    CallbackCoordinates,
    IconRect,
}

impl ActivationAnchor {
    #[must_use]
    pub fn for_event(event: u32) -> Self {
        if event == NIN_KEYSELECT {
            Self::IconRect
        } else {
            Self::CallbackCoordinates
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotifyCallback {
    pub event: u32,
    pub icon_id: u32,
}

#[must_use]
pub fn notify_action(event: u32) -> Option<NotifyAction> {
    matches!(
        event,
        WM_LBUTTONUP | WM_RBUTTONUP | NIN_SELECT | NIN_KEYSELECT | WM_CONTEXTMENU
    )
    .then_some(NotifyAction::OpenPopup)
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
    pub fn add(hwnd: HWND, id: u32, callback_message: u32) -> Result<Self> {
        let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }?;
        let mut data = make_data(hwnd, id, callback_message, icon);
        add_version_four(&mut data)?;
        Ok(Self {
            data,
            present: true,
        })
    }

    pub fn restore(&mut self) -> Result<()> {
        self.present = false;
        add_version_four(&mut self.data)?;
        self.present = true;
        Ok(())
    }

    pub fn activation_point(&self, event: u32, callback: WPARAM) -> Result<POINT> {
        match ActivationAnchor::for_event(event) {
            ActivationAnchor::CallbackCoordinates => Ok(callback_point(callback)),
            ActivationAnchor::IconRect => {
                let identifier = NOTIFYICONIDENTIFIER {
                    cbSize: mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
                    hWnd: self.data.hWnd,
                    uID: self.data.uID,
                    ..Default::default()
                };
                let rect = unsafe { Shell_NotifyIconGetRect(&identifier) }?;
                Ok(center(rect))
            }
        }
    }
}

impl Drop for NotifyIcon {
    fn drop(&mut self) {
        if self.present {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            }
        }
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

fn callback_point(value: WPARAM) -> POINT {
    let value = value.0 as u32;
    POINT {
        x: i32::from((value as u16) as i16),
        y: i32::from(((value >> 16) as u16) as i16),
    }
}

fn center(rect: RECT) -> POINT {
    POINT {
        x: rect.left + (rect.right - rect.left) / 2,
        y: rect.top + (rect.bottom - rect.top) / 2,
    }
}
