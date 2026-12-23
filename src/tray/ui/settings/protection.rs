//! The OLED protection card: whether it is on, then when the screen goes
//! black and off, and which apps may keep it on.

use super::{SettingsAction, caption, header_row, labelled, nested_row};
use crate::{
    identity::MonitorId,
    protection::{Access, AppRule, OtherApps, Protection},
    tray::{
        protection_view::{
            AppRow, OTHER_APPS, ProtectionForm, delay_choices, dim_choices, percent_choices,
            rule_caption, rule_choices,
        },
        ui::{
            components,
            theme::{Layout, Look},
        },
    },
};
use cpui::{IconName, Ui};
use std::fmt::Display;

const ACCESS: [(Option<Access>, &str); 3] = [
    (None, "Default"),
    (Some(Access::Allow), "Allow"),
    (Some(Access::Block), "Block"),
];

pub(super) fn card(
    ui: &mut Ui<'_>,
    look: &Look,
    form: &mut ProtectionForm,
) -> Option<SettingsAction> {
    let theme = ui.theme();
    let mut changed = false;
    ui.container(components::card(look, &theme)).children(|ui| {
        changed |= enable_row(ui, look, &mut form.settings.enabled);
        if !form.settings.enabled {
            return;
        }
        let settings = &mut form.settings;
        let delays = [
            (
                "Show a black screen",
                "Any input brings the picture back. A monitor can have its own time below.",
                &mut settings.black_after_seconds,
            ),
            (
                "Turn the display off",
                "All turn off together. Lets a panel refresh itself, but takes seconds to wake.",
                &mut settings.off_after_seconds,
            ),
        ];
        for (title, about, delay) in delays {
            let choices = delay_choices(*delay);
            changed |= select_row(ui, look, title, Some(about), delay, &choices);
        }
        let dimming = &mut settings.dimming;
        let choices = dim_choices(dimming.seconds_before);
        let about = "A warning before the screen goes black or off. Any input undoes it.";
        let before = &mut dimming.seconds_before;
        changed |= select_row(
            ui,
            look,
            "Dim the screen first",
            Some(about),
            before,
            &choices,
        );
        if dimming.seconds_before.is_some() {
            let choices = percent_choices(dimming.percent);
            let about = "Your choice shows on the screen for a moment.";
            let percent = &mut dimming.percent;
            changed |= select_row(ui, look, "How dark it dims", Some(about), percent, &choices);
        }
        let about = match settings.other_apps {
            OtherApps::WhenWatching => {
                "Apps that only keep the computer awake are ignored. Full screen counts too."
            }
            OtherApps::Never => "Everything else is ignored, video and games included.",
            OtherApps::Always => "Any other app that asks keeps the screen on.",
        };
        changed |= select_row(
            ui,
            look,
            "What keeps the screen on",
            Some(about),
            &mut settings.other_apps,
            &OTHER_APPS,
        );
        for AppRow { app, status } in &form.apps {
            ui.key(app.id.as_str(), |ui| {
                let mut access = settings.apps.get(&app.id).map(|rule| rule.access);
                if select_row(ui, look, &app.name, *status, &mut access, &ACCESS) {
                    changed = true;
                    match access {
                        Some(access) => {
                            let name = app.name.clone();
                            settings
                                .apps
                                .insert(app.id.clone(), AppRule { name, access });
                        }
                        None => {
                            settings.apps.remove(&app.id);
                        }
                    }
                }
            });
        }
        if form.addable.is_empty() {
            return;
        }
        let mut chosen = None;
        let choices = [(None, "Choose…")]
            .into_iter()
            .chain(
                form.addable
                    .iter()
                    .map(|app| (Some(app), app.name.as_str())),
            )
            .collect::<Vec<_>>();
        select_row(ui, look, "Add an app", None, &mut chosen, &choices);
        if let Some(app) = chosen {
            changed = true;
            let access = match settings.other_apps {
                OtherApps::Always => Access::Block,
                OtherApps::WhenWatching | OtherApps::Never => Access::Allow,
            };
            let name = app.name.clone();
            settings
                .apps
                .insert(app.id.clone(), AppRule { name, access });
        }
    });
    changed.then_some(SettingsAction::ProtectionChanged)
}

/// The row of a monitor's card that sets it apart from the others.
pub(super) fn monitor_row(
    ui: &mut Ui<'_>,
    look: &Look,
    settings: &mut Protection,
    monitor: &MonitorId,
) -> Option<SettingsAction> {
    let mut rule = settings.monitors.get(monitor).copied();
    let choices = rule_choices(rule);
    let about = rule_caption(rule);
    if !select_row(
        ui,
        look,
        "OLED protection",
        Some(about),
        &mut rule,
        &choices,
    ) {
        return None;
    }
    match rule {
        Some(rule) => settings.monitors.insert(monitor.clone(), rule),
        None => settings.monitors.remove(monitor),
    };
    Some(SettingsAction::ProtectionChanged)
}

fn enable_row(ui: &mut Ui<'_>, look: &Look, enabled: &mut bool) -> bool {
    let foreground = look.palette(&ui.theme()).foreground;
    header_row(ui, look, |ui| {
        match look.layout {
            Layout::Fluent => components::icon_slot(
                ui,
                look,
                IconName::Monitor,
                look.sizes.icon_large,
                foreground,
            ),
            Layout::Mac => {
                components::icon_tile(ui, look, IconName::Monitor, components::TILE_BLACK);
            }
        }
        labelled(ui, look, |ui| {
            ui.text("OLED protection").w_fill();
            caption(
                ui,
                look,
                "Darkens the screen when you're away, even if an app keeps the computer awake.",
            );
        });
        ui.row().gap(look.space.m).children(|ui| {
            if look.layout == Layout::Fluent {
                ui.text(if *enabled { "On" } else { "Off" });
            }
            ui.switch(enabled, "").changed()
        })
    })
}

/// A row that sets one value. Returns whether it changed.
fn select_row<V: PartialEq + Clone, T: Display>(
    ui: &mut Ui<'_>,
    look: &Look,
    title: &str,
    about: Option<&str>,
    value: &mut V,
    choices: &[(V, T)],
) -> bool {
    components::divider(ui, look);
    nested_row(ui, look, |ui| {
        labelled(ui, look, |ui| {
            ui.text(title).w_fill();
            if let Some(about) = about {
                caption(ui, look, about);
            }
        });
        let controls = components::for_controls(look, &ui.theme());
        ui.with_theme(controls, |ui| {
            ui.select(value, choices).w(look.sizes.text_field).changed()
        })
    })
}
