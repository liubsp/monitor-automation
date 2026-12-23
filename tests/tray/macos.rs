use monitor_automation::tray::macos::{
    instance::InstanceLock,
    keymap::{key_code, virtual_key},
    protection::assertions::Assertions,
};
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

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

#[test]
fn power_assertions_tell_who_keeps_the_display_on_and_who_plays_sound() {
    let sound = |process, resource| {
        assertion(&[
            ("Process Name", text("coreaudiod")),
            ("AssertType", text("PreventUserIdleSystemSleep")),
            ("AssertionOnBehalfOfPID", object(NSNumber::new_i32(process))),
            (
                "ResourcesUsed",
                object(NSArray::from_retained_slice(&[text(resource)])),
            ),
        ])
    };
    let asks = |owner, kind, name| {
        assertion(&[
            ("Process Name", text(owner)),
            ("AssertType", text(kind)),
            ("AssertName", text(name)),
        ])
    };
    let display = "PreventUserIdleDisplaySleep";
    let system = "PreventUserIdleSystemSleep";
    let processes = [
        (10, vec![asks("Browser", display, "Playing video")]),
        (11, vec![asks("Backup", system, "Copying")]),
        (12, vec![sound(20, "audio-out"), sound(21, "audio-in")]),
        (13, vec![asks("WindowServer", "UserIsActive", "Input")]),
        (14, vec![asks("Jiggler", "UserIsActive", "Jiggle")]),
    ];
    let keys = processes.each_ref().map(|(id, _)| NSNumber::new_i32(*id));
    let lists = processes.map(|(_, list)| object(NSArray::from_retained_slice(&list)));
    let list = NSDictionary::from_retained_objects(&keys.each_ref().map(|key| &**key), &lists);
    // SAFETY: a dictionary with number keys is one of any objects.
    let list = unsafe { Retained::cast_unchecked::<NSDictionary>(list) };
    let found = Assertions::of(&list);

    let mut display = found
        .display
        .iter()
        .map(|request| (request.process, request.name.as_str()))
        .collect::<Vec<_>>();
    display.sort_unstable();
    assert_eq!(display, [(10, "Playing video"), (14, "Jiggle")]);
    assert_eq!(found.sounding, [20]);
}

fn assertion(fields: &[(&str, Retained<AnyObject>)]) -> Retained<AnyObject> {
    let (keys, values): (Vec<_>, Vec<_>) = fields
        .iter()
        .map(|(key, value)| (NSString::from_str(key), value.clone()))
        .unzip();
    let keys = keys.iter().map(|key| &**key).collect::<Vec<_>>();
    object(NSDictionary::from_retained_objects(&keys, &values))
}

fn text(text: &str) -> Retained<AnyObject> {
    object(NSString::from_str(text))
}

fn object<T: objc2::Message>(object: Retained<T>) -> Retained<AnyObject> {
    // SAFETY: every object is an `AnyObject`.
    unsafe { Retained::cast_unchecked(object) }
}
