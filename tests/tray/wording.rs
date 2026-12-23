use monitor_automation::tray::wording::{shortcut_keys, shortcut_label};

#[test]
fn a_shortcut_reads_as_the_systems_own_menus_write_it() {
    let shortcut = "Win+Shift+Alt+Ctrl+F13".parse().expect("a valid shortcut");
    let (keys, label) = if cfg!(target_os = "macos") {
        (["⌃", "⌥", "⇧", "⌘", "F13"], "⌃⌥⇧⌘F13")
    } else {
        (
            ["Ctrl", "Alt", "Shift", "Win", "F13"],
            "Ctrl+Alt+Shift+Win+F13",
        )
    };
    assert_eq!(shortcut_keys(shortcut), keys);
    assert_eq!(shortcut_label(shortcut), label);
}
