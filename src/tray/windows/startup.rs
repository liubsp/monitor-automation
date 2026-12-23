//! Start with Windows: the app's entry among those Windows runs at sign-in.

use crate::tray::startup::{StartupState, StartupTarget};
use std::{
    ffi::{OsStr, OsString},
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "Monitor Automation";

pub trait StartupStore {
    fn read(&self) -> Result<Option<OsString>, String>;
    fn write(&mut self, command: &OsStr) -> Result<(), String>;
    fn remove(&mut self) -> Result<(), String>;
}

pub struct Startup<Store> {
    store: Store,
    executable: PathBuf,
}

impl<Store> Startup<Store> {
    #[must_use]
    pub fn new(store: Store, executable: PathBuf) -> Self {
        Self { store, executable }
    }
}

impl<Store> StartupTarget for Startup<Store>
where
    Store: StartupStore,
{
    fn state(&self) -> Result<StartupState, String> {
        let Some(command) = self.store.read()? else {
            return Ok(StartupState::Disabled);
        };
        let expected = quoted_command(&self.executable);
        if os_str_eq_ignore_ascii_case(&command, &expected) {
            return Ok(StartupState::Enabled);
        }
        if command_path(&command)
            .and_then(|path| path.file_name().map(OsStr::to_os_string))
            .zip(self.executable.file_name())
            .is_some_and(|(actual, expected)| os_str_eq_ignore_ascii_case(&actual, expected))
        {
            Ok(StartupState::StaleApplicationPath)
        } else {
            Ok(StartupState::ForeignValue)
        }
    }

    fn enable(&mut self) -> Result<StartupState, String> {
        let command = quoted_command(&self.executable);
        self.store.write(&command)?;
        let state = self.state()?;
        if state == StartupState::Enabled {
            Ok(state)
        } else {
            Err(format!(
                "failed to verify startup enable; read-back state was {state:?}"
            ))
        }
    }

    fn disable(&mut self) -> Result<StartupState, String> {
        match self.state()? {
            StartupState::Disabled => {}
            StartupState::Enabled
            | StartupState::StaleApplicationPath
            | StartupState::NeedsApproval => self.store.remove()?,
            StartupState::ForeignValue => {
                return Err("refusing to remove a foreign startup value".to_owned());
            }
        }
        let state = self.state()?;
        if state == StartupState::Disabled {
            Ok(state)
        } else {
            Err(format!(
                "failed to verify startup disable; read-back state was {state:?}"
            ))
        }
    }
}

/// The `Monitor Automation` value under the current user's Run key.
pub struct WindowsRunStore;

impl StartupStore for WindowsRunStore {
    fn read(&self) -> Result<Option<OsString>, String> {
        let Some(key) = open_run_key(KEY_READ)? else {
            return Ok(None);
        };
        match key.get_value(RUN_VALUE_NAME) {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("failed to read startup registry value: {error}")),
        }
    }

    fn write(&mut self, command: &OsStr) -> Result<(), String> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE)
            .map_err(|error| format!("failed to create per-user startup registry key: {error}"))?;
        key.set_value(RUN_VALUE_NAME, &command)
            .map_err(|error| format!("failed to write startup registry value: {error}"))
    }

    fn remove(&mut self) -> Result<(), String> {
        let Some(key) = open_run_key(KEY_READ | KEY_WRITE)? else {
            return Ok(());
        };
        match key.delete_value(RUN_VALUE_NAME) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("failed to remove startup registry value: {error}")),
        }
    }
}

pub fn current_startup() -> Result<Startup<WindowsRunStore>, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("failed to locate the tray executable: {error}"))?;
    Ok(Startup::new(WindowsRunStore, executable))
}

fn open_run_key(flags: u32) -> Result<Option<RegKey>, String> {
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, flags) {
        Ok(key) => Ok(Some(key)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "failed to open per-user startup registry key: {error}"
        )),
    }
}

fn quoted_command(executable: &Path) -> OsString {
    let mut command = Vec::with_capacity(executable.as_os_str().encode_wide().count() + 2);
    command.push(u16::from(b'"'));
    command.extend(executable.as_os_str().encode_wide());
    command.push(u16::from(b'"'));
    OsString::from_wide(&command)
}

fn command_path(command: &OsStr) -> Option<PathBuf> {
    let command = command.encode_wide().collect::<Vec<_>>();
    (command.len() >= 3
        && command.first() == Some(&u16::from(b'"'))
        && command.last() == Some(&u16::from(b'"')))
    .then(|| PathBuf::from(OsString::from_wide(&command[1..command.len() - 1])))
}

fn os_str_eq_ignore_ascii_case(left: &OsStr, right: &OsStr) -> bool {
    left.encode_wide()
        .map(ascii_lowercase)
        .eq(right.encode_wide().map(ascii_lowercase))
}

fn ascii_lowercase(unit: u16) -> u16 {
    if unit >= u16::from(b'A') && unit <= u16::from(b'Z') {
        unit + u16::from(b'a' - b'A')
    } else {
        unit
    }
}
