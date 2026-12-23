//! The bar on top: scene file, undo and redo, adding objects, and playing.

use egui::{Popup, ScrollArea, Sense, TextEdit, Ui, vec2};

use super::Spawn;
use super::icons::Icon;
use super::settings;
use super::theme::{self, ROW_HEIGHT};
use super::widgets::IconButton;
use crate::car::{CarSim, MAX_CARS, MAX_OBSTACLES, ObstacleKind};
use crate::car_type::CarType;
use crate::editor::Editor;
use crate::editor::gizmo::Tool;
use crate::editor_settings::Settings;
use crate::scene_file::{self, SceneFiles};
use crate::sun::Sun;

/// Width of the scene name field, in points.
const NAME_WIDTH: f32 = 150.0;
/// Width of the entries of the menus, in points.
const MENU_WIDTH: f32 = 190.0;
/// Height of the window that the list of scenes leaves to the rest, in points.
const LIST_MARGIN: f32 = 150.0;

pub(super) fn show(
    ui: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    sun: &mut Sun,
    files: &mut SceneFiles,
    spawn: Spawn,
    settings: &mut Settings,
) {
    ui.horizontal_wrapped(|ui| {
        file_controls(ui, editor, sim, sun, files, false);
        ui.separator();
        history(ui, editor, sim, sun);
        ui.separator();
        tools(ui, editor, &mut settings.snap);
        ui.separator();
        add_menu(ui, editor, sim, spawn);
        ui.separator();
        play(ui, editor, sim);
        ui.separator();
        let gear = ui.add(IconButton::new(Icon::Gear, "Settings"));
        settings::menu(&gear, settings);
    });
}

/// The gizmo tools and the snap switch.
pub(super) fn tools(ui: &mut Ui, editor: &mut Editor, snap: &mut bool) {
    for (tool, icon, hint) in [
        (Tool::Select, Icon::Select, "Select (1)"),
        (Tool::Move, Icon::Move, "Move (2)"),
        (Tool::Rotate, Icon::Rotate, "Rotate (3)"),
    ] {
        let button = IconButton::new(icon, "").on(editor.tool == tool);
        if ui.add(button).on_hover_text(hint).clicked() {
            editor.tool = tool;
        }
    }
    let magnet = ui.add(IconButton::new(Icon::Magnet, "").on(*snap));
    if magnet
        .on_hover_text("Snap the gizmo to 0.25 m and 15 degrees")
        .clicked()
    {
        *snap = !*snap;
    }
}

/// Undo and redo.
pub(super) fn history(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, sun: &mut Sun) {
    let undo = ui.add_enabled(editor.can_undo(), IconButton::new(Icon::Undo, ""));
    if undo.on_hover_text("Undo (Ctrl+Z)").clicked() {
        editor.undo(sim, sun);
    }
    let redo = ui.add_enabled(editor.can_redo(), IconButton::new(Icon::Redo, ""));
    let redo = redo.on_hover_text("Redo (Ctrl+Y or Ctrl+Shift+Z)");
    if redo.clicked() {
        editor.redo(sim, sun);
    }
}

/// Play and Restore layout.
pub(super) fn play(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim) {
    let theme = theme::of(ui.ctx());
    let play = IconButton::new(Icon::Play, "Play (Enter)").fill(theme.play);
    if ui
        .add(play)
        .on_hover_text("While playing, press E to return to the editor.")
        .clicked()
    {
        editor.start(sim);
        eprintln!("info: {}", editor.status(sim));
    }
    let restore = ui.add(IconButton::new(Icon::Reset, ""));
    if restore.on_hover_text("Restore layout (R)").clicked() {
        editor.reset(sim);
    }
}

/// Name field, unsaved mark, the Open menu and Save.
pub(super) fn file_controls(
    ui: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    sun: &mut Sun,
    files: &mut SceneFiles,
    // In a narrow card: a short name field, and icons without words.
    compact: bool,
) {
    let name = TextEdit::singleline(&mut files.name)
        .char_limit(scene_file::MAX_NAME_LEN)
        .hint_text("Scene name")
        .desired_width(if compact { 130.0 } else { NAME_WIDTH });
    ui.add(name).on_hover_ui(|ui| {
        ui.label(format!(
            "Scene name, stored as {}/<name>.json",
            scene_file::DIR_NAME
        ));
    });
    // The room is kept without the dot too, so that nothing moves.
    let (rect, response) = ui.allocate_exact_size(vec2(8.0, ROW_HEIGHT), Sense::hover());
    if files.unsaved(sim, *sun) {
        ui.painter()
            .circle_filled(rect.center(), 4.0, theme::of(ui.ctx()).accent);
        response.on_hover_text("Unsaved changes.");
    }
    let open = ui.add(IconButton::new(
        Icon::Open,
        if compact { "" } else { "Open" },
    ));
    let open = open.on_hover_text("Open a saved scene (Ctrl+Z takes it back)");
    // The directory is read when the menu is asked for, not while it is shown.
    if open.clicked() {
        files.refresh_list();
    }
    Popup::menu(&open).show(|ui| open_menu(ui, editor, sim, sun, files));
    let save = ui.add(IconButton::new(
        Icon::Save,
        if compact { "" } else { "Save" },
    ));
    if save.on_hover_text("Save (Ctrl+S)").clicked() {
        files.save(sim, *sun);
    }
}

/// The saved scenes, a click loads one, and the default scene.
fn open_menu(
    ui: &mut Ui,
    editor: &mut Editor,
    sim: &mut CarSim,
    sun: &mut Sun,
    files: &mut SceneFiles,
) {
    let mut chosen = None;
    let height = (ui.ctx().content_rect().height() - LIST_MARGIN).max(ROW_HEIGHT);
    ScrollArea::vertical()
        .max_height(height)
        .show(ui, |ui| match files.listed() {
            Ok([]) => {
                ui.weak("No saved scenes yet");
            }
            Ok(names) => {
                for name in names {
                    let mark = if files.current() == Some(name) {
                        Icon::Check
                    } else {
                        Icon::Blank
                    };
                    let entry = IconButton::new(mark, name)
                        .align_left()
                        .min_width(MENU_WIDTH);
                    if ui.add(entry).clicked() {
                        chosen = Some(name.clone());
                    }
                }
            }
            Err(error) => {
                ui.colored_label(theme::of(ui.ctx()).error, error);
            }
        });
    ui.separator();
    let entry = IconButton::new(Icon::Reset, "Default scene (Backspace)")
        .align_left()
        .min_width(MENU_WIDTH);
    if ui.add(entry).clicked() {
        editor.restore_default(sim);
    }
    if let Some(name) = chosen {
        files.load(&name, sim, editor, sun);
    }
}

/// The car types and the obstacles; an entry is disabled when the scene is full.
pub(super) fn add_menu(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, spawn: Spawn) {
    let add = ui.add(IconButton::new(Icon::Plus, "Add").boxed());
    Popup::menu(&add).show(|ui| {
        let room = sim.car_count() < MAX_CARS;
        for (label, car_type) in [("Sedan", CarType::Sedan), ("Crossover", CarType::Crossover)] {
            let entry = IconButton::new(Icon::Car, label)
                .align_left()
                .min_width(MENU_WIDTH);
            let response = ui.add_enabled(room, entry).on_disabled_hover_ui(|ui| {
                ui.label(format!("Limit of {MAX_CARS} cars reached."));
            });
            if response.clicked() {
                editor.add_car(sim, car_type, spawn.at, spawn.facing);
            }
        }
        ui.separator();
        let room = sim.layout().obstacles.len() < MAX_OBSTACLES;
        for (label, kind) in [
            ("Wall", ObstacleKind::Wall),
            ("Pillar", ObstacleKind::Pillar),
            ("Ramp", ObstacleKind::Ramp),
            ("Thin pillar", ObstacleKind::ThinPillar),
            ("Narrow barrier", ObstacleKind::NarrowBarrier),
            ("Low block", ObstacleKind::LowBlock),
        ] {
            let entry = IconButton::new(Icon::Cube, label)
                .align_left()
                .min_width(MENU_WIDTH);
            let response = ui.add_enabled(room, entry).on_disabled_hover_ui(|ui| {
                ui.label(format!("Limit of {MAX_OBSTACLES} obstacles reached."));
            });
            if response.clicked() {
                editor.add(sim, kind, spawn.at);
            }
        }
    });
}
