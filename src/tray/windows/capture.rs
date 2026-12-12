//! Shortcut capture: a keyboard hook on the calling thread that takes every
//! key pressed in its windows, before the window or the system menu act on it.

use crate::tray::settings_model::CaptureInput;
use std::{
    cell::{Cell, RefCell},
    panic::{AssertUnwindSafe, catch_unwind},
};
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::{
            CallNextHookEx, HC_ACTION, HHOOK, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD,
        },
    },
};

type Sink = Box<dyn Fn(CaptureInput)>;

thread_local! {
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
    /// The modifiers whose presses the hook took, should taking a press keep
    /// it from the thread's key state.
    static HELD: Cell<Modifiers> = const { Cell::new(Modifiers::NONE) };
}

#[derive(Clone, Copy)]
struct Modifiers {
    control: bool,
    alt: bool,
    shift: bool,
    windows: bool,
}

impl Modifiers {
    const NONE: Self = Self {
        control: false,
        alt: false,
        shift: false,
        windows: false,
    };
}

/// A running capture; dropping it ends it.
pub struct KeyCapture {
    hook: HHOOK,
}

impl KeyCapture {
    /// Hands each key press to `sink` until the capture is dropped.
    pub fn start(sink: impl Fn(CaptureInput) + 'static) -> Result<Self, String> {
        SINK.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_some() {
                return Err("a shortcut capture is already running".to_owned());
            }
            *slot = Some(Box::new(sink));
            Ok(())
        })?;
        HELD.set(Modifiers::NONE);
        // SAFETY: a thread hook needs no module, and the procedure lives for
        // the whole program.
        let hook = unsafe {
            SetWindowsHookExW(WH_KEYBOARD, Some(keyboard_proc), None, GetCurrentThreadId())
        };
        hook.map(|hook| Self { hook }).map_err(|error| {
            SINK.with(|slot| slot.borrow_mut().take());
            format!("the keyboard couldn't be captured: {error}")
        })
    }
}

impl Drop for KeyCapture {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWindowsHookEx(self.hook) };
        SINK.with(|slot| slot.borrow_mut().take());
    }
}

// The keystroke flags in a keyboard hook's `lparam`.
const RELEASED: u32 = 1 << 31;
const REPEATED: u32 = 1 << 30;

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code != HC_ACTION as i32 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    // A panic must not unwind into the system.
    let _ = catch_unwind(AssertUnwindSafe(|| handle(wparam, lparam)));
    LRESULT(1)
}

fn handle(wparam: WPARAM, lparam: LPARAM) {
    let key = VIRTUAL_KEY(wparam.0 as u16);
    let flags = lparam.0 as u32;
    let pressed = flags & RELEASED == 0;
    let mut held = HELD.get();
    match key {
        VK_CONTROL => held.control = pressed,
        VK_MENU => held.alt = pressed,
        VK_SHIFT => held.shift = pressed,
        VK_LWIN | VK_RWIN => held.windows = pressed,
        _ => {}
    }
    HELD.set(held);
    if !pressed || flags & REPEATED != 0 {
        return;
    }
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
    let input = CaptureInput {
        virtual_key: u32::from(key.0),
        control: held.control || down(VK_CONTROL),
        alt: held.alt || down(VK_MENU),
        shift: held.shift || down(VK_SHIFT),
        windows: held.windows || down(VK_LWIN) || down(VK_RWIN),
    };
    SINK.with(|slot| {
        if let Some(sink) = slot.borrow().as_ref() {
            sink(input);
        }
    });
}
