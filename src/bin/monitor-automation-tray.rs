#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use monitor_automation::tray::{
        ui,
        windows::{instance::InstanceMutex, runtime},
    };

    let log = runtime::log_from_environment();
    let result = runtime::launch(
        || {
            InstanceMutex::claim()
                .map_err(|error| format!("failed to claim tray instance: {error}"))
        },
        runtime::notify_running_instance,
        || ui::run(log),
    );
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            runtime::show_error(&error);
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("monitor-automation-tray is only available on Windows");
}
