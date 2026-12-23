//! What is drawn while the scene is played: a green frame round the window and a chip that
//! goes back to the editor. The keys and the rest of the window stay the game's.

use egui::{Align2, Area, Frame, Id, LayerId, Order, Stroke, StrokeKind, Ui, vec2};

use super::icons::Icon;
use super::theme;
use super::widgets::IconButton;
use crate::editor::{EditScene, Editor, keys};
use crate::log;
use crate::object::Catalog;

/// Width of the frame, in points.
pub(super) const FRAME_WIDTH: f32 = 3.0;

pub(super) fn show<S: EditScene>(ui: &Ui, editor: &mut Editor<S>, catalog: &Catalog) {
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
    Area::new(Id::unique("editor stop chip"))
        .anchor(Align2::CENTER_TOP, vec2(0.0, 12.0))
        .movable(false)
        .show(context, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                // Space and Enter are the game's, so the button never holds the keyboard.
                let stop = IconButton::new(Icon::Stop, "Stop (E)")
                    .fill(theme.stop)
                    .unfocusable();
                if ui.add(stop).clicked() {
                    editor.toggle();
                    log::info("editor", format_args!("edit mode; {}", keys::help(catalog)));
                }
            });
        });
}
