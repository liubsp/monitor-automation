use std::iter;

pub fn nul_terminated(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(iter::once(0)).collect()
}
