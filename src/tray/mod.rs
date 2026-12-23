//! The tray application: the UI-neutral coordinator with its worker protocol,
//! popup state, settings, startup, and popup policy, plus the native runtime
//! of each system and the CPUI presentation that hosts it.

pub mod coordinator;
pub mod geometry;
pub mod hotkeys;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod popup_policy;
pub mod popup_state;
pub mod popup_view;
pub mod protection_view;
pub mod runtime;
pub mod settings_controller;
pub mod settings_model;
pub mod startup;
pub mod ui;
#[cfg(windows)]
pub mod windows;
pub mod wording;
pub mod worker;

/// The native modules of the system the app is built for, which the
/// presentation uses under the same names on each.
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;
