//! The programs that run, that show a window, that play sound, and the one
//! that fills a display.

use crate::{
    protection::{App, AppId},
    tray::windows::from_rect,
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        },
        Media::Audio::{
            AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2,
            IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
        },
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance},
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{
            Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
            WindowsAndMessaging::{
                EnumWindows, FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowRect,
                GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            },
        },
    },
    core::{BOOL, Interface, PCWSTR, PWSTR, w},
};

/// The desktop's own windows, which fill the display.
const DESKTOP: [&str; 2] = ["Progman", "WorkerW"];

/// A program is known by its file's name, in lower case.
fn program(name: &str) -> App {
    App {
        id: AppId::new(name.to_lowercase()),
        name: name.to_owned(),
    }
}

fn of_process(process: u32) -> Option<App> {
    let path = path(process)?;
    Some(program(Path::new(&path).file_name()?.to_str()?))
}

fn path(process: u32) -> Option<PathBuf> {
    let mut buffer = [0; 1024];
    let mut length = buffer.len() as u32;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
    }
    Some(String::from_utf16_lossy(&buffer[..length as usize]).into())
}

/// Every program that runs.
pub fn processes() -> Vec<App> {
    let mut found = BTreeSet::new();
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut next = unsafe { Process32FirstW(snapshot, &mut entry) };
    while next.is_ok() {
        let name = &entry.szExeFile;
        let length = name.iter().position(|unit| *unit == 0);
        found.insert(program(&String::from_utf16_lossy(
            &name[..length.unwrap_or(name.len())],
        )));
        next = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    let _ = unsafe { CloseHandle(snapshot) };
    found.into_iter().collect()
}

/// The program in front, when its window fills a display, and whether it is
/// a game: one that has the display to itself.
pub fn full_screen() -> Option<(App, bool)> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() || is_desktop(window) {
        return None;
    }
    let mut rect = RECT::default();
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetWindowRect(window, &mut rect).ok()?;
        let display = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(display, &mut monitor).ok().ok()?;
    }
    if from_rect(rect) != from_rect(monitor.rcMonitor) {
        return None;
    }
    let game = unsafe { SHQueryUserNotificationState() } == Ok(QUNS_RUNNING_D3D_FULL_SCREEN);
    Some((of_process(owner(window))?, game))
}

fn is_desktop(window: HWND) -> bool {
    DESKTOP.contains(&class(window).as_str())
}

fn class(window: HWND) -> String {
    let mut name = [0; 64];
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or_default()])
}

/// The process whose window it is. A Store app's lies in a frame that
/// belongs to Windows.
fn owner(window: HWND) -> u32 {
    let mut shown = window;
    if class(window) == "ApplicationFrameWindow"
        && let Ok(inner) = unsafe {
            FindWindowExW(
                Some(window),
                None,
                w!("Windows.UI.Core.CoreWindow"),
                PCWSTR::null(),
            )
        }
    {
        shown = inner;
    }
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(shown, Some(&mut process)) };
    process
}

/// The programs that play sound and have a window to watch.
pub fn playing() -> windows::core::Result<Vec<App>> {
    let sounding = sounding()?;
    let windows = running_apps();
    Ok(sounding
        .into_iter()
        .filter_map(of_process)
        .filter(|app| windows.contains(app))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

/// The processes with a sound stream open on any output. An output that
/// fails, as one being unplugged, hides only its own.
fn sounding() -> windows::core::Result<Vec<u32>> {
    let mut processes = Vec::new();
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let outputs = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for index in 0..outputs.GetCount()? {
            if let Ok(output) = outputs.Item(index) {
                let _ = add_sounding(&output, &mut processes);
            }
        }
    }
    Ok(processes)
}

fn add_sounding(output: &IMMDevice, processes: &mut Vec<u32>) -> windows::core::Result<()> {
    unsafe {
        let manager: IAudioSessionManager2 = output.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for index in 0..sessions.GetCount()? {
            let session = sessions
                .GetSession(index)
                .and_then(|session| session.cast::<IAudioSessionControl2>());
            if let Ok(session) = session
                && session.GetState() == Ok(AudioSessionStateActive)
                && let Ok(process) = session.GetProcessId()
            {
                processes.push(process);
            }
        }
    }
    Ok(())
}

/// The programs with a window that can be seen, by name.
#[must_use]
pub fn running_apps() -> Vec<App> {
    unsafe extern "system" fn add(window: HWND, processes: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` passes on the set it was given below.
        let processes = unsafe { &mut *(processes.0 as *mut BTreeSet<u32>) };
        if is_shown(window) {
            processes.insert(owner(window));
        }
        true.into()
    }

    let mut processes = BTreeSet::<u32>::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut processes as isize)) };
    let mut apps = processes
        .into_iter()
        .filter(|process| *process != std::process::id())
        .filter_map(of_process)
        .collect::<Vec<_>>();
    apps.sort();
    apps.dedup();
    apps
}

fn is_shown(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    unsafe {
        // Windows of other desktops and of suspended apps are cloaked.
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        cloaked == 0
            && IsWindowVisible(window).as_bool()
            && !IsIconic(window).as_bool()
            && GetWindowTextLengthW(window) > 0
    }
}
