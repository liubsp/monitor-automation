//! The input values a capabilities string reports, and how inputs are named.

use monitor_automation::{
    capabilities::{InputValues, input_values},
    input::{Input, InputName},
};

#[test]
fn capabilities_report_input_values_in_the_order_the_monitor_lists_them() {
    let capabilities = "(prot(monitor)type(lcd)model(SYN1)cmds(01 02 03 0C)vcp(02 04 10 12 14(05 08 0B) \
         60(0F 03 11) 62 D6(01 04))mccs_ver(2.2))";

    assert_eq!(
        input_values(capabilities),
        InputValues::Listed(vec![0x0f, 0x03, 0x11])
    );
}

#[test]
fn capabilities_tolerate_odd_spacing_lowercase_hex_and_unspaced_codes() {
    for capabilities in [
        "( prot(monitor) vcp( 10  12 60(  0f\t11   03 ) b6 ) )",
        "(prot(monitor)vcp(021012 60(0f1103)b6))",
        "(vcp(60( 0F 11 03 )))",
    ] {
        assert_eq!(
            input_values(capabilities),
            InputValues::Listed(vec![0x0f, 0x11, 0x03]),
            "{capabilities}"
        );
    }
}

#[test]
fn capabilities_skip_nested_groups_and_sections_other_than_vcp() {
    let capabilities = "(prot(monitor)cmds(01 60(1B))vcp(14(05 (08 0B)) 60(11 0F) DC(00 01))\
                        vcpname(60(Source)))";

    assert_eq!(
        input_values(capabilities),
        InputValues::Listed(vec![0x11, 0x0f])
    );
}

#[test]
fn quirks_outside_the_input_entry_do_not_hide_it() {
    for capabilities in [
        "(prot(monitor)vcp(10 X 60(11 0F) 12))",
        "(prot(monitor)vcp(10 12G 60(11 0F) B6))",
        "(prot(monitor)vcp(102 60(11 0F) 12))",
        "(prot(monitor)vcp(14(05 8) 60(11 0F)))",
        "(prot(monitor)vcp(60(11 0F) DC(00 (01) 0Z) (02) *3))",
    ] {
        assert_eq!(
            input_values(capabilities),
            InputValues::Listed(vec![0x11, 0x0f]),
            "{capabilities}"
        );
    }
}

#[test]
fn well_formed_capabilities_without_an_input_list_report_no_input_switching() {
    for capabilities in [
        "",
        "(prot(monitor)type(lcd))",
        "(prot(monitor)vcp(10 12 B6))",
        "(prot(monitor)vcp(10 60 12))",
        "(prot(monitor)vcp(10 60() 12))",
    ] {
        assert_eq!(
            input_values(capabilities),
            InputValues::NotReported,
            "{capabilities}"
        );
    }
}

#[test]
fn a_malformed_input_entry_or_unreadable_list_is_never_guessed_at() {
    for capabilities in [
        "(prot(monitor)vcp(10 60(0F 1G) 12))",
        "(prot(monitor)vcp(10 60(0F 11",
        "(prot(monitor)vcp(10 60(0F (11)) 12))",
        "(prot(monitor)vcp(10 60(0F1) 12))",
        "(prot(monitor)vcp(10 X 12))",
    ] {
        assert_eq!(
            input_values(capabilities),
            InputValues::Unreadable,
            "{capabilities}"
        );
    }
}

#[test]
fn standard_input_values_get_standard_names_and_others_are_named_by_their_code() {
    for (value, label, name) in [
        (0x01, "VGA 1", "vga-1"),
        (0x03, "DVI 1", "dvi-1"),
        (0x0f, "DisplayPort 1", "displayport-1"),
        (0x10, "DisplayPort 2", "displayport-2"),
        (0x11, "HDMI 1", "hdmi-1"),
        (0x12, "HDMI 2", "hdmi-2"),
        (0x1b, "Input 0x1B", "input-0x1b"),
    ] {
        let input = Input::standard(value);

        assert_eq!(input.value(), value);
        assert_eq!(input.label(), label);
        assert_eq!(input.name().as_str(), name);
    }
}

#[test]
fn every_input_value_has_its_own_valid_config_name() {
    let names = (0..=u8::MAX)
        .map(|value| Input::standard(value).name())
        .collect::<std::collections::BTreeSet<_>>();

    assert_eq!(names.len(), 256);
    for name in names {
        assert_eq!(name.as_str().parse::<InputName>(), Ok(name.clone()));
    }
}

#[test]
fn input_names_reject_text_a_config_could_not_round_trip() {
    for name in ["", "HDMI-1", "hdmi 1", "hdmi_1"] {
        assert!(name.parse::<InputName>().is_err(), "{name:?}");
    }
}
