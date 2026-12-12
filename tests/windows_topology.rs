#![cfg(windows)]

use monitor_automation::{
    backend::windows::{
        decode_edid_manufacturer,
        edid::{device_instance_from_path, parse_edid_identity},
        topology::{
            GdiMonitorRecord, PathRecord, PhysicalHandleRecord, PhysicalMonitor, TargetRecord,
            associate_topology, inactive_targets,
        },
    },
    identity::MonitorId,
};

#[test]
fn windows_edid_manufacturer_word_uses_edid_byte_order() {
    assert_eq!(decode_edid_manufacturer(0xB306), "AUS");
}

#[test]
fn one_target_is_associated_with_its_gdi_monitor() {
    let associations = associate_topology(
        &[path("DISPLAY1", "DISPLAY#ACM1234#INSTANCE1")],
        &[gdi("DISPLAY1", 101)],
        &[physical(101, 1001)],
    )
    .expect("one-to-one topology");

    assert_eq!(associations.len(), 1);
    assert_eq!(associations[0].source_name, "DISPLAY1");
    assert_eq!(
        associations[0].target_device_path,
        "DISPLAY#ACM1234#INSTANCE1"
    );
    assert_eq!(associations[0].monitor_handle, 101);
    assert_eq!(associations[0].physical, PhysicalMonitor::Handle(1001));
}

#[test]
fn two_independent_targets_keep_their_own_handles() {
    let associations = associate_topology(
        &[
            path("DISPLAY1", "DISPLAY#ACM1234#INSTANCE1"),
            path("DISPLAY2", "DISPLAY#ACM1234#INSTANCE2"),
        ],
        &[gdi("DISPLAY1", 101), gdi("DISPLAY2", 202)],
        &[physical(101, 1001), physical(202, 2002)],
    )
    .expect("independent topology");

    assert_eq!(associations[0].monitor_handle, 101);
    assert_eq!(associations[1].monitor_handle, 202);
    assert_eq!(associations[0].physical, PhysicalMonitor::Handle(1001));
    assert_eq!(associations[1].physical, PhysicalMonitor::Handle(2002));
}

#[test]
fn display_without_a_physical_ddc_handle_is_still_associated() {
    let associations = associate_topology(
        &[path("DISPLAY1", "DISPLAY#ACM1234#INSTANCE1")],
        &[gdi("DISPLAY1", 101)],
        &[],
    )
    .expect("display remains enumerable");

    assert_eq!(associations[0].physical, PhysicalMonitor::Missing);
}

#[test]
fn duplicated_targets_are_listed_without_guessing_their_handles_and_others_keep_theirs() {
    // Duplicate mode: one source on two targets, one GDI monitor with a
    // physical monitor for each, in no documented order.
    let associations = associate_topology(
        &[
            path("DISPLAY1", "DISPLAY#ACM1234#INSTANCE1"),
            path("DISPLAY1", "DISPLAY#ACM5678#INSTANCE2"),
            path("DISPLAY2", "DISPLAY#ACM9999#INSTANCE3"),
        ],
        &[gdi("DISPLAY1", 101), gdi("DISPLAY2", 202)],
        &[
            physical(101, 1001),
            physical(101, 1002),
            physical(202, 2002),
        ],
    )
    .expect("duplicate mode is enumerable");

    let found = associations
        .iter()
        .map(|association| {
            (
                association.target_device_path.as_str(),
                association.physical.clone(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [
            ("DISPLAY#ACM1234#INSTANCE1", PhysicalMonitor::Mirrored),
            ("DISPLAY#ACM5678#INSTANCE2", PhysicalMonitor::Mirrored),
            ("DISPLAY#ACM9999#INSTANCE3", PhysicalMonitor::Handle(2002)),
        ]
    );
}

#[test]
fn a_display_with_several_physical_handles_gets_none_and_others_keep_theirs() {
    let associations = associate_topology(
        &[
            path("DISPLAY1", "DISPLAY#ACM1234#INSTANCE1"),
            path("DISPLAY2", "DISPLAY#ACM5678#INSTANCE2"),
        ],
        &[gdi("DISPLAY1", 101), gdi("DISPLAY2", 202)],
        &[
            physical(101, 1001),
            physical(101, 1002),
            physical(202, 2002),
        ],
    )
    .expect("one ambiguous display doesn't stop the others");

    assert_eq!(associations[0].physical, PhysicalMonitor::Ambiguous);
    assert_eq!(associations[1].physical, PhysicalMonitor::Handle(2002));
}

#[test]
fn a_connected_display_windows_isnt_using_is_listed_once() {
    let targets = [
        target("DISPLAY#ACM1234#ACTIVE", true, true),
        // The same target on another, inactive path.
        target("DISPLAY#ACM1234#ACTIVE", true, false),
        target("DISPLAY#TVS0001#IDLE", true, false),
        target("DISPLAY#TVS0001#IDLE", true, false),
        target("DISPLAY#ACM5678#UNPLUGGED", false, false),
    ];

    let inactive = inactive_targets(&targets)
        .into_iter()
        .map(|index| targets[index].target_device_path.as_str())
        .collect::<Vec<_>>();

    assert_eq!(inactive, ["DISPLAY#TVS0001#IDLE"]);
}

#[test]
fn synthetic_edid_parses_model_and_text_serial() {
    let bytes = synthetic_edid(Some("SERIAL-ONE"), 65536);

    let identity = parse_edid_identity(&bytes, "DISPLAY\\ACM1234\\INSTANCE1").expect("valid EDID");

    assert_eq!(identity.manufacturer_id, "AUS");
    assert_eq!(identity.product_code, 0xAA06);
    assert_eq!(identity.model_name.as_deref(), Some("SYNTH DISPLAY"));
    assert_eq!(identity.serial_number.as_deref(), Some("SERIAL-ONE"));
    assert_eq!(identity.numeric_serial, Some(65536));
}

#[test]
fn duplicate_models_with_different_edid_serials_get_different_ids() {
    let first = parse_edid_identity(
        &synthetic_edid(Some("SERIAL-ONE"), 0),
        "DISPLAY\\ACM1234\\INSTANCE1",
    )
    .expect("first EDID");
    let second = parse_edid_identity(
        &synthetic_edid(Some("SERIAL-TWO"), 0),
        "DISPLAY\\ACM1234\\INSTANCE2",
    )
    .expect("second EDID");

    assert_ne!(
        MonitorId::from_identity(&first),
        MonitorId::from_identity(&second)
    );
}

#[test]
fn edid_without_a_serial_uses_the_supplied_instance_path() {
    let identity = parse_edid_identity(&synthetic_edid(None, 0), "DISPLAY\\ACM1234\\INSTANCE1")
        .expect("valid EDID");

    assert_eq!(identity.serial_number, None);
    assert_eq!(identity.numeric_serial, Some(0));
    assert_eq!(
        MonitorId::from_identity(&identity).as_str(),
        "AUS-SYNTH-DISPLAY-DISPLAY-ACM1234-INSTANCE1"
    );
}

#[test]
fn windows_monitor_device_path_maps_to_its_registry_instance() {
    let instance = device_instance_from_path(
        r"\\?\DISPLAY#ACM1234#INSTANCE1#{00000000-0000-0000-0000-000000000000}",
    )
    .expect("device path");

    assert_eq!(instance, r"DISPLAY\ACM1234\INSTANCE1");
    assert!(device_instance_from_path(r"\\?\not-a-monitor").is_err());
}

fn path(source_name: &str, target_device_path: &str) -> PathRecord {
    PathRecord {
        source_name: source_name.to_owned(),
        target_device_path: target_device_path.to_owned(),
    }
}

fn target(target_device_path: &str, available: bool, active: bool) -> TargetRecord {
    TargetRecord {
        target_device_path: target_device_path.to_owned(),
        available,
        active,
    }
}

fn gdi(source_name: &str, monitor_handle: usize) -> GdiMonitorRecord {
    GdiMonitorRecord {
        source_name: source_name.to_owned(),
        monitor_handle,
    }
}

fn physical(monitor_handle: usize, physical_handle: usize) -> PhysicalHandleRecord {
    PhysicalHandleRecord {
        monitor_handle,
        physical_handle,
    }
}

fn synthetic_edid(text_serial: Option<&str>, numeric_serial: u32) -> [u8; 128] {
    let mut bytes = [0_u8; 128];
    bytes[..20].copy_from_slice(&[
        0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00, 0x06, 0xb3, 0x06, 0xaa, 0x00, 0x00, 0x00,
        0x00, 1, 35, 1, 4,
    ]);
    bytes[12..16].copy_from_slice(&numeric_serial.to_le_bytes());
    bytes[20..54].fill(0);
    write_text_descriptor(&mut bytes[54..72], 0xfc, "SYNTH DISPLAY");
    if let Some(serial) = text_serial {
        write_text_descriptor(&mut bytes[72..90], 0xff, serial);
    } else {
        write_dummy_descriptor(&mut bytes[72..90]);
    }
    write_dummy_descriptor(&mut bytes[90..108]);
    write_dummy_descriptor(&mut bytes[108..126]);
    bytes[126] = 0;
    bytes[127] = 0_u8.wrapping_sub(
        bytes[..127]
            .iter()
            .fold(0_u8, |sum, byte| sum.wrapping_add(*byte)),
    );
    bytes
}

fn write_text_descriptor(destination: &mut [u8], kind: u8, text: &str) {
    destination.fill(b' ');
    destination[..5].copy_from_slice(&[0, 0, 0, kind, 0]);
    let text = text.as_bytes();
    destination[5..5 + text.len()].copy_from_slice(text);
}

fn write_dummy_descriptor(destination: &mut [u8]) {
    destination.fill(0);
    destination[3] = 0x10;
}
