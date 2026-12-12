use monitor_automation::{
    config::{Config, MonitorConfig},
    identity::MonitorId,
    input::Input,
    shortcut::Shortcut,
    tray::{
        settings::{HotkeyRegistrar, RegistrationState, ShortcutBinding, ShortcutRegistration},
        windows::hotkeys::{HotkeyApi, HotkeyRegistrarHandle},
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use windows::Win32::{
    Foundation::WPARAM,
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    },
};

#[test]
fn registration_includes_no_repeat_and_runtime_clone_resolves_the_stable_target() {
    let (mut settings_handle, runtime_handle, api) = hotkeys();
    let binding = binding(USB_C, "Ctrl+Alt+1");

    settings_handle
        .register(&binding)
        .expect("register synthetic shortcut");

    let call = api.borrow().registrations[0];
    assert_eq!(call.modifiers, (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT).0);
    assert_eq!(call.key, u32::from(b'1'));
    assert_eq!(
        runtime_handle.binding_for_message(WPARAM(call.id as usize)),
        Some(binding)
    );
}

#[test]
fn registration_maps_every_supported_modifier_and_key_family() {
    let (mut registrar, _runtime_handle, api) = hotkeys();

    registrar.register(&binding(USB_C, "Alt+A")).unwrap();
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
    let config = configured(&[
        (USB_C, "Ctrl+Alt+1"),
        (HDMI_1, "Ctrl+Alt+2"),
        (HDMI_2, "Ctrl+Alt+3"),
    ]);

    let results = registrar.replace_config(&config);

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
            registration(USB_C, "Ctrl+Alt+1", RegistrationState::Active),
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
        runtime_handle.binding_for_message(WPARAM(successful_call.id as usize)),
        Some(binding(USB_C, "Ctrl+Alt+1"))
    );
    for failed_call in api
        .borrow()
        .registrations
        .iter()
        .filter(|call| call.key == u32::from(b'2') || call.key == u32::from(b'3'))
    {
        assert_eq!(
            runtime_handle.binding_for_message(WPARAM(failed_call.id as usize)),
            None
        );
    }
}

#[test]
fn replacing_registrations_never_reassigns_an_old_native_id() {
    let (mut registrar, runtime_handle, api) = hotkeys();
    let old = binding(USB_C, "Ctrl+Alt+1");
    registrar.register(&old).unwrap();
    let old_id = api.borrow().registrations[0].id;

    let replacement = binding(HDMI_1, "Ctrl+Alt+2");
    let results = registrar.replace_config(&configured(&[(HDMI_1, "Ctrl+Alt+2")]));
    let new_id = api.borrow().registrations[1].id;

    assert_eq!(
        results,
        vec![ShortcutRegistration {
            binding: replacement.clone(),
            state: RegistrationState::Active,
        }]
    );
    assert_ne!(new_id, old_id);
    assert_eq!(
        runtime_handle.binding_for_message(WPARAM(old_id as usize)),
        None
    );
    assert_eq!(
        runtime_handle.binding_for_message(WPARAM(new_id as usize)),
        Some(replacement)
    );
}

#[test]
fn exhausted_native_ids_remain_exhausted_after_clear() {
    let (mut registrar, _runtime_handle, _api) = hotkeys();
    let target = binding(USB_C, "Ctrl+Alt+1");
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

fn configured(shortcuts: &[(Input, &str)]) -> Config {
    Config {
        version: 2,
        monitors: BTreeMap::from([(
            monitor_id(),
            MonitorConfig {
                alias: None,
                shortcuts: shortcuts
                    .iter()
                    .map(|(input, shortcut)| (input.name(), parse_shortcut(shortcut)))
                    .collect(),
            },
        )]),
    }
}

fn registration(input: Input, shortcut: &str, state: RegistrationState) -> ShortcutRegistration {
    ShortcutRegistration {
        binding: binding(input, shortcut),
        state,
    }
}

fn binding(input: Input, shortcut: &str) -> ShortcutBinding {
    ShortcutBinding {
        monitor_id: monitor_id(),
        input: input.name(),
        shortcut: parse_shortcut(shortcut),
    }
}

fn parse_shortcut(value: &str) -> Shortcut {
    value.parse().expect("synthetic shortcut")
}

fn monitor_id() -> MonitorId {
    "TST-PANEL-SYNTHETIC".parse().expect("synthetic monitor ID")
}

const USB_C: Input = Input::named(0x1a, "usb-c", "USB-C");
const DISPLAYPORT: Input = Input::standard(0x0f);
const HDMI_1: Input = Input::standard(0x11);
const HDMI_2: Input = Input::standard(0x12);
