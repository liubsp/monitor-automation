//! Everything but the tray app and OLED protection, on synthetic monitors.

mod backend;
mod cli;
mod config;
mod identity;
mod inputs;
mod profiles;
mod service;
mod support;
#[cfg(windows)]
mod windows_topology;
