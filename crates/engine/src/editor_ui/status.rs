//! The bar at the bottom: mode and selection, keys, car data, frame rate and the result
//! of the last file action.

use egui::{Sense, Ui, vec2};

use super::icons::{self, Icon};
use super::theme;
use crate::car::CarSim;
use crate::car_params::CarFiles;
use crate::car_type::CarType;
use crate::editor::Editor;
use crate::scene_file::SceneFiles;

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
pub(super) fn show(
    ui: &mut Ui,
    editor: &Editor,
    sim: &CarSim,
    files: &SceneFiles,
    car_data: &CarFiles,
    seconds: f32,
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
        ui.label(editor.status(sim));
        ui.colored_label(theme.dim, HINTS);
        car_data_result(ui, car_data);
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

/// Whether the last file action or the reading of a car data file failed.
pub(super) fn has_errors(files: &SceneFiles, car_data: &CarFiles) -> bool {
    files.message().is_some_and(|message| message.error)
        || CarType::ALL
            .iter()
            .any(|&car_type| car_data.status(car_type).error)
}

/// What failed, one line each; where there is no status bar.
pub(super) fn errors(ui: &mut Ui, files: &SceneFiles, car_data: &CarFiles) {
    let color = theme::of(ui.ctx()).error;
    if let Some(message) = files.message().filter(|message| message.error) {
        ui.colored_label(color, message.text.as_str());
    }
    for car_type in CarType::ALL {
        let status = car_data.status(car_type);
        if status.error {
            ui.colored_label(color, status.text.as_str());
        }
    }
}

/// A tick if every car data file was read; else what was wrong.
fn car_data_result(ui: &mut Ui, files: &CarFiles) {
    let theme = theme::of(ui.ctx());
    let statuses = CarType::ALL.map(|car_type| files.status(car_type));
    if statuses.iter().any(|status| status.error) {
        for status in statuses.iter().filter(|status| status.error) {
            ui.colored_label(theme.error, status.text.as_str());
        }
        return;
    }
    let response = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.colored_label(theme.dim, "Car data");
            let (rect, _) = ui.allocate_exact_size(vec2(icons::SIZE, icons::SIZE), Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Check, theme.dim);
        })
        .response;
    response.on_hover_ui(|ui| {
        for status in statuses {
            ui.label(status.text.as_str());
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
