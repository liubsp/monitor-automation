//! The entry that starts the app at sign-in, as each system provides it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupState {
    Disabled,
    Enabled,
    StaleApplicationPath,
    ForeignValue,
    /// The entry exists, but the user has turned it off in the system's own
    /// settings, where only they can turn it on again.
    NeedsApproval,
}

pub trait StartupTarget {
    fn state(&self) -> Result<StartupState, String>;
    fn enable(&mut self) -> Result<StartupState, String>;
    fn disable(&mut self) -> Result<StartupState, String>;
}
