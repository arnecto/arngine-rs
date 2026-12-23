//! The bar at the bottom: mode and selection, keys, data files, frame rate and the result
//! of the last file action.

use std::sync::Mutex;

use egui::{Sense, Ui, vec2};

use super::browser::Browser;
use super::console::Console;
use super::icons::{self, Icon};
use super::{DataReport, Tab, theme};
use crate::editor::{EditScene, Editor};
use crate::level::files::LevelFiles;
use crate::log::Log;

/// The keys that have no button in the editor.
const HINTS: &str = "RMB look · WASD fly · wheel forward/back · C focus · Del delete · H hide UI · 1 select · 2 move · 3 rotate";
/// How long frames are counted before the frame rate shown changes, in seconds.
const PERIOD: f32 = 0.5;

/// Frames counted since the shown rate last changed.
#[derive(Clone, Copy, Debug, Default)]
struct FrameRate {
    seconds: f32,
    frames: u32,
    /// Frames per second of the last full period.
    shown: Option<f32>,
}

impl FrameRate {
    fn add(&mut self, seconds: f32) {
        self.seconds += seconds;
        self.frames += 1;
        if self.seconds >= PERIOD {
            self.shown = Some(self.frames as f32 / self.seconds);
            self.seconds = 0.0;
            self.frames = 0;
        }
    }
}

/// `seconds` is the length of the last frame.
pub(super) fn show<S: EditScene>(
    ui: &mut Ui,
    editor: &Editor<S>,
    scene: &S,
    files: &LevelFiles<S>,
    data: DataReport<'_>,
    seconds: f32,
    (console, log, tab): (&mut Console, &Mutex<Log>, &mut Option<Tab>),
) {
    let theme = theme::of(ui.ctx());
    let id = egui::Id::unique("status frame rate");
    let mut rate: FrameRate = ui.data(|data| data.get_temp(id).unwrap_or_default());
    // A frame laid out twice is still one frame.
    if ui.ctx().current_pass_index() == 0 {
        rate.add(seconds);
        ui.data_mut(|data| data.insert_temp(id, rate));
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        if console.button(ui, log, *tab == Some(Tab::Console)) {
            Tab::toggle(tab, Tab::Console);
        }
        if Browser::button(ui, *tab == Some(Tab::Assets)) {
            Tab::toggle(tab, Tab::Assets);
        }
        ui.label(editor.status(scene));
        ui.colored_label(theme.dim, HINTS);
        data_result(ui, data);
        if let Some(rate) = rate.shown {
            ui.colored_label(theme.dim, format!("{rate:.0} fps"));
        }
        if let Some(message) = files.message() {
            let color = if message.error {
                theme.error
            } else {
                theme.text
            };
            ui.colored_label(color, message.text.as_str());
        }
    });
}

/// Whether the last file action or the reading of a data file failed.
pub(super) fn has_errors<S: EditScene>(files: &LevelFiles<S>, data: DataReport<'_>) -> bool {
    files.message().is_some_and(|message| message.error) || data.lines.iter().any(|line| line.error)
}

/// What failed, one line each; where there is no status bar.
pub(super) fn errors<S: EditScene>(ui: &mut Ui, files: &LevelFiles<S>, data: DataReport<'_>) {
    let color = theme::of(ui.ctx()).error;
    for message in files.message().into_iter().chain(data.lines) {
        if message.error {
            ui.colored_label(color, message.text.as_str());
        }
    }
}

/// A tick if every data file was read; else what was wrong.
fn data_result(ui: &mut Ui, data: DataReport<'_>) {
    if data.lines.is_empty() {
        return;
    }
    let theme = theme::of(ui.ctx());
    if data.lines.iter().any(|line| line.error) {
        for line in data.lines.iter().filter(|line| line.error) {
            ui.colored_label(theme.error, line.text.as_str());
        }
        return;
    }
    let response = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.colored_label(theme.dim, data.title);
            let (rect, _) = ui.allocate_exact_size(vec2(icons::SIZE, icons::SIZE), Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Check, theme.dim);
        })
        .response;
    response.on_hover_ui(|ui| {
        for line in data.lines {
            ui.label(line.text.as_str());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_rate_changes_once_a_period() {
        let mut rate = FrameRate::default();
        for _ in 0..29 {
            rate.add(1.0 / 60.0);
        }
        assert_eq!(rate.shown, None);
        for _ in 0..2 {
            rate.add(1.0 / 60.0);
        }
        let shown = rate.shown.expect("a full period has passed");
        assert!((shown - 60.0).abs() < 0.1, "{shown}");
    }
}
