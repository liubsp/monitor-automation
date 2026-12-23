//! Global shortcuts through Carbon, which needs no permission from the user.

use super::keymap;
use crate::{
    shortcut::Shortcut,
    tray::{
        hotkeys::HotkeyApi,
        runtime::{EventQueue, NativeEvent, guarded},
    },
};
use std::{collections::BTreeMap, ffi::c_void, ptr};

const SUCCESS: i32 = 0;
/// `eventNotHandledErr`, which passes the event on.
const NOT_HANDLED: i32 = -9874;

const fn code(text: [u8; 4]) -> u32 {
    u32::from_be_bytes(text)
}

/// Marks this app's shortcuts among an application's.
const SIGNATURE: u32 = code(*b"MnAu");
const KEYBOARD_CLASS: u32 = code(*b"keyb");
const HOTKEY_PRESSED: u32 = 5;
const DIRECT_OBJECT: u32 = code(*b"----");
const TYPE_HOTKEY_ID: u32 = code(*b"hkid");
/// Fails when another program holds the shortcut, as on Windows.
const EXCLUSIVE: u32 = 1;

const COMMAND: u32 = 1 << 8;
const SHIFT: u32 = 1 << 9;
const OPTION: u32 = 1 << 11;
const CONTROL: u32 = 1 << 12;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct HotkeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        count: usize,
        types: *const EventType,
        data: *mut c_void,
        installed: *mut *mut c_void,
    ) -> i32;
    fn RemoveEventHandler(handler: *mut c_void) -> i32;
    fn RegisterEventHotKey(
        key: u32,
        modifiers: u32,
        id: HotkeyId,
        target: *mut c_void,
        options: u32,
        hotkey: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(hotkey: *mut c_void) -> i32;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        wanted: u32,
        actual: *mut u32,
        size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> i32;
}

/// Registers shortcuts and queues an event for each press.
// shortcut: a registered letter keeps the key it had when it was registered,
// so after a change of keyboard layout it follows only once Settings saves or
// the app restarts. It matters to people who switch between Latin layouts.
pub struct MacHotkeyApi {
    registered: BTreeMap<i32, *mut c_void>,
    handler: *mut c_void,
    /// What the handler reads; it moves only with its box.
    queue: *mut EventQueue,
}

impl MacHotkeyApi {
    pub fn new(queue: EventQueue) -> Result<Self, String> {
        let queue = Box::into_raw(Box::new(queue));
        let mut handler = ptr::null_mut();
        let pressed = EventType {
            class: KEYBOARD_CLASS,
            kind: HOTKEY_PRESSED,
        };
        // SAFETY: the queue outlives the handler: `drop` removes the handler
        // first.
        let status = unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                on_hotkey,
                1,
                &pressed,
                queue.cast(),
                &mut handler,
            )
        };
        let api = Self {
            registered: BTreeMap::new(),
            handler,
            queue,
        };
        if status == SUCCESS {
            Ok(api)
        } else {
            Err(format!("failed to listen for shortcuts: status {status}"))
        }
    }
}

impl HotkeyApi for MacHotkeyApi {
    fn register(&mut self, id: i32, shortcut: Shortcut) -> Result<(), String> {
        let key = keymap::key_code(shortcut)
            .ok_or_else(|| format!("no Mac keyboard has the key of {shortcut}"))?;
        let mut hotkey = ptr::null_mut();
        // SAFETY: the call writes the reference `unregister` releases.
        let status = unsafe {
            RegisterEventHotKey(
                u32::from(key),
                modifiers(shortcut),
                HotkeyId {
                    signature: SIGNATURE,
                    id: id as u32,
                },
                GetApplicationEventTarget(),
                EXCLUSIVE,
                &mut hotkey,
            )
        };
        if status != SUCCESS {
            return Err(format!(
                "failed to register global shortcut: status {status}"
            ));
        }
        self.registered.insert(id, hotkey);
        Ok(())
    }

    fn unregister(&mut self, id: i32) {
        if let Some(hotkey) = self.registered.remove(&id) {
            // SAFETY: the reference is registered and used once.
            unsafe { UnregisterEventHotKey(hotkey) };
        }
    }
}

impl Drop for MacHotkeyApi {
    fn drop(&mut self) {
        for id in self.registered.keys().copied().collect::<Vec<_>>() {
            self.unregister(id);
        }
        // SAFETY: once the handler is gone, nothing reads the queue.
        unsafe {
            if !self.handler.is_null() {
                RemoveEventHandler(self.handler);
            }
            drop(Box::from_raw(self.queue));
        }
    }
}

fn modifiers(shortcut: Shortcut) -> u32 {
    [
        (shortcut.has_control(), CONTROL),
        (shortcut.has_alt(), OPTION),
        (shortcut.has_shift(), SHIFT),
        (shortcut.has_windows(), COMMAND),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(0, |bits, (_, bit)| bits | bit)
}

unsafe extern "C" fn on_hotkey(_: *mut c_void, event: *mut c_void, data: *mut c_void) -> i32 {
    // SAFETY: `data` is the queue `MacHotkeyApi::new` passed, alive while the
    // handler is installed. Both run on the main thread.
    let queue = unsafe { (*data.cast::<EventQueue>()).clone() };
    guarded(&queue, NOT_HANDLED, || {
        let mut pressed = HotkeyId::default();
        // SAFETY: the buffer has the size and type asked for.
        let status = unsafe {
            GetEventParameter(
                event,
                DIRECT_OBJECT,
                TYPE_HOTKEY_ID,
                ptr::null_mut(),
                size_of::<HotkeyId>(),
                ptr::null_mut(),
                ptr::from_mut(&mut pressed).cast(),
            )
        };
        if status != SUCCESS || pressed.signature != SIGNATURE {
            return Ok(NOT_HANDLED);
        }
        queue.push(NativeEvent::Hotkey(pressed.id as usize));
        Ok(SUCCESS)
    })
}
