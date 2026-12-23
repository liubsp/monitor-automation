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
