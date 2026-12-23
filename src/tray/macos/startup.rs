//! The app's login item, which belongs to the bundle it runs from.

use crate::tray::startup::{StartupState, StartupTarget};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub struct LoginItem;

impl StartupTarget for LoginItem {
    fn state(&self) -> Result<StartupState, String> {
        // SAFETY: the calls have no requirements.
        let status = unsafe { SMAppService::mainAppService().status() };
        match status {
            SMAppServiceStatus::Enabled => Ok(StartupState::Enabled),
            SMAppServiceStatus::RequiresApproval => Ok(StartupState::NeedsApproval),
            // An app that was never registered is "not found".
            SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound => {
                Ok(StartupState::Disabled)
            }
            SMAppServiceStatus(other) => Err(format!("unknown login item status {other}")),
        }
    }

    fn enable(&mut self) -> Result<StartupState, String> {
        // SAFETY: the calls have no requirements.
        let registered = unsafe { SMAppService::mainAppService().registerAndReturnError() };
        match (registered, self.state()?) {
            (_, state @ (StartupState::Enabled | StartupState::NeedsApproval)) => Ok(state),
            (Err(error), _) => Err(format!("failed to add the login item: {error}")),
            (Ok(()), state) => Err(format!(
                "failed to verify the login item; read-back state was {state:?}"
            )),
        }
    }

    fn disable(&mut self) -> Result<StartupState, String> {
        if self.state()? == StartupState::Disabled {
            return Ok(StartupState::Disabled);
        }
        // SAFETY: the calls have no requirements.
        unsafe { SMAppService::mainAppService().unregisterAndReturnError() }
            .map_err(|error| format!("failed to remove the login item: {error}"))?;
        match self.state()? {
            StartupState::Disabled => Ok(StartupState::Disabled),
            state => Err(format!(
                "failed to verify the login item's removal; read-back state was {state:?}"
            )),
        }
    }
}
