//! What is drawn while the scene or a game is played: a green frame round the window and a
//! chip that goes back to the editor. The keys and the rest of the window stay the game's.

use egui::{Align2, Area, Frame, Id, LayerId, Order, Stroke, StrokeKind, Ui, vec2};

use super::icons::Icon;
use super::theme;
use super::widgets::IconButton;
use crate::editor::{EditScene, Editor, keys};
use crate::log;
use crate::object::Catalog;

/// Width of the frame, in points.
pub(super) const FRAME_WIDTH: f32 = 3.0;
/// Distance of the chip from the top of the window, in points.
const TOP: f32 = 12.0;

pub(super) fn show<S: EditScene>(ui: &Ui, editor: &mut Editor<S>, catalog: &Catalog) {
    if stop_chip(ui, "Stop (E)").clicked {
        editor.toggle();
        log::info("editor", format_args!("edit mode; {}", keys::help(catalog)));
    }
}

/// What became of the chip in a frame.
pub(crate) struct StopChip {
    pub(crate) clicked: bool,
    /// How far it reaches down from where the content of the window begins, in points.
    pub(crate) height: f32,
}

/// Draws the frame and the chip with `label`.
pub(crate) fn stop_chip(ui: &Ui, label: &str) -> StopChip {
    let theme = theme::of(ui.ctx());
    let context = ui.ctx();
    // Only painted: a frame takes no pointer input.
    let layer = LayerId::new(Order::Foreground, Id::unique("editor play frame"));
    context.layer_painter(layer).rect_stroke(
        context.content_rect(),
        0.0,
        Stroke::new(FRAME_WIDTH, theme.play),
        StrokeKind::Inside,
    );
    let mut clicked = false;
    let area = Area::new(Id::unique("editor stop chip"))
        // Above the panels of a game, so that none can cover it.
        .order(Order::Foreground)
        .anchor(Align2::CENTER_TOP, vec2(0.0, TOP))
        .movable(false)
        .show(context, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                // Space and Enter are the game's, so the button never holds the keyboard.
                let stop = IconButton::new(Icon::Stop, label)
                    .fill(theme.stop)
                    .unfocusable();
                clicked = ui.add(stop).clicked();
            });
        });
    StopChip {
        clicked,
        height: TOP + area.response.rect.height(),
    }
}
