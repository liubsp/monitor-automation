//! Pieces the popup and Settings are built from, drawn with the values of a
//! [`Look`].

use super::theme::{Layout, Look};
use crate::{shortcut::Shortcut, tray::wording::shortcut_keys};
use cpui::{Color, IconName, Style, Theme, Ui};

/// A card: the card fill and no shadow, with a hairline stroke on Windows.
#[must_use]
pub fn card(look: &Look, theme: &Theme) -> Style {
    let palette = look.palette(theme);
    let card = Style::column()
        .w_fill()
        .bg(palette.card)
        .rounded(look.radius.card);
    match look.layout {
        Layout::Fluent => card.border(1, palette.card_stroke),
        Layout::Mac => card,
    }
}

/// A hairline between the rows of a card, inset like their text on macOS.
pub fn divider(ui: &mut Ui<'_>, look: &Look) {
    match look.layout {
        Layout::Fluent => hairline(ui, look),
        Layout::Mac => ui
            .row()
            .w_fill()
            .px(look.space.l)
            .children(|ui| hairline(ui, look)),
    }
}

/// A hairline across the space there is.
pub fn hairline(ui: &mut Ui<'_>, look: &Look) {
    let color = look.palette(&ui.theme()).divider;
    ui.container(Style::row().w_fill().h(1).bg(color))
        .children(|_| {});
}

/// A group heading above cards, in body-strong.
pub fn section_heading(ui: &mut Ui<'_>, look: &Look, text: &str) {
    ui.row()
        .w_fill()
        .pt(look.space.m)
        .pb(look.space.xs)
        .children(|ui| {
            ui.text(text).font_semibold();
        });
}

/// An icon in a fixed square, so the text beside it lines up from row to row.
pub fn icon_slot(ui: &mut Ui<'_>, look: &Look, icon: IconName, size: f32, color: Color) {
    let slot = size + look.space.xs;
    ui.row().size(slot, slot).center().children(|ui| {
        ui.icon(icon).size(size).text_color(color);
    });
}

/// What an [`icon_tile`] is filled with, after the squares in System Settings.
/// They tell the rows apart, so they don't follow the accent color.
pub const TILE_GREEN: Color = Color::hex(0x34c759);
pub const TILE_BLUE: Color = Color::hex(0x0a84ff);
pub const TILE_BLACK: Color = Color::hex(0x1c1c1e);

/// A white icon on a colored rounded square, which names a row on macOS.
pub fn icon_tile(ui: &mut Ui<'_>, look: &Look, icon: IconName, fill: Color) {
    let size = look.sizes.icon_large + look.space.m;
    let tile = Style::row()
        .size(size, size)
        .rounded(look.radius.control + 1.0)
        .bg(fill)
        .center();
    ui.container(tile).children(|ui| {
        ui.icon(icon)
            .size(look.sizes.icon_large)
            .text_color(Color::hex(0xffffff));
    });
}

/// A shortcut drawn as key caps, one per key, framed in `frame` or the
/// strong border, or on macOS as its menus write it, in `frame`'s color.
pub fn key_caps(ui: &mut Ui<'_>, look: &Look, shortcut: Shortcut, frame: Option<Color>) {
    let theme = ui.theme();
    let palette = *look.palette(&theme);
    if look.layout == Layout::Mac {
        ui.row().gap(1).children(|ui| {
            for key in shortcut_keys(shortcut) {
                ui.text(&key)
                    .text_color(frame.unwrap_or(palette.text_secondary));
            }
        });
        return;
    }
    let height = Look::around_text(&theme, look.sizes.key_cap, look.text.caption);
    ui.row().gap(look.space.xs).children(|ui| {
        for key in shortcut_keys(shortcut) {
            ui.row()
                .h(height)
                .min_w(height)
                .px(look.sizes.key_cap_padding)
                .center()
                .bg(palette.key_cap)
                .border(1, frame.unwrap_or(palette.border_strong))
                .rounded(look.radius.control)
                .children(|ui| {
                    ui.text(&key).text_size(look.text.caption).font_semibold();
                });
        }
    });
}

/// An error bar: a tinted strip with an icon, a bold title, and the message
/// in the text color.
pub fn error_bar(ui: &mut Ui<'_>, look: &Look, title: &str, message: &str) {
    let palette = *look.palette(&ui.theme());
    let style = Style::row()
        .w_fill()
        .px(look.space.l)
        .py(look.space.m)
        .gap(look.space.m)
        .items_start()
        .bg(palette.critical_background)
        .border(1, palette.critical_border)
        .rounded(look.radius.control);
    ui.container(style).children(|ui| {
        ui.row().h(look.sizes.icon_large).center().children(|ui| {
            ui.icon(IconName::Error)
                .size(look.sizes.icon)
                .text_color(palette.danger);
        });
        ui.column().w_fill().gap(look.space.lines).children(|ui| {
            ui.text(title).font_semibold().w_fill();
            ui.text(message).w_fill();
        });
    });
}

/// `theme` for value controls such as text boxes, which CPUI fills with the
/// surface color.
#[must_use]
pub fn for_controls(look: &Look, theme: &Theme) -> Theme {
    Theme {
        surface: look.palette(theme).control,
        ..*theme
    }
}

/// A caption in `color` after a small icon, wrapping under itself.
pub fn caption_with_icon(ui: &mut Ui<'_>, look: &Look, icon: IconName, color: Color, text: &str) {
    ui.row()
        .w_fill()
        .gap(look.space.xs + look.space.lines)
        .items_start()
        .children(|ui| {
            let line = Look::around_text(
                &ui.theme(),
                look.text.caption + look.space.xs + look.space.lines,
                look.text.caption,
            );
            ui.row().h(line).center().children(|ui| {
                ui.icon(icon).size(look.sizes.icon_small).text_color(color);
            });
            ui.text(text)
                .text_size(look.text.caption)
                .text_color(color)
                .w_fill();
        });
}
