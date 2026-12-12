//! The tray application: the UI-neutral coordinator with its worker protocol,
//! popup state, settings, startup, and popup policy, plus the Windows native
//! runtime and the CPUI presentation that hosts it.

pub mod coordinator;
pub mod geometry;
pub mod popup_policy;
pub mod popup_view;
pub mod settings;
pub mod settings_model;
pub mod startup;
pub mod state;
#[cfg(windows)]
pub mod ui;
#[cfg(windows)]
pub mod windows;
pub mod worker;
