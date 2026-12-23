#![cfg(windows)]

use monitor_automation::backend::windows::{
    edid::device_instance_from_path,
    topology::{
        GdiMonitorRecord, PathRecord, PhysicalHandleRecord, PhysicalMonitor, TargetRecord,
        associate_topology, inactive_targets,
    },
};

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
