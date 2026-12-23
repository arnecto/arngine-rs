//! Draws the handles `Editor::handles` says there are, over the 3D view. Input goes to
//! the editor through the window (`Editor::press_view`, `drag_view`), which gets no press
//! that a panel, card or menu takes.

use egui::{Color32, Pos2, Shape, Stroke, Ui, pos2};

use super::theme::{self, Theme};
use crate::editor::gizmo::{Axis, Camera, Handle, Ring};
use crate::editor::{EditScene, Editor};

/// Line widths, and the length of an arrow head, in points.
const WIDTH: f32 = 3.0;
const WIDTH_ACTIVE: f32 = 5.0;
const HEAD: f32 = 11.0;

fn color(theme: &Theme, axis: Axis) -> Color32 {
    match axis {
        Axis::X => theme.axis_x,
        Axis::Y => theme.axis_y,
        Axis::Z => theme.axis_z,
    }
}

/// Call after the docked panels, so that `root` holds what is left for the 3D view; cards
/// and menus lie above.
pub(super) fn draw<S: EditScene>(root: &Ui, editor: &Editor<S>, scene: &S, camera: &Camera) {
    let shapes = editor.handles(scene, camera);
    if shapes.is_empty() {
        return;
    }
    let context = root.ctx();
    let theme = theme::of(context);
    let scale = context.pixels_per_point();
    // The handle under the pointer, unless the UI has the pointer there.
    let pointer = context
        .pointer_latest_pos()
        .filter(|_| !context.is_pointer_over_egui());
    let hovered = pointer.and_then(|at| {
        let pixel = (f64::from(at.x * scale), f64::from(at.y * scale));
        editor.handle_at(scene, camera, pixel)
    });
    let active = editor.grabbed_handle().or(hovered);
    let painter = root.painter_at(root.available_rect_before_wrap());
    let point = |[x, y]: [f32; 2]| pos2(x / scale, y / scale);
    for shape in &shapes {
        let held = active == Some(shape.handle);
        let width = if held { WIDTH_ACTIVE } else { WIDTH };
        match shape.handle {
            Handle::Move(axis) => {
                let color = color(theme, axis);
                let centre = point(shape.centre);
                let tip = point(shape.line[shape.line.len() - 1]);
                painter.line_segment([centre, tip], Stroke::new(width, color));
                painter.add(arrow_head(centre, tip, HEAD.max(width * 2.0), color));
            }
            Handle::Turn(ring) => {
                // The colours of the inspector's Y, P and R.
                let axis = match ring {
                    Ring::Yaw => Axis::Y,
                    Ring::Pitch => Axis::Z,
                    Ring::Roll => Axis::X,
                };
                let points = shape.line.iter().map(|&p| point(p)).collect();
                let stroke = Stroke::new(width, color(theme, axis));
                painter.add(Shape::line(points, stroke));
            }
        }
    }
    painter.circle_filled(point(shapes[0].centre), 4.0, Color32::WHITE);
}

/// A filled triangle at `tip`, pointing away from `from`.
fn arrow_head(from: Pos2, tip: Pos2, length: f32, color: Color32) -> Shape {
    let along = (tip - from).normalized();
    let side = along.rot90() * (length * 0.45);
    let base = tip - along * length * 0.3;
    Shape::convex_polygon(
        vec![tip + along * length * 0.7, base + side, base - side],
        color,
        Stroke::NONE,
    )
}
