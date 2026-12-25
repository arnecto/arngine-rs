//! Draws the handles `Editor::handles` says there are, over the 3D view. Input goes to
//! the editor through the window (`Editor::press_view`, `drag_view`), which gets no press
//! that a panel, card or menu takes.

use egui::{Color32, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2};

use super::theme::{self, Theme};
use crate::editor::gizmo::{Axis, Camera, Handle, HandleShape, Ring};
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
    let context = root.ctx();
    let theme = theme::of(context);
    let scale = context.pixels_per_point();
    let painter = root.painter_at(root.available_rect_before_wrap());
    let point = |[x, y]: [f32; 2]| pos2(x / scale, y / scale);
    if let Some([from, to]) = editor.marquee() {
        let corner = |(x, y): (f64, f64)| point([x as f32, y as f32]);
        let rect = Rect::from_two_pos(corner(from), corner(to));
        painter.rect_filled(rect, 0.0, theme.accent.gamma_multiply(0.2));
        let stroke = Stroke::new(1.0, theme.accent);
        painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Inside);
    }
    let shapes = editor.handles(scene, camera);
    if shapes.is_empty() {
        return;
    }
    // The handle under the pointer, unless the UI has the pointer there.
    let pointer = context
        .pointer_latest_pos()
        .filter(|_| !context.is_pointer_over_egui());
    let hovered = pointer.and_then(|at| {
        let pixel = (f64::from(at.x * scale), f64::from(at.y * scale));
        editor.handle_at(scene, camera, pixel)
    });
    let active = editor.grabbed_handle().or(hovered);
    for shape in &shapes {
        let held = active == Some(shape.handle);
        let width = if held { WIDTH_ACTIVE } else { WIDTH };
        match shape.handle {
            Handle::Size(face) => {
                let half = if held { FACE * 1.4 } else { FACE };
                let square =
                    Rect::from_center_size(point(shape.line[0]), egui::Vec2::splat(half * 2.0));
                painter.rect_filled(square, 1.0, color(theme, face.axis));
                let edge = Stroke::new(1.0, Color32::WHITE);
                painter.rect_stroke(square, 1.0, edge, StrokeKind::Outside);
            }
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
    let tool = |shape: &&HandleShape| !matches!(shape.handle, Handle::Size(_));
    if let Some(shape) = shapes.iter().find(tool) {
        painter.circle_filled(point(shape.centre), 4.0, Color32::WHITE);
    }
}

/// Half the side of the square on a face of a zone, in points.
const FACE: f32 = 4.5;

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
