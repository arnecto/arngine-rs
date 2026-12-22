//! The left panel: buttons, object list, scene file and car data.

use egui::{Align, Layout, TextEdit, Ui};

use super::Spawn;
use crate::car::{CarSim, MAX_CARS, MAX_OBSTACLES, ObstacleKind};
use crate::car_params::CarFiles;
use crate::car_type::CarType;
use crate::editor::{Editor, Object};
use crate::scene_file::{self, SceneFiles};
use crate::sun::Sun;

/// The buttons and the object list.
pub(super) fn scene(
    ui: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    sun: &mut Sun,
    spawn: Spawn,
) {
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
pub(super) fn file_controls(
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

/// What the last reading of each car type's data file gave.
pub(super) fn car_data_status(ui: &mut Ui, files: &CarFiles) {
    ui.heading("Car data");
    for car_type in CarType::ALL {
        let status = files.status(car_type);
        let color = if status.error {
            ui.visuals().error_fg_color
        } else {
            ui.visuals().text_color()
        };
        ui.colored_label(color, status.text.as_str());
    }
}
