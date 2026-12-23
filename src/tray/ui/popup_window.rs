//! The popup window's behavior: what a tray activation does, dismissal,
//! placement beside the icon, and focus. Native calls go through
//! [`PopupNative`], so the behavior runs without a window.

use super::{
    placement::{self, Anchor, Target},
    popup::{self, PopupAction},
    theme::Look,
};
use crate::{
    identity::MonitorId,
    input::InputName,
    protection::protector::Protector,
    tray::{
        coordinator::KeepAwake,
        geometry::{Point, Screen, WindowFrame},
        popup_policy::{PopupToggleAction, RecentDeactivation, Trigger, popup_toggle_action},
        popup_state::PopupState,
        popup_view::popup_content,
        protection_view::protection_section,
        settings_controller::ShortcutRegistration,
    },
};
use cpui::{Key, Ui};
use std::time::{Duration, Instant};

/// What the popup reads and changes.
pub trait PopupSource {
    fn popup(&self) -> &PopupState;
    fn protector(&self) -> &Protector;
    fn keep_awake(&self) -> KeepAwake;
    fn set_keep_awake(&mut self, on: bool);
    fn shortcuts(&self) -> &[ShortcutRegistration];
    /// Starts a fresh generation of monitor results.
    fn open_popup(&mut self) -> Result<(), String>;
    fn set_input(&mut self, monitor_id: MonitorId, input: InputName) -> Result<(), String>;
}

/// The native operations on the popup window, which is identified by its
/// raw handle.
pub trait PopupNative {
    /// Gives a new window the behavior and corners of a popup.
    fn prepare(&mut self, window: isize);
    fn screens(&self) -> Vec<Screen>;
    fn frame(&self, window: isize) -> Option<WindowFrame>;
    /// Moves the window without resizing or activating it, so that its top
    /// left corner is `at` once it has `size`, its own or the one it was just
    /// asked to take.
    fn move_to(&mut self, window: isize, at: Point, size: (i32, i32));
    /// Brings the window to the foreground.
    fn foreground(&mut self, window: isize);
}

/// A tray activation as the popup sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrayActivation {
    pub anchor: Anchor,
    /// A keyboard activation moves the focus to the first input.
    pub trigger: Trigger,
}

/// What the popup asks of the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopupRequest {
    /// Settings was asked for. A Settings window that opens for it goes on
    /// the monitor of this anchor, the popup's.
    SettingsOpened(Option<Anchor>),
    /// The Display page of the Windows settings was asked for.
    OpenDisplaySettings,
    Exit,
    Fatal(String),
}

/// Where the popup was last put, to tell when its size or scale changed.
#[derive(Clone, Copy, Debug)]
struct Placed {
    target: Target,
    size: (i32, i32),
    scale: f32,
}

pub struct PopupWindow {
    recent: RecentDeactivation,
    /// The anchor of the popup while it is shown.
    anchor: Option<Anchor>,
    placed: Option<Placed>,
    /// The window, once it has been made a tool window.
    window: Option<isize>,
    focused_once: bool,
    foreground_tried: bool,
    focus_first: bool,
}

impl PopupWindow {
    /// `double_click` is the system's double-click time.
    #[must_use]
    pub fn new(double_click: Duration) -> Self {
        Self {
            recent: RecentDeactivation::new(double_click),
            anchor: None,
            placed: None,
            window: None,
            focused_once: false,
            foreground_tried: false,
            focus_first: false,
        }
    }

    /// Decides what a tray activation does to the popup, `visible` or not.
    /// When it shows, this starts a fresh generation. CPUI draws a window
    /// that is shown again before it shows it, so [`Self::ui`] places it.
    pub fn activate(
        &mut self,
        visible: bool,
        activation: TrayActivation,
        now: Instant,
        source: &mut dyn PopupSource,
    ) -> Result<PopupToggleAction, String> {
        let action = popup_toggle_action(visible, self.recent.take(now), activation.trigger);
        match action {
            PopupToggleAction::Show => {
                source.open_popup()?;
                self.reset();
                self.anchor = Some(activation.anchor);
                self.focus_first = activation.trigger == Trigger::Keyboard;
            }
            PopupToggleAction::Hide => self.reset(),
            // A double click's second press may have taken the focus before
            // the popup drew a frame to notice: it waits for the focus again
            // rather than hiding for that loss, and asks for it once.
            PopupToggleAction::RemainShown => {
                self.focused_once = false;
                self.foreground_tried = false;
            }
            PopupToggleAction::RemainHidden => {}
        }
        Ok(action)
    }

    /// Draws the popup and runs its window, identified by its raw `handle`
    /// when it has a native one, for one frame.
    pub fn ui(
        &mut self,
        ui: &mut Ui<'_>,
        handle: Option<isize>,
        look: &Look,
        now: Instant,
        source: &mut dyn PopupSource,
        native: &mut dyn PopupNative,
    ) -> Option<PopupRequest> {
        let focused = ui.window_focused();
        let mut hide = ui.key_pressed(Key::Escape);
        if focused {
            self.focused_once = true;
        } else if self.focused_once {
            self.recent.record(now);
            hide = true;
        }

        let content = popup_content(source.popup(), source.shortcuts());
        let protection = protection_section(&source.protector().status());
        let output = popup::show(
            ui,
            look,
            &content,
            protection.as_ref(),
            &source.keep_awake(),
            &mut self.focus_first,
        );
        let mut request = None;
        match output.action {
            Some(PopupAction::SelectInput { monitor, input }) => {
                if let Err(error) = source.set_input(monitor, input.name()) {
                    request = Some(PopupRequest::Fatal(error));
                }
            }
            Some(PopupAction::BlackNow) => {
                source.protector().black_now();
                hide = true;
            }
            Some(PopupAction::PauseProtection) => source.protector().pause(),
            Some(PopupAction::ResumeProtection) => source.protector().resume(),
            Some(PopupAction::KeepAwake(on)) => source.set_keep_awake(on),
            Some(PopupAction::OpenSettings) => {
                ui.open_window(super::settings_window(), super::settings_options(look));
                request = Some(PopupRequest::SettingsOpened(self.anchor));
                hide = true;
            }
            Some(PopupAction::OpenDisplaySettings) => {
                request = Some(PopupRequest::OpenDisplaySettings);
                hide = true;
            }
            Some(PopupAction::Exit) => request = Some(PopupRequest::Exit),
            None => {}
        }

        if hide {
            ui.hide_window();
            self.reset();
            return request;
        }
        let resize = self.fit(ui, look, output.content_height);
        if let Some(window) = handle {
            self.run_native(ui, window, focused, resize, native, look);
        }
        request
    }

    /// Forgets the shown popup's state, for a popup that hides or shows anew.
    fn reset(&mut self) {
        self.anchor = None;
        self.placed = None;
        self.focused_once = false;
        self.foreground_tried = false;
        self.focus_first = false;
    }

    /// Sizes the window to its content, up to the height of the work area,
    /// and returns the size it asked for, in logical pixels. Before the
    /// content has been laid out, it asks for a provisional size. CPUI holds a
    /// new window back for that first resizing frame only, so it shows with
    /// the next, drawn at the provisional size while it asks for the content's
    /// height: one frame may show stale before the height applies.
    fn fit(&self, ui: &mut Ui<'_>, look: &Look, content_height: f32) -> Option<(f32, f32)> {
        let max_height = self.placed.map_or(f32::INFINITY, |placed| {
            placed.target.max_height() as f32 / placed.scale
        });
        let height = if content_height > 0.0 {
            content_height.min(max_height).ceil()
        } else {
            1.0
        };
        let size = (look.sizes.popup_width, height);
        let (width, height) = ui.window_size();
        if (width - size.0).abs() <= 0.5 && (height - size.1).abs() <= 0.5 {
            return None;
        }
        ui.set_window_size(size.0, size.1);
        Some(size)
    }

    fn run_native(
        &mut self,
        ui: &mut Ui<'_>,
        window: isize,
        focused: bool,
        resize: Option<(f32, f32)>,
        native: &mut dyn PopupNative,
        look: &Look,
    ) {
        if self.window != Some(window) {
            native.prepare(window);
            self.window = Some(window);
        }
        if self.anchor.is_none() {
            return;
        }
        let Some(frame) = native.frame(window) else {
            return;
        };
        if resize.is_some()
            || self.placed.is_none_or(|placed| {
                placed.size != frame.rect.size() || placed.scale != frame.scale
            })
        {
            self.place(window, frame, resize, native, look);
        }
        if focused || self.focused_once || self.foreground_tried {
            return;
        }
        if frame.visible {
            // Once only: a popup that does not get the focus stays open until
            // Escape, the next activation, Settings, or Exit.
            native.foreground(window);
            self.foreground_tried = true;
        }
        // The first frames run before the window shows; one more follows.
        ui.request_repaint();
    }

    /// Puts the window beside the anchor, at the size `resize` asked for, in
    /// logical pixels, or else its own. The first time, it moves onto the
    /// target's monitor first, so its scale there is known.
    fn place(
        &mut self,
        window: isize,
        mut frame: WindowFrame,
        resize: Option<(f32, f32)>,
        native: &mut dyn PopupNative,
        look: &Look,
    ) {
        let Some(anchor) = self.anchor else {
            return;
        };
        let Some(target) = placement::target(&anchor, &native.screens(), look.sizes.popup_margin)
        else {
            return;
        };
        if self.placed.is_none() {
            let work = target.screen.work_area;
            native.move_to(
                window,
                Point {
                    x: work.left,
                    y: work.top,
                },
                frame.rect.size(),
            );
            frame = native.frame(window).unwrap_or(frame);
        }
        // A requested size applies after the frame, so the window's own lags.
        let physical = |length: f32| (length * frame.scale).round() as i32;
        let size = resize.map_or(frame.rect.size(), |(width, height)| {
            (physical(width), physical(height))
        });
        native.move_to(window, target.position(size.0, size.1), size);
        self.placed = Some(Placed {
            target,
            size,
            scale: frame.scale,
        });
    }
}
