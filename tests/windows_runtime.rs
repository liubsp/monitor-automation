#![cfg(windows)]

use monitor_automation::tray::windows::{
    icon::{
        ActivationAnchor, NIN_KEYSELECT, NotifyAction, NotifyCallback, decode_notify_callback,
        notify_action,
    },
    instance::{InstanceState, startup_action},
    runtime::{
        CleanupResource, Lifecycle, WindowAction, quit_result, startup_config, window_action,
    },
};
use windows::Win32::UI::{
    Shell::{NIN_SELECT, NINF_KEY},
    WindowsAndMessaging::{WM_CONTEXTMENU, WM_LBUTTONUP, WM_RBUTTONUP},
};

#[test]
fn all_supported_notify_activations_request_the_popup() {
    for event in [
        WM_LBUTTONUP,
        WM_RBUTTONUP,
        NIN_SELECT,
        NIN_KEYSELECT,
        WM_CONTEXTMENU,
    ] {
        assert_eq!(
            notify_action(event),
            Some(NotifyAction::OpenPopup),
            "event {event:#x}"
        );
    }
}

#[test]
fn keyboard_selection_uses_the_derived_shell_constant_and_icon_rect_anchor() {
    assert_eq!(NIN_KEYSELECT, NIN_SELECT | NINF_KEY);
    assert_eq!(
        ActivationAnchor::for_event(NIN_KEYSELECT),
        ActivationAnchor::IconRect
    );
    assert_eq!(
        ActivationAnchor::for_event(WM_LBUTTONUP),
        ActivationAnchor::CallbackCoordinates
    );
}

#[test]
fn version_four_callback_decodes_event_and_icon_id_from_lparam_words() {
    let lparam = isize::try_from((0x42_u32 << 16) | WM_RBUTTONUP).unwrap();

    assert_eq!(
        decode_notify_callback(lparam),
        NotifyCallback {
            event: WM_RBUTTONUP,
            icon_id: 0x42,
        }
    );
}

#[test]
fn registered_taskbar_message_requests_icon_restoration() {
    let taskbar_created = 0xc123;

    assert_eq!(
        window_action(taskbar_created, taskbar_created),
        WindowAction::RestoreIcon
    );
}

#[test]
fn session_instance_name_is_deterministic_and_duplicate_stops_before_ui() {
    assert_eq!(
        InstanceState::name_for_session(73),
        r"Local\monitor-automation-tray-73"
    );
    assert_eq!(
        InstanceState::name_for_session(73),
        InstanceState::name_for_session(73)
    );
    assert_eq!(
        startup_action(InstanceState::AlreadyRunning),
        monitor_automation::tray::windows::instance::StartupAction::Exit
    );
}

#[test]
fn partial_initialization_and_exit_release_resources_in_reverse_order() {
    let mut partial = Lifecycle::default();
    partial.acquire(CleanupResource::InstanceMutex);
    partial.acquire(CleanupResource::MessageWindow);
    assert_eq!(
        partial.shutdown_order(),
        vec![
            CleanupResource::MessageWindow,
            CleanupResource::InstanceMutex
        ]
    );

    let mut complete = Lifecycle::default();
    complete.acquire(CleanupResource::InstanceMutex);
    complete.acquire(CleanupResource::MessageWindow);
    complete.acquire(CleanupResource::Worker);
    complete.acquire(CleanupResource::NotifyIcon);
    complete.acquire(CleanupResource::Hotkeys);
    assert_eq!(
        complete.shutdown_order(),
        vec![
            CleanupResource::Hotkeys,
            CleanupResource::NotifyIcon,
            CleanupResource::Worker,
            CleanupResource::MessageWindow,
            CleanupResource::InstanceMutex,
        ]
    );
}

#[test]
fn invalid_startup_config_keeps_the_resident_process_available_for_repair() {
    let startup = startup_config(Err("invalid saved config".to_owned()));

    assert!(startup.config.monitors.is_empty());
    assert_eq!(startup.load_error.as_deref(), Some("invalid saved config"));
}

#[test]
fn quit_code_zero_succeeds_and_nonzero_fails() {
    assert!(quit_result(0).is_ok());
    assert!(quit_result(1).is_err());
}
