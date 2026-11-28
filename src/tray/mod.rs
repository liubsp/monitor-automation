//! Platform-neutral tray worker protocol and popup state.

pub mod settings;
pub mod state;
#[cfg(windows)]
pub mod windows;
pub mod worker;
