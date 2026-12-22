//! The panels of the editor (spec section 3.12): object list, properties of the
//! selection, sun, scene file and buttons. It only reads and calls `Editor`, `CarSim`,
//! `Sun` and `SceneFiles`; the rules (limits, what moves, file checks) stay in those.

mod inspector;
mod outliner;

use egui::{Panel, ScrollArea, Ui};
use glam::Vec3;

use crate::car::CarSim;
use crate::car_params::CarFiles;
use crate::editor::Editor;
use crate::scene_file::SceneFiles;
use crate::sun::Sun;

use inspector::{properties, sun_controls};
use outliner::{car_data_status, file_controls, scene};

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
    car_data: &CarFiles,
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

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;
    use crate::car_type::CarType;
    use crate::editor::Object;

    #[test]
    fn showing_the_panels_without_input_changes_nothing() {
        let context = egui::Context::default();
        let mut sim = CarSim::new();
        let mut editor = Editor::default();
        editor.toggle();
        let mut sun = Sun::default();
        let mut files = SceneFiles::new(None, None, &sim, sun);
        let data = CarFiles::start(None, &mut sim);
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
