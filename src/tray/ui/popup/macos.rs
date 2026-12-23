//! The popup as a macOS menu-bar panel: monitors under plain headings, an
//! icon in a circle for each input, filled for the current one, and menu
//! items at the end.

use super::{
    PopupAction, PopupOutput, body_content, keep_awake_row, protection_actions, protection_heading,
};
use crate::tray::{
    coordinator::KeepAwake,
    popup_view::{InputRow, PopupContent},
    protection_view::ProtectionSection,
    ui::{components, theme::Look},
    wording,
};
use cpui::{Font, IconName, Key, Rect, Response, Sizing, Style, Theme, Ui};

/// The circle around an input's icon, and the icon. CPUI's item leaves an
/// icon the space of its text, which the circle takes with some around it.
const CIRCLE: f32 = 22.0;
const GLYPH: f32 = 12.0;

pub(super) fn show(
    ui: &mut Ui<'_>,
    look: &Look,
    content: &PopupContent,
    protection: Option<&ProtectionSection>,
    awake: &KeepAwake,
    focus_first: &mut bool,
) -> PopupOutput {
    let mut output = PopupOutput::default();
    ui.column().fill().children(|ui| {
        let (body, body_size) = ui.scroll().w_fill().h_fill().children(|ui| {
            ui.column()
                .w_fill()
                .px(look.space.s)
                .pt(look.space.s)
                .children_with_response(|ui| body_content(ui, look, content, focus_first))
        });
        let (items, items_size) = ui
            .column()
            .w_fill()
            .px(look.space.s)
            .pb(look.space.s)
            .children_with_response(|ui| {
                let mut chosen = None;
                if let Some(section) = protection {
                    separator(ui, look);
                    protection_heading(ui, look, section);
                    for (text, action) in protection_actions(section) {
                        if menu_item(ui, look, text) {
                            chosen = Some(action);
                        }
                    }
                }
                separator(ui, look);
                chosen = keep_awake_row(ui, look, awake).or(chosen);
                separator(ui, look);
                for (text, action) in [
                    (wording::SETTINGS, PopupAction::OpenSettings),
                    (wording::EXIT, PopupAction::Exit),
                ] {
                    if menu_item(ui, look, text) {
                        chosen = Some(action);
                    }
                }
                chosen
            });
        output.action = body.or(items);
        output.content_height = body_size.rect().h + items_size.rect().h;
    });
    output
}

/// A hairline between groups, as wide as the text above it.
pub(super) fn separator(ui: &mut Ui<'_>, look: &Look) {
    ui.row()
        .w_fill()
        .px(look.space.s)
        .py(look.space.xs + 1.0)
        .children(|ui| components::hairline(ui, look));
}

pub(super) fn input_row(ui: &mut Ui<'_>, look: &Look, row: &InputRow) -> Response {
    let theme = ui.theme();
    let palette = *look.palette(&theme);
    ui.stack().w_fill().items_center().children(|ui| {
        let mut current = row.current;
        // The circle alone marks the current input: the item's own fill for
        // it would read as the mouse being there.
        let quiet = Theme {
            muted: if row.current {
                palette.background
            } else {
                palette.muted
            },
            ..theme
        };
        let response = ui.with_theme(quiet, |ui| {
            let item = ui
                .sidebar_item(&mut current, true, &*row.input.label())
                .icon(IconName::Monitor);
            match &row.shortcut {
                Some(shortcut) => item.badge(shortcut).response(),
                None => item.response(),
            }
        });
        let (fill, glyph) = if row.current {
            (palette.accent, theme.accent_foreground)
        } else {
            (palette.border, palette.foreground)
        };
        // Centred over the item's icon, which it covers.
        let inset = look.space.s + (theme.font_size + 2.0 - CIRCLE) / 2.0;
        ui.row().pl(inset).children(|ui| {
            let circle = Style::row()
                .w(CIRCLE)
                .h(CIRCLE)
                .rounded(CIRCLE / 2.0)
                .bg(fill)
                .center();
            ui.container(circle).children(|ui| {
                ui.icon(IconName::Monitor).size(GLYPH).text_color(glyph);
            });
        });
        response
    })
}

/// A menu item: text at the start of a row that lights up under the mouse.
/// Returns whether it was chosen.
fn menu_item(ui: &mut Ui<'_>, look: &Look, text: &str) -> bool {
    let theme = ui.theme();
    let size = theme.text_size(look.text.body);
    let height = Look::around_text(&theme, look.sizes.control_small + 2.0, look.text.body);
    let response = ui
        .canvas(Sizing::FILL, height)
        .keys(&[Key::Enter, Key::Space])
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(text)
        .paint(|painter| {
            let (width, height) = painter.size();
            let area = Rect::new(0.0, 0.0, width, height);
            let response = painter.response();
            let ring = response.focus_ring();
            if ring > 0.0 {
                painter.rounded(area, theme.radius_sm, theme.ring.alpha(theme.ring.a * ring));
            } else if response.hovered() {
                painter.rounded(area, theme.radius_sm, theme.muted);
            }
            let line = size * 1.25;
            let at = (look.space.s, (height - line) / 2.0);
            painter.text(Font::ui(size), at, text, theme.foreground);
        });
    response.clicked()
        || ui.key_pressed_on(&response, Key::Enter)
        || ui.key_pressed_on(&response, Key::Space)
}
