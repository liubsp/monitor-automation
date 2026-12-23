//! Selecting a monitor, and reading and switching its input.

use crate::support::{self, CAPABILITIES, NO_INPUT_LIST, Panel, labels, names};
use monitor_automation::{
    app::{AppError, DdcOperation, MonitorService, ProbeInputs},
    config::{Config, MonitorConfig},
    input::{Input, InputName},
    monitor::{DdcError, NoHandle},
    profile::ProfileRegistry,
};

/// `panels` without a profile.
fn service(panels: &[&Panel], config: Config) -> MonitorService {
    support::service(panels, config, ProfileRegistry::default())
}

fn name(text: &str) -> InputName {
    text.parse().expect("input name")
}

/// A configuration in which `panel` is called `alias`.
fn aliased(panel: &Panel, alias: &str) -> Config {
    let mut config = Config::default();
    config
        .set_alias(panel.id(), alias, &[panel.id()])
        .expect("alias");
    config
}

#[test]
fn explicit_ids_and_aliases_select_the_requested_duplicate_model() {
    let first = Panel::new("ONE").showing(0x0f);
    let second = Panel::new("TWO").showing(0x1b);
    let mut service = service(&[&first, &second], aliased(&second, "desk"));

    let first_reading = service
        .get_input(first.id().as_str())
        .expect("first monitor");
    let aliased_reading = service.get_input("desk").expect("aliased monitor");

    assert_eq!(first_reading.monitor_id, first.id());
    assert_eq!(first_reading.input, Input::standard(0x0f));
    assert_eq!(aliased_reading.input, Input::standard(0x1b));
}

#[test]
fn stable_id_selection_cannot_be_shadowed_by_an_alias() {
    let first = Panel::new("ONE").showing(0x0f);
    let second = Panel::new("TWO").showing(0x1b);
    let mut config = Config::default();
    config.monitors.insert(
        second.id(),
        MonitorConfig {
            alias: Some(first.id().to_string()),
            ..MonitorConfig::default()
        },
    );

    let reading = service(&[&first, &second], config)
        .get_input(first.id().as_str())
        .expect("stable monitor ID");

    assert_eq!(reading.monitor_id, first.id());
    assert_eq!(reading.input, Input::standard(0x0f));
}

#[test]
fn alias_to_duplicate_stable_id_is_ambiguous() {
    let (first, second) = (Panel::new("DUPLICATE"), Panel::new("DUPLICATE"));
    let mut service = service(&[&first, &second], aliased(&first, "desk"));

    assert!(matches!(
        service.get_input("desk"),
        Err(AppError::AmbiguousMonitor(selector)) if selector == first.id().as_str()
    ));
}

#[test]
fn unknown_selector_and_disconnected_alias_have_distinct_errors() {
    let config = aliased(&Panel::new("MISSING"), "laptop");
    let mut service = service(&[&Panel::new("ONE")], config);

    assert!(matches!(
        service.get_input("not-there"),
        Err(AppError::UnknownMonitor(selector)) if selector == "not-there"
    ));
    assert!(matches!(
        service.get_input("laptop"),
        Err(AppError::DisconnectedAlias { alias, .. }) if alias == "laptop"
    ));
}

#[test]
fn a_monitor_without_a_profile_offers_the_inputs_its_capabilities_report() {
    let summaries = service(&[&Panel::new("ONE")], Config::default()).list();

    assert_eq!(
        names(&summaries[0].inputs),
        ["displayport-1", "hdmi-1", "input-0x1b"]
    );
    assert_eq!(
        labels(&summaries[0].inputs),
        ["DisplayPort 1", "HDMI 1", "Input 0x1B"]
    );
    assert_eq!(summaries[0].input_error, None);
}

#[test]
fn a_generic_monitor_switches_to_an_input_by_its_config_name() {
    let (first, second) = (Panel::new("ONE"), Panel::new("TWO"));
    let mut service = service(&[&first, &second], Config::default());

    for input in ["input-0x1b", "hdmi-1"] {
        service
            .set_input(second.id().as_str(), &name(input))
            .expect(input);
    }

    assert!(first.ddc().writes.is_empty());
    assert_eq!(second.ddc().writes, [(0x60, 0x1b), (0x60, 0x11)]);
}

#[test]
fn an_input_the_monitor_does_not_report_cannot_be_written() {
    let panel = Panel::new("ONE");
    let mut service = service(&[&panel], Config::default());

    for unreported in ["hdmi-2", "input-0x1a", "usb-c"] {
        let error = service
            .set_input(panel.id().as_str(), &name(unreported))
            .expect_err("unreported input");
        assert!(
            matches!(&error, AppError::UnknownInput { input, .. } if input.as_str() == unreported),
            "{error}"
        );
        assert!(error.to_string().contains("displayport-1"), "{error}");
    }
    assert!(panel.ddc().writes.is_empty());
}

#[test]
fn a_monitor_that_does_not_report_input_switching_cannot_be_written() {
    let panel = Panel::new("ONE").reporting(NO_INPUT_LIST);
    let mut service = service(&[&panel], Config::default());

    assert!(matches!(
        service.set_input(panel.id().as_str(), &name("displayport-1")),
        Err(AppError::NoInputSwitching { .. })
    ));
    assert!(panel.ddc().writes.is_empty());
}

#[test]
fn monitors_without_input_switching_offer_no_inputs_and_leave_others_unaffected() {
    let unreadable = DdcError::new("synthetic capabilities failure");
    let no_handle = NoHandle::Unavailable(DdcError::new("DDC unavailable"));

    let summaries = service(
        &[
            &Panel::new("ONE"),
            &Panel::new("TWO").reporting(NO_INPUT_LIST),
            &Panel::new("THREE").failing(unreadable.clone()),
            &Panel::new("FOUR").without_handle(no_handle.clone()),
        ],
        Config::default(),
    )
    .list();

    assert_eq!(summaries.len(), 4);
    assert_eq!(summaries[0].inputs.len(), 3);
    assert!(summaries[1].inputs.is_empty());
    assert_eq!(summaries[1].input_error, None);
    assert_eq!(summaries[1].no_ddc, None);
    assert!(summaries[2].inputs.is_empty());
    assert_eq!(summaries[2].input_error, Some(unreadable));
    assert!(summaries[3].inputs.is_empty());
    assert_eq!(summaries[3].no_ddc, Some(no_handle));
}

#[test]
fn a_reading_is_named_from_its_low_byte_also_when_the_monitor_doesnt_report_that_input() {
    for (raw_value, input) in [(0x010f, "displayport-1"), (0x99, "input-0x99")] {
        let panel = Panel::new("ONE").showing(raw_value);

        let reading = service(&[&panel], Config::default())
            .get_input(panel.id().as_str())
            .expect("input reading");

        assert_eq!(reading.raw_value, raw_value);
        assert_eq!(reading.input.name().as_str(), input);
    }
}

#[test]
fn read_and_write_errors_name_the_selected_monitor_and_operation() {
    let panel = Panel::new("ONE");
    panel.ddc().input = Err(DdcError::new("read failed"));
    panel.ddc().write_error = Some(DdcError::new("write failed"));
    let id = panel.id();
    let mut service = service(&[&Panel::new("OTHER"), &panel], Config::default());

    let read = service.get_input(id.as_str()).map(|_| ());
    let write = service.set_input(id.as_str(), &name("hdmi-1"));

    for (result, expected) in [
        (read, DdcOperation::ReadInput),
        (write, DdcOperation::WriteInput),
    ] {
        let error = result.expect_err("a failed DDC/CI call");
        assert!(
            matches!(
                &error,
                AppError::Ddc { monitor_id, operation, .. }
                    if *monitor_id == id && *operation == expected
            ),
            "{expected:?}: {error}"
        );
    }
}

#[test]
fn probe_returns_capabilities_the_inputs_they_report_and_the_raw_input_source() {
    let panel = Panel::new("ONE").showing(0x12);

    let result = service(&[&panel], Config::default())
        .probe(panel.id().as_str())
        .expect("probe");

    let capabilities = result.capabilities.expect("capabilities");
    assert_eq!(capabilities.text, CAPABILITIES);
    let ProbeInputs::Listed(inputs) = &capabilities.inputs else {
        panic!("the inputs are listed: {:?}", capabilities.inputs);
    };
    assert_eq!(names(inputs), ["displayport-1", "hdmi-1", "input-0x1b"]);
    assert_eq!(result.input_source.expect("input source").current, 0x12);
}

#[test]
fn capabilities_are_read_once_per_monitor_by_one_service() {
    let panel = Panel::new("ONE");
    let no_inputs = Panel::new("TWO").reporting(NO_INPUT_LIST);
    let mut service = service(&[&panel, &no_inputs], Config::default());

    service.list();
    service
        .set_input(panel.id().as_str(), &name("hdmi-1"))
        .expect("set input");
    service.list();

    assert_eq!(panel.ddc().capability_reads, 1);
    assert_eq!(
        no_inputs.ddc().capability_reads,
        1,
        "capabilities without an input list are kept too"
    );
}

#[test]
fn the_same_unreadable_capabilities_read_twice_are_kept_as_unreadable() {
    let panel = Panel::new("ONE").reporting("(prot(monitor)vcp(10 60(0F 1G)))");
    let mut service = service(&[&panel], Config::default());

    service.list();
    panel.ddc().capabilities = Ok("(prot(monitor)vcp(60(0F 1H)))".to_owned());
    service.list();
    service.list();
    assert_eq!(
        panel.ddc().capability_reads,
        3,
        "a changed unreadable string is read again"
    );

    for _ in 0..3 {
        let summaries = service.list();
        assert!(summaries[0].inputs.is_empty());
        assert!(summaries[0].input_error.is_some());
    }
    assert_eq!(
        panel.ddc().capability_reads,
        3,
        "the same unreadable string twice is not read again"
    );
}
