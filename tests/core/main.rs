//! Everything but the tray app and OLED protection, on synthetic monitors.

mod app;
mod backend;
mod cli;
mod config;
mod identity;
#[cfg(windows)]
mod windows_topology;
