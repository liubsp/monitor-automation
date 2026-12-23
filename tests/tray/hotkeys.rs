use crate::support::{DISPLAYPORT, HDMI_1, HDMI_2, binding, configured, registration, usb_c};
use monitor_automation::{
    shortcut::Shortcut,
    tray::{
        hotkeys::{HotkeyApi, HotkeyRegistrarHandle},
        runtime::HotkeyBindings,
        settings_controller::{
            HotkeyRegistrar, RegistrationState, ShortcutRegistration, replace_registrations,
        },
    },
};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

#[cfg(windows)]
mod windows;

#[test]
fn replacing_registrations_retains_successes_and_reports_each_os_conflict() {
    let (mut registrar, runtime_handle, api) = hotkeys();
    let old = binding(DISPLAYPORT, "Ctrl+Alt+9");
    registrar.register(&old).unwrap();
    let old_id = api.borrow().registrations[0].id;
    api.borrow_mut()
        .conflicts
        .extend([shortcut("Ctrl+Alt+2"), shortcut("Ctrl+Alt+3")]);
    let config = configured(
        "ONE",
        None,
        &[
            (usb_c(), "Ctrl+Alt+1"),
            (HDMI_1, "Ctrl+Alt+2"),
            (HDMI_2, "Ctrl+Alt+3"),
        ],
    );

    let results = replace_registrations(&mut registrar, &config);

    assert_eq!(
        results,
        vec![
            registration(
                HDMI_1,
                "Ctrl+Alt+2",
                RegistrationState::Failed("synthetic operating-system conflict".to_owned())
            ),
            registration(
                HDMI_2,
                "Ctrl+Alt+3",
                RegistrationState::Failed("synthetic operating-system conflict".to_owned())
            ),
            registration(usb_c(), "Ctrl+Alt+1", RegistrationState::Active),
        ]
    );
    assert!(api.borrow().unregistrations.contains(&old_id));

    let successful_call = api
        .borrow()
        .registrations
        .iter()
        .copied()
        .find(|call| call.shortcut == shortcut("Ctrl+Alt+1"))
        .unwrap();
    assert_eq!(
        runtime_handle.binding(successful_call.id as usize),
        Some(binding(usb_c(), "Ctrl+Alt+1"))
    );
    let api = api.borrow();
    for failed_call in api
        .registrations
        .iter()
        .filter(|call| api.conflicts.contains(&call.shortcut))
    {
        assert_eq!(runtime_handle.binding(failed_call.id as usize), None);
    }
}

#[test]
fn replacing_registrations_never_reassigns_an_old_native_id() {
    let (mut registrar, runtime_handle, api) = hotkeys();
    let old = binding(usb_c(), "Ctrl+Alt+1");
    registrar.register(&old).unwrap();
    let old_id = api.borrow().registrations[0].id;

    let replacement = binding(HDMI_1, "Ctrl+Alt+2");
    let results = replace_registrations(
        &mut registrar,
        &configured("ONE", None, &[(HDMI_1, "Ctrl+Alt+2")]),
    );
    let new_id = api.borrow().registrations[1].id;

    assert_eq!(
        results,
        vec![ShortcutRegistration {
            binding: replacement.clone(),
            state: RegistrationState::Active,
        }]
    );
    assert_ne!(new_id, old_id);
    assert_eq!(runtime_handle.binding(old_id as usize), None);
    assert_eq!(runtime_handle.binding(new_id as usize), Some(replacement));
}

#[test]
fn exhausted_native_ids_remain_exhausted_after_clear() {
    let (mut registrar, _runtime_handle, _api) = hotkeys();
    let target = binding(usb_c(), "Ctrl+Alt+1");
    for _ in 1..=0xbfff {
        registrar.register(&target).expect("native ID available");
    }
    registrar.clear();

    let error = registrar
        .register(&target)
        .expect_err("native IDs must not wrap or restart");

    assert_eq!(error, "no native hotkey IDs remain available");
}

#[derive(Clone, Copy)]
struct RegistrationCall {
    id: i32,
    shortcut: Shortcut,
}

#[derive(Default)]
struct FakeApiState {
    registrations: Vec<RegistrationCall>,
    unregistrations: Vec<i32>,
    conflicts: BTreeSet<Shortcut>,
}

struct FakeApi {
    state: Rc<RefCell<FakeApiState>>,
}

impl HotkeyApi for FakeApi {
    fn register(&mut self, id: i32, shortcut: Shortcut) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        state.registrations.push(RegistrationCall { id, shortcut });
        if state.conflicts.contains(&shortcut) {
            Err("synthetic operating-system conflict".to_owned())
        } else {
            Ok(())
        }
    }

    fn unregister(&mut self, id: i32) {
        self.state.borrow_mut().unregistrations.push(id);
    }
}

fn shortcut(text: &str) -> Shortcut {
    text.parse().expect("a valid shortcut")
}

fn hotkeys() -> (
    HotkeyRegistrarHandle<FakeApi>,
    HotkeyRegistrarHandle<FakeApi>,
    Rc<RefCell<FakeApiState>>,
) {
    let api = Rc::new(RefCell::new(FakeApiState::default()));
    let registrar = HotkeyRegistrarHandle::new(FakeApi {
        state: Rc::clone(&api),
    });
    (registrar.clone(), registrar, api)
}
