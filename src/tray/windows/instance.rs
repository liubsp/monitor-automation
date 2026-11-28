use super::wide::nul_terminated;
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{CreateMutexW, GetCurrentProcessId, ReleaseMutex},
        },
    },
    core::{PCWSTR, Result},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceState {
    Acquired,
    AlreadyRunning,
}

impl InstanceState {
    #[must_use]
    pub fn name_for_session(session_id: u32) -> String {
        format!(r"Local\monitor-automation-tray-{session_id}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupAction {
    InitializeUi,
    Exit,
}

#[must_use]
pub fn startup_action(state: InstanceState) -> StartupAction {
    match state {
        InstanceState::Acquired => StartupAction::InitializeUi,
        InstanceState::AlreadyRunning => StartupAction::Exit,
    }
}

pub struct InstanceMutex {
    handle: HANDLE,
}

impl InstanceMutex {
    pub fn claim() -> Result<(InstanceState, Option<Self>)> {
        let mut session_id = 0;
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session_id) }?;
        let name = nul_terminated(&InstanceState::name_for_session(session_id));
        let handle = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }?;
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_running {
            unsafe { CloseHandle(handle) }?;
            Ok((InstanceState::AlreadyRunning, None))
        } else {
            Ok((InstanceState::Acquired, Some(Self { handle })))
        }
    }
}

impl Drop for InstanceMutex {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(self.handle) };
        let _ = unsafe { CloseHandle(self.handle) };
    }
}
