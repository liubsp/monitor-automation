//! Game controllers, which count as input: the system's idle time leaves
//! them out.

use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::ERROR_SUCCESS,
    UI::Input::XboxController::{XINPUT_GAMEPAD, XINPUT_STATE, XInputGetState, XUSER_MAX_COUNT},
};

/// How far a stick is moved when it is in use, a quarter of its way. One at
/// rest reads a little off its centre.
const STICK_MOVED: u16 = 8192;
const TRIGGER_PULLED: u8 = 32;
/// How often a controller is looked for where there was none, which is slow.
const SEARCH: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Controllers {
    connected: [bool; XUSER_MAX_COUNT as usize],
    searched: Option<Instant>,
}

impl Controllers {
    /// Whether somebody presses a button or moves a stick right now.
    pub fn in_use(&mut self, now: Instant) -> bool {
        let search = self
            .searched
            .is_none_or(|searched| now - searched >= SEARCH);
        if search {
            self.searched = Some(now);
        }
        let mut in_use = false;
        for (index, connected) in (0..).zip(&mut self.connected) {
            if *connected || search {
                let mut state = XINPUT_STATE::default();
                *connected = unsafe { XInputGetState(index, &mut state) } == ERROR_SUCCESS.0;
                in_use |= *connected && is_used(&state.Gamepad);
            }
        }
        in_use
    }
}

fn is_used(gamepad: &XINPUT_GAMEPAD) -> bool {
    let sticks = [
        gamepad.sThumbLX,
        gamepad.sThumbLY,
        gamepad.sThumbRX,
        gamepad.sThumbRY,
    ];
    gamepad.wButtons.0 != 0
        || gamepad.bLeftTrigger > TRIGGER_PULLED
        || gamepad.bRightTrigger > TRIGGER_PULLED
        || sticks.iter().any(|axis| axis.unsigned_abs() > STICK_MOVED)
}
