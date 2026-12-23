//! Only one tray app runs for each settings file.

use crate::config::ConfigStore;
use std::{
    fs::{self, File, TryLockError},
    path::Path,
};

/// A lock on a file beside the settings file, which the system releases when
/// the process ends in any way.
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// The lock that marks this user's instance, or `None` when another
    /// instance already holds it.
    pub fn claim() -> Result<Option<Self>, String> {
        let store = ConfigStore::from_environment()
            .map_err(|error| format!("failed to locate the settings file: {error}"))?;
        Self::claim_at(&store.path().with_file_name("tray.lock"))
            .map_err(|error| format!("failed to lock the tray instance: {error}"))
    }

    /// The lock on the file at `path`, which is created where there is none.
    pub fn claim_at(path: &Path) -> std::io::Result<Option<Self>> {
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}
