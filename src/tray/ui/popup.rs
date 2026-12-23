//! The tray popup's view: each monitor with its inputs, then OLED protection,
//! the switch that keeps the computer awake, Settings and Exit.

mod macos;

use super::{
    components,
    theme::{Layout, Look},
};
use crate::{
    identity::MonitorId,
    input::Input,
    tray::{
        coordinator::KeepAwake,
        popup_view::{InputRow, MessageKind, MonitorSection, Note, PopupContent, SectionBody},
        protection_view::ProtectionSection,
        wording,
    },
};
use cpui::{Color, IconName, Response, Style, Theme, Ui};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PopupAction {
    SelectInput {
        monitor: MonitorId,
        input: Input,
    },
    /// Shows a black screen until the next input.
    BlackNow,
    PauseProtection,
    ResumeProtection,
    /// Keeps the computer from sleeping, or lets it again.
    KeepAwake(bool),
    OpenSettings,
    /// Opens the Display page of the Windows settings.
    OpenDisplaySettings,
    Exit,
}

const KEEP_AWAKE: &str = "Keep the computer awake";

/// What a frame of the popup produced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupOutput {
    pub action: Option<PopupAction>,
    /// The height the content needs, from the last layout, in logical pixels.
    pub content_height: f32,
}

/// Draws the popup filling its window. With `focus_first`, the first input
/// row takes the keyboard focus, which clears it.
pub fn show(
    ui: &mut Ui<'_>,
    look: &Look,
    content: &PopupContent,
    protection: Option<&ProtectionSection>,
    awake: &KeepAwake,
    focus_first: &mut bool,
) -> PopupOutput {
    if look.layout == Layout::Mac {
        return macos::show(ui, look, content, protection, awake, focus_first);
    }
    let mut output = PopupOutput::default();
    ui.column().fill().children(|ui| {
        let (body, body_size) = ui.scroll().w_fill().h_fill().children(|ui| {
            ui.column()
                .w_fill()
                .p(look.space.m)
                .gap(look.space.s)
                .children_with_response(|ui| {
                    let chosen = body_content(ui, look, content, focus_first);
                    let chosen = chosen
                        .or(protection.and_then(|section| protection_card(ui, look, section)));
                    let card = components::card(look, &ui.theme()).p(look.space.xs);
                    let switched = ui
                        .container(card)
                        .children(|ui| keep_awake_row(ui, look, awake));
                    chosen.or(switched)
                })
        });
        let (footer, footer_size) = footer(ui, look);
        output.action = body.or(footer);
        output.content_height = body_size.rect().h + footer_size.rect().h;
    });
    output
}

fn body_content(
    ui: &mut Ui<'_>,
    look: &Look,
    content: &PopupContent,
    focus_first: &mut bool,
) -> Option<PopupAction> {
    match content {
        PopupContent::Message { kind, note } => {
            let icon = match kind {
                MessageKind::Loading => None,
                MessageKind::Empty => Some(IconName::Monitor),
                MessageKind::Error => Some(IconName::Error),
            };
            status(ui, look, note, icon);
            None
        }
        PopupContent::Monitors(sections) => {
            let mut action = None;
            for (index, section) in sections.iter().enumerate() {
                if index > 0 && look.layout == Layout::Mac {
                    macos::separator(ui, look);
                }
                ui.key(section.monitor_id.as_str(), |ui| {
                    if let Some(chosen) = monitor_card(ui, look, section, focus_first) {
                        action = Some(chosen);
                    }
                });
            }
            action
        }
    }
}

fn protection_card(
    ui: &mut Ui<'_>,
    look: &Look,
    section: &ProtectionSection,
) -> Option<PopupAction> {
    let theme = ui.theme();
    let card = components::card(look, &theme).p(look.space.xs);
    ui.container(card).children(|ui| {
        protection_heading(ui, look, section);
        ui.row().w_fill().children(|ui| {
            let mut chosen = None;
            for (text, action) in protection_actions(section) {
                if ui.button(text).ghost().clicked() {
                    chosen = Some(action);
                }
            }
            chosen
        })
    })
}

fn protection_heading(ui: &mut Ui<'_>, look: &Look, section: &ProtectionSection) {
    let secondary = look.palette(&ui.theme()).text_secondary;
    ui.column()
        .w_fill()
        .px(look.space.s)
        .py(look.space.xs)
        .children(|ui| {
            ui.text("OLED protection").font_semibold().w_fill();
            for line in [Some(&section.text), section.detail.as_ref()]
                .into_iter()
                .flatten()
            {
                ui.text(line)
                    .text_size(look.text.caption)
                    .text_color(secondary)
                    .w_fill();
            }
        });
}

fn keep_awake_row(ui: &mut Ui<'_>, look: &Look, awake: &KeepAwake) -> Option<PopupAction> {
    let palette = *look.palette(&ui.theme());
    let mut on = awake.on;
    let (text, color) = match &awake.error {
        None => (
            "The screen can still turn off.".to_owned(),
            palette.text_secondary,
        ),
        Some(error) => (
            format!("This couldn't be changed. Details: {error}"),
            palette.danger,
        ),
    };
    ui.row()
        .w_fill()
        // The switch brings the space for a label after it.
        .pl(look.space.s)
        .py(look.space.xs)
        .gap(look.space.s)
        .children(|ui| {
            ui.column().w_fill().children(|ui| {
                ui.text(KEEP_AWAKE).font_semibold().w_fill();
                ui.text(&text)
                    .text_size(look.text.caption)
                    .text_color(color)
                    .w_fill();
            });
            ui.switch(&mut on, "")
                .aria_label(KEEP_AWAKE)
                .aria_description(&text)
                .changed()
        })
        .then_some(PopupAction::KeepAwake(on))
}

fn protection_actions(section: &ProtectionSection) -> [(&'static str, PopupAction); 2] {
    [
        ("Black screen now", PopupAction::BlackNow),
        if section.paused {
            ("Resume protection", PopupAction::ResumeProtection)
        } else {
            ("Pause for an hour", PopupAction::PauseProtection)
        },
    ]
}

/// A message in place of the monitors, with a spinner when there is no icon.
fn status(ui: &mut Ui<'_>, look: &Look, note: &Note, icon: Option<IconName>) {
    let theme = ui.theme();
    let secondary = look.palette(&theme).text_secondary;
    let frame = section_frame(look, &theme);
    ui.container(frame.p(look.space.m).items_center())
        .children(|ui| {
            ui.row().w_fill().gap(look.space.s).children(|ui| {
                match icon {
                    Some(icon) => {
                        components::icon_slot(ui, look, icon, look.sizes.icon, secondary);
                    }
                    None => {
                        let slot = look.sizes.icon + look.space.xs;
                        ui.row().size(slot, slot).center().children(|ui| {
                            ui.spinner().size(look.sizes.icon);
                        });
                    }
                }
                ui.column().w_fill().gap(look.space.lines).children(|ui| {
                    ui.text(&note.text).text_color(secondary).w_fill();
                    if let Some(detail) = &note.detail {
                        ui.text(detail)
                            .text_size(look.text.caption)
                            .text_color(secondary)
                            .w_fill();
                    }
                });
            });
        });
}

/// What holds a monitor or a message: a card, or nothing visible on macOS.
fn section_frame(look: &Look, theme: &Theme) -> Style {
    match look.layout {
        Layout::Fluent => components::card(look, theme),
        Layout::Mac => Style::column().w_fill(),
    }
}

fn heading(ui: &mut Ui<'_>, look: &Look, section: &MonitorSection, title_color: Color) {
    let secondary = look.palette(&ui.theme()).text_secondary;
    let padding = match look.layout {
        Layout::Fluent => look.space.s,
        Layout::Mac => look.space.xs,
    };
    ui.column()
        .w_fill()
        .px(look.space.s)
        .py(padding)
        .children(|ui| {
            ui.text(&section.title)
                .font_semibold()
                .text_color(title_color)
                .truncate()
                .w_fill();
            ui.text(&section.subtitle)
                .text_size(look.text.caption)
                .text_color(secondary)
                .truncate()
                .w_fill();
        });
}

fn monitor_card(
    ui: &mut Ui<'_>,
    look: &Look,
    section: &MonitorSection,
    focus_first: &mut bool,
) -> Option<PopupAction> {
    let theme = ui.theme();
    let palette = *look.palette(&theme);
    // A display Windows isn't using is greyed out.
    let title_color = match section.body {
        SectionBody::NotInUse => palette.text_secondary,
        _ => palette.foreground,
    };
    let (padding, line_gap) = match look.layout {
        Layout::Fluent => (look.space.xs, look.space.lines),
        Layout::Mac => (0.0, 0.0),
    };
    ui.container(section_frame(look, &theme).p(padding))
        .children(|ui| {
            heading(ui, look, section, title_color);
            if let Some(error) = &section.error {
                notice(ui, look, error, IconName::Error, palette.danger);
            }
            match &section.body {
                SectionBody::Notice(note) => {
                    notice(ui, look, note, IconName::Warning, palette.warning);
                    None
                }
                SectionBody::NotInUse => not_in_use(ui, look),
                SectionBody::Inputs(rows) => {
                    let mut clicked = None;
                    ui.column().w_fill().gap(line_gap).children(|ui| {
                        for row in rows {
                            ui.key(row.input.value(), |ui| {
                                let response = input_row(ui, look, row);
                                if std::mem::take(focus_first) {
                                    ui.focus(&response);
                                }
                                if response.clicked() || response.changed() {
                                    clicked = Some(row.input.clone());
                                }
                            });
                        }
                    });
                    clicked.map(|input| PopupAction::SelectInput {
                        monitor: section.monitor_id.clone(),
                        input,
                    })
                }
            }
        })
}

/// Why a display Windows isn't using offers nothing, with a link to the
/// settings page that turns it on.
fn not_in_use(ui: &mut Ui<'_>, look: &Look) -> Option<PopupAction> {
    let secondary = look.palette(&ui.theme()).text_secondary;
    ui.row()
        .w_fill()
        .px(look.space.s)
        .pb(look.space.s)
        .gap(look.space.s)
        .items_start()
        .children(|ui| {
            components::icon_slot(ui, look, IconName::Info, look.sizes.icon_small, secondary);
            ui.rich_text(|t| {
                t.text("Windows isn't using this display. Turn it on in ");
                t.link("Display settings", PopupAction::OpenDisplaySettings);
                t.text(" to control it.");
            })
            .text_size(look.text.caption)
            .text_color(secondary)
            .w_fill()
            .clicked_key()
        })
}

/// A short message inside a card, aligned with the title, with its detail
/// below it in secondary text.
fn notice(ui: &mut Ui<'_>, look: &Look, note: &Note, icon: IconName, color: Color) {
    let palette = look.palette(&ui.theme());
    let (primary, secondary) = (palette.foreground, palette.text_secondary);
    ui.row()
        .w_fill()
        .px(look.space.s)
        .pb(look.space.s)
        .gap(look.space.s)
        .items_start()
        .children(|ui| {
            components::icon_slot(ui, look, icon, look.sizes.icon_small, color);
            ui.column().w_fill().gap(look.space.lines).children(|ui| {
                ui.text(&note.text)
                    .text_size(look.text.caption)
                    .text_color(primary)
                    .w_fill();
                if let Some(detail) = &note.detail {
                    ui.text(detail)
                        .text_size(look.text.caption)
                        .text_color(secondary)
                        .w_fill();
                }
            });
        });
}

/// One input. The current one has the subtle fill, an accent marker, and
/// semibold text, as a selected item does in Windows 11.
fn input_row(ui: &mut Ui<'_>, look: &Look, row: &InputRow) -> Response {
    if look.layout == Layout::Mac {
        return macos::input_row(ui, look, row);
    }
    let accent = look.palette(&ui.theme()).accent;
    let stack = ui.stack().w_fill().items_center();
    let stack = if row.current {
        stack.font_semibold()
    } else {
        stack
    };
    stack.children(|ui| {
        // The item's own selection state only adds the fill; the stack draws
        // the marker over it.
        let mut current = row.current;
        let item = ui.sidebar_item(&mut current, true, &*row.input.label());
        let response = match &row.shortcut {
            Some(shortcut) => item.badge(shortcut).response(),
            None => item.response(),
        };
        if row.current {
            let (width, height) = look.sizes.marker;
            let marker = Style::row()
                .w(width)
                .h(height)
                .rounded(width / 2.0)
                .bg(accent);
            ui.container(marker).children(|_| {});
        }
        response
    })
}

fn footer(ui: &mut Ui<'_>, look: &Look) -> (Option<PopupAction>, Response) {
    let background = look.palette(&ui.theme()).footer;
    ui.column()
        .w_fill()
        .bg(background)
        .children_with_response(|ui| {
            components::hairline(ui, look);
            ui.row()
                .w_fill()
                .p(look.space.s)
                .gap(look.space.s)
                .children(|ui| {
                    let mut action = None;
                    let settings = ui
                        .button(wording::SETTINGS)
                        .icon(IconName::Settings)
                        .ghost();
                    if settings.clicked() {
                        action = Some(PopupAction::OpenSettings);
                    }
                    ui.spacer();
                    let exit = ui.button(wording::EXIT).icon(IconName::Power).ghost();
                    if exit.clicked() {
                        action = Some(PopupAction::Exit);
                    }
                    action
                })
        })
}
