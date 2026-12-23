//! Reading the MCCS capabilities string a monitor reports over DDC/CI.

use crate::input::INPUT_SOURCE;

/// What a capabilities string says about input switching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputValues {
    /// The input source values in the `60` entry of the `vcp(...)` list, in
    /// the order the monitor reports them.
    Listed(Vec<u8>),
    /// The capabilities are well formed and report no input values: there is
    /// no `vcp(...)` list, it has no `60` entry, or the entry lists no values.
    NotReported,
    /// No usable input list was found and the capabilities aren't well
    /// formed: the `60` entry is malformed, or the text may be cut short or
    /// garbled, so reading them again may succeed.
    Unreadable,
}

/// Reads the inputs a capabilities string reports. Entries other than `60`
/// that can't be parsed are skipped; the `60` entry itself must be well
/// formed, so its values are never guessed at.
#[must_use]
pub fn input_values(capabilities: &str) -> InputValues {
    let body = match vcp_section(capabilities) {
        Section::Found(body) => body,
        Section::Missing => return InputValues::NotReported,
        Section::Unclosed => return InputValues::Unreadable,
    };
    let (tokens, mut clean) = tokens(body);
    let (entry, entries_clean) = entry_values(&tokens, INPUT_SOURCE);
    clean &= entries_clean;
    let values = match entry {
        Entry::Values(values) => values,
        Entry::Missing if clean => return InputValues::NotReported,
        Entry::Missing | Entry::Malformed => return InputValues::Unreadable,
    };
    let mut inputs = Vec::new();
    for value in values {
        if !inputs.contains(&value) {
            inputs.push(value);
        }
    }
    if !inputs.is_empty() {
        InputValues::Listed(inputs)
    } else if clean {
        InputValues::NotReported
    } else {
        InputValues::Unreadable
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Byte(u8),
    /// Text that isn't a run of hex byte pairs or a group marker.
    Junk,
    Open,
    Close,
}

enum Section<'a> {
    Found(&'a str),
    Missing,
    Unclosed,
}

/// The text inside the top-level `vcp(...)` section.
fn vcp_section(capabilities: &str) -> Section<'_> {
    let bytes = capabilities.as_bytes();
    let start = (0..bytes.len()).find_map(|index| {
        let key = bytes.get(index..index + 3)?;
        let preceded_by_name = index > 0 && is_name_byte(bytes[index - 1]);
        if !key.eq_ignore_ascii_case(b"vcp") || preceded_by_name {
            return None;
        }
        let rest = &capabilities[index + 3..];
        let after_space = rest.trim_start();
        after_space
            .starts_with('(')
            .then(|| capabilities.len() - after_space.len() + 1)
    });
    let Some(start) = start else {
        return Section::Missing;
    };

    let mut depth = 0_usize;
    for (offset, character) in capabilities[start..].char_indices() {
        match character {
            '(' => depth += 1,
            ')' if depth == 0 => return Section::Found(&capabilities[start..start + offset]),
            ')' => depth -= 1,
            _ => {}
        }
    }
    Section::Unclosed
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Splits a `vcp(...)` body into codes, values, and group markers, and says
/// whether every part parsed. Hex digits pair into bytes whether or not the
/// monitor separates them with spaces; a word that doesn't is one `Junk`.
fn tokens(body: &str) -> (Vec<Token>, bool) {
    let mut tokens = Vec::new();
    let mut clean = true;
    let mut word = String::new();
    for character in body.chars().chain([' ']) {
        if character.is_ascii_alphanumeric() {
            word.push(character);
            continue;
        }
        if !word.is_empty() {
            match hex_pairs(&word) {
                Some(bytes) => tokens.extend(bytes.into_iter().map(Token::Byte)),
                None => {
                    tokens.push(Token::Junk);
                    clean = false;
                }
            }
            word.clear();
        }
        match character {
            '(' => tokens.push(Token::Open),
            ')' => tokens.push(Token::Close),
            character if character.is_whitespace() => {}
            _ => {
                tokens.push(Token::Junk);
                clean = false;
            }
        }
    }
    (tokens, clean)
}

fn hex_pairs(word: &str) -> Option<Vec<u8>> {
    if !word.len().is_multiple_of(2) {
        return None;
    }
    word.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

enum Entry {
    Values(Vec<u8>),
    Missing,
    Malformed,
}

/// The values in the group that follows `code` at the top level, and whether
/// every other top-level entry was well formed. Junk and stray groups are
/// skipped, keeping track of nesting.
fn entry_values(tokens: &[Token], code: u8) -> (Entry, bool) {
    let mut clean = true;
    let mut found = None;
    let mut index = 0;
    while index < tokens.len() {
        let entry = match tokens[index] {
            Token::Byte(entry) => Some(entry),
            Token::Junk | Token::Open | Token::Close => {
                clean = false;
                None
            }
        };
        if tokens[index] != Token::Open {
            index += 1;
        }
        let group = if tokens.get(index) == Some(&Token::Open) {
            let Some(end) = group_end(tokens, index) else {
                return (Entry::Malformed, false);
            };
            let group = &tokens[index + 1..end];
            index = end + 1;
            Some(group)
        } else {
            None
        };
        if entry == Some(code) && found.is_none() {
            let values = group
                .unwrap_or_default()
                .iter()
                .map(|token| match *token {
                    Token::Byte(value) => Some(value),
                    Token::Junk | Token::Open | Token::Close => None,
                })
                .collect::<Option<Vec<_>>>();
            found = Some(values.map_or(Entry::Malformed, Entry::Values));
        }
    }
    let entry = found.unwrap_or(Entry::Missing);
    let clean = clean && !matches!(entry, Entry::Malformed);
    (entry, clean)
}

/// The index of the `Close` that matches the `Open` at `open`.
fn group_end(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Open => depth += 1,
            Token::Close => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            Token::Byte(_) | Token::Junk => {}
        }
    }
    None
}
