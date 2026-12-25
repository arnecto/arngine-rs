//! Draws the zones over the 3D view while the scene is edited: each as the edges of its
//! box with its name, the selected ones in the accent colour. `editor::zone_edit` says
//! where they are, so that a click hits what is seen. The handles of the selected one are
//! the gizmo's.

use egui::{Align2, Color32, CornerRadius, Stroke, TextStyle, Ui, pos2, vec2};

use super::theme;
use crate::editor::gizmo::Camera;
use crate::editor::zone_edit::{LABEL_BOTTOM, edges, label_point};
use crate::editor::{EditScene, Editor};

/// The colour of a zone that is not selected.
const PLAIN: Color32 = Color32::from_rgb(235, 190, 60);
/// Behind a name, so that it reads over any ground and sky.
const BACKING: Color32 = Color32::from_black_alpha(170);

/// Call after the docked panels and before the gizmo, whose handles lie above.
pub(super) fn draw<S: EditScene>(root: &Ui, editor: &Editor<S>, scene: &S, camera: &Camera) {
    let context = root.ctx();
    let theme = theme::of(context);
    let scale = context.pixels_per_point();
    let painter = root.painter_at(root.available_rect_before_wrap());
    let point = |[x, y]: [f32; 2]| pos2(x / scale, y / scale);
    for (id, zone) in scene.world().passive.zones.iter() {
        let chosen = editor.is_selected(id);
        let (color, width) = if chosen {
            (theme.accent, 2.5)
        } else {
            (PLAIN, 1.5)
        };
        for [from, to] in edges(zone, camera) {
            painter.line_segment([point(from), point(to)], Stroke::new(width, color));
        }
        let Some(at) = label_point(zone, camera) else {
            continue;
        };
        let font = TextStyle::Body.resolve(root.style());
        let text = painter.layout_no_wrap(zone.name.clone(), font, color);
        let bottom = point(at) - vec2(0.0, LABEL_BOTTOM);
        let rect = Align2::CENTER_BOTTOM.anchor_size(bottom, text.size());
        painter.rect_filled(rect.expand(3.0), CornerRadius::same(3), BACKING);
        painter.galley(rect.min, text, color);
    }
}
