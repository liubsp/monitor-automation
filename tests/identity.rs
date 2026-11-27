use monitor_automation::identity::{MonitorId, MonitorIdentity, sanitize_id_component};

fn identity(
    model_name: Option<&str>,
    serial_number: Option<&str>,
    numeric_serial: Option<u32>,
    os_instance_id: Option<&str>,
) -> MonitorIdentity {
    MonitorIdentity {
        manufacturer_id: "AUS".to_owned(),
        product_code: 0xAA06,
        model_name: model_name.map(str::to_owned),
        serial_number: serial_number.map(str::to_owned),
        numeric_serial,
        os_instance_id: os_instance_id.map(str::to_owned),
    }
}

#[test]
fn text_serial_keeps_identical_models_distinct() {
    let first = identity(
        Some("XG32UCWMG"),
        Some("SERIAL-ONE"),
        Some(42),
        Some(r"DISPLAY\AUSAA06\INSTANCE-A"),
    );
    let second = identity(
        Some("XG32UCWMG"),
        Some("SERIAL-TWO"),
        Some(42),
        Some(r"DISPLAY\AUSAA06\INSTANCE-B"),
    );

    assert_eq!(
        MonitorId::from_identity(&first).as_str(),
        "AUS-XG32UCWMG-SERIAL-ONE"
    );
    assert_eq!(
        MonitorId::from_identity(&second).as_str(),
        "AUS-XG32UCWMG-SERIAL-TWO"
    );
    assert_ne!(
        MonitorId::from_identity(&first),
        MonitorId::from_identity(&second)
    );
}

#[test]
fn numeric_serial_is_used_when_text_serial_is_blank() {
    let monitor = identity(Some("XG32UCWMG"), Some(" \0 "), Some(65537), None);

    assert_eq!(
        MonitorId::from_identity(&monitor).as_str(),
        "AUS-XG32UCWMG-65537"
    );
}

#[test]
fn product_code_is_used_when_model_name_is_absent() {
    let monitor = identity(None, Some("SERIAL-ONE"), None, None);

    assert_eq!(
        MonitorId::from_identity(&monitor).as_str(),
        "AUS-AA06-SERIAL-ONE"
    );
}

#[test]
fn zero_serial_uses_windows_instance_fallback() {
    let monitor = identity(
        Some("XG32UCWMG"),
        Some("0"),
        Some(0),
        Some(r"DISPLAY\AUSAA06\5&386fcadc&0&UID45315"),
    );

    assert_eq!(
        MonitorId::from_identity(&monitor).as_str(),
        "AUS-XG32UCWMG-DISPLAY-AUSAA06-5-386FCADC-0-UID45315"
    );
}

#[test]
fn punctuation_is_normalized_without_empty_segments() {
    assert_eq!(sanitize_id_component("  Model / 32++ "), "MODEL-32");

    let monitor = MonitorIdentity {
        manufacturer_id: "acm".to_owned(),
        product_code: 7,
        model_name: Some("Model / 32++".to_owned()),
        serial_number: Some("SN 12/3".to_owned()),
        numeric_serial: None,
        os_instance_id: None,
    };

    assert_eq!(
        MonitorId::from_identity(&monitor).as_str(),
        "ACM-MODEL-32-SN-12-3"
    );
}
