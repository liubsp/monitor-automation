mod hotkeys;
mod keep_awake;
#[cfg(target_os = "macos")]
mod macos;
mod placement;
mod popup;
mod popup_state;
mod popup_view;
mod protection;
mod runtime;
mod settings_controller;
mod settings_model;
mod settings_window;
#[cfg(windows)]
mod startup;
mod support;
mod wording;
mod worker;
