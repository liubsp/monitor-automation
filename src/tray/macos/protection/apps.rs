//! Which app a process belongs to, and which fill a display.

use super::{
    assertions::{number, text, value},
    private_function,
};
use crate::{
    protection::{App, AppId},
    tray::{
        geometry::Rect,
        macos::{from_ns_rect, main_thread, primary_height},
    },
};
use objc2::rc::Retained;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSScreen, NSWorkspace};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSFileManager, NSNumber, NSString};
use std::{
    collections::BTreeSet,
    ffi::c_void,
    path::{Path, PathBuf},
    ptr::NonNull,
};

/// The size of the buffer `proc_pidpath` wants.
const PATH_LENGTH: usize = 4096;

unsafe extern "C" {
    fn proc_pidpath(process: i32, buffer: *mut c_void, size: u32) -> i32;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(options: u32, relative_to: u32) -> *mut NSArray;
}

/// The app that `process` is or works for, or the command-line tool.
#[must_use]
pub fn of_process(process: i32) -> Option<App> {
    let path = path(process)?;
    // WebKit plays an app's videos in processes of its own.
    if path
        .components()
        .any(|part| part.as_os_str() == "WebKit.framework")
    {
        let app = responsible(process).filter(|app| *app != process)?;
        return of_path(app, &self::path(app)?);
    }
    of_path(process, &path)
}

fn of_path(process: i32, path: &Path) -> Option<App> {
    if let Some(app) = running(process)
        && app.activationPolicy() != NSApplicationActivationPolicy::Prohibited
        && let Some(app) = named(&app)
    {
        return Some(app);
    }
    if let Some(bundle) = bundle(path)
        && let Some(id) = bundle.bundleIdentifier()
    {
        let name = NSFileManager::defaultManager().displayNameAtPath(&bundle.bundlePath());
        return Some(App {
            id: AppId::new(id.to_string()),
            name: name.to_string().trim_end_matches(".app").to_owned(),
        });
    }
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some(App {
        id: AppId::new(name.clone()),
        name,
    })
}

/// The app bundle that `path` lies in: the outermost, as a helper is an app
/// inside its app.
fn bundle(path: &Path) -> Option<Retained<NSBundle>> {
    let bundle = path
        .ancestors()
        .filter(|part| part.extension().is_some_and(|extension| extension == "app"))
        .last()?;
    NSBundle::bundleWithPath(&NSString::from_str(bundle.to_str()?))
}

fn running(process: i32) -> Option<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(process)
}

fn named(app: &NSRunningApplication) -> Option<App> {
    Some(App {
        id: AppId::new(app.bundleIdentifier()?.to_string()),
        name: app.localizedName()?.to_string(),
    })
}

fn path(process: i32) -> Option<PathBuf> {
    let mut buffer = [0_u8; PATH_LENGTH];
    // SAFETY: the buffer is as large as said, and holds a path of the length
    // returned.
    let length = unsafe { proc_pidpath(process, buffer.as_mut_ptr().cast(), PATH_LENGTH as u32) };
    let path = buffer.get(..usize::try_from(length).ok()?)?;
    (!path.is_empty()).then(|| PathBuf::from(String::from_utf8_lossy(path).into_owned()))
}

/// The process that macOS holds responsible for `process`, as for its
/// privacy prompts. The call is private, so it may be missing.
fn responsible(process: i32) -> Option<i32> {
    let function = private_function(c"responsibility_get_pid_responsible_for_pid")?;
    // SAFETY: the function, where there is one, has this signature.
    let responsible = unsafe {
        std::mem::transmute::<NonNull<c_void>, unsafe extern "C" fn(i32) -> i32>(function)(process)
    };
    (responsible > 0).then_some(responsible)
}

/// Whether the app says it is a game.
#[must_use]
pub fn is_game(process: i32) -> bool {
    let Some(info) = path(process)
        .and_then(|path| bundle(&path))
        .and_then(|bundle| bundle.infoDictionary())
    else {
        return false;
    };
    // SAFETY: a dictionary with string keys is one of any objects.
    let info = unsafe { Retained::cast_unchecked::<NSDictionary>(info) };
    text(&info, "LSApplicationCategoryType").is_some_and(|category| category.contains("games"))
        || ["LSSupportsGameMode", "GCSupportsGameMode"]
            .iter()
            .any(|key| number(&info, key).is_some_and(|supported| supported != 0))
}

/// The processes with a window that fills a display.
#[must_use]
pub fn full_screen_processes() -> BTreeSet<i32> {
    /// Those on screen, without the desktop.
    const SHOWN: u32 = 1 | 1 << 4;
    // SAFETY: the call returns null or an array this owns.
    let Some(windows) = (unsafe { Retained::from_raw(CGWindowListCopyWindowInfo(SHOWN, 0)) })
    else {
        return BTreeSet::new();
    };
    let areas = full_screen_areas();
    windows
        .iter()
        .filter_map(|window| window.downcast::<NSDictionary>().ok())
        .filter(|window| window_rect(window).is_some_and(|rect| areas.contains(&rect)))
        .filter_map(|window| number(&window, "kCGWindowOwnerPID"))
        .collect()
}

/// Where full-screen windows lie: over a whole display, or below its camera
/// housing.
fn full_screen_areas() -> Vec<Rect> {
    let height = primary_height();
    NSScreen::screens(main_thread())
        .iter()
        .flat_map(|screen| {
            let bounds = from_ns_rect(screen.frame(), height);
            let housing = screen.safeAreaInsets().top.round() as i32;
            let below = Rect {
                top: bounds.top + housing,
                ..bounds
            };
            [bounds, below]
        })
        .collect()
}

fn window_rect(window: &NSDictionary) -> Option<Rect> {
    let bounds = value(window, "kCGWindowBounds")?
        .downcast::<NSDictionary>()
        .ok()?;
    let side = |key: &str| {
        let value = value(&bounds, key)?;
        Some(value.downcast_ref::<NSNumber>()?.doubleValue().round() as i32)
    };
    let (left, top) = (side("X")?, side("Y")?);
    Some(Rect {
        left,
        top,
        right: left + side("Width")?,
        bottom: top + side("Height")?,
    })
}

/// The apps with windows, for Settings to offer, by name.
#[must_use]
pub fn running_apps() -> Vec<App> {
    let mut apps = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter_map(|app| named(&app))
        .collect::<Vec<_>>();
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    apps
}
