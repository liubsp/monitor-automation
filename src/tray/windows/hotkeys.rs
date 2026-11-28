use crate::{
    config::Config,
    shortcut::{Shortcut, ShortcutKey},
    tray::{
        settings::{HotkeyRegistrar, ShortcutBinding, ShortcutRegistration, replace_registrations},
        state::PopupState,
        worker::WorkerCommand,
    },
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
use windows::Win32::{
    Foundation::{HWND, WPARAM},
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
        UnregisterHotKey,
    },
};

const FIRST_NATIVE_ID: i32 = 1;
const LAST_NATIVE_ID: i32 = 0xbfff;

pub trait HotkeyApi {
    fn register(&mut self, id: i32, modifiers: HOT_KEY_MODIFIERS, key: u32) -> Result<(), String>;
    fn unregister(&mut self, id: i32);
}

pub struct HotkeyRegistrarHandle<Api>
where
    Api: HotkeyApi,
{
    shared: Rc<RefCell<HotkeyState<Api>>>,
}

impl<Api> Clone for HotkeyRegistrarHandle<Api>
where
    Api: HotkeyApi,
{
    fn clone(&self) -> Self {
        Self {
            shared: Rc::clone(&self.shared),
        }
    }
}

impl<Api> HotkeyRegistrarHandle<Api>
where
    Api: HotkeyApi,
{
    #[must_use]
    pub fn new(api: Api) -> Self {
        Self {
            shared: Rc::new(RefCell::new(HotkeyState {
                api,
                next_id: FIRST_NATIVE_ID,
                bindings: BTreeMap::new(),
            })),
        }
    }

    #[must_use]
    pub fn binding_for_message(&self, wparam: WPARAM) -> Option<ShortcutBinding> {
        i32::try_from(wparam.0)
            .ok()
            .and_then(|id| self.shared.borrow().bindings.get(&id).cloned())
    }

    pub fn replace_config(&mut self, config: &Config) -> Vec<ShortcutRegistration> {
        replace_registrations(self, config)
    }
}

impl<Api> HotkeyRegistrar for HotkeyRegistrarHandle<Api>
where
    Api: HotkeyApi,
{
    fn clear(&mut self) {
        self.shared.borrow_mut().clear();
    }

    fn register(&mut self, binding: &ShortcutBinding) -> Result<(), String> {
        let mut shared = self.shared.borrow_mut();
        let id = shared.allocate_id()?;
        let (modifiers, key) = registration_parameters(binding.shortcut);
        shared.api.register(id, modifiers, key)?;
        shared.bindings.insert(id, binding.clone());
        Ok(())
    }
}

struct HotkeyState<Api>
where
    Api: HotkeyApi,
{
    api: Api,
    next_id: i32,
    bindings: BTreeMap<i32, ShortcutBinding>,
}

impl<Api> HotkeyState<Api>
where
    Api: HotkeyApi,
{
    fn allocate_id(&mut self) -> Result<i32, String> {
        if self.next_id > LAST_NATIVE_ID {
            return Err("no native hotkey IDs remain available".to_owned());
        }
        let id = self.next_id;
        self.next_id += 1;
        Ok(id)
    }

    fn clear(&mut self) {
        for id in std::mem::take(&mut self.bindings).into_keys() {
            self.api.unregister(id);
        }
    }
}

impl<Api> Drop for HotkeyState<Api>
where
    Api: HotkeyApi,
{
    fn drop(&mut self) {
        self.clear();
    }
}

pub struct WindowsHotkeyApi {
    hwnd: HWND,
}

impl WindowsHotkeyApi {
    #[must_use]
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd }
    }
}

impl HotkeyApi for WindowsHotkeyApi {
    fn register(&mut self, id: i32, modifiers: HOT_KEY_MODIFIERS, key: u32) -> Result<(), String> {
        unsafe { RegisterHotKey(Some(self.hwnd), id, modifiers, key) }
            .map_err(|error| format!("failed to register global shortcut: {error}"))
    }

    fn unregister(&mut self, id: i32) {
        let _ = unsafe { UnregisterHotKey(Some(self.hwnd), id) };
    }
}

pub fn dispatch_hotkey<Api>(
    popup: &mut PopupState,
    hotkeys: &HotkeyRegistrarHandle<Api>,
    wparam: WPARAM,
) -> Option<WorkerCommand>
where
    Api: HotkeyApi,
{
    let binding = hotkeys.binding_for_message(wparam)?;
    Some(popup.request_set(binding.monitor_id, binding.input))
}

fn registration_parameters(shortcut: Shortcut) -> (HOT_KEY_MODIFIERS, u32) {
    let mut modifiers = MOD_NOREPEAT;
    if shortcut.has_control() {
        modifiers |= MOD_CONTROL;
    }
    if shortcut.has_alt() {
        modifiers |= MOD_ALT;
    }
    if shortcut.has_shift() {
        modifiers |= MOD_SHIFT;
    }
    if shortcut.has_windows() {
        modifiers |= MOD_WIN;
    }

    let key = match shortcut.key() {
        ShortcutKey::Letter(letter) | ShortcutKey::Digit(letter) => u32::from(letter),
        ShortcutKey::Function(number) => 0x70 + u32::from(number - 1),
    };
    (modifiers, key)
}
