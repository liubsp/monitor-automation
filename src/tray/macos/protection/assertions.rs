//! What processes ask of the power management, as `pmset -g assertions`
//! lists it.

use objc2::{rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::ptr;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMCopyAssertionsByProcess(assertions: *mut *mut NSDictionary) -> i32;
}

/// The requests that keep the displays on.
const DISPLAY: [&str; 2] = ["PreventUserIdleDisplaySleep", "NoDisplaySleepAssertion"];
/// Tells that somebody uses the computer. An app may say so itself, which
/// keeps the displays on as well.
const ACTIVE: &str = "UserIsActive";
/// The processes that say so for real input, which is looked at directly.
const INPUT: [&str; 4] = ["WindowServer", "powerd", "hidd", "loginwindow"];
/// Asks for every process that plays or records sound.
const AUDIO: &str = "coreaudiod";

pub struct Request {
    pub process: i32,
    /// What the process calls it.
    pub name: String,
}

#[derive(Default)]
pub struct Assertions {
    /// Keep the displays on.
    pub display: Vec<Request>,
    /// The processes that play sound.
    pub sounding: Vec<i32>,
}

impl Assertions {
    /// None at all when the system doesn't tell.
    #[must_use]
    pub fn read() -> Self {
        let mut list = ptr::null_mut();
        // SAFETY: on success the call writes a dictionary this owns.
        let list = unsafe {
            if IOPMCopyAssertionsByProcess(&mut list) != 0 {
                return Self::default();
            }
            Retained::from_raw(list)
        };
        list.map_or_else(Self::default, |list| Self::of(&list))
    }

    /// From a list of each process's assertions, by process.
    #[must_use]
    pub fn of(list: &NSDictionary) -> Self {
        let mut found = Self::default();
        for (process, assertions) in entries(list) {
            let (Some(process), Ok(assertions)) = (
                process.downcast_ref::<NSNumber>().map(NSNumber::intValue),
                assertions.downcast::<NSArray>(),
            ) else {
                continue;
            };
            for assertion in assertions.iter() {
                if let Ok(assertion) = assertion.downcast::<NSDictionary>() {
                    found.add(process, &assertion);
                }
            }
        }
        found
    }

    fn add(&mut self, process: i32, assertion: &NSDictionary) {
        if number(assertion, "AssertLevel") == Some(0) {
            return;
        }
        let owner = text(assertion, "Process Name").unwrap_or_default();
        let kind = text(assertion, "AssertType").unwrap_or_default();
        let process = number(assertion, "AssertionOnBehalfOfPID").unwrap_or(process);
        if DISPLAY.contains(&kind.as_str()) || (kind == ACTIVE && !INPUT.contains(&owner.as_str()))
        {
            self.display.push(Request {
                process,
                name: text(assertion, "AssertName").unwrap_or_default(),
            });
        } else if owner == AUDIO && plays(assertion) {
            self.sounding.push(process);
        }
    }
}

/// Whether the sound goes out, rather than in as from a microphone.
fn plays(assertion: &NSDictionary) -> bool {
    value(assertion, "ResourcesUsed")
        .and_then(|resources| resources.downcast::<NSArray>().ok())
        .is_some_and(|resources| {
            resources.iter().any(|resource| {
                resource
                    .downcast_ref::<NSString>()
                    .is_some_and(|name| name.to_string() == "audio-out")
            })
        })
}

fn entries(
    dictionary: &NSDictionary,
) -> impl Iterator<Item = (Retained<AnyObject>, Retained<AnyObject>)> {
    let (keys, values) = dictionary.to_vecs();
    keys.into_iter().zip(values)
}

pub(super) fn value(dictionary: &NSDictionary, key: &str) -> Option<Retained<AnyObject>> {
    dictionary.objectForKey(&NSString::from_str(key))
}

pub(super) fn number(dictionary: &NSDictionary, key: &str) -> Option<i32> {
    let value = value(dictionary, key)?;
    Some(value.downcast_ref::<NSNumber>()?.intValue())
}

pub(super) fn text(dictionary: &NSDictionary, key: &str) -> Option<String> {
    let value = value(dictionary, key)?;
    Some(value.downcast_ref::<NSString>()?.to_string())
}
