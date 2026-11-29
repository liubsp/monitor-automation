//! Platform-neutral tray worker protocol and popup state.

pub mod coordinator;
pub mod popup_policy;
pub mod settings;
pub mod settings_model;
pub mod startup;
pub mod state;
#[cfg(windows)]
pub mod windows;
pub mod worker;
