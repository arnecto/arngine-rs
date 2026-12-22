//! The right panel: the fields of the selection, and the sun.

use std::ops::RangeInclusive;

use egui::{DragValue, Slider, Ui};
use glam::Vec3;

use crate::car::{CarId, CarSim};
use crate::car_type::CarType;
use crate::editor::{self, Direction, Editor, Object};
use crate::sun::{self, Sun};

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
pub(super) fn properties(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim) {
    ui.heading("Properties");
    let Some(object) = editor.highlight() else {
        ui.label("Nothing selected.");
        return;
    };
    // Widget identities depend on the object, so that text typed for one object is never
    // applied to another.
    let Some(pose) = object.pose(sim) else {
        return;
    };
    ui.push_id(object, |ui| {
        if let Object::Car(id) = object {
            car_type_buttons(ui, editor, sim, id);
        }
        egui::Grid::new("pose").num_columns(2).show(ui, |ui| {
            let position = pose.position;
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
            if matches!(object, Object::Car(_)) {
                car_fields(ui, editor, sim);
            }
        });
        if let Object::Car(id) = object {
            ui.label("Launch direction");
            ui.horizontal_wrapped(|ui| {
                let mut direction = editor.launch(sim).direction;
                for option in Direction::ALL {
                    ui.selectable_value(&mut direction, option, option.name());
                }
                editor.set_direction(sim, direction);
            });
            ui.separator();
            let other = sim.layout().driven != id;
            let drive = egui::Button::new("Drive this car");
            if ui.add_enabled(other, drive).clicked() {
                editor.drive(sim);
            }
            if !other {
                ui.label("This is the driven car.");
            }
        }
    });
}

/// The type of the car as buttons, like the launch direction: a combo box in the grid
/// was wider than the panel.
fn car_type_buttons(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, id: CarId) {
    // A change only asks for the type; the window rebuilds the car for it.
    let Some(mut car_type) = sim.layout().car(id).map(|c| c.car_type) else {
        return;
    };
    ui.label("Type");
    ui.horizontal_wrapped(|ui| {
        for option in CarType::ALL {
            ui.selectable_value(&mut car_type, option, option.label());
        }
    });
    editor.set_car_type(sim, car_type);
}

/// Rotation and launch of the selected car, inside the properties grid.
fn car_fields(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim) {
    let Some(pose) = editor.highlight().and_then(|object| object.pose(sim)) else {
        return;
    };
    let [yaw, pitch, roll] = editor::euler_degrees(pose.rotation);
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
    let mut speed = editor.launch(sim).speed_kmh;
    ui.label("Launch, km/h");
    let range = 0..=editor::MAX_SPEED_KMH;
    if ui
        .add(DragValue::new(&mut speed).range(range).speed(1.0))
        .changed()
    {
        editor.set_speed_kmh(sim, speed);
    }
    ui.end_row();
    // Pitch, roll and yaw, as in `editor::Spin`.
    let mut spin = editor.launch(sim).spin_dps;
    let range = -editor::MAX_SPIN_DPS..=editor::MAX_SPIN_DPS;
    let mut changed = false;
    for (value, (label, hint)) in spin.iter_mut().zip([
        (
            "Spin pitch, °/s",
            "Launch spin about the car's side axis; + raises the nose",
        ),
        (
            "Spin roll, °/s",
            "Launch spin about the car's length; + rolls to the right",
        ),
        (
            "Spin yaw, °/s",
            "Launch spin about the car's vertical; + turns to the left",
        ),
    ]) {
        ui.label(label).on_hover_text(hint);
        changed |= ui
            .add(DragValue::new(value).range(range.clone()).speed(5.0))
            .on_hover_text(hint)
            .changed();
        ui.end_row();
    }
    if changed {
        editor.set_spin_dps(sim, spin);
    }
}

/// Azimuth and elevation of the sun.
pub(super) fn sun_controls(ui: &mut Ui, sun: &mut Sun) {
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
