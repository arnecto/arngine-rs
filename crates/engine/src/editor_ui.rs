//! The panels of the editor (spec section 3.12): object list, properties of the
//! selection, sun, scene file and buttons. It only reads and calls `Editor`, `CarSim`,
//! `Sun` and `SceneFiles`; the rules (limits, what moves, file checks) stay in those.

use std::ops::RangeInclusive;

use egui::{Align, DragValue, Layout, Panel, ScrollArea, Slider, TextEdit, Ui};
use glam::Vec3;

use crate::car::{CarId, CarSim, MAX_CARS, MAX_OBSTACLES, ObstacleKind};
use crate::car_params;
use crate::car_type::CarType;
use crate::editor::{self, Direction, Editor, Object};
use crate::scene_file::{self, SceneFiles};
use crate::sun::{self, Sun};

/// Width of each side panel, in points.
const PANEL_WIDTH: f32 = 190.0;

/// Where the add buttons put things.
#[derive(Clone, Copy, Debug)]
pub struct Spawn {
    /// New objects are placed here.
    pub at: Vec3,
    /// New cars head along this, the camera's view.
    pub facing: Vec3,
}

/// Draws the panels of one frame; nothing outside edit mode.
pub fn show(
    root: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    sun: &mut Sun,
    files: &mut SceneFiles,
    car_data: &car_params::Status,
    spawn: Spawn,
) {
    if !editor.active() {
        return;
    }
    Panel::left("editor scene")
        .resizable(false)
        .exact_size(PANEL_WIDTH)
        .show(root, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                scene(ui, editor, sim, sun, spawn);
                ui.separator();
                file_controls(ui, editor, sim, sun, files);
                ui.separator();
                car_data_status(ui, car_data);
            });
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
    // A field being dragged is one undo step; a new press starts the next one.
    if root.input(|i| !i.pointer.any_down() || i.pointer.any_pressed()) {
        editor.commit();
    }
}

/// The buttons and the object list.
fn scene(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, sun: &mut Sun, spawn: Spawn) {
    if ui.button("Play (Enter)").clicked() {
        editor.start(sim);
        eprintln!("info: {}", editor.status(sim));
    }
    if ui.button("Restore layout (R)").clicked() {
        editor.reset(sim);
    }
    if ui.button("Default scene (Backspace)").clicked() {
        editor.restore_default(sim);
    }
    ui.label("While playing, press E to return to the editor.");
    ui.separator();
    ui.horizontal(|ui| {
        let undo = ui.add_enabled(editor.can_undo(), egui::Button::new("Undo"));
        if undo.on_hover_text("Ctrl+Z").clicked() {
            editor.undo(sim, sun);
        }
        let redo = ui.add_enabled(editor.can_redo(), egui::Button::new("Redo"));
        if redo.on_hover_text("Ctrl+Y or Ctrl+Shift+Z").clicked() {
            editor.redo(sim, sun);
        }
    });
    let car_room = sim.car_count() < MAX_CARS;
    for (label, car_type) in [
        ("Add sedan", CarType::Sedan),
        ("Add crossover", CarType::Crossover),
    ] {
        if ui.add_enabled(car_room, egui::Button::new(label)).clicked() {
            editor.add_car(sim, car_type, spawn.at, spawn.facing);
        }
    }
    if !car_room {
        ui.label(format!("Limit of {MAX_CARS} cars reached."));
    }
    let room = sim.layout().obstacles.len() < MAX_OBSTACLES;
    for (label, kind) in [
        ("Add wall", ObstacleKind::Wall),
        ("Add pillar", ObstacleKind::Pillar),
        ("Add ramp", ObstacleKind::Ramp),
        ("Add thin pillar", ObstacleKind::ThinPillar),
        ("Add narrow barrier", ObstacleKind::NarrowBarrier),
        ("Add low block", ObstacleKind::LowBlock),
    ] {
        if ui.add_enabled(room, egui::Button::new(label)).clicked() {
            editor.add(sim, kind, spawn.at);
        }
    }
    if !room {
        ui.label(format!("Limit of {MAX_OBSTACLES} obstacles reached."));
    }
    let deletable = editor.can_delete(sim);
    let delete = egui::Button::new("Delete (Del)");
    if ui.add_enabled(deletable, delete).clicked() {
        editor.delete(sim);
    }
    ui.separator();
    ui.heading("Objects");
    ui.with_layout(Layout::top_down_justified(Align::LEFT), |ui| {
        for object in Object::all(sim) {
            let selected = editor.highlight() == Some(object);
            if ui.selectable_label(selected, object.name(sim)).clicked() {
                editor.select(Some(object));
            }
        }
    });
}

/// Name field, Save and Load, unsaved changes and the result of the last action.
fn file_controls(
    ui: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    sun: &mut Sun,
    files: &mut SceneFiles,
) {
    ui.heading("Scene file");
    ui.horizontal(|ui| {
        ui.label("Name");
        ui.add(
            TextEdit::singleline(&mut files.name)
                .char_limit(scene_file::MAX_NAME_LEN)
                .desired_width(f32::INFINITY),
        );
    });
    ui.label(format!("Stored as {}/<name>.json", scene_file::DIR_NAME));
    ui.horizontal(|ui| {
        if ui.button("Save").on_hover_text("Ctrl+S").clicked() {
            files.save(sim, *sun);
        }
        let load = ui.button("Load");
        if load.on_hover_text("Ctrl+Z takes it back").clicked() {
            files.load(sim, editor, sun);
        }
    });
    if files.unsaved(sim, *sun) {
        ui.label("Unsaved changes.");
    }
    if let Some(message) = files.message() {
        let color = if message.error {
            ui.visuals().error_fg_color
        } else {
            ui.visuals().text_color()
        };
        ui.colored_label(color, message.text.as_str());
    }
}

/// What the last reading of the car data file gave.
fn car_data_status(ui: &mut Ui, status: &car_params::Status) {
    ui.heading("Car data");
    let color = if status.error {
        ui.visuals().error_fg_color
    } else {
        ui.visuals().text_color()
    };
    ui.colored_label(color, status.text.as_str());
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
        let mut files = SceneFiles::new(None, None, &sim, sun);
        let added = sim.add_car(CarType::Crossover, sim.layout().cars[0].pose);
        assert_eq!(added, Ok(1));
        let objects: Vec<Object> = Object::all(&sim).collect();
        for object in objects {
            // Values with more decimals than are shown, and outside the fields' ranges.
            let mut pose = sim.layout().cars[0].pose;
            pose.position = Vec3::new(10.123_456, 25.0, -0.000_123);
            pose.rotation = Quat::from_euler(glam::EulerRot::YZX, 1.234_567, 0.3, 2.9);
            sim.place_car(sim.layout().cars[1].id, pose);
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
                    .run_ui(input, |ui| {
                        let data = car_params::Status {
                            text: String::new(),
                            error: false,
                        };
                        let spawn = Spawn {
                            at: Vec3::ZERO,
                            facing: Vec3::X,
                        };
                        show(
                            ui,
                            &mut editor,
                            &mut sim,
                            &mut sun,
                            &mut files,
                            &data,
                            spawn,
                        )
                    })
                    .drop_without_applying_deltas();
            }
            assert_eq!(sim.state_hash(), hash, "{}", object.name(&sim));
            assert_eq!(sim.layout().obstacles.len(), 2);
            assert_eq!(sun, Sun::default());
            assert_eq!(files.message(), None);
        }
    }
}
