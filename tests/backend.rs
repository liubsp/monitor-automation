//! The backend code every system can run: the DDC/CI protocol against a
//! simulated display, and EDID parsing.

use monitor_automation::{
    backend::{
        ddcci::{Bus, capabilities, get_vcp_feature, set_vcp_feature},
        edid::{decode_edid_manufacturer, parse_edid_identity},
    },
    identity::MonitorId,
    monitor::DdcValue,
};
use std::{collections::VecDeque, time::Duration};

const INPUT_SOURCE: u8 = 0x60;

/// What the display does with one request instead of answering it.
#[derive(Clone, Copy, Debug)]
enum Fault {
    /// The bus reports a failed write.
    Write,
    /// The bus reports a failed read.
    Read,
    /// The reply arrives with a flipped bit.
    Corrupt,
    /// The display has nothing to say yet.
    Null,
    /// The reply answers a request for another feature.
    Other,
}

/// A display that follows the DDC/CI standard: it takes only well-formed
/// messages, and answers after it had time to.
#[derive(Default)]
struct Display {
    input: u16,
    capabilities: String,
    faults: VecDeque<Fault>,
    reply: Vec<u8>,
    rested: Duration,
    writes: usize,
}

impl Display {
    fn answer(&mut self, payload: &[u8]) {
        let mut reply = vec![0x6e, 0x80 | payload.len() as u8];
        reply.extend(payload);
        reply.push(reply.iter().fold(0x50, |sum, byte| sum ^ byte));
        self.reply = reply;
    }
}

impl Bus for Display {
    fn write(&mut self, message: &[u8]) -> Result<(), String> {
        self.writes += 1;
        let fault = self.faults.pop_front();
        if matches!(fault, Some(Fault::Write)) {
            return Err("synthetic write failure".to_owned());
        }
        let sum = message.iter().fold(0x6e ^ 0x51, |sum, byte| sum ^ byte);
        assert_eq!(sum, 0, "checksum of {message:x?}");
        assert_eq!(usize::from(message[0]), 0x80 | (message.len() - 2));
        self.rested = Duration::ZERO;
        match message[1..message.len() - 1] {
            [0x01, code] => {
                let [high, low] = self.input.to_be_bytes();
                let supported = u8::from(code != INPUT_SOURCE);
                self.answer(&[0x02, supported, code, 0, 0, 0x1b, high, low]);
            }
            [0x03, INPUT_SOURCE, high, low] => self.input = u16::from_be_bytes([high, low]),
            [0xf3, high, low] => {
                let offset = usize::from(u16::from_be_bytes([high, low]));
                let rest = &self.capabilities.as_bytes()[offset..];
                let fragment = &rest[..rest.len().min(32)];
                let payload = [&[0xe3, high, low], fragment].concat();
                self.answer(&payload);
            }
            ref other => panic!("unexpected request {other:x?}"),
        }
        match fault {
            Some(Fault::Read) => self.reply.clear(),
            Some(Fault::Corrupt) => self.reply[5] ^= 0x10,
            Some(Fault::Null) => self.answer(&[]),
            Some(Fault::Other) => self.answer(&[0x02, 0, 0x10, 0, 0, 100, 0, 50]),
            Some(Fault::Write) | None => {}
        }
        Ok(())
    }

    fn read(&mut self, reply: &mut [u8]) -> Result<(), String> {
        assert!(
            self.rested >= Duration::from_millis(40),
            "the standard gives a display 40 ms to answer"
        );
        if self.reply.is_empty() {
            return Err("synthetic read failure".to_owned());
        }
        for (index, byte) in reply.iter_mut().enumerate() {
            *byte = self.reply.get(index).copied().unwrap_or(0);
        }
        Ok(())
    }

    fn pause(&mut self, time: Duration) {
        self.rested += time;
    }
}

#[test]
fn an_input_that_was_set_reads_back() {
    let mut display = Display::default();
    set_vcp_feature(&mut display, INPUT_SOURCE, 0x0112).expect("set");
    assert_eq!(
        get_vcp_feature(&mut display, INPUT_SOURCE).expect("get"),
        DdcValue {
            current: 0x0112,
            maximum: 0x1b,
        }
    );
}

#[test]
fn a_read_survives_every_passing_fault() {
    let mut display = Display {
        input: 0x11,
        faults: [Fault::Corrupt, Fault::Null, Fault::Other, Fault::Read].into(),
        ..Display::default()
    };
    let value = get_vcp_feature(&mut display, INPUT_SOURCE).expect("get");
    assert_eq!(value.current, 0x11);

    display.faults = [Fault::Write].into();
    let value = get_vcp_feature(&mut display, INPUT_SOURCE).expect("get");
    assert_eq!(value.current, 0x11);
}

#[test]
fn a_new_value_is_sent_again_only_when_the_bus_refused_it() {
    let mut display = Display {
        faults: [Fault::Write].into(),
        ..Display::default()
    };
    set_vcp_feature(&mut display, INPUT_SOURCE, 0x0f).expect("set");
    assert_eq!((display.input, display.writes), (0x0f, 2));

    set_vcp_feature(&mut display, INPUT_SOURCE, 0x11).expect("set");
    assert_eq!((display.input, display.writes), (0x11, 3));
}

#[test]
fn a_silent_display_is_told_apart_from_one_that_answers_wrongly() {
    let failing = |fault| Display {
        faults: vec![fault; 100].into(),
        ..Display::default()
    };
    for fault in [Fault::Write, Fault::Read, Fault::Corrupt] {
        let error = get_vcp_feature(&mut failing(fault), INPUT_SOURCE).expect_err("no reply");
        assert!(error.is_no_response(), "{fault:?}: {error}");
    }
    for fault in [Fault::Null, Fault::Other] {
        let error = get_vcp_feature(&mut failing(fault), INPUT_SOURCE).expect_err("no value");
        assert!(!error.is_no_response(), "{fault:?}: {error}");
    }
    let error = set_vcp_feature(&mut failing(Fault::Write), INPUT_SOURCE, 1).expect_err("no bus");
    assert!(error.is_no_response(), "{error}");
}

#[test]
fn a_feature_the_display_refuses_is_an_error_without_a_retry() {
    let mut display = Display::default();
    let error = get_vcp_feature(&mut display, 0x99).expect_err("unsupported");
    assert!(!error.is_no_response());
    assert_eq!(display.writes, 1);
}

#[test]
fn capabilities_are_joined_from_their_fragments() {
    let text = "(prot(monitor)type(lcd)model(SYNTH)cmds(01 02 03 F3)vcp(10 12 60(0F 11 12)))";
    // An exact multiple of a fragment's size still ends with an empty one.
    for length in [1, 32, 64, text.len()] {
        let mut display = Display {
            capabilities: text[..length].to_owned(),
            faults: [Fault::Corrupt].into(),
            ..Display::default()
        };
        assert_eq!(capabilities(&mut display).expect("read"), text[..length]);
    }
}

#[test]
fn the_edid_manufacturer_word_uses_edid_byte_order() {
    assert_eq!(decode_edid_manufacturer(0xB306), "AUS");
}

#[test]
fn synthetic_edid_parses_model_and_text_serial() {
    let bytes = synthetic_edid(Some("SERIAL-ONE"), 65536);

    let identity =
        parse_edid_identity(&bytes, Some("DISPLAY\\ACM1234\\INSTANCE1")).expect("valid EDID");

    assert_eq!(identity.manufacturer_id, "AUS");
    assert_eq!(identity.product_code, 0xAA06);
    assert_eq!(identity.model_name.as_deref(), Some("SYNTH DISPLAY"));
    assert_eq!(identity.serial_number.as_deref(), Some("SERIAL-ONE"));
    assert_eq!(identity.numeric_serial, Some(65536));
}

#[test]
fn edid_without_a_serial_uses_the_supplied_instance_path() {
    let identity = parse_edid_identity(
        &synthetic_edid(None, 0),
        Some("DISPLAY\\ACM1234\\INSTANCE1"),
    )
    .expect("valid EDID");

    assert_eq!(identity.serial_number, None);
    assert_eq!(identity.numeric_serial, Some(0));
    assert_eq!(
        MonitorId::from_identity(&identity).as_str(),
        "AUS-SYNTH-DISPLAY-DISPLAY-ACM1234-INSTANCE1"
    );
}

#[test]
fn monitors_that_nothing_tells_apart_share_a_stable_id() {
    let identity = parse_edid_identity(&synthetic_edid(None, 0), None).expect("valid EDID");
    assert_eq!(
        MonitorId::from_identity(&identity).as_str(),
        "AUS-SYNTH-DISPLAY-UNIDENTIFIED"
    );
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
