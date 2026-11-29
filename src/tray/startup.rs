#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupState {
    Disabled,
    Enabled,
    StaleApplicationPath,
    ForeignValue,
}

pub trait StartupTarget {
    fn state(&self) -> Result<StartupState, String>;
    fn enable(&mut self) -> Result<StartupState, String>;
    fn disable(&mut self) -> Result<StartupState, String>;
}
