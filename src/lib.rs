//! The library behind both programs: monitor inputs over DDC/CI, OLED
//! protection, the command line, and the tray app.

pub mod app;
pub mod backend;
pub mod capabilities;
pub mod cli;
pub mod config;
pub mod identity;
pub mod input;
pub mod monitor;
pub mod profile;
pub mod protection;
pub mod shortcut;
pub mod tray;
