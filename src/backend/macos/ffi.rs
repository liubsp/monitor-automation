//! The IOKit and CoreGraphics calls behind the backend, with their objects
//! released on drop.

use super::BackendError;
use objc2_core_foundation::{CFData, CFDictionary, CFRetained, CFString, CFType};
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::{self, NonNull},
};

const SUCCESS: i32 = 0;
const SERVICE_PLANE: &CStr = c"IOService";
/// The size of IOKit's `io_string_t`.
const PATH_LENGTH: usize = 512;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(port: u32, matching: *mut c_void, iterator: *mut u32) -> i32;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IORegistryEntryGetPath(entry: u32, plane: *const c_char, path: *mut c_char) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: &CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut CFType;

    // Private, but exported by IOKit.
    fn IOAVServiceCreateWithService(allocator: *const c_void, service: u32) -> *mut CFType;
    fn IOAVServiceCopyEDID(service: &CFType, edid: *mut *mut CFData) -> i32;
    fn IOAVServiceReadI2C(
        service: &CFType,
        address: u32,
        offset: u32,
        buffer: *mut c_void,
        length: u32,
    ) -> i32;
    fn IOAVServiceWriteI2C(
        service: &CFType,
        address: u32,
        offset: u32,
        buffer: *const c_void,
        length: u32,
    ) -> i32;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetOnlineDisplayList(capacity: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayVendorNumber(display: u32) -> u32;
    fn CGDisplayModelNumber(display: u32) -> u32;
    fn CGDisplaySerialNumber(display: u32) -> u32;
    fn CGDisplayIsBuiltin(display: u32) -> u32;
    fn CGDisplayMirrorsDisplay(display: u32) -> u32;
}

fn check(operation: &'static str, code: i32) -> Result<(), BackendError> {
    if code == SUCCESS {
        Ok(())
    } else {
        Err(BackendError { operation, code })
    }
}

/// A display macOS shows a picture on or could.
#[derive(Clone, Copy)]
pub struct OnlineDisplay {
    pub id: u32,
    /// The display whose picture it shows: itself, unless it mirrors another.
    pub shows: u32,
    pub vendor: u32,
    pub product: u32,
    pub serial: u32,
    pub built_in: bool,
}

pub fn online_displays() -> Result<Vec<OnlineDisplay>, BackendError> {
    let mut ids = [0; 32];
    let mut count = 0;
    // SAFETY: the array holds as many IDs as the capacity says.
    let status = unsafe { CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    check("CGGetOnlineDisplayList", status)?;
    Ok(ids
        .into_iter()
        .take(count as usize)
        // SAFETY: these take any display ID.
        .map(|id| unsafe {
            OnlineDisplay {
                id,
                shows: match CGDisplayMirrorsDisplay(id) {
                    0 => id,
                    mirrored => mirrored,
                },
                vendor: CGDisplayVendorNumber(id),
                product: CGDisplayModelNumber(id),
                serial: CGDisplaySerialNumber(id),
                built_in: CGDisplayIsBuiltin(id) != 0,
            }
        })
        .collect())
}

/// An I/O registry entry or iterator.
pub struct RegistryEntry(u32);

impl Drop for RegistryEntry {
    fn drop(&mut self) {
        // SAFETY: the object is owned and released once.
        unsafe { IOObjectRelease(self.0) };
    }
}

/// The registry's services of `class` and the classes derived from it.
pub fn services(class: &CStr) -> Result<Vec<RegistryEntry>, BackendError> {
    let mut iterator = 0;
    // SAFETY: the call consumes the matching dictionary and writes an
    // iterator this owns.
    let status = unsafe {
        IOServiceGetMatchingServices(0, IOServiceMatching(class.as_ptr()), &mut iterator)
    };
    check("IOServiceGetMatchingServices", status)?;
    let iterator = RegistryEntry(iterator);
    Ok(std::iter::from_fn(|| {
        // SAFETY: the iterator is valid, and each entry it gives is owned.
        let entry = unsafe { IOIteratorNext(iterator.0) };
        (entry != 0).then_some(RegistryEntry(entry))
    })
    .collect())
}

impl RegistryEntry {
    pub fn path(&self) -> Option<String> {
        let mut path = [0 as c_char; PATH_LENGTH];
        // SAFETY: the buffer has the size the call requires, and holds a
        // terminated string when it succeeds.
        unsafe {
            (IORegistryEntryGetPath(self.0, SERVICE_PLANE.as_ptr(), path.as_mut_ptr()) == SUCCESS)
                .then(|| CStr::from_ptr(path.as_ptr()).to_string_lossy().into_owned())
        }
    }

    /// The string property at `keys`: a property, then keys into the
    /// dictionaries it holds.
    pub fn string(&self, keys: &[&'static str]) -> Option<String> {
        let (property, nested) = keys.split_first()?;
        // SAFETY: the call returns null or an object this owns.
        let mut value = unsafe {
            CFRetained::from_raw(NonNull::new(IORegistryEntryCreateCFProperty(
                self.0,
                &CFString::from_static_str(property),
                ptr::null(),
                0,
            ))?)
        };
        for key in nested {
            let dictionary = value.downcast::<CFDictionary>().ok()?;
            let key = CFString::from_static_str(key);
            // SAFETY: registry dictionaries have string keys and hold
            // CoreFoundation objects, retained here before the dictionary goes.
            value = unsafe {
                let found = dictionary.value(ptr::from_ref::<CFString>(&key).cast());
                CFRetained::retain(NonNull::new(found.cast_mut().cast::<CFType>())?)
            };
        }
        Some(value.downcast_ref::<CFString>()?.to_string())
    }
}

/// The connection to an external display.
pub struct AvService(CFRetained<CFType>);

impl AvService {
    pub fn open(entry: &RegistryEntry) -> Option<Self> {
        // SAFETY: the call returns null or an object this owns.
        unsafe {
            let service = IOAVServiceCreateWithService(ptr::null(), entry.0);
            Some(Self(CFRetained::from_raw(NonNull::new(service)?)))
        }
    }

    /// The display's EDID, or `None` when no display answers.
    pub fn edid(&self) -> Option<Vec<u8>> {
        let mut edid = ptr::null_mut();
        // SAFETY: on success the call writes null or data this owns.
        unsafe {
            let status = IOAVServiceCopyEDID(&self.0, &mut edid);
            let edid = CFRetained::from_raw(NonNull::new(edid)?);
            (status == SUCCESS && !edid.is_empty()).then(|| edid.to_vec())
        }
    }

    pub fn write_i2c(&self, address: u8, offset: u8, data: &[u8]) -> Result<(), BackendError> {
        // SAFETY: the buffer is readable for the length given.
        let status = unsafe {
            IOAVServiceWriteI2C(
                &self.0,
                address.into(),
                offset.into(),
                data.as_ptr().cast(),
                data.len() as u32,
            )
        };
        check("IOAVServiceWriteI2C", status)
    }

    pub fn read_i2c(&self, address: u8, offset: u8, data: &mut [u8]) -> Result<(), BackendError> {
        // SAFETY: the buffer is writable for the length given.
        let status = unsafe {
            IOAVServiceReadI2C(
                &self.0,
                address.into(),
                offset.into(),
                data.as_mut_ptr().cast(),
                data.len() as u32,
            )
        };
        check("IOAVServiceReadI2C", status)
    }
}
