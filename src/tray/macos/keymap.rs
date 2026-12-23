//! Which key of the keyboard a shortcut's letter, digit, or function key is.

use crate::shortcut::{Shortcut, ShortcutKey};
use objc2_core_foundation::{CFData, CFRetained, CFString, CFType};
use std::{
    ffi::c_void,
    ptr::{self, NonNull},
};

/// The key codes of F1 to F20; no Mac keyboard has more.
const FUNCTION_KEYS: [u16; 20] = [
    122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
];
/// The digit row, from 0 to 9, whose place no layout changes.
const DIGIT_KEYS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
/// The letters' places on a U.S. keyboard, from A to Z.
const US_LETTER_KEYS: [u16; 26] = [
    0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6,
];
/// The key codes of the main block, which holds every letter.
const MAIN_BLOCK: std::ops::RangeInclusive<u16> = 0..=50;

const BACKSPACE: u16 = 51;
const ESCAPE: u16 = 53;
const FORWARD_DELETE: u16 = 117;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *mut CFType;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const CFData;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const c_void,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead_keys: *mut u32,
        capacity: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
}

/// The code of `shortcut`'s key in the current keyboard layout, or `None` for
/// a function key Macs don't have. A letter takes the main thread, the only
/// one macOS reads the layout on.
#[must_use]
pub fn key_code(shortcut: Shortcut) -> Option<u16> {
    match shortcut.key() {
        ShortcutKey::Letter(letter) => letter_code(&layout_letters(), letter),
        ShortcutKey::Digit(digit) => DIGIT_KEYS.get(digit.to_digit(10)? as usize).copied(),
        ShortcutKey::Function(number) => FUNCTION_KEYS
            .get(usize::from(number).checked_sub(1)?)
            .copied(),
    }
}

/// The Windows virtual-key code shortcut capture knows `code` by, or 0 for a
/// key it has no use for. A letter takes the main thread, as in [`key_code`].
#[must_use]
pub fn virtual_key(code: u16) -> u32 {
    let position = |keys: &[u16]| keys.iter().position(|key| *key == code).map(|at| at as u32);
    match code {
        BACKSPACE => 0x08,
        ESCAPE => 0x1b,
        FORWARD_DELETE => 0x2e,
        _ => position(&DIGIT_KEYS)
            .map(|digit| 0x30 + digit)
            .or_else(|| position(&FUNCTION_KEYS).map(|key| 0x70 + key))
            .or_else(|| {
                let letters = layout_letters();
                ('A'..='Z')
                    .find(|letter| letter_code(&letters, *letter) == Some(code))
                    .map(u32::from)
            })
            .unwrap_or(0),
    }
}

/// The key that types `letter` in a layout that types `letters`, or its U.S.
/// place when it types that letter no other way or was unreadable.
fn letter_code(letters: &[(char, u16)], letter: char) -> Option<u16> {
    let us = *US_LETTER_KEYS.get((letter as usize).checked_sub('A' as usize)?)?;
    Some(
        letters
            .iter()
            .find(|(typed, _)| *typed == letter)
            .map_or(us, |(_, code)| *code),
    )
}

/// The letters the main block types without modifiers, in capitals. A layout
/// without Latin letters, such as a Cyrillic one, has a Latin one behind it.
fn layout_letters() -> Vec<(char, u16)> {
    // SAFETY: the source is owned here, and its layout data, checked for
    // null, lives as long as it does.
    unsafe {
        let Some(source) = NonNull::new(TISCopyCurrentASCIICapableKeyboardLayoutInputSource())
        else {
            return Vec::new();
        };
        let source = CFRetained::from_raw(source);
        let Some(layout) =
            TISGetInputSourceProperty(&source, kTISPropertyUnicodeKeyLayoutData).as_ref()
        else {
            return Vec::new();
        };
        MAIN_BLOCK
            .filter_map(|code| {
                let typed = typed(layout, code)?.to_ascii_uppercase();
                typed.is_ascii_uppercase().then_some((typed, code))
            })
            .collect()
    }
}

/// The one character `code` types without modifiers.
///
/// # Safety
///
/// `layout` holds a keyboard layout.
unsafe fn typed(layout: &CFData, code: u16) -> Option<char> {
    const KEY_DOWN: u16 = 0;
    const NO_DEAD_KEYS: u32 = 1;
    let mut text = [0_u16; 4];
    let mut length = 0;
    let mut dead_keys = 0;
    // SAFETY: the layout is the caller's word, and the buffer has the
    // capacity given.
    let status = unsafe {
        UCKeyTranslate(
            layout.byte_ptr().cast(),
            code,
            KEY_DOWN,
            0,
            u32::from(LMGetKbdType()),
            NO_DEAD_KEYS,
            ptr::from_mut(&mut dead_keys),
            text.len(),
            &mut length,
            text.as_mut_ptr(),
        )
    };
    (status == 0 && length == 1).then(|| char::from_u32(u32::from(text[0])))?
}
