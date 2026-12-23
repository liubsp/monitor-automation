//! The Settings window: startup, OLED protection, then one card per connected
//! monitor with its alias, protection and shortcuts, above an anchored Save and Cancel
//! row.

mod protection;

use super::{
    components,
    theme::{Layout, Look},
};
use crate::{
    identity::MonitorId,
    input::InputName,
    protection::Protection,
    tray::{
        protection_view::ProtectionForm,
        settings_model::{MonitorSettingsSection, ShortcutSettingsRow, StartupPresentation},
        wording,
    },
};
use cpui::{Color, IconName, Style, Theme, Ui};

/// What Settings shows. The alias fields and OLED protection edit it in
/// place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsView {
    pub startup: StartupPresentation,
    pub protection: ProtectionForm,
    /// A validation or save error for the whole form.
    pub banner: Option<Banner>,
    /// Why the user's monitor profiles file was ignored.
    pub profiles: Option<Banner>,
    /// What the last save did, beside the actions.
    pub saved: Option<String>,
    pub monitors: Vec<MonitorSettingsSection>,
    /// Why no monitor shows, when none does.
    pub no_monitors: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub title: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsAction {
    SetStartup(bool),
    ProtectionChanged,
    AliasChanged {
        monitor: MonitorId,
        alias: String,
    },
    StartCapture {
        monitor: MonitorId,
        input: InputName,
    },
    CancelCapture,
    ClearShortcut {
        monitor: MonitorId,
        input: InputName,
    },
    Save,
    Cancel,
}

/// Draws Settings filling its window.
pub fn show(ui: &mut Ui<'_>, look: &Look, view: &mut SettingsView) -> Option<SettingsAction> {
    let mut action = None;
    ui.column().fill().children(|ui| {
        ui.scroll().w_fill().h_fill().children(|ui| {
            ui.column()
                .w_fill()
                .px(look.space.xl)
                .pt(look.space.l)
                .pb(look.space.xl)
                .gap(look.space.s)
                .children(|ui| {
                    // A Mac window says what it is in its title bar alone.
                    if look.layout == Layout::Fluent {
                        ui.text("Settings")
                            .text_size(look.text.title)
                            .font_semibold();
                    }
                    for banner in [&view.banner, &view.profiles].into_iter().flatten() {
                        ui.row().w_fill().pt(look.space.s).children(|ui| {
                            components::error_bar(ui, look, &banner.title, &banner.message);
                        });
                    }
                    if look.layout == Layout::Fluent {
                        components::section_heading(ui, look, "General");
                    }
                    if let Some(changed) = startup_card(ui, look, &view.startup) {
                        action = Some(changed);
                    }
                    if let Some(changed) = protection::card(ui, look, &mut view.protection) {
                        action = Some(changed);
                    }
                    if look.layout == Layout::Fluent {
                        components::section_heading(ui, look, "Monitors");
                    }
                    if let Some(notice) = &view.no_monitors {
                        caption(ui, look, notice);
                    }
                    let protection = &mut view.protection.settings;
                    for monitor in &mut view.monitors {
                        let key = monitor.monitor_id.to_string();
                        ui.key(key, |ui| {
                            if let Some(changed) = monitor_card(ui, look, monitor, protection) {
                                action = Some(changed);
                            }
                        });
                    }
                });
        });
        if let Some(changed) = action_row(ui, look, view.saved.as_deref()) {
            action = Some(changed);
        }
    });
    action
}

/// A card's first row: an icon, a title, and a caption beneath it.
fn header_row<R>(ui: &mut Ui<'_>, look: &Look, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.row()
        .w_fill()
        .min_h(look.sizes.settings_header)
        .px(look.space.l)
        .py(look.space.m)
        .gap(look.space.l)
        .children(f)
}

/// A row inside a card, its text lined up with the card's title.
fn nested_row<R>(ui: &mut Ui<'_>, look: &Look, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let inset = match look.layout {
        Layout::Fluent => look.space.l + look.sizes.icon_large + look.space.xs + look.space.l,
        Layout::Mac => look.space.l,
    };
    ui.row()
        .w_fill()
        .min_h(look.sizes.settings_row)
        .pl(inset)
        .pr(look.space.l)
        .py(look.space.m)
        .gap(look.space.l)
        .children(f)
}

/// A label with a caption beneath it, filling the row's free width.
fn labelled<R>(ui: &mut Ui<'_>, look: &Look, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.column().w_fill().gap(look.space.lines).children(f)
}

fn caption(ui: &mut Ui<'_>, look: &Look, text: &str) {
    let secondary = look.palette(&ui.theme()).text_secondary;
    ui.text(text)
        .text_size(look.text.caption)
        .text_color(secondary)
        .w_fill();
}

fn startup_card(
    ui: &mut Ui<'_>,
    look: &Look,
    startup: &StartupPresentation,
) -> Option<SettingsAction> {
    let theme = ui.theme();
    let mut enabled = startup.checked;
    let row = SwitchRow {
        icon: IconName::Power,
        tile: components::TILE_GREEN,
        title: wording::STARTUP,
        about: wording::STARTUP_CAPTION,
        warning: startup.status.as_deref(),
    };
    ui.container(components::card(look, &theme))
        .children(|ui| row.show(ui, look, &mut enabled))
        .then_some(SettingsAction::SetStartup(enabled))
}

/// The first row of a card that something turns on and off.
struct SwitchRow<'a> {
    icon: IconName,
    /// The color of the icon's tile on a Mac.
    tile: Color,
    title: &'a str,
    about: &'a str,
    warning: Option<&'a str>,
}

impl SwitchRow<'_> {
    /// Returns whether the switch changed.
    fn show(&self, ui: &mut Ui<'_>, look: &Look, on: &mut bool) -> bool {
        let palette = *look.palette(&ui.theme());
        header_row(ui, look, |ui| {
            match look.layout {
                Layout::Fluent => components::icon_slot(
                    ui,
                    look,
                    self.icon,
                    look.sizes.icon_large,
                    palette.foreground,
                ),
                Layout::Mac => {
                    components::icon_tile(ui, look, self.icon, self.tile);
                }
            }
            labelled(ui, look, |ui| {
                ui.text(self.title).w_fill();
                caption(ui, look, self.about);
                if let Some(warning) = self.warning {
                    components::caption_with_icon(
                        ui,
                        look,
                        IconName::Warning,
                        palette.warning,
                        warning,
                    );
                }
            });
            ui.row().gap(look.space.m).children(|ui| {
                if look.layout == Layout::Fluent {
                    ui.text(if *on { "On" } else { "Off" });
                }
                ui.switch(on, "").changed()
            })
        })
    }
}

fn monitor_title(ui: &mut Ui<'_>, look: &Look, monitor: &MonitorSettingsSection) {
    let secondary = look.palette(&ui.theme()).text_secondary;
    labelled(ui, look, |ui| {
        ui.text(&monitor.model).font_semibold().w_fill();
        ui.text(monitor.monitor_id.as_str())
            .text_size(look.text.caption)
            .text_color(secondary)
            .selectable()
            .w_fill();
        if !monitor.in_use {
            components::caption_with_icon(
                ui,
                look,
                IconName::Info,
                secondary,
                "Windows isn't using this display. Turn it on in Display settings to set its \
                 shortcuts.",
            );
        }
    });
}

fn monitor_card(
    ui: &mut Ui<'_>,
    look: &Look,
    monitor: &mut MonitorSettingsSection,
    protection: &mut Protection,
) -> Option<SettingsAction> {
    let theme = ui.theme();
    let palette = *look.palette(&theme);
    let mut action = None;
    // A Mac names a group above its box.
    if look.layout == Layout::Mac {
        ui.row()
            .w_fill()
            .px(look.space.l)
            .pt(look.space.l)
            .gap(look.space.l)
            .children(|ui| {
                components::icon_tile(ui, look, IconName::Monitor, components::TILE_BLUE);
                monitor_title(ui, look, monitor);
            });
    }
    ui.container(components::card(look, &theme)).children(|ui| {
        if look.layout == Layout::Fluent {
            header_row(ui, look, |ui| {
                components::icon_slot(
                    ui,
                    look,
                    IconName::Monitor,
                    look.sizes.icon_large,
                    palette.foreground,
                );
                monitor_title(ui, look, monitor);
            });
            components::divider(ui, look);
        }
        nested_row(ui, look, |ui| {
            labelled(ui, look, |ui| {
                ui.text("Alias").w_fill();
                match &monitor.alias_status {
                    Some(error) => components::caption_with_icon(
                        ui,
                        look,
                        IconName::Error,
                        palette.danger,
                        error,
                    ),
                    None => caption(ui, look, "Shown instead of the monitor ID."),
                }
            });
            let changed = ui.with_theme(components::for_controls(look, &theme), |ui| {
                ui.text_input(&mut monitor.alias)
                    .placeholder("No alias")
                    .w(look.sizes.text_field)
                    .changed()
            });
            if changed {
                action = Some(SettingsAction::AliasChanged {
                    monitor: monitor.monitor_id.clone(),
                    alias: monitor.alias.clone(),
                });
            }
        });
        if protection.enabled
            && let Some(changed) =
                protection::monitor_row(ui, look, protection, &monitor.monitor_id)
        {
            action = Some(changed);
        }
        for row in &monitor.shortcuts {
            components::divider(ui, look);
            ui.key(row.input.clone(), |ui| {
                if let Some(changed) = shortcut_row(ui, look, &monitor.monitor_id, row) {
                    action = Some(changed);
                }
            });
        }
    });
    action
}

fn shortcut_row(
    ui: &mut Ui<'_>,
    look: &Look,
    monitor: &MonitorId,
    row: &ShortcutSettingsRow,
) -> Option<SettingsAction> {
    let palette = *look.palette(&ui.theme());
    let input = &row.input;
    nested_row(ui, look, |ui| {
        labelled(ui, look, |ui| {
            ui.text(format_args!("{} shortcut", row.label)).w_fill();
            if let Some(error) = &row.status {
                components::caption_with_icon(ui, look, IconName::Error, palette.danger, error);
            } else if row.capturing {
                caption(ui, look, wording::CAPTURE_HINT);
            } else if !row.offered {
                caption(ui, look, "This monitor doesn't offer this input now.");
            }
        });
        if row.capturing {
            capture_field(ui, look);
            let cancel = ui.button("Cancel").outline();
            return cancel.clicked().then_some(SettingsAction::CancelCapture);
        }
        let mut action = None;
        ui.row().gap(look.space.xs).children(|ui| {
            match &row.shortcut {
                Some(shortcut) => {
                    let frame = row.status.is_some().then_some(palette.danger);
                    components::key_caps(ui, look, *shortcut, frame);
                }
                None => {
                    ui.text("Not set").text_color(palette.text_secondary);
                }
            }
            ui.row().w(look.space.xs).children(|_| {});
            let edit = ui
                .button("Change shortcut")
                .icon(IconName::Edit)
                .icon_only()
                .ghost()
                .tooltip("Change shortcut")
                .disabled(!row.offered);
            if edit.clicked() {
                action = Some(SettingsAction::StartCapture {
                    monitor: monitor.clone(),
                    input: input.clone(),
                });
            }
            let clear = ui
                .button("Clear shortcut")
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .tooltip("Clear shortcut")
                .disabled(row.shortcut.is_none());
            if clear.clicked() {
                action = Some(SettingsAction::ClearShortcut {
                    monitor: monitor.clone(),
                    input: input.clone(),
                });
            }
        });
        action
    })
}

/// The field that waits for a shortcut: focused, with the accent frame.
fn capture_field(ui: &mut Ui<'_>, look: &Look) {
    let theme = ui.theme();
    let palette = *look.palette(&theme);
    let style = Style::row()
        .w(look.sizes.capture_field)
        .h(theme.control_height)
        .px(look.space.m)
        .gap(look.space.s)
        .bg(palette.control)
        .border(1, palette.accent)
        .ring(1, palette.accent)
        .rounded(look.radius.control);
    ui.container(style).children(|ui| {
        ui.icon(IconName::Keyboard)
            .size(look.sizes.icon)
            .text_color(palette.accent);
        ui.text("Press a shortcut")
            .text_color(palette.text_secondary)
            .truncate();
    });
}

fn action_row(ui: &mut Ui<'_>, look: &Look, saved: Option<&str>) -> Option<SettingsAction> {
    let palette = *look.palette(&ui.theme());
    let mac = look.layout == Layout::Mac;
    let background = if mac {
        palette.background
    } else {
        palette.footer
    };
    ui.column().w_fill().bg(background).children(|ui| {
        components::hairline(ui, look);
        ui.row()
            .w_fill()
            .px(look.space.xl)
            .py(look.space.l)
            .gap(look.space.s)
            .justify_end()
            .children(|ui| {
                if let Some(saved) = saved {
                    ui.row().w_fill().children(|ui| {
                        components::caption_with_icon(
                            ui,
                            look,
                            IconName::Success,
                            palette.success,
                            saved,
                        );
                    });
                }
                let width = look.sizes.action_button;
                let (save, cancel) = if mac {
                    // The default button is the last one, and both are capsules.
                    let theme = ui.theme();
                    let capsules = Theme {
                        radius: theme.control_height / 2.0,
                        ..theme
                    };
                    ui.with_theme(capsules, |ui| {
                        let cancel = ui.button("Cancel").w(width).clicked();
                        (ui.button("Save").primary().w(width).clicked(), cancel)
                    })
                } else {
                    let save = ui.button("Save").primary().w(width).clicked();
                    (save, ui.button("Cancel").outline().w(width).clicked())
                };
                if save {
                    Some(SettingsAction::Save)
                } else {
                    cancel.then_some(SettingsAction::Cancel)
                }
            })
    })
}
