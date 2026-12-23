//! Global shortcut registrations and what each is bound to, over the system
//! calls behind [`HotkeyApi`].

use crate::{
    shortcut::Shortcut,
    tray::{
        runtime::HotkeyBindings,
        settings_controller::{HotkeyRegistrar, ShortcutBinding},
    },
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const FIRST_NATIVE_ID: i32 = 1;
const LAST_NATIVE_ID: i32 = 0xbfff;

/// The system calls that register global shortcuts.
pub trait HotkeyApi {
    fn register(&mut self, id: i32, shortcut: Shortcut) -> Result<(), String>;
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
}

impl<Api> HotkeyBindings for HotkeyRegistrarHandle<Api>
where
    Api: HotkeyApi,
{
    fn binding(&self, native_id: usize) -> Option<ShortcutBinding> {
        i32::try_from(native_id)
            .ok()
            .and_then(|id| self.shared.borrow().bindings.get(&id).cloned())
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
        shared.api.register(id, binding.shortcut)?;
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
    // shortcut: native IDs are never reused, so registering fails after
    // 0xBFFF registrations in one run; each save registers every shortcut
    // again. Reusing freed IDs would matter only for a very long-lived run
    // with thousands of saves.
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
