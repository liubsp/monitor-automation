//! The DDC/CI protocol over a raw I2C bus, for systems that give no DDC/CI
//! calls of their own: message framing, checksums, and retries.

use crate::monitor::{DdcError, DdcValue};
use std::time::Duration;

/// The I2C address of a display's DDC/CI device.
pub const DISPLAY_ADDRESS: u8 = 0x37;
/// The host's address, which starts every message it sends.
pub const HOST_ADDRESS: u8 = 0x51;

/// `DISPLAY_ADDRESS` as it appears on the wire in a write, and as the source
/// address of a reply.
const DISPLAY_WIRE_ADDRESS: u8 = DISPLAY_ADDRESS << 1;
/// What a reply's checksum starts from: the host's virtual address.
const REPLY_CHECKSUM_SEED: u8 = 0x50;

const GET_VCP: u8 = 0x01;
const GET_VCP_REPLY: u8 = 0x02;
const SET_VCP: u8 = 0x03;
const CAPABILITIES: u8 = 0xf3;
const CAPABILITIES_REPLY: u8 = 0xe3;

/// The most capabilities text one reply carries.
const FRAGMENT: usize = 32;
/// A reply's bytes besides its payload: the address, length, and checksum.
const FRAME: usize = 3;
const VCP_REPLY_LENGTH: usize = 8;
/// Capabilities longer than this are a display repeating itself.
const CAPABILITIES_LIMIT: usize = 16 * 1024;

/// The time a display needs to answer a request or to take a new value.
const SETTLE: Duration = Duration::from_millis(50);
/// Displays drop a message now and then, and another program may use the
/// same bus at the same time.
const ATTEMPTS: u32 = 5;

/// The I2C bus to one display.
pub trait Bus {
    /// Writes `message` to the display after [`HOST_ADDRESS`].
    fn write(&mut self, message: &[u8]) -> Result<(), String>;
    /// Fills `reply` with what the display answers.
    fn read(&mut self, reply: &mut [u8]) -> Result<(), String>;
    fn pause(&mut self, time: Duration);
}

pub fn get_vcp_feature(bus: &mut dyn Bus, code: u8) -> Result<DdcValue, DdcError> {
    exchange(
        bus,
        "reading a VCP feature",
        &[GET_VCP, code],
        VCP_REPLY_LENGTH,
        |payload| match *payload {
            [
                GET_VCP_REPLY,
                result,
                reply_code,
                _,
                max_high,
                max_low,
                high,
                low,
            ] if reply_code == code => Some(if result == 0 {
                Ok(DdcValue {
                    current: u16::from_be_bytes([high, low]),
                    maximum: u16::from_be_bytes([max_high, max_low]),
                })
            } else {
                Err(DdcError::new(format!(
                    "the display doesn't support VCP feature {code:#04x}"
                )))
            }),
            _ => None,
        },
    )?
}

/// Sends the new value. The display doesn't answer, so only the bus can
/// report a failure.
pub fn set_vcp_feature(bus: &mut dyn Bus, code: u8, value: u16) -> Result<(), DdcError> {
    let [high, low] = value.to_be_bytes();
    let message = message(&[SET_VCP, code, high, low]);
    let mut failure = String::new();
    for _ in 0..ATTEMPTS {
        let written = bus.write(&message);
        bus.pause(SETTLE);
        match written {
            Ok(()) => return Ok(()),
            Err(error) => failure = error,
        }
    }
    Err(DdcError::no_response(format!(
        "setting a VCP feature failed: {failure}"
    )))
}

/// The whole capabilities string, which the display sends in fragments until
/// an empty one.
pub fn capabilities(bus: &mut dyn Bus) -> Result<String, DdcError> {
    let mut text = Vec::new();
    while text.len() < CAPABILITIES_LIMIT {
        let [high, low] = (text.len() as u16).to_be_bytes();
        let fragment = exchange(
            bus,
            "reading the capabilities",
            &[CAPABILITIES, high, low],
            FRAGMENT + 3,
            |payload| match payload {
                [CAPABILITIES_REPLY, reply_high, reply_low, fragment @ ..]
                    if (*reply_high, *reply_low) == (high, low) =>
                {
                    Some(fragment.to_vec())
                }
                _ => None,
            },
        )?;
        if fragment.is_empty() {
            while text.last() == Some(&0) {
                text.pop();
            }
            return Ok(String::from_utf8_lossy(&text).into_owned());
        }
        text.extend(fragment);
    }
    Err(DdcError::new("the display's capabilities never end"))
}

/// Sends `request` until `accept` takes the payload of a well-formed reply,
/// of at most `length` bytes.
fn exchange<T>(
    bus: &mut dyn Bus,
    operation: &str,
    request: &[u8],
    length: usize,
    accept: impl Fn(&[u8]) -> Option<T>,
) -> Result<T, DdcError> {
    let request = message(request);
    let mut reply = vec![0; length + FRAME];
    let mut answered = false;
    let mut failure = String::new();
    for attempt in 0..ATTEMPTS {
        if attempt != 0 {
            bus.pause(SETTLE);
        }
        reply.fill(0);
        let read = bus.write(&request).and_then(|()| {
            bus.pause(SETTLE);
            bus.read(&mut reply)
        });
        failure = match read {
            Err(error) => error,
            Ok(()) => match payload(&reply) {
                Some(payload) => {
                    answered = true;
                    if let Some(value) = accept(payload) {
                        return Ok(value);
                    }
                    "the display sent an unexpected reply".to_owned()
                }
                None => "the display sent no valid reply".to_owned(),
            },
        };
    }
    let message = format!("{operation} failed: {failure}");
    Err(if answered {
        DdcError::new(message)
    } else {
        DdcError::no_response(message)
    })
}

/// A message as it follows [`HOST_ADDRESS`]: length, payload, checksum.
fn message(payload: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(payload.len() + 2);
    message.push(0x80 | payload.len() as u8);
    message.extend(payload);
    message.push(checksum(DISPLAY_WIRE_ADDRESS ^ HOST_ADDRESS, &message));
    message
}

/// The payload of a well-formed reply; empty for the null message a display
/// sends when it has nothing to say yet.
fn payload(reply: &[u8]) -> Option<&[u8]> {
    let [DISPLAY_WIRE_ADDRESS, length, ..] = *reply else {
        return None;
    };
    let end = 2 + usize::from(length & 0x7f);
    let valid = length & 0x80 != 0
        && reply.get(end) == Some(&checksum(REPLY_CHECKSUM_SEED, reply.get(..end)?));
    valid.then(|| &reply[2..end])
}

fn checksum(seed: u8, bytes: &[u8]) -> u8 {
    bytes.iter().fold(seed, |sum, byte| sum ^ byte)
}
