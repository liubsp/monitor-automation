use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use thiserror::Error;

const CTRL: u8 = 1 << 0;
const ALT: u8 = 1 << 1;
const SHIFT: u8 = 1 << 2;
const WIN: u8 = 1 << 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Shortcut {
    modifiers: u8,
    key: ShortcutKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ShortcutKey {
    Letter(char),
    Digit(char),
    Function(u8),
}

impl fmt::Display for Shortcut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (modifier, name) in [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WIN, "Win")] {
            if self.modifiers & modifier != 0 {
                formatter.write_str(name)?;
                formatter.write_str("+")?;
            }
        }

        match self.key {
            ShortcutKey::Letter(letter) | ShortcutKey::Digit(letter) => {
                write!(formatter, "{letter}")
            }
            ShortcutKey::Function(number) => write!(formatter, "F{number}"),
        }
    }
}

impl Shortcut {
    pub(crate) const fn has_control(self) -> bool {
        self.modifiers & CTRL != 0
    }

    pub(crate) const fn has_alt(self) -> bool {
        self.modifiers & ALT != 0
    }

    pub(crate) const fn has_shift(self) -> bool {
        self.modifiers & SHIFT != 0
    }

    pub(crate) const fn has_windows(self) -> bool {
        self.modifiers & WIN != 0
    }

    pub(crate) const fn key(self) -> ShortcutKey {
        self.key
    }
}

impl FromStr for Shortcut {
    type Err = ParseShortcutError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parts = value.split('+').collect::<Vec<_>>();
        let (key, modifiers) = parts
            .split_last()
            .ok_or_else(|| ParseShortcutError(value.to_owned()))?;

        let mut modifier_bits = 0;
        for modifier in modifiers {
            let bit = if modifier.eq_ignore_ascii_case("ctrl") {
                CTRL
            } else if modifier.eq_ignore_ascii_case("alt") {
                ALT
            } else if modifier.eq_ignore_ascii_case("shift") {
                SHIFT
            } else if modifier.eq_ignore_ascii_case("win") {
                WIN
            } else {
                return Err(ParseShortcutError(value.to_owned()));
            };

            if modifier_bits & bit != 0 {
                return Err(ParseShortcutError(value.to_owned()));
            }
            modifier_bits |= bit;
        }

        if modifier_bits == 0 {
            return Err(ParseShortcutError(value.to_owned()));
        }

        let key = parse_key(key).ok_or_else(|| ParseShortcutError(value.to_owned()))?;
        Ok(Self {
            modifiers: modifier_bits,
            key,
        })
    }
}

impl Serialize for Shortcut {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Shortcut {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("invalid shortcut '{0}'")]
pub struct ParseShortcutError(String);

fn parse_key(value: &str) -> Option<ShortcutKey> {
    let mut characters = value.chars();
    let first = characters.next()?;
    if characters.next().is_none() {
        if first.is_ascii_alphabetic() {
            return Some(ShortcutKey::Letter(first.to_ascii_uppercase()));
        }
        if first.is_ascii_digit() {
            return Some(ShortcutKey::Digit(first));
        }
        return None;
    }

    // Windows keeps F12 for debuggers.
    let number = value.strip_prefix(['F', 'f'])?.parse::<u8>().ok()?;
    (number != 12 && (1..=24).contains(&number)).then_some(ShortcutKey::Function(number))
}
