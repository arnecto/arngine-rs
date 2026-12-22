//! The panels of the editor (spec section 3.12): a toolbar, the object list, the
//! inspector and a status bar. It only reads and calls `Editor`, `CarSim`, `Sun` and
//! `SceneFiles`; the rules (limits, what moves, file checks) stay in those.

mod icons;
mod inspector;
mod outliner;
mod status;
mod theme;
mod toolbar;
mod widgets;

use egui::{Frame, Margin, Panel, ScrollArea, Ui};
use glam::Vec3;

use crate::car::CarSim;
use crate::car_params::CarFiles;
use crate::editor::Editor;
use crate::scene_file::SceneFiles;
use crate::sun::Sun;

/// Narrowest and widest the side panels can be made, in points.
const SIDE_WIDTHS: std::ops::RangeInclusive<f32> = 200.0..=360.0;
const OUTLINER_WIDTH: f32 = 220.0;
const INSPECTOR_WIDTH: f32 = 310.0;

/// Where the add buttons put things.
#[derive(Clone, Copy, Debug)]
pub struct Spawn {
    /// New objects are placed here.
    pub at: Vec3,
    /// New cars head along this, the camera's view.
    pub facing: Vec3,
}

/// What the panels need to know about the frame they are drawn in.
#[derive(Clone, Copy, Debug)]
pub struct FrameContext {
    pub spawn: Spawn,
    /// Length of the last frame, for the frame rate.
    pub seconds: f32,
}

/// What the panels ask of the window, which holds the camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct Actions {
    /// Centre the camera, as the C key does.
    pub focus: bool,
}

/// Gives egui's widgets the look of the editor. Once, when the context is made.
pub fn install_theme(context: &egui::Context) {
    theme::current().install(context);
}

/// Draws the panels of one frame; nothing outside edit mode.
pub fn show(
    root: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    sun: &mut Sun,
    files: &mut SceneFiles,
    car_data: &CarFiles,
    frame: FrameContext,
) -> Actions {
    let mut actions = Actions::default();
    if !editor.active() {
        return actions;
    }
    let fill = theme::current().panel;
    let bar = Frame::NONE.fill(fill).inner_margin(Margin::symmetric(8, 5));
    let side = Frame::NONE.fill(fill);
    Panel::top("editor toolbar").frame(bar).show(root, |ui| {
        toolbar::show(ui, editor, sim, sun, files, frame.spawn);
    });
    Panel::bottom("editor status").frame(bar).show(root, |ui| {
        status::show(ui, editor, sim, files, car_data, frame.seconds);
    });
    Panel::left("editor outliner")
        .resizable(true)
        .default_size(OUTLINER_WIDTH)
        .size_range(SIDE_WIDTHS)
        .frame(side)
        .show(root, |ui| {
            panel_title(ui, "Outliner");
            outliner::show(ui, editor, sim);
        });
    Panel::right("editor inspector")
        .resizable(true)
        .default_size(INSPECTOR_WIDTH)
        .size_range(SIDE_WIDTHS)
        .frame(side)
        .show(root, |ui| {
            panel_title(ui, "Inspector");
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                inspector::show(ui, editor, sim, sun, car_data, &mut actions);
            });
        });
    // A field being dragged is one undo step; a new press starts the next one.
    if root.input(|i| !i.pointer.any_down() || i.pointer.any_pressed()) {
        editor.commit();
    }
    actions
}

/// The strip with the name of a side panel.
fn panel_title(ui: &mut Ui, title: &str) {
    let theme = theme::current();
    let size = egui::vec2(ui.available_width(), theme::ROW_HEIGHT + 4.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.head);
    ui.painter().text(
        rect.left_center() + egui::vec2(10.0, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::TextStyle::Body.resolve(ui.style()),
        theme.text,
    );
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;
    use crate::car_type::CarType;
    use crate::editor::Object;

    #[test]
    fn showing_the_panels_without_input_changes_nothing() {
        for size in [(853.0, 480.0), (1280.0, 720.0), (1920.0, 1080.0)] {
            let context = egui::Context::default();
            install_theme(&context);
            let mut sim = CarSim::new();
            let mut editor = Editor::default();
            editor.toggle();
            let mut sun = Sun::default();
            let mut files = SceneFiles::new(None, None, &sim, sun);
            let data = CarFiles::start(None, &mut sim);
            let added = sim.add_car(CarType::Crossover, sim.layout().cars[0].pose);
            assert_eq!(added, Ok(1));
            let objects: Vec<Object> = Object::all(&sim).collect();
            // Also with nothing selected, which shows the sun.
            for object in objects.into_iter().map(Some).chain([None]) {
                // Values with more decimals than are shown, and outside the fields' ranges.
                let mut pose = sim.layout().cars[0].pose;
                pose.position = Vec3::new(10.123_456, 25.0, -0.000_123);
                pose.rotation = Quat::from_euler(glam::EulerRot::YZX, 1.234_567, 0.3, 2.9);
                sim.place_car(sim.layout().cars[1].id, pose);
                editor.select(object);
                let hash = sim.state_hash();
                for _ in 0..4 {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(size.0, size.1),
                        )),
                        ..Default::default()
                    };
                    context
                        .run_ui(input, |ui| {
                            let frame = FrameContext {
                                spawn: Spawn {
                                    at: Vec3::ZERO,
                                    facing: Vec3::X,
                                },
                                seconds: 1.0 / 60.0,
                            };
                            let actions = show(
                                ui,
                                &mut editor,
                                &mut sim,
                                &mut sun,
                                &mut files,
                                &data,
                                frame,
                            );
                            assert_eq!(actions, Actions::default());
                            let view = ui.available_rect_before_wrap();
                            let sides = OUTLINER_WIDTH + INSPECTOR_WIDTH;
                            assert!(view.width() >= size.0 - sides - 8.0, "{view:?}");
                            assert!(view.height() >= size.1 / 2.0, "{view:?}");
                        })
                        .drop_without_applying_deltas();
                }
                assert_eq!(sim.state_hash(), hash, "{object:?} at {size:?}");
                assert_eq!(sim.layout().obstacles.len(), 2);
                assert_eq!(sun, Sun::default());
                assert_eq!(files.message(), None);
            }
        }
    }

    #[test]
    fn the_three_numbers_share_a_row_at_the_default_width() {
        let context = egui::Context::default();
        install_theme(&context);
        let mut sim = CarSim::new();
        let mut editor = Editor::default();
        editor.toggle();
        editor.select(Some(Object::Car(sim.layout().cars[0].id)));
        let mut sun = Sun::default();
        let mut files = SceneFiles::new(None, None, &sim, sun);
        let data = CarFiles::start(None, &mut sim);
        // The first passes only measure the panels.
        let mut rows = Vec::new();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                let frame = FrameContext {
                    spawn: Spawn {
                        at: Vec3::ZERO,
                        facing: Vec3::X,
                    },
                    seconds: 1.0 / 60.0,
                };
                let _ = show(
                    ui,
                    &mut editor,
                    &mut sim,
                    &mut sun,
                    &mut files,
                    &data,
                    frame,
                );
            });
            rows = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if matches!(text.galley.text(), "X" | "Y" | "Z") => {
                        Some((text.galley.text().to_owned(), text.pos.y))
                    }
                    _ => None,
                })
                .collect();
            output.textures_delta.clear();
        }
        // Position X, Y, Z and then the Y of the yaw.
        assert!(rows.len() >= 3, "{rows:?}");
        assert_eq!(rows[0].1, rows[1].1, "{rows:?}");
        assert_eq!(rows[0].1, rows[2].1, "{rows:?}");
    }
}
