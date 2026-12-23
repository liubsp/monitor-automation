#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
use monitor_automation::tray::macos::{instance::InstanceLock as Instance, runtime as native};
#[cfg(windows)]
use monitor_automation::tray::windows::{instance::InstanceMutex as Instance, runtime as native};
use monitor_automation::tray::{runtime, ui};
use std::process::ExitCode;

fn main() -> ExitCode {
    let log = runtime::log_from_environment();
    let result = runtime::launch(
        || Instance::claim().map_err(|error| format!("failed to claim tray instance: {error}")),
        native::notify_running_instance,
        || ui::run(log),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            native::show_error(&error);
            ExitCode::FAILURE
        }
    }
}
