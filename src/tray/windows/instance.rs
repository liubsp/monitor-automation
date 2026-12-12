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

pub struct InstanceMutex {
    handle: HANDLE,
}

impl InstanceMutex {
    /// The mutex that marks this sign-in session's instance, or `None` when
    /// another instance already holds it.
    pub fn claim() -> Result<Option<Self>> {
        let mut session_id = 0;
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session_id) }?;
        let name = nul_terminated(&format!(r"Local\monitor-automation-tray-{session_id}"));
        let handle = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }?;
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_running {
            unsafe { CloseHandle(handle) }?;
            Ok(None)
        } else {
            Ok(Some(Self { handle }))
        }
    }
}

impl Drop for InstanceMutex {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(self.handle) };
        let _ = unsafe { CloseHandle(self.handle) };
    }
}
