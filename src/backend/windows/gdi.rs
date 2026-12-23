//! The parts of the desktop that Windows shows on displays.

use windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
    },
    core::{BOOL, Result},
};

pub(crate) fn monitors() -> Result<Vec<HMONITOR>> {
    unsafe extern "system" fn add(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        monitors: LPARAM,
    ) -> BOOL {
        // SAFETY: it is the vector below, which outlives the enumeration.
        let monitors = unsafe { &mut *(monitors.0 as *mut Vec<HMONITOR>) };
        monitors.push(monitor);
        true.into()
    }

    let mut monitors = Vec::<HMONITOR>::new();
    let data = LPARAM((&raw mut monitors) as isize);
    unsafe { EnumDisplayMonitors(None, None, Some(add), data) }.ok()?;
    Ok(monitors)
}

/// The monitor's place, its work area, and the name of its source.
pub(crate) fn info(monitor: HMONITOR) -> Result<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.ok()?;
    Ok(info)
}
