//! The connected monitors as each system lists them, and the DDC/CI and EDID
//! formats the systems share.

pub mod ddcci;
pub mod edid;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "macos")]
pub use macos::enumerate;
#[cfg(windows)]
pub use windows::enumerate;
