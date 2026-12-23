//! Game controllers, which count as input: the system's idle time leaves
//! them out.

use objc2_game_controller::GCController;

/// How far a stick is moved when it is in use. One at rest reads a little
/// off its centre.
const STICK_MOVED: f32 = 0.25;

pub struct Controllers;

impl Controllers {
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: the setting has no requirements. Without it, controllers
        // read as idle to an app that isn't in front.
        unsafe { GCController::setShouldMonitorBackgroundEvents(true) };
        Self
    }

    /// Whether somebody presses a button or moves a stick right now.
    #[must_use]
    pub fn in_use(&self) -> bool {
        // SAFETY: reading the state of the controllers has no requirements,
        // on the main thread, where it changes.
        unsafe {
            GCController::controllers().iter().any(|controller| {
                let profile = controller.physicalInputProfile();
                profile.allButtons().iter().any(|button| button.isPressed())
                    || profile
                        .allAxes()
                        .iter()
                        .any(|axis| axis.value().abs() > STICK_MOVED)
            })
        }
    }
}
