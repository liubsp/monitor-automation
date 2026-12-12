use crate::support::{DISPLAYPORT, HDMI_1, HDMI_2, binding, configured, registration, usb_c};
use monitor_automation::tray::{
    settings_controller::{
        HotkeyRegistrar, RegistrationState, ShortcutRegistration, replace_registrations,
    },
    windows::{
        hotkeys::{HotkeyApi, HotkeyRegistrarHandle},
        runtime::HotkeyBindings,
    },
};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
#[test]
fn registration_includes_no_repeat_and_runtime_clone_resolves_the_stable_target() {
    let (mut settings_handle, runtime_handle, api) = hotkeys();
    let binding = binding(usb_c(), "Ctrl+Alt+1");

    settings_handle
        .register(&binding)
        .expect("register synthetic shortcut");

    let call = api.borrow().registrations[0];
    assert_eq!(call.modifiers, (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT).0);
    assert_eq!(call.key, u32::from(b'1'));
    assert_eq!(runtime_handle.binding(call.id as usize), Some(binding));
}

#[test]
fn registration_maps_every_supported_modifier_and_key_family() {
    let (mut registrar, _runtime_handle, api) = hotkeys();

    registrar.register(&binding(usb_c(), "Alt+A")).unwrap();
    registrar
        .register(&binding(HDMI_1, "Ctrl+Shift+Win+F24"))
        .unwrap();

    let calls = &api.borrow().registrations;
    assert_eq!(calls[0].modifiers, (MOD_ALT | MOD_NOREPEAT).0);
    assert_eq!(calls[0].key, u32::from(b'A'));
    assert_eq!(
        calls[1].modifiers,
        (MOD_CONTROL | MOD_SHIFT | MOD_WIN | MOD_NOREPEAT).0
    );
    assert_eq!(calls[1].key, 0x87);
}

#[test]
fn replacing_registrations_retains_successes_and_reports_each_os_conflict() {
    let (mut registrar, runtime_handle, api) = hotkeys();
    let old = binding(DISPLAYPORT, "Ctrl+Alt+9");
    registrar.register(&old).unwrap();
    let old_id = api.borrow().registrations[0].id;
    api.borrow_mut()
        .conflict_keys
        .extend([u32::from(b'2'), u32::from(b'3')]);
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
        .find(|call| call.key == u32::from(b'1'))
        .unwrap();
    assert_eq!(
        runtime_handle.binding(successful_call.id as usize),
        Some(binding(usb_c(), "Ctrl+Alt+1"))
    );
    for failed_call in api
        .borrow()
        .registrations
        .iter()
        .filter(|call| call.key == u32::from(b'2') || call.key == u32::from(b'3'))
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
    modifiers: u32,
    key: u32,
}

#[derive(Default)]
struct FakeApiState {
    registrations: Vec<RegistrationCall>,
    unregistrations: Vec<i32>,
    conflict_keys: BTreeSet<u32>,
}

struct FakeApi {
    state: Rc<RefCell<FakeApiState>>,
}

impl HotkeyApi for FakeApi {
    fn register(&mut self, id: i32, modifiers: HOT_KEY_MODIFIERS, key: u32) -> Result<(), String> {
        self.state
            .borrow_mut()
            .registrations
            .push(RegistrationCall {
                id,
                modifiers: modifiers.0,
                key,
            });
        if self.state.borrow().conflict_keys.contains(&key) {
            Err("synthetic operating-system conflict".to_owned())
        } else {
            Ok(())
        }
    }

    fn unregister(&mut self, id: i32) {
        self.state.borrow_mut().unregistrations.push(id);
    }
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
