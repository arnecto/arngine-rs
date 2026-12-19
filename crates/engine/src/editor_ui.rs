//! The panels of the editor, stage 2 (spec section 3.12): object list, properties of the
//! selection, sun and buttons. It only reads and calls `Editor`, `CarSim` and `Sun`; the
//! rules (limits, what moves) stay in those.

use std::ops::RangeInclusive;

use egui::{Align, DragValue, Layout, Panel, ScrollArea, Slider, Ui};
use glam::Vec3;

use crate::car::CarSim;
use crate::editor::{self, Direction, Editor, Object};
use crate::sun::{self, Sun};

/// Width of each side panel, in points.
const PANEL_WIDTH: f32 = 190.0;

/// Draws the panels of one frame; nothing outside edit mode.
pub fn show(root: &mut Ui, editor: &mut Editor, sim: &mut CarSim, sun: &mut Sun) {
    if !editor.active() {
        return;
    }
    Panel::left("editor scene")
        .resizable(false)
        .exact_size(PANEL_WIDTH)
        .show(root, |ui| {
            ScrollArea::vertical().show(ui, |ui| scene(ui, editor, sim));
        });
    Panel::right("editor properties")
        .resizable(false)
        .exact_size(PANEL_WIDTH)
        .show(root, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                properties(ui, editor, sim);
                ui.separator();
                sun_controls(ui, sun);
            });
        });
}

/// The object list and the buttons.
fn scene(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim) {
    ui.heading("Objects");
    ui.with_layout(Layout::top_down_justified(Align::LEFT), |ui| {
        for object in Object::ALL {
            let selected = editor.highlight() == Some(object);
            if ui.selectable_label(selected, object.name()).clicked() {
                editor.select(Some(object));
            }
        }
    });
    ui.separator();
    if ui.button("Play (Enter)").clicked() {
        editor.start(sim);
        eprintln!("info: {}", editor.status());
    }
    if ui.button("Restore layout (R)").clicked() {
        editor.reset(sim);
    }
    if ui.button("Default scene (Backspace)").clicked() {
        editor.restore_default(sim);
    }
    ui.separator();
    ui.label("While playing, press E to return to the editor.");
}

/// A labelled number in a two-column grid. Returns the new value only when the user
/// changed it.
fn number(
    ui: &mut Ui,
    label: &str,
    value: f32,
    range: RangeInclusive<f64>,
    speed: f64,
) -> Option<f32> {
    // The widget gets the value as it is displayed, so that entering and leaving the field
    // does not count as an edit. A value outside the range is shown as it is.
    // Adding zero turns -0.0 into 0.0, which is shown without a sign.
    let mut shown = (f64::from(value) * 100.0).round() / 100.0 + 0.0;
    ui.label(label);
    let response = ui.add(
        DragValue::new(&mut shown)
            .range(range)
            .clamp_existing_to_range(false)
            .speed(speed)
            .fixed_decimals(2)
            .update_while_editing(false),
    );
    ui.end_row();
    response.changed().then_some(shown as f32)
}

/// The fields of the selected object.
fn properties(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim) {
    ui.heading("Properties");
    let Some(object) = editor.highlight() else {
        ui.label("Nothing selected.");
        return;
    };
    // Widget identities depend on the object, so that text typed for one object is never
    // applied to another.
    ui.push_id(object.name(), |ui| {
        egui::Grid::new("pose").num_columns(2).show(ui, |ui| {
            let position = object.pose(sim).position;
            let area = f64::from(editor::AREA);
            let height = 0.0..=f64::from(editor::MAX_HEIGHT);
            let x = number(ui, "X, m", position.x, -area..=area, 0.05);
            let y = number(ui, "Y, m", position.y, height, 0.02);
            let z = number(ui, "Z, m", position.z, -area..=area, 0.05);
            if x.is_some() || y.is_some() || z.is_some() {
                let edited = Vec3::new(
                    x.unwrap_or(position.x),
                    y.unwrap_or(position.y),
                    z.unwrap_or(position.z),
                );
                editor.set_position(sim, edited);
            }
            if object == Object::Car {
                car_fields(ui, editor, sim);
            }
        });
        if object == Object::Car {
            ui.label("Launch direction");
            ui.horizontal_wrapped(|ui| {
                let mut direction = editor.direction();
                for option in Direction::ALL {
                    ui.selectable_value(&mut direction, option, option.name());
                }
                editor.set_direction(direction);
            });
        }
    });
}

/// Rotation and launch speed of the car, inside the properties grid.
fn car_fields(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim) {
    let [yaw, pitch, roll] = editor::euler_degrees(sim.car_pose().rotation);
    let new_yaw = number(ui, "Yaw, deg", yaw, -360.0..=360.0, 0.5);
    let new_pitch = number(ui, "Pitch, deg", pitch, -90.0..=90.0, 0.5);
    let new_roll = number(ui, "Roll, deg", roll, -360.0..=360.0, 0.5);
    if new_yaw.is_some() || new_pitch.is_some() || new_roll.is_some() {
        let angles = [
            new_yaw.unwrap_or(yaw),
            new_pitch.unwrap_or(pitch),
            new_roll.unwrap_or(roll),
        ];
        editor.set_car_angles(sim, angles);
    }
    let mut speed = editor.speed_kmh();
    ui.label("Launch, km/h");
    let range = 0..=editor::MAX_SPEED_KMH;
    if ui
        .add(DragValue::new(&mut speed).range(range).speed(1.0))
        .changed()
    {
        editor.set_speed_kmh(speed);
    }
    ui.end_row();
}

/// Azimuth and elevation of the sun.
fn sun_controls(ui: &mut Ui, sun: &mut Sun) {
    ui.heading("Sun");
    let (azimuth, elevation) = sun.angles();
    // As in `number`: rounded first, applied only when changed.
    let round = |angle: f32| (f64::from(angle) * 10.0).round() / 10.0;
    let (mut new_azimuth, mut new_elevation) = (round(azimuth), round(elevation));
    ui.label("Azimuth, deg");
    let turned = ui
        .add(Slider::new(&mut new_azimuth, 0.0..=360.0).fixed_decimals(1))
        .changed();
    ui.label("Elevation, deg");
    let limits = f64::from(sun::MIN_ELEVATION)..=f64::from(sun::MAX_ELEVATION);
    let raised = ui
        .add(Slider::new(&mut new_elevation, limits).fixed_decimals(1))
        .changed();
    if turned || raised {
        sun.set_angles(
            if turned { new_azimuth as f32 } else { azimuth },
            if raised {
                new_elevation as f32
            } else {
                elevation
            },
        );
    }
    if ui.button("Reset sun").clicked() {
        sun.reset();
    }
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;

    #[test]
    fn showing_the_panels_without_input_changes_nothing() {
        let context = egui::Context::default();
        let mut sim = CarSim::new();
        let mut editor = Editor::default();
        editor.toggle();
        let mut sun = Sun::default();
        for object in Object::ALL {
            // Values with more decimals than are shown, and outside the fields' ranges.
            let mut pose = sim.layout().car;
            pose.position = Vec3::new(10.123_456, 25.0, -0.000_123);
            pose.rotation = Quat::from_euler(glam::EulerRot::YZX, 1.234_567, 0.3, 2.9);
            sim.place_car(pose);
            editor.select(Some(object));
            let hash = sim.state_hash();
            for _ in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024.0, 576.0),
                    )),
                    ..Default::default()
                };
                context
                    .run_ui(input, |ui| show(ui, &mut editor, &mut sim, &mut sun))
                    .drop_without_applying_deltas();
            }
            assert_eq!(sim.state_hash(), hash, "{}", object.name());
            assert_eq!(sun, Sun::default());
        }
    }
}
