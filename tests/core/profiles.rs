//! Which profile a monitor gets, what it changes, and which files are refused.

use crate::support::{
    self, CAPABILITIES, NAMES_USB_C, NO_INPUT_LIST, Panel, identity, labels, names, panel_profile,
    profiles_file,
};
use monitor_automation::{
    app::MonitorService, config::Config, identity::MonitorIdentity, input::InputName,
    monitor::DdcError, profile::ProfileRegistry,
};
use std::fs;
use tempfile::TempDir;

fn asus_identity() -> MonitorIdentity {
    MonitorIdentity {
        manufacturer_id: "AUS".to_owned(),
        product_code: 0xAA06,
        ..identity("XG32UCWMG", "ONE")
    }
}

const ASUS_CAPABILITIES: &str = "(prot(monitor)vcp(60(1a 0f)))";

fn service(panels: &[&Panel], profiles: ProfileRegistry) -> MonitorService {
    support::service(panels, Config::default(), profiles)
}

fn set_input(service: &mut MonitorService, panel: &Panel, input: &str) {
    let input = input.parse::<InputName>().expect("input name");
    service
        .set_input(panel.id().as_str(), &input)
        .expect("switched");
}

/// The registry of a file with `entries`.
fn profiles(entries: &str) -> ProfileRegistry {
    ProfileRegistry::from_ron(&profiles_file(entries)).expect("synthetic profiles")
}

/// Why a file with these `contents` is refused.
#[track_caller]
fn refusal(contents: &str) -> String {
    ProfileRegistry::from_ron(contents)
        .expect_err(contents)
        .to_string()
}

/// The inputs offered for a monitor that reports `capabilities`.
fn listed_inputs(
    profiles: &ProfileRegistry,
    identity: MonitorIdentity,
    capabilities: &str,
) -> Vec<String> {
    let panel = Panel::with_identity(identity).reporting(capabilities);
    names(&service(&[&panel], profiles.clone()).list()[0].inputs)
}

#[test]
fn the_asus_profile_offers_its_verified_inputs_whatever_the_capabilities_report() {
    let panel = Panel::with_identity(asus_identity())
        .reporting("(prot(monitor)vcp(10 60(05 06) b6))")
        .showing(0x1a);
    let mut service = service(&[&panel], ProfileRegistry::built_in());

    let summaries = service.list();
    assert_eq!(
        names(&summaries[0].inputs),
        ["usb-c", "displayport-1", "hdmi-1", "hdmi-2"]
    );
    assert_eq!(
        labels(&summaries[0].inputs),
        ["USB-C", "DisplayPort 1", "HDMI 1", "HDMI 2"]
    );
    let reading = service.get_input(panel.id().as_str()).expect("reading");
    assert_eq!(reading.input.label(), "USB-C");

    set_input(&mut service, &panel, "usb-c");
    assert_eq!(panel.ddc().writes, [(0x60, 0x1a)]);
}

#[test]
fn the_asus_profile_does_not_apply_to_a_different_product_code() {
    let other = MonitorIdentity {
        product_code: 0xAA07,
        ..asus_identity()
    };

    assert_eq!(
        listed_inputs(&ProfileRegistry::built_in(), other, ASUS_CAPABILITIES),
        ["input-0x1a", "displayport-1"]
    );
}

#[test]
fn a_profile_applies_only_to_its_exact_manufacturer_product_code_and_model() {
    let panel = || identity("PANEL", "ONE");
    let nameless = || MonitorIdentity {
        model_name: None,
        ..panel()
    };
    let for_model = profiles(&panel_profile(NAMES_USB_C));
    let for_nameless = profiles(&format!(
        "(name: \"Nameless panel\", manufacturer_id: \"SYN\", product_code: 0x0001, {NAMES_USB_C})"
    ));
    let other_manufacturer = MonitorIdentity {
        manufacturer_id: "SYM".to_owned(),
        ..panel()
    };
    let other_product = MonitorIdentity {
        product_code: 0x0002,
        ..panel()
    };

    for (registry, monitor) in [(&for_model, panel()), (&for_nameless, nameless())] {
        assert_eq!(
            listed_inputs(registry, monitor.clone(), CAPABILITIES),
            ["displayport-1", "hdmi-1", "usb-c"],
            "{monitor:?}"
        );
    }
    for (registry, monitor) in [
        (&for_model, other_manufacturer),
        (&for_model, other_product),
        (&for_model, identity("PANEL 2", "ONE")),
        (&for_model, nameless()),
        (&for_nameless, panel()),
    ] {
        assert_eq!(
            listed_inputs(registry, monitor.clone(), CAPABILITIES),
            ["displayport-1", "hdmi-1", "input-0x1b"],
            "{monitor:?}"
        );
    }
}

#[test]
fn a_profile_renames_reported_values_and_adds_values_the_monitor_omits() {
    let registry = profiles(&panel_profile(
        "names: [\
            (value: 0x1B, name: \"usb-c\", label: \"USB-C\"),\
            (value: 0x11, name: \"hdmi-front\", label: \"HDMI (front)\"),\
            (value: 0x1D, name: \"thunderbolt\", label: \"Thunderbolt\"),\
         ]",
    ));
    let panel = Panel::new("ONE").showing(0x1d);
    let mut service = service(&[&panel], registry);

    let summaries = service.list();
    assert_eq!(
        names(&summaries[0].inputs),
        ["displayport-1", "hdmi-front", "usb-c", "thunderbolt"]
    );
    assert_eq!(
        labels(&summaries[0].inputs),
        ["DisplayPort 1", "HDMI (front)", "USB-C", "Thunderbolt"]
    );
    let reading = service.get_input(panel.id().as_str()).expect("reading");
    assert_eq!(reading.input.label(), "Thunderbolt");

    set_input(&mut service, &panel, "thunderbolt");
    assert_eq!(panel.ddc().writes, [(0x60, 0x1d)]);
}

#[test]
fn a_profile_can_give_a_vendor_code_a_standard_name_which_the_standard_value_then_gives_up() {
    let registry = profiles(&panel_profile(
        "names: [(value: 0x1D, name: \"hdmi-1\", label: \"HDMI 1\")]",
    ));
    let panel = Panel::new("ONE");
    let mut service = service(&[&panel], registry);

    let summaries = service.list();
    assert_eq!(
        names(&summaries[0].inputs),
        ["displayport-1", "input-0x11", "input-0x1b", "hdmi-1"]
    );
    assert_eq!(
        labels(&summaries[0].inputs),
        ["DisplayPort 1", "Input 0x11", "Input 0x1B", "HDMI 1"]
    );

    // The renamed port, then the standard value it took the name from.
    set_input(&mut service, &panel, "hdmi-1");
    set_input(&mut service, &panel, "input-0x11");
    assert_eq!(panel.ddc().writes, [(0x60, 0x1d), (0x60, 0x11)]);
}

#[test]
fn a_profile_name_that_collides_with_another_input_is_rejected_with_a_clear_error() {
    for (names, taken_by) in [
        (
            "(value: 0x1B, name: \"input-0x11\", label: \"USB-C\"), \
             (value: 0x1D, name: \"hdmi-1\", label: \"HDMI 1\")",
            "0x11",
        ),
        (
            "(value: 0x1B, name: \"input-0x1c\", label: \"USB-C\")",
            "0x1C",
        ),
        (
            "(value: 0x1B, name: \"usb-c\", label: \"USB-C\"), \
             (value: 0x1D, name: \"usb-c\", label: \"USB-C 2\")",
            "0x1D",
        ),
    ] {
        let error = refusal(&profiles_file(&panel_profile(&format!("names: [{names}]"))));
        assert!(error.contains("Synthetic panel"), "{names}: {error}");
        assert!(error.contains(taken_by), "{names}: {error}");
    }
}

#[test]
fn a_profile_may_give_a_code_name_only_to_its_own_value() {
    let named = |name: &str| {
        profiles_file(&panel_profile(&format!(
            "names: [(value: 0x1B, name: \"{name}\", label: \"USB-C\")]"
        )))
    };
    for (name, reason) in [
        ("input-0x11", "code name of input 0x11"),
        ("input-0x1", "form of a code name"),
        ("input-0x01b", "form of a code name"),
        ("input-0xzz", "form of a code name"),
    ] {
        let error = refusal(&named(name));
        assert!(error.contains("Synthetic panel"), "{name}: {error}");
        assert!(error.contains(reason), "{name}: {error}");
    }

    ProfileRegistry::from_ron(&named("input-0x1b")).expect("a value's own code name");
}

#[test]
fn invalid_profile_files_are_rejected() {
    let panel = panel_profile("");
    for (contents, reason) in [
        ("this is not RON".to_owned(), ""),
        (
            format!("(profiles: [{panel}])"),
            "expected profiles version 1",
        ),
        (
            format!("(version: 2, profiles: [{panel}])"),
            "expected profiles version 1",
        ),
        (
            profiles_file(&format!("{panel}, {panel}")),
            "SYN 0x0001 PANEL",
        ),
    ] {
        let error = refusal(&contents);
        assert!(error.contains(reason), "{contents}: {error}");
    }

    for (fields, reason) in [
        (
            "names: [(value: 0x1B, name: \"USB C\", label: \"USB-C\")]",
            "invalid input name",
        ),
        (
            "names: [(value: 0x1B, name: \"usb-c\", label: \"\")]",
            "empty label",
        ),
        (
            "names: [(value: 0x1B, name: \"usb-c\", label: \"USB-C\"), \
             (value: 0x1B, name: \"usb-c-2\", label: \"USB-C 2\")]",
            "0x1B twice",
        ),
        ("inputs: Some([0x0F, 0x0F])", "0x0F twice"),
        (
            "names: [(value: 0x1D, name: \"usb-c\", label: \"USB-C\")], inputs: [0x0F, 0x11]",
            "names input 0x1D, which its inputs list leaves out",
        ),
        ("brand_default: true", "brand_default"),
    ] {
        let error = refusal(&profiles_file(&panel_profile(fields)));
        assert!(error.contains(reason), "{fields}: {error}");
    }
}

#[test]
fn a_user_profiles_file_adds_models_and_replaces_built_in_ones() {
    let temp = TempDir::new().expect("temp");
    let path = temp.path().join("profiles.ron");
    let replaced = "(name: \"Replaced ASUS\", manufacturer_id: \"AUS\", product_code: 0xAA06, \
                    model_name: \"XG32UCWMG\", \
                    names: [(value: 0x1A, name: \"usb-c-dp\", label: \"USB-C DP\")])";
    let added = panel_profile(NAMES_USB_C);
    fs::write(&path, profiles_file(&format!("{added}, {replaced}"))).expect("write profiles");

    let (registry, error) = ProfileRegistry::load(&path);

    assert!(error.is_none(), "{error:?}");
    assert_eq!(
        listed_inputs(&registry, identity("PANEL", "ONE"), CAPABILITIES),
        ["displayport-1", "hdmi-1", "usb-c"]
    );
    assert_eq!(
        listed_inputs(&registry, asus_identity(), ASUS_CAPABILITIES),
        ["usb-c-dp", "displayport-1"]
    );
}

#[test]
fn a_missing_user_profiles_file_is_normal_and_a_bad_one_is_reported_and_ignored() {
    let temp = TempDir::new().expect("temp");
    let path = temp.path().join("profiles.ron");
    let built_in = ["usb-c", "displayport-1", "hdmi-1", "hdmi-2"];

    let (registry, error) = ProfileRegistry::load(&path);
    assert!(error.is_none(), "{error:?}");
    assert_eq!(
        listed_inputs(&registry, asus_identity(), ASUS_CAPABILITIES),
        built_in
    );

    for contents in [
        "this is not RON".to_owned(),
        "(version: 9, profiles: [])".to_owned(),
        profiles_file(&panel_profile(
            "names: [(value: 0x1B, name: \"input-0x1c\", label: \"USB-C\")]",
        )),
    ] {
        fs::write(&path, &contents).expect("write profiles");

        let (registry, error) = ProfileRegistry::load(&path);

        let error = error.expect("a bad file is reported").to_string();
        assert!(error.contains("profiles.ron"), "{contents}: {error}");
        assert_eq!(
            listed_inputs(&registry, asus_identity(), ASUS_CAPABILITIES),
            built_in,
            "built-ins still apply: {contents}"
        );
    }
}

#[test]
fn a_profile_input_list_replaces_missing_or_wrong_capabilities() {
    let registry = profiles(&panel_profile(
        "names: [(value: 0x1D, name: \"usb-c\", label: \"USB-C\")], inputs: Some([0x1D, 0x0F])",
    ));
    let missing = Panel::new("ONE").reporting(NO_INPUT_LIST);
    let wrong = Panel::new("TWO");
    let unreadable = Panel::new("THREE").failing(DdcError::new("synthetic capabilities failure"));
    let mut service = service(&[&missing, &wrong, &unreadable], registry);

    for summary in service.list() {
        assert_eq!(names(&summary.inputs), ["usb-c", "displayport-1"]);
        assert_eq!(summary.input_error, None);
    }

    set_input(&mut service, &missing, "usb-c");
    assert_eq!(missing.ddc().writes, [(0x60, 0x1d)]);
}
