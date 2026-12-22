//! The Settings menu.

use egui::{Popup, Response, Ui};

use super::icons::Icon;
use super::theme;
use super::widgets::IconButton;
use crate::editor_settings::{PanelLayout, Settings, ThemeName};

/// Width of the entries, in points.
const MENU_WIDTH: f32 = 160.0;

/// Opens the menu under `button` when it is clicked; a choice changes `settings`.
pub(super) fn menu(button: &Response, settings: &mut Settings) {
    Popup::menu(button).show(|ui| {
        heading(ui, "PANEL LAYOUT");
        for (label, layout) in [
            ("Docked", PanelLayout::Docked),
            ("Floating", PanelLayout::Float),
        ] {
            if entry(ui, label, settings.layout == layout) {
                settings.layout = layout;
            }
        }
        ui.separator();
        heading(ui, "THEME");
        for (label, name) in [
            ("Graphite", ThemeName::Graphite),
            ("Slate", ThemeName::Slate),
            ("Light", ThemeName::Light),
        ] {
            if entry(ui, label, settings.theme == name) {
                settings.theme = name;
            }
        }
    });
}

fn heading(ui: &mut Ui, title: &str) {
    let dim = theme::of(ui.ctx()).dim;
    ui.label(egui::RichText::new(title).small().color(dim));
}

/// One choice, ticked if it is the one in use. Returns whether it was clicked.
fn entry(ui: &mut Ui, label: &'static str, chosen: bool) -> bool {
    let icon = if chosen { Icon::Check } else { Icon::Blank };
    let entry = IconButton::new(icon, label)
        .align_left()
        .min_width(MENU_WIDTH);
    ui.add(entry).clicked()
}
