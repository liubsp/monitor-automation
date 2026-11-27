use monitor_automation::{
    cli::run, config::ConfigStore, monitor::DetectedMonitor, profile::ProfileRegistry,
};
use std::{io, process::ExitCode};

fn main() -> ExitCode {
    let store = match ConfigStore::from_default_location() {
        Ok(store) => store,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let code = run(
        std::env::args_os(),
        &store,
        || {
            Err::<Vec<DetectedMonitor>, _>(
                "the Windows monitor backend is not available in this build",
            )
        },
        ProfileRegistry::default(),
        &mut stdout,
        &mut stderr,
    );
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
