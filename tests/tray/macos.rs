use monitor_automation::tray::macos::{
    instance::InstanceLock,
    keymap::{key_code, virtual_key},
};

#[test]
fn only_one_instance_holds_the_lock_until_it_ends() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("missing").join("tray.lock");

    let first = InstanceLock::claim_at(&path).expect("claim");
    assert!(first.is_some());
    assert!(InstanceLock::claim_at(&path).expect("claim").is_none());

    drop(first);
    assert!(InstanceLock::claim_at(&path).expect("claim").is_some());
}

// Letters depend on the keyboard layout, which macOS reads only on the main
// thread, where tests don't run.
#[test]
fn a_captured_digit_or_function_key_is_the_key_its_shortcut_registers() {
    let digits = (0..=9).map(|digit| (format!("Ctrl+{digit}"), 0x30 + digit));
    let functions = (1..=20)
        .filter(|number| *number != 12)
        .map(|number| (format!("Ctrl+F{number}"), 0x70 + number - 1));
    for (text, captured) in digits.chain(functions) {
        let code = key_code(text.parse().expect("a valid shortcut")).expect("a key");
        assert_eq!(virtual_key(code), captured, "{text}");
    }
}

#[test]
fn a_function_key_no_mac_has_is_no_key() {
    assert_eq!(
        key_code("Ctrl+F21".parse().expect("a valid shortcut")),
        None
    );
}
