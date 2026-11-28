use monitor_automation::shortcut::Shortcut;

#[test]
fn shortcuts_accept_supported_modifiers_and_keys() {
    for shortcut in [
        "Ctrl+A",
        "Alt+0",
        "Shift+F1",
        "Win+F24",
        "Ctrl+Alt+Shift+Win+Z",
    ] {
        assert_eq!(
            shortcut
                .parse::<Shortcut>()
                .expect("supported shortcut")
                .to_string(),
            shortcut
        );
    }
}

#[test]
fn shortcuts_require_a_modifier_and_reject_reserved_f12() {
    for shortcut in ["A", "1", "F1", "Ctrl", "Ctrl+F12", "Alt+Ctrl"] {
        assert!(
            shortcut.parse::<Shortcut>().is_err(),
            "{shortcut} should be rejected"
        );
    }
}

#[test]
fn shortcuts_serialize_in_canonical_modifier_order() {
    let shortcut = "Win+Shift+Alt+Ctrl+z"
        .parse::<Shortcut>()
        .expect("supported shortcut");

    assert_eq!(shortcut.to_string(), "Ctrl+Alt+Shift+Win+Z");
    assert_eq!(
        ron::to_string(&shortcut).expect("serialize shortcut"),
        "\"Ctrl+Alt+Shift+Win+Z\""
    );
    assert_eq!(
        ron::from_str::<Shortcut>("\"Win+Alt+Ctrl+Shift+Z\"")
            .expect("deserialize shortcut")
            .to_string(),
        "Ctrl+Alt+Shift+Win+Z"
    );
}
